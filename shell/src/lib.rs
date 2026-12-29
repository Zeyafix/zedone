#![deny(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::{io::Read, path::Path};
use zedone_adapters::Service;

#[cfg(target_os = "android")]
pub mod android_host;
#[cfg(not(target_os = "android"))]
pub mod application;
pub mod backup_folders;
pub mod client_state;
#[cfg(not(target_os = "android"))]
pub mod desktop;
#[cfg(not(target_os = "android"))]
mod http_address;
#[cfg(not(target_os = "android"))]
pub mod installation;
#[cfg(not(target_os = "android"))]
pub mod instance;
#[cfg(windows)]
pub mod tray;
#[cfg(not(target_os = "android"))]
pub mod web;
#[cfg(windows)]
pub mod windows_host;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LocalCredential {
    subject: String,
    key: String,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Session {
    Unconfigured,
    Unavailable,
    Configured { credential: LocalCredential },
}

pub struct Shell {
    pub service: Option<Service>,
    credential_path: std::path::PathBuf,
    pub devices: Option<std::sync::Arc<dyn zedone_adapters::device_control::DeviceControl>>,
    pub maintenance: Option<std::sync::Arc<zedone_adapters::maintenance::Maintenance>>,
    resumed_devices: std::sync::Mutex<
        Option<(
            u64,
            std::sync::Arc<dyn zedone_adapters::device_control::DeviceControl>,
        )>,
    >,
    #[cfg(not(target_os = "android"))]
    maintenance_listener: tokio::sync::Mutex<Option<zedone_adapters::maintenance::LocalListener>>,
}

impl Shell {
    pub async fn shutdown(&self) -> Result<(), zedone_core::error::CommandError> {
        #[cfg(not(target_os = "android"))]
        if let Some(listener) = self.maintenance_listener.lock().await.take() {
            listener.shutdown().await;
        }
        if let Some(maintenance) = &self.maintenance {
            return maintenance.shutdown().await;
        }
        if let Some(devices) = &self.devices {
            devices.shutdown().await;
        }
        if let Some(service) = &self.service {
            service.storage_shutdown().await?;
        }
        Ok(())
    }

    pub fn new(service: Option<Service>, credential_path: std::path::PathBuf) -> Self {
        #[cfg(windows)]
        let devices = service.as_ref().and_then(|service| {
            let directory = credential_path.parent()?;
            let namespace = zedone_adapters::device_host::namespace(directory).ok()?;
            let store = zedone_adapters::secrets::windows::WindowsSecrets::new(
                namespace,
                &directory.join("host-locks"),
            );
            Some(std::sync::Arc::new(
                zedone_adapters::device_control::Controller::new(std::sync::Arc::new(
                    zedone_adapters::device_host::DeviceHost::new(service.clone(), store),
                ))
                .with_automatic(credential_path.clone()),
            )
                as std::sync::Arc<
                    dyn zedone_adapters::device_control::DeviceControl,
                >)
        });
        #[cfg(not(windows))]
        let devices = None;
        Self {
            service,
            credential_path,
            devices,
            maintenance: None,
            resumed_devices: std::sync::Mutex::new(None),
            #[cfg(not(target_os = "android"))]
            maintenance_listener: tokio::sync::Mutex::new(None),
        }
    }

    pub fn current_service(&self) -> Option<Service> {
        match &self.maintenance {
            Some(value) => value.service(),
            None => self.service.clone(),
        }
    }
    pub fn maintenance_session(&self) -> Option<zedone_storage::emergency::LocalSession> {
        self.maintenance.as_ref()?.local_session().ok()
    }
    pub fn generation(&self) -> u64 {
        self.maintenance.as_ref().map_or(0, |m| m.generation())
    }
    pub fn device_control(
        &self,
    ) -> Option<std::sync::Arc<dyn zedone_adapters::device_control::DeviceControl>> {
        if self.maintenance.is_none() {
            return self.devices.clone();
        }
        #[cfg(windows)]
        {
            let generation = self.generation();
            let mut saved = self.resumed_devices.lock().ok()?;
            if let Some((prior, value)) = &*saved
                && *prior == generation
                && self.current_service().is_some()
            {
                return Some(value.clone());
            }
            let service = self.current_service()?;
            let directory = self.credential_path.parent()?;
            let namespace = zedone_adapters::device_host::namespace(directory).ok()?;
            register_cleanup_secrets(self.maintenance.as_ref()?, directory);
            let store = zedone_adapters::secrets::windows::WindowsSecrets::new(
                namespace,
                &directory.join("host-locks"),
            );
            let control = std::sync::Arc::new(
                zedone_adapters::device_control::Controller::new(std::sync::Arc::new(
                    zedone_adapters::device_host::DeviceHost::new(service, store),
                ))
                .with_automatic(self.credential_path.clone()),
            )
                as std::sync::Arc<dyn zedone_adapters::device_control::DeviceControl>;
            self.maintenance.as_ref()?.register_device(control.clone());
            *saved = Some((generation, control.clone()));
            Some(control)
        }
        #[cfg(not(windows))]
        {
            let _ = &self.resumed_devices;
            None
        }
    }
    pub fn command_client(&self) -> zedone_adapters::CommandClient {
        zedone_adapters::CommandClient::new(self.service.clone(), self.maintenance.clone())
    }

