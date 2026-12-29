use crate::{
    desktop,
    instance::{Instance, InstanceError},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::Read,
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
        serde_json::from_str(include_str!("../../packaging/windows/channels.json"))?;
    let identity = channels.remove(channel).ok_or("unknown package channel")?;
    Ok(Some(Package {
        channel: channel.to_owned(),
        version: version.to_owned(),
        identity,
    }))
}

pub fn installation_root(executable: &Path, package: &Package) -> desktop::Result<PathBuf> {
    let root = executable_directory(executable)?;
    protected_entry(&root.join("installation.ini"), false)?;
    let mut marker = String::new();
    fs::File::open(root.join("installation.ini"))?
        .take(4097)
        .read_to_string(&mut marker)?;
    let mut channel = None;
    let mut version = None;
    let mut in_package = false;
    if marker.len() > 4096 {
        return Err("invalid installation marker".into());
    }
    for line in marker.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line.eq_ignore_ascii_case("[Package]");
        } else if in_package && let Some((key, value)) = line.split_once('=') {
            let entry = if key.eq_ignore_ascii_case("Channel") {
                &mut channel
            } else if key.eq_ignore_ascii_case("Version") {
                &mut version
            } else {
                continue;
            };
            if entry.replace(value.trim()).is_some() {
                return Err("duplicate field in installation marker".into());
            }
        }
    }
    if channel != Some(package.channel.as_str()) || version != Some(package.version.as_str()) {
        return Err("the installed executable does not match its installation marker".into());
    }
    Ok(root)
}

fn executable_directory(executable: &Path) -> desktop::Result<PathBuf> {
    if !executable.is_absolute() {
        return Err("application executable must be an absolute path".into());
    }
    let directory = executable
        .parent()
        .ok_or("executable directory unavailable")?;
    Ok(fs::canonicalize(directory)?)
}

