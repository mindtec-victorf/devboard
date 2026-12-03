use crate::error::{BoardError, Result};
use crate::model::card::{canonical, validate_changes};
use crate::model::derive::{self, COLUMNS};
use crate::model::ids::{check_by, check_id};
use crate::model::paths::resolve_path;
use crate::model::py::py_repr;
use crate::model::pyjson::dumps;
use crate::model::time::{now, parse_ts};
use crate::store::db::{sql_err, Db, WriteCtx};
use crate::store::templates::{board_template, default_template};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const ROLLOUT_PREFIX: &str = "rollout-";
pub const USER_BOARD: &str = "user";

#[derive(Debug, Clone)]
pub struct Board {
    pub id: String,
    pub meta: Map<String, Value>,
    pub dir: PathBuf,
}

/// Returns whether two JSON values are equal the way Python compares them: numbers by value (so 2 equals 2.0), everything else structurally.
pub fn py_eq(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (Some(Value::Number(x)), Some(Value::Number(y))) => x.as_f64() == y.as_f64(),
        (None, Some(Value::Null)) | (Some(Value::Null), None) => true,
        (x, y) => x == y,
    }
}

/// Returns whether a value counts as "nothing" for a change: missing, null or an empty list.
fn is_nothing(v: Option<&Value>) -> bool {
    matches!(v, None | Some(Value::Null)) || v.and_then(Value::as_array).is_some_and(|a| a.is_empty())
}

impl Board {
    /// Opens a regular board stored in the database; fails with `invalid board id ...` for a bad id and `board <repr> not found (devboard.py boards lists them)` when it does not exist.
    pub fn open(conn: &Connection, home: &Path, id: &str) -> Result<Board> {
        check_id("board", id)?;
        let meta: Option<String> = conn
            .query_row("SELECT meta_json FROM boards WHERE id = ?1", [id], |r| r.get(0))
            .optional()
            .map_err(sql_err)?;
        let Some(meta) = meta else {
            return Err(BoardError::NotFound(format!("board {} not found (devboard.py boards lists them)", py_repr(id))));
        };
        let meta: Value = serde_json::from_str(&meta).map_err(|e| BoardError::Io(format!("ValueError: {e}")))?;
        Ok(Board { id: id.to_string(), meta: meta.as_object().cloned().unwrap_or_default(), dir: home.join(id) })
    }

    /// Creates a board: rejects ids starting with `rollout-`, the reserved id `user`, existing ids and unknown templates; stores {id, title (stripped, else the id), repos (each resolved against `cwd`), columns, template, created}; writes the template's card text to `<home>/<id>/card.md.tmpl` and creates `<home>/<id>/cards/`.
    pub fn init(db: &mut Db, id: &str, title: &str, repos: &[String], template: Option<&str>, cwd: &Path) -> Result<Board> {
        check_id("board", id)?;
        if id.starts_with(ROLLOUT_PREFIX) {
            return Err(BoardError::Usage(format!("board ids starting with {} are reserved for rollouts", py_repr(ROLLOUT_PREFIX))));
        }
        if id == USER_BOARD {
            return Err(BoardError::Usage(format!(
                "board id {} is reserved for the automatic board of what is assigned to you",
                py_repr(USER_BOARD)
            )));
        }
        let home = db.home.clone();
        let exists: bool = db
            .conn
            .query_row("SELECT 1 FROM boards WHERE id = ?1", [id], |_| Ok(true))
            .optional()
            .map_err(sql_err)?
            .unwrap_or(false);
        if exists {
            return Err(BoardError::Usage(format!("board {} already exists", py_repr(id))));
        }
        let template = template.filter(|t| !t.is_empty()).map(str::to_string).unwrap_or_else(default_template);
        let (columns, card_md) = board_template(&template)?;
        let title = title.trim();
        let repos: Vec<Value> =
            repos.iter().map(|r| Value::String(resolve_path(r, cwd).to_string_lossy().into_owned())).collect();
        let mut meta = Map::new();
        meta.insert("id".into(), json!(id));
        meta.insert("title".into(), json!(if title.is_empty() { id } else { title }));
        meta.insert("repos".into(), Value::Array(repos));
        meta.insert("columns".into(), Value::Object(columns));
        meta.insert("template".into(), json!(template));
        meta.insert("created".into(), json!(now()));
        let dir = home.join(id);
        crate::store::db::atomic_write(&dir.join("card.md.tmpl"), card_md.as_bytes())?;
        std::fs::create_dir_all(dir.join("cards"))?;
        let text = dumps(&Value::Object(meta.clone()), Some(2), false) + "\n";
        db.write(|ctx| {
            ctx.tx.execute("INSERT INTO boards (id, meta_json) VALUES (?1, ?2)", params![id, text]).map_err(sql_err)?;
            Ok(())
        })?;
        Ok(Board { id: id.to_string(), meta, dir })
    }

