#![cfg(not(target_os = "android"))]
#![forbid(unsafe_code)]

use std::{
    fs::OpenOptions,
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::Duration,
};

struct Host {
    child: Child,
    output: Receiver<String>,
}

impl Host {
    fn start(directory: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_zedone-desktop"))
            .arg("--data-directory")
            .arg(directory)
            .arg("--no-browser")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, output) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            BufReader::new(stdout).read_line(&mut line).unwrap();
            let _ = sender.send(line);
        });
        Self { child, output }
    }

    fn line(&self) -> String {
        self.output.recv_timeout(Duration::from_secs(15)).unwrap()
    }

    fn ready(&mut self) {
        let line = self.line();
        if !line.trim().starts_with("http://") {
            let exited = self.child.try_wait().unwrap().is_some();
            if !exited {
                let _ = self.child.kill();
            }
            let status = self.child.wait().unwrap();
            let mut error = Vec::new();
            self.child
                .stderr
                .take()
                .unwrap()
                .take(4096)
                .read_to_end(&mut error)
                .unwrap();
            panic!(
                "host must publish a loopback endpoint: stdout_empty={}, exited_before_cleanup={exited}, success={}, stderr={}",
                line.is_empty(),
                status.success(),
                String::from_utf8_lossy(&error).trim()
            );
        }
        let address: std::net::SocketAddr = line
            .trim()
            .strip_prefix("http://")
            .expect("host must publish a loopback endpoint")
            .parse()
            .unwrap();
        assert!(address.ip().is_loopback());
        assert_ne!(address.port(), 0);
    }

    fn refused(&mut self, expected_substring: &str) {
        assert_eq!(self.line(), "", "a refused host must not expose HTTP");
        assert!(!self.child.wait().unwrap().success());
        let mut error = String::new();
        self.child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut error)
            .unwrap();
        assert!(
            error.contains(expected_substring),
            "expected stderr containing {expected_substring:?}, got {error:?}"
        );
    }

    fn reused(&mut self) {
        assert_eq!(self.line(), "", "a delegated launch must not bind HTTP");
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn occupied_directory_is_refused_before_database_or_http_and_unlock_allows_start() {
    let directory = tempfile::tempdir().unwrap();
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.path().join("zedone.instance.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let retained = lock.try_clone().unwrap();
    let mut refused = Host::start(directory.path());
    refused.refused("existing ZeDone instance is unavailable");
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    lock.unlock().unwrap();
    drop(lock);
    let mut host = Host::start(directory.path());
    host.ready();
    assert!(directory.path().join("zedone.sqlite").is_file());
    drop(retained);
}

#[test]
fn second_process_and_path_alias_reuse_running_owner_and_restart_after_crash() {
    let directory = tempfile::tempdir().unwrap();
    let mut host = Host::start(directory.path());
    host.ready();
    let database = directory.path().join("zedone.sqlite");
    let before = std::fs::read(&database).unwrap();
    let mut second = Host::start(&directory.path().join("."));
    second.reused();
    assert_eq!(std::fs::read(&database).unwrap(), before);
    drop(host);
    assert!(directory.path().join("zedone.instance.lock").is_file());
    let mut restarted = Host::start(directory.path());
    restarted.ready();
}

#[test]
fn independent_directories_have_independent_owners() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let mut first_host = Host::start(first.path());
    let mut second_host = Host::start(second.path());
    first_host.ready();
    second_host.ready();
    assert!(first.path().join("zedone.sqlite").is_file());
    assert!(second.path().join("zedone.sqlite").is_file());
}

#[test]
fn concurrent_start_has_exactly_one_http_owner() {
    let directory = tempfile::tempdir().unwrap();
    let first = Host::start(directory.path());
    let second = Host::start(directory.path());
    let first_line = first.line();
    let second_line = second.line();
    assert_ne!(first_line.is_empty(), second_line.is_empty());
    assert!(first_line.starts_with("http://127.0.0.1:") || first_line.is_empty());
    assert!(second_line.starts_with("http://127.0.0.1:") || second_line.is_empty());
}

#[test]
fn invalid_lock_file_fails_closed_without_opening_database() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir(directory.path().join("zedone.instance.lock")).unwrap();
    let mut refused = Host::start(directory.path());
    refused.refused("ZeDone could not start");
    assert!(!directory.path().join("zedone.sqlite").exists());
}
