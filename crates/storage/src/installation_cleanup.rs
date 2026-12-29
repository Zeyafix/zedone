use crate::{StorageError, StorageResult, backup_io};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};
use zedone_core::error::{CommandError, ErrorCode};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug)]
pub struct ManifestLimits {
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
}

impl Default for ManifestLimits {
    fn default() -> Self {
        Self {
            max_files: 10000,
            max_file_bytes: 64 * 1024 * 1024 * 1024,
            max_total_bytes: 64 * 1024 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestFile {
    relative: Vec<String>,
    bytes: u64,
    sha256: [u8; 32],
}

impl ManifestFile {
    pub fn relative(&self) -> &[String] {
        &self.relative
    }
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
    pub fn sha256(&self) -> [u8; 32] {
        self.sha256
    }
}

#[derive(Debug)]
pub struct FileManifest {
    root: PathBuf,
    files: Vec<ManifestFile>,
    total_bytes: u64,
    limits: ManifestLimits,
}

impl FileManifest {
    pub fn capture(
        root: &Path,
        files: &[Vec<String>],
        limits: ManifestLimits,
    ) -> StorageResult<Self> {
        let ceiling = ManifestLimits::default();
        if limits.max_files > ceiling.max_files
            || limits.max_file_bytes > ceiling.max_file_bytes
            || limits.max_total_bytes > ceiling.max_total_bytes
            || files.len() > limits.max_files
        {
            return Err(StorageError::Unavailable);
        }
        let mut aliases = BTreeSet::new();
        for file in files {
            if file.is_empty()
                || file.len() > 16
                || file.iter().any(|s| !valid_component(s))
                || !aliases.insert(
                    file.iter()
                        .map(|s| s.to_ascii_lowercase())
                        .collect::<Vec<_>>(),
                )
            {
                return Err(StorageError::InvalidDatabase);
            }
        }
        let mut previous: Option<&Vec<String>> = None;
        for file in &aliases {
            if previous.is_some_and(|p| file.starts_with(p)) {
                return Err(StorageError::InvalidDatabase);
            }
            previous = Some(file);
        }
        let saf = saf_root(root)?;
        check_directory(root, saf)?;
        let mut paths = files.to_vec();
        paths.sort();
        let mut manifest = Self {
            root: root.to_owned(),
            files: Vec::new(),
            total_bytes: 0,
            limits,
        };
        for relative in paths {
            let mut path = root.to_owned();
            for part in &relative[..relative.len() - 1] {
                append(&mut path, part, saf);
                check_directory(&path, saf)?;
            }
            append(
                &mut path,
                relative.last().ok_or(StorageError::InvalidDatabase)?,
                saf,
            );
            let limit = limits
                .max_file_bytes
                .min(limits.max_total_bytes - manifest.total_bytes);
            let (bytes, sha256) = measure(&path, saf, limit)?;
            manifest.total_bytes += bytes;
            manifest.files.push(ManifestFile {
                relative,
                bytes,
                sha256,
            });
        }
        Ok(manifest)
    }

    pub fn files(&self) -> &[ManifestFile] {
        &self.files
    }
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }
    pub fn verify(&self) -> StorageResult<()> {
        let paths = self
            .files
            .iter()
            .map(|f| f.relative.clone())
            .collect::<Vec<_>>();
        let current = Self::capture(&self.root, &paths, self.limits)?;
        if current.files != self.files {
            return Err(stale());
        }
        Ok(())
    }
}

fn stale() -> StorageError {
    CommandError {
        code: ErrorCode::StaleState,
    }
    .into()
}

fn append(path: &mut PathBuf, name: &str, saf: bool) {
    if saf {
        let mut text = path.as_os_str().to_owned();
        text.push("/");
        text.push(name);
        *path = PathBuf::from(text);
    } else {
        path.push(name);
    }
}

pub(crate) fn file_path(root: &Path, relative: &[String]) -> StorageResult<PathBuf> {
    if relative.is_empty() || relative.len() > 16 || relative.iter().any(|s| !valid_component(s)) {
        return Err(StorageError::InvalidDatabase);
    }
    let saf = saf_root(root)?;
    check_directory(root, saf)?;
    let mut path = root.to_owned();
    for component in &relative[..relative.len() - 1] {
        append(&mut path, component, saf);
        check_directory(&path, saf)?;
    }
    append(
        &mut path,
        relative.last().ok_or(StorageError::InvalidDatabase)?,
        saf,
    );
    Ok(path)
}

pub(crate) fn validate_file_path(root: &Path, relative: &[String]) -> StorageResult<()> {
    let path = file_path(root, relative)?;
    if saf_root(root)? {
        backup_io::chunk(&path, 0).map(|_| ())
    } else if metadata(&path)?.is_file() {
        Ok(())
    } else {
        Err(StorageError::InvalidDatabase)
    }
}

pub(crate) fn verify_expected(
    root: &Path,
    relative: &[String],
    bytes: u64,
    digest: [u8; 32],
) -> StorageResult<()> {
    let current = FileManifest::capture(root, &[relative.to_vec()], Default::default())?;
    if current.files[0].bytes != bytes || current.files[0].sha256 != digest {
        return Err(stale());
    }
    Ok(())
}

pub(crate) fn quarantine(root: &Path, relative: &[String], stage: &str) -> StorageResult<()> {
    if !valid_component(stage) || !stage.starts_with(".zedone-cleanup-") {
        return Err(StorageError::InvalidDatabase);
    }
    let source = file_path(root, relative)?;
    let mut staged = relative.to_vec();
    *staged.last_mut().ok_or(StorageError::InvalidDatabase)? = stage.into();
    let destination = file_path(root, &staged)?;
    if backup_io::exists(&destination)? {
        return Err(stale());
    }
    validate_file_path(root, relative)?;
    if saf_root(root)? {
        return backup_io::rename_file(&source, stage);
    }
    #[cfg(unix)]
    {
        let parent = native_parent(&source)?;
        rustix::fs::renameat(
            &parent,
            source.file_name().ok_or(StorageError::InvalidDatabase)?,
            &parent,
            stage,
        )
        .map_err(|_| StorageError::Unavailable)?;
    }
    #[cfg(windows)]
    {
        let _parents = native_parents(&source)?;
        fs::rename(&source, &destination).map_err(|_| StorageError::Unavailable)?;
    }
    backup_io::sync(source.parent().ok_or(StorageError::Unavailable)?)
}

pub(crate) fn remove_expected(
    root: &Path,
    relative: &[String],
    bytes: u64,
    digest: [u8; 32],
) -> StorageResult<()> {
    let path = file_path(root, relative)?;
    if saf_root(root)? {
        return backup_io::remove_checked(&path, bytes, digest);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let parent = native_parent(&path)?;
        let name = path.file_name().ok_or(StorageError::InvalidDatabase)?;
        let fd = rustix::fs::openat(
            &parent,
            name,
            rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::empty(),
        )
        .map_err(|_| StorageError::Unavailable)?;
        let file = fs::File::from(fd);
        hash_opened(&file, bytes, digest)?;
        let selected = file.metadata().map_err(|_| StorageError::Unavailable)?;
        let current = rustix::fs::statat(&parent, name, rustix::fs::AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|_| StorageError::Unavailable)?;
        if selected.ino() != current.st_ino || selected.dev() != current.st_dev {
            return Err(stale());
        }
        rustix::fs::unlinkat(&parent, name, rustix::fs::AtFlags::empty())
            .map_err(|_| StorageError::Unavailable)?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _parents = native_parents(&path)?;
        let file = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&path)
            .map_err(|_| StorageError::Unavailable)?;
        if !metadata(&path)?.is_file() {
            return Err(StorageError::InvalidDatabase);
        }
        hash_opened(&file, bytes, digest)?;
        fs::remove_file(&path).map_err(|_| StorageError::Unavailable)?;
    }
    backup_io::sync(path.parent().ok_or(StorageError::Unavailable)?)
}

fn hash_opened(mut file: &fs::File, bytes: u64, digest: [u8; 32]) -> StorageResult<()> {
    if bytes > ManifestLimits::default().max_file_bytes {
        return Err(StorageError::Unavailable);
    }
    let metadata = file.metadata().map_err(|_| StorageError::Unavailable)?;
    if !metadata.is_file() || metadata.len() != bytes {
        return Err(stale());
    }
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buffer = [0; 65536];
    loop {
        let size = file
            .read(&mut buffer)
            .map_err(|_| StorageError::Unavailable)?;
        if size == 0 {
            break;
        }
        total += size as u64;
        if total > bytes {
            return Err(stale());
        }
        hasher.update(&buffer[..size]);
    }
    if total != bytes || hasher.finalize().as_slice() != digest {
        return Err(stale());
    }
    Ok(())
}

pub(crate) fn remove_empty_directory(root: &Path, relative: &[String]) -> StorageResult<()> {
    let path = file_path(root, relative)?;
    check_directory(&path, saf_root(root)?)?;
    if !backup_io::list(&path)?.is_empty() {
        return Err(stale());
    }
    if saf_root(root)? {
        return backup_io::remove_dir(&path);
    }
    #[cfg(unix)]
    {
        let parent = native_parent(&path)?;
        rustix::fs::unlinkat(
            &parent,
            path.file_name().ok_or(StorageError::InvalidDatabase)?,
            rustix::fs::AtFlags::REMOVEDIR,
        )
        .map_err(|_| StorageError::Unavailable)?;
    }
    #[cfg(windows)]
    {
        let _parents = native_parents(&path)?;
        fs::remove_dir(&path).map_err(|_| StorageError::Unavailable)?;
    }
    backup_io::sync(root)
}

#[cfg(unix)]
fn native_parent(path: &Path) -> StorageResult<fs::File> {
    use rustix::fs::{CWD, Mode, OFlags, openat};
    #[cfg(any(target_os = "android", target_os = "linux"))]
    let access = OFlags::PATH;
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    let access = OFlags::RDONLY;
    let mut directory = openat(
        CWD,
        "/",
        access | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| StorageError::Unavailable)?;
    for component in path
        .parent()
        .ok_or(StorageError::InvalidDatabase)?
        .components()
    {
        match component {
            Component::RootDir => (),
            Component::Normal(name) => {
                directory = openat(
                    &directory,
                    name,
                    access | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(|_| StorageError::Unavailable)?
            }
            _ => return Err(StorageError::InvalidDatabase),
        }
    }
    Ok(fs::File::from(directory))
}

#[cfg(windows)]
const FILE_SHARE_READ: u32 = 0x0000_0001;
#[cfg(windows)]
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
#[cfg(windows)]
const FILE_SHARE_DELETE: u32 = 0x0000_0004;
#[cfg(windows)]
const FILE_READ_ATTRIBUTES: u32 = 0x0000_0080;
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
#[cfg(windows)]
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

#[cfg(windows)]
fn native_parents(path: &Path) -> StorageResult<Vec<fs::File>> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let mut prefix = PathBuf::new();
    let mut guards = Vec::new();
    for component in path
        .parent()
        .ok_or(StorageError::InvalidDatabase)?
        .components()
    {
        prefix.push(component);
        if matches!(component, Component::Prefix(_)) {
            continue;
        }
        let file = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&prefix)
            .map_err(|_| StorageError::Unavailable)?;
        let meta = file.metadata().map_err(|_| StorageError::Unavailable)?;
        if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(StorageError::InvalidDatabase);
        }
        guards.push(file);
    }
    Ok(guards)
}