    /// Returns the board metadata (id, title, repos, columns, template, created, and links when present).
    pub fn meta(&self) -> &Map<String, Value> {
        &self.meta
    }

    /// Writes a card's text file atomically inside the transaction (restored if it fails) and records it in the text cache.
    pub fn write_card_md(&self, ctx: &mut WriteCtx, cid: &str, text: &str) -> Result<()> {
        let path = self.md_path(cid);
        ctx.write_md(&path, text)?;
        if let Some((mtime, size)) = file_stamp(&path) {
            ctx.tx
                .execute(
                    "INSERT OR REPLACE INTO md_cache (board, card, mtime_ns, size, text) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![self.id, cid, mtime, size, text.as_bytes()],
                )
                .map_err(sql_err)?;
        }
        Ok(())
    }

    /// Returns a card's text bytes: the cached copy when the file's size and nanosecond modification time still match it, else the file itself (also when its time has whole seconds only), empty when missing.
    pub fn read_md(&self, conn: &Connection, cid: &str) -> Vec<u8> {
        let path = self.md_path(cid);
        let Some((mtime, size)) = file_stamp(&path) else { return std::fs::read(&path).unwrap_or_default() };
        let cached: Option<Vec<u8>> = conn
            .query_row(
                "SELECT text FROM md_cache WHERE board = ?1 AND card = ?2 AND mtime_ns = ?3 AND size = ?4",
                params![self.id, cid, mtime, size],
                |r| r.get(0),
            )
            .ok();
        cached.unwrap_or_else(|| std::fs::read(&path).unwrap_or_default())
    }

    /// Returns the path of a card's text file: `<home>/<board>/cards/<card>.md`.
    pub fn md_path(&self, cid: &str) -> PathBuf {
        self.dir.join("cards").join(format!("{cid}.md"))
    }

    /// Returns the card text with the board template's `{title}` replaced by `title`, or an empty text when the board has no `card.md.tmpl`.
    pub fn render_template(&self, title: &str) -> String {
        std::fs::read_to_string(self.dir.join("card.md.tmpl")).map(|t| t.replace("{title}", title)).unwrap_or_default()
    }

    /// Reads a card: returns (fields, text, etag), where etag is the first 12 hex digits of sha1(canonical fields + NUL + text); fails with `invalid card id ...` or `card <repr> not found in board <repr>`.
    pub fn read_card(&self, conn: &Connection, cid: &str) -> Result<(Map<String, Value>, String, String)> {
        check_id("card", cid)?;
        let json: Option<String> = conn
            .query_row("SELECT json FROM cards WHERE board = ?1 AND id = ?2", params![self.id, cid], |r| r.get(0))
            .optional()
            .map_err(sql_err)?;
        let Some(json) = json else {
            return Err(BoardError::NotFound(format!("card {} not found in board {}", py_repr(cid), py_repr(&self.id))));
        };
        let md = self.read_md(conn, cid);
        let etag = etag_of(json.as_bytes(), &md);
        let card: Value = serde_json::from_str(&json).map_err(|e| BoardError::Io(format!("ValueError: {e}")))?;
        Ok((card.as_object().cloned().unwrap_or_default(), String::from_utf8_lossy(&md).into_owned(), etag))
    }

