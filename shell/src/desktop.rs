use crate::{
    application::{Action, Application, Browser, SystemBrowser},
    instance::{Instance, InstanceError},
};
use serde::{Deserialize, Serialize};
use std::{io::Read, path::Path, sync::Arc, time::Duration};
use zedone_adapters::{
    channel::{Fingerprint, Identity},
    network::{self, SecureListener},
};
use zedone_core::wire::CommandResponse;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    pub address: std::net::SocketAddr,
    pub pin: [u8; 32],
}

pub fn read_key(path: &Path) -> Result<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(4097)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 4096 {
        return Err("invalid key file".into());
    }
    let key = if let Ok(session) =
        serde_json::from_slice::<zedone_storage::emergency::LocalSession>(&bytes)
    {
        session.key
    } else {
        std::str::from_utf8(&bytes)?
            .trim_end_matches(['\r', '\n'])
            .to_owned()
    };
    decode_key(&key)?;
    Ok(key)
}
pub fn owner_key(directory: &Path) -> Result<String> {
    read_key(&directory.join("zedone.sqlite.maintenance/owner.json"))
}
fn decode_key(key: &str) -> Result<Vec<u8>> {
    zedone_adapters::decode_key(key)
        .map(|bytes| bytes.to_vec())
        .map_err(|_| "invalid key".into())
}
pub async fn control(
    directory: &Path,
    action: Action,
    key_path: Option<&Path>,
) -> Result<serde_json::Value> {
    let mut bytes = Vec::new();
    std::fs::File::open(directory.join("zedone.instance.json"))?
        .take(4097)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 4096 {
        return Err("invalid discovery".into());
    }
    let endpoint: Endpoint = serde_json::from_slice(&bytes)?;
    if endpoint.address.ip() != std::net::Ipv4Addr::LOCALHOST || endpoint.address.port() == 0 {
        return Err("invalid control address".into());
    }
    let key = match key_path {
        Some(path) => read_key(path)?,
        None => owner_key(directory)?,
    };
    let response = network::command(
        endpoint.address,
        Fingerprint(endpoint.pin),
        "/v1/application",
        &decode_key(&key)?,
        &serde_json::to_vec(&crate::application::Request { action })?,
    )
    .await
    .map_err(|_| "application control unavailable")?;
    match response {
        CommandResponse::Ok(value) => Ok(value.result),
        CommandResponse::Error(_) => Err("application control denied or unavailable".into()),
    }
}

pub async fn try_control_arguments(args: &[std::ffi::OsString]) -> Result<bool> {
    if args.get(2).is_none_or(|value| value != "--control") {
        return Ok(false);
    }
    if ![4, 6].contains(&args.len()) || args[0] != "--data-directory" {
        return Err("invalid control arguments".into());
    }
    let action = match args[3].to_str() {
        Some("status") => Action::Status,
        Some("open") => Action::Open,
        Some("stop") => Action::Stop,
        _ => return Err("invalid action".into()),
    };
    let key = if args.len() == 6 {
        if args[4] != "--key-file" {
            return Err("invalid control arguments".into());
        }
        Some(Path::new(&args[5]))
    } else {
        None
    };
    let value = control(Path::new(&args[1]), action, key).await?;
    println!("{}", serde_json::to_string(&value)?);
    Ok(true)
}

pub async fn run_host(
    directory: &Path,
    instance: Instance,
    browser: Arc<dyn Browser>,
    open: bool,
    ready: impl FnOnce(Arc<Application>),
) -> Result<()> {
    run_host_internal(directory, instance, browser, open, false, ready, || async {
    })
    .await
}

pub async fn run_native_host<Fut>(
    directory: &Path,
    instance: Instance,
    opener: Arc<dyn Browser>,
    open: bool,
    ready: impl FnOnce(Arc<Application>),
    on_stopping: impl FnOnce() -> Fut,
) -> Result<()>
where
    Fut: std::future::Future<Output = ()>,
{
    run_host_internal(directory, instance, opener, open, true, ready, on_stopping).await
}

