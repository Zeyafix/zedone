#![allow(unsafe_code)]

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    path::PathBuf,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Gdi::{
                BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT, ScreenToClient, UpdateWindow,
            },
        },
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::GetModuleHandleW,
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        },
        UI::{
            Accessibility::{
                IInvokeProvider, IRawElementProviderFragment, IRawElementProviderSimple,
                NavigateDirection_FirstChild, NavigateDirection_NextSibling,
                UIA_ControlTypePropertyId, UIA_InvokePatternId, UIA_NamePropertyId,
                UiaReturnRawElementProvider, UiaRootObjectId,
            },
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
                SetProcessDpiAwarenessContext,
            },
            Input::KeyboardAndMouse::{
                GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_ADD, VK_CONTROL, VK_DOWN,
                VK_ESCAPE, VK_F, VK_F5, VK_LEFT, VK_OEM_PLUS, VK_RETURN, VK_RIGHT, VK_S, VK_SHIFT,
                VK_SPACE, VK_TAB, VK_UP, VK_Y, VK_Z,
            },
            Shell::{NIN_SELECT, NINF_KEY},
            WindowsAndMessaging::{
                CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW,
                DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, EN_CHANGE,
                GWLP_USERDATA, GetClientRect, GetMessageW, GetWindowLongPtrW, HICON, IDC_ARROW,
                IsIconic, IsWindowVisible, KillTimer, LoadCursorW, MSG, PostMessageW,
                PostQuitMessage, RegisterClassExW, SIZE_MINIMIZED, SW_HIDE, SW_RESTORE, SW_SHOW,
                SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SendMessageW, SetForegroundWindow,
                SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage,
                WINDOW_EX_STYLE, WM_ACTIVATE, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY,
                WM_DPICHANGED, WM_ENDSESSION, WM_ERASEBKGND, WM_GETOBJECT, WM_KEYDOWN,
                WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
                WM_MOUSEWHEEL, WM_NCCREATE, WM_PAINT, WM_RBUTTONUP, WM_SETICON, WM_SETTINGCHANGE,
                WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
            },
        },
    },
    core::{Interface, PCWSTR, w},
};
use zedone_ui::{ActiveScreen, Frame, NativeSession, SemanticRole, Theme, UiAction};

use crate::{
    application::{Action, Application},
    desktop,
    windows_host::{
        NativeWindowOpener, ShellHostBridge, WM_ZEDONE_HOST_CLOSING, WM_ZEDONE_HOST_FINISHED,
        WM_ZEDONE_HOST_HIDE, WM_ZEDONE_HOST_READY, WM_ZEDONE_HOST_SHOW,
        accessibility::{WM_ZEDONE_UIA_INVOKE, WindowUiaProvider},
        editor::{ID_DESC_EDIT, ID_TITLE_EDIT, NativeEditorControls},
        renderer::Direct2dRenderer,
        tray_icon::{
            ID_TRAY_HIDE, ID_TRAY_OPEN, ID_TRAY_STOP, NativeTrayIcon, WM_ZEDONE_TRAY,
            load_zedone_icon_for_dpi,
        },
    },
};

const ICON_SMALL_TYPE: usize = 0;
const ICON_BIG_TYPE: usize = 1;
const NIN_KEYSELECT_EVENT: u32 = NIN_SELECT | NINF_KEY;
const TIMER_AUTOSAVE: usize = 7001;

#[derive(Debug, Clone)]
pub struct UiaElementSummary {
    pub name: String,
    pub control_type: i32,
    pub invokable: bool,
}

#[derive(Debug, Clone)]
pub struct UiaTreeSummary {
    pub root_name: String,
    pub children: Vec<UiaElementSummary>,
}

pub struct LiveWindowHandle {
    pub hwnd: isize,
    pub shared_frame: Arc<RwLock<Option<Frame>>>,
    pub app: Arc<Application>,
    pub runtime: tokio::runtime::Handle,
    tray_active: Arc<AtomicBool>,
    dark_titlebar: Arc<AtomicBool>,
    dpi_bits: Arc<AtomicU32>,
    paint_count: Arc<AtomicU64>,
}

