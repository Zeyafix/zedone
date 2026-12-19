#![allow(unsafe_code)]

use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, WPARAM},
        Graphics::Gdi::{
            CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
            DeleteObject, FF_SWISS, FW_NORMAL, HFONT, OUT_DEFAULT_PRECIS,
        },
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            LibraryLoader::LoadLibraryW,
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        },
        UI::{
            Controls::RichEdit::{
                CFM_COLOR, CFM_FACE, CFM_SIZE, CHARFORMAT2W, EM_CANREDO, EM_REDO, EM_SETBKGNDCOLOR,
                EM_SETCHARFORMAT, EM_SETEVENTMASK, EM_SETTEXTMODE, EM_SETUNDOLIMIT, ENM_CHANGE,
                SCF_ALL, SCF_DEFAULT, TM_MULTICODEPAGE, TM_MULTILEVELUNDO, TM_PLAINTEXT,
            },
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::{
                CreateWindowExW, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_WANTRETURN,
                GetWindowTextLengthW, GetWindowTextW, HMENU, MoveWindow, SW_HIDE, SW_SHOW,
                SendMessageW, SetWindowTextW, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_PASTE,
                WM_SETFONT, WS_CHILD, WS_TABSTOP, WS_VSCROLL,
            },
        },
    },
    core::{PCWSTR, w},
};
use zedone_native_ui::{EditorOverlay, Palette, Rect};

pub const ID_TITLE_EDIT: usize = 1001;
pub const ID_DESC_EDIT: usize = 1002;
const EM_SETSEL: u32 = 0x00B1;
const EM_REPLACESEL: u32 = 0x00C2;
const EM_CANUNDO: u32 = 0x00C6;
const EM_UNDO: u32 = 0x00C7;
const CF_UNICODETEXT: u32 = 13;

pub struct NativeEditorControls {
    pub title_hwnd: HWND,
    pub desc_hwnd: HWND,
    font: HFONT,
    pub suppressing_changes: bool,
    last_card_id: Option<String>,
    last_revision: u64,
    last_theme_bg: u32,
}

