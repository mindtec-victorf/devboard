use crate::cli::args::{default_by, Cli, Cmd, Common, Fields};
use crate::cli::fmt::{ev_line, fmt_value, json_out, line, out, py_str};
use crate::error::{BoardError, Result};
use crate::model::derive::round_half_even;
use crate::model::py::py_repr;
use crate::store::board::Board;
use crate::store::db::{home, Db};
use crate::store::home::pick;
use serde_json::{json, Map, Value};
use std::path::PathBuf;

pub struct Ctx {
    pub home: PathBuf,
    pub cwd: PathBuf,
}

impl Ctx {
    /// Returns the context of this process: the data root and the current folder.
    pub fn from_env() -> Ctx {
        Ctx { home: home(), cwd: std::env::current_dir().unwrap_or_default() }
    }

    /// Opens the database read-only, or None when it does not exist yet.
    pub fn ro(&self) -> Result<Option<Db>> {
        Db::open_ro(&self.home)
    }

    /// Opens the database for writing, creating it when missing.
    pub fn rw(&self) -> Result<Db> {
        Db::open_rw(&self.home)
    }
}

/// Returns the writer name of a command: `--by` when given, else the default (`DEVBOARD_AGENT`, `BOARD_ACTOR`, `agent`).
fn by_of(c: &Common) -> String {
    c.by.clone().unwrap_or_else(default_by)
}

/// Returns an OS error the way Python prints it: `[Errno <n>] <message>: '<path>'`.
pub fn py_os_error(e: &std::io::Error, path: &str) -> BoardError {
    let code = e.raw_os_error().unwrap_or(0);
    let msg = match e.kind() {
        std::io::ErrorKind::NotFound => "No such file or directory".to_string(),
        std::io::ErrorKind::PermissionDenied => "Permission denied".to_string(),
        _ => {
            let s = e.to_string();
            s.split(" (os error").next().unwrap_or(&s).to_string()
        }
    };
    BoardError::Io(format!("[Errno {code}] {msg}: {}", py_repr(path)))
}

/// Builds the field changes of `add`/`set` from the flags, in the same order as devboard 0.7: title (set only), status (`auto` = null), progress, started, blocked, waiting, assignee, priority, tags (current tags plus `--tag`, minus `--untag`, de-duplicated in order), estimate, due, situation and next.
fn changes_from(title: Option<&str>, f: &Fields, current_tags: &[String]) -> Map<String, Value> {
    let mut ch = Map::new();
    if let Some(t) = title {
        ch.insert("title".into(), json!(t));
    }
    if let Some(s) = &f.status {
        ch.insert("status".into(), if s == "auto" { Value::Null } else { json!(s) });
    }
    if let Some(p) = f.progress {
        ch.insert("progress".into(), json!(p));
    }
    if f.start {
        ch.insert("started".into(), json!(true));
    }
    if let Some(b) = &f.block {
        ch.insert("blocked".into(), json!(b));
    }
    if f.unblock {
        ch.insert("blocked".into(), Value::Null);
    }
    if let Some(w) = &f.wait {
        ch.insert("waiting".into(), json!(w));
    }
    if f.unwait {
        ch.insert("waiting".into(), Value::Null);
    }
    if let Some(a) = &f.assignee {
        ch.insert("assignee".into(), json!(a));
    }
    if f.unassign {
        ch.insert("assignee".into(), Value::Null);
    }
    if let Some(p) = f.priority {
        ch.insert("priority".into(), json!(p));
    }
    if f.no_priority {
        ch.insert("priority".into(), Value::Null);
    }
    if !f.tag.is_empty() || !f.untag.is_empty() {
        let mut tags: Vec<String> = Vec::new();
        for t in current_tags.iter().chain(f.tag.iter()) {
            if !tags.contains(t) {
                tags.push(t.clone());
            }
        }
        tags.retain(|t| !f.untag.contains(t));
        ch.insert("tags".into(), json!(tags));
    }
    for (k, v) in [("estimate", &f.estimate), ("due", &f.due), ("situation", &f.situation), ("next", &f.next)] {
        if let Some(v) = v {
            ch.insert(k.into(), json!(v));
        }
    }
    ch
}