impl LiveWindowHandle {
    fn raw_hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut c_void)
    }

    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.raw_hwnd()).as_bool() }
    }

    pub fn tray_active(&self) -> bool {
        self.tray_active.load(Ordering::Acquire)
    }

    pub fn dark_titlebar(&self) -> bool {
        self.dark_titlebar.load(Ordering::Acquire)
    }

    pub fn simulate_system_theme_change(&self) {
        let param = to_wide_z("ImmersiveColorSet");
        unsafe {
            let _ = SendMessageW(
                self.raw_hwnd(),
                WM_SETTINGCHANGE,
                Some(WPARAM(0)),
                Some(LPARAM(param.as_ptr() as isize)),
            );
        }
    }

    pub fn current_dpi(&self) -> f32 {
        f32::from_bits(self.dpi_bits.load(Ordering::Acquire))
    }

    pub fn paint_count(&self) -> u64 {
        self.paint_count.load(Ordering::Acquire)
    }

    pub fn current_frame(&self) -> Option<Frame> {
        self.shared_frame.read().ok()?.clone()
    }

    pub fn post_show(&self) {
        unsafe {
            let _ = PostMessageW(
                Some(self.raw_hwnd()),
                WM_ZEDONE_HOST_SHOW,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub fn post_hide(&self) {
        unsafe {
            let _ = PostMessageW(
                Some(self.raw_hwnd()),
                WM_ZEDONE_HOST_HIDE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub fn post_close(&self) {
        unsafe {
            let _ = PostMessageW(Some(self.raw_hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    pub fn post_tray_command(&self, command_id: usize) {
        unsafe {
            let _ = PostMessageW(
                Some(self.raw_hwnd()),
                WM_COMMAND,
                WPARAM(command_id),
                LPARAM(0),
            );
        }
    }

    pub fn post_key(&self, vk: u16) {
        unsafe {
            let _ = PostMessageW(
                Some(self.raw_hwnd()),
                WM_KEYDOWN,
                WPARAM(usize::from(vk)),
                LPARAM(0),
            );
        }
    }

    pub fn resize(&self, width_px: i32, height_px: i32) {
        unsafe {
            let _ = SetWindowPos(
                self.raw_hwnd(),
                None,
                0,
                0,
                width_px,
                height_px,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub fn simulate_dpi_change(&self, dpi: u16, width_px: i32, height_px: i32) {
        let suggested = RECT {
            left: 80,
            top: 80,
            right: 80 + width_px,
            bottom: 80 + height_px,
        };
        let packed = (usize::from(dpi) << 16) | usize::from(dpi);
        unsafe {
            let _ = SendMessageW(
                self.raw_hwnd(),
                WM_DPICHANGED,
                Some(WPARAM(packed)),
                Some(LPARAM(&suggested as *const RECT as isize)),
            );
        }
    }

    pub fn inspect_uia(&self, invoke_matching_name: Option<&str>) -> UiaTreeSummary {
        fn take_variant_bstr(mut variant: windows::Win32::System::Variant::VARIANT) -> String {
            let value = unsafe {
                (*variant.Anonymous.Anonymous)
                    .Anonymous
                    .bstrVal
                    .display()
                    .to_string()
            };
            unsafe {
                let _ = windows::Win32::System::Variant::VariantClear(&mut variant);
            }
            value
        }

        let provider: IRawElementProviderSimple =
            WindowUiaProvider::new(self.raw_hwnd(), self.shared_frame.clone()).into();
        let root_name = unsafe { provider.GetPropertyValue(UIA_NamePropertyId) }
            .ok()
            .map(take_variant_bstr)
            .unwrap_or_default();
        let frag: IRawElementProviderFragment =
            WindowUiaProvider::new(self.raw_hwnd(), self.shared_frame.clone()).into();
        let mut children = Vec::new();
        let mut stack = Vec::new();
        if let Ok(first) = unsafe { frag.Navigate(NavigateDirection_FirstChild) } {
            stack.push(first);
        }
        while let Some(mut cur) = stack.pop() {
            loop {
                if let Ok(simple) = cur.cast::<IRawElementProviderSimple>() {
                    let name = unsafe { simple.GetPropertyValue(UIA_NamePropertyId) }
                        .ok()
                        .map(take_variant_bstr)
                        .unwrap_or_default();
                    let control_type =
                        unsafe { simple.GetPropertyValue(UIA_ControlTypePropertyId) }
                            .ok()
                            .map(|mut v| {
                                let value = unsafe { (*v.Anonymous.Anonymous).Anonymous.lVal };
                                unsafe {
                                    let _ = windows::Win32::System::Variant::VariantClear(&mut v);
                                }
                                value
                            })
                            .unwrap_or(0);
                    let invokable = unsafe { simple.GetPatternProvider(UIA_InvokePatternId) }
                        .ok()
                        .and_then(|unk| unk.cast::<IInvokeProvider>().ok());
                    if let (Some(target), Some(invoker)) = (invoke_matching_name, &invokable)
                        && name == target
                    {
                        let _ = unsafe { invoker.Invoke() };
                    }
                    children.push(UiaElementSummary {
                        name,
                        control_type,
                        invokable: invokable.is_some(),
                    });
                }
                if let Ok(child) = unsafe { cur.Navigate(NavigateDirection_FirstChild) } {
                    stack.push(child);
                }
                match unsafe { cur.Navigate(NavigateDirection_NextSibling) } {
                    Ok(next) => cur = next,
                    Err(_) => break,
                }
            }
        }
        UiaTreeSummary {
            root_name,
            children,
        }
    }
}

type ReadyHook = Box<dyn FnOnce(LiveWindowHandle) + Send>;

struct CrossThreadBridge {
    ready_payload: Mutex<Option<(Arc<Application>, tokio::runtime::Handle)>>,
    closing_signal: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    finished_result: Mutex<Option<std::result::Result<(), String>>>,
    ready_hook: Mutex<Option<ReadyHook>>,
}

#[derive(Clone, Copy)]
struct ViewportMetrics {
    width_px: u32,
    height_px: u32,
    dpi: f32,
}

#[derive(Clone, Copy, Default)]
struct DragState {
    dragging: bool,
    moved: bool,
    down_x: f32,
    down_y: f32,
    last_x: f32,
    last_y: f32,
}

#[derive(Clone, Copy, Default)]
struct HostFlags {
    window_visible: bool,
    pending_show: bool,
    pending_hide: bool,
    pending_viewport_sync: bool,
    pending_closing: bool,
    draining: bool,
    applied_dark_bar: Option<bool>,
}

struct ActiveHost {
    app: Arc<Application>,
    runtime: tokio::runtime::Handle,
    bridge: ShellHostBridge,
    session: NativeSession,
    tray: Option<NativeTrayIcon>,
}

struct WindowIcons {
    small: Option<HICON>,
    big: Option<HICON>,
}

impl WindowIcons {
    fn empty() -> Self {
        Self {
            small: None,
            big: None,
        }
    }

    fn apply(&mut self, hwnd: HWND, dpi: u32) {
        let next_small = load_zedone_icon_for_dpi(dpi, true).ok();
        let next_big = load_zedone_icon_for_dpi(dpi, false).ok();
        let prev_small = if let Some(icon) = next_small {
            unsafe {
                let _ = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL_TYPE)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
            self.small.replace(icon)
        } else {
            None
        };
        let prev_big = if let Some(icon) = next_big {
            unsafe {
                let _ = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_BIG_TYPE)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
            self.big.replace(icon)
        } else {
            None
        };
        unsafe {
            if let Some(icon) = prev_small {
                let _ = DestroyIcon(icon);
            }
            if let Some(icon) = prev_big {
                let _ = DestroyIcon(icon);
            }
        }
    }
}

impl Drop for WindowIcons {
    fn drop(&mut self) {
        unsafe {
            if let Some(icon) = self.small.take() {
                let _ = DestroyIcon(icon);
            }
            if let Some(icon) = self.big.take() {
                let _ = DestroyIcon(icon);
            }
        }
    }
}

struct WindowHost {
    hwnd: Cell<HWND>,
    title: String,
    shared_frame: Arc<RwLock<Option<Frame>>>,
    cross: Arc<CrossThreadBridge>,
    tray_active: Arc<AtomicBool>,
    dark_titlebar: Arc<AtomicBool>,
    dpi_bits: Arc<AtomicU32>,
    paint_count: Arc<AtomicU64>,
    renderer: RefCell<Direct2dRenderer>,
    editor: RefCell<NativeEditorControls>,
    icons: RefCell<WindowIcons>,
    active: RefCell<Option<ActiveHost>>,
    metrics: Cell<ViewportMetrics>,
    drag: Cell<DragState>,
    flags: Cell<HostFlags>,
    system_theme: Cell<Theme>,
    theme_source: Box<dyn Fn() -> Theme>,
    taskbar_created_msg: Cell<u32>,
    worker_result: RefCell<std::result::Result<(), String>>,
}

impl WindowHost {
    fn sync_ui(&self, force: bool) {
        let frame = {
            let Ok(mut active_guard) = self.active.try_borrow_mut() else {
                return;
            };
            let Some(active) = active_guard.as_mut() else {
                return;
            };
            if force {
                Some(active.session.engine.render_now())
            } else {
                active.session.render_if_dirty()
            }
        };
        let Some(frame) = frame else {
            return;
        };
        if let Ok(mut guard) = self.shared_frame.write() {
            *guard = Some(frame.clone());
        }
        let hwnd = self.hwnd.get();
        let is_dark = matches!(frame.theme, Theme::Dark);
        let mut flags = self.flags.get();
        if flags.applied_dark_bar != Some(is_dark) {
            apply_dark_titlebar(hwnd, is_dark);
            self.dark_titlebar.store(is_dark, Ordering::Release);
            flags.applied_dark_bar = Some(is_dark);
            self.flags.set(flags);
        }
        let dpi = self.metrics.get().dpi;
        if let Ok(mut editor) = self.editor.try_borrow_mut() {
            editor.sync(frame.editor.as_ref(), frame.palette, dpi, frame.font_scale);
        }
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }

    fn handle_system_theme_change(&self) {
        let next = (self.theme_source)();
        self.system_theme.set(next);
        let updated = {
            let Ok(mut active_guard) = self.active.try_borrow_mut() else {
                return;
            };
            if let Some(active) = active_guard.as_mut() {
                active.session.set_system_theme(next)
            } else {
                let is_dark = matches!(next, Theme::Dark);
                let mut flags = self.flags.get();
                if flags.applied_dark_bar != Some(is_dark) {
                    apply_dark_titlebar(self.hwnd.get(), is_dark);
                    self.dark_titlebar.store(is_dark, Ordering::Release);
                    flags.applied_dark_bar = Some(is_dark);
                    self.flags.set(flags);
                }
                false
            }
        };
        if updated {
            self.sync_ui(false);
        }
    }

    fn sync_viewport_into_engine(&self) {
        let metrics = self.metrics.get();
        let scale = (metrics.dpi / 96.0).max(0.5);
        let width_dp = metrics.width_px as f32 / scale;
        let height_dp = metrics.height_px as f32 / scale;
        let updated = {
            let Ok(mut active_guard) = self.active.try_borrow_mut() else {
                let mut flags = self.flags.get();
                flags.pending_viewport_sync = true;
                self.flags.set(flags);
                return;
            };
            if let Some(active) = active_guard.as_mut() {
                active.session.engine.set_viewport(width_dp, height_dp);
                true
            } else {
                false
            }
        };
        if updated {
            self.sync_ui(true);
        }
    }

    fn paint_now(&self) {
        let frame = self.shared_frame.read().ok().and_then(|g| g.clone());
        let Some(frame) = frame else {
            return;
        };
        let metrics = self.metrics.get();
        if let Ok(mut renderer) = self.renderer.try_borrow_mut() {
            let _ = renderer.paint(
                self.hwnd.get(),
                metrics.width_px,
                metrics.height_px,
                metrics.dpi,
                &frame,
            );
            self.paint_count
                .store(renderer.paint_count, Ordering::Release);
        }
    }

    fn show_window(&self) {
        let hwnd = self.hwnd.get();
        {
            let Ok(mut active_guard) = self.active.try_borrow_mut() else {
                let mut flags = self.flags.get();
                flags.pending_show = true;
                self.flags.set(flags);
                return;
            };
            let Some(active) = active_guard.as_mut() else {
                let mut flags = self.flags.get();
                flags.pending_show = true;
                self.flags.set(flags);
                return;
            };
            let handle = active.runtime.clone();
            let _ = handle.block_on(active.session.on_reopen(&active.bridge));
        }

        let mut flags = self.flags.get();
        flags.window_visible = true;
        flags.pending_show = false;
        flags.pending_hide = false;
        self.flags.set(flags);

        self.sync_viewport_into_engine();
        unsafe {
            let cmd = if IsIconic(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            let _ = ShowWindow(hwnd, cmd);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
            let _ = UpdateWindow(hwnd);
        }
        self.drain_deferred_flags();
    }

    fn hide_window(&self) {
        let hwnd = self.hwnd.get();
        {
            let Ok(mut active_guard) = self.active.try_borrow_mut() else {
                let mut flags = self.flags.get();
                flags.pending_hide = true;
                self.flags.set(flags);
                return;
            };
            if let Some(active) = active_guard.as_mut() {
                active.session.persist_on_hide();
            }
        }
        if let Ok(mut editor) = self.editor.try_borrow_mut() {
            editor.hide();
        }
        let mut flags = self.flags.get();
        flags.window_visible = false;
        flags.pending_hide = false;
        self.flags.set(flags);
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        self.drain_deferred_flags();
    }

    fn apply_ui_action(&self, action: UiAction) {
        if matches!(action, UiAction::None) {
            return;
        }
        if matches!(action, UiAction::HideWindow) {
            self.hide_window();
            return;
        }
        let had_editor = self
            .editor
            .try_borrow()
            .map(|e| e.is_open())
            .unwrap_or(false);
        let changed = {
            let Ok(mut active_guard) = self.active.try_borrow_mut() else {
                return;
            };
            let Some(active) = active_guard.as_mut() else {
                return;
            };
            let handle = active.runtime.clone();
            handle
                .block_on(active.session.apply_action(action, &active.bridge))
                .unwrap_or(true)
        };
        if changed {
            self.sync_ui(false);
            self.sync_focus_for_editor(had_editor);
        }
        self.drain_deferred_flags();
    }

    fn sync_focus_for_editor(&self, had_editor: bool) {
        let hwnd = self.hwnd.get();
        let (has_editable, has_secondary, focused_role_and_label) = self
            .shared_frame
            .read()
            .ok()
            .and_then(|guard| {
                let frame = guard.as_ref()?;
                let focused = frame
                    .semantics
                    .iter()
                    .find(|n| n.focused)
                    .map(|n| (n.role, n.label.clone()));
                let (editable, secondary) = frame.editor.as_ref().map_or((false, false), |ov| {
                    (!ov.read_only_preview, ov.has_secondary)
                });
                Some((editable, secondary, focused))
            })
            .unwrap_or((false, false, None));

        if !has_editable && had_editor {
            unsafe {
                let _ = SetFocus(Some(hwnd));
            }
            return;
        }

        if has_editable
            && let Some((SemanticRole::TextInput, label)) = focused_role_and_label
            && let Ok(editor) = self.editor.try_borrow()
        {
            if !has_secondary
                || label.contains("Заголовок")
                || label.contains("Поиск")
                || label.contains("Название")
            {
                editor.focus_title();
            } else {
                editor.focus_description();
            }
        }
    }

    fn drain_deferred_flags(&self) {
        let mut flags = self.flags.get();
        if flags.draining {
            return;
        }
        flags.draining = true;
        self.flags.set(flags);
        loop {
            let active_ready = self.active.try_borrow().is_ok_and(|guard| guard.is_some());
            if !active_ready {
                break;
            }
            let mut flags = self.flags.get();
            if flags.pending_closing {
                flags.pending_closing = false;
                self.flags.set(flags);
                self.handle_closing(true);
                continue;
            }
            if flags.pending_viewport_sync {
                flags.pending_viewport_sync = false;
                self.flags.set(flags);
                self.sync_viewport_into_engine();
                continue;
            }
            if flags.pending_hide {
                flags.pending_hide = false;
                self.flags.set(flags);
                self.hide_window();
                continue;
            }
            if flags.pending_show {
                flags.pending_show = false;
                self.flags.set(flags);
                self.show_window();
                continue;
            }
            break;
        }
        let mut flags = self.flags.get();
        flags.draining = false;
        self.flags.set(flags);
    }

    fn handle_ready(&self) {
        let Some((app, runtime)) = self
            .cross
            .ready_payload
            .lock()
            .ok()
            .and_then(|mut g| g.take())
        else {
            return;
        };
        let hwnd = self.hwnd.get();
        let tray = match NativeTrayIcon::create(hwnd, &self.title) {
            Ok(icon) => {
                self.taskbar_created_msg.set(icon.taskbar_created_msg);
                self.tray_active.store(icon.is_active(), Ordering::Release);
                Some(icon)
            }
            Err(error) => {
                *self.worker_result.borrow_mut() = Err(error);
                app.begin_shutdown();
                return;
            }
        };

        let bridge = ShellHostBridge::new(app.shell.clone(), Some(hwnd.0 as isize));
        let client_state = app.shell.client_state_store().ok();
        let mut session = {
            let _entered = runtime.enter();
            NativeSession::new(self.title.clone(), app.shell.command_client(), client_state)
        };
        session.set_system_theme(self.system_theme.get());
        let metrics = self.metrics.get();
        let scale = (metrics.dpi / 96.0).max(0.5);
        session.engine.set_viewport(
            metrics.width_px as f32 / scale,
            metrics.height_px as f32 / scale,
        );
        let _ = runtime.block_on(session.refresh(&bridge));

        let hook_handle = LiveWindowHandle {
            hwnd: hwnd.0 as isize,
            shared_frame: self.shared_frame.clone(),
            app: app.clone(),
            runtime: runtime.clone(),
            tray_active: self.tray_active.clone(),
            dark_titlebar: self.dark_titlebar.clone(),
            dpi_bits: self.dpi_bits.clone(),
            paint_count: self.paint_count.clone(),
        };

        *self.active.borrow_mut() = Some(ActiveHost {
            app,
            runtime,
            bridge,
            session,
            tray,
        });
        unsafe {
            let _ = SetTimer(Some(hwnd), TIMER_AUTOSAVE, 500, None);
        }
        self.sync_ui(true);
        self.drain_deferred_flags();

        if let Some(hook) = self.cross.ready_hook.lock().ok().and_then(|mut g| g.take()) {
            std::thread::spawn(move || hook(hook_handle));
        }
    }

    fn handle_closing(&self, wait_for_runtime: bool) {
        let active = {
            let Ok(mut guard) = self.active.try_borrow_mut() else {
                let mut flags = self.flags.get();
                flags.pending_closing = true;
                self.flags.set(flags);
                return;
            };
            guard.take()
        };
        if let Ok(mut editor) = self.editor.try_borrow_mut() {
            editor.hide();
        }
        let mut flags = self.flags.get();
        flags.window_visible = false;
        self.flags.set(flags);
        unsafe {
            let _ = KillTimer(Some(self.hwnd.get()), TIMER_AUTOSAVE);
            let _ = ShowWindow(self.hwnd.get(), SW_HIDE);
        }
        if let Some(mut active) = active {
            if let Some(mut tray) = active.tray.take() {
                tray.remove();
            }
            self.tray_active.store(false, Ordering::Release);
            if wait_for_runtime {
                let runtime = active.runtime.clone();
                runtime.block_on(active.session.shutdown());
            } else {
                active.session.persist_on_hide();
            }
        }
        if let Some(tx) = self
            .cross
            .closing_signal
            .lock()
            .ok()
            .and_then(|mut g| g.take())
        {
            let _ = tx.send(());
        }
    }

    fn handle_finished(&self) {
        if let Some(outcome) = self
            .cross
            .finished_result
            .lock()
            .ok()
            .and_then(|mut g| g.take())
            && outcome.is_err()
        {
            *self.worker_result.borrow_mut() = outcome;
        }
        self.handle_closing(false);
        unsafe {
            PostQuitMessage(0);
        }
    }

    fn dispatch_owner_action(&self, action: Action) {
        let target = self
            .active
            .try_borrow()
            .ok()
            .and_then(|guard| guard.as_ref().map(|a| (a.app.clone(), a.runtime.clone())));
        let Some((app, runtime)) = target else {
            return;
        };
        runtime.spawn(async move {
            let Some(session) = app.shell.maintenance_session() else {
                eprintln!("ZeDone owner session unavailable");
                return;
            };
            if app.execute(action, &session.key).await.is_err() {
                eprintln!("ZeDone application action failed; retry or use CLI status");
            }
        });
    }

    fn scroll(&self, dx: f32, dy: f32, x_dp: f32, y_dp: f32) {
        let changed = {
            let Ok(mut active_guard) = self.active.try_borrow_mut() else {
                return;
            };
            active_guard
                .as_mut()
                .is_some_and(|a| a.session.engine.scroll_by(dx, dy, x_dp, y_dp))
        };
        if changed {
            self.sync_ui(false);
        }
        self.drain_deferred_flags();
    }

    fn editor_text_changed(&self, is_description: bool, text: String) {
        let changed = {
            let Ok(mut active_guard) = self.active.try_borrow_mut() else {
                return;
            };
            let Some(active) = active_guard.as_mut() else {
                return;
            };
            if is_description {
                active.session.update_secondary_input(text)
            } else {
                active.session.update_primary_input(text)
            }
        };
        if changed {
            self.sync_ui(false);
        }
        self.drain_deferred_flags();
    }

    fn handle_back(&self) {
        let had_editor = self
            .editor
            .try_borrow()
            .map(|e| e.is_open())
            .unwrap_or(false);
        let changed = {
            let Ok(mut active_guard) = self.active.try_borrow_mut() else {
                return;
            };
            let Some(active) = active_guard.as_mut() else {
                return;
            };
            let handle = active.runtime.clone();
            handle
                .block_on(active.session.handle_back(&active.bridge))
                .unwrap_or(false)
        };
        if changed {
            self.sync_ui(false);
            self.sync_focus_for_editor(had_editor);
        }
        self.drain_deferred_flags();
    }

    fn poll_autosave(&self) {
        let updated = {
            let Ok(mut active_guard) = self.active.try_borrow_mut() else {
                return;
            };
            let Some(active) = active_guard.as_mut() else {
                return;
            };
            let handle = active.runtime.clone();
            if active.session.engine.screen == zedone_ui::ActiveScreen::Panel {
                handle.block_on(active.session.poll_panels(&active.bridge))
            } else if active.session.engine.editor.is_some() {
                handle.block_on(active.session.poll_autosave())
            } else {
                false
            }
        };
        if updated {
            self.sync_ui(false);
        }
        self.drain_deferred_flags();
    }

    fn submit_single_line_input(&self) {
        let action = {
            let Ok(active_guard) = self.active.try_borrow() else {
                return;
            };
            let Some(active) = active_guard.as_ref() else {
                return;
            };
            if active.session.engine.prompt_modal.is_some() {
                UiAction::SubmitPromptDialog
            } else if active.session.engine.screen == ActiveScreen::Search {
                UiAction::SubmitSearch
            } else {
                UiAction::None
            }
        };
        if !matches!(action, UiAction::None) {
            self.apply_ui_action(action);
        }
    }

    fn persist_draft_on_background(&self) {
        if let Ok(mut active_guard) = self.active.try_borrow_mut()
            && let Some(active) = active_guard.as_mut()
        {
            active.session.persist_on_hide();
        }
    }
}

pub fn parse_apps_use_light_theme(value: Option<u32>) -> Theme {
    match value {
        Some(0) => Theme::Dark,
        _ => Theme::Light,
    }
}

pub fn detect_system_theme() -> Theme {
    let mut data: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    if status == ERROR_SUCCESS && size == std::mem::size_of::<u32>() as u32 {
        parse_apps_use_light_theme(Some(data))
    } else {
        parse_apps_use_light_theme(None)
    }
}

fn is_theme_setting_change(lparam: LPARAM) -> bool {
    if lparam.0 == 0 {
        return true;
    }
    let ptr = lparam.0 as *const u16;
    let mut len = 0usize;
    while len < 64 {
        let unit = unsafe { *ptr.add(len) };
        if unit == 0 {
            break;
        }
        len += 1;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    String::from_utf16_lossy(slice).eq_ignore_ascii_case("ImmersiveColorSet")
}

fn to_wide_z(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn apply_dark_titlebar(hwnd: HWND, dark: bool) {
    let flag: i32 = i32::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &flag as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

fn loword_i16(value: isize) -> f32 {
    (value as i16) as f32
}

fn hiword_i16(value: isize) -> f32 {
    ((value >> 16) as i16) as f32
}

fn key_down(vk: u16) -> bool {
    unsafe { (GetKeyState(i32::from(vk)) as u16 & 0x8000) != 0 }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        }
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WindowHost;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let host = unsafe { &*ptr };

    let taskbar_msg = host.taskbar_created_msg.get();
    if taskbar_msg != 0 && msg == taskbar_msg {
        if let Ok(mut active_guard) = host.active.try_borrow_mut()
            && let Some(active) = active_guard.as_mut()
            && let Some(tray) = active.tray.as_mut()
            && tray.add().is_ok()
        {
            host.tray_active.store(tray.is_active(), Ordering::Release);
        }
        return LRESULT(0);
    }

    let metrics = host.metrics.get();
    let scale = (metrics.dpi / 96.0).max(0.5);

    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_ZEDONE_HOST_READY => {
            host.handle_ready();
            LRESULT(0)
        }
        WM_ZEDONE_HOST_SHOW => {
            host.show_window();
            LRESULT(0)
        }
        WM_ZEDONE_HOST_HIDE => {
            host.hide_window();
            LRESULT(0)
        }
        WM_ZEDONE_HOST_CLOSING => {
            host.handle_closing(true);
            LRESULT(0)
        }
        WM_ZEDONE_HOST_FINISHED => {
            host.handle_finished();
            LRESULT(0)
        }
        WM_ZEDONE_TRAY => {
            let event = (lparam.0 & 0xffff) as u32;
            if event == WM_LBUTTONUP
                || event == WM_LBUTTONDBLCLK
                || event == NIN_SELECT
                || event == NIN_KEYSELECT_EVENT
            {
                host.dispatch_owner_action(Action::Open);
            } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                let visible = host.flags.get().window_visible;
                if let Ok(active_guard) = host.active.try_borrow()
                    && let Some(active) = active_guard.as_ref()
                    && let Some(tray) = active.tray.as_ref()
                {
                    tray.show_context_menu(visible);
                }
            }
            LRESULT(0)
        }
        WM_SIZE => {
            if wparam.0 as u32 == SIZE_MINIMIZED {
                host.persist_draft_on_background();
                return LRESULT(0);
            }
            let width_px = ((lparam.0 & 0xffff) as u32).max(1);
            let height_px = (((lparam.0 >> 16) & 0xffff) as u32).max(1);
            let updated = ViewportMetrics {
                width_px,
                height_px,
                dpi: metrics.dpi,
            };
            host.metrics.set(updated);
            if let Ok(mut renderer) = host.renderer.try_borrow_mut() {
                renderer.resize(width_px, height_px, updated.dpi);
            }
            host.sync_viewport_into_engine();
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xffff) as f32;
            if new_dpi > 0.0 {
                let mut updated = host.metrics.get();
                updated.dpi = new_dpi;
                host.dpi_bits.store(new_dpi.to_bits(), Ordering::Release);
                if lparam.0 != 0 {
                    let suggested = unsafe { &*(lparam.0 as *const RECT) };
                    let w = (suggested.right - suggested.left).max(320);
                    let h = (suggested.bottom - suggested.top).max(240);
                    host.metrics.set(updated);
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            None,
                            suggested.left,
                            suggested.top,
                            w,
                            h,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                    let mut client = RECT::default();
                    unsafe {
                        let _ = GetClientRect(hwnd, &mut client);
                    }
                    updated.width_px = (client.right - client.left).max(1) as u32;
                    updated.height_px = (client.bottom - client.top).max(1) as u32;
                }
                host.metrics.set(updated);
                if let Ok(mut renderer) = host.renderer.try_borrow_mut() {
                    renderer.resize(updated.width_px, updated.height_px, updated.dpi);
                }
                if let Ok(mut editor) = host.editor.try_borrow_mut() {
                    editor.update_dpi(updated.dpi);
                }
                if let Ok(mut icons) = host.icons.try_borrow_mut() {
                    icons.apply(hwnd, new_dpi as u32);
                }
                if let Ok(mut active_guard) = host.active.try_borrow_mut()
                    && let Some(active) = active_guard.as_mut()
                    && let Some(tray) = active.tray.as_mut()
                {
                    let _ = tray.update_dpi(new_dpi as u32);
                }
                host.sync_viewport_into_engine();
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let active = (wparam.0 & 0xffff) != 0;
            if !active {
                host.persist_draft_on_background();
            } else {
                host.sync_ui(false);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let _ = BeginPaint(hwnd, &mut ps);
            }
            host.paint_now();
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            let shift = key_down(VK_SHIFT.0);
            let step = -delta * 96.0;
            let mut pt = POINT {
                x: loword_i16(lparam.0) as i32,
                y: hiword_i16(lparam.0) as i32,
            };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            let x_dp = pt.x as f32 / scale;
            let y_dp = pt.y as f32 / scale;
            if shift {
                host.scroll(step, 0.0, x_dp, y_dp);
            } else {
                host.scroll(0.0, step, x_dp, y_dp);
            }
            LRESULT(0)
        }
        WM_MOUSEHWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            host.scroll(delta * 96.0, 0.0, 200.0, 200.0);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x_dp = loword_i16(lparam.0) / scale;
            let y_dp = hiword_i16(lparam.0) / scale;
            host.drag.set(DragState {
                dragging: true,
                moved: false,
                down_x: x_dp,
                down_y: y_dp,
                last_x: x_dp,
                last_y: y_dp,
            });
            unsafe {
                let _ = SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let mut drag = host.drag.get();
            if drag.dragging {
                let x_dp = loword_i16(lparam.0) / scale;
                let y_dp = hiword_i16(lparam.0) / scale;
                if !drag.moved
                    && ((x_dp - drag.down_x).abs() > 6.0 || (y_dp - drag.down_y).abs() > 6.0)
                {
                    drag.moved = true;
                }
                if drag.moved {
                    let dx = drag.last_x - x_dp;
                    let dy = drag.last_y - y_dp;
                    drag.last_x = x_dp;
                    drag.last_y = y_dp;
                    host.drag.set(drag);
                    host.scroll(dx, dy, x_dp, y_dp);
                } else {
                    host.drag.set(drag);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let drag = host.drag.get();
            if drag.dragging {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let x_dp = loword_i16(lparam.0) / scale;
                let y_dp = hiword_i16(lparam.0) / scale;
                host.drag.set(DragState::default());
                if !drag.moved {
                    let action = host
                        .active
                        .try_borrow()
                        .ok()
                        .and_then(|g| g.as_ref().map(|a| a.session.engine.hit_test(x_dp, y_dp)))
                        .unwrap_or(UiAction::None);
                    host.apply_ui_action(action);
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_AUTOSAVE {
                host.poll_autosave();
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let ctrl = key_down(VK_CONTROL.0);
            let shift = key_down(VK_SHIFT.0);
            if vk == VK_ESCAPE.0 {
                host.handle_back();
                return LRESULT(0);
            }
            let action = if ctrl && vk == VK_Z.0 {
                if shift {
                    UiAction::EditorRedo
                } else {
                    UiAction::EditorUndo
                }
            } else if ctrl && vk == VK_Y.0 {
                UiAction::EditorRedo
            } else if ctrl && vk == VK_S.0 {
                UiAction::SaveEditor
            } else if ctrl && vk == VK_F.0 {
                UiAction::OpenSearch
            } else if ctrl && (vk == VK_OEM_PLUS.0 || vk == VK_ADD.0) {
                UiAction::CycleFontScale
            } else if vk == VK_F5.0 {
                UiAction::Refresh
            } else if vk == VK_TAB.0 {
                if shift {
                    UiAction::FocusPrev
                } else {
                    UiAction::FocusNext
                }
            } else if vk == VK_RETURN.0 || vk == VK_SPACE.0 {
                UiAction::ActivateFocused
            } else if vk == VK_RIGHT.0 {
                UiAction::ScrollHorizontal { delta: 140.0 }
            } else if vk == VK_LEFT.0 {
                UiAction::ScrollHorizontal { delta: -140.0 }
            } else if vk == VK_DOWN.0 {
                UiAction::ScrollColumn {
                    column_index: 0,
                    delta: 110.0,
                }
            } else if vk == VK_UP.0 {
                UiAction::ScrollColumn {
                    column_index: 0,
                    delta: -110.0,
                }
            } else {
                UiAction::None
            };
            host.apply_ui_action(action);
            LRESULT(0)
        }
        WM_COMMAND => {
            let control_id = wparam.0 & 0xffff;
            let notif = ((wparam.0 >> 16) & 0xffff) as u32;
            if control_id == ID_TRAY_OPEN {
                host.dispatch_owner_action(Action::Open);
                return LRESULT(0);
            }
            if control_id == ID_TRAY_HIDE {
                host.hide_window();
                return LRESULT(0);
            }
            if control_id == ID_TRAY_STOP {
                host.dispatch_owner_action(Action::Stop);
                return LRESULT(0);
            }
            if notif == EN_CHANGE {
                let text = host.editor.try_borrow().ok().and_then(|editor| {
                    if editor.suppressing_changes {
                        None
                    } else if control_id == ID_TITLE_EDIT {
                        Some((false, editor.read_title()))
                    } else if control_id == ID_DESC_EDIT {
                        Some((true, editor.read_description()))
                    } else {
                        None
                    }
                });
                if let Some((is_desc, value)) = text {
                    host.editor_text_changed(is_desc, value);
                }
            }
            LRESULT(0)
        }
        WM_GETOBJECT => {
            if lparam.0 as i32 == UiaRootObjectId {
                let provider: IRawElementProviderSimple =
                    WindowUiaProvider::new(hwnd, host.shared_frame.clone()).into();
                return unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &provider) };
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_ZEDONE_UIA_INVOKE => {
            let action = host
                .active
                .try_borrow()
                .ok()
                .and_then(|g| {
                    g.as_ref()
                        .map(|a| a.session.engine.action_for_node(wparam.0 as u32))
                })
                .unwrap_or(UiAction::None);
            host.apply_ui_action(action);
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            if is_theme_setting_change(lparam) {
                host.handle_system_theme_change();
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            host.hide_window();
            LRESULT(0)
        }
        WM_ENDSESSION => {
            if wparam.0 != 0
                && let Ok(active_guard) = host.active.try_borrow()
                && let Some(active) = active_guard.as_ref()
            {
                active.app.begin_shutdown();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn run(directory: PathBuf, show_window: bool) -> desktop::Result<()> {
    run_with_ready_hook(directory, show_window, |_| {})
}

pub fn run_with_ready_hook<F>(
    directory: PathBuf,
    show_window: bool,
    on_ready: F,
) -> desktop::Result<()>
where
    F: FnOnce(LiveWindowHandle) + Send + 'static,
{
    run_with_theme_source_and_ready_hook(directory, show_window, detect_system_theme, on_ready)
}

pub fn run_with_theme_source_and_ready_hook<T, F>(
    directory: PathBuf,
    show_window: bool,
    theme_source: T,
    on_ready: F,
) -> desktop::Result<()>
where
    T: Fn() -> Theme + 'static,
    F: FnOnce(LiveWindowHandle) + Send + 'static,
{
    let title =
        crate::installation::package()?.map_or_else(|| "ZeDone".to_owned(), |p| p.identity.name);
    let initial_system_theme = theme_source();
    let initial_dark = matches!(initial_system_theme, Theme::Dark);

    let com_hr = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
    };
    let com_initialized = com_hr.is_ok();

    let renderer = Direct2dRenderer::new().map_err(|e| format!("d2d_init: {e}"))?;
    let hinstance: HINSTANCE = unsafe {
        GetModuleHandleW(None)
            .map_err(|e| format!("module: {e}"))?
            .into()
    };

    let class_name = w!("ZeDoneNativeWindow");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassExW(&wc);
    }

    let cross = Arc::new(CrossThreadBridge {
        ready_payload: Mutex::new(None),
        closing_signal: Mutex::new(None),
        finished_result: Mutex::new(None),
        ready_hook: Mutex::new(Some(Box::new(on_ready))),
    });
    let dpi_bits = Arc::new(AtomicU32::new(96.0_f32.to_bits()));
    let dark_titlebar = Arc::new(AtomicBool::new(initial_dark));
    let host = Box::new(WindowHost {
        hwnd: Cell::new(HWND::default()),
        title: title.clone(),
        shared_frame: Arc::new(RwLock::new(None)),
        cross: cross.clone(),
        tray_active: Arc::new(AtomicBool::new(false)),
        dark_titlebar: dark_titlebar.clone(),
        dpi_bits: dpi_bits.clone(),
        paint_count: Arc::new(AtomicU64::new(0)),
        renderer: RefCell::new(renderer),
        editor: RefCell::new(NativeEditorControls::empty()),
        icons: RefCell::new(WindowIcons::empty()),
        active: RefCell::new(None),
        metrics: Cell::new(ViewportMetrics {
            width_px: 1280,
            height_px: 800,
            dpi: 96.0,
        }),
        drag: Cell::new(DragState::default()),
        flags: Cell::new(HostFlags {
            applied_dark_bar: Some(initial_dark),
            ..HostFlags::default()
        }),
        system_theme: Cell::new(initial_system_theme),
        theme_source: Box::new(theme_source),
        taskbar_created_msg: Cell::new(0),
        worker_result: RefCell::new(Ok(())),
    });

    let title_wide = to_wide_z(&title);
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            PCWSTR(title_wide.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1280,
            800,
            None,
            None,
            Some(hinstance),
            Some(host.as_ref() as *const WindowHost as *const c_void),
        )
        .map_err(|e| format!("create_window: {e}"))?
    };

    host.hwnd.set(hwnd);
    apply_dark_titlebar(hwnd, initial_dark);
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let initial_dpi_u32 = if dpi > 0 { dpi } else { 96 };
    let initial_dpi = initial_dpi_u32 as f32;
    host.icons.borrow_mut().apply(hwnd, initial_dpi_u32);
    dpi_bits.store(initial_dpi.to_bits(), Ordering::Release);
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    host.metrics.set(ViewportMetrics {
        width_px: (client.right - client.left).max(1) as u32,
        height_px: (client.bottom - client.top).max(1) as u32,
        dpi: initial_dpi,
    });
    *host.editor.borrow_mut() = NativeEditorControls::create(hwnd, hinstance, initial_dpi);

    let raw_hwnd = hwnd.0 as isize;
    let worker_cross = cross.clone();
    let worker = std::thread::spawn(move || {
        let opener = Arc::new(NativeWindowOpener::new(raw_hwnd));
        let ready_cross = worker_cross.clone();
        let stopping_cross = worker_cross.clone();
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .and_then(|runtime| {
                runtime
                    .block_on(desktop::launch_native(
                        &directory,
                        opener,
                        show_window,
                        move |app| {
                            if let Ok(mut guard) = ready_cross.ready_payload.lock() {
                                *guard = Some((app, tokio::runtime::Handle::current()));
                            }
                            let handle = HWND(raw_hwnd as *mut c_void);
                            unsafe {
                                let _ = PostMessageW(
                                    Some(handle),
                                    WM_ZEDONE_HOST_READY,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        },
                        move || {
                            let stopping_cross = stopping_cross.clone();
                            async move {
                                let (tx, rx) = tokio::sync::oneshot::channel();
                                if let Ok(mut guard) = stopping_cross.closing_signal.lock() {
                                    *guard = Some(tx);
                                }
                                let handle = HWND(raw_hwnd as *mut c_void);
                                let posted = unsafe {
                                    PostMessageW(
                                        Some(handle),
                                        WM_ZEDONE_HOST_CLOSING,
                                        WPARAM(0),
                                        LPARAM(0),
                                    )
                                    .is_ok()
                                };
                                if posted {
                                    let _ = tokio::time::timeout(Duration::from_secs(3), rx).await;
                                }
                            }
                        },
                    ))
                    .map_err(|e| e.to_string())
            });
        if let Ok(mut guard) = worker_cross.finished_result.lock() {
            *guard = Some(result);
        }
        let handle = HWND(raw_hwnd as *mut c_void);
        unsafe {
            let _ = PostMessageW(Some(handle), WM_ZEDONE_HOST_FINISHED, WPARAM(0), LPARAM(0));
        }
    });

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_KEYDOWN {
                let intercepted = intercept_editor_key(&host, msg.hwnd, msg.wParam.0 as u16);
                if intercepted {
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if let Ok(active_guard) = host.active.try_borrow()
        && let Some(active) = active_guard.as_ref()
    {
        active.app.begin_shutdown();
    }
    host.handle_closing(false);

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(hwnd);
    }

    let join_res = worker.join().map_err(|_| "application worker failed");
    let final_res = host.worker_result.borrow().clone();
    drop(host);
    if com_initialized {
        unsafe {
            CoUninitialize();
        }
    }
    join_res?;
    final_res.map_err(Into::into)
}

fn intercept_editor_key(host: &WindowHost, target: HWND, vk: u16) -> bool {
    let Ok(editor) = host.editor.try_borrow() else {
        return false;
    };
    if !editor.is_control(target) {
        return false;
    }
    let ctrl = key_down(VK_CONTROL.0);
    let shift = key_down(VK_SHIFT.0);
    if vk == VK_ESCAPE.0 {
        drop(editor);
        host.handle_back();
        return true;
    }
    if ctrl && vk == VK_S.0 {
        drop(editor);
        host.apply_ui_action(UiAction::SaveEditor);
        return true;
    }
    if vk == VK_RETURN.0 && target == editor.title_hwnd && !editor.is_secondary_visible() {
        drop(editor);
        host.submit_single_line_input();
        return true;
    }
    if vk == VK_TAB.0 {
        if target == editor.title_hwnd && !shift && editor.is_secondary_visible() {
            editor.focus_description();
            return true;
        }
        if target == editor.desc_hwnd && shift {
            editor.focus_title();
            return true;
        }
        drop(editor);
        unsafe {
            let _ = SetFocus(Some(host.hwnd.get()));
        }
        host.apply_ui_action(if shift {
            UiAction::FocusPrev
        } else {
            UiAction::FocusNext
        });
        return true;
    }
    false
}