    /// Fails with `Conflict` carrying the current card view when `etag` is given and differs from the card's etag.
    fn guard(&self, conn: &Connection, cid: &str, etag: Option<&str>) -> Result<()> {
        if let Some(e) = etag {
            let (_, _, current) = self.read_card(conn, cid)?;
            if e != current {
                let view = self.view(conn, cid)?;
                return Err(BoardError::Conflict("card changed since you read it; reload and retry".into(), Value::Object(view)));
            }
        }
        Ok(())
    }

    /// Appends one event to a card's history in the open transaction, with keys in the order ts, by, kind, changes (when non-empty), note (when non-empty), the extra keys, src (when given), and updates the message, claim and file projections from it.
    #[allow(clippy::too_many_arguments)]
    pub fn append_event(
        &self,
        ctx: &WriteCtx,
        cid: &str,
        by: &str,
        kind: &str,
        changes: Option<Map<String, Value>>,
        note: Option<&str>,
        extra: Vec<(&str, Value)>,
        src: Option<&str>,
    ) -> Result<Map<String, Value>> {
        let mut ev = Map::new();
        ev.insert("ts".into(), json!(now()));
        ev.insert("by".into(), json!(by));
        ev.insert("kind".into(), json!(kind));
        if let Some(c) = changes.filter(|c| !c.is_empty()) {
            ev.insert("changes".into(), Value::Object(c));
        }
        if let Some(n) = note.filter(|n| !n.is_empty()) {
            ev.insert("note".into(), json!(n));
        }
        for (k, v) in extra {
            ev.insert(k.into(), v);
        }
        if let Some(s) = src.filter(|s| !s.is_empty()) {
            ev.insert("src".into(), json!(s));
        }
        insert_event(&ctx.tx, &self.id, cid, &ev, None)?;
        Ok(ev)
    }

    /// Stores the card fields (canonical form) in the open transaction, inserting or replacing the row.
    pub fn store_card(&self, ctx: &WriteCtx, card: &Map<String, Value>) -> Result<()> {
        let id = card.get("id").and_then(Value::as_str).unwrap_or_default();
        ctx.tx
            .execute(
                "INSERT OR REPLACE INTO cards (board, id, json, updated) VALUES (?1, ?2, ?3, ?4)",
                params![self.id, id, canonical(card), card.get("updated").and_then(Value::as_str)],
            )
            .map_err(sql_err)?;
        Ok(())
    }

