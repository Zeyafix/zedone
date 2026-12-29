use serde::{Deserialize, Serialize};
use std::{io::Read, path::Path};

const FILE: &str = "zedone.http.json";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Address {
    port: u16,
}

pub(crate) fn configure(directory: &Path, port: u16) -> crate::desktop::Result<()> {
    let path = directory.join(FILE);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_file() => {
            let mut bytes = Vec::new();
            std::fs::File::open(path)?
                .take(129)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 128 || serde_json::from_slice::<Address>(&bytes)?.port != port {
                return Err(
                    "saved interface address differs from this channel; retain the configuration"
                        .into(),
                );
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(directory)?;
            publish(directory, port)?;
        }
        Ok(_) => return Err("invalid saved interface address".into()),
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

pub(crate) async fn bind(
    directory: &Path,
) -> crate::desktop::Result<(tokio::net::TcpListener, bool)> {
    let path = directory.join(FILE);
    let saved = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if !metadata.file_type().is_file() {
                return Err("invalid saved interface address".into());
            }
            let mut bytes = Vec::new();
            std::fs::File::open(&path)?
                .take(129)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 128 {
                return Err("invalid saved interface address".into());
            }
            let saved: Address = serde_json::from_slice(&bytes)?;
            if saved.port == 0 {
                return Err("invalid saved interface port".into());
            }
            Some(saved.port)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST,saved.unwrap_or(0))).await
        .map_err(|error|format!("Saved interface address is unavailable; retain its configuration and retry after releasing the port: {error}"))?;
    Ok((listener, saved.is_none()))
}

pub(crate) fn publish(directory: &Path, port: u16) -> crate::desktop::Result<()> {
    use std::io::Write;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(&serde_json::to_vec(&Address { port })?)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(directory.join(FILE))
        .map_err(|error| error.error)?;
    Ok(())
}
