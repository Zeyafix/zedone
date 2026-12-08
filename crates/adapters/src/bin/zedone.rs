use std::{
    io::{Read, Write},
    path::Path,
};
use zedone_adapters::Service;
use zedone_core::{
    error::{CommandError, ErrorCode},
    wire::CommandResponse,
};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if std::env::args().nth(1).as_deref() == Some("--listen") {
        match listen().await {
            Ok(()) => return,
            Err(code) => {
                let _: Result<_, _> = serde_json::to_writer(
                    std::io::stdout(),
                    &CommandResponse::<serde_json::Value>::from(Err(CommandError { code })),
                );
                std::process::exit(1);
            }
        }
    }
    let response = run()
        .await
        .unwrap_or_else(|code| Err(CommandError { code }).into());
    if serde_json::to_writer(std::io::stdout(), &response).is_err()
        || std::io::stdout().write_all(b"\n").is_err()
    {
        std::process::exit(2);
    }
    if matches!(response, CommandResponse::Error(_)) {
        std::process::exit(1);
    }
}

async fn run() -> Result<CommandResponse<serde_json::Value>, ErrorCode> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| {
        matches!(
            a.as_str(),
            "--maintenance"
                | "--maintenance-endpoint"
                | "--cleanup"
                | "--cleanup-endpoint"
                | "--setup-endpoint"
        )
    }) {
        return maintenance(&args).await;
    }
    if args.first().map(String::as_str) == Some("--select-backup-folder") {
        return select_backup_folder(&args).await;
    }
    if args.first().map(String::as_str) == Some("--endpoint") {
        return remote(&args).await;
    }
    if args.len() != 6
        || args[0] != "--database"
        || args[2] != "--key-file"
        || args[4] != "--operation"
    {
        return Err(ErrorCode::InvalidRequest);
    }
    if !Path::new(&args[1]).is_file() {
        return Err(ErrorCode::Unavailable);
    }
    let mut key = String::new();
    std::fs::File::open(&args[3])
        .map_err(|_| ErrorCode::AccessDenied)?
        .take(66)
        .read_to_string(&mut key)
        .map_err(|_| ErrorCode::AccessDenied)?;
    let mut body = Vec::new();
    std::io::stdin()
        .take((zedone_adapters::request_limit(&args[5]) + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|_| ErrorCode::InvalidRequest)?;
    let storage = zedone_storage::Storage::open(&args[1])
        .await
        .map_err(|e| CommandError::from(e).code)?;
    let mut service = Service::new(storage.clone());
    if args[5] == "updates.execute" {
        service = service.with_updates(
            zedone_adapters::updates::package_build(),
            std::sync::Arc::new(zedone_adapters::updates::GitHub),
        );
    }
    let response = service
        .dispatch(&args[5], &body, key.trim_end_matches(['\r', '\n']))
        .await;
    if args[5] == "updates.execute" {
        service.settle_updates().await;
    }
    if !args[5].starts_with("backups.") && !args[5].starts_with("archive.upload.") {
        service.flush_daily_backups().await;
    }
    let _ = service.storage_shutdown().await;
    Ok(response)
}

