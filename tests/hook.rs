use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Runs `devboard <args>` for `home` from `cwd` with extra env, feeding `stdin`; returns (stdout, stderr, code, elapsed).
fn run(home: &Path, cwd: &Path, args: &[&str], env: &[(&str, &str)], stdin: &str) -> (String, String, i32, Duration) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_devboard"));
    c.args(args).current_dir(cwd).env("DEVBOARD_HOME", home).env("DEVBOARD_NOTIFY", "0").env_remove("DEVBOARD_ROLLOUTS").env_remove("DEVBOARD_LANG").env_remove("DEVBOARD_TEMPLATE").env_remove("BOARD_ACTOR").env_remove("DEVBOARD_AGENT");
    for (k, v) in env {
        c.env(k, v);
    }
    let start = Instant::now();
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let o = child.wait_with_output().unwrap();
    (String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into(), o.status.code().unwrap_or(-1), start.elapsed())
}

/// Builds a board `p` whose repo is the temp dir, with card 1 assigned to any agent and titled `title`; returns (temp guard, home, repo).
fn board(title: &str, env: &[(&str, &str)]) -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let (home, repo) = (t.path().join("home"), t.path().join("repo"));
    std::fs::create_dir_all(&repo).unwrap();
    assert_eq!(run(&home, &repo, &["init", "p", "--title", "P", "--repo", "."], env, "").2, 0);
    assert_eq!(run(&home, &repo, &["add", "1", "--title", title, "--for", "agent"], env, "").2, 0);
    (t, home, repo)
}

/// Returns the hook payload for an event in `repo` with session id s1.
fn payload(event: &str, repo: &Path) -> String {
    serde_json::json!({"hook_event_name": event, "cwd": repo, "session_id": "s1"}).to_string()
}

#[test]
fn hook_ascii_escapes() {
    let title = format!("A{}{}o {} {}", '\u{e7}', '\u{e3}', '\u{b7}', '\u{2713}');
    let (_t, home, repo) = board(&title, &[]);
    let (out, _, code, _) = run(&home, &repo, &["hook"], &[], &payload("UserPromptSubmit", &repo));
    assert_eq!(code, 0);
    let escaped = format!("A{0}00e7{0}00e3o {0}00b7 {0}2713", "\\u");
    assert!(out.contains(&escaped), "{out}");
    assert!(out.is_ascii());
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(v["hookSpecificOutput"]["additionalContext"].as_str().unwrap().contains(&title));
}

#[test]
fn hook_silent_on_locked_db() {
    let env = [("DEVBOARD_SHARED", "1")];
    let (_t, home, repo) = board("A", &env);
    let conn = rusqlite::Connection::open(home.join("devboard.db")).unwrap();
    conn.execute_batch("BEGIN EXCLUSIVE; UPDATE cards SET updated = updated;").unwrap();
    let (out, err, code, took) = run(&home, &repo, &["hook"], &env, &payload("SessionStart", &repo));
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    assert!(took < Duration::from_millis(1000), "{took:?}");
    conn.execute_batch("ROLLBACK").unwrap();
}

#[test]
fn hook_silent_on_corrupt_db() {
    let (_t, home, repo) = board("A", &[]);
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(home.join(format!("devboard.db{ext}")));
    }
    std::fs::write(home.join("devboard.db"), b"this is not a database at all, just garbage bytes......").unwrap();
    let (out, err, code, _) = run(&home, &repo, &["hook"], &[], &payload("SessionStart", &repo));
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    let (out, _, code, _) = run(&home, &repo, &["hint"], &[], "");
    assert_eq!((out.as_str(), code), ("", 0));
}

#[test]
fn hook_reuses_0x_seen_files() {
    let (_t, home, repo) = board("A", &[]);
    std::fs::create_dir_all(home.join(".seen")).unwrap();
    std::fs::write(home.join(".seen/s1.json"), "[\"a:1:agent\"]").unwrap();
    let (out, _, code, _) = run(&home, &repo, &["hook"], &[], &payload("UserPromptSubmit", &repo));
    assert_eq!((out.as_str(), code), ("", 0));
    assert_eq!(run(&home, &repo, &["ask", "1", "q?"], &[], "").2, 0);
    assert_eq!(run(&home, &repo, &["reply", "1", "1", "yes", "--by", "human"], &[], "").2, 0);
    let (out, _, _, _) = run(&home, &repo, &["hook"], &[], &payload("UserPromptSubmit", &repo));
    assert!(out.contains("the user answered agent's request"), "{out}");
}

