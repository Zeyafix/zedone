#![allow(unsafe_code)]

pub mod accessibility;
pub mod dialogs;
pub mod editor;
pub mod renderer;
pub mod tray_icon;
pub mod window;

use std::{
    ffi::c_void,
    fs::File,
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, mpsc},
};

use windows::{
    Win32::{
        Foundation::{GlobalFree, HWND, LPARAM, WPARAM},
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_UNICODETEXT,
        },
        UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{IsWindow, PostMessageW, SW_SHOWNORMAL, WM_APP},
        },
    },
    core::{PCWSTR, w},
};
use zedone_core::{
    backup_catalog::BackupFolder,
    error::{CommandError, ErrorCode},
    installation_setup::{SetupCommand, SetupPhase},
    snapshots::MAX_ARCHIVE_BYTES,
    wire::CommandResponse,
};
use zedone_storage::client_state::ClientStateStore;
use zedone_ui::{DialogOutcome, HostBridge, HostCredential, HostSessionState, random_command_id};

use crate::{Session, Shell, application::Browser, desktop};

pub const WM_ZEDONE_HOST_READY: u32 = WM_APP + 20;
pub const WM_ZEDONE_HOST_SHOW: u32 = WM_APP + 21;
pub const WM_ZEDONE_HOST_HIDE: u32 = WM_APP + 22;
pub const WM_ZEDONE_HOST_CLOSING: u32 = WM_APP + 23;
pub const WM_ZEDONE_HOST_FINISHED: u32 = WM_APP + 24;

pub fn run(directory: PathBuf, show_window: bool) -> desktop::Result<()> {
    window::run(directory, show_window)
}

pub struct NativeWindowOpener {
    hwnd: isize,
}

impl NativeWindowOpener {
    pub fn new(hwnd: isize) -> Self {
        Self { hwnd }
    }
}

impl Browser for NativeWindowOpener {
    fn open(&self, _url: &str) -> std::io::Result<()> {
        if self.hwnd == 0 {
            return Err(std::io::Error::other("native window unavailable"));
        }
        let handle = HWND(self.hwnd as *mut c_void);
        unsafe {
            if !IsWindow(Some(handle)).as_bool() {
                return Err(std::io::Error::other("native window closed"));
            }
            PostMessageW(Some(handle), WM_ZEDONE_HOST_SHOW, WPARAM(0), LPARAM(0))
                .map_err(|_| std::io::Error::other("native window message failed"))
        }
    }
}

pub struct ShellHostBridge {
    shell: Arc<Shell>,
    runtime: tokio::runtime::Handle,
    owner_hwnd: Option<isize>,
}

impl ShellHostBridge {
    pub fn new(
        shell: Arc<Shell>,
        runtime: tokio::runtime::Handle,
        owner_hwnd: Option<isize>,
    ) -> Self {
        Self {
            shell,
            runtime,
            owner_hwnd,
        }
    }

    fn run_on_worker<T, F>(&self, future: F) -> Result<T, CommandError>
    where
        T: Send + 'static,
        F: std::future::Future<Output = T> + Send + 'static,
    {
        let (tx, rx) = mpsc::sync_channel(1);
        self.runtime.spawn(async move {
            let value = future.await;
            let _ = tx.send(value);
        });
        rx.recv().map_err(|_| CommandError {
            code: ErrorCode::Unavailable,
        })
    }
}

impl HostBridge for ShellHostBridge {
    fn session_state(&self) -> HostSessionState {
        match self.shell.session() {
            Session::Unconfigured => HostSessionState::Unconfigured,
            Session::Unavailable => HostSessionState::Unavailable {
                reason: "Локальное хранилище или конфигурация недоступны".to_owned(),
            },
            Session::Configured { credential } => {
                let scope = self.shell.client_scope(&credential.subject).ok();
                HostSessionState::Configured {
                    credential: HostCredential {
                        subject: credential.subject,
                        key: credential.key,
                    },
                    scope,
                }
            }
        }
    }

    fn client_state_store(&self) -> Option<ClientStateStore> {
        self.shell.client_state_store().ok()
    }

    fn bootstrap_local_access(&self) -> Result<HostCredential, CommandError> {
        let Some(owner) = self.shell.maintenance_session() else {
            return Err(CommandError {
                code: ErrorCode::Unavailable,
            });
        };
        let client = self.shell.command_client();
        let owner_key = owner.key;
        self.run_on_worker(async move {
            let view = match client
                .execute(random_command_id(), SetupCommand::Inspect {}, &owner_key)
                .await
            {
                CommandResponse::Ok(ok) => ok.result,
                CommandResponse::Error(err) => return Err(err.error),
            };
            if view.phase == SetupPhase::Available {
                match client
                    .execute(
                        random_command_id(),
                        SetupCommand::Initialize {
                            expected: view.version,
                            confirmed: true,
                        },
                        &owner_key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => {}
                    CommandResponse::Error(err) => return Err(err.error),
                }
            } else if view.phase != SetupPhase::Initialized {
                return Err(CommandError {
                    code: ErrorCode::Conflict,
                });
            }
            Ok(())
        })??;

        match self.shell.session() {
            Session::Configured { credential } => Ok(HostCredential {
                subject: credential.subject,
                key: credential.key,
            }),
            _ => Err(CommandError {
                code: ErrorCode::Unavailable,
            }),
        }
    }

