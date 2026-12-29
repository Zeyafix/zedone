use crate::desktop;
use std::path::PathBuf;

pub fn run(directory: PathBuf, open_window: bool) -> desktop::Result<()> {
    crate::windows_host::run(directory, open_window)
}
