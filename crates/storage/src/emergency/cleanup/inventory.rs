use super::*;
use crate::installation_cleanup::{self as manifest, FileManifest, ManifestLimits};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

fn text(path: &Path) -> StorageResult<String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or(StorageError::InvalidDatabase)
}
fn location(path: &Path) -> String {
    backup_io::label(path).unwrap_or_else(|_| "Папка копий этой установки".into())
}
fn scope(path: &Path) -> StorageResult<(PathBuf, Vec<String>)> {
    let value = text(path)?;
    if value.starts_with("saf-") {
        let mut parts = value.split('/');
        let root = PathBuf::from(
            parts
                .next()
                .ok_or(StorageError::InvalidDatabase)?
                .to_ascii_lowercase(),
        );
        let relative = parts.map(str::to_owned).collect::<Vec<_>>();
        FileManifest::capture(&root, &[], Default::default())?;
        if !relative.is_empty() {
            let directory = manifest::file_path(&root, &relative)?;
            backup_io::directory(&directory)?;
        }
        Ok((root, relative))
    } else {
        FileManifest::capture(path, &[], Default::default())?;
        Ok((fs::canonicalize(path).map_err(io)?, vec![]))
    }
}
fn child(root: &Path, name: &str) -> StorageResult<PathBuf> {
    let (base, mut prefix) = scope(root)?;
    prefix.push(name.into());
    manifest::file_path(&base, &prefix)
}
fn owned_from_db(e: &Emergency) -> StorageResult<Vec<OwnedBackup>> {
    let c = migration_backup::readonly(&e.path)?;
    schema::check_layout(&c)?;
    let roots = crate::backup_catalog::cleanup_roots(&c)?;
    let (namespace, daily) = crate::daily_backup::cleanup_ownership(&c)?;
    let recovery = crate::recovery::cleanup_ownership(&c)?;
    let migration = crate::migration_backup::publication::cleanup_ownership(&c)?;
    let mut owned = BTreeSet::new();
    for root in roots {
        let root_text = text(&root)?;
        for (names, kind) in [
            (&daily, CopyKind::Daily),
            (&recovery, CopyKind::Recovery),
            (&migration, CopyKind::Migration),
        ] {
            for id in names {
                if id == "migration-current.json" {
                    continue;
                }
                owned.insert(OwnedBackup {
                    root: root_text.clone(),
                    id: id.clone(),
                    kind,
                    fingerprint: None,
                });
                if owned.len() > 10000 {
                    return Err(StorageError::Unavailable);
                }
            }
        }
        if !backup_io::exists(&root).unwrap_or(false) {
            continue;
        }
        FileManifest::capture(&root, &[], Default::default())?;
        if let Some(prefix) = &namespace {
            for entry in backup_io::list(&root)? {
                if !entry.directory || !backup_io::valid_name(&entry.name) {
                    continue;
                }
                let Some((space, suffix)) = entry
                    .name
                    .strip_prefix(prefix)
                    .and_then(|s| s.split_once('-'))
                else {
                    continue;
                };
                if crate::columns::valid_id(space)
                    && !suffix.is_empty()
                    && suffix.len() <= 64
                    && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
                {
                    owned.insert(OwnedBackup {
                        root: root_text.clone(),
                        id: entry.name,
                        kind: CopyKind::Daily,
                        fingerprint: None,
                    });
                    if owned.len() > 10000 {
                        return Err(StorageError::Unavailable);
                    }
                }
            }
        }
        if crate::migration_backup::publication::cleanup_owns_index(&c, &root).unwrap_or(false) {
            let bytes = backup_io::read(&child(&root, "migration-current.json")?, 4096)?;
            owned.insert(OwnedBackup {
                root: root_text,
                id: "migration-current.json".into(),
                kind: CopyKind::MigrationIndex,
                fingerprint: Some(Sha256::digest(bytes).into()),
            });
        }
    }
    if owned.len() > 10000 {
        return Err(StorageError::Unavailable);
    }
    Ok(owned.into_iter().collect())
}

