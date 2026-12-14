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
//! given a moment to finish, so the last lines reach the log; the lease is
//! removed only then. Elsewhere there is no log file, and `logs` says so.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use agentbridge::local_registry::LocalAdapterLease;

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
/// file can't be set up, `register` runs on without one and says why. Only
/// for a run that writes a local lease, since `logs` finds the log through it.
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
            let live: HashSet<PathBuf> = registry
                .list_live()
                .unwrap_or_default()
                .into_iter()
                .filter(|r| !r.log.is_empty())
                .map(|r| PathBuf::from(r.log))
                .collect();
            prune(&dir, KEEP_FOR, &live);
        }
        Err(e) => eprintln!("[agentbridge] no log for `agentbridge logs`: {e}"),
    }
}

/// Keep `lease` until the log has the last of this process's output, so
/// `logs` doesn't see the agent stop before then. Hands it back when there
/// is no log to wait for.
pub fn hold_lease(lease: LocalAdapterLease) -> Option<LocalAdapterLease> {
    imp::hold_lease(lease)
}

/// The PID in a log's name, `<tool>-<pid>.log`.
fn log_pid(path: &Path) -> Option<u32> {
    let stem = path.file_stem()?.to_str()?;
    stem.rsplit_once('-')?.1.parse().ok()
}

