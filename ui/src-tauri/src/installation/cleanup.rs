use crate::desktop;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zedone_adapters::{Service, maintenance::Maintenance};
use zedone_core::{
    installation_cleanup::{CleanupCommand, CleanupPhase, CleanupSelection, CleanupView},
    replay::StateVersion,
    wire::CommandResponse,
};

pub(super) fn valid_arguments(args: &[OsString]) -> bool {
    args.len() == 5
        && args[0] == "--cleanup-preview"
        && args[3] == "--result"
        && ["0", "1"].iter().any(|v| args[1] == *v)
        && ["0", "1"].iter().any(|v| args[2] == *v)
        || args.len() == 5
            && args[0] == "--cleanup-confirm"
            && args[2] == "--acknowledge-final-loss"
            && args[3] == "--result"
        || args.len() == 4 && args[0] == "--cleanup-cancel" && args[2] == "--result"
        || args.len() == 3 && args[0] == "--cleanup-inspect" && args[1] == "--result"
}
fn read(path: &Path, limit: usize) -> desktop::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err("cleanup request is too large".into());
    }
    Ok(bytes)
}
fn request(command: CleanupCommand) -> desktop::Result<Vec<u8>> {
    let nonce = zedone_storage::backup_io::random_id()?;
    let id = (0..16)
        .map(|i| u8::from_str_radix(&nonce[i * 2..i * 2 + 2], 16))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(serde_json::to_vec(
        &serde_json::json!({"id":id,"operation":"installation.cleanup","parameters":command}),
    )?)
}
async fn deliver(
    controller: &std::sync::Arc<Maintenance>,
    key: &str,
    bytes: &[u8],
) -> desktop::Result<CleanupView> {
    match controller
        .dispatch("installation.cleanup", bytes, key)
        .await
    {
        CommandResponse::Ok(value) => Ok(serde_json::from_value(value.result)?),
        CommandResponse::Error(_) => {
            Err("cleanup was not confirmed; inspect or resume the saved plan in ZeDone".into())
        }
    }
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn ini_value(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
fn write_review(path: &Path, view: &CleanupView) -> desktop::Result<()> {
    if !path.is_absolute() {
        return Err("cleanup result path must be absolute".into());
    }
    let plan = view.plan.as_ref();
    let phase = match plan.map(|p| &p.phase) {
        Some(CleanupPhase::Preparing) => "preparing",
        Some(CleanupPhase::Prepared) => "prepared",
        Some(CleanupPhase::Applying) => "applying",
        Some(CleanupPhase::Completed) => "completed",
        Some(CleanupPhase::Cancelled) => "cancelled",
        None => "none",
    };
    let rows = plan
        .into_iter()
        .flat_map(|p| &p.items)
        .flat_map(|item| {
            item.files
                .iter()
                .map(move |name| format!("{} | {}", ini_value(&item.location), ini_value(name)))
        })
        .collect::<Vec<_>>();
    let mut text = format!(
        "[Cleanup]\r\nPlan={}\r\nVersion={}\r\nPhase={}\r\nWorking={}\r\nCopies={}\r\nFiles={}\r\nBytes={}\r\nItems={}\r\nUnknown={}\r\n[Items]\r\n",
        plan.map(|p| p.id.as_str()).unwrap_or(""),
        hex(&view.version.0),
        phase,
        u8::from(plan.is_some_and(|p| p.selection.working_data)),
        u8::from(plan.is_some_and(|p| p.selection.automatic_copies)),
        rows.len(),
        plan.map_or(0, |p| p.total_bytes),
        rows.len(),
        plan.map_or(0, |p| p.preserved_unknown_files)
    );
    for (index, row) in rows.iter().enumerate() {
        text.push_str(&format!("{index}={row}\r\n"));
    }
    let mut bytes = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("cleanup review is too large".into());
    }
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    output.write_all(&bytes)?;
    output.sync_all()?;
    Ok(())
}
fn read_review(path: &Path) -> desktop::Result<(String, StateVersion, String)> {
    let bytes = read(path, 8 * 1024 * 1024)?;
    if !bytes.starts_with(&[0xff, 0xfe]) || !bytes.len().is_multiple_of(2) {
        return Err("invalid cleanup review".into());
    }
    let units = bytes[2..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect::<Vec<_>>();
    let text = String::from_utf16(&units)?;
    let mut values = BTreeMap::new();
    let mut section = "";
    for line in text.lines() {
        if line.starts_with('[') {
            section = line;
            continue;
        }
        if section == "[Cleanup]"
            && let Some((key, value)) = line.split_once('=')
            && values.insert(key, value).is_some()
        {
            return Err("duplicate cleanup review field".into());
        }
    }
    let plan = *values.get("Plan").ok_or("missing cleanup plan")?;
    let version = *values.get("Version").ok_or("missing cleanup version")?;
    let phase = *values.get("Phase").ok_or("missing cleanup phase")?;
    if plan.len() != 32 || !plan.bytes().all(|b| b.is_ascii_hexdigit()) || version.len() != 64 {
        return Err("invalid cleanup identity".into());
    }
    let bytes = (0..32)
        .map(|i| u8::from_str_radix(&version[i * 2..i * 2 + 2], 16))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((
        plan.into(),
        StateVersion(bytes.try_into().map_err(|_| "invalid cleanup version")?),
        phase.into(),
    ))
}
fn cached_request(
    review: &Path,
    command: CleanupCommand,
    suffix: &str,
) -> desktop::Result<Vec<u8>> {
    let mut name = review.as_os_str().to_owned();
    name.push(suffix);
    let path = PathBuf::from(name);
    let bytes = if path.exists() {
        read(&path, 65536)?
    } else {
        let bytes = request(command.clone())?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        bytes
    };
    let parsed = zedone_core::wire::decode_request::<CleanupCommand>(&bytes)
        .map_err(|_| "invalid saved cleanup request")?;
    if zedone_core::replay::canonical_json(&parsed.parameters)
        .map_err(|_| "invalid saved cleanup request")?
        != zedone_core::replay::canonical_json(&command).map_err(|_| "invalid cleanup command")?
    {
        return Err("saved cleanup request differs from the reviewed plan".into());
    }
    Ok(bytes)
}
pub async fn run(directory: &Path, args: &[OsString]) -> desktop::Result<()> {
    if !valid_arguments(args) {
        return Err("invalid cleanup arguments".into());
    }
    let output = Path::new(args.last().ok_or("missing cleanup output")?);
    if !output.is_absolute() || output.exists() {
        return Err("use a new absolute cleanup output path".into());
    }
    fs::create_dir_all(directory)?;
    let path = directory.join("zedone.sqlite");
    let service = if path.exists() {
        zedone_storage::Storage::open(&path)
            .await
            .ok()
            .map(Service::new)
    } else {
        None
    };
    let controller = Maintenance::open(path, service, None)
        .await
        .map_err(|_| "cleanup controller unavailable")?;
    #[cfg(windows)]
    crate::register_cleanup_secrets(&controller, directory);
    let key = controller
        .local_session()
        .map_err(|_| "cleanup owner unavailable")?
        .key;
    let result: desktop::Result<()> = async {
        let view = if args[0] == "--cleanup-inspect" {
            deliver(&controller, &key, &request(CleanupCommand::Inspect {})?).await?
        } else if args[0] == "--cleanup-preview" {
            let selection = CleanupSelection {
                working_data: args[1] == "1",
                automatic_copies: args[2] == "1",
            };
            if !selection.working_data && !selection.automatic_copies {
                return Err("select at least one cleanup scope".into());
            }
            let current = deliver(&controller, &key, &request(CleanupCommand::Inspect {})?).await?;
            if let Some(plan) = current.plan.as_ref().filter(|p| {
                matches!(
                    p.phase,
                    CleanupPhase::Preparing | CleanupPhase::Prepared | CleanupPhase::Applying
                )
            }) {
                if plan.selection != selection {
                    return Err("a different cleanup plan is pending; resolve it in ZeDone".into());
                }
                if plan.phase != CleanupPhase::Preparing {
                    current
                } else {
                    deliver(
                        &controller,
                        &key,
                        &request(CleanupCommand::Prepare {
                            selection,
                            expected: current.version,
                        })?,
                    )
                    .await?
                }
            } else {
                deliver(
                    &controller,
                    &key,
                    &request(CleanupCommand::Prepare {
                        selection,
                        expected: current.version,
                    })?,
                )
                .await?
            }
        } else {
            let review = Path::new(&args[1]);
            let (plan, expected, phase) = read_review(review)?;
            let command = if args[0] == "--cleanup-cancel" {
                CleanupCommand::Cancel { plan, expected }
            } else if phase == "applying" {
                CleanupCommand::Continue {
                    plan,
                    expected,
                    confirm_final_loss: true,
                }
            } else if phase == "prepared" {
                CleanupCommand::Apply {
                    plan,
                    expected,
                    confirm_final_loss: true,
                }
            } else {
                return Err("cleanup review is not ready for confirmation".into());
            };
            let suffix = if args[0] == "--cleanup-cancel" {
                ".cancel.json"
            } else {
                ".apply.json"
            };
            deliver(&controller, &key, &cached_request(review, command, suffix)?).await?
        };
        write_review(output, &view)
    }
    .await;
    let closed = controller.shutdown().await;
    result?;
    closed.map_err(|_| "cleanup shutdown failed")?;
    Ok(())
}
