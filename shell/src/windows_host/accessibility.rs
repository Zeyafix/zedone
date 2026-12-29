#![allow(unsafe_code)]

use std::sync::{Arc, RwLock};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        Graphics::Gdi::ClientToScreen,
        System::{Com::SAFEARRAY, Ole::SafeArrayCreateVector, Variant::VARIANT},
        UI::{
            Accessibility::{
                IInvokeProvider, IInvokeProvider_Impl, IRawElementProviderFragment,
                IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot,
                IRawElementProviderFragmentRoot_Impl, IRawElementProviderSimple,
                IRawElementProviderSimple_Impl, NavigateDirection, NavigateDirection_FirstChild,
                NavigateDirection_LastChild, NavigateDirection_NextSibling,
                NavigateDirection_Parent, NavigateDirection_PreviousSibling, ProviderOptions,
                ProviderOptions_ServerSideProvider, ProviderOptions_UseComThreading,
                UIA_ButtonControlTypeId, UIA_ControlTypePropertyId, UIA_EditControlTypeId,
                UIA_GroupControlTypeId, UIA_InvokePatternId, UIA_IsControlElementPropertyId,
                UIA_IsKeyboardFocusablePropertyId, UIA_ListItemControlTypeId, UIA_NamePropertyId,
                UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_PaneControlTypeId, UIA_TextControlTypeId,
                UIA_ToolBarControlTypeId, UIA_WindowControlTypeId, UiaHostProviderFromHwnd,
                UiaRect,
            },
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::{PostMessageW, WM_APP},
        },
    },
    core::{BSTR, Error, IUnknown, Result, implement},
};
use zedone_ui::{Frame, SemanticNode, SemanticRole, UiAction};

pub const WM_ZEDONE_UIA_INVOKE: u32 = WM_APP + 1;

fn uia_control_type(role: SemanticRole) -> i32 {
    match role {
        SemanticRole::Window => UIA_WindowControlTypeId.0,
        SemanticRole::Toolbar => UIA_ToolBarControlTypeId.0,
        SemanticRole::Button => UIA_ButtonControlTypeId.0,
        SemanticRole::Heading | SemanticRole::Status => UIA_TextControlTypeId.0,
        SemanticRole::Column => UIA_GroupControlTypeId.0,
        SemanticRole::Card => UIA_ListItemControlTypeId.0,
        SemanticRole::Dialog => UIA_PaneControlTypeId.0,
        SemanticRole::TextInput => UIA_EditControlTypeId.0,
    }
}

fn screen_rect_for(hwnd: HWND, node: &SemanticNode) -> UiaRect {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
    let mut pt = POINT {
        x: (node.rect.x as f64 * scale).round() as i32,
        y: (node.rect.y as f64 * scale).round() as i32,
    };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut pt);
    }
    UiaRect {
        left: f64::from(pt.x),
        top: f64::from(pt.y),
        width: (node.rect.width as f64 * scale).max(1.0),
        height: (node.rect.height as f64 * scale).max(1.0),
    }
}

fn make_runtime_id(node_id: u32) -> Result<*mut SAFEARRAY> {
    let arr = unsafe { SafeArrayCreateVector(windows::Win32::System::Variant::VT_I4, 0, 2) };
    if arr.is_null() {
        return Err(Error::from_hresult(
            windows::Win32::Foundation::E_OUTOFMEMORY,
        ));
    }
    let values = [0x2a_i32, node_id as i32];
    for (idx, val) in values.iter().enumerate() {
        let i = idx as i32;
        unsafe {
            windows::Win32::System::Ole::SafeArrayPutElement(
                arr,
                &i,
                val as *const i32 as *const _,
            )?;
        }
    }
    Ok(arr)
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot
)]
pub struct WindowUiaProvider {
    hwnd: isize,
    frame: Arc<RwLock<Option<Frame>>>,
}

impl WindowUiaProvider {
    pub fn new(hwnd: HWND, frame: Arc<RwLock<Option<Frame>>>) -> Self {
        Self {
            hwnd: hwnd.0 as isize,
            frame,
        }
    }

