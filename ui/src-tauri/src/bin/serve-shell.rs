#![forbid(unsafe_code)]
#[cfg(not(target_os = "android"))]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    if let Err(error) = run().await {
        #[cfg(not(target_os = "android"))]
        if matches!(
            error.downcast_ref::<zedone_shell::instance::InstanceError>(),
            Some(zedone_shell::instance::InstanceError::AlreadyRunning)
        ) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        let _ = error;
        eprintln!("ZeDone shell could not start");
        std::process::exit(1);
    }
}
#[cfg(not(target_os = "android"))]
async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if zedone_shell::desktop::try_control_arguments(&args)
        .await
        .map_err(|_| "application control failed")?
    {
        return Ok(());
    }
    if args.len() != 2 || args[0] != "--data-directory" {
        return Err("invalid arguments".into());
    }
    let directory = std::path::Path::new(&args[1]);
    #[cfg(not(target_os = "android"))]
    let _instance = zedone_shell::instance::Instance::acquire(directory)?;
    zedone_shell::desktop::run_host(
        directory,
        _instance,
        std::sync::Arc::new(zedone_shell::application::SystemBrowser),
        false,
        |_| {},
    )
    .await
    .map_err(|_| "application host failed")?;
    Ok(())
}

#[cfg(target_os = "android")]
fn main() {
    eprintln!("Desktop host is unavailable on Android");
    std::process::exit(1);
}
