use devboard::query::{matches, parse};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::process::Command;

/// Returns a card view built from JSON.
fn card(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

/// Returns the ids of the cards (board p, text "") that match `q`.
fn hits(q: &str, cards: &[Map<String, Value>]) -> Vec<String> {
    let q = parse(q).unwrap();
    cards.iter().filter(|c| matches(&q, "p", c, "")).map(|c| c["id"].as_str().unwrap().to_string()).collect()
}

/// Returns a fixture with one card per case.
fn fixture() -> Vec<Map<String, Value>> {
    vec![
        card(json!({"id": "1", "title": "Ação no login", "column": "blocked", "blocked": "DBA", "priority": 1, "tags": ["Fase 0"], "assignee": "user", "requests_open": 0, "files_count": 2, "messages_open": 0})),
        card(json!({"id": "2", "title": "Deploy", "column": "doing", "waiting": "ops", "priority": 3, "assignee": "agent:codex-tests", "claimed_by": {"agent": "claude-main"}, "due": "2026-12-20", "messages_open": 1, "files_count": 0, "requests_open": 0})),
        card(json!({"id": "3", "title": "Docs", "column": "done", "priority": 7, "files_count": 0, "messages_open": 0, "requests_open": 0})),
        card(json!({"id": "4", "title": "Search", "column": "todo", "next": "write the parser", "requests_open": 1, "files_count": 0, "messages_open": 0})),
    ]
}

#[test]
fn query_terms() {
    let f = fixture();
    let cases: [(&str, &[&str]); 18] = [
        ("for:user", &["1", "4"]),
        ("for:agent", &["2"]),
        ("for:agent:codex-tests", &["2"]),
        ("is:blocked", &["1"]),
        ("is:waiting", &["2"]),
        ("is:open", &["1", "2", "4"]),
        ("is:claimed", &["2"]),
        ("is:done", &["3"]),
        ("col:doing", &["2"]),
        ("tag:\"fase 0\"", &["1"]),
        ("p:1", &["1"]),
        ("p:<=3", &["1", "2"]),
        ("due:<2026-12-31", &["2"]),
        ("claimed:claude-main", &["2"]),
        ("board:p", &["1", "2", "4"]),
        ("has:files", &["1"]),
        ("has:messages", &["2", "4"]),
        ("parser", &["4"]),
    ];
    for (q, want) in cases {
        assert_eq!(hits(q, &f), want, "{q}");
    }
    assert_eq!(hits("-is:blocked for:user", &f), ["4"]);
    assert!(hits("board:other", &f).is_empty());
}

#[test]
fn query_quotes_accents_unknown_key() {
    let f = fixture();
    assert_eq!(hits("tag:\"Fase 0\"", &f), ["1"]);
    assert_eq!(hits("acao", &f), ["1"]);
    assert_eq!(hits("AÇÃO login", &f), ["1"]);
    assert_eq!(parse("foo:bar").err().unwrap().message(), "unknown filter 'foo' (for, is, col, tag, p, due, claimed, board, has)");
    assert!(parse("is:sleeping").is_err());
}

#[test]
fn query_aliases() {
    let f = fixture();
    assert_eq!(hits("for:me", &f), hits("for:user", &f));
    assert_eq!(hits("p:high", &f), ["1"]);
    assert_eq!(hits("p:low is:done", &f), ["3"]);
    assert_eq!(hits("p:low", &f), ["2"]);
}

/// Runs the devboard CLI against a data root and returns (stdout, stderr, exit code).
fn dev(home: &Path, args: &[&str]) -> (String, String, i32) {
    let o = Command::new(env!("CARGO_BIN_EXE_devboard")).args(args).env_remove("DEVBOARD_ROLLOUTS").env_remove("DEVBOARD_AGENT").env("DEVBOARD_HOME", home).env("DEVBOARD_NOTIFY", "0").output().unwrap();
    (String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into(), o.status.code().unwrap_or(-1))
}

#[test]
fn search_cli_line() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    dev(&home, &["init", "p", "--title", "P"]);
    dev(&home, &["init", "q", "--title", "Q"]);
    dev(&home, &["add", "1", "--title", "Login", "--board", "p"]);
    dev(&home, &["add", "2", "--title", "Deploy", "--board", "p", "--block", "DBA"]);
    dev(&home, &["add", "1", "--title", "Other", "--board", "q", "--block", "x"]);
    let summary_line = dev(&home, &["summary", "--board", "p", "--column", "blocked"]).0.lines().nth(1).unwrap().to_string();
    let (out, _, code) = dev(&home, &["search", "is:blocked"]);
    assert_eq!(code, 0);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    assert_eq!(lines[0], format!("p  {summary_line}"));
    assert!(lines[1].starts_with("q  "));
    assert_eq!(dev(&home, &["search", "nothing-matches-this"]), (String::new(), String::new(), 0));
    let (_, err, code) = dev(&home, &["search", "foo:bar"]);
    assert_eq!(code, 2);
    assert!(err.contains("unknown filter 'foo'"), "{err}");
    dev(&home, &["archive", "q"]);
    assert_eq!(dev(&home, &["search", "is:blocked"]).0.lines().count(), 1);
    assert_eq!(dev(&home, &["search", "is:blocked board:q"]).0.lines().count(), 1);
}