    /// Creates a card from `fields` plus `title` (validated like `set`; `title` wins over a title in fields), with `md` as its text or the board template; refuses a progress when the text has a checklist (`progress comes from the checklist; use check`) and an existing id (`card <repr> already exists`); logs a `create` event whose changes are [null, value] for every non-empty field.
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &self,
        db: &mut Db,
        cid: &str,
        title: &str,
        fields: Map<String, Value>,
        md: Option<String>,
        by: &str,
        src: Option<&str>,
    ) -> Result<Map<String, Value>> {
        let by = check_by(by)?;
        let mut all = fields;
        all.insert("title".into(), json!(title));
        let data = validate_changes(all)?;
        let text = md.unwrap_or_else(|| self.render_template(data.get("title").and_then(Value::as_str).unwrap_or("")));
        if !is_nothing(data.get("progress")) && !derive::checklist(&text).is_empty() {
            return Err(BoardError::Usage("progress comes from the checklist; use check".into()));
        }
        check_id("card", cid)?;
        db.write(|ctx| {
            let exists: bool = ctx
                .tx
                .query_row("SELECT 1 FROM cards WHERE board = ?1 AND id = ?2", params![self.id, cid], |_| Ok(true))
                .optional()
                .map_err(sql_err)?
                .unwrap_or(false);
            if exists {
                return Err(BoardError::Usage(format!("card {} already exists", py_repr(cid))));
            }
            self.write_card_md(ctx, cid, &text)?;
            let mut card = Map::new();
            card.insert("id".into(), json!(cid));
            for (k, v) in &data {
                card.insert(k.clone(), v.clone());
            }
            card.insert("updated".into(), json!(now()));
            self.store_card(ctx, &card)?;
            let created: Map<String, Value> = data
                .iter()
                .filter(|(_, v)| !is_nothing(Some(v)))
                .map(|(k, v)| (k.clone(), json!([null, v])))
                .collect();
            self.append_event(ctx, cid, &by, "create", Some(created), None, vec![], src)?;
            Ok(())
        })?;
        if data.get("assignee").and_then(Value::as_str) == Some("user") {
            let t = data.get("title").and_then(Value::as_str).unwrap_or("");
            crate::notify::tell_user(&self.notice_title(), &self.id, cid, t, None, &by);
        }
        self.view(&db.conn, cid)
    }

    /// Changes card fields: validates them, refuses a progress when the text has a checklist, unpins a dragged card (status null) when a new block or wait arrives without a status, writes only fields whose value really changes (Python equality; null and [] count as equal), and logs a `set` event with [old, new] pairs, a `note` event when only a note is given, or nothing at all; with `etag`, a stale etag fails with `Conflict`.
    #[allow(clippy::too_many_arguments)]
    pub fn set(
        &self,
        db: &mut Db,
        cid: &str,
        changes: Map<String, Value>,
        note: Option<&str>,
        by: &str,
        etag: Option<&str>,
        src: Option<&str>,
    ) -> Result<(Map<String, Value>, Map<String, Value>)> {
        let by = check_by(by)?;
        let mut changes = validate_changes(changes)?;
        let note = note.map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
        let diff = db.write(|ctx| {
            self.guard(&ctx.tx, cid, etag)?;
            let (mut card, md, _) = self.read_card(&ctx.tx, cid)?;
            if !is_nothing(changes.get("progress")) && !derive::checklist(&md).is_empty() {
                return Err(BoardError::Usage("progress comes from the checklist; use check".into()));
            }
            let new_block = crate::model::py::truthy(changes.get("blocked")) || crate::model::py::truthy(changes.get("waiting"));
            let status = card.get("status").and_then(Value::as_str);
            if new_block && !changes.contains_key("status") && status.is_some_and(|s| s != "blocked") {
                changes.insert("status".into(), Value::Null);
            }
            let mut diff = Map::new();
            for (k, v) in &changes {
                let old = card.get(k);
                if !py_eq(old, Some(v)) && !(is_nothing(Some(v)) && is_nothing(old)) {
                    diff.insert(k.clone(), json!([old.cloned().unwrap_or(Value::Null), v]));
                }
            }
            if diff.is_empty() && note.is_none() {
                return Ok(diff);
            }
            if !diff.is_empty() {
                for (k, pair) in &diff {
                    card.insert(k.clone(), pair[1].clone());
                }
                card.insert("updated".into(), json!(now()));
                self.store_card(ctx, &card)?;
            }
            let kind = if diff.is_empty() { "note" } else { "set" };
            self.append_event(ctx, cid, &by, kind, Some(diff.clone()), note.as_deref(), vec![], src)?;
            Ok(diff)
        })?;
        let view = self.view(&db.conn, cid)?;
        if diff.get("assignee").and_then(|p| p.get(1)).and_then(Value::as_str) == Some("user") {
            let t = view.get("title").and_then(Value::as_str).unwrap_or("").to_string();
            crate::notify::tell_user(&self.notice_title(), &self.id, cid, &t, note.as_deref(), &by);
        }
        Ok((view, diff))
    }

    /// Logs a milestone on a card; fails with `note is empty` for blank text.
    pub fn note(&self, db: &mut Db, cid: &str, text: &str, by: &str, src: Option<&str>) -> Result<Map<String, Value>> {
        let by = check_by(by)?;
        let text = text.trim();
        if text.is_empty() {
            return Err(BoardError::Usage("note is empty".into()));
        }
        db.write(|ctx| {
            self.read_card(&ctx.tx, cid)?;
            self.append_event(ctx, cid, &by, "note", None, Some(text), vec![], src)?;
            Ok(())
        })?;
        self.view(&db.conn, cid)
    }

    /// Ticks (or unticks) checklist item `n` (1-based) in the card text; writes nothing when the item already has that state; otherwise updates the text and `updated` and logs a `check` event with note `[x] <item>` or `[ ] <item>`, item, done and progress [before, after].
    pub fn check(&self, db: &mut Db, cid: &str, n: i64, done: bool, by: &str, etag: Option<&str>, src: Option<&str>) -> Result<Map<String, Value>> {
        let by = check_by(by)?;
        db.write(|ctx| {
            self.guard(&ctx.tx, cid, etag)?;
            let (mut card, md, _) = self.read_card(&ctx.tx, cid)?;
            let (new_md, text) = derive::toggle(&md, n, done)?;
            if new_md == md {
                return Ok(());
            }
            let before = derive::progress(&card, &md);
            card.insert("updated".into(), json!(now()));
            self.store_card(ctx, &card)?;
            let after = derive::progress(&card, &new_md);
            let mark = if done { 'x' } else { ' ' };
            self.append_event(
                ctx,
                cid,
                &by,
                "check",
                None,
                Some(&format!("[{mark}] {text}")),
                vec![("item", json!(n)), ("done", json!(done)), ("progress", json!([before, after]))],
                src,
            )?;
            self.write_card_md(ctx, cid, &new_md)?;
            Ok(())
        })?;
        self.view(&db.conn, cid)
    }

    /// Pins a card to a column (a drag): with `rank` and the card's current column, only the rank changes so an automatic column stays automatic; leaving the blocked column also clears blocked and waiting in the same event; fails with `status must be one of todo, blocked, doing, final, done` for any other column.
    #[allow(clippy::too_many_arguments)]
    pub fn move_(&self, db: &mut Db, cid: &str, status: &str, by: &str, etag: Option<&str>, src: Option<&str>, rank: Option<Value>) -> Result<Map<String, Value>> {
        if !COLUMNS.contains(&status) {
            return Err(BoardError::Usage(format!("status must be one of {}", COLUMNS.join(", "))));
        }
        let column = self.view(&db.conn, cid)?.get("column").and_then(Value::as_str).unwrap_or("").to_string();
        let mut changes = Map::new();
        if !(rank.is_some() && status == column) {
            changes.insert("status".into(), json!(status));
        }
        if let Some(r) = rank {
            changes.insert("rank".into(), r);
        }
        if status != "blocked" && column == "blocked" {
            changes.insert("blocked".into(), Value::Null);
            changes.insert("waiting".into(), Value::Null);
        }
        Ok(self.set(db, cid, changes, None, by, etag, src)?.0)
    }
}