/// Remove logs not written to for `keep` whose agent is gone: no process
/// with the PID in the name runs, and no live lease names the log.
fn prune(dir: &Path, keep: std::time::Duration, live: &HashSet<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "log")
            || Some(path.as_path()) == super::log::path()
            || live.contains(&path)
            || log_pid(&path).is_some_and(agentbridge::local_registry::pid_is_alive)
        {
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
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use agentbridge::local_registry::LocalAdapterLease;

    /// The descriptors to put back at exit, and how to know the copies ended.
    struct Tee {
        restore: Vec<(RawFd, OwnedFd)>,
        done: Vec<Receiver<()>>,
        /// The local lease, removed once the log is complete.
        lease: Option<LocalAdapterLease>,
    }

    impl Tee {
        /// Put the original descriptors back, which closes the pipes.
        fn put_back(&self) {
            for (fd, original) in &self.restore {
                // SAFETY: both descriptors are open; dup2 replaces `fd`.
                unsafe { libc::dup2(original.as_raw_fd(), *fd) };
            }
        }
    }

    static TEE: Mutex<Option<Tee>> = Mutex::new(None);

    pub(super) fn start(dir: &Path, path: &Path) -> Result<PathBuf, String> {
        // The lease folder first: `logs` trusts the log folder only inside
        // a real lease folder of ours.
        if let Some(parent) = dir.parent() {
            private_dir(parent)?;
        }
        private_dir(dir)?;
        let file = Arc::new(Mutex::new(create_log(path)?));

        let mut tee = Tee {
            restore: Vec::new(),
            done: Vec::new(),
            lease: None,
        };
        for fd in [libc::STDOUT_FILENO, libc::STDERR_FILENO] {
            if let Err(e) = redirect(fd, &file, &mut tee) {
                tee.put_back();
                return Err(e);
            }
        }
        *TEE.lock().unwrap_or_else(|e| e.into_inner()) = Some(tee);
        // SAFETY: registers a plain `extern "C"` function.
        unsafe { libc::atexit(finish) };
        Ok(path.to_path_buf())
    }

    /// Replace `fd` with a pipe whose reader copies to the original and to
    /// `file`. Once `fd` is replaced, `tee` knows how to put it back.
    fn redirect(fd: RawFd, file: &Arc<Mutex<File>>, tee: &mut Tee) -> Result<(), String> {
        let original = dup_cloexec(fd)?;
        // A second copy for the thread, so putting `original` back at exit
        // doesn't pull the descriptor out from under it.
        let to_original = File::from(dup_cloexec(original.as_raw_fd())?);
        let (mut reader, writer) = std::io::pipe().map_err(|e| format!("pipe: {e}"))?;
        // SAFETY: both descriptors are open; dup2 replaces `fd`.
        if unsafe { libc::dup2(writer.as_raw_fd(), fd) } < 0 {
            return Err(format!("dup2: {}", std::io::Error::last_os_error()));
        }
        drop(writer);
        tee.restore.push((fd, original));
        let (sent, done) = channel();
        let file = Arc::clone(file);
        std::thread::Builder::new()
            .name("agentbridge-log".to_string())
            .spawn(move || {
                copy(&mut reader, to_original, &file);
                let _ = sent.send(());
            })
            .map_err(|e| format!("spawn: {e}"))?;
        tee.done.push(done);
        Ok(())
    }

    /// A copy of `fd` that child processes don't inherit.
    fn dup_cloexec(fd: RawFd) -> Result<OwnedFd, String> {
        // SAFETY: F_DUPFD_CLOEXEC only duplicates `fd`; the result is checked.
        let dup = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
        if dup < 0 {
            return Err(format!("dup: {}", std::io::Error::last_os_error()));
        }
        // SAFETY: `dup` is a fresh descriptor nothing else owns.
        Ok(unsafe { OwnedFd::from_raw_fd(dup) })
    }

    /// Create `dir` if needed and make sure it is a real directory of ours
    /// that only we can use, like `record`'s config root parent.
    pub(super) fn private_dir(dir: &Path) -> Result<(), String> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("create {}: {e}", dir.display()))?;
        let meta = std::fs::symlink_metadata(dir)
            .map_err(|e| format!("inspect {}: {e}", dir.display()))?;
        if !meta.is_dir() {
            return Err(format!("{} is not a directory (a symlink?)", dir.display()));
        }
        // SAFETY: geteuid has no preconditions and cannot fail.
        let me = unsafe { libc::geteuid() };
        if meta.uid() != me {
            return Err(format!("{} belongs to another user", dir.display()));
        }
        if meta.mode() & 0o777 != 0o700 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| format!("chmod {}: {e}", dir.display()))?;
        }
        Ok(())
    }

    /// A new log file only the owner can read. This process owns its PID, so
    /// a file already at `path` is a dead agent's log or something planted:
    /// it goes, and nothing is written through it.
    pub(super) fn create_log(path: &Path) -> Result<File, String> {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("remove stale {}: {e}", path.display())),
        }
        OpenOptions::new()
            .append(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
            .map_err(|e| format!("open {}: {e}", path.display()))
    }

    pub(super) fn hold_lease(lease: LocalAdapterLease) -> Option<LocalAdapterLease> {
        let mut tee = TEE.lock().unwrap_or_else(|e| e.into_inner());
        match tee.as_mut() {
            Some(tee) => {
                tee.lease = Some(lease);
                None
            }
            None => Some(lease),
        }
    }

    /// Copy until the pipe closes. A gone terminal doesn't stop the log.
    pub(super) fn copy(reader: &mut impl Read, mut original: impl Write, file: &Mutex<File>) {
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

    /// At exit: flush what Rust still buffers, put the original descriptors
    /// back, which closes the pipes' write ends, and wait briefly for the
    /// copies to drain. A harness that inherited stderr may hold a pipe
    /// open, hence the bound. The lease goes last, so `logs` reads the whole
    /// log before it sees the agent stop.
    extern "C" fn finish() {
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        let Some(tee) = TEE.lock().ok().and_then(|mut t| t.take()) else {
            return;
        };
        tee.put_back();
        let deadline = Instant::now() + Duration::from_millis(500);
        for done in &tee.done {
            let left = deadline.saturating_duration_since(Instant::now());
            let _ = done.recv_timeout(left);
        }
        drop(tee);
    }
}

#[cfg(not(unix))]
mod imp {
    use std::path::{Path, PathBuf};

    use agentbridge::local_registry::LocalAdapterLease;

