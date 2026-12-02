use super::card::{canonical, validate_changes};
use super::derive::{checklist, column, progress, progress_source, round_half_even, toggle};
use super::ids::{assignee_for, check_agent, check_by, check_id, normalize_assignee, parse_ttl};
use super::names::safe_name;
use super::py::py_repr;
use super::time::{iso, parse_ts, short_time};
use serde_json::{json, Map, Value};

const MD: &str = "## Checklist\n- [x] a\n- [ ] b\n```\n- [ ] not an item\n```\n* [X] c\n";

fn obj(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn err_of(v: Value) -> String {
    validate_changes(obj(v)).unwrap_err().render()
}

#[test]
fn checklist_ignores_fenced_code() {
    let items: Vec<(bool, String)> = checklist(MD).into_iter().map(|(_, d, t)| (d, t)).collect();
    assert_eq!(items, vec![(true, "a".into()), (false, "b".into()), (true, "c".into())]);
}

#[test]
fn progress_from_checklist_rounds_half_even() {
    assert_eq!(progress(&obj(json!({"progress": 10})), MD), Some(67));
    assert_eq!(progress_source(MD), "checklist");
    let eight = "- [x] a\n- [ ] b\n- [ ] c\n- [ ] d\n- [ ] e\n- [ ] f\n- [ ] g\n- [ ] h\n";
    assert_eq!(progress(&Map::new(), eight), Some(12));
    assert_eq!(round_half_even(12.5), 12);
    assert_eq!(round_half_even(72.5), 72);
    assert_eq!(round_half_even(62.5), 62);
    assert_eq!(round_half_even(66.6666), 67);
}

#[test]
fn progress_manual_without_checklist() {
    assert_eq!(progress(&obj(json!({"progress": 40})), "texto"), Some(40));
    assert_eq!(progress(&Map::new(), ""), None);
    assert_eq!(progress_source("texto"), "manual");
}

#[test]
fn column_rules() {
    let cases = [
        (json!({"blocked": "ETL"}), Some(100), "blocked"),
        (json!({"waiting": "vendor"}), Some(0), "blocked"),
        (json!({}), Some(100), "done"),
        (json!({}), Some(90), "final"),
        (json!({}), Some(99), "final"),
        (json!({"started": true}), None, "doing"),
        (json!({}), Some(1), "doing"),
        (json!({}), Some(0), "todo"),
        (json!({}), None, "todo"),
        (json!({"status": "done", "blocked": "x"}), Some(0), "done"),
    ];
    for (card, prog, col) in cases {
        assert_eq!(column(&obj(card.clone()), prog), col, "{card}");
    }
}

#[test]
fn toggle_keeps_line_endings_fences_and_bom() {
    let md = "- [ ] a\r\n- [ ] b\r\n";
    let (new, text) = toggle(md, 2, true).unwrap();
    assert_eq!((new.as_str(), text.as_str()), ("- [ ] a\r\n- [x] b\r\n", "b"));
    assert_eq!(toggle(&new, 2, false).unwrap().0, md);
    assert_eq!(toggle("```\n- [ ] fake\n```\n- [ ] real\n", 1, true).unwrap().0, "```\n- [ ] fake\n```\n- [x] real\n");
    assert_eq!(toggle("- [ ] a\n", 2, true).unwrap_err().render(), "error: checklist has 1 item(s); got 2");
    let (new, text) = toggle("\u{feff}- [ ] a\n- [ ] b", 1, true).unwrap();
    assert_eq!((new.as_str(), text.as_str()), ("\u{feff}- [x] a\n- [ ] b", "a"));
}

#[test]
fn checklist_splits_on_newline_only() {
    let t: Vec<String> = checklist("\u{feff}- [ ] a\n- [ ] b").into_iter().map(|i| i.2).collect();
    assert_eq!(t, ["a", "b"]);
    let t: Vec<String> = checklist("- [ ] a\u{85}- [ ] b\n- [ ] c\r\n").into_iter().map(|i| i.2).collect();
    assert_eq!(t, ["a\u{85}- [ ] b", "c"]);
}

#[test]
fn validation_messages() {
    let allowed = "assignee, blocked, due, estimate, next, priority, progress, rank, situation, spent, started, status, tags, title, waiting";
    let cases = [
        (json!({"progress": 101}), "error: progress must be an integer 0-100 or null".to_string()),
        (json!({"progress": "50"}), "error: progress must be an integer 0-100 or null".into()),
        (json!({"progress": true}), "error: progress must be an integer 0-100 or null".into()),
        (json!({"progress": 50.0}), "error: progress must be an integer 0-100 or null".into()),
        (json!({"priority": 0}), "error: priority must be an integer >= 1 or null".into()),
        (json!({"due": "2026-13-01"}), "error: due must be a date YYYY-MM-DD".into()),
        (json!({"due": "20260924"}), "error: due must be a date YYYY-MM-DD".into()),
        (json!({"due": 3}), "error: due must be a date YYYY-MM-DD".into()),
        (json!({"cor": "azul"}), format!("error: unknown field 'cor'; allowed: {allowed}")),
        (json!({"title": "  "}), "error: title cannot be empty".into()),
        (json!({"tags": [""]}), "error: tags must be a list of non-empty texts".into()),
        (json!({"started": "sim"}), "error: started must be true/false".into()),
        (json!({"next": 3}), "error: next must be text".into()),
        (json!({"status": "auto"}), "error: status must be one of todo, blocked, doing, final, done (or null for automatic)".into()),
        (json!({"rank": true}), "error: rank must be a number (the card's place in its column; lower goes first) or null".into()),
        (json!({"rank": "1"}), "error: rank must be a number (the card's place in its column; lower goes first) or null".into()),
        (json!({"rank": 1e16}), "error: rank must be a number (the card's place in its column; lower goes first) or null".into()),
        (json!({"assignee": "igor"}), "error: assignee must be user, agent, agent:<name>, agent@<repo> or agent:<name>@<repo>".into()),
    ];
    for (changes, msg) in cases {
        assert_eq!(err_of(changes.clone()), msg, "{changes}");
    }
    assert_eq!(err_of(json!({"next": 3, "cor": 1})), "error: next must be text");
}

#[test]
fn validation_normalizes() {
    let out = validate_changes(obj(json!({"next": "  go ", "situation": "  ", "tags": [" a", "b", "a "], "rank": 2.0, "assignee": ""}))).unwrap();
    assert_eq!(Value::Object(out), json!({"next": "go", "situation": null, "tags": ["a", "b"], "rank": 2.0, "assignee": null}));
}

#[test]
fn assignees() {
    let cwd = std::env::current_dir().unwrap();
    for v in ["user", "agent", "agent:codex-1", "agent:claude.main"] {
        assert_eq!(normalize_assignee(v, &cwd).unwrap(), v);
    }
    for v in ["igor", "users", "agent:", "agent:-x", "agent@", "agent:a b"] {
        assert!(normalize_assignee(v, &cwd).unwrap_err().render().contains("assignee"), "{v}");
    }
    let tmp = tempfile::tempdir().unwrap();
    let repo = super::paths::strip_verbatim(tmp.path().canonicalize().unwrap()).join("repo");
    std::fs::create_dir_all(repo.join("sub")).unwrap();
    assert_eq!(normalize_assignee(&format!("agent:codex@{}", repo.display()), &cwd).unwrap(), format!("agent:codex@{}", repo.display()));
    assert!(assignee_for(Some("agent"), &repo, Some("codex")));
    assert!(assignee_for(Some("agent:codex"), &repo, Some("codex")));
    assert!(!assignee_for(Some("agent:claude"), &repo, Some("codex")));
    assert!(assignee_for(Some(&format!("agent@{}", repo.display())), &repo.join("sub"), None));
    assert!(!assignee_for(Some(&format!("agent@{}", repo.display())), tmp.path(), None));
    assert!(!assignee_for(Some("user"), &repo, Some("codex")));
    assert!(!assignee_for(None, &repo, Some("codex")));
}

#[test]
fn ids_agents_by_and_ttl() {
    for bad in ["../x", "A1", "", &"a".repeat(42), "x/y"] {
        assert_eq!(check_id("card", bad).unwrap_err().render(), format!("error: invalid card id {}: lowercase letters, digits and '-', max 41 chars", py_repr(bad)));
    }
    assert!(check_id("card", &"a".repeat(41)).is_ok());
    assert_eq!(check_agent("a b").unwrap_err().render(), "error: agent name must be 1-40 letters, digits, '.', '_' or '-' (e.g. codex-1, claude-review)");
    assert_eq!(check_by("").unwrap_err().render(), "error: by must be a short non-empty text (agent, human, ...)");
    assert_eq!(check_by(" codex ").unwrap(), "codex");
    assert_eq!(parse_ttl("30m").unwrap(), 1800);
    assert_eq!(parse_ttl(" 2h ").unwrap(), 7200);
    assert_eq!(parse_ttl("1d").unwrap(), 86400);
    for bad in ["0h", "2", "h", "2w"] {
        assert_eq!(parse_ttl(bad).unwrap_err().render(), "error: ttl must look like 30m, 2h or 1d");
    }
}

#[test]
fn python_repr_of_strings() {
    assert_eq!(py_repr("A1"), "'A1'");
    assert_eq!(py_repr("it's"), "\"it's\"");
    assert_eq!(py_repr("a\nb"), "'a\\nb'");
    assert_eq!(py_repr("ação"), "'ação'");
}

#[test]
fn safe_names() {
    let cases = [
        ("note.", "note"), ("CON.txt", "_CON.txt"), ("nul", "_nul"), ("a\u{202e}gpj.exe", "agpj.exe"),
        ("  rep. final .pdf . ", "rep. final .pdf"), ("../../etc/pass\u{0}wd", "passwd"), ("...", "file"),
        ("dir\\x.png", "x.png"), ("", "file"),
    ];
    for (raw, want) in cases {
        assert_eq!(safe_name(raw), want, "{raw:?}");
    }
    let long = safe_name(&format!("{}.pdf", "文".repeat(100)));
    assert!(long.len() <= 200 && long.ends_with(".pdf"));
}

#[cfg(unix)]
#[test]
fn times() {
    std::env::set_var("TZ", "America/Sao_Paulo");
    let ts = parse_ts("2026-10-16T12:00:01-03:00").unwrap();
    assert_eq!(iso(ts), "2026-10-16T12:00:01-03:00");
    assert_eq!(short_time("2001-02-03T04:05:06-03:00"), "2001-02-03 04:05");
    let today = super::time::now();
    assert_eq!(short_time(&today), today[11..16]);
    assert_eq!(parse_ts("garbage"), None);
}

#[test]
fn canonical_order_and_drops_empty() {
    let card = obj(json!({"updated": "u", "tags": [], "title": "T", "id": "1", "blocked": null, "ação": 1, "progress": 5}));
    assert_eq!(canonical(&card), "{\n  \"id\": \"1\",\n  \"title\": \"T\",\n  \"progress\": 5,\n  \"updated\": \"u\"\n}\n");
}
