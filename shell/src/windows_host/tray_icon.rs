#![allow(unsafe_code)]

use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
                NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, DestroyIcon, DestroyMenu,
                GetCursorPos, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, MF_GRAYED,
                MF_SEPARATOR, MF_STRING, PostMessageW, RegisterWindowMessageW, SM_CXICON,
                SM_CXSMICON, SM_CYICON, SM_CYSMICON, SetForegroundWindow, TPM_BOTTOMALIGN,
                TPM_LEFTALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_NULL,
            },
        },
    },
    core::{PCWSTR, w},
};

pub const WM_ZEDONE_TRAY: u32 = WM_APP + 10;
pub const ID_TRAY_OPEN: usize = 2001;
pub const ID_TRAY_HIDE: usize = 2002;
pub const ID_TRAY_STOP: usize = 2003;
pub const ZEDONE_ICON_RESOURCE_ID: u16 = 1;
const TRAY_UID: u32 = 1;
const ICON_RESOURCE_VERSION: u32 = 0x0003_0000;
const ZEDONE_ICO_BYTES: &[u8] = include_bytes!("../../../packaging/icons/ZeDone.ico");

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

fn select_ico_frame(ico: &[u8], target_width: i32, target_height: i32) -> Result<&[u8], String> {
    if ico.len() < 6 {
        return Err("ico_header_too_short".to_owned());
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let icon_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
    if reserved != 0 || icon_type != 1 || count == 0 || ico.len() < 6 + count * 16 {
        return Err("ico_directory_invalid".to_owned());
    }
    let target = target_width.max(target_height).max(1);
    let mut best_ge: Option<(i32, &[u8])> = None;
    let mut best_lt: Option<(i32, &[u8])> = None;

    for index in 0..count {
        let entry = &ico[6 + index * 16..6 + (index + 1) * 16];
        let width = if entry[0] == 0 {
            256
        } else {
            i32::from(entry[0])
        };
        let height = if entry[1] == 0 {
            256
        } else {
            i32::from(entry[1])
        };
        let size = usize::try_from(u32::from_le_bytes([
            entry[8], entry[9], entry[10], entry[11],
        ]))
        .map_err(|_| "ico_size_overflow".to_owned())?;
        let offset = usize::try_from(u32::from_le_bytes([
            entry[12], entry[13], entry[14], entry[15],
        ]))
        .map_err(|_| "ico_offset_overflow".to_owned())?;
        let end = offset
            .checked_add(size)
            .ok_or_else(|| "ico_range_overflow".to_owned())?;
        let payload = ico
            .get(offset..end)
            .ok_or_else(|| "ico_payload_truncated".to_owned())?;
        let dim = width.max(height);
        if dim >= target {
            if best_ge.is_none_or(|(best_dim, _)| dim < best_dim) {
                best_ge = Some((dim, payload));
            }
        } else if best_lt.is_none_or(|(best_dim, _)| dim > best_dim) {
            best_lt = Some((dim, payload));
        }
    }

    best_ge
        .or(best_lt)
        .map(|(_, payload)| payload)
        .ok_or_else(|| "ico_empty".to_owned())
}

pub(crate) fn system_icon_dimensions(dpi: u32, small: bool) -> (i32, i32) {
    let effective_dpi = if dpi == 0 { 96 } else { dpi };
    let (cx_metric, cy_metric) = if small {
        (SM_CXSMICON, SM_CYSMICON)
    } else {
        (SM_CXICON, SM_CYICON)
    };
    let cx = unsafe { GetSystemMetricsForDpi(cx_metric, effective_dpi) };
    let cy = unsafe { GetSystemMetricsForDpi(cy_metric, effective_dpi) };
    if cx > 0 && cy > 0 {
        (cx, cy)
    } else {
        let base = if small { 16 } else { 32 };
        let scaled = ((base * effective_dpi as i32) + 48) / 96;
        (scaled.max(16), scaled.max(16))
    }
}

pub(crate) fn load_zedone_icon(width: i32, height: i32) -> Result<HICON, String> {
    let width = width.max(1);
    let height = height.max(1);
    unsafe {
        if let Ok(module) = GetModuleHandleW(None) {
            let hinstance: HINSTANCE = module.into();
            if let Ok(handle) = LoadImageW(
                Some(hinstance),
                PCWSTR(usize::from(ZEDONE_ICON_RESOURCE_ID) as *const u16),
                IMAGE_ICON,
                width,
                height,
                LR_DEFAULTCOLOR,
            ) && !handle.0.is_null()
            {
                return Ok(HICON(handle.0));
            }
        }
        let frame = select_ico_frame(ZEDONE_ICO_BYTES, width, height)?;
        CreateIconFromResourceEx(
            frame,
            true,
            ICON_RESOURCE_VERSION,
            width,
            height,
            LR_DEFAULTCOLOR,
        )
        .map_err(|e| format!("create_icon_from_resource: {e}"))
    }
}

pub(crate) fn load_zedone_icon_for_dpi(dpi: u32, small: bool) -> Result<HICON, String> {
    let (width, height) = system_icon_dimensions(dpi, small);
    load_zedone_icon(width, height)
}

impl NativeTrayIcon {
    pub fn create(hwnd: HWND, tooltip: &str) -> Result<Self, String> {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let hicon = load_zedone_icon_for_dpi(dpi, true)?;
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

    pub fn update_dpi(&mut self, dpi: u32) -> Result<(), String> {
        let new_icon = load_zedone_icon_for_dpi(dpi, true)?;
        let old_icon = std::mem::replace(&mut self.hicon, new_icon);
        if self.added {
            let mut data = self.notify_data();
            data.uFlags = NIF_ICON;
            data.hIcon = self.hicon;
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
            }
        }
        if !old_icon.0.is_null() {
            unsafe {
                let _ = DestroyIcon(old_icon);
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_ico_contains_standard_and_hidpi_frames() {
        let count = usize::from(u16::from_le_bytes([
            ZEDONE_ICO_BYTES[4],
            ZEDONE_ICO_BYTES[5],
        ]));
        assert_eq!(count, 9);
        for size in [16, 20, 24, 32, 40, 48, 64, 128, 256] {
            let frame = select_ico_frame(ZEDONE_ICO_BYTES, size, size).unwrap();
            assert!(!frame.is_empty());
        }
    }

    #[test]
    fn loads_native_brand_icons_across_dpi_scales() {
        for dpi in [96u32, 120, 144, 192] {
            for small in [true, false] {
                let icon = load_zedone_icon_for_dpi(dpi, small).unwrap();
                assert!(!icon.0.is_null());
                unsafe {
                    let _ = DestroyIcon(icon);
                }
            }
        }
    }
}
