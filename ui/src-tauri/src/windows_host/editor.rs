#![allow(unsafe_code)]

use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, WPARAM},
        Graphics::Gdi::{
            CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
            DeleteObject, FF_SWISS, FW_NORMAL, HFONT, OUT_DEFAULT_PRECIS,
        },
        System::LibraryLoader::LoadLibraryW,
        UI::{
            Controls::RichEdit::{
                CFM_COLOR, CFM_FACE, CFM_SIZE, CHARFORMAT2W, EM_SETBKGNDCOLOR, EM_SETCHARFORMAT,
                EM_SETEVENTMASK, EM_SETTEXTMODE, EM_SETUNDOLIMIT, ENM_CHANGE, SCF_ALL, SCF_DEFAULT,
                TM_MULTICODEPAGE, TM_MULTILEVELUNDO, TM_PLAINTEXT,
            },
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::{
                CreateWindowExW, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_WANTRETURN,
                GetWindowTextLengthW, GetWindowTextW, HMENU, MoveWindow, SW_HIDE, SW_SHOW,
                SendMessageW, SetWindowTextW, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
                WM_SETFONT, WS_CHILD, WS_TABSTOP, WS_VSCROLL,
            },
        },
    },
    core::{PCWSTR, w},
};
use zedone_ui::{EditorOverlay, Palette, Rect};

pub const ID_TITLE_EDIT: usize = 1001;
pub const ID_DESC_EDIT: usize = 1002;

pub struct NativeEditorControls {
    pub title_hwnd: HWND,
    pub desc_hwnd: HWND,
    font: HFONT,
    dpi: f32,
    font_scale: f32,
    has_secondary: bool,
    read_only_preview: bool,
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

fn create_editor_font(dpi: f32, font_scale: f32) -> HFONT {
    let height_px = -((14.5 * font_scale.clamp(0.85, 1.75) * dpi / 96.0).round() as i32);
    unsafe {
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
    }
}

impl NativeEditorControls {
    pub fn empty() -> Self {
        Self {
            title_hwnd: HWND::default(),
            desc_hwnd: HWND::default(),
            font: HFONT::default(),
            dpi: 96.0,
            font_scale: 1.0,
            has_secondary: false,
            read_only_preview: false,
            suppressing_changes: false,
            last_card_id: None,
            last_revision: 0,
            last_theme_bg: 0,
        }
    }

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

        let font = create_editor_font(dpi, 1.0);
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
            dpi,
            font_scale: 1.0,
            has_secondary: false,
            read_only_preview: false,
            suppressing_changes: false,
            last_card_id: None,
            last_revision: 0,
            last_theme_bg: 0,
        }
    }

    pub fn update_dpi(&mut self, dpi: f32) {
        self.update_font(dpi, self.font_scale);
    }

    fn update_font(&mut self, dpi: f32, font_scale: f32) {
        if (self.dpi - dpi).abs() < 0.5 && (self.font_scale - font_scale).abs() < 0.01 {
            return;
        }
        let next = create_editor_font(dpi, font_scale);
        for hwnd in [self.title_hwnd, self.desc_hwnd] {
            if !hwnd.0.is_null() {
                unsafe {
                    let _ = SendMessageW(
                        hwnd,
                        WM_SETFONT,
                        Some(WPARAM(next.0 as usize)),
                        Some(LPARAM(1)),
                    );
                }
            }
        }
        if !self.font.0.is_null() {
            unsafe {
                let _ = DeleteObject(self.font.into());
            }
        }
        self.font = next;
        self.dpi = dpi;
        self.font_scale = font_scale;
    }

    pub fn sync(
        &mut self,
        overlay: Option<&EditorOverlay>,
        palette: Palette,
        dpi: f32,
        font_scale: f32,
    ) {
        self.update_font(dpi, font_scale);
        let Some(editor) = overlay else {
            self.hide();
            return;
        };
        self.has_secondary = editor.has_secondary;
        self.read_only_preview = editor.read_only_preview;
        if editor.read_only_preview {
            unsafe {
                if !self.title_hwnd.0.is_null() {
                    let _ = ShowWindow(self.title_hwnd, SW_HIDE);
                }
                if !self.desc_hwnd.0.is_null() {
                    let _ = ShowWindow(self.desc_hwnd, SW_HIDE);
                }
            }
            self.last_card_id = Some(editor.card_id.clone());
            self.last_revision = editor.text_sync_revision;
            return;
        }

        let scale = dpi / 96.0;
        let pad = (6.0 * scale).round() as i32;
        self.position_control(self.title_hwnd, editor.title_rect, scale, pad);
        if editor.has_secondary {
            self.position_control(self.desc_hwnd, editor.description_rect, scale, pad);
        } else if !self.desc_hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(self.desc_hwnd, SW_HIDE);
            }
        }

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
            if editor.has_secondary {
                set_hwnd_text(
                    self.desc_hwnd,
                    &normalize_crlf_for_richedit(&editor.description),
                );
            } else {
                set_hwnd_text(self.desc_hwnd, "");
            }
            self.apply_colors(palette);
            self.suppressing_changes = false;
            self.last_card_id = Some(editor.card_id.clone());
            self.last_revision = editor.text_sync_revision;
        }
    }

    pub fn hide(&mut self) {
        if self.last_card_id.is_some() {
            if self.last_card_id.as_deref() == Some("pairing-code") {
                self.suppressing_changes = true;
                set_hwnd_text(self.desc_hwnd, "");
                self.suppressing_changes = false;
            }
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
            self.has_secondary = false;
            self.read_only_preview = false;
        }
    }

    pub fn is_secondary_visible(&self) -> bool {
        self.last_card_id.is_some() && self.has_secondary && !self.read_only_preview
    }

    pub fn read_title(&self) -> String {
        normalize_lf_from_richedit(&get_hwnd_text(self.title_hwnd))
    }

    pub fn read_description(&self) -> String {
        normalize_lf_from_richedit(&get_hwnd_text(self.desc_hwnd))
    }

    pub fn dpi(&self) -> f32 {
        self.dpi
    }

    pub fn is_open(&self) -> bool {
        self.last_card_id.is_some()
    }

    pub fn is_control(&self, hwnd: HWND) -> bool {
        !hwnd.0.is_null() && (hwnd == self.title_hwnd || hwnd == self.desc_hwnd)
    }

    pub fn focus_title(&self) {
        if !self.title_hwnd.0.is_null() {
            unsafe {
                let _ = SetFocus(Some(self.title_hwnd));
            }
        }
    }

    pub fn focus_description(&self) {
        if !self.desc_hwnd.0.is_null() {
            unsafe {
                let _ = SetFocus(Some(self.desc_hwnd));
            }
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
        cf.Base.yHeight = (220.0 * self.font_scale.clamp(0.85, 1.75)).round() as i32;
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