#[cfg(unix)]
#[test]
fn hook_never_migrates() {
    let t = tempfile::tempdir().unwrap();
    let tar = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/homes/rich.tar.gz");
    assert!(Command::new("tar").arg("-xzf").arg(&tar).arg("-C").arg(t.path()).status().unwrap().success());
    let home = t.path().join("home");
    let conn_free = !home.join("devboard.db").exists();
    assert!(conn_free);
    let (out, _, code, _) = run(&home, t.path(), &["hint", "--cwd", "/nowhere"], &[], "");
    assert_eq!((out.as_str(), code), ("", 0));
    let repo = t.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let mut board: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(home.join("p/board.json")).unwrap()).unwrap();
    board["repos"] = serde_json::json!([repo]);
    std::fs::write(home.join("p/board.json"), board.to_string()).unwrap();
    let (out, _, code, _) = run(&home, t.path(), &["hook"], &[], &serde_json::json!({"hook_event_name": "SessionStart", "cwd": repo}).to_string());
    assert_eq!(code, 0);
    assert!(out.contains("Board p: 4 cards"), "{out}");
    assert!(!home.join("devboard.db").exists() && home.join("p/board.json").exists(), "the hook must not migrate");
}

/// Returns the active claim of card `card` on board p as {agent, until, ...}, or Null.
fn claim(home: &Path, repo: &Path, card: &str) -> serde_json::Value {
    let (out, _, code, _) = run(home, repo, &["who", "--json"], &[], "");
    assert_eq!(code, 0, "{out}");
    let all: Vec<serde_json::Value> = serde_json::from_str(&out).unwrap();
    all.into_iter().find(|c| c["card"] == card).unwrap_or(serde_json::Value::Null)
}

const SESSION: [(&str, &str); 2] = [("DEVBOARD_SESSION", "s1"), ("DEVBOARD_AGENT", "claude-s1")];

#[test]
fn session_start_names_the_session_in_the_env_file() {
    let (t, home, repo) = board("x", &[]);
    let env_file = t.path().join("env.sh");
    let f = env_file.to_str().unwrap();
    let start = serde_json::json!({"hook_event_name": "SessionStart", "cwd": repo, "session_id": "0f3a9c1e-77b2-4d1a-9f00-aa11bb22cc33"}).to_string();
    assert_eq!(run(&home, &repo, &["hook"], &[("CLAUDE_ENV_FILE", f)], &start).2, 0);
    let text = std::fs::read_to_string(&env_file).unwrap();
    assert!(text.contains("export DEVBOARD_SESSION=0f3a9c1e-77b2-4d1a-9f00-aa11bb22cc33\n"), "{text}");
    assert!(text.contains("export DEVBOARD_AGENT=claude-0f3a9c1e\n"), "{text}");
    std::fs::remove_file(&env_file).unwrap();
    assert_eq!(run(&home, &repo, &["hook"], &[("CLAUDE_ENV_FILE", f), ("DEVBOARD_AGENT", "codex-1")], &start).2, 0);
    let text = std::fs::read_to_string(&env_file).unwrap();
    assert!(text.contains("DEVBOARD_SESSION") && !text.contains("DEVBOARD_AGENT"), "{text}");
}

#[test]
fn writes_from_a_session_claim_the_card() {
    let (_t, home, repo) = board("x", &[]);
    assert_eq!(run(&home, &repo, &["note", "1", "plain write"], &[("DEVBOARD_AGENT", "claude-s1")], "").2, 0);
    assert!(claim(&home, &repo, "1").is_null(), "no session, no claim");
    assert_eq!(run(&home, &repo, &["note", "1", "started"], &SESSION, "").2, 0);
    assert_eq!(claim(&home, &repo, "1")["agent"], "claude-s1");
    assert_eq!(run(&home, &repo, &["move", "1", "done"], &SESSION, "").2, 0);
    assert!(claim(&home, &repo, "1").is_null(), "done releases the claim");
}

#[test]
fn writes_from_a_session_leave_another_agents_claim() {
    let (_t, home, repo) = board("x", &[]);
    assert_eq!(run(&home, &repo, &["claim", "1", "--as", "codex-1"], &[], "").2, 0);
    let (_, err, code, _) = run(&home, &repo, &["note", "1", "hi"], &SESSION, "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(claim(&home, &repo, "1")["agent"], "codex-1");
}

#[test]
fn prompts_renew_and_session_end_releases_the_sessions_claims() {
    let (_t, home, repo) = board("x", &[]);
    assert_eq!(run(&home, &repo, &["claim", "1", "--ttl", "30m"], &SESSION, "").2, 0);
    let before = claim(&home, &repo, "1")["until"].clone();
    assert_eq!(run(&home, &repo, &["hook"], &[], &payload("UserPromptSubmit", &repo)).2, 0);
    let after = claim(&home, &repo, "1");
    assert_eq!(after["agent"], "claude-s1");
    assert!(after["until"].as_str() > before.as_str(), "{before} -> {after}");
    assert_eq!(run(&home, &repo, &["hook"], &[], &payload("UserPromptSubmit", &repo)).2, 0);
    let (out, _, _, _) = run(&home, &repo, &["history", "--json"], &[], "");
    assert_eq!(out.matches("\"claim\"").count(), 2, "a claim with more than an hour left is not renewed again");
    assert_eq!(run(&home, &repo, &["hook"], &[], &payload("SessionEnd", &repo)).2, 0);
    assert!(claim(&home, &repo, "1").is_null());
}
