#![deny(unsafe_code)]

#[cfg(windows)]
mod accessibility;
mod app;
#[cfg(windows)]
mod editor;
#[cfg(windows)]
mod renderer;
#[cfg(windows)]
mod window;

use std::path::PathBuf;
use zedone_native_ui::{Theme, WorkloadKind};

use crate::app::LaunchConfig;

fn parse_args() -> Result<LaunchConfig, String> {
    let mut data_dir = std::env::temp_dir().join("zedone-native-windows-prototype");
    let mut workload = WorkloadKind::K1;
    let mut archive = None;
    let mut initial_theme = Theme::Light;
    let mut bench_output = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                let value = args.next().ok_or("missing --data-dir value")?;
                data_dir = PathBuf::from(value);
            }
            "--workload" => {
                let value = args.next().ok_or("missing --workload value")?;
                workload = match value.as_str() {
                    "small" => WorkloadKind::Small,
                    "k1" => WorkloadKind::K1,
                    _ => return Err("invalid --workload (expected small|k1)".to_owned()),
                };
            }
            "--archive" => {
                let value = args.next().ok_or("missing --archive value")?;
                archive = Some(PathBuf::from(value));
            }
            "--theme" => {
                let value = args.next().ok_or("missing --theme value")?;
                initial_theme = match value.as_str() {
                    "light" => Theme::Light,
                    "dark" => Theme::Dark,
                    _ => return Err("invalid --theme (expected light|dark)".to_owned()),
                };
            }
            "--bench" => {
                let value = args.next().ok_or("missing --bench path")?;
                bench_output = Some(PathBuf::from(value));
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    Ok(LaunchConfig {
        data_dir,
        workload,
        archive,
        initial_theme,
        bench_output,
    })
}

fn main() {
    let config = match parse_args() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(2);
        }
    };
    #[cfg(windows)]
    {
        if let Err(err) = window::run(config) {
            eprintln!("prototype error: {err}");
            std::process::exit(1);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = config;
        eprintln!("zedone-native-windows requires Windows");
        std::process::exit(1);
    }
}