async fn maintenance(args: &[String]) -> Result<CommandResponse<serde_json::Value>, ErrorCode> {
    let cleanup = args.first().is_some_and(|a| a.starts_with("--cleanup"));
    let operation = if args.first().is_some_and(|a| a == "--setup-endpoint") {
        "installation.setup"
    } else if cleanup {
        "installation.cleanup"
    } else {
        "maintenance.execute"
    };
    let (key_path, endpoint, database) = if args.len() == 5
        && matches!(
            args[0].as_str(),
            "--maintenance-endpoint" | "--cleanup-endpoint" | "--setup-endpoint"
        )
        && args[2] == "--key-file"
        && args[4] == "--stdin"
    {
        (&args[3], Some(&args[1]), None)
    } else if args.len() == 6
        && matches!(args[0].as_str(), "--maintenance" | "--cleanup")
        && args[1] == "--database"
        && args[3] == "--key-file"
        && args[5] == "--stdin"
    {
        (&args[4], None, Some(&args[2]))
    } else {
        return Err(ErrorCode::InvalidRequest);
    };
    let mut material = Vec::new();
    std::fs::File::open(key_path)
        .map_err(|_| ErrorCode::AccessDenied)?
        .take(4097)
        .read_to_end(&mut material)
        .map_err(|_| ErrorCode::AccessDenied)?;
    if material.len() > 4096 {
        return Err(ErrorCode::AccessDenied);
    }
    let key = if let Ok(session) =
        serde_json::from_slice::<zedone_storage::emergency::LocalSession>(&material)
    {
        session.key
    } else {
        std::str::from_utf8(&material)
            .map_err(|_| ErrorCode::AccessDenied)?
            .trim_end_matches(['\r', '\n'])
            .to_owned()
    };
    let mut body = Vec::new();
    std::io::stdin()
        .take(crate_limit())
        .read_to_end(&mut body)
        .map_err(|_| ErrorCode::InvalidRequest)?;
    if let Some(endpoint) = endpoint {
        return zedone_adapters::network::local_command_for(endpoint, operation, &key, &body).await;
    }
    let path = std::path::PathBuf::from(database.ok_or(ErrorCode::InvalidRequest)?);
    let mut control = path.as_os_str().to_owned();
    control.push(".maintenance");
    if !path.is_file()
        && (!cleanup
            || !std::path::PathBuf::from(control)
                .join("owner.json")
                .is_file())
    {
        return Err(ErrorCode::Unavailable);
    }
    let (service, failure) = match zedone_storage::Storage::open(&path).await {
        Ok(db) => (Some(Service::new(db)), None),
        Err(error) => (None, Some(format!("{error}"))),
    };
    #[cfg(windows)]
    let namespace = if cleanup {
        zedone_adapters::device_host::existing_namespace(
            path.parent().ok_or(ErrorCode::Unavailable)?,
        )?
    } else {
        None
    };
    let controller =
        zedone_adapters::maintenance::Maintenance::open(path.clone(), service, failure)
            .await
            .map_err(|e| e.code)?;
    #[cfg(windows)]
    if let Some(namespace) = namespace {
        let store = zedone_adapters::secrets::windows::WindowsSecrets::new(
            namespace,
            &path
                .parent()
                .ok_or(ErrorCode::Unavailable)?
                .join("host-locks"),
        );
        controller.register_cleanup_secrets(std::sync::Arc::new(
            zedone_adapters::maintenance::SecretCleaner::new(namespace, store),
        ));
    }
    let result = controller.dispatch(operation, &body, &key).await;
    let _ = controller.shutdown().await;
    Ok(result)
}
fn crate_limit() -> u64 {
    (zedone_adapters::MAX_REQUEST_BYTES + 1) as u64
}

