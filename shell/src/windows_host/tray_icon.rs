#![allow(unsafe_code)]

use std::ffi::c_void;

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
            DeleteObject, GetDC, HBITMAP, ReleaseDC,
        },
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
                NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu,
                GetCursorPos, HICON, ICONINFO, MF_GRAYED, MF_SEPARATOR, MF_STRING, PostMessageW,
                RegisterWindowMessageW, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
                TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_NULL,
            },
        },
    },
    core::{PCWSTR, w},
};

pub const WM_ZEDONE_TRAY: u32 = WM_APP + 10;
pub const ID_TRAY_OPEN: usize = 2001;
pub const ID_TRAY_HIDE: usize = 2002;
pub const ID_TRAY_STOP: usize = 2003;
const TRAY_UID: u32 = 1;

pub struct NativeTrayIcon {
    hwnd: HWND,
    hicon: HICON,
    tooltip: String,
    added: bool,
    pub taskbar_created_msg: u32,
}

fn to_wide_z(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn create_zedone_icon() -> Result<HICON, String> {
    const SIZE: i32 = 32;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIZE,
            biHeight: -SIZE,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    unsafe {
        let hdc = GetDC(None);
        let mut bits: *mut c_void = std::ptr::null_mut();
        let color_bmp = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|e| format!("dib_failed: {e}"))?;
        let _ = ReleaseDC(None, hdc);

        if bits.is_null() {
            let _ = DeleteObject(color_bmp.into());
            return Err("dib_bits_null".to_owned());
        }

        let pixels = std::slice::from_raw_parts_mut(bits as *mut u8, (SIZE * SIZE * 4) as usize);
        for y in 0..SIZE {
            for x in 0..SIZE {
                let stroke = (7..=24).contains(&x)
                    && ((7..=10).contains(&y)
                        || (21..=24).contains(&y)
                        || (7..=24).contains(&y) && (x + y - 31).abs() <= 2);
                let idx = ((y * SIZE + x) * 4) as usize;
                let (b, g, r, a) = if stroke {
                    (185u8, 210u8, 134u8, 255u8)
                } else {
                    (40u8, 36u8, 32u8, 255u8)
                };
                pixels[idx] = b;
                pixels[idx + 1] = g;
                pixels[idx + 2] = r;
                pixels[idx + 3] = a;
            }
        }

        let mask_bmp: HBITMAP = CreateBitmap(SIZE, SIZE, 1, 1, None);
        if mask_bmp.0.is_null() {
            let _ = DeleteObject(color_bmp.into());
            return Err("mask_bmp_failed".to_owned());
        }

        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&info).map_err(|e| format!("create_icon: {e}"));
        let _ = DeleteObject(color_bmp.into());
        let _ = DeleteObject(mask_bmp.into());
        icon
    }
}

impl NativeTrayIcon {
    pub fn create(hwnd: HWND, tooltip: &str) -> Result<Self, String> {
        let hicon = create_zedone_icon()?;
        let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let mut tray = Self {
            hwnd,
            hicon,
            tooltip: tooltip.to_owned(),
            added: false,
            taskbar_created_msg,
        };
        tray.add()?;
        Ok(tray)
    }

    pub fn add(&mut self) -> Result<(), String> {
        let mut data = self.notify_data();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = WM_ZEDONE_TRAY;
        data.hIcon = self.hicon;
        let tip: Vec<u16> = self.tooltip.encode_utf16().collect();
        let limit = data.szTip.len().saturating_sub(1);
        for (slot, unit) in data.szTip.iter_mut().take(limit).zip(tip.iter()) {
            *slot = *unit;
        }
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                return Err("tray_add_failed".to_owned());
            }
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
        self.added = true;
        Ok(())
    }

    pub fn is_active(&self) -> bool {
        self.added
    }

    pub fn show_context_menu(&self, window_visible: bool) {
        let open_text = to_wide_z(&format!("Открыть {}", self.tooltip));
        let hide_text = to_wide_z(&format!("Скрыть {}", self.tooltip));
        let stop_text = to_wide_z(&format!("Завершить {}", self.tooltip));
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_OPEN, PCWSTR(open_text.as_ptr()));
            let hide_flags = if window_visible {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            };
            let _ = AppendMenuW(menu, hide_flags, ID_TRAY_HIDE, PCWSTR(hide_text.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_STOP, PCWSTR(stop_text.as_ptr()));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = TrackPopupMenuEx(
                menu,
                (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON).0,
                pt.x,
                pt.y,
                self.hwnd,
                None,
            );
            let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
        }
    }

    pub fn remove(&mut self) {
        if self.added {
            let data = self.notify_data();
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            }
            self.added = false;
        }
    }

    fn notify_data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_UID,
            ..Default::default()
        }
    }
}

impl Drop for NativeTrayIcon {
    fn drop(&mut self) {
        self.remove();
        if !self.hicon.0.is_null() {
            unsafe {
                let _ = DestroyIcon(self.hicon);
            }
        }
    }
}