    fn select_backup_folder(&self, key: &str) -> DialogOutcome<BackupFolder> {
        let path =
            match dialogs::select_folder(self.owner_hwnd, "ZeDone: выберите папку резервных копий")
            {
                Ok(Some(path)) => path,
                Ok(None) => return DialogOutcome::Cancelled,
                Err(_) => return DialogOutcome::Unavailable,
            };
        let Some(service) = self.shell.current_service() else {
            return DialogOutcome::Unavailable;
        };
        let key = key.to_owned();
        match self.run_on_worker(async move {
            service.select_backup_folder(&key, Some(path), true).await
        }) {
            Ok(Ok(folder)) => DialogOutcome::Selected(folder),
            _ => DialogOutcome::Unavailable,
        }
    }

    fn open_archive_file(&self) -> DialogOutcome<Vec<u8>> {
        let path = match dialogs::open_archive_file(self.owner_hwnd) {
            Ok(Some(path)) => path,
            Ok(None) => return DialogOutcome::Cancelled,
            Err(_) => return DialogOutcome::Unavailable,
        };
        let Ok(file) = File::open(&path) else {
            return DialogOutcome::Unavailable;
        };
        let mut bytes = Vec::new();
        if file
            .take((MAX_ARCHIVE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .is_err()
        {
            return DialogOutcome::Unavailable;
        }
        if bytes.is_empty() || bytes.len() > MAX_ARCHIVE_BYTES {
            return DialogOutcome::Unavailable;
        }
        DialogOutcome::Selected(bytes)
    }

    fn save_archive_file(&self, suggested_name: &str, bytes: &[u8]) -> DialogOutcome<String> {
        let path = match dialogs::save_archive_file(self.owner_hwnd, suggested_name) {
            Ok(Some(path)) => path,
            Ok(None) => return DialogOutcome::Cancelled,
            Err(_) => return DialogOutcome::Unavailable,
        };
        let Some(parent) = path.parent() else {
            return DialogOutcome::Unavailable;
        };
        let Ok(mut temp) = tempfile::NamedTempFile::new_in(parent) else {
            return DialogOutcome::Unavailable;
        };
        if temp.write_all(bytes).is_err() || temp.as_file().sync_all().is_err() {
            return DialogOutcome::Unavailable;
        }
        if temp.persist(&path).is_err() {
            return DialogOutcome::Unavailable;
        }
        DialogOutcome::Selected(path.to_string_lossy().into_owned())
    }

    fn request_hide_window(&self) {
        if let Some(raw) = self.owner_hwnd
            && raw != 0
        {
            let handle = HWND(raw as *mut c_void);
            unsafe {
                let _ = PostMessageW(Some(handle), WM_ZEDONE_HOST_HIDE, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn device_control(
        &self,
    ) -> Option<std::sync::Arc<dyn zedone_adapters::device_control::DeviceControl>> {
        self.shell.device_control()
    }

    fn copy_to_clipboard(&self, text: &str) -> bool {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len().saturating_mul(std::mem::size_of::<u16>());
        let owner = self
            .owner_hwnd
            .filter(|&raw| raw != 0)
            .map(|raw| HWND(raw as *mut c_void));
        unsafe {
            if OpenClipboard(owner).is_err() {
                return false;
            }
            let _ = EmptyClipboard();
            let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
                let _ = CloseClipboard();
                return false;
            };
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                let _ = GlobalFree(Some(hmem));
                let _ = CloseClipboard();
                return false;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hmem);
            let ok = SetClipboardData(
                u32::from(CF_UNICODETEXT.0),
                Some(windows::Win32::Foundation::HANDLE(hmem.0)),
            )
            .is_ok();
            if !ok {
                let _ = GlobalFree(Some(hmem));
            }
            let _ = CloseClipboard();
            ok
        }
    }

    fn open_external_url(&self, url: &str) -> bool {
        let Some(safe) = zedone_ui::safe_http_url(url) else {
            return false;
        };
        let wide: Vec<u16> = safe.encode_utf16().chain(std::iter::once(0)).collect();
        let owner = self
            .owner_hwnd
            .filter(|&raw| raw != 0)
            .map(|raw| HWND(raw as *mut c_void));
        let res = unsafe {
            ShellExecuteW(
                owner,
                w!("open"),
                PCWSTR(wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        (res.0 as isize) > 32
    }
}