pub(super) fn prepare(e: &Emergency, state: &State, work: &mut Work) -> StorageResult<()> {
    work.files.clear();
    work.directories.clear();
    work.public.items.clear();
    work.public.total_bytes = 0;
    work.public.preserved_unknown_files = 0;
    let mut owned = state.cleanup.owned.iter().cloned().collect::<BTreeSet<_>>();
    if backup_io::exists(&e.path)? {
        match owned_from_db(e) {
            Ok(discovered) => {
                owned.extend(discovered);
                if owned.len() > 10000 {
                    return Err(StorageError::Unavailable);
                }
            }
            Err(_)
                if work.public.selection.working_data
                    && !work.public.selection.automatic_copies =>
            {
                work.public.preserved_unknown_files += 1;
            }
            Err(error) => return Err(error),
        }
    }
    work.owned = owned.into_iter().collect();
    if work.public.selection.automatic_copies {
        for owned in work.owned.clone() {
            add_copy(work, &owned)?;
        }
    }
    if work.public.selection.working_data {
        let root = e.source.parent().ok_or(StorageError::InvalidDatabase)?;
        let basename = e
            .source
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(StorageError::InvalidDatabase)?;
        let mut files = ["", "-wal", "-shm", "-journal"]
            .into_iter()
            .flat_map(|s| {
                [
                    format!("{basename}{s}"),
                    format!("{basename}.client-state{s}"),
                ]
            })
            .collect::<Vec<_>>();
        files.extend(["local-session.json".into(), "host-namespace-v1".into()]);
        add_files(work, root, files, "working_data", false)?;
        if let Some((uploads_dir, upload_files)) =
            crate::archive_stage::cleanup_inventory(&e.source)?
        {
            add_files(work, &uploads_dir, upload_files, "working_data", true)?;
            if let Some(dir_name) = uploads_dir.file_name().and_then(|s| s.to_str()) {
                work.directories.push(Directory {
                    root: text(root)?,
                    relative: vec![dir_name.to_owned()],
                });
            }
        }
        let namespace = root.join("host-namespace-v1");
        work.namespace = if backup_io::exists(&namespace)? {
            Some(
                backup_io::read(&namespace, 32)?
                    .try_into()
                    .map_err(|_| StorageError::InvalidDatabase)?,
            )
        } else {
            None
        };
        for problem in &state.problems {
            if !valid_problem(problem) {
                return Err(StorageError::InvalidDatabase);
            }
            let root = e.directory.join(problem);
            let mut files = ["", "-wal", "-shm", "-journal"]
                .into_iter()
                .map(|s| format!("database.sqlite{s}"))
                .collect::<Vec<_>>();
            files.push("manifest.json".into());
            add_files(work, &root, files, "problem_state", true)?;
            work.directories.push(Directory {
                root: text(&e.directory)?,
                relative: vec![problem.clone()],
            });
        }
        if let Some(plan) = &state.plan {
            if !plan.public.id.starts_with("recovery-plan-")
                || !backup_io::valid_name(&plan.public.id)
            {
                return Err(StorageError::InvalidDatabase);
            }
            let root = e.directory.join(&plan.public.id);
            let input = root.join("input");
            if backup_io::exists(&input)? {
                if plan.public.spaces > 10000 {
                    return Err(StorageError::InvalidDatabase);
                }
                let mut names = vec!["database.sqlite".into(), "manifest.json".into()];
                names.extend((0..plan.public.spaces).map(|i| format!("space-{i}.bin")));
                add_files(work, &input, names, "recovery_candidate", true)?;
                work.directories.push(Directory {
                    root: text(&root)?,
                    relative: vec!["input".into()],
                });
            }
            add_files(
                work,
                &root,
                ["", "-wal", "-shm", "-journal"]
                    .into_iter()
                    .map(|s| format!("candidate.sqlite{s}"))
                    .collect(),
                "recovery_candidate",
                true,
            )?;
            work.directories.push(Directory {
                root: text(&e.directory)?,
                relative: vec![plan.public.id.clone()],
            });
        }
    }
    let keys = work
        .files
        .iter()
        .map(|t| (&t.root, &t.relative))
        .collect::<BTreeSet<_>>();
    if keys.len() != work.files.len() {
        return Err(StorageError::InvalidDatabase);
    }
    let serialized = serde_json::to_vec(&work.public).map_err(|_| StorageError::Unavailable)?;
    if serialized.len() > 1024 * 1024 {
        return Err(StorageError::Unavailable);
    }
    Ok(())
}