/// Returns the agent name of claim/release: `--as`, else `DEVBOARD_AGENT`; fails with `say who you are: --as <agent-name> or DEVBOARD_AGENT=<agent-name> (e.g. codex-1)`.
fn agent_name(as_: Option<&str>) -> Result<String> {
    as_.filter(|a| !a.is_empty())
        .map(str::to_string)
        .or_else(|| std::env::var("DEVBOARD_AGENT").ok().filter(|a| !a.is_empty()))
        .ok_or_else(|| BoardError::Usage("say who you are: --as <agent-name> or DEVBOARD_AGENT=<agent-name> (e.g. codex-1)".into()))
}

/// Prints `warning: card <id> is claimed by <agent> until <short time>[ (<note>)]` to stderr when another agent than `by` holds the card; a missing card prints nothing. Claims coordinate and never block a write.
fn warn_claim(b: &Board, db: &Db, cid: &str, by: &str) {
    let Ok(view) = b.view(&db.conn, cid) else { return };
    if let Some(Value::Object(c)) = view.get("claimed_by") {
        let agent = c.get("agent").and_then(Value::as_str).unwrap_or("");
        if agent != by {
            let until = crate::model::time::short_time(c.get("until").and_then(Value::as_str).unwrap_or(""));
            let why = c.get("note").and_then(Value::as_str).filter(|n| !n.is_empty()).map(|n| format!(" ({n})")).unwrap_or_default();
            eprintln!("warning: card {cid} is claimed by {agent} until {until}{why}");
        }
    }
}

/// Returns one inbox or requests line: `<card>#<n> <time to the minute> <by>: <text>  (<title>)`.
fn message_line(m: &Map<String, Value>) -> String {
    let ts: String = m.get("ts").and_then(Value::as_str).unwrap_or("").chars().take(16).collect::<String>().replace('T', " ");
    format!(
        "{}#{} {ts} {}: {}  ({})",
        py_str(&m["card"]),
        py_str(&m["n"]),
        m.get("by").map(py_str).unwrap_or_default(),
        m.get("text").map(py_str).unwrap_or_default(),
        m.get("title").map(py_str).unwrap_or_default()
    )
}

/// Opens the board of a command (from `--board` or the current folder) on an open database.
fn board_of(ctx: &Ctx, db: Option<&Db>, c: &Common) -> Result<Board> {
    pick(db, &ctx.home, c.board.as_deref(), &ctx.cwd)
}

