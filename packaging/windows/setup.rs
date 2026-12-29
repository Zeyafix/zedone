#![forbid(unsafe_code)]
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf, Prefix},
    process::{Command, ExitCode, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

const PAYLOAD: &[u8] = include_bytes!(env!("ZEDONE_INNO_PAYLOAD"));

fn directory(path: &Path) -> io::Result<PathBuf> {
    let mut parts = path.components();
    if !matches!(parts.next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_)))
        || parts.next() != Some(Component::RootDir)
        || parts.count() == 0
        || path.components().any(|part| match part {
            Component::Normal(name) => {
                let name = name.to_string_lossy();
                name.ends_with([' ', '.']) || name.contains([':', '"'])
            }
            Component::ParentDir | Component::CurDir => true,
            _ => false,
        })
    {
        return Err(io::Error::other(
            "Choose an absolute directory on a local drive",
        ));
    }
    for ancestor in path.ancestors().filter(|path| path.has_root()) {
        match fs::symlink_metadata(ancestor) {
            Ok(metadata) if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 => {
                return Err(io::Error::other(
                    "The installation path contains a redirected directory",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound && ancestor == path => {}
            Err(error) => return Err(error),
        }
    }
    if !path.exists() {
        fs::create_dir(path)?;
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if fs::symlink_metadata(entry.path())?.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other(
                "The installation directory contains a redirected entry",
            ));
        }
    }
    Ok(path.to_owned())
}

fn run() -> Result<u8, Box<dyn std::error::Error>> {
    let mut selected = None;
    let mut options = Vec::new();
    let mut silent = false;
    let mut launch = false;
    for argument in std::env::args().skip(1) {
        let flag = argument.to_ascii_lowercase();
        if flag.starts_with("/dir=") {
            if selected.replace(argument[5..].to_owned()).is_some() {
                return Err("Specify one installation directory".into());
            }
        } else if flag == "/launch" {
            launch = true;
        } else if ["/silent", "/verysilent"].contains(&flag.as_str()) {
            silent = true;
            options.push(argument);
        } else if ["/suppressmsgboxes", "/norestart", "/log"].contains(&flag.as_str())
            || flag.starts_with("/lang=")
        {
            options.push(argument);
        } else if flag.starts_with("/log=") {
            return Err("Use /LOG to keep the installer log in the selected directory".into());
        } else {
            return Err(format!("Unsupported installer argument: {argument}").into());
        }
    }
    let selected = match selected {
        Some(path) => path,
        None if silent => return Err("Silent installation requires /DIR=absolute-directory".into()),
        None => {
            print!("ZeDone installation directory: ");
            io::stdout().flush()?;
            let mut path = String::new();
            io::stdin().read_line(&mut path)?;
            path.trim().trim_matches('"').to_owned()
        }
    };
    let root = directory(Path::new(&selected))?;
    let stage = root.join(format!(
        ".zedone-setup-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    ));
    fs::create_dir(&stage)?;
    let payload = stage.join("setup.exe");
    let result = (|| -> Result<u8, Box<dyn std::error::Error>> {
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&payload)?;
        output.write_all(PAYLOAD)?;
        drop(output);
        let mut command = Command::new(&payload);
        for name in ["TMP", "TEMP", "TMPDIR", "SQLITE_TMPDIR"] {
            command.env(name, &stage);
        }
        if let Some(index) = options
            .iter()
            .position(|option| option.eq_ignore_ascii_case("/LOG"))
        {
            options[index] = format!("/LOG={}", root.join("zedone-install.log").display());
        }
        let status = command
            .current_dir(&root)
            .env("ZEDONE_INSTALL_ROOT", &root)
            .arg(format!("/DIR={}", root.display()))
            .args(options)
            .status()?;
        Ok(status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .unwrap_or(1))
    })();
    let _ = fs::remove_file(&payload);
    let _ = fs::remove_dir(&stage);
    if launch && matches!(result, Ok(0)) {
        let app = root.join("zedone-desktop.exe");
        if let Ok(meta) = fs::symlink_metadata(&app)
            && meta.is_file()
            && meta.file_attributes() & 0x400 == 0
        {
            let _ = Command::new(&app)
                .current_dir(&root)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    }
    result
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("ZeDone installer: {error}");
            ExitCode::FAILURE
        }
    }
}