fn valid_component(name: &str) -> bool {
    if !backup_io::valid_name(name) || name.ends_with('.') {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

fn saf_root(root: &Path) -> StorageResult<bool> {
    let text = root.to_str().ok_or(StorageError::InvalidDatabase)?;
    if let Some(id) = text.strip_prefix("saf-") {
        if id.is_empty()
            || id.len() > 16384
            || !id.len().is_multiple_of(2)
            || !id.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(StorageError::InvalidDatabase);
        }
        return Ok(true);
    }
    if !root.is_absolute()
        || root.components().any(|c| matches!(c, Component::ParentDir))
        || text.contains('\0')
    {
        return Err(StorageError::InvalidDatabase);
    }
    #[cfg(windows)]
    if root.components().any(|c| {
        matches!(c, Component::Prefix(p) if matches!(p.kind(), std::path::Prefix::DeviceNS(_) | std::path::Prefix::Verbatim(_)))
    }) {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(false)
}

fn metadata(path: &Path) -> StorageResult<fs::Metadata> {
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component);
        if matches!(component, Component::Prefix(_)) {
            continue;
        }
        let info = fs::symlink_metadata(&prefix).map_err(|_| StorageError::Unavailable)?;
        if info.file_type().is_symlink() {
            return Err(StorageError::InvalidDatabase);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(StorageError::InvalidDatabase);
            }
        }
    }
    fs::symlink_metadata(path).map_err(|_| StorageError::Unavailable)
}