/// Runs one parsed command and prints its output.
pub fn run(cli: Cli) -> Result<()> {
    let ctx = Ctx::from_env();
    match cli.cmd {
        Cmd::Init { c: _, id, title, repo, template } => {
            let mut db = ctx.rw()?;
            let b = Board::init(&mut db, &id, &title, &repo, template.as_deref(), &ctx.cwd)?;
            out(&format!("board {} created at {}\n", b.id, ctx.home.join(&b.id).display()));
        }
        Cmd::Add { c, card, title, md_file, f } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            let md = match md_file {
                Some(p) => Some(std::fs::read_to_string(&p).map_err(|e| py_os_error(&e, &p))?),
                None => None,
            };
            let view = b.add(&mut db, &card, &title, changes_from(None, &f, &[]), md, &by_of(&c), None)?;
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Set { c, card, title, note, f } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            warn_claim(&b, &db, &card, &by_of(&c));
            let tags: Vec<String> = b
                .view(&db.conn, &card)?
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let ch = changes_from(title.as_deref(), &f, &tags);
            if ch.is_empty() && note.as_deref().unwrap_or("").is_empty() {
                return Err(BoardError::Usage("nothing to change (see devboard.py set --help)".into()));
            }
            let (view, _) = b.set(&mut db, &card, ch, note.as_deref(), &by_of(&c), None, None)?;
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Note { c, card, text } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            warn_claim(&b, &db, &card, &by_of(&c));
            let view = b.note(&mut db, &card, &text, &by_of(&c), None)?;
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Check { c, card, item, undo } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            warn_claim(&b, &db, &card, &by_of(&c));
            let view = b.check(&mut db, &card, item, !undo, &by_of(&c), None, None)?;
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Move { c, card, status, rank } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            warn_claim(&b, &db, &card, &by_of(&c));
            let view = b.move_(&mut db, &card, &status, &by_of(&c), None, None, rank)?;
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Summary { c, column } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let conn = &db.as_ref().expect("board implies db").conn;
            let mut cs = b.cards(conn)?;
            if let Some(col) = column.filter(|c| !c.is_empty()) {
                cs.retain(|c| c.get("column").and_then(Value::as_str) == Some(col.as_str()));
            }
            if c.json {
                out(&json_out(&json!({"board": b.meta, "cards": cs})));
                return Ok(());
            }
            out(&summary_text(&b, &cs));
        }
        Cmd::Show { c, card, events } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let d = b.detail(&db.as_ref().expect("db").conn, &card, events)?;
            if c.json {
                out(&json_out(&Value::Object(d)));
                return Ok(());
            }
            out(&show_text(&d));
        }
        Cmd::History { c, limit } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let evs = b.history(&db.as_ref().expect("db").conn, limit)?;
            if c.json {
                out(&json_out(&Value::Array(evs.into_iter().map(Value::Object).collect())));
                return Ok(());
            }
            out(&evs.iter().map(|e| ev_line(e) + "\n").collect::<String>());
        }
        Cmd::Pending { c } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let cs = b.pending(&db.as_ref().expect("db").conn)?;
            if c.json {
                out(&json_out(&Value::Array(cs.into_iter().map(Value::Object).collect())));
                return Ok(());
            }
            let mut s: String = cs.iter().map(|c| line(c) + "\n").collect();
            if cs.is_empty() {
                s.push_str("nothing blocked or waiting\n");
            }
            out(&s);
        }
        Cmd::Claim { c, card, as_, ttl, note, force } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            let view = b.claim(&mut db, &card, &agent_name(as_.as_deref())?, &ttl, note.as_deref(), force, None)?;
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Release { c, card, as_, note } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            let view = b.release(&mut db, &card, &agent_name(as_.as_deref())?, note.as_deref(), None)?;
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Who { c } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let cs = b.claims(&db.as_ref().expect("db").conn)?;
            if c.json {
                out(&json_out(&Value::Array(cs.into_iter().map(Value::Object).collect())));
                return Ok(());
            }
            let mut s = String::new();
            for cl in &cs {
                let until = crate::model::time::short_time(cl.get("until").and_then(Value::as_str).unwrap_or(""));
                let why = cl.get("note").and_then(Value::as_str).filter(|n| !n.is_empty()).map(|n| format!(" — {n}")).unwrap_or_default();
                let id = py_str(&cl["card"]);
                s.push_str(&format!("{}{id} {} until {until}{why}  ({})\n", " ".repeat(4usize.saturating_sub(id.chars().count())), py_str(&cl["agent"]), py_str(&cl["title"])));
            }
            if cs.is_empty() {
                s.push_str("nobody has claimed a card\n");
            }
            out(&s);
        }
        Cmd::Inbox { c } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let msgs = b.inbox(&db.as_ref().expect("db").conn, "agent")?;
            if c.json {
                out(&json_out(&Value::Array(msgs.into_iter().map(Value::Object).collect())));
                return Ok(());
            }
            let mut s: String = msgs.iter().map(|m| message_line(m) + "\n").collect();
            if msgs.is_empty() {
                s.push_str("nothing waiting for the agent\n");
            } else {
                s.push_str(&format!("{} message(s) waiting; answer with devboard.py reply <card> <n> \"...\"\n", msgs.len()));
            }
            out(&s);
        }
        Cmd::Ask { c, card, text } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            let m = b.ask(&mut db, &card, &text, &by_of(&c), None)?;
            out(&format!("{card}#{} asked the user; the card is assigned to user until they answer (devboard.py requests shows what is open)\n", py_str(&m["n"])));
        }
        Cmd::Requests { c, all } => {
            if all {
                return Err(BoardError::Usage("not implemented".into()));
            }
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let msgs = b.inbox(&db.as_ref().expect("db").conn, "user")?;
            if c.json {
                out(&json_out(&Value::Array(msgs.into_iter().map(Value::Object).collect())));
                return Ok(());
            }
            let mut s: String = msgs.iter().map(|m| message_line(m) + "\n").collect();
            if msgs.is_empty() {
                s.push_str("nothing waiting for the user\n");
            } else {
                s.push_str(&format!("{} request(s) waiting for the user\n", msgs.len()));
            }
            out(&s);
        }
        Cmd::Reply { c, card, n, text } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            let m = b.reply(&mut db, &card, n, &text, &by_of(&c), None)?;
            out(&format!("{card}#{} answered\n", py_str(&m["n"])));
        }
        Cmd::Attach { c, card, path, link } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            warn_claim(&b, &db, &card, &by_of(&c));
            let f = b.attach(&mut db, &card, &path, link, &by_of(&c), None, &ctx.cwd)?;
            let sha: String = f.get("sha1").and_then(Value::as_str).unwrap_or("").chars().take(12).collect();
            out(&format!("{card}: attached {} ({}, {} B, sha1 {sha})\n", py_str(&f["name"]), py_str(&f["mode"]), py_str(&f["size"])));
        }
        Cmd::Detach { c, card, name } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            warn_claim(&b, &db, &card, &by_of(&c));
            b.detach(&mut db, &card, &name, &by_of(&c), None)?;
            out(&format!("{card}: detached {name}\n"));
        }
        Cmd::Files { c, card } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let fs = b.files(&db.as_ref().expect("db").conn, &card)?;
            if c.json {
                out(&json_out(&Value::Array(fs.into_iter().map(Value::Object).collect())));
                return Ok(());
            }
            let mut s = String::new();
            for f in &fs {
                let path = f.get("path").filter(|p| !p.is_null()).map(py_str).unwrap_or_default();
                s.push_str(&format!("{}  {}  {} B  {path}\n", py_str(&f["name"]), py_str(&f["mode"]), py_str(&f["size"])));
            }
            if fs.is_empty() {
                s.push_str("no attachments\n");
            }
            out(&s);
        }
        Cmd::Boards { c, all } => {
            let db = ctx.ro()?;
            let rows: Vec<Map<String, Value>> = crate::store::admin::overview(db.as_ref())?
                .into_iter()
                .filter(|r| all || !r.get("archived").and_then(Value::as_bool).unwrap_or(false))
                .collect();
            if c.json {
                out(&json_out(&Value::Array(rows.into_iter().map(Value::Object).collect())));
                return Ok(());
            }
            let mut s = String::new();
            for r in &rows {
                let (id, kind, title) = (py_str(&r["id"]), py_str(&r["kind"]), py_str(&r["title"]));
                if r.get("archived").and_then(Value::as_bool).unwrap_or(false) {
                    s.push_str(&format!("{id}  {kind}  archived — {title}\n"));
                } else if let Some(e) = r.get("error").filter(|e| crate::model::py::truthy(Some(e))) {
                    s.push_str(&format!("{id}  {kind}  error: {}\n", py_str(e)));
                } else {
                    s.push_str(&format!("{id}  {kind}  {} cards, {} done — {title}\n", py_str(&r["cards"]), py_str(&r["done"])));
                }
            }
            if rows.is_empty() {
                s.push_str("no boards yet (devboard.py init <id> --title ... --repo <folder>)\n");
            }
            out(&s);
        }
        Cmd::Archive { c, id } => {
            let mut db = ctx.rw()?;
            crate::store::admin::set_archived(&mut db, &id, true, &by_of(&c))?;
            out(&format!("board {id} archived (devboard.py unarchive {id} brings it back)\n"));
        }
        Cmd::Unarchive { c, id } => {
            let mut db = ctx.rw()?;
            crate::store::admin::set_archived(&mut db, &id, false, &by_of(&c))?;
            out(&format!("board {id} is active again\n"));
        }
        Cmd::Validate { c } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let probs = b.validate(db.as_ref().expect("db"))?;
            let mut s: String = probs.iter().map(|p| format!("{p}\n")).collect();
            s.push_str(&if probs.is_empty() { "ok\n".to_string() } else { format!("{} problem(s)\n", probs.len()) });
            out(&s);
            if !probs.is_empty() {
                return Err(BoardError::Findings);
            }
        }
        Cmd::Audit { c } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let drift = b.audit(&db.as_ref().expect("db").conn)?;
            let mut s: String = drift.iter().map(|(k, v)| format!("{k}: {}\n", v.join(", "))).collect();
            s.push_str(&if drift.is_empty() { "ok: every card matches its history\n".to_string() } else { format!("{} card(s) edited outside devboard.py\n", drift.len()) });
            out(&s);
            if !drift.is_empty() {
                return Err(BoardError::Findings);
            }
        }
        _ => return Err(BoardError::Usage("not implemented".into())),
    }
    Ok(())
}

