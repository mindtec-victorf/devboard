use crate::error::{BoardError, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SHARED_FS: [&str; 10] = ["9p", "v9fs", "drvfs", "cifs", "smb3", "smbfs", "nfs", "nfs4", "afs", "ncpfs"];

pub struct HomeLock {
    dir: PathBuf,
}

/// Returns this machine's host name: HOSTNAME or COMPUTERNAME when set, else /etc/hostname, else `localhost`.
pub fn hostname() -> String {
    std::env::var("HOSTNAME")
        .ok()
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .filter(|h| !h.is_empty())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|h| h.trim().to_string()).filter(|h| !h.is_empty()))
        .unwrap_or_else(|| "localhost".into())
}

/// Returns whether the data root lives on a filesystem where SQLite's WAL cannot be trusted (a home shared between machines or between Windows and WSL): `DEVBOARD_SHARED=1|0` decides when set; on Linux the mount that holds the folder is looked up in /proc/mounts and 9p/v9fs/drvfs, SMB/CIFS, NFS, AFS and FUSE filesystems count as shared; on Windows a UNC path (`\\\\server\\share`) counts as shared; other cases return false.
pub fn detect_shared(home: &Path) -> bool {
    if let Some(forced) = shared_env() {
        return forced;
    }
    if cfg!(windows) {
        let s = home.to_string_lossy();
        return s.starts_with("\\\\") || s.starts_with("//");
    }
    if !cfg!(target_os = "linux") {
        return false;
    }
    let Ok(mounts) = std::fs::read_to_string("/proc/mounts") else { return false };
    let mut probe = home.to_path_buf();
    while !probe.exists() {
        if !probe.pop() {
            return false;
        }
    }
    let real = std::fs::canonicalize(&probe).unwrap_or(probe);
    let mut best: Option<(usize, String)> = None;
    for line in mounts.lines() {
        let mut parts = line.split_whitespace();
        let (_, Some(point), Some(fs)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let point = point.replace("\\040", " ");
        if crate::model::paths::is_within(&real, Path::new(&point)) && best.as_ref().is_none_or(|(n, _)| point.len() >= *n) {
            best = Some((point.len(), fs.to_string()));
        }
    }
    best.is_some_and(|(_, fs)| SHARED_FS.contains(&fs.as_str()) || fs.starts_with("fuse"))
}

/// Returns the shared mode forced by `DEVBOARD_SHARED` (`1` = shared, `0` = not shared), or None when it is unset or has another value.
pub fn shared_env() -> Option<bool> {
    match std::env::var("DEVBOARD_SHARED").ok()?.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// Returns whether a process id is alive on this machine: on Linux /proc/<pid> exists; on other Unix systems `kill -0 <pid>` succeeds; on Windows `tasklist` lists the pid; when the check itself cannot run, the process counts as alive.
fn pid_alive(pid: i64) -> bool {
    if cfg!(target_os = "linux") {
        return Path::new(&format!("/proc/{pid}")).exists();
    }
    let out = if cfg!(windows) {
        std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output()
    } else {
        std::process::Command::new("kill").args(["-0", &pid.to_string()]).output()
    };
    match out {
        Ok(o) if cfg!(windows) => String::from_utf8_lossy(&o.stdout).split_whitespace().any(|w| w == pid.to_string()),
        Ok(o) => o.status.success(),
        Err(_) => true,
    }
}

impl HomeLock {
    /// Takes the shared-home write lock by creating `<home>/.lock` (atomic on local and network filesystems) and writing `owner.json` {host, pid, ts}; retries every 50 ms for up to 30 s (on Windows a lock folder that another process is still deleting answers \"access denied\" and counts as taken). A lock older than 30 s whose owner process is gone on this host, or older than 120 s from any host, is removed with the warning `warning: removed a stale devboard lock held by <host>:<pid>`. Fails with `board is busy (another writer holds the lock for 30 s)`.
    pub fn acquire(home: &Path) -> Result<HomeLock> {
        let dir = home.join(".lock");
        let start = Instant::now();
        loop {
            match std::fs::create_dir(&dir) {
                Ok(()) => {
                    let owner = json!({"host": hostname(), "pid": std::process::id(), "ts": chrono::Local::now().timestamp()});
                    let _ = std::fs::write(dir.join("owner.json"), owner.to_string());
                    return Ok(HomeLock { dir });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists || (cfg!(windows) && e.kind() == std::io::ErrorKind::PermissionDenied) => {
                    if Self::break_if_stale(&dir) {
                        continue;
                    }
                    if start.elapsed() > Duration::from_secs(30) {
                        return Err(BoardError::Usage("board is busy (another writer holds the lock for 30 s)".into()));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Removes a stale lock folder (see `acquire`) and returns whether it did.
    fn break_if_stale(dir: &Path) -> bool {
        let owner: Value = std::fs::read_to_string(dir.join("owner.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        let age = match owner.get("ts").and_then(Value::as_i64) {
            Some(ts) => chrono::Local::now().timestamp() - ts,
            None => std::fs::metadata(dir).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).map(|d| d.as_secs() as i64).unwrap_or(0),
        };
        let host = owner.get("host").and_then(Value::as_str).unwrap_or("?").to_string();
        let pid = owner.get("pid").and_then(Value::as_i64).unwrap_or(0);
        let stale = (age > 30 && host == hostname() && !pid_alive(pid)) || age > 120;
        if stale {
            let _ = std::fs::remove_file(dir.join("owner.json"));
            if std::fs::remove_dir(dir).is_ok() {
                eprintln!("warning: removed a stale devboard lock held by {host}:{pid}");
                return true;
            }
        }
        false
    }
}

impl Drop for HomeLock {
    /// Releases the lock by removing `owner.json` and the lock folder.
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.dir.join("owner.json"));
        let _ = std::fs::remove_dir(&self.dir);
    }
}
