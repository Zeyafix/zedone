use crate::{
    desktop,
    instance::{Instance, InstanceError},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};
pub mod cleanup;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub app_id: String,
    pub name: String,
    pub directory: String,
    pub http_port: u16,
}

#[derive(Serialize)]
pub struct Package {
    pub channel: String,
    pub version: String,
    pub identity: Channel,
}

pub fn package() -> desktop::Result<Option<Package>> {
    parse_package(
        env!("ZEDONE_PACKAGE_CHANNEL"),
        env!("ZEDONE_PACKAGE_VERSION"),
    )
}

pub fn parse_package(channel: &str, version: &str) -> desktop::Result<Option<Package>> {
    if channel.is_empty() && version.is_empty() {
        return Ok(None);
    }
    let parts: Vec<_> = version.split('.').collect();
    if parts.len() != 4
        || parts.iter().any(|part| {
            part.parse::<u16>().is_err()
                || part.len() > 1 && part.starts_with('0')
                || !part.bytes().all(|b| b.is_ascii_digit())
        })
    {
        return Err("expected a four-component package version".into());
    }
    let mut channels: BTreeMap<String, Channel> =
        serde_json::from_str(include_str!("../../../packaging/windows/channels.json"))?;
    let identity = channels.remove(channel).ok_or("unknown package channel")?;
    Ok(Some(Package {
        channel: channel.to_owned(),
        version: version.to_owned(),
        identity,
    }))
}

pub fn data_directory(local_app_data: &Path, package: &Package) -> desktop::Result<PathBuf> {
    if !local_app_data.is_absolute() {
        return Err("LOCALAPPDATA must be an absolute path".into());
    }
    Ok(local_app_data
        .join("ZeDone")
        .join(&package.identity.directory))
}

pub fn backup_directory(executable: &Path) -> desktop::Result<PathBuf> {
    if !executable.is_absolute() {
        return Err("application executable must be an absolute path".into());
    }
    let directory = executable
        .parent()
        .ok_or("executable directory unavailable")?;
    Ok(std::fs::canonicalize(directory)?.join("Backups"))
}

pub fn arguments(
    args: &[OsString],
    package: &Package,
    local_app_data: &Path,
) -> desktop::Result<Vec<OsString>> {
    let valid = cleanup::valid_arguments(args)
        || args.is_empty()
        || args.len() == 1
            && ["--installation-info", "--prepare-update"]
                .iter()
                .any(|v| args[0] == *v)
        || [2, 4].contains(&args.len())
            && args[0] == "--control"
            && ["status", "open", "stop"].iter().any(|v| args[1] == *v)
            && (args.len() == 2 || args[2] == "--key-file");
    if !valid {
        return Err("installed builds use their own channel directory; expected --control status|open|stop [--key-file PATH]".into());
    }
    let mut result = vec![
        OsString::from("--data-directory"),
        data_directory(local_app_data, package)?.into_os_string(),
    ];
    result.extend_from_slice(args);
    Ok(result)
}

pub async fn prepare_update(directory: &Path) -> desktop::Result<()> {
    if !directory.exists() {
        return Ok(());
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let mut requested = false;
    loop {
        match Instance::acquire(directory) {
            Ok(instance) => {
                drop(instance);
                return Ok(());
            }
            Err(InstanceError::AlreadyRunning) => {
                if !requested {
                    desktop::control(directory, crate::application::Action::Stop, None).await?;
                    requested = true;
                }
            }
            Err(error) => return Err(error.into()),
        }
        if std::time::Instant::now() >= deadline {
            return Err(
                "ZeDone did not finish shutdown; retry installation after stopping it".into(),
            );
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub fn check_http_port(directory: &Path, package: &Package) -> desktop::Result<()> {
    crate::http_address::configure(directory, package.identity.http_port)
}