/// Returns the summary text: the header `<id> — <title> · <N> cards · avg <A> · <column> <n> ...` (plus ` · inbox <M> (devboard.py inbox)` when messages wait) and one line per card.
pub fn summary_text(b: &Board, cs: &[Map<String, Value>]) -> String {
    let known: Vec<i64> = cs.iter().filter_map(|c| c.get("progress").and_then(Value::as_i64)).collect();
    let avg = if known.is_empty() {
        "—".to_string()
    } else {
        format!("{}%", round_half_even(known.iter().sum::<i64>() as f64 / known.len() as f64))
    };
    let counts: Vec<String> = b
        .meta
        .get("columns")
        .and_then(Value::as_object)
        .map(|cols| {
            cols.keys()
                .map(|k| format!("{k} {}", cs.iter().filter(|c| c.get("column").and_then(Value::as_str) == Some(k.as_str())).count()))
                .collect()
        })
        .unwrap_or_default();
    let waiting: i64 = cs.iter().filter_map(|c| c.get("messages_open").and_then(Value::as_i64)).sum();
    let title = b.meta.get("title").map(py_str).unwrap_or_default();
    let mut s = format!("{} — {title} · {} cards · avg {avg} · {}", b.id, cs.len(), counts.join(" · "));
    if waiting > 0 {
        s.push_str(&format!(" · inbox {waiting} (devboard.py inbox)"));
    }
    s.push('\n');
    for c in cs {
        s.push_str(&line(c));
        s.push('\n');
    }
    s
}