/// Returns the etag of a card: the first 12 hex digits of sha1(canonical card bytes + NUL + text bytes).
pub fn etag_of(json: &[u8], md: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update(json);
    h.update(b"\0");
    h.update(md);
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    hex[..12].to_string()
}

/// Appends a board-level event (card `''`) with keys ts, by, kind and then `payload`, in the open transaction; card readers, history and export skip these events. Returns the new `seq`.
pub fn append_board_event(ctx: &WriteCtx, board: &str, kind: &str, payload: Map<String, Value>, by: &str) -> Result<i64> {
    let mut ev = Map::new();
    ev.insert("ts".into(), json!(now()));
    ev.insert("by".into(), json!(by));
    ev.insert("kind".into(), json!(kind));
    ev.extend(payload);
    insert_event(&ctx.tx, board, "", &ev, None)?;
    Ok(ctx.tx.last_insert_rowid())
}

/// Inserts one event (serialised like Python's `json.dumps`, or the given original `line`) into the history and updates the projections it affects: open messages and answers, the active claim, and the current attachments.
pub fn insert_event(conn: &Connection, board: &str, cid: &str, ev: &Map<String, Value>, line: Option<&str>) -> Result<()> {
    let text = match line {
        Some(l) => l.to_string(),
        None => dumps(&Value::Object(ev.clone()), None, false),
    };
    let s = |k: &str| ev.get(k).and_then(Value::as_str).map(str::to_string);
    conn.execute(
        "INSERT INTO events (board, card, ts, by_, kind, line) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![board, cid, s("ts"), s("by"), s("kind"), text],
    )
    .map_err(sql_err)?;
    project(conn, board, cid, ev)
}

