use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Extracts a fixture tarball into a fresh temp dir and returns (temp dir guard, its path).
fn fixture(name: &str) -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let tar = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/homes/{name}.tar.gz"));
    assert!(Command::new("tar").arg("-xzf").arg(&tar).arg("-C").arg(t.path()).status().unwrap().success());
    let p = t.path().to_path_buf();
    (t, p)
}

/// Runs the devboard binary with DEVBOARD_HOME = `home` from `cwd`; returns (stdout, stderr, exit code).
fn dev(home: &Path, cwd: &Path, args: &[&str]) -> (String, String, i32) {
    let o = Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(args)
        .current_dir(cwd)
        .env("DEVBOARD_HOME", home)
        .env("DEVBOARD_NOTIFY", "0").env_remove("DEVBOARD_ROLLOUTS").env_remove("DEVBOARD_LANG").env_remove("DEVBOARD_TEMPLATE").env_remove("BOARD_ACTOR")
        .env("TZ", "America/Sao_Paulo")
        .env_remove("DEVBOARD_AGENT")
        .env_remove("DEVBOARD_ROLLOUTS")
        .output()
        .unwrap();
    (String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into(), o.status.code().unwrap_or(-1))
}

/// Returns every file under `root` with its bytes, keyed by the path relative to `root`, keeping only 0.7 data files (board.json, cards/*.json, cards/*.jsonl, _archive.jsonl).
fn data_files(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            let keep = rel == "_archive.jsonl"
                || rel.ends_with("/board.json")
                || (rel.contains("/cards/") && (rel.ends_with(".json") || rel.ends_with(".jsonl")));
            if keep && !rel.starts_with("_legacy") && !rel.starts_with("rollouts") {
                out.push((rel, std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn migrate_roundtrip_bytes() {
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    let before = data_files(&home);
    assert!(before.len() > 10);
    let (_, err, code) = dev(&home, &dir, &["migrate"]);
    assert_eq!(code, 0, "{err}");
    let out = dir.join("out");
    let (_, err, code) = dev(&home, &dir, &["export", "--format", "files", "--to", &out.to_string_lossy()]);
    assert_eq!(code, 0, "{err}");
    let after = data_files(&out);
    assert_eq!(before.iter().map(|f| &f.0).collect::<Vec<_>>(), after.iter().map(|f| &f.0).collect::<Vec<_>>());
    for ((name, a), (_, b)) in before.iter().zip(after.iter()) {
        assert!(a == b, "{name} differs after import + export");
    }
}

#[test]
fn migrate_moves_legacy_and_keeps_the_rest() {
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    let (_, err, code) = dev(&home, &dir, &["summary", "--board", "p"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.starts_with("migrated 3 boards, 5 cards, "), "{err}");
    assert!(err.contains("old files kept in"), "{err}");
    assert!(home.join("devboard.db").is_file());
    assert!(!home.join("p/board.json").exists() && !home.join("p/cards/1.json").exists() && !home.join("_archive.jsonl").exists());
    for kept in ["p/cards/1.md", "p/card.md.tmpl", "p/files/1/prd v1.md", "rollouts/r1/STATUS.json"] {
        assert!(home.join(kept).exists(), "{kept} must stay");
    }
    let legacy: Vec<_> = std::fs::read_dir(home.join("_legacy-0.x")).unwrap().flatten().collect();
    assert_eq!(legacy.len(), 1);
    let stamp = legacy[0].path();
    assert!(stamp.join("p/board.json").is_file() && stamp.join("p/cards/1.jsonl").is_file() && stamp.join("_archive.jsonl").is_file());
    let (_, err2, _) = dev(&home, &dir, &["summary", "--board", "p"]);
    assert!(!err2.contains("migrated"), "migration message is shown once");
}

#[cfg(unix)]
#[test]
fn migrate_reads_match_python() {
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    let exp: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("expected.json")).unwrap()).unwrap();
    let runs: [(&str, Vec<&str>); 14] = [
        ("summary", vec!["summary", "--board", "p"]),
        ("summary_src", vec!["summary", "--board", "src"]),
        ("show_1", vec!["show", "1", "--events", "0", "--board", "p"]),
        ("show_3", vec!["show", "3", "--json", "--events", "0", "--board", "p"]),
        ("show_linked", vec!["show", "src:a1", "--board", "p"]),
        ("history", vec!["history", "--board", "src"]),
        ("inbox", vec!["inbox", "--board", "p"]),
        ("requests_all", vec!["requests", "--all"]),
        ("who", vec!["who", "--board", "p"]),
        ("boards_all", vec!["boards", "--all"]),
        ("files_1", vec!["files", "1", "--board", "p"]),
        ("pending", vec!["pending", "--board", "p"]),
        ("audit", vec!["audit", "--board", "p"]),
        ("user", vec!["summary", "--board", "user"]),
    ];
    for (key, args) in runs {
        let (out, err, code) = dev(&home, &dir, &args);
        let out = out.replace(&*home.to_string_lossy(), "<HOME>");
        assert_eq!(out, exp[key]["stdout"].as_str().unwrap(), "{key}: {err}");
        assert_eq!(code as i64, exp[key]["code"].as_i64().unwrap(), "{key}");
    }
}

#[test]
fn migrate_torn_and_orphans() {
    let (_t, dir) = fixture("damaged");
    let home = dir.join("home");
    let (out, err, code) = dev(&home, &dir, &["migrate"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(err.contains("(1 unreadable lines skipped)"), "{err}");
    let (out, _, _) = dev(&home, &dir, &["show", "1", "--board", "d", "--events", "0"]);
    assert!(out.contains("agent note kept") && out.contains("agent note after torn"), "{out}");
    let (out, _, code) = dev(&home, &dir, &["validate", "--board", "d"]);
    assert_eq!(code, 1);
    assert!(out.contains("cards/1.jsonl:3: unreadable event line"), "{out}");
    assert!(out.contains("orphan cards/3.md (no 3.json)"), "{out}");
    assert!(home.join("notaboard/cards/1.md").exists());
    assert_eq!(dev(&home, &dir, &["summary", "--board", "d"]).2, 0);
}

#[test]
fn migrate_dry_run_writes_nothing() {
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    let (out, _, code) = dev(&home, &dir, &["migrate", "--dry-run"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("would migrate 3 boards, 5 cards, "), "{out}");
    assert!(!home.join("devboard.db").exists() && home.join("p/board.json").exists());
}

#[test]
fn stray_legacy_files_are_imported() {
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    assert_eq!(dev(&home, &dir, &["migrate"]).2, 0);
    let legacy = std::fs::read_dir(home.join("_legacy-0.x")).unwrap().flatten().next().unwrap().path();
    let mut lines = std::fs::read_to_string(legacy.join("p/cards/1.jsonl")).unwrap();
    lines.push_str("{\"ts\": \"2026-12-01T10:00:00-03:00\", \"by\": \"codex\", \"kind\": \"note\", \"note\": \"late from 0.7\"}\n");
    std::fs::write(home.join("p/cards/1.jsonl"), &lines).unwrap();
    std::fs::copy(legacy.join("p/cards/1.json"), home.join("p/cards/1.json")).unwrap();
    std::fs::create_dir_all(home.join("late/cards")).unwrap();
    std::fs::write(home.join("late/board.json"), "{\n  \"id\": \"late\",\n  \"title\": \"Late\",\n  \"repos\": [],\n  \"columns\": {\"todo\": \"To do\", \"done\": \"Done\"},\n  \"template\": \"stages\",\n  \"created\": \"2026-12-01T10:00:00-03:00\"\n}\n").unwrap();
    let (out, err, code) = dev(&home, &dir, &["show", "1", "--board", "p", "--events", "0"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("codex note late from 0.7"), "{out}");
    assert!(err.contains("imported files written by devboard 0.x"), "{err}");
    assert_eq!(out.matches("note progress").count(), 0);
    assert_eq!(out.matches("from 0.7").count(), 1);
    assert!(dev(&home, &dir, &["boards"]).0.contains("late  board  0 cards"));
    assert!(!home.join("p/cards/1.jsonl").exists() && !home.join("late/board.json").exists());
    let (out2, err2, _) = dev(&home, &dir, &["show", "1", "--board", "p", "--events", "0"]);
    assert_eq!(out, out2);
    assert!(!err2.contains("imported"));
}

#[test]
fn stray_conflict_goes_to_conflicts() {
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    assert_eq!(dev(&home, &dir, &["migrate"]).2, 0);
    std::fs::write(home.join("p/cards/2.jsonl"), "{\"ts\": \"2026-12-01T10:00:00-03:00\", \"by\": \"x\", \"kind\": \"note\", \"note\": \"different past\"}\n").unwrap();
    let (_, err, code) = dev(&home, &dir, &["summary", "--board", "p"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("conflicts"), "{err}");
    assert!(home.join("_legacy-0.x/conflicts/p/cards/2.jsonl").is_file());
    let (out, _, code) = dev(&home, &dir, &["validate", "--board", "p"]);
    assert_eq!(code, 1);
    assert!(out.contains("_legacy-0.x/conflicts/p/cards/2.jsonl: history differs from the database; not imported"), "{out}");
}

#[test]
fn rebuild_recomputes_projections() {
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    assert_eq!(dev(&home, &dir, &["migrate"]).2, 0);
    let before = dev(&home, &dir, &["summary", "--board", "p"]).0;
    let conn = rusqlite::Connection::open(home.join("devboard.db")).unwrap();
    conn.execute_batch("DELETE FROM messages; DELETE FROM files; DELETE FROM claims;").unwrap();
    drop(conn);
    assert_ne!(dev(&home, &dir, &["summary", "--board", "p"]).0, before);
    let (out, _, code) = dev(&home, &dir, &["rebuild"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("rebuilt"), "{out}");
    assert_eq!(dev(&home, &dir, &["summary", "--board", "p"]).0, before);
}

#[test]
fn export_restores_home_for_downgrade() {
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    let before = data_files(&home);
    assert_eq!(dev(&home, &dir, &["migrate"]).2, 0);
    let (out, err, code) = dev(&home, &dir, &["export", "--format", "files", "--yes"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("devboard 0.7 can read"), "{out}");
    assert!(!home.join("devboard.db").exists());
    assert_eq!(data_files(&home), before);
}

#[test]
fn crlf_history_lines_roundtrip() {
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    let f = home.join("p/cards/2.jsonl");
    let crlf = std::fs::read_to_string(&f).unwrap().replace('\n', "\r\n");
    std::fs::write(&f, &crlf).unwrap();
    assert_eq!(dev(&home, &dir, &["migrate"]).2, 0);
    assert!(dev(&home, &dir, &["show", "2", "--board", "p", "--events", "0"]).0.contains("codex message Which domain?"));
    let out = dir.join("out");
    assert_eq!(dev(&home, &dir, &["export", "--to", &out.to_string_lossy()]).2, 0);
    assert_eq!(std::fs::read_to_string(out.join("p/cards/2.jsonl")).unwrap(), crlf);
}

#[test]
fn unreadable_legacy_file_does_not_block_other_boards() {
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    std::fs::write(home.join("p/cards/2.json"), b"{\"id\": \"2\", \"title\": \"caf\xe9\"}\n").unwrap();
    let (out, err, code) = dev(&home, &dir, &["summary", "--board", "src"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Alpha"), "{out}");
    assert!(err.contains("conflicting file"), "{err}");
    assert!(home.join("_legacy-0.x/conflicts/p/cards/2.json").is_file());
    let (out, _, code) = dev(&home, &dir, &["validate", "--board", "p"]);
    assert_eq!(code, 1);
    assert!(out.contains("_legacy-0.x/conflicts/p/cards/2.json: unreadable"), "{out}");
    let (_, err2, code2) = dev(&home, &dir, &["summary", "--board", "src"]);
    assert_eq!((code2, err2.as_str()), (0, ""));
}

#[test]
fn torn_card_json_is_skipped_not_imported() {
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    std::fs::write(home.join("p/cards/2.json"), "{\"id\": \"2\", \"title\": \"half").unwrap();
    let (_, err, code) = dev(&home, &dir, &["migrate"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.starts_with("migrated 3 boards, 4 cards"), "{err}");
    let (out, _, code) = dev(&home, &dir, &["summary", "--board", "p"]);
    assert_eq!(code, 0);
    assert!(!out.contains("None"), "{out}");
    let (_, _, code) = dev(&home, &dir, &["show", "1", "--board", "p"]);
    assert_eq!(code, 0);
    let (out, _, _) = dev(&home, &dir, &["validate", "--board", "p"]);
    assert!(out.contains("p/cards/2.json: unreadable"), "{out}");
}

#[test]
fn folder_without_board_json_is_ignored_quietly() {
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    assert_eq!(dev(&home, &dir, &["migrate"]).2, 0);
    std::fs::create_dir_all(home.join("loose/cards")).unwrap();
    std::fs::write(home.join("loose/cards/1.json"), "{\"id\": \"1\", \"title\": \"x\"}\n").unwrap();
    let (_, err, code) = dev(&home, &dir, &["summary", "--board", "p"]);
    assert_eq!((code, err.as_str()), (0, ""));
}

#[cfg(unix)]
#[test]
fn failed_legacy_move_does_not_block_commands() {
    use std::os::unix::fs::PermissionsExt;
    let (_t, dir) = fixture("rich");
    let home = dir.join("home");
    let cards = home.join("src/cards");
    std::fs::set_permissions(&cards, std::fs::Permissions::from_mode(0o555)).unwrap();
    let (out, err, code) = dev(&home, &dir, &["summary", "--board", "src"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Alpha"));
    assert!(err.contains("warning: could not move") && err.contains("src/cards/a1.json"), "{err}");
    let (_, err, code) = dev(&home, &dir, &["note", "a1", "still works", "--board", "src"]);
    assert_eq!(code, 0, "{err}");
    std::fs::set_permissions(&cards, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (out, err, code) = dev(&home, &dir, &["show", "a1", "--board", "src", "--events", "0"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out.matches("agent note from source").count(), 1, "{out}");
    assert!(!cards.join("a1.json").exists());
    assert!(!err.contains("conflict"), "{err}");
}