    fn raw_hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut std::ffi::c_void)
    }

    fn root_children(&self) -> Vec<u32> {
        let Ok(guard) = self.frame.read() else {
            return Vec::new();
        };
        let Some(frame) = guard.as_ref() else {
            return Vec::new();
        };
        frame
            .semantics
            .iter()
            .filter(|n| n.parent_id == 1)
            .map(|n| n.id)
            .collect()
    }

    fn make_child(&self, node_id: u32) -> IRawElementProviderFragment {
        NodeUiaProvider {
            hwnd: self.hwnd,
            node_id,
            frame: self.frame.clone(),
        }
        .into()
    }
}

impl IRawElementProviderSimple_Impl for WindowUiaProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions(
            ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0,
        ))
    }

    fn GetPatternProvider(&self, _patternid: UIA_PATTERN_ID) -> Result<IUnknown> {
        Err(Error::empty())
    }

    fn GetPropertyValue(&self, propertyid: UIA_PROPERTY_ID) -> Result<VARIANT> {
        if propertyid == UIA_ControlTypePropertyId {
            return Ok(VARIANT::from(UIA_WindowControlTypeId.0));
        }
        if propertyid == UIA_NamePropertyId {
            let label = self
                .frame
                .read()
                .ok()
                .and_then(|g| {
                    g.as_ref()
                        .and_then(|f| f.semantics.first().map(|n| n.label.clone()))
                })
                .unwrap_or_else(|| "ZeDone".to_owned());
            return Ok(VARIANT::from(BSTR::from(label)));
        }
        if propertyid == UIA_IsControlElementPropertyId {
            return Ok(VARIANT::from(true));
        }
        Ok(VARIANT::default())
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        unsafe { UiaHostProviderFromHwnd(self.raw_hwnd()) }
    }
}

impl IRawElementProviderFragment_Impl for WindowUiaProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let children = self.root_children();
        if direction == NavigateDirection_FirstChild
            && let Some(&first) = children.first()
        {
            return Ok(self.make_child(first));
        }
        if direction == NavigateDirection_LastChild
            && let Some(&last) = children.last()
        {
            return Ok(self.make_child(last));
        }
        Err(Error::empty())
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        if let Ok(guard) = self.frame.read()
            && let Some(frame) = guard.as_ref()
            && let Some(root) = frame.semantics.first()
        {
            return Ok(screen_rect_for(self.raw_hwnd(), root));
        }
        Ok(UiaRect::default())
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(WindowUiaProvider::new(self.raw_hwnd(), self.frame.clone()).into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for WindowUiaProvider_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let Ok(guard) = self.frame.read() else {
            return Err(Error::empty());
        };
        let Some(frame) = guard.as_ref() else {
            return Err(Error::empty());
        };
        for node in frame.semantics.iter().rev() {
            if node.id == 1 {
                continue;
            }
            let r = screen_rect_for(self.raw_hwnd(), node);
            if x >= r.left && x <= r.left + r.width && y >= r.top && y <= r.top + r.height {
                return Ok(self.make_child(node.id));
            }
        }
        Err(Error::empty())
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let Ok(guard) = self.frame.read() else {
            return Err(Error::empty());
        };
        let Some(frame) = guard.as_ref() else {
            return Err(Error::empty());
        };
        if let Some(node) = frame.semantics.iter().find(|n| n.focused) {
            return Ok(self.make_child(node.id));
        }
        Err(Error::empty())
    }
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider
)]
struct NodeUiaProvider {
    hwnd: isize,
    node_id: u32,
    frame: Arc<RwLock<Option<Frame>>>,
}

impl NodeUiaProvider {
    fn raw_hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut std::ffi::c_void)
    }

    fn node(&self) -> Option<SemanticNode> {
        self.frame
            .read()
            .ok()?
            .as_ref()?
            .semantics
            .iter()
            .find(|n| n.id == self.node_id)
            .cloned()
    }

    fn make_child(&self, id: u32) -> IRawElementProviderFragment {
        NodeUiaProvider {
            hwnd: self.hwnd,
            node_id: id,
            frame: self.frame.clone(),
        }
        .into()
    }
}