    pub(super) fn start(_dir: &Path, _path: &Path) -> Result<PathBuf, String> {
        Err("per-agent logs are only written on Unix".to_string())
    }

    pub(super) fn hold_lease(lease: LocalAdapterLease) -> Option<LocalAdapterLease> {
        Some(lease)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PID no process has: past the largest PID any system hands out.
    const DEAD_PID: u32 = 999_999_999;

    fn age(path: &Path, by: std::time::Duration) {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - by)
            .unwrap();
    }

    #[test]
    fn old_logs_are_pruned_and_recent_ones_kept() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join(format!("codex-{DEAD_PID}.log"));
        let new = dir.path().join(format!("codex-{}.log", DEAD_PID - 1));
        let other = dir.path().join("notes.txt");
        for p in [&old, &new, &other] {
            std::fs::write(p, b"x").unwrap();
        }
        let week = KEEP_FOR + std::time::Duration::from_secs(60);
        age(&old, week);
        age(&other, week);

        prune(dir.path(), KEEP_FOR, &HashSet::new());
        assert!(!old.exists(), "a log idle for longer than a week goes");
        assert!(new.exists(), "a recent log stays");
        assert!(other.exists(), "only .log files are pruned");
    }

    #[test]
    fn a_live_agents_idle_log_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let running = dir.path().join(format!("codex-{}.log", std::process::id()));
        let leased = dir.path().join(format!("goose-{DEAD_PID}.log"));
        for p in [&running, &leased] {
            std::fs::write(p, b"x").unwrap();
            age(p, KEEP_FOR + std::time::Duration::from_secs(60));
        }

        prune(dir.path(), KEEP_FOR, &HashSet::from([leased.clone()]));
        assert!(running.exists(), "its PID still runs");
        assert!(leased.exists(), "a live lease names it");
    }

    #[test]
    fn the_pid_is_read_from_the_log_name() {
        assert_eq!(log_pid(Path::new("/x/claude-code-42.log")), Some(42));
        assert_eq!(log_pid(Path::new("/x/codex.log")), None);
    }

    #[cfg(unix)]
    mod unix {
        use std::io::{Read, Write};
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        use std::sync::Mutex;

        use super::super::imp::{copy, create_log, private_dir};

        fn mode(path: &std::path::Path) -> u32 {
            std::fs::symlink_metadata(path).unwrap().mode() & 0o777
        }

        #[test]
        fn the_log_dir_is_made_private() {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path().join("agentbridge-local/logs");
            private_dir(&dir).unwrap();
            assert_eq!(mode(&dir), 0o700);

            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            private_dir(&dir).unwrap();
            assert_eq!(mode(&dir), 0o700, "a loose mode is tightened");
        }

        #[test]
        fn a_symlinked_log_dir_is_refused() {
            let root = tempfile::tempdir().unwrap();
            let elsewhere = root.path().join("elsewhere");
            std::fs::create_dir(&elsewhere).unwrap();
            let dir = root.path().join("logs");
            std::os::unix::fs::symlink(&elsewhere, &dir).unwrap();
            let err = private_dir(&dir).unwrap_err();
            assert!(err.contains("not a directory"), "{err}");
        }

        #[test]
        fn the_log_is_a_new_private_file() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("codex-1.log");
            std::fs::write(&path, b"a dead agent's run\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            let mut file = create_log(&path).unwrap();
            file.write_all(b"new\n").unwrap();
            assert_eq!(
                std::fs::read(&path).unwrap(),
                b"new\n",
                "the stale log is replaced"
            );
            assert_eq!(mode(&path), 0o600);
        }

        #[test]
        fn a_planted_symlink_is_not_written_through() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("target");
            std::fs::write(&target, b"keep").unwrap();
            let path = dir.path().join("codex-1.log");
            std::os::unix::fs::symlink(&target, &path).unwrap();
            create_log(&path).unwrap().write_all(b"log").unwrap();
            assert_eq!(std::fs::read(&target).unwrap(), b"keep");
            assert!(std::fs::symlink_metadata(&path).unwrap().is_file());
        }

        /// Takes nothing: a terminal that went away.
        struct Gone;

        impl Write for Gone {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        #[test]
        fn output_goes_to_the_original_and_the_log() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("codex-1.log");
            let file = Mutex::new(create_log(&path).unwrap());
            let mut original = Vec::new();
            copy(&mut &b"one\ntwo\n"[..], &mut original, &file);
            assert_eq!(original, b"one\ntwo\n");
            assert_eq!(std::fs::read(&path).unwrap(), b"one\ntwo\n");
        }

        #[test]
        fn the_log_is_written_after_the_original_is_gone() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("codex-1.log");
            let file = Mutex::new(create_log(&path).unwrap());
            let (mut reader, mut writer) = std::io::pipe().unwrap();
            let copier = std::thread::spawn(move || copy(&mut reader, Gone, &file));
            writer.write_all(b"still logged\n").unwrap();
            drop(writer);
            copier.join().unwrap();
            let mut logged = String::new();
            std::fs::File::open(&path)
                .unwrap()
                .read_to_string(&mut logged)
                .unwrap();
            assert_eq!(logged, "still logged\n");
        }

        /// Set in the child of [`register_output_is_logged_until_exit`].
        const CHILD: &str = "AGENTBRIDGE_TEST_LOG_CHILD";

        /// The child's side: start the log as `register` does, hold a lease
        /// until exit, and print to both streams. Does nothing in a normal run.
        #[test]
        fn log_child() {
            if std::env::var_os(CHILD).is_none() {
                return;
            }
            super::super::start("codex");
            let registry = agentbridge::local_registry::LocalAdapterRegistry::from_env();
            let rec = agentbridge::local_registry::LocalAdapterRecord {
                name: "codex".to_string(),
                did: "did:key:zA".to_string(),
                slim_endpoint: String::new(),
                a2a_url: "http://127.0.0.1:1".to_string(),
                a2a_binding: Default::default(),
                pid: std::process::id(),
                slim_name: String::new(),
                labels: Default::default(),
                log: super::super::lease_value(),
            };
            let lease = registry.publish(&rec).unwrap();
            assert!(super::super::hold_lease(lease).is_none(), "the log keeps the lease");
            println!("\nlog={}", rec.log);
            eprintln!("to stderr");
            print!("last words, no newline");
        }

        #[test]
        fn register_output_is_logged_until_exit() {
            let tmp = tempfile::tempdir().unwrap();
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "commands::log::tests::unix::log_child", "--nocapture"])
                .args(["--test-threads", "1"])
                .env(CHILD, "1")
                .env("AGENTBRIDGE_TMP_DIR", tmp.path())
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&child.stdout);
            let stderr = String::from_utf8_lossy(&child.stderr);
            assert!(child.status.success(), "{stdout}\n{stderr}");
            let log = stdout
                .lines()
                .find_map(|l| l.strip_prefix("log="))
                .unwrap_or_else(|| panic!("the child names its log:\n{stdout}\n{stderr}"));
            assert!(log.starts_with(tmp.path().to_str().unwrap()), "{log}");
            assert!(stderr.contains("to stderr"), "the caller still gets stderr");

            let logged = std::fs::read_to_string(log).unwrap();
            assert!(logged.contains(&format!("log={log}")), "{logged}");
            assert!(logged.contains("to stderr"), "{logged}");
            assert!(
                logged.contains("last words, no newline"),
                "output flushed at exit reaches the log: {logged}"
            );
            assert_eq!(mode(std::path::Path::new(log)), 0o600);

            let left: Vec<_> = std::fs::read_dir(tmp.path().join("agentbridge-local"))
                .unwrap()
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .collect();
            assert!(left.is_empty(), "the lease went at exit: {left:?}");
        }
    }
}
