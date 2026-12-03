use crate::model::ids::assignee_for;
use crate::model::pyjson::dumps;
use crate::store::board::Board;
use crate::store::db::Db;
use crate::store::home::resolve;
use crate::store::read::messages_of;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// Returns the command people and agents should type to run devboard: `bash <launcher>` when started through the plugin launcher (DEVBOARD_LAUNCHER, quoted when it has spaces), else `devboard` when this program is a `devboard` binary sitting in a PATH folder, else this program's own path. No file is looked up, so slow PATH folders (network or Windows drives) cost nothing.
pub fn cli_invocation() -> String {
    let quote = |p: &str| if p.chars().any(char::is_whitespace) { format!("\"{p}\"") } else { p.to_string() };
    if let Some(l) = std::env::var("DEVBOARD_LAUNCHER").ok().filter(|l| !l.is_empty()) {
        return format!("bash {}", quote(&l));
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let named = exe.file_stem().is_some_and(|n| n == "devboard");
    let in_path = exe.parent().is_some_and(|dir| std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d == dir)));
    if named && in_path {
        return "devboard".into();
    }
    quote(&exe.to_string_lossy())
}

/// Opens the data for the hook and hint without writing anything: the database read-only with a 150 ms busy timeout, or, for a data root that only devboard 0.x wrote (no database, or one still without boards), an in-memory copy of its files.
fn open_quiet(home: &Path) -> crate::error::Result<Option<Db>> {
    if let Some(db) = Db::open_ro(home)? {
        db.conn.busy_timeout(std::time::Duration::from_millis(150)).map_err(crate::store::db::sql_err)?;
        let boards: i64 = db.conn.query_row("SELECT count(*) FROM boards", [], |r| r.get(0)).map_err(crate::store::db::sql_err)?;
        if boards > 0 || !crate::migrate::import::has_legacy(home) {
            return Ok(Some(db));
        }
    }
    if crate::migrate::import::has_legacy(home) {
        return Ok(Some(crate::migrate::import::read_legacy(home)?));
    }
    Ok(None)
}

/// Returns the one-line board summary of the hint and of SessionStart: `Board <id>: <N> cards (<doing+final> in progress, <blocked> blocked)` plus, when non-zero, messages for the agent, cards assigned to agents here, cards waiting for the user and cards claimed by agents, then ` — <cli> summary`.
pub fn hint_line(bid: &str, cs: &[Map<String, Value>], cwd: &Path) -> String {
    let col = |c: &Map<String, Value>| c.get("column").and_then(Value::as_str).unwrap_or("").to_string();
    let doing = cs.iter().filter(|c| matches!(col(c).as_str(), "doing" | "final")).count();
    let blocked = cs.iter().filter(|c| col(c) == "blocked").count();
    let waiting: i64 = cs.iter().filter_map(|c| c.get("messages_open").and_then(Value::as_i64)).sum();
    let claimed = cs.iter().filter(|c| c.get("claimed_by").is_some_and(|v| !v.is_null())).count();
    let agent = std::env::var("DEVBOARD_AGENT").ok().filter(|a| !a.is_empty());
    let mine = cs.iter().filter(|c| col(c) != "done" && assignee_for(c.get("assignee").and_then(Value::as_str), cwd, agent.as_deref())).count();
    let for_user = cs.iter().filter(|c| col(c) != "done" && c.get("assignee").and_then(Value::as_str) == Some("user")).count();
    let mut s = format!("Board {bid}: {} cards ({doing} in progress, {blocked} blocked)", cs.len());
    if waiting > 0 {
        s.push_str(&format!(" · {waiting} messages for the agent (devboard.py inbox; answer them before moving on)"));
    }
    if mine > 0 {
        s.push_str(&format!(" · {mine} assigned to agents here"));
    }
    if for_user > 0 {
        s.push_str(&format!(" · {for_user} waiting for the user (devboard.py requests)"));
    }
    if claimed > 0 {
        s.push_str(&format!(" · {claimed} claimed by agents (devboard who)"));
    }
    s.push_str(&format!(" — {} summary", cli_invocation()));
    s
}