    pub async fn dispatch_json(&self, operation: &str, body: &[u8], key: &str) -> String {
        if zedone_adapters::is_maintenance_command(operation)
            && let Some(value) = &self.maintenance
        {
            return value.dispatch_json(operation, body, key).await;
        }
        if let Some(service) = self.current_service() {
            return service.dispatch_json(operation, body, key).await;
        }
        serde_json::to_string(
            &zedone_core::wire::CommandResponse::<serde_json::Value>::from(Err(
                zedone_core::error::CommandError {
                    code: zedone_core::error::ErrorCode::Unavailable,
                },
            )),
        )
        .expect("serializable error response")
    }

    pub async fn dispatch(
        &self,
        operation: &str,
        body: &[u8],
        key: &str,
    ) -> zedone_core::wire::CommandResponse<serde_json::Value> {
        if zedone_adapters::is_maintenance_command(operation)
            && let Some(value) = &self.maintenance
        {
            return value.dispatch(operation, body, key).await;
        }
        if let Some(service) = self.current_service() {
            return service.dispatch(operation, body, key).await;
        }
        Err(zedone_core::error::CommandError {
            code: zedone_core::error::ErrorCode::Unavailable,
        })
        .into()
    }

    pub fn session(&self) -> Session {
        if self.current_service().is_none() {
            return Session::Unavailable;
        }
        if let Some(maintenance) = &self.maintenance {
            match maintenance.setup_delivery_pending() {
                Ok(true) => return Session::Unconfigured,
                Ok(false) => {}
                Err(_) => return Session::Unavailable,
            }
        }
        let mut text = String::new();
        let mut file = match std::fs::File::open(&self.credential_path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Session::Unconfigured;
            }
            Err(_) => return Session::Unavailable,
        };
        if file.by_ref().take(4097).read_to_string(&mut text).is_err() || text.len() > 4096 {
            return Session::Unavailable;
        }
        let Ok(credential) = serde_json::from_str::<LocalCredential>(&text) else {
            return Session::Unavailable;
        };
        let hex = |value: &str, length| {
            value.len() == length
                && value
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        };
        if !hex(&credential.subject, 32) || !hex(&credential.key, 64) {
            return Session::Unavailable;
        }
        Session::Configured { credential }
    }
}

pub async fn open_shell(directory: &Path) -> Shell {
    open_shell_with_backup_default(directory, None).await
}

pub async fn open_shell_with_backup_default(
    directory: &Path,
    backup_default: Option<std::path::PathBuf>,
) -> Shell {
    open_shell_with_options(directory, backup_default, None, None).await
}

pub async fn open_shell_with_options(
    directory: &Path,
    backup_default: Option<std::path::PathBuf>,
    update_staging: Option<std::path::PathBuf>,
    update_installer: Option<std::sync::Arc<dyn zedone_adapters::updates::UpdateInstaller>>,
) -> Shell {
    let mut failure = None;
    let service = if std::fs::create_dir_all(directory).is_ok() {
        match zedone_storage::Storage::open_with_backup_default(
            directory.join("zedone.sqlite"),
            backup_default.clone(),
        )
        .await
        {
            Ok(storage) => {
                let _ = storage.cleanup_incomplete_uploads().await;
                match storage.recover_editing_sessions().await {
                    Ok(()) => {
                        let base = Service::new(storage).with_daily_backups();
                        let configured = if let Some(installer) = update_installer {
                            base.with_github_updates_in(update_staging, installer)
                        } else {
                            base.with_github_updates()
                        };
                        Some(configured)
                    }
                    Err(error) => {
                        failure = Some(format!("{error}"));
                        let _ = storage.shutdown().await;
                        None
                    }
                }
            }
            Err(error) => {
                failure = Some(format!("{error}"));
                None
            }
        }
    } else {
        None
    };
    let mut shell = Shell::new(service.clone(), directory.join("local-session.json"));
    match zedone_adapters::maintenance::Maintenance::open_with_backup_default(
        directory.join("zedone.sqlite"),
        service,
        failure,
        backup_default,
    )
    .await
    {
        Ok(controller) => {
            #[cfg(windows)]
            register_cleanup_secrets(&controller, directory);
            if let Some(device) = shell.devices.take() {
                controller.register_device(device.clone());
                *shell.resumed_devices.lock().expect("new lock") = Some((0, device));
            }
            #[cfg(not(target_os = "android"))]
            {
                *shell.maintenance_listener.get_mut() = controller.start_loopback().await.ok();
            }
            shell.maintenance = Some(controller);
        }
        Err(_) => {
            if let Some(devices) = shell.devices.take() {
                devices.shutdown().await;
            }
            if let Some(service) = shell.service.take() {
                let _ = service.storage_shutdown().await;
            }
        }
    }
    shell
}

#[cfg(windows)]
pub fn register_cleanup_secrets(
    controller: &zedone_adapters::maintenance::Maintenance,
    directory: &Path,
) {
    if let Ok(Some(namespace)) = zedone_adapters::device_host::existing_namespace(directory) {
        let store = zedone_adapters::secrets::windows::WindowsSecrets::new(
            namespace,
            &directory.join("host-locks"),
        );
        controller.register_cleanup_secrets(std::sync::Arc::new(
            zedone_adapters::maintenance::SecretCleaner::new(namespace, store),
        ));
    }
}