fn check_directory(path: &Path, saf: bool) -> StorageResult<()> {
    if saf {
        backup_io::directory(path)
    } else if metadata(path)?.is_dir() {
        Ok(())
    } else {
        Err(StorageError::InvalidDatabase)
    }
}

fn measure(path: &Path, saf: bool, limit: u64) -> StorageResult<(u64, [u8; 32])> {
    let mut hash = Sha256::new();
    let mut used = 0u64;
    if saf {
        loop {
            let chunk = backup_io::chunk(path, used)?;
            if chunk.is_empty() {
                break;
            }
            used = used
                .checked_add(chunk.len() as u64)
                .filter(|n| *n <= limit)
                .ok_or(StorageError::Unavailable)?;
            hash.update(chunk);
        }
    } else {
        let before = metadata(path)?;
        if !before.is_file() {
            return Err(StorageError::InvalidDatabase);
        }
        if before.len() > limit {
            return Err(StorageError::Unavailable);
        }
        let mut input = fs::File::open(path).map_err(|_| StorageError::Unavailable)?;
        let mut buffer = [0u8; 65536];
        loop {
            let take = (limit - used + 1).min(buffer.len() as u64) as usize;
            let read = input
                .read(&mut buffer[..take])
                .map_err(|_| StorageError::Unavailable)?;
            if read == 0 {
                break;
            }
            used += read as u64;
            if used > limit {
                return Err(StorageError::Unavailable);
            }
            hash.update(&buffer[..read]);
        }
        let after = metadata(path)?;
        let opened = input.metadata().map_err(|_| StorageError::Unavailable)?;
        if !after.is_file()
            || before.len() != used
            || after.len() != used
            || opened.len() != used
            || before.modified().ok() != after.modified().ok()
            || before.modified().ok() != opened.modified().ok()
        {
            return Err(stale());
        }
    }
    Ok((used, hash.finalize().into()))
}