fn to_wide_z(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn normalize_crlf_for_richedit(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn normalize_lf_from_richedit(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

impl NativeEditorControls {
    pub fn create(parent: HWND, instance: HINSTANCE, dpi: f32) -> Self {
        let _ = unsafe { LoadLibraryW(w!("msftedit.dll")) };
        let class_name = w!("RICHEDIT50W");
        let title_style = WINDOW_STYLE(WS_CHILD.0 | WS_TABSTOP.0 | (ES_AUTOHSCROLL as u32));
        let desc_style = WINDOW_STYLE(
            WS_CHILD.0
                | WS_TABSTOP.0
                | WS_VSCROLL.0
                | (ES_MULTILINE as u32)
                | (ES_AUTOVSCROLL as u32)
                | (ES_WANTRETURN as u32),
        );
        let title_hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                w!(""),
                title_style,
                0,
                0,
                10,
                10,
                Some(parent),
                Some(HMENU(ID_TITLE_EDIT as *mut _)),
                Some(instance),
                None,
            )
            .unwrap_or(HWND::default())
        };
        let desc_hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                w!(""),
                desc_style,
                0,
                0,
                10,
                10,
                Some(parent),
                Some(HMENU(ID_DESC_EDIT as *mut _)),
                Some(instance),
                None,
            )
            .unwrap_or(HWND::default())
        };

        let height_px = -((14.5 * dpi / 96.0).round() as i32);
        let font = unsafe {
            CreateFontW(
                height_px,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                (DEFAULT_PITCH.0 | FF_SWISS.0).into(),
                w!("Segoe UI"),
            )
        };

        for hwnd in [title_hwnd, desc_hwnd] {
            if !hwnd.0.is_null() {
                unsafe {
                    let _ = SendMessageW(
                        hwnd,
                        EM_SETTEXTMODE,
                        Some(WPARAM(
                            (TM_PLAINTEXT.0 | TM_MULTILEVELUNDO.0 | TM_MULTICODEPAGE.0) as usize,
                        )),
                        Some(LPARAM(0)),
                    );
                    let _ = SendMessageW(hwnd, EM_SETUNDOLIMIT, Some(WPARAM(128)), Some(LPARAM(0)));
                    let _ = SendMessageW(
                        hwnd,
                        EM_SETEVENTMASK,
                        Some(WPARAM(0)),
                        Some(LPARAM(ENM_CHANGE as isize)),
                    );
                    let _ = SendMessageW(
                        hwnd,
                        WM_SETFONT,
                        Some(WPARAM(font.0 as usize)),
                        Some(LPARAM(1)),
                    );
                }
            }
        }

        Self {
            title_hwnd,
            desc_hwnd,
            font,
            suppressing_changes: false,
            last_card_id: None,
            last_revision: 0,
            last_theme_bg: 0,
        }
    }

    pub fn sync(&mut self, overlay: Option<&EditorOverlay>, palette: Palette, dpi: f32) {
        let Some(editor) = overlay else {
            self.hide();
            return;
        };
        let scale = dpi / 96.0;
        let pad = (6.0 * scale).round() as i32;
        self.position_control(self.title_hwnd, editor.title_rect, scale, pad);
        self.position_control(self.desc_hwnd, editor.description_rect, scale, pad);

        let bg = palette.canvas.to_colorref();
        if self.last_theme_bg != bg || self.last_card_id.is_none() {
            self.apply_colors(palette);
            self.last_theme_bg = bg;
        }

        let need_text = self.last_card_id.as_deref() != Some(editor.card_id.as_str())
            || self.last_revision != editor.text_sync_revision;
        if need_text {
            self.suppressing_changes = true;
            set_hwnd_text(self.title_hwnd, &editor.title);
            set_hwnd_text(
                self.desc_hwnd,
                &normalize_crlf_for_richedit(&editor.description),
            );
            self.apply_colors(palette);
            self.suppressing_changes = false;
            self.last_card_id = Some(editor.card_id.clone());
            self.last_revision = editor.text_sync_revision;
        }
    }

    pub fn hide(&mut self) {
        if self.last_card_id.is_some() {
            unsafe {
                if !self.title_hwnd.0.is_null() {
                    let _ = ShowWindow(self.title_hwnd, SW_HIDE);
                }
                if !self.desc_hwnd.0.is_null() {
                    let _ = ShowWindow(self.desc_hwnd, SW_HIDE);
                }
            }
            self.last_card_id = None;
            self.last_revision = 0;
        }
    }

    pub fn focus_description(&self) {
        if !self.desc_hwnd.0.is_null() {
            unsafe {
                let _ = SetFocus(Some(self.desc_hwnd));
            }
        }
    }

    pub fn read_title(&self) -> String {
        normalize_lf_from_richedit(&get_hwnd_text(self.title_hwnd))
    }

    pub fn read_description(&self) -> String {
        normalize_lf_from_richedit(&get_hwnd_text(self.desc_hwnd))
    }

    pub fn select_range(&self, hwnd: HWND, start: isize, end: isize) {
        unsafe {
            let _ = SendMessageW(
                hwnd,
                EM_SETSEL,
                Some(WPARAM(start as usize)),
                Some(LPARAM(end)),
            );
        }
    }

    pub fn replace_selection(&self, hwnd: HWND, text: &str) {
        let wide = to_wide_z(&normalize_crlf_for_richedit(text));
        unsafe {
            let _ = SendMessageW(
                hwnd,
                EM_REPLACESEL,
                Some(WPARAM(1)),
                Some(LPARAM(wide.as_ptr() as isize)),
            );
        }
    }

    pub fn paste_unicode_text(&self, owner: HWND, target: HWND, text: &str) -> bool {
        let wide = to_wide_z(text);
        let byte_len = wide.len() * 2;
        unsafe {
            if OpenClipboard(Some(owner)).is_err() {
                return false;
            }
            let _ = EmptyClipboard();
            let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) else {
                let _ = CloseClipboard();
                return false;
            };
            let ptr = GlobalLock(hmem);
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr as *mut u16, wide.len());
                let _ = GlobalUnlock(hmem);
                let _ = SetClipboardData(
                    CF_UNICODETEXT,
                    Some(windows::Win32::Foundation::HANDLE(hmem.0)),
                );
            }
            let _ = CloseClipboard();
            let _ = SendMessageW(target, WM_PASTE, Some(WPARAM(0)), Some(LPARAM(0)));
        }
        true
    }

    pub fn native_undo(&self, hwnd: HWND) -> bool {
        unsafe {
            if SendMessageW(hwnd, EM_CANUNDO, Some(WPARAM(0)), Some(LPARAM(0))).0 == 0 {
                return false;
            }
            SendMessageW(hwnd, EM_UNDO, Some(WPARAM(0)), Some(LPARAM(0))).0 != 0
        }
    }

    pub fn native_redo(&self, hwnd: HWND) -> bool {
        unsafe {
            if SendMessageW(hwnd, EM_CANREDO, Some(WPARAM(0)), Some(LPARAM(0))).0 == 0 {
                return false;
            }
            SendMessageW(hwnd, EM_REDO, Some(WPARAM(0)), Some(LPARAM(0))).0 != 0
        }
    }

    fn position_control(&self, hwnd: HWND, rect: Rect, scale: f32, pad: i32) {
        if hwnd.0.is_null() {
            return;
        }
        let x = (rect.x * scale).round() as i32 + pad;
        let y = (rect.y * scale).round() as i32 + pad;
        let w = ((rect.width * scale).round() as i32 - pad * 2).max(16);
        let h = ((rect.height * scale).round() as i32 - pad * 2).max(16);
        unsafe {
            let _ = MoveWindow(hwnd, x, y, w, h, true);
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
    }

    fn apply_colors(&self, palette: Palette) {
        let bg = palette.canvas.to_colorref() as isize;
        let fg = COLORREF(palette.ink.to_colorref());
        let mut cf = CHARFORMAT2W::default();
        cf.Base.cbSize = std::mem::size_of::<CHARFORMAT2W>() as u32;
        cf.Base.dwMask = CFM_COLOR | CFM_FACE | CFM_SIZE;
        cf.Base.crTextColor = fg;
        cf.Base.yHeight = 220;
        let face: Vec<u16> = "Segoe UI".encode_utf16().collect();
        for (slot, unit) in cf.Base.szFaceName.iter_mut().zip(face.iter()) {
            *slot = *unit;
        }
        for hwnd in [self.title_hwnd, self.desc_hwnd] {
            if !hwnd.0.is_null() {
                unsafe {
                    let _ = SendMessageW(hwnd, EM_SETBKGNDCOLOR, Some(WPARAM(0)), Some(LPARAM(bg)));
                    let _ = SendMessageW(
                        hwnd,
                        EM_SETCHARFORMAT,
                        Some(WPARAM((SCF_ALL | SCF_DEFAULT) as usize)),
                        Some(LPARAM(&cf as *const CHARFORMAT2W as isize)),
                    );
                }
            }
        }
    }
}

impl Drop for NativeEditorControls {
    fn drop(&mut self) {
        if !self.font.0.is_null() {
            unsafe {
                let _ = DeleteObject(self.font.into());
            }
        }
    }
}

fn set_hwnd_text(hwnd: HWND, text: &str) {
    if hwnd.0.is_null() {
        return;
    }
    let wide = to_wide_z(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
    }
}

fn get_hwnd_text(hwnd: HWND) -> String {
    if hwnd.0.is_null() {
        return String::new();
    }
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}