fn protected_entry(path: &Path, directory: bool) -> desktop::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            #[cfg(windows)]
            let redirected = {
                use std::os::windows::fs::MetadataExt;
                metadata.file_attributes() & 0x400 != 0
            };
            #[cfg(not(windows))]
            let redirected = metadata.file_type().is_symlink();
            if redirected
                || if directory {
                    !metadata.is_dir()
                } else {
                    !metadata.is_file()
                }
            {
                return Err(format!("unexpected filesystem entry: {}", path.display()).into());
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub fn data_directory(installation_root: &Path) -> desktop::Result<PathBuf> {
    if !installation_root.is_absolute() {
        return Err("installation root must be an absolute path".into());
    }
    let data = installation_root.join("Data");
    protected_entry(&data, true)?;
    for name in [
        "zedone.sqlite",
        "zedone.sqlite-shm",
        "zedone.sqlite-wal",
        "zedone.sqlite.client-state",
        "zedone.sqlite.client-state-shm",
        "zedone.sqlite.client-state-wal",
        "zedone.sqlite.client-state-journal",
        "zedone.http.json",
        "zedone.package.ini",
        "zedone.instance.lock",
        "zedone.update.lock",
        "local-session.json",
        "host-namespace-v1",
    ] {
        protected_entry(&data.join(name), false)?;
    }
    for name in ["zedone.sqlite.maintenance", "host-locks"] {
        protected_entry(&data.join(name), true)?;
    }
    Ok(data)
}

pub fn backup_directory(executable: &Path) -> desktop::Result<PathBuf> {
    let backups = executable_directory(executable)?.join("Backups");
    protected_entry(&backups, true)?;
    Ok(backups)
}

#[cfg(windows)]
pub fn scoped_process(
    executable: &Path,
    installation_root: &Path,
    args: &[OsString],
) -> desktop::Result<Option<std::process::ExitStatus>> {
    let temp = installation_root.join("Temp");
    protected_entry(&temp, true)?;
    fs::create_dir_all(&temp)?;
    let variables = ["TMP", "TEMP", "TMPDIR", "SQLITE_TMPDIR"];
    if variables
        .iter()
        .all(|name| std::env::var_os(name).as_deref() == Some(temp.as_os_str()))
    {
        return Ok(None);
    }
    let mut command = std::process::Command::new(executable);
    command.current_dir(installation_root).args(args);
    for name in variables {
        command.env(name, &temp);
    }
    Ok(Some(command.status()?))
}

pub fn arguments(args: &[OsString], installation_root: &Path) -> desktop::Result<Vec<OsString>> {
    let valid = cleanup::valid_arguments(args)
        || args.is_empty()
        || args == ["--prepare-update"]
        || args == ["--no-browser"]
        || [2, 4].contains(&args.len())
            && args[0] == "--control"
            && ["status", "open", "stop"].iter().any(|v| args[1] == *v)
            && (args.len() == 2 || args[2] == "--key-file");
    if !valid {
        return Err("installed builds use the selected installation directory".into());
    }
    let mut result = vec![
        OsString::from("--data-directory"),
        data_directory(installation_root)?.into_os_string(),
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

pub fn update_staging_directory(installation_root: &Path) -> desktop::Result<PathBuf> {
    if !installation_root.is_absolute() {
        return Err("installation root must be an absolute path".into());
    }
    let temp = installation_root.join("Temp");
    protected_entry(&temp, true)?;
    fs::create_dir_all(&temp)?;
    let updates = temp.join("updates");
    protected_entry(&updates, true)?;
    fs::create_dir_all(&updates)?;
    Ok(updates)
}

pub fn build_windows_installer_args(installation_root: &Path) -> Vec<OsString> {
    vec![
        OsString::from("/VERYSILENT"),
        OsString::from("/SUPPRESSMSGBOXES"),
        OsString::from("/NORESTART"),
        OsString::from(format!("/DIR={}", installation_root.display())),
        OsString::from("/LAUNCH"),
    ]
}

#[cfg(windows)]
pub struct WindowsUpdateInstaller {
    installation_root: Option<PathBuf>,
    package_channel: Option<String>,
    staging_dir: PathBuf,
    updates: std::sync::OnceLock<std::sync::Weak<zedone_adapters::updates::Updates>>,
}

#[cfg(windows)]
impl WindowsUpdateInstaller {
    pub fn new(
        installation_root: Option<PathBuf>,
        package_channel: Option<String>,
        staging_dir: PathBuf,
    ) -> Self {
        Self {
            installation_root,
            package_channel,
            staging_dir,
            updates: std::sync::OnceLock::new(),
        }
    }

    pub fn bind_updates(&self, updates: &std::sync::Arc<zedone_adapters::updates::Updates>) {
        let _ = self.updates.set(std::sync::Arc::downgrade(updates));
    }

    pub fn validate_handoff(
        &self,
        prepared: &zedone_adapters::updates::PreparedInstall,
    ) -> Result<PathBuf, zedone_core::updates::UpdateFailure> {
        use zedone_core::updates::{UpdateFailure, UpdateTarget};
        if prepared.target != UpdateTarget::WindowsX64 {
            return Err(UpdateFailure::TargetMismatch);
        }
        let Some(root) = self.installation_root.as_ref() else {
            return Err(UpdateFailure::InstallFailed);
        };
        if self.package_channel.as_deref() != Some(prepared.channel.as_str()) {
            return Err(UpdateFailure::ChannelMismatch);
        }
        if prepared.path.parent() != Some(self.staging_dir.as_path())
            || prepared.path.file_name().and_then(|n| n.to_str()) != Some(prepared.file.as_str())
        {
            return Err(UpdateFailure::TargetMismatch);
        }
        zedone_adapters::updates::verify::verify_file_sha256_and_size(
            &prepared.path,
            prepared.bytes,
            &prepared.sha256,
        )?;
        Ok(root.clone())
    }
}

#[cfg(windows)]
impl zedone_adapters::updates::UpdateInstaller for WindowsUpdateInstaller {
    fn install(
        &self,
        prepared: zedone_adapters::updates::PreparedInstall,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = zedone_adapters::updates::InstallOutcome> + Send + '_>,
    > {
        Box::pin(async move {
            use std::process::{Command, Stdio};
            use zedone_adapters::updates::InstallOutcome;
            use zedone_core::updates::UpdateFailure;

            let root = match self.validate_handoff(&prepared) {
                Ok(root) => root,
                Err(reason) => return InstallOutcome::Failed(reason),
            };
            let args = build_windows_installer_args(&root);
            let child = Command::new(&prepared.path)
                .current_dir(&root)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            let mut child = match child {
                Ok(child) => child,
                Err(_) => return InstallOutcome::Failed(UpdateFailure::InstallFailed),
            };
            if let Some(weak) = self.updates.get().cloned() {
                let job_id = prepared.job_id;
                tokio::spawn(async move {
                    let exited_ok = tokio::task::spawn_blocking(move || {
                        child.wait().is_ok_and(|status| status.success())
                    })
                    .await
                    .unwrap_or(false);
                    if !exited_ok && let Some(updates) = weak.upgrade() {
                        updates
                            .report_install_outcome(
                                Some(job_id),
                                InstallOutcome::Failed(UpdateFailure::InstallFailed),
                            )
                            .await;
                    }
                });
            }
            InstallOutcome::Started
        })
    }
}