/// Returns the `show` text: the card line, the source line for linked cards, the set fields among situation/estimate/due/tags/updated/etag, the card text after `---`, attachments, messages with their state, and the events after `--- events`.
pub fn show_text(d: &Map<String, Value>) -> String {
    let mut s = line(d) + "\n";
    if crate::model::py::truthy(d.get("source_board")) {
        s.push_str(&format!(
            "  source: {}/{} ({}); writes go there\n",
            d.get("source_board").map(py_str).unwrap_or_default(),
            d.get("source_id").map(py_str).unwrap_or_default(),
            d.get("source_title").map(py_str).unwrap_or_default()
        ));
    }
    for key in ["situation", "estimate", "due", "tags", "updated", "etag"] {
        if crate::model::py::truthy(d.get(key)) {
            s.push_str(&format!("  {key}: {}\n", fmt_value(&d[key])));
        }
    }
    let md = d.get("md").and_then(Value::as_str).unwrap_or("");
    if !md.trim().is_empty() {
        s.push_str("---\n");
        s.push_str(md.trim_end());
        s.push('\n');
    }
    for f in d.get("files").and_then(Value::as_array).cloned().unwrap_or_default() {
        s.push_str(&format!("  file: {} ({}, {} B)\n", py_str(&f["name"]), py_str(&f["mode"]), py_str(&f["size"])));
    }
    for m in d.get("messages").and_then(Value::as_array).cloned().unwrap_or_default() {
        let state = if m["open"].as_bool().unwrap_or(false) {
            "OPEN".to_string()
        } else {
            format!("answered: {}", py_str(&m["reply"]["text"]))
        };
        s.push_str(&format!("  message #{} {}: {} [{state}]\n", py_str(&m["n"]), py_str(&m["by"]), py_str(&m["text"])));
    }
    let evs = d.get("events").and_then(Value::as_array).cloned().unwrap_or_default();
    if !evs.is_empty() {
        s.push_str("--- events\n");
        for e in evs {
            if let Some(o) = e.as_object() {
                s.push_str(&format!("  {}\n", ev_line(o)));
            }
        }
    }
    s
}
