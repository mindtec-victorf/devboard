use std::path::Path;
use std::process::Command;

/// Runs the devboard binary in `repo` with DEVBOARD_HOME = `home`, notices off, and extra env pairs; returns (stdout, stderr, exit code).
fn dev(home: &Path, repo: &Path, args: &[&str], env: &[(&str, &str)]) -> (String, String, i32) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_devboard"));
    c.args(args).current_dir(repo).env("DEVBOARD_HOME", home).env("DEVBOARD_NOTIFY", "0").env_remove("DEVBOARD_ROLLOUTS").env_remove("DEVBOARD_LANG").env_remove("DEVBOARD_TEMPLATE").env_remove("BOARD_ACTOR").env_remove("DEVBOARD_AGENT").env_remove("DEVBOARD_NOW");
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

#[test]
fn safe_name_cases() {
    let t = tempfile::tempdir().unwrap();
    let (home, repo) = (t.path().join("home"), t.path().to_path_buf());
    dev(&home, &repo, &["init", "p", "--title", "P", "--repo", "."], &[]);
    dev(&home, &repo, &["add", "1", "--title", "A"], &[]);
    let rlo = format!("a{}gpj.exe", '\u{202e}');
    for (raw, want) in [(rlo.as_str(), "agpj.exe"), ("CON.txt", "_CON.txt"), (" note. ", "note")] {
        std::fs::write(t.path().join(raw), b"x").unwrap();
        let (out, err, code) = dev(&home, &repo, &["attach", "1", &t.path().join(raw).to_string_lossy()], &[]);
        assert_eq!(code, 0, "{err}");
        assert!(out.starts_with(&format!("1: attached {want} (copy, 1 B")), "{raw:?} -> {out}");
        assert!(home.join("p/files/1").join(want).is_file());
    }
}

#[test]
fn short_upload_leaves_nothing() {
    use devboard::store::{board::Board, db::Db};
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let mut db = Db::open_rw(&home).unwrap();
    let b = Board::init(&mut db, "p", "P", &[], None, t.path()).unwrap();
    b.add(&mut db, "1", "A", Default::default(), None, "agent", None).unwrap();
    let mut short: &[u8] = b"abc";
    let err = b.attach_stream(&mut db, "1", "x.bin", &mut short, 10, "human", None).unwrap_err();
    assert_eq!(err.render(), "error: upload ended early; nothing was attached");
    let left: Vec<_> = std::fs::read_dir(home.join("p/files/1")).unwrap().collect();
    assert!(left.is_empty());
    let mut ok: &[u8] = b"abc";
    let rec = b.attach_stream(&mut db, "1", "../../etc/pass\u{0}wd", &mut ok, 3, "human", None).unwrap();
    assert_eq!((rec["name"].as_str(), rec["by"].as_str()), (Some("passwd"), Some("human")));
}

#[test]
fn audit_detects_drift() {
    let t = tempfile::tempdir().unwrap();
    let (home, repo) = (t.path().join("home"), t.path().to_path_buf());
    dev(&home, &repo, &["init", "p", "--title", "P", "--repo", "."], &[]);
    dev(&home, &repo, &["add", "1", "--title", "A", "--next", "x"], &[]);
    let conn = rusqlite::Connection::open(home.join("devboard.db")).unwrap();
    let json: String = conn.query_row("SELECT json FROM cards WHERE id = '1'", [], |r| r.get(0)).unwrap();
    conn.execute("UPDATE cards SET json = ?1 WHERE id = '1'", [json.replace("\"x\"", "\"edited\"")]).unwrap();
    drop(conn);
    let (out, _, code) = dev(&home, &repo, &["audit"], &[]);
    assert_eq!((out.as_str(), code), ("1: next\n1 card(s) edited outside devboard.py\n", 1));
}

#[test]
fn external_md_edit_same_size_is_seen() {
    let t = tempfile::tempdir().unwrap();
    let (home, repo) = (t.path().join("home"), t.path().to_path_buf());
    let md = t.path().join("c.md");
    std::fs::write(&md, "- [ ] a\n").unwrap();
    dev(&home, &repo, &["init", "p", "--title", "P", "--repo", "."], &[]);
    dev(&home, &repo, &["add", "1", "--title", "A", "--md-file", &md.to_string_lossy()], &[]);
    assert!(dev(&home, &repo, &["summary"], &[]).0.contains("   0%"));
    std::fs::write(home.join("p/cards/1.md"), "- [x] a\n").unwrap();
    let out = dev(&home, &repo, &["summary"], &[]).0;
    assert!(out.contains(" 100%"), "{out}");
    assert!(dev(&home, &repo, &["show", "1"], &[]).0.contains("- [x] a"));
}

#[test]
fn archive_is_an_event() {
    let t = tempfile::tempdir().unwrap();
    let (home, repo) = (t.path().join("home"), t.path().to_path_buf());
    dev(&home, &repo, &["init", "p", "--title", "P", "--repo", "."], &[]);
    assert_eq!(dev(&home, &repo, &["archive", "p"], &[]).2, 0);
    let conn = rusqlite::Connection::open(home.join("devboard.db")).unwrap();
    let last: (String, String) = conn.query_row("SELECT kind, card FROM events WHERE board = 'p' ORDER BY seq DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(last, ("archive".to_string(), String::new()));
}

#[test]
fn board_events_stay_out_of_card_readers() {
    let t = tempfile::tempdir().unwrap();
    let (home, repo) = (t.path().join("home"), t.path().to_path_buf());
    dev(&home, &repo, &["init", "p", "--title", "P", "--repo", "."], &[]);
    dev(&home, &repo, &["add", "1", "--title", "A"], &[]);
    let reads = |h: &Path| -> Vec<String> {
        [vec!["history"], vec!["show", "1"], vec!["audit"]].iter().map(|a| dev(h, &repo, a, &[]).0).collect()
    };
    let before = reads(&home);
    assert_eq!(dev(&home, &repo, &["archive", "p"], &[]).2, 0);
    assert_eq!(dev(&home, &repo, &["unarchive", "p"], &[]).2, 0);
    assert_eq!(reads(&home), before);
    let out = t.path().join("out");
    let (_, err, code) = dev(&home, &repo, &["export", "--format", "files", "--to", &out.to_string_lossy()], &[]);
    assert_eq!(code, 0, "{err}");
    assert!(out.join("p/cards/1.jsonl").is_file());
    assert!(!out.join("p/cards/.jsonl").exists());
}

#[test]
fn spent_is_a_card_field() {
    let t = tempfile::tempdir().unwrap();
    let (home, repo) = (t.path().join("home"), t.path().to_path_buf());
    dev(&home, &repo, &["init", "p", "--title", "P", "--repo", "."], &[]);
    dev(&home, &repo, &["add", "1", "--title", "A", "--estimate", "~16h"], &[]);
    let (out, err, code) = dev(&home, &repo, &["set", "1", "--spent", "12h37"], &[]);
    assert_eq!(code, 0, "{out}{err}");
    let (show, _, _) = dev(&home, &repo, &["show", "1"], &[]);
    assert!(show.contains("  estimate: ~16h\n  spent: 12h37\n"), "{show}");
    let (json, _, _) = dev(&home, &repo, &["show", "1", "--json"], &[]);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&json).unwrap()["spent"], "12h37", "{json}");
}