fn migration_files(root: &Path) -> StorageResult<Vec<String>> {
    let value: serde_json::Value = serde_json::from_slice(&backup_io::read(
        &child(root, "manifest.json")?,
        3 * 1024 * 1024,
    )?)
    .map_err(|_| StorageError::InvalidDatabase)?;
    let count = value
        .get("spaces")
        .and_then(|v| v.as_array())
        .map(Vec::len)
        .ok_or(StorageError::InvalidDatabase)?;
    if value["version"] != 1 || count > 10000 {
        return Err(StorageError::InvalidDatabase);
    }
    let mut files = vec!["database.sqlite".into(), "manifest.json".into()];
    files.extend((0..count).map(|i| format!("space-{i}.bin")));
    Ok(files)
}

fn add_copy(work: &mut Work, owned: &OwnedBackup) -> StorageResult<()> {
    if !backup_io::valid_name(&owned.id) {
        return Err(StorageError::InvalidDatabase);
    }
    let root = Path::new(&owned.root);
    if !backup_io::exists(root)? {
        return Ok(());
    }
    FileManifest::capture(root, &[], Default::default())?;
    let path = manifest::file_path(root, std::slice::from_ref(&owned.id))?;
    if !backup_io::exists(&path)? {
        return Ok(());
    }
    match owned.kind {
        CopyKind::MigrationIndex => {
            let bytes = backup_io::read(&path, 4096)?;
            if owned.fingerprint != Some(Sha256::digest(bytes).into()) {
                work.public.preserved_unknown_files += 1;
                return Ok(());
            }
            add_files(work, root, vec![owned.id.clone()], "automatic_copy", false)
        }
        CopyKind::Daily | CopyKind::Recovery => {
            let prefix = if owned.kind == CopyKind::Daily {
                "zedone-daily-"
            } else {
                "zedone-restore-candidate-"
            };
            if !owned.id.starts_with(prefix) {
                return Err(StorageError::InvalidDatabase);
            }
            let mut files = vec!["space.bin".into()];
            if owned.kind == CopyKind::Daily {
                files.push("commit.json".into());
            }
            add_files(work, &path, files, "automatic_copy", true)?;
            work.directories.push(Directory {
                root: owned.root.clone(),
                relative: vec![owned.id.clone()],
            });
            Ok(())
        }
        CopyKind::Migration => {
            if !owned.id.starts_with("zedone-migration-candidate-") {
                return Err(StorageError::InvalidDatabase);
            }
            let files = migration_files(&path)?;
            add_files(work, &path, files, "automatic_copy", true)?;
            work.directories.push(Directory {
                root: owned.root.clone(),
                relative: vec![owned.id.clone()],
            });
            Ok(())
        }
    }
}

fn add_files(
    work: &mut Work,
    root: &Path,
    names: Vec<String>,
    kind: &str,
    count_unknown: bool,
) -> StorageResult<()> {
    if !backup_io::exists(root)? {
        return Ok(());
    }
    let (base, prefix) = scope(root)?;
    let root_text = text(&base)?;
    if count_unknown {
        work.public.preserved_unknown_files += backup_io::list(root)?
            .iter()
            .filter(|e| e.directory || !names.contains(&e.name))
            .count();
    }
    let mut present = Vec::new();
    for name in names {
        let mut relative = prefix.clone();
        relative.push(name);
        let path = manifest::file_path(&base, &relative)?;
        if backup_io::exists(&path)?
            && !work
                .files
                .iter()
                .any(|f| f.root == root_text && f.relative == relative)
        {
            present.push(relative);
        }
    }
    if present.is_empty() {
        return Ok(());
    }
    let limits = ManifestLimits {
        max_files: 10000usize
            .checked_sub(work.files.len())
            .ok_or(StorageError::Unavailable)?,
        max_total_bytes: ManifestLimits::default()
            .max_total_bytes
            .checked_sub(work.public.total_bytes)
            .ok_or(StorageError::Unavailable)?,
        ..Default::default()
    };
    let manifest = FileManifest::capture(&base, &present, limits)?;
    for file in manifest.files() {
        backup_io::cleanup_capable(&manifest::file_path(&base, file.relative())?)?;
    }
    work.public.total_bytes += manifest.total_bytes();
    work.public.items.push(CleanupItem {
        kind: kind.into(),
        location: location(root),
        files: manifest
            .files()
            .iter()
            .map(|f| f.relative().join("/"))
            .collect(),
        bytes: manifest.total_bytes(),
    });
    for file in manifest.files() {
        work.files.push(Target {
            root: root_text.clone(),
            relative: file.relative().to_vec(),
            bytes: file.bytes(),
            sha256: file.sha256(),
            stage: format!(".zedone-cleanup-{}-{}", work.public.id, work.files.len()),
            progress: Progress::Pending,
        });
    }
    Ok(())
}

