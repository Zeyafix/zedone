use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::Path,
};

#[derive(Debug)]
pub enum InstanceError {
    AlreadyRunning,
    Unavailable(io::Error),
}

impl std::fmt::Display for InstanceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::AlreadyRunning => "ZeDone is already running for this data directory",
            Self::Unavailable(_) => "ZeDone instance ownership could not be established",
        })
    }
}

impl std::error::Error for InstanceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Unavailable(error) => Some(error),
            Self::AlreadyRunning => None,
        }
    }
}

impl From<io::Error> for InstanceError {
    fn from(error: io::Error) -> Self {
        Self::Unavailable(error)
    }
}

pub struct Instance {
    _file: File,
    #[cfg(windows)]
    _update: File,
    discovery: Option<(std::path::PathBuf, Vec<u8>)>,
}

impl Instance {
    pub fn acquire(directory: &Path) -> Result<Self, InstanceError> {
        fs::create_dir_all(directory)?;
        let path = fs::canonicalize(directory)?.join("zedone.instance.lock");
        match fs::symlink_metadata(&path) {
            Ok(metadata) if !metadata.file_type().is_file() => {
                return Err(io::Error::other("invalid instance lock file").into());
            }
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => (),
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => {
                #[cfg(windows)]
                let update = {
                    use std::os::windows::fs::OpenOptionsExt;
                    let path = directory.join("zedone.update.lock");
                    match fs::symlink_metadata(&path) {
                        Ok(metadata) if metadata.file_type().is_file() => (),
                        Ok(_) => return Err(io::Error::other("invalid update lock file").into()),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {
                            match OpenOptions::new().write(true).create_new(true).open(&path) {
                                Ok(file) => drop(file),
                                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                                Err(error) => return Err(error.into()),
                            }
                        }
                        Err(error) => return Err(error.into()),
                    }
                    OpenOptions::new().read(true).share_mode(1).open(path)?
                };
                Ok(Self {
                    _file: file,
                    #[cfg(windows)]
                    _update: update,
                    discovery: None,
                })
            }
            Err(TryLockError::WouldBlock) => Err(InstanceError::AlreadyRunning),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }
}

impl Instance {
    pub fn publish(
        &mut self,
        directory: &Path,
        endpoint: &crate::desktop::Endpoint,
    ) -> io::Result<()> {
        use io::Write;
        let path = directory.join("zedone.instance.json");
        let bytes = serde_json::to_vec(endpoint)?;
        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        temporary.write_all(&bytes)?;
        temporary.as_file().sync_all()?;
        temporary.persist(&path).map_err(|e| e.error)?;
        self.discovery = Some((path, bytes));
        Ok(())
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        if let Some((path, bytes)) = &self.discovery
            && fs::read(path).ok().as_ref() == Some(bytes)
        {
            let _ = fs::remove_file(path);
        }
    }
}