/// Returns {key: line} of what an agent working in `cwd` should hear about, in card order (only cards whose projections show an open message to the agent or an answered request have their history read): cards assigned to it (`a:<card>:<assignee>`), open messages from people (`m:<card>:<n>`; `m:<card>:<n>:<answers>` with the last answer when the person reopened the message by answering in its thread) and the person's answers to agents' requests (`r:<card>:<n>`); keys are stable so each fact is told once.
fn news(db: &Db, b: &Board, cs: &[Map<String, Value>], cwd: &Path) -> crate::error::Result<Vec<(String, String)>> {
    let agent = std::env::var("DEVBOARD_AGENT").ok().filter(|a| !a.is_empty());
    let mut st = db
        .conn
        .prepare("SELECT DISTINCT card FROM messages WHERE board = ?1 AND ((to_ = 'agent' AND open = 1) OR (to_ = 'user' AND open = 0))")
        .map_err(crate::store::db::sql_err)?;
    let talk: std::collections::HashSet<String> = st.query_map([&b.id], |r| r.get(0)).map_err(crate::store::db::sql_err)?.flatten().collect();
    let mut out = Vec::new();
    for c in cs {
        let id = c.get("id").and_then(Value::as_str).unwrap_or("");
        let assignee = c.get("assignee").and_then(Value::as_str);
        let title = c.get("title").map(crate::cli::fmt::py_str).unwrap_or_default();
        if c.get("column").and_then(Value::as_str) != Some("done") && assignee_for(assignee, cwd, agent.as_deref()) {
            let a = assignee.unwrap_or("");
            out.push((format!("a:{id}:{a}"), format!("card {id} is assigned to {a}: {title}")));
        }
        if !talk.contains(id) {
            continue;
        }
        for m in messages_of(&b.events(&db.conn, id)?) {
            let n = m.get("n").and_then(Value::as_i64).unwrap_or(0);
            let by = m.get("by").map(crate::cli::fmt::py_str).unwrap_or_default();
            let text = m.get("text").map(crate::cli::fmt::py_str).unwrap_or_default();
            let open = m.get("open").and_then(Value::as_bool).unwrap_or(false);
            match m.get("to").and_then(Value::as_str) {
                Some("agent") if open => match m.get("replies").and_then(Value::as_array).filter(|r| !r.is_empty()) {
                    Some(r) => {
                        let last = r.last().and_then(|x| x.get("text")).map(crate::cli::fmt::py_str).unwrap_or_default();
                        out.push((format!("m:{id}:{n}:{}", r.len()), format!("{id}#{n} the user replied on {by}'s message (\"{text}\"): {last}")));
                    }
                    None => out.push((format!("m:{id}:{n}"), format!("{id}#{n} {by} asks the agent: {text}"))),
                },
                Some("user") if !open => {
                    let reply = m.get("reply").and_then(|r| r.get("text")).map(crate::cli::fmt::py_str).unwrap_or_default();
                    out.push((format!("r:{id}:{n}"), format!("{id}#{n} the user answered {by}'s request (\"{text}\"): {reply}")));
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

/// Returns a session id without characters outside `[A-Za-z0-9_-]`, cut to 80.
fn clean_session(session: &str) -> String {
    session.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').take(80).collect()
}

/// Returns the seen-file of a session: `<home>/.seen/<name>.json` where name is the cleaned session id (see `clean_session`); None for an empty name.
fn seen_file(home: &Path, session: &str) -> Option<PathBuf> {
    let name = clean_session(session);
    (!name.is_empty()).then(|| home.join(".seen").join(format!("{name}.json")))
}

/// Appends `export DEVBOARD_SESSION=<session>` and, when DEVBOARD_AGENT is unset, `export DEVBOARD_AGENT=claude-<first 8 characters of the session>` to the file named by CLAUDE_ENV_FILE, so the session's commands sign as its agent and hold the cards they write; does nothing without that variable.
fn name_session(session: &str) {
    let Some(file) = std::env::var_os("CLAUDE_ENV_FILE").filter(|f| !f.is_empty()) else { return };
    let mut lines = format!("export DEVBOARD_SESSION={session}
");
    if std::env::var("DEVBOARD_AGENT").map_or(true, |a| a.is_empty()) {
        lines.push_str(&format!("export DEVBOARD_AGENT=claude-{}
", session.chars().take(8).collect::<String>()));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = std::io::Write::write_all(&mut f, lines.as_bytes());
    }
}

/// Renews (see `Board::hold`) or, with `end`, drops every active claim made from agent session `session`, on any board; the database is opened for writing only when the session holds a claim.
fn tend(home: &Path, session: &str, end: bool) -> crate::error::Result<()> {
    let Some(ro) = Db::open_ro(home)? else { return Ok(()) };
    ro.conn.busy_timeout(std::time::Duration::from_millis(150)).map_err(crate::store::db::sql_err)?;
    let mut st = ro.conn.prepare("SELECT board, card FROM claims WHERE until_ts > ?1").map_err(crate::store::db::sql_err)?;
    let rows: Vec<(String, String)> = st
        .query_map([crate::model::time::now_ts()], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(crate::store::db::sql_err)?
        .flatten()
        .collect();
    drop(st);
    let mut mine = Vec::new();
    for (bid, cid) in rows {
        let b = Board::open(&ro.conn, &ro.home, &bid)?;
        if let Some(c) = crate::store::read::claim_of(&b.events(&ro.conn, &cid)?) {
            if c.get("session").and_then(Value::as_str) == Some(session) {
                mine.push((bid, cid, c.get("agent").and_then(Value::as_str).unwrap_or("").to_string()));
            }
        }
    }
    drop(ro);
    if mine.is_empty() {
        return Ok(());
    }
    let mut db = Db::open_rw(home)?;
    for (bid, cid, agent) in mine {
        let b = Board::open(&db.conn, &db.home, &bid)?;
        if end {
            b.release(&mut db, &cid, &agent, Some("session ended"), None)?;
        } else {
            b.hold(&mut db, &cid, &agent, session)?;
        }
    }
    Ok(())
}

/// Returns the set of keys stored in a seen-file (empty when missing or unreadable).
fn load_seen(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .unwrap_or_default()
}

/// Returns the hint line of the board that holds `cwd`, or None when there is none; never writes.
pub fn hint(home: &Path, cwd: &Path) -> crate::error::Result<Option<String>> {
    let Some(db) = open_quiet(home)? else { return Ok(None) };
    let Some(bid) = resolve(Some(&db), cwd)? else { return Ok(None) };
    let b = Board::open(&db.conn, &db.home, &bid)?;
    Ok(Some(hint_line(&bid, &b.cards_with(&db.conn, false)?, cwd)))
}

/// Handles one Claude Code hook call from its JSON payload and returns the line to print, or None to print nothing. With a session id, SessionStart names the session for its commands (see `name_session`), UserPromptSubmit renews the session's claims and SessionEnd drops them and prints nothing (see `tend`). SessionStart (and any event other than UserPromptSubmit) answers with the hint line and resets the session's seen-file to everything true now; UserPromptSubmit answers only with news not yet seen (`New on board <id> since your last turn:` and one `- <line>` each) and records them; no board, no session id on a prompt, or nothing new prints nothing. The output is `{"hookSpecificOutput": {"hookEventName": <event>, "additionalContext": "<devboard>\n<text>\n</devboard>"}}` with non-ASCII escaped. Linked cards are not considered.
pub fn hook(home: &Path, stdin: &str, process_cwd: &Path) -> crate::error::Result<Option<String>> {
    let payload: Value = if stdin.trim().is_empty() { json!({}) } else { serde_json::from_str(stdin).map_err(|e| crate::error::BoardError::Io(e.to_string()))? };
    let event = payload.get("hook_event_name").and_then(Value::as_str).filter(|e| !e.is_empty()).unwrap_or("SessionStart").to_string();
    let session = clean_session(payload.get("session_id").and_then(Value::as_str).unwrap_or(""));
    if !session.is_empty() {
        match event.as_str() {
            "SessionStart" => name_session(&session),
            "UserPromptSubmit" => {
                let _ = tend(home, &session, false);
            }
            "SessionEnd" => {
                let _ = tend(home, &session, true);
            }
            _ => {}
        }
    }
    if event == "SessionEnd" {
        return Ok(None);
    }
    let cwd = payload.get("cwd").and_then(Value::as_str).filter(|c| !c.is_empty()).map(PathBuf::from).unwrap_or_else(|| process_cwd.to_path_buf());
    let Some(db) = open_quiet(home)? else { return Ok(None) };
    let Some(bid) = resolve(Some(&db), &cwd)? else { return Ok(None) };
    let b = Board::open(&db.conn, &db.home, &bid)?;
    let cs = b.cards_with(&db.conn, false)?;
    let seen_path = seen_file(home, payload.get("session_id").and_then(Value::as_str).unwrap_or(""));
    let news = news(&db, &b, &cs, &cwd)?;
    let text = if event == "UserPromptSubmit" {
        let Some(path) = seen_path else { return Ok(None) };
        let mut seen = load_seen(&path);
        let fresh: Vec<String> = news.iter().filter(|(k, _)| !seen.contains(k)).map(|(_, l)| l.clone()).collect();
        seen.extend(news.iter().map(|(k, _)| k.clone()));
        seen.sort();
        seen.dedup();
        crate::store::db::atomic_write(&path, dumps(&json!(seen), None, false).as_bytes())?;
        if fresh.is_empty() {
            return Ok(None);
        }
        format!("New on board {bid} since your last turn:\n- {}", fresh.join("\n- "))
    } else {
        if let Some(path) = seen_path {
            let mut keys: Vec<String> = news.iter().map(|(k, _)| k.clone()).collect();
            keys.sort();
            keys.dedup();
            crate::store::db::atomic_write(&path, dumps(&json!(keys), None, false).as_bytes())?;
        }
        hint_line(&bid, &cs, &cwd)
    };
    let out = json!({"hookSpecificOutput": {"hookEventName": event, "additionalContext": format!("<devboard>\n{text}\n</devboard>")}});
    Ok(Some(dumps(&out, None, true)))
}
