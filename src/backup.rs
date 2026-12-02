use crate::error::{BoardError, Result};
use crate::store::db::Db;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Returns the file that keeps the backup folder: `<home>/backup.json`.
fn setting(home: &Path) -> PathBuf {
    home.join("backup.json")
}

/// Returns the backup folder saved by `set`, or None when backups are off or the setting cannot be read.
pub fn target(home: &Path) -> Option<PathBuf> {
    let v: Value = serde_json::from_slice(&std::fs::read(setting(home)).ok()?).ok()?;
    v.get("to").and_then(Value::as_str).filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// Runs git with `args` in `dir` and returns its trimmed stdout; fails with `git <args>: <stderr>` on a non-zero exit and with `git not found` when git cannot be started.
fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let o = Command::new("git").arg("-C").arg(dir).args(args).output().map_err(|_| BoardError::Usage("git not found: install git to back up the boards".into()))?;
    if !o.status.success() {
        return Err(BoardError::Io(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim())));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// Saves `to` (made absolute) as the backup folder, creating it and running `git init` there when it is not inside a git repository yet; returns the folder. Refuses the data folder itself or a folder inside it.
pub fn set(home: &Path, to: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(to)?;
    let to = std::fs::canonicalize(to)?;
    let data = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    if to.starts_with(&data) {
        return Err(BoardError::Usage(format!("the backup folder must be outside the data folder {}", data.display())));
    }
    if git(&to, &["rev-parse", "--is-inside-work-tree"]).is_err() {
        git(&to, &["init", "-q"])?;
    }
    let shown = to.to_string_lossy().trim_start_matches(r"\?\").to_string();
    std::fs::create_dir_all(home)?;
    std::fs::write(setting(home), json!({"to": shown}).to_string())?;
    Ok(PathBuf::from(shown))
}

/// Turns backups off by removing the setting; returns whether they were on.
pub fn off(home: &Path) -> Result<bool> {
    match std::fs::remove_file(setting(home)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Backs up every board to the saved folder: writes them as text files (as `export --to` does), commits when anything changed (as `AnyBoard <git identity>`, or `AnyBoard <anyboard@localhost>` when git has none) and pushes when the folder has a remote. Returns a one-line report: nothing changed, the commit made, and whether the push worked; fails when backups are off or git fails before the commit.
pub fn run(home: &Path) -> Result<String> {
    let to = target(home).ok_or_else(|| BoardError::Usage("backups are off: run devboard backup --to <folder>".into()))?;
    let Some(db) = Db::open_ro(home)? else { return Ok("backup: no boards yet".into()) };
    crate::migrate::export::export_files(&db, &to, true)?;
    drop(db);
    git(&to, &["add", "-A"])?;
    if git(&to, &["status", "--porcelain"])?.is_empty() {
        return Ok(format!("backup: nothing changed in {}", to.display()));
    }
    let msg = format!("AnyBoard backup {}", crate::model::time::now());
    let mut args = vec![];
    if git(&to, &["config", "user.email"]).is_err() {
        args.extend(["-c", "user.name=AnyBoard", "-c", "user.email=anyboard@localhost"]);
    }
    args.extend(["commit", "-q", "-m", &msg]);
    git(&to, &args)?;
    let sha = git(&to, &["rev-parse", "--short", "HEAD"])?;
    let mut report = format!("backup: committed {sha} in {}", to.display());
    if !git(&to, &["remote"])?.is_empty() {
        match git(&to, &["push", "-q"]) {
            Ok(_) => report.push_str(", pushed"),
            Err(e) => report.push_str(&format!(", push failed ({e})")),
        }
    }
    Ok(report)
}

/// Keeps the backup current while the page or the app runs: every minute, when a backup folder is set and the history has a newer event than at the last backup, runs `run`. Failures are retried on the next change; nothing is printed.
pub fn watch(home: PathBuf) {
    std::thread::spawn(move || {
        let mut last = -1i64;
        loop {
            if target(&home).is_some() {
                let seq = Db::open_ro(&home).ok().flatten().and_then(|db| db.conn.query_row("SELECT coalesce(max(seq), 0) FROM events", [], |r| r.get::<_, i64>(0)).ok());
                if let Some(seq) = seq.filter(|s| *s != last) {
                    if run(&home).is_ok() {
                        last = seq;
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    });
}
