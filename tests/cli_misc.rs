use std::path::Path;
use std::process::Command;

/// Runs the devboard binary in `repo` with DEVBOARD_HOME = `home`, notices off, and extra env pairs; returns (stdout, stderr, exit code).
fn dev(home: &Path, repo: &Path, args: &[&str], env: &[(&str, &str)]) -> (String, String, i32) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_devboard"));
    c.args(args).current_dir(repo).env("DEVBOARD_HOME", home).env("DEVBOARD_NOTIFY", "0").env_remove("DEVBOARD_AGENT").env_remove("DEVBOARD_NOW");
    for (k, v) in env {
        c.env(k, v);
    }
    let o = c.output().unwrap();
    (String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into(), o.status.code().unwrap_or(-1))
}

#[test]
fn claim_expired_frees() {
    let t = tempfile::tempdir().unwrap();
    let (home, repo) = (t.path().join("home"), t.path().to_path_buf());
    dev(&home, &repo, &["init", "p", "--title", "P", "--repo", "."], &[]);
    dev(&home, &repo, &["add", "1", "--title", "A"], &[]);
    assert_eq!(dev(&home, &repo, &["claim", "1", "--as", "codex-1", "--ttl", "1m"], &[]).2, 0);
    assert_eq!(dev(&home, &repo, &["claim", "1", "--as", "claude-x"], &[]).2, 3);
    let later = chrono::Local::now() + chrono::Duration::hours(2);
    let later = later.to_rfc3339();
    let env = [("DEVBOARD_NOW", later.as_str())];
    assert_eq!(dev(&home, &repo, &["who"], &env).0, "nobody has claimed a card\n");
    let (out, _, code) = dev(&home, &repo, &["claim", "1", "--as", "claude-x"], &env);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("claimed: claude-x"));
}
