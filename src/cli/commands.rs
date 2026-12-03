use crate::cli::args::{default_by, Cli, Cmd, Common, Fields};
use crate::cli::fmt::{ev_line, fmt_value, json_out, line, out, py_str, warn};
use crate::error::{BoardError, Result};
use crate::model::derive::round_half_even;
use crate::model::py::py_repr;
use crate::store::board::Board;
use crate::store::db::{home, Db};
use crate::special::{link_view, AnyBoard};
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

    /// Opens the database read-only; a data root without a database reads as an empty one.
    pub fn ro(&self) -> Result<Option<Db>> {
        match Db::open_ro(&self.home)? {
            Some(d) => Ok(Some(d)),
            None => Ok(Some(Db::empty(&self.home)?)),
        }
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
    for (k, v) in [("estimate", &f.estimate), ("spent", &f.spent), ("due", &f.due), ("situation", &f.situation), ("next", &f.next)] {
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
fn warn_claim(b: &AnyBoard, db: &Db, cid: &str, by: &str) {
    let Ok(view) = b.view(db, cid) else { return };
    if let Some(Value::Object(c)) = view.get("claimed_by") {
        let agent = c.get("agent").and_then(Value::as_str).unwrap_or("");
        if agent != by {
            let until = crate::model::time::short_time(c.get("until").and_then(Value::as_str).unwrap_or(""));
            let why = c.get("note").and_then(Value::as_str).filter(|n| !n.is_empty()).map(|n| format!(" ({n})")).unwrap_or_default();
            warn(&format!("warning: card {cid} is claimed by {agent} until {until}{why}"));
        }
    }
}

/// Keeps the writer's claim in step with a write made from an agent session (`DEVBOARD_SESSION` set, `by` as the agent): a card now in Done drops `by`'s claim, any other card is held for `by` as `Board::hold` does. Does nothing outside a session and never fails the write.
fn auto_claim(tb: &Board, db: &mut Db, cid: &str, by: &str) {
    let Some(session) = std::env::var("DEVBOARD_SESSION").ok().filter(|s| !s.is_empty()) else { return };
    let Ok(view) = tb.view(&db.conn, cid) else { return };
    if view.get("column").and_then(Value::as_str) == Some("done") {
        let held = view.get("claimed_by").and_then(|c| c.get("agent")).and_then(Value::as_str) == Some(by);
        if held {
            let _ = tb.release(db, cid, by, None, None);
        }
    } else {
        let _ = tb.hold(db, cid, by, &session);
    }
}

/// Returns one inbox or requests line: `<card>#<n> <time to the minute> <by>: <text>  (<title>)`, with the time, writer and text of the message's last answer when its thread has any.
fn message_line(m: &Map<String, Value>) -> String {
    let last = m.get("replies").and_then(Value::as_array).and_then(|r| r.last()).and_then(Value::as_object).unwrap_or(m);
    let ts: String = last.get("ts").and_then(Value::as_str).unwrap_or("").chars().take(16).collect::<String>().replace('T', " ");
    format!(
        "{}#{} {ts} {}: {}  ({})",
        py_str(&m["card"]),
        py_str(&m["n"]),
        last.get("by").map(py_str).unwrap_or_default(),
        last.get("text").map(py_str).unwrap_or_default(),
        m.get("title").map(py_str).unwrap_or_default()
    )
}

/// Opens the board of a command (from `--board` or the current folder) on an open database.
fn board_of(ctx: &Ctx, db: Option<&Db>, c: &Common) -> Result<AnyBoard> {
    pick(db, c.board.as_deref(), &ctx.cwd)
}

/// Returns a written card's view as the board of the command shows it: linked cards keep their `<board>:<card>` id.
fn shown(src: &Board, linked: bool, view: Map<String, Value>) -> Map<String, Value> {
    if linked { link_view(src, view) } else { view }
}

/// Imports files written by devboard 0.x before a command runs: the whole data root on first use (no database yet), else any 0.x file written since; prints the one-line report on stderr. Reading the data root is the only cost when there is nothing to import.
fn prepare(ctx: &Ctx) -> Result<()> {
    if !crate::migrate::import::has_legacy(&ctx.home) {
        return Ok(());
    }
    let fresh = !crate::store::db::db_path(&ctx.home).exists();
    let mut db = ctx.rw()?;
    if let Some(msg) = crate::migrate::import::import_home(&mut db, fresh)? {
        warn(&msg);
    }
    Ok(())
}

/// Prints `render`'s text; with `watch`, keeps checking every 500 ms and, after each change to events or card texts, prints one empty line and the text again, until the process is stopped.
fn print_watching(ctx: &Ctx, watch: bool, render: impl Fn(&Db) -> Result<String>) -> Result<()> {
    let db = ctx.ro()?.expect("ro always opens");
    out(&render(&db)?);
    if !watch {
        return Ok(());
    }
    let mut w = crate::server::live::Watch::new(&db, None)?;
    w.poll(&db)?;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let db = ctx.ro()?.expect("ro always opens");
        let c = w.poll(&db)?;
        if c.reset || !c.events.is_empty() || !c.md.is_empty() {
            out(&format!("\n{}", render(&db)?));
        }
    }
}

/// Runs one parsed command and prints its output.
pub fn run(cli: Cli) -> Result<()> {
    let ctx = Ctx::from_env();
    if !matches!(cli.cmd, Cmd::Hook { .. } | Cmd::Hint { .. } | Cmd::Migrate { .. } | Cmd::Version { .. }) {
        prepare(&ctx)?;
    }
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
            let view = b.writable()?.add(&mut db, &card, &title, changes_from(None, &f, &[]), md, &by_of(&c), None)?;
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Set { c, card, title, note, f } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            warn_claim(&b, &db, &card, &by_of(&c));
            let tags: Vec<String> = b
                .view(&db, &card)?
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let ch = changes_from(title.as_deref(), &f, &tags);
            if ch.is_empty() && note.as_deref().unwrap_or("").is_empty() {
                return Err(BoardError::Usage("nothing to change (see devboard.py set --help)".into()));
            }
            let (tb, tc, linked) = b.target(&db, &card)?;
            let (view, _) = tb.set(&mut db, &tc, ch, note.as_deref(), &by_of(&c), None, None)?;
            auto_claim(&tb, &mut db, &tc, &by_of(&c));
            out(&format!("{}\n", line(&shown(&tb, linked, view))));
        }
        Cmd::Note { c, card, text } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            warn_claim(&b, &db, &card, &by_of(&c));
            let (tb, tc, linked) = b.target(&db, &card)?;
            let view = shown(&tb, linked, tb.note(&mut db, &tc, &text, &by_of(&c), None)?);
            auto_claim(&tb, &mut db, &tc, &by_of(&c));
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Check { c, card, item, undo } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            warn_claim(&b, &db, &card, &by_of(&c));
            let (tb, tc, linked) = b.target(&db, &card)?;
            let view = shown(&tb, linked, tb.check(&mut db, &tc, item, !undo, &by_of(&c), None, None)?);
            auto_claim(&tb, &mut db, &tc, &by_of(&c));
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Move { c, card, status, rank } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            warn_claim(&b, &db, &card, &by_of(&c));
            let (tb, tc, linked) = b.target(&db, &card)?;
            let rank = if linked { None } else { rank.map(|r| json!(r)) };
            let view = shown(&tb, linked, tb.move_(&mut db, &tc, &status, &by_of(&c), None, None, rank)?);
            auto_claim(&tb, &mut db, &tc, &by_of(&c));
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Summary { c, column, watch } => {
            let render = |db: &Db| -> Result<String> {
                let b = board_of(&ctx, Some(db), &c)?;
                let mut cs = b.cards_with(db, c.json)?;
                if let Some(col) = column.as_deref().filter(|c| !c.is_empty()) {
                    cs.retain(|c| c.get("column").and_then(Value::as_str) == Some(col));
                }
                Ok(if c.json { json_out(&json!({"board": b.meta(), "cards": cs})) } else { summary_text(&b, &cs) })
            };
            print_watching(&ctx, watch, render)?;
        }
        Cmd::Show { c, card, events } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let d = b.detail(db.as_ref().expect("db"), &card, events)?;
            if c.json {
                out(&json_out(&Value::Object(d)));
                return Ok(());
            }
            out(&show_text(&d));
        }
        Cmd::History { c, limit } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let evs = b.history(db.as_ref().expect("db"), limit)?;
            if c.json {
                out(&json_out(&Value::Array(evs.into_iter().map(Value::Object).collect())));
                return Ok(());
            }
            out(&evs.iter().map(|e| ev_line(e) + "\n").collect::<String>());
        }
        Cmd::Pending { c } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let cs = b.pending(db.as_ref().expect("db"))?;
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
            let (tb, tc, linked) = b.target(&db, &card)?;
            let view = shown(&tb, linked, tb.claim(&mut db, &tc, &agent_name(as_.as_deref())?, &ttl, note.as_deref(), force, None)?);
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Release { c, card, as_, note } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            let (tb, tc, linked) = b.target(&db, &card)?;
            let view = shown(&tb, linked, tb.release(&mut db, &tc, &agent_name(as_.as_deref())?, note.as_deref(), None)?);
            out(&format!("{}\n", line(&view)));
        }
        Cmd::Who { c } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let cs = b.claims(db.as_ref().expect("db"))?;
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
        Cmd::Search { c: _, query } => {
            let q = crate::query::parse(&query)?;
            let db = ctx.ro()?.expect("ro always opens");
            let s: String = crate::query::search(&db, &q)?.iter().map(|(b, v)| format!("{b}  {}
", line(v))).collect();
            out(&s);
        }
        Cmd::Inbox { c, watch } => {
            let render = |db: &Db| -> Result<String> {
                let b = board_of(&ctx, Some(db), &c)?;
                let msgs = b.inbox(db, "agent")?;
                if c.json {
                    return Ok(json_out(&Value::Array(msgs.into_iter().map(Value::Object).collect())));
                }
                let mut s: String = msgs.iter().map(|m| message_line(m) + "\n").collect();
                if msgs.is_empty() {
                    s.push_str("nothing waiting for the agent\n");
                } else {
                    s.push_str(&format!("{} message(s) waiting; answer with devboard.py reply <card> <n> \"...\"\n", msgs.len()));
                }
                Ok(s)
            };
            print_watching(&ctx, watch, render)?;
        }
        Cmd::Ask { c, card, text } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            let (tb, tc, _) = b.target(&db, &card)?;
            let m = tb.ask(&mut db, &tc, &text, &by_of(&c), None)?;
            out(&format!("{card}#{} asked the user; the card is assigned to user until they answer (devboard.py requests shows what is open)\n", py_str(&m["n"])));
        }
        Cmd::Requests { c, all } => {
            let db = ctx.ro()?;
            let b = if all { pick(db.as_ref(), Some("user"), &ctx.cwd)? } else { board_of(&ctx, db.as_ref(), &c)? };
            let msgs = b.inbox(db.as_ref().expect("db"), "user")?;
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
            let (tb, tc, _) = b.target(&db, &card)?;
            let m = tb.reply(&mut db, &tc, n, &text, &by_of(&c), None)?;
            out(&format!("{card}#{} answered\n", py_str(&m["n"])));
        }
        Cmd::Attach { c, card, path, link } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            warn_claim(&b, &db, &card, &by_of(&c));
            let (tb, tc, _) = b.target(&db, &card)?;
            let f = tb.attach(&mut db, &tc, &path, link, &by_of(&c), None, &ctx.cwd)?;
            auto_claim(&tb, &mut db, &tc, &by_of(&c));
            let sha: String = f.get("sha1").and_then(Value::as_str).unwrap_or("").chars().take(12).collect();
            out(&format!("{card}: attached {} ({}, {} B, sha1 {sha})\n", py_str(&f["name"]), py_str(&f["mode"]), py_str(&f["size"])));
        }
        Cmd::Detach { c, card, name } => {
            let mut db = ctx.rw()?;
            let b = board_of(&ctx, Some(&db), &c)?;
            warn_claim(&b, &db, &card, &by_of(&c));
            let (tb, tc, _) = b.target(&db, &card)?;
            tb.detach(&mut db, &tc, &name, &by_of(&c), None)?;
            out(&format!("{card}: detached {name}\n"));
        }
        Cmd::Files { c, card } => {
            let db = ctx.ro()?;
            let b = board_of(&ctx, db.as_ref(), &c)?;
            let fs = b.files(db.as_ref().expect("db"), &card)?;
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
            let drift = b.audit(db.as_ref().expect("db"))?;
            let mut s: String = drift.iter().map(|(k, v)| format!("{k}: {}\n", v.join(", "))).collect();
            s.push_str(&if drift.is_empty() { "ok: every card matches its history\n".to_string() } else { format!("{} card(s) edited outside devboard.py\n", drift.len()) });
            out(&s);
            if !drift.is_empty() {
                return Err(BoardError::Findings);
            }
        }
        Cmd::LinkCard { c, refs } => {
            let mut db = ctx.rw()?;
            let bid = board_of(&ctx, Some(&db), &c)?.id();
            let mut n = 0;
            for r in &refs {
                n = crate::special::link(&mut db, &bid, r)?;
            }
            out(&format!("board {bid}: {n} linked card(s); a write on one goes to its source board\n"));
        }
        Cmd::UnlinkCard { c, refs } => {
            let mut db = ctx.rw()?;
            let bid = board_of(&ctx, Some(&db), &c)?.id();
            let mut n = 0;
            for r in &refs {
                n = crate::special::unlink(&mut db, &bid, r)?;
            }
            out(&format!("board {bid}: {n} linked card(s)\n"));
        }
        Cmd::LinkRollout { c: _, path } => {
            let id = crate::special::rollout::link(&ctx.home, &path, &ctx.cwd)?;
            out(&format!("linked as {id}\n"));
        }
        Cmd::Apply { c, file, dry_run } => {
            let (spec, src) = crate::cli::apply::load(&file)?;
            let mut db = ctx.rw()?;
            let bid = match c.board.clone().filter(|b| !b.is_empty()).or_else(|| spec.get("board").and_then(Value::as_str).filter(|b| !b.is_empty()).map(str::to_string)) {
                Some(b) => b,
                None => crate::store::home::resolve(Some(&db), &ctx.cwd)?
                    .ok_or_else(|| BoardError::Usage("no board: set \"board\" in the file or pass --board".into()))?,
            };
            let b = crate::store::home::open_any(&db, &bid)?;
            let ops_json = spec.get("ops").and_then(Value::as_array).cloned().unwrap_or_default();
            let ops = crate::cli::apply::plan(&db, &b, &ops_json, crate::cli::apply::OpSet::Apply07)?;
            if dry_run {
                out(&format!("ok: {} op(s) valid for board {} (dry run, nothing written)\n", ops.len(), b.id()));
                return Ok(());
            }
            let n = crate::cli::apply::run(&mut db, &b, ops, Some(&src), &by_of(&c))?;
            out(&format!("applied {n} op(s) to board {} (src {src})\n", b.id()));
        }
        Cmd::Migrate { c: _, dry_run } => {
            if dry_run {
                out(&format!("{}\n", crate::migrate::import::dry_run(&ctx.home)?));
                return Ok(());
            }
            if !crate::migrate::import::has_legacy(&ctx.home) {
                out("nothing to migrate\n");
                return Ok(());
            }
            prepare(&ctx)?;
        }
        Cmd::Export { c: _, format: _, to, yes } => {
            let db = ctx.rw()?;
            match to {
                Some(dir) => {
                    let n = crate::migrate::export::export_files(&db, std::path::Path::new(&dir), true)?;
                    out(&format!("exported {n} boards to {dir}\n"));
                }
                None => {
                    if !yes {
                        eprint!("write devboard 0.7 files into {} and move devboard.db aside? [y/N] ", ctx.home.display());
                        let mut answer = String::new();
                        let _ = std::io::stdin().read_line(&mut answer);
                        if !answer.trim().eq_ignore_ascii_case("y") {
                            return Err(BoardError::Usage("export cancelled".into()));
                        }
                    }
                    let n = crate::migrate::export::export_files(&db, &ctx.home, false)?;
                    db.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).ok();
                    drop(db);
                    let path = crate::store::db::db_path(&ctx.home);
                    let aside = ctx.home.join(format!("devboard.db.exported-{}", chrono::Local::now().format("%Y%m%dT%H%M%S")));
                    std::fs::rename(&path, &aside)?;
                    for ext in ["-wal", "-shm"] {
                        let _ = std::fs::remove_file(ctx.home.join(format!("devboard.db{ext}")));
                    }
                    out(&format!("exported {n} boards into {}; devboard 0.7 can read it now (database moved to {})\n", ctx.home.display(), aside.display()));
                }
            }
        }
        Cmd::Rebuild { c: _ } => {
            let mut db = ctx.rw()?;
            let n = crate::migrate::export::rebuild(&mut db)?;
            out(&format!("rebuilt messages, claims and attachments from {n} events\n"));
        }
        Cmd::Hint { c: _, cwd } => {
            let here = cwd.map(PathBuf::from).unwrap_or_else(|| ctx.cwd.clone());
            if let Ok(Some(line)) = crate::cli::hook::hint(&ctx.home, &here) {
                out(&format!("{line}\n"));
            }
        }
        Cmd::Hook { c: _ } => {
            let mut stdin = String::new();
            let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut stdin);
            if let Ok(Some(line)) = crate::cli::hook::hook(&ctx.home, &stdin, &ctx.cwd) {
                out(&format!("{line}\n"));
            }
        }
        Cmd::SetupAgent { c: _, agent, project, print } => {
            let cli = crate::cli::hook::cli_invocation();
            if print {
                out(&format!("{}\n", crate::cli::setup_agent::snippet(&cli)));
                return Ok(());
            }
            let home = crate::model::paths::home_dir().unwrap_or_default();
            let project = project.map(PathBuf::from).unwrap_or_else(|| ctx.cwd.clone());
            let path = crate::cli::setup_agent::setup(&agent, &home, &project, &cli)?;
            out(&format!("devboard instructions written to {}\n", path.display()));
        }
        Cmd::Mcp { c: _ } => crate::mcp::stdio()?,
        Cmd::Backup { c: _, to, off } => {
            if off {
                let was = crate::backup::off(&ctx.home)?;
                out(if was { "backup: off
" } else { "backup: was already off
" });
            } else {
                if let Some(to) = to {
                    let dir = crate::backup::set(&ctx.home, &ctx.cwd.join(to))?;
                    out(&format!("backup: boards go to {} (kept current while the page or the app runs)
", dir.display()));
                }
                out(&format!("{}
", crate::backup::run(&ctx.home)?));
            }
        }
        Cmd::Version { c: _ } => out(&format!("devboard {}\n", env!("CARGO_PKG_VERSION"))),
        Cmd::Serve { c: _, port, open } => {
            crate::server::serve(ctx.home.clone(), port, open)?;
        }
    }
    Ok(())
}

/// Returns the summary text: the header `<id> — <title> · <N> cards · avg <A> · <column> <n> ...` (plus ` · inbox <M> (devboard.py inbox)` when messages wait) and one line per card.
pub fn summary_text(b: &AnyBoard, cs: &[Map<String, Value>]) -> String {
    let meta = b.meta();
    let known: Vec<i64> = cs.iter().filter_map(|c| c.get("progress").and_then(Value::as_i64)).collect();
    let avg = if known.is_empty() {
        "—".to_string()
    } else {
        format!("{}%", round_half_even(known.iter().sum::<i64>() as f64 / known.len() as f64))
    };
    let counts: Vec<String> = meta
        .get("columns")
        .and_then(Value::as_object)
        .map(|cols| {
            cols.keys()
                .map(|k| format!("{k} {}", cs.iter().filter(|c| c.get("column").and_then(Value::as_str) == Some(k.as_str())).count()))
                .collect()
        })
        .unwrap_or_default();
    let waiting: i64 = cs.iter().filter_map(|c| c.get("messages_open").and_then(Value::as_i64)).sum();
    let title = meta.get("title").map(py_str).unwrap_or_default();
    let mut s = format!("{} — {title} · {} cards · avg {avg} · {}", b.id(), cs.len(), counts.join(" · "));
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

/// Returns the `show` text: the card line, the source line for linked cards, the set fields among situation/estimate/spent/due/tags/updated/etag, the card text after `---`, attachments, messages with their state, and the events after `--- events`.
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
    for key in ["situation", "estimate", "spent", "due", "tags", "updated", "etag"] {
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