/// Updates the projections for one event: `message` adds an open message (to the agent unless `to` says otherwise), `reply` closes the message it answers (one marked `reopen` opens it for the agents instead), `claim` records the active claim (keeping `since` when the same agent renews before expiry), `release` removes it, `attach` stores the file record and `detach` removes it.
pub fn project(conn: &Connection, board: &str, cid: &str, ev: &Map<String, Value>) -> Result<()> {
    let kind = ev.get("kind").and_then(Value::as_str).unwrap_or("");
    let ts = ev.get("ts").and_then(Value::as_str).unwrap_or("");
    match kind {
        "message" => {
            if let Some(n) = ev.get("n").and_then(Value::as_i64) {
                let to = ev.get("to").and_then(Value::as_str).unwrap_or("agent");
                conn.execute(
                    "INSERT OR REPLACE INTO messages (board, card, n, to_, open) VALUES (?1, ?2, ?3, ?4, 1)",
                    params![board, cid, n, to],
                )
                .map_err(sql_err)?;
            }
        }
        "reply" => {
            if let Some(n) = ev.get("reply_to").and_then(Value::as_i64) {
                let sql = if ev.get("reopen") == Some(&Value::Bool(true)) {
                    "UPDATE messages SET open = 1, to_ = 'agent' WHERE board = ?1 AND card = ?2 AND n = ?3"
                } else {
                    "UPDATE messages SET open = 0 WHERE board = ?1 AND card = ?2 AND n = ?3"
                };
                conn.execute(sql, params![board, cid, n]).map_err(sql_err)?;
            }
        }
        "claim" => {
            let agent = ev.get("agent").and_then(Value::as_str).unwrap_or("");
            let until_ts = ev.get("until_ts").and_then(Value::as_f64).unwrap_or(0.0);
            let ev_ts = parse_ts(ts).unwrap_or(0.0);
            let prev: Option<(String, String, f64)> = conn
                .query_row(
                    "SELECT agent, since, until_ts FROM claims WHERE board = ?1 AND card = ?2",
                    params![board, cid],
                    |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get(2)?)),
                )
                .optional()
                .map_err(sql_err)?;
            let since = match prev {
                Some((a, since, u)) if a == agent && u > ev_ts => since,
                _ => ts.to_string(),
            };
            conn.execute(
                "INSERT OR REPLACE INTO claims (board, card, agent, since, until, until_ts, note) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    board,
                    cid,
                    agent,
                    since,
                    ev.get("until").and_then(Value::as_str),
                    until_ts,
                    ev.get("note").and_then(Value::as_str)
                ],
            )
            .map_err(sql_err)?;
        }
        "release" => {
            conn.execute("DELETE FROM claims WHERE board = ?1 AND card = ?2", params![board, cid]).map_err(sql_err)?;
        }
        "attach" => {
            if let Some(name) = ev.get("name").and_then(Value::as_str) {
                let mut rec = Map::new();
                for k in ["name", "size", "sha1", "mode", "path", "ts", "by"] {
                    rec.insert(k.into(), ev.get(k).cloned().unwrap_or(Value::Null));
                }
                conn.execute(
                    "INSERT OR REPLACE INTO files (board, card, name, record) VALUES (?1, ?2, ?3, ?4)",
                    params![board, cid, name, Value::Object(rec).to_string()],
                )
                .map_err(sql_err)?;
            }
        }
        "detach" => {
            if let Some(name) = ev.get("name").and_then(Value::as_str) {
                conn.execute("DELETE FROM files WHERE board = ?1 AND card = ?2 AND name = ?3", params![board, cid, name])
                    .map_err(sql_err)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Returns (modification time in nanoseconds, size) of a file usable as a cache key, or None when the file is missing or its filesystem keeps whole-second times only (a change within the same second could not be told apart).
pub fn file_stamp(path: &Path) -> Option<(i64, i64)> {
    let m = std::fs::metadata(path).ok()?;
    let ns = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as i64;
    if ns % 1_000_000_000 == 0 {
        return None;
    }
    Some((ns, m.len() as i64))
}