fn stage_relative(target: &Target) -> StorageResult<Vec<String>> {
    let mut relative = target.relative.clone();
    *relative.last_mut().ok_or(StorageError::InvalidDatabase)? = target.stage.clone();
    Ok(relative)
}
pub(super) fn preflight(work: &Work) -> StorageResult<()> {
    for target in &work.files {
        if matches!(target.progress, Progress::Done) {
            continue;
        }
        let root = Path::new(&target.root);
        let stage = stage_relative(target)?;
        let path = manifest::file_path(root, &stage)?;
        if backup_io::exists(&path)? {
            if matches!(target.progress, Progress::Pending) {
                return Err(error(ErrorCode::StaleState));
            }
            manifest::verify_expected(root, &stage, target.bytes, target.sha256)?;
        } else if !matches!(target.progress, Progress::Deleting) {
            if !matches!(target.progress, Progress::Pending | Progress::Moving) {
                return Err(error(ErrorCode::StaleState));
            }
            manifest::verify_expected(root, &target.relative, target.bytes, target.sha256)?;
        }
    }
    Ok(())
}
pub(super) fn stage(target: &mut Target) -> StorageResult<()> {
    let root = Path::new(&target.root);
    let staged = stage_relative(target)?;
    let path = manifest::file_path(root, &staged)?;
    if matches!(target.progress, Progress::Deleting) && !backup_io::exists(&path)? {
        return Ok(());
    }
    if !backup_io::exists(&path)? {
        manifest::verify_expected(root, &target.relative, target.bytes, target.sha256)?;
        manifest::quarantine(root, &target.relative, &target.stage)?;
        #[cfg(test)]
        if std::env::var("ZEDONE_CLEANUP_CRASH").as_deref() == Ok("after_stage") {
            std::process::exit(75);
        }
    }
    manifest::verify_expected(root, &staged, target.bytes, target.sha256)?;
    target.progress = Progress::Staged;
    Ok(())
}
pub(super) fn remove(target: &Target) -> StorageResult<()> {
    let root = Path::new(&target.root);
    let staged = stage_relative(target)?;
    if !backup_io::exists(&manifest::file_path(root, &staged)?)? {
        return Ok(());
    }
    manifest::remove_expected(root, &staged, target.bytes, target.sha256)
}
pub(super) fn remove_empty_directories(work: &Work) -> StorageResult<()> {
    for directory in &work.directories {
        let root = Path::new(&directory.root);
        let path = manifest::file_path(root, &directory.relative)?;
        if backup_io::exists(&path)? {
            scope(&path)?;
            if backup_io::list(&path)?.is_empty() {
                manifest::remove_empty_directory(root, &directory.relative)?;
            }
        }
    }
    Ok(())
}
pub(super) fn forget_deleted_copies(e: &Emergency, work: &Work) -> StorageResult<()> {
    if !backup_io::exists(&e.path)? {
        return Ok(());
    }
    let mut c = rusqlite::Connection::open(&e.path)?;
    c.pragma_update(None, "foreign_keys", true)?;
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    schema::check_layout(&tx)?;
    let names = work
        .owned
        .iter()
        .map(|o| o.id.clone())
        .collect::<BTreeSet<_>>();
    crate::daily_backup::forget_for_cleanup(&tx, &names)?;
    crate::recovery::forget_for_cleanup(&tx, &names)?;
    crate::backup_catalog::forget_for_cleanup(&tx, &names)?;
    crate::migration_backup::publication::forget_for_cleanup(&tx)?;
    tx.commit()?;
    Ok(())
}
