#![forbid(unsafe_code)]

#[cfg(not(target_os = "android"))]
fn main() {
    if let Err(error) = run() {
        eprintln!("ZeDone could not start: {error}");
        std::process::exit(1);
    }
}
#[cfg(not(target_os = "android"))]
fn run() -> zedone_shell::desktop::Result<()> {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(package) = zedone_shell::installation::package()? {
        if args == ["--installation-info"] {
            println!("{}", serde_json::to_string(&package)?);
            return Ok(());
        }
        let local = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA unavailable")?;
        args =
            zedone_shell::installation::arguments(&args, &package, std::path::Path::new(&local))?;
        let directory = std::path::Path::new(&args[1]);
        if args.get(2).is_some_and(|value| value == "--prepare-update") {
            return tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(zedone_shell::installation::prepare_update(directory));
        }
    }
    if args
        .get(2)
        .and_then(|v| v.to_str())
        .is_some_and(|v| v.starts_with("--cleanup-"))
    {
        if args.first().is_none_or(|v| v != "--data-directory") {
            return Err("expected cleanup data directory".into());
        }
        return tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(zedone_shell::installation::cleanup::run(
                std::path::Path::new(&args[1]),
                &args[2..],
            ));
    }
    if args.get(2).is_some_and(|value| value == "--control") {
        return tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(zedone_shell::desktop::try_control_arguments(&args))
            .map(|_| ());
    }
    if args.len() != 2 || args[0] != "--data-directory" {
        return Err("expected --data-directory PATH".into());
    }
    let directory = std::path::PathBuf::from(&args[1]);
    #[cfg(windows)]
    return zedone_shell::tray::run(directory);
    #[cfg(not(windows))]
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(zedone_shell::desktop::launch(&directory, true, |_| {}))
}

#[cfg(target_os = "android")]
fn main() {
    eprintln!("Desktop host is unavailable on Android");
    std::process::exit(1);
}
