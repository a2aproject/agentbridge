// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! `register`'s own log, for `agentbridge logs`.
//!
//! Everything `register` prints (and what a harness inherits its stderr for)
//! still goes where the caller sent it, and is also appended to a file
//! next to the local lease: `<lease dir>/logs/<tool>-<pid>.log`, readable
//! by the owner only. The lease records the path, so `logs` finds an agent's
//! log from its name or labels alone.
//!
//! On Unix, standard output and error are each replaced by a pipe whose
//! reader thread copies to the original descriptor and to the file. At exit
//! the originals are put back, which closes the pipes, and the copies are
//! given a moment to finish, so the last lines reach the log. Elsewhere
//! there is no log file, and `logs` says so.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The log file, once [`start`] opened one.
static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

/// How long a log is kept after its agent stopped, for a late `logs`.
const KEEP_FOR: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

/// Where this agent's log is being written, if anywhere.
pub fn path() -> Option<&'static Path> {
    LOG_PATH.get().map(PathBuf::as_path)
}

/// The log path as the lease records it (empty when there is none).
pub fn lease_value() -> String {
    path().map(|p| p.display().to_string()).unwrap_or_default()
}

/// The log directory for leases under `registry_dir`.
pub fn dir(registry_dir: &Path) -> PathBuf {
    registry_dir.join("logs")
}

/// Start copying this process's output to its log. Best effort: when the
/// file can't be set up, `register` runs on without one and says why.
pub fn start(tool: &str) {
    let registry = agentbridge::local_registry::LocalAdapterRegistry::from_env();
    let dir = dir(registry.dir());
    let name = format!(
        "{}-{}.log",
        super::names::replace_runs(tool, super::names::slim_char),
        std::process::id()
    );
    match imp::start(&dir, &dir.join(name)) {
        Ok(path) => {
            let _ = LOG_PATH.set(path);
            prune(&dir, KEEP_FOR);
        }
        Err(e) => eprintln!("[agentbridge] no log for `agentbridge logs`: {e}"),
    }
}

/// Remove logs not written to for `keep`: their agents are long gone.
fn prune(dir: &Path, keep: std::time::Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "log") || Some(path.as_path()) == super::log::path() {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age > keep);
        if old {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(unix)]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd, RawFd};
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// The descriptors to put back at exit, and how to know the copies ended.
    struct Tee {
        restore: Vec<(RawFd, RawFd)>,
        done: Vec<Receiver<()>>,
    }

    static TEE: Mutex<Option<Tee>> = Mutex::new(None);

    pub(super) fn start(dir: &Path, path: &Path) -> Result<PathBuf, String> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("create {}: {e}", dir.display()))?;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("open {}: {e}", path.display()))?;
        let file = Arc::new(Mutex::new(file));

        let mut tee = Tee {
            restore: Vec::new(),
            done: Vec::new(),
        };
        for fd in [libc::STDOUT_FILENO, libc::STDERR_FILENO] {
            // SAFETY: dup of a standard descriptor; the result is checked.
            let original = unsafe { libc::dup(fd) };
            if original < 0 {
                return Err(format!("dup: {}", std::io::Error::last_os_error()));
            }
            // A second copy for the thread, so putting `original` back at
            // exit doesn't pull the descriptor out from under it.
            // SAFETY: as above.
            let to_original = unsafe { libc::dup(original) };
            if to_original < 0 {
                return Err(format!("dup: {}", std::io::Error::last_os_error()));
            }
            // SAFETY: `to_original` is a fresh descriptor this file owns.
            let to_original = unsafe { File::from_raw_fd(to_original) };
            let (mut reader, writer) =
                std::io::pipe().map_err(|e| format!("pipe: {e}"))?;
            // SAFETY: both descriptors are open; dup2 replaces `fd`.
            if unsafe { libc::dup2(writer.as_raw_fd(), fd) } < 0 {
                return Err(format!("dup2: {}", std::io::Error::last_os_error()));
            }
            drop(writer);
            let (sent, done) = channel();
            let file = Arc::clone(&file);
            std::thread::spawn(move || {
                copy(&mut reader, to_original, &file);
                let _ = sent.send(());
            });
            tee.restore.push((fd, original));
            tee.done.push(done);
        }
        *TEE.lock().unwrap_or_else(|e| e.into_inner()) = Some(tee);
        // SAFETY: registers a plain `extern "C"` function.
        unsafe { libc::atexit(finish) };
        Ok(path.to_path_buf())
    }

    /// Copy until the pipe closes. A gone terminal doesn't stop the log.
    fn copy(reader: &mut impl Read, mut original: File, file: &Mutex<File>) {
        let mut buf = [0u8; 8192];
        let mut original_ok = true;
        loop {
            let n = match reader.read(&mut buf) {
                Ok(0) => return,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            };
            if original_ok {
                original_ok = original.write_all(&buf[..n]).is_ok();
            }
            if let Ok(mut file) = file.lock() {
                let _ = file.write_all(&buf[..n]);
            }
        }
    }

    /// At exit: put the original descriptors back, which closes the pipes'
    /// write ends, and wait briefly for the copies to drain. A harness that
    /// inherited stderr may hold a pipe open, hence the bound.
    extern "C" fn finish() {
        let Some(tee) = TEE.lock().ok().and_then(|mut t| t.take()) else {
            return;
        };
        for (fd, original) in &tee.restore {
            // SAFETY: both descriptors are open.
            unsafe { libc::dup2(*original, *fd) };
        }
        let deadline = Instant::now() + Duration::from_millis(500);
        for done in &tee.done {
            let left = deadline.saturating_duration_since(Instant::now());
            let _ = done.recv_timeout(left);
        }
    }
}

#[cfg(not(unix))]
mod imp {
    use std::path::{Path, PathBuf};

    pub(super) fn start(_dir: &Path, _path: &Path) -> Result<PathBuf, String> {
        Err("per-agent logs are only written on Unix".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_logs_are_pruned_and_recent_ones_kept() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("codex-1.log");
        let new = dir.path().join("codex-2.log");
        let other = dir.path().join("notes.txt");
        for p in [&old, &new, &other] {
            std::fs::write(p, b"x").unwrap();
        }
        let week_ago = std::time::SystemTime::now() - KEEP_FOR - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(week_ago)
            .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&other)
            .unwrap()
            .set_modified(week_ago)
            .unwrap();

        prune(dir.path(), KEEP_FOR);
        assert!(!old.exists(), "a log idle for longer than a week goes");
        assert!(new.exists(), "a recent log stays");
        assert!(other.exists(), "only .log files are pruned");
    }
}