fn read_key(path: &str) -> Result<String, ErrorCode> {
    let mut value = String::new();
    std::fs::File::open(path)
        .map_err(|_| ErrorCode::AccessDenied)?
        .take(66)
        .read_to_string(&mut value)
        .map_err(|_| ErrorCode::AccessDenied)?;
    Ok(value.trim_end_matches(['\r', '\n']).to_owned())
}
async fn remote(args: &[String]) -> Result<CommandResponse<serde_json::Value>, ErrorCode> {
    if args.len() != 8
        || args[2] != "--pin-file"
        || args[4] != "--key-file"
        || args[6] != "--operation"
    {
        return Err(ErrorCode::InvalidRequest);
    }
    let decode = |text: String| -> Result<[u8; 32], ErrorCode> {
        if text.len() != 64 {
            return Err(ErrorCode::InvalidRequest);
        }
        let mut value = [0; 32];
        for (i, pair) in text.as_bytes().as_chunks::<2>().0.iter().enumerate() {
            value[i] = u8::from_str_radix(
                std::str::from_utf8(pair).map_err(|_| ErrorCode::InvalidRequest)?,
                16,
            )
            .map_err(|_| ErrorCode::InvalidRequest)?;
        }
        Ok(value)
    };
    let pin = zedone_adapters::channel::Fingerprint(decode(read_key(&args[3])?)?);
    let key = zedone_adapters::secrets::Secret::new(decode(read_key(&args[5])?)?.to_vec());
    let operation = &args[7];
    if operation.is_empty()
        || !operation
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c == b'.' || c == b'_')
    {
        return Err(ErrorCode::InvalidRequest);
    }
    let mut body = zedone_adapters::secrets::Secret::new(Vec::new());
    std::io::stdin()
        .take((zedone_adapters::request_limit(operation) + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|_| ErrorCode::InvalidRequest)?;
    let kind = if operation.starts_with("session.")
        || operation.starts_with("offer.")
        || operation.starts_with("exchange.")
    {
        "host"
    } else {
        "commands"
    };
    zedone_adapters::network::command(
        args[1].parse().map_err(|_| ErrorCode::InvalidRequest)?,
        pin,
        &format!("/v1/{kind}/{operation}"),
        &key,
        &body,
    )
    .await
}
async fn listen() -> Result<(), ErrorCode> {
    #[cfg(not(windows))]
    return Err(ErrorCode::Unavailable);
    #[cfg(windows)]
    {
        let args: Vec<_> = std::env::args().skip(1).collect();
        if args.len() != 6
            || args[0] != "--listen"
            || args[2] != "--database"
            || args[4] != "--key-file"
        {
            return Err(ErrorCode::InvalidRequest);
        }
        let path = Path::new(&args[3]);
        if !path.is_file() {
            return Err(ErrorCode::Unavailable);
        }
        let directory = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let namespace = zedone_adapters::device_host::namespace(directory)?;
        let store = zedone_adapters::secrets::windows::WindowsSecrets::new(namespace, directory);
        let storage = zedone_storage::Storage::open(path)
            .await
            .map_err(|_| ErrorCode::Unavailable)?;
        let _ = storage.cleanup_incomplete_uploads().await;
        storage
            .recover_editing_sessions()
            .await
            .map_err(|_| ErrorCode::Unavailable)?;
        let host = std::sync::Arc::new(zedone_adapters::device_host::DeviceHost::new(
            Service::new(storage.clone()).with_daily_backups(),
            store,
        ));
        let (listener, pin) = host
            .start(
                args[1].parse().map_err(|_| ErrorCode::InvalidRequest)?,
                &read_key(&args[5])?,
            )
            .await?;
        let _automatic = zedone_adapters::device_control::Controller::new(host.clone())
            .with_automatic(std::path::PathBuf::from(&args[5]));
        let output = serde_json::json!({"address":listener.address,"pin":pin.0.iter().map(|b|format!("{b:02x}")).collect::<String>()});
        serde_json::to_writer(std::io::stdout(), &output).map_err(|_| ErrorCode::Unavailable)?;
        std::io::stdout()
            .write_all(b"\n")
            .and_then(|_| std::io::stdout().flush())
            .map_err(|_| ErrorCode::Unavailable)?;
        let _ = tokio::signal::ctrl_c().await;
        listener.shutdown().await;
        let _ = storage.shutdown().await;
        Ok(())
    }
}

async fn select_backup_folder(
    args: &[String],
) -> Result<CommandResponse<serde_json::Value>, ErrorCode> {
    if args.len() != 9
        || args[1] != "--database"
        || args[3] != "--key-file"
        || args[5] != "--mode"
        || args[7] != "--folder"
        || !matches!(args[6].as_str(), "read" | "manage")
    {
        return Err(ErrorCode::InvalidRequest);
    }
    if !Path::new(&args[2]).is_file() {
        return Err(ErrorCode::Unavailable);
    }
    let key = read_key(&args[4])?;
    let db = zedone_storage::Storage::open(&args[2])
        .await
        .map_err(|e| CommandError::from(e).code)?;
    let service = Service::new(db.clone());
    let result = service
        .select_backup_folder(
            &key,
            if args[8] == "default" {
                None
            } else {
                Some(args[8].clone())
            },
            args[6] == "manage",
        )
        .await;
    let _ = db.shutdown().await;
    let response = result.and_then(|folder| {
        Ok(zedone_core::replay::Execution {
            result: serde_json::to_value(folder).map_err(|_| CommandError {
                code: ErrorCode::Unavailable,
            })?,
            replayed: false,
        })
    });
    Ok(response.into())
}