impl IRawElementProviderSimple_Impl for NodeUiaProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions(
            ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0,
        ))
    }

    fn GetPatternProvider(&self, patternid: UIA_PATTERN_ID) -> Result<IUnknown> {
        if patternid == UIA_InvokePatternId
            && self
                .node()
                .is_some_and(|n| !matches!(n.action, UiAction::None))
        {
            let invoker: IInvokeProvider = NodeUiaProvider {
                hwnd: self.hwnd,
                node_id: self.node_id,
                frame: self.frame.clone(),
            }
            .into();
            return Ok(invoker.into());
        }
        Err(Error::empty())
    }

    fn GetPropertyValue(&self, propertyid: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let Some(node) = self.node() else {
            return Ok(VARIANT::default());
        };
        if propertyid == UIA_ControlTypePropertyId {
            return Ok(VARIANT::from(uia_control_type(node.role)));
        }
        if propertyid == UIA_NamePropertyId {
            return Ok(VARIANT::from(BSTR::from(node.label)));
        }
        if propertyid == UIA_IsControlElementPropertyId {
            return Ok(VARIANT::from(true));
        }
        if propertyid == UIA_IsKeyboardFocusablePropertyId {
            return Ok(VARIANT::from(node.focusable));
        }
        Ok(VARIANT::default())
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Err(Error::empty())
    }
}

impl IRawElementProviderFragment_Impl for NodeUiaProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let Ok(guard) = self.frame.read() else {
            return Err(Error::empty());
        };
        let Some(frame) = guard.as_ref() else {
            return Err(Error::empty());
        };
        let Some(current) = frame.semantics.iter().find(|n| n.id == self.node_id) else {
            return Err(Error::empty());
        };
        if direction == NavigateDirection_Parent {
            if current.parent_id <= 1 {
                let root: IRawElementProviderFragment =
                    WindowUiaProvider::new(self.raw_hwnd(), self.frame.clone()).into();
                return Ok(root);
            }
            return Ok(self.make_child(current.parent_id));
        }
        if direction == NavigateDirection_FirstChild || direction == NavigateDirection_LastChild {
            let children: Vec<u32> = frame
                .semantics
                .iter()
                .filter(|n| n.parent_id == self.node_id)
                .map(|n| n.id)
                .collect();
            let chosen = if direction == NavigateDirection_FirstChild {
                children.first()
            } else {
                children.last()
            };
            if let Some(&id) = chosen {
                return Ok(self.make_child(id));
            }
            return Err(Error::empty());
        }
        if direction == NavigateDirection_NextSibling
            || direction == NavigateDirection_PreviousSibling
        {
            let siblings: Vec<u32> = frame
                .semantics
                .iter()
                .filter(|n| n.parent_id == current.parent_id)
                .map(|n| n.id)
                .collect();
            let pos = siblings.iter().position(|&id| id == self.node_id);
            let target = match pos {
                Some(idx) if direction == NavigateDirection_NextSibling => siblings.get(idx + 1),
                Some(idx) if idx > 0 => siblings.get(idx - 1),
                _ => None,
            };
            if let Some(&id) = target {
                return Ok(self.make_child(id));
            }
        }
        Err(Error::empty())
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        make_runtime_id(self.node_id)
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let Some(node) = self.node() else {
            return Ok(UiaRect::default());
        };
        Ok(screen_rect_for(self.raw_hwnd(), &node))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(WindowUiaProvider::new(self.raw_hwnd(), self.frame.clone()).into())
    }
}

impl IInvokeProvider_Impl for NodeUiaProvider_Impl {
    fn Invoke(&self) -> Result<()> {
        unsafe {
            let _ = PostMessageW(
                Some(self.raw_hwnd()),
                WM_ZEDONE_UIA_INVOKE,
                WPARAM(self.node_id as usize),
                LPARAM(0),
            );
        }
        Ok(())
    }
}
