use devboard::store::board::Board;
use devboard::store::db::Db;
use serde_json::json;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Fills board `bid` with `cards` cards of `events` events each (one create, then notes, a message on every tenth card) in one transaction, writing each card text.
fn fill(db: &mut Db, bid: &str, cards: usize, events: usize, repo: &Path) {
    let b = Board::init(db, bid, bid, &[repo.to_string_lossy().into_owned()], None, repo).unwrap();
    db.write(|ctx| {
        for i in 0..cards {
            let cid = i.to_string();
            let mut card = serde_json::Map::new();
            card.insert("id".into(), json!(cid));
            card.insert("title".into(), json!(format!("Card number {i}")));
            card.insert("progress".into(), json!(i % 101));
            card.insert("updated".into(), json!("2026-12-01T10:00:00-03:00"));
            b.store_card(ctx, &card)?;
            b.write_card_md(ctx, &cid, &format!("# Card {i}\n\n- [x] one\n- [ ] two\n"))?;
            b.append_event(ctx, &cid, "agent", "create", Some(json!({"title": [null, "x"]}).as_object().cloned().unwrap()), None, vec![], None)?;
            for n in 1..events {
                if i % 10 == 0 && n == 1 {
                    b.append_event(ctx, &cid, "human", "message", None, Some("please check"), vec![("n", json!(1))], None)?;
                } else {
                    b.append_event(ctx, &cid, "agent", "note", None, Some(&format!("note {n}")), vec![], None)?;
                }
            }
        }
        Ok(())
    })
    .unwrap();
}

/// Returns the median wall time of running the binary 20 times with `args` (and `stdin`) in `cwd`.
fn median(home: &Path, cwd: &Path, args: &[&str], stdin: &str) -> Duration {
    let mut times: Vec<Duration> = (0..20)
        .map(|_| {
            let start = Instant::now();
            let mut c = Command::new(env!("CARGO_BIN_EXE_devboard"))
                .args(args)
                .current_dir(cwd)
                .env("DEVBOARD_HOME", home)
                .env("DEVBOARD_NOTIFY", "0")
                .env_remove("DEVBOARD_ROLLOUTS")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            c.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
            assert!(c.wait().unwrap().success());
            start.elapsed()
        })
        .collect();
    times.sort();
    times[times.len() / 2]
}

#[test]
#[ignore]
fn perf_targets() {
    let t = tempfile::tempdir().unwrap();
    let (home, repo) = (t.path().join("home"), t.path().join("repo"));
    std::fs::create_dir_all(&repo).unwrap();
    let mut db = Db::open_rw(&home).unwrap();
    fill(&mut db, "big", 1000, 10, &repo);
    drop(db);
    let start = serde_json::json!({"hook_event_name": "SessionStart", "cwd": repo, "session_id": "s"}).to_string();
    let prompt = serde_json::json!({"hook_event_name": "UserPromptSubmit", "cwd": repo, "session_id": "s"}).to_string();
    let checks: Vec<(&str, Vec<&str>, &str, u64)> = vec![
        ("hook SessionStart", vec!["hook"], start.as_str(), 25),
        ("hook UserPromptSubmit", vec!["hook"], prompt.as_str(), 25),
        ("summary", vec!["summary"], "", 20),
        ("show 500", vec!["show", "500"], "", 10),
        ("inbox", vec!["inbox"], "", 20),
        ("who", vec!["who"], "", 10),
    ];
    let mut report = Vec::new();
    for (name, args, stdin, limit) in checks {
        let m = median(&home, &repo, &args, stdin);
        report.push(format!("{name}: {m:?} (target {limit} ms)"));
        assert!(m < Duration::from_millis(limit), "{}", report.join("\n"));
    }
    eprintln!("{}", report.join("\n"));
}

#[test]
#[ignore]
fn perf_overview_50_boards() {
    std::env::remove_var("DEVBOARD_ROLLOUTS");
    let t = tempfile::tempdir().unwrap();
    let (home, repo) = (t.path().join("home"), t.path().join("repo"));
    std::fs::create_dir_all(&repo).unwrap();
    let mut db = Db::open_rw(&home).unwrap();
    for i in 0..50 {
        fill(&mut db, &format!("b{i}"), 20, 5, &repo);
    }
    drop(db);
    let mut times: Vec<Duration> = (0..20)
        .map(|_| {
            let d = Db::open_ro(&home).unwrap().unwrap();
            let start = Instant::now();
            let rows = devboard::store::admin::overview(Some(&d)).unwrap();
            assert_eq!(rows.len(), 50);
            start.elapsed()
        })
        .collect();
    times.sort();
    let m = times[times.len() / 2];
    eprintln!("overview of 50 boards: {m:?} (target 30 ms)");
    assert!(m < Duration::from_millis(30), "overview of 50 boards took {m:?}");
}