async fn run_host_internal<Fut>(
    directory: &Path,
    mut instance: Instance,
    browser: Arc<dyn Browser>,
    open: bool,
    native_agent_only: bool,
    ready: impl FnOnce(Arc<Application>),
    on_stopping: impl FnOnce() -> Fut,
) -> Result<()>
where
    Fut: std::future::Future<Output = ()>,
{
    let (backup_default, update_staging, update_installer_opt) =
        if let Some(package) = crate::installation::package()? {
            crate::installation::check_http_port(directory, &package)?;
            let exe = std::env::current_exe()?;
            let root = crate::installation::installation_root(&exe, &package)?;
            let staging = crate::installation::update_staging_directory(&root)?;
            #[cfg(windows)]
            let installer = Some(Arc::new(crate::installation::WindowsUpdateInstaller::new(
                Some(root),
                Some(package.channel),
                staging.clone(),
            )));
            #[cfg(not(windows))]
            let installer: Option<Arc<dyn zedone_adapters::updates::UpdateInstaller>> = None;
            (
                Some(crate::installation::backup_directory(&exe)?),
                Some(staging),
                installer,
            )
        } else {
            let staging = directory.join("updates-staging");
            #[cfg(windows)]
            let installer = Some(Arc::new(crate::installation::WindowsUpdateInstaller::new(
                None,
                None,
                staging.clone(),
            )));
            #[cfg(not(windows))]
            let installer: Option<Arc<dyn zedone_adapters::updates::UpdateInstaller>> = None;
            (None, Some(staging), installer)
        };
    let (listener, save_address) = crate::http_address::bind(directory).await?;
    #[cfg(windows)]
    let shell_installer = update_installer_opt
        .as_ref()
        .map(|i| i.clone() as Arc<dyn zedone_adapters::updates::UpdateInstaller>);
    #[cfg(not(windows))]
    let shell_installer = update_installer_opt;
    let shell = Arc::new(
        crate::open_shell_with_options(directory, backup_default, update_staging, shell_installer)
            .await,
    );
    #[cfg(windows)]
    if let (Some(installer), Some(service)) = (update_installer_opt, shell.current_service())
        && let Some(updates) = service.updates_handle()
    {
        installer.bind_updates(&updates);
    }
    let result: Result<()> = async {
        if shell.maintenance_session().is_none() { return Err("application owner session unavailable".into()); }
        let address = listener.local_addr()?;
        if save_address { crate::http_address::publish(directory,address.port())?; }
        let application = Application::new(shell.clone(),address,browser);
        let identity = Arc::new(Identity::ephemeral().map_err(|_|"control identity unavailable")?);
        let control = SecureListener::start("127.0.0.1:0".parse()?,identity.clone(),application.router()).await.map_err(|_|"control listener unavailable")?;
        if let Err(error) = instance.publish(directory,&Endpoint {address:control.address,pin:identity.fingerprint().0}) {
            control.shutdown().await;
            return Err(error.into());
        }
        println!("http://{address}");
        ready(application.clone());
        if open && let Ok(key) = owner_key(directory) && application.execute(Action::Open,&key).await.is_err() {
            if native_agent_only {
                eprintln!("ZeDone could not open the window; retry Open from tray or CLI");
            } else {
                eprintln!("ZeDone could not open the browser; use the printed address or retry Open");
            }
        }
        let signal_app = application.clone();
        let http_router = crate::web::agent_router(shell.clone(), address);
        let server = axum::serve(listener, http_router).with_graceful_shutdown(async move {
            tokio::select! { _=signal_app.stopped()=>(), _=tokio::signal::ctrl_c()=>signal_app.begin_shutdown() }
        });
        let stopped_app = application.clone();
        let serving = async { server.await };
        tokio::pin!(serving);
        let served: Result<()> = tokio::select! {
            result = &mut serving => result.map_err(Into::into),
            _ = stopped_app.stopped() => match tokio::time::timeout(Duration::from_secs(30),&mut serving).await {
                Ok(result)=>result.map_err(Into::into),Err(_)=>Err("HTTP shutdown exceeded its deadline".into())
            }
        };
        application.begin_shutdown();
        control.shutdown().await;
        served
    }.await;
    on_stopping().await;
    let stopped = shell
        .shutdown()
        .await
        .map_err(|_| "storage shutdown failed");
    result?;
    stopped?;
    drop(instance);
    Ok(())
}

pub async fn launch(
    directory: &Path,
    open: bool,
    ready: impl FnOnce(Arc<Application>),
) -> Result<()> {
    launch_with_browser(directory, Arc::new(SystemBrowser), open, ready).await
}

pub async fn launch_with_browser(
    directory: &Path,
    browser: Arc<dyn Browser>,
    open: bool,
    ready: impl FnOnce(Arc<Application>),
) -> Result<()> {
    launch_internal(directory, browser, open, false, ready, || async {}).await
}

pub async fn launch_native<Fut>(
    directory: &Path,
    opener: Arc<dyn Browser>,
    open: bool,
    ready: impl FnOnce(Arc<Application>),
    on_stopping: impl FnOnce() -> Fut,
) -> Result<()>
where
    Fut: std::future::Future<Output = ()>,
{
    launch_internal(directory, opener, open, true, ready, on_stopping).await
}

async fn launch_internal<Fut>(
    directory: &Path,
    browser: Arc<dyn Browser>,
    open: bool,
    native_agent_only: bool,
    ready: impl FnOnce(Arc<Application>),
    on_stopping: impl FnOnce() -> Fut,
) -> Result<()>
where
    Fut: std::future::Future<Output = ()>,
{
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut ready = Some(ready);
    let mut on_stopping = Some(on_stopping);
    loop {
        match Instance::acquire(directory) {
            Ok(instance) => {
                return run_host_internal(
                    directory,
                    instance,
                    browser,
                    open,
                    native_agent_only,
                    ready.take().expect("one launch"),
                    on_stopping.take().expect("one stop hook"),
                )
                .await;
            }
            Err(InstanceError::AlreadyRunning) => {
                if matches!(
                    tokio::time::timeout(
                        deadline.saturating_duration_since(std::time::Instant::now()),
                        control(
                            directory,
                            if open { Action::Open } else { Action::Status },
                            None
                        )
                    )
                    .await,
                    Ok(Ok(_))
                ) {
                    return Ok(());
                }
                if std::time::Instant::now() >= deadline {
                    return Err("existing ZeDone instance is unavailable".into());
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(error) => return Err(error.into()),
        }
    }
}
