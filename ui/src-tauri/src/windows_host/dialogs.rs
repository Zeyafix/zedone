#![allow(unsafe_code)]

use std::{ffi::c_void, path::PathBuf};

use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HWND},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT,
            FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileOpenDialog,
            IFileSaveDialog, SIGDN_FILESYSPATH,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};
use zedone_core::error::{CommandError, ErrorCode};

fn is_cancelled(error: &windows::core::Error) -> bool {
    error.code() == ERROR_CANCELLED.to_hresult()
}

fn unavailable() -> CommandError {
    CommandError {
        code: ErrorCode::Unavailable,
    }
}

fn owner_hwnd(owner: Option<isize>) -> Option<HWND> {
    owner
        .filter(|raw| *raw != 0)
        .map(|raw| HWND(raw as *mut c_void))
}

unsafe fn take_shell_path(raw: PWSTR) -> Option<PathBuf> {
    if raw.0.is_null() {
        return None;
    }
    let text = unsafe { raw.to_string().ok() };
    unsafe {
        CoTaskMemFree(Some(raw.0 as *const c_void));
    }
    text.filter(|value| !value.is_empty()).map(PathBuf::from)
}

fn with_sta_com<T, F>(work: F) -> Result<T, CommandError>
where
    F: FnOnce() -> Result<T, CommandError>,
{
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let should_uninit = hr.is_ok();
    let result = work();
    if should_uninit {
        unsafe {
            CoUninitialize();
        }
    }
    result
}

pub fn select_folder(owner: Option<isize>, title: &str) -> Result<Option<String>, CommandError> {
    let title = title.to_owned();
    with_sta_com(move || unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|_| unavailable())?;
        let current = dialog.GetOptions().map_err(|_| unavailable())?;
        dialog
            .SetOptions(current | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
            .map_err(|_| unavailable())?;
        let wide_title = HSTRING::from(title);
        dialog.SetTitle(&wide_title).map_err(|_| unavailable())?;
        match dialog.Show(owner_hwnd(owner)) {
            Ok(()) => {}
            Err(error) if is_cancelled(&error) => return Ok(None),
            Err(_) => return Err(unavailable()),
        }
        let item = dialog.GetResult().map_err(|_| unavailable())?;
        let display = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|_| unavailable())?;
        let Some(path) = take_shell_path(display) else {
            return Err(unavailable());
        };
        path.into_os_string()
            .into_string()
            .map(Some)
            .map_err(|_| unavailable())
    })
}

pub fn open_archive_file(owner: Option<isize>) -> Result<Option<PathBuf>, CommandError> {
    with_sta_com(move || unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|_| unavailable())?;
        let current = dialog.GetOptions().map_err(|_| unavailable())?;
        dialog
            .SetOptions(current | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
            .map_err(|_| unavailable())?;
        let title = HSTRING::from("ZeDone: выбрать архив пространства");
        dialog.SetTitle(&title).map_err(|_| unavailable())?;
        let filters = [
            COMDLG_FILTERSPEC {
                pszName: w!("Архив ZeDone (*.zedspace)"),
                pszSpec: w!("*.zedspace"),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("Все файлы (*.*)"),
                pszSpec: w!("*.*"),
            },
        ];
        dialog.SetFileTypes(&filters).map_err(|_| unavailable())?;
        dialog.SetFileTypeIndex(1).map_err(|_| unavailable())?;
        match dialog.Show(owner_hwnd(owner)) {
            Ok(()) => {}
            Err(error) if is_cancelled(&error) => return Ok(None),
            Err(_) => return Err(unavailable()),
        }
        let item = dialog.GetResult().map_err(|_| unavailable())?;
        let display = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|_| unavailable())?;
        take_shell_path(display).ok_or_else(unavailable).map(Some)
    })
}

pub fn save_archive_file(
    owner: Option<isize>,
    suggested_name: &str,
) -> Result<Option<PathBuf>, CommandError> {
    let suggested = sanitize_filename(suggested_name);
    with_sta_com(move || unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|_| unavailable())?;
        let current = dialog.GetOptions().map_err(|_| unavailable())?;
        dialog
            .SetOptions(current | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
            .map_err(|_| unavailable())?;
        let title = HSTRING::from("ZeDone: сохранить архив пространства");
        dialog.SetTitle(&title).map_err(|_| unavailable())?;
        let filters = [
            COMDLG_FILTERSPEC {
                pszName: w!("Архив ZeDone (*.zedspace)"),
                pszSpec: w!("*.zedspace"),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("Все файлы (*.*)"),
                pszSpec: w!("*.*"),
            },
        ];
        dialog.SetFileTypes(&filters).map_err(|_| unavailable())?;
        dialog.SetFileTypeIndex(1).map_err(|_| unavailable())?;
        dialog
            .SetDefaultExtension(w!("zedspace"))
            .map_err(|_| unavailable())?;
        let file_name = HSTRING::from(suggested);
        dialog
            .SetFileName(PCWSTR(file_name.as_ptr()))
            .map_err(|_| unavailable())?;
        match dialog.Show(owner_hwnd(owner)) {
            Ok(()) => {}
            Err(error) if is_cancelled(&error) => return Ok(None),
            Err(_) => return Err(unavailable()),
        }
        let item = dialog.GetResult().map_err(|_| unavailable())?;
        let display = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|_| unavailable())?;
        take_shell_path(display).ok_or_else(unavailable).map(Some)
    })
}

pub fn probe_com_dialogs_ready() -> Result<(), CommandError> {
    with_sta_com(|| unsafe {
        let open: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|_| unavailable())?;
        let current = open.GetOptions().map_err(|_| unavailable())?;
        open.SetOptions(current | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            .map_err(|_| unavailable())?;
        let save: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|_| unavailable())?;
        let save_opts = save.GetOptions().map_err(|_| unavailable())?;
        save.SetOptions(save_opts | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM)
            .map_err(|_| unavailable())?;
        save.SetDefaultExtension(w!("zedspace"))
            .map_err(|_| unavailable())?;
        Ok(())
    })
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "space.zedspace".to_owned()
    } else if trimmed.ends_with(".zedspace") {
        trimmed.to_owned()
    } else {
        format!("{trimmed}.zedspace")
    }
}
