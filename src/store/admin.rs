use crate::error::Result;
use crate::model::card::validate_changes;
use crate::model::derive::round_half_even;
use crate::model::ids::{check_by, is_id};
use crate::model::paths::home_dir;
use crate::model::py::py_repr;
use crate::model::pyjson::dumps;
use crate::model::time::{now, parse_ts};
use crate::store::board::{py_eq, Board};
use crate::store::db::{sql_err, Db};
use crate::store::home::{archived, list_boards};
use crate::store::read::files_of;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// Returns a path with the user's home folder written as `~` when the path is that folder or lies under it; other paths are returned unchanged.
pub fn tilde(path: &str) -> String {
    let Some(h) = home_dir() else { return path.to_string() };
    let h = h.to_string_lossy().into_owned();
    let sep = std::path::MAIN_SEPARATOR;
    if path == h || path.starts_with(&format!("{h}{sep}")) {
        format!("~{}", &path[h.len()..])
    } else {
        path.to_string()
    }
}

/// Hides (`on` = true) or shows again a board by appending {ts, by, board, archived} to the archive log and an `archive`/`unarchive` board event in the same transaction; fails with `NotFound` for an unknown board and with the `by` rule for a blank writer.
pub fn set_archived(db: &mut Db, bid: &str, on: bool, by: &str) -> Result<Map<String, Value>> {
    let by = check_by(by)?;
    crate::store::home::open_any(db, bid)?;
    let line = dumps(&json!({"ts": now(), "by": by, "board": bid, "archived": on}), None, false);
    db.write(|ctx| {
        ctx.tx.execute("INSERT INTO archive_log (line) VALUES (?1)", [line]).map_err(sql_err)?;
        crate::store::board::append_board_event(ctx, bid, if on { "archive" } else { "unarchive" }, Map::new(), &by)?;
        Ok(())
    })?;
    Ok(json!({"id": bid, "archived": on}).as_object().cloned().unwrap_or_default())
}

/// Sets a board's background (`value` = {kind, id}) in its metadata and logs a `background` board event with the value, in one transaction; fails with `NotFound` for an unknown board and with the `by` rule for a blank writer. Returns the new metadata.
pub fn set_background(db: &mut Db, bid: &str, value: Value, by: &str) -> Result<Map<String, Value>> {
    let by = check_by(by)?;
    let b = crate::store::board::Board::open(&db.conn, &db.home, bid)?;
    let mut meta = b.meta.clone();
    meta.insert("background".into(), value.clone());
    let text = dumps(&Value::Object(meta.clone()), Some(2), false) + "\n";
    db.write(|ctx| {
        ctx.tx.execute("UPDATE boards SET meta_json = ?1 WHERE id = ?2", rusqlite::params![text, bid]).map_err(sql_err)?;
        let mut payload = Map::new();
        payload.insert("background".into(), value);
        crate::store::board::append_board_event(ctx, bid, "background", payload, &by)?;
        Ok(())
    })?;
    Ok(meta)
}

/// Puts a board in the home-screen group `group` (trimmed; empty or None goes back to the automatic group, its first repository folder) by setting or removing `home_group` in its metadata, and logs a `home_group` board event with the value, in one transaction; fails with `NotFound` for an unknown board and with the `by` rule for a blank writer. Returns the new metadata.
pub fn set_home_group(db: &mut Db, bid: &str, group: Option<&str>, by: &str) -> Result<Map<String, Value>> {
    let by = check_by(by)?;
    let b = crate::store::board::Board::open(&db.conn, &db.home, bid)?;
    let mut meta = b.meta.clone();
    let group = group.map(str::trim).filter(|g| !g.is_empty());
    match group {
        Some(g) => meta.insert("home_group".into(), json!(g)),
        None => meta.remove("home_group"),
    };
    let text = dumps(&Value::Object(meta.clone()), Some(2), false) + "
";
    db.write(|ctx| {
        ctx.tx.execute("UPDATE boards SET meta_json = ?1 WHERE id = ?2", rusqlite::params![text, bid]).map_err(sql_err)?;
        let mut payload = Map::new();
        payload.insert("home_group".into(), group.map(|g| json!(g)).unwrap_or(Value::Null));
        crate::store::board::append_board_event(ctx, bid, "home_group", payload, &by)?;
        Ok(())
    })?;
    Ok(meta)
}

/// Returns the home-screen rows of every board: id, kind, archived, title, cards, done (cards in the last column), group (first repo), group_name, group_label (first repo with `~`; all three are the board's `home_group` when one is set), counts per column, avg progress (rounded half to even), messages_open, requests_open and updated (newest card update, else the board's creation time); a board that fails to load becomes an error row without group_label and requests_open.
pub fn overview(db: Option<&Db>) -> Result<Vec<Map<String, Value>>> {
    let mut out = Vec::new();
    let Some(d) = db else { return Ok(out) };
    let hidden = archived(db)?;
    if let Some(row) = crate::special::userboard::overview_row(d)? {
        out.push(row);
    }
    for (bid, kind) in list_boards(db)? {
        if bid == crate::store::board::USER_BOARD {
            continue;
        }
        let mut row = Map::new();
        row.insert("id".into(), json!(bid));
        row.insert("kind".into(), json!(kind));
        row.insert("archived".into(), json!(hidden.contains(&bid)));
        let loaded = crate::store::home::open_any(d, &bid).and_then(|b| {
            let cs = b.cards(d)?;
            Ok((b, cs))
        });
        let (b, cs) = match loaded {
            Ok(v) => v,
            Err(e) => {
                for (k, v) in [
                    ("title", json!(bid)), ("cards", json!(0)), ("done", json!(0)), ("group", Value::Null), ("group_name", Value::Null),
                    ("counts", json!({})), ("avg", Value::Null), ("messages_open", json!(0)), ("updated", Value::Null),
                ] {
                    row.insert(k.into(), v);
                }
                row.insert("error".into(), json!(e.python_message()));
                out.push(row);
                continue;
            }
        };
        let meta = b.meta();
        let meta = &meta;
        let cols: Vec<String> = meta.get("columns").and_then(Value::as_object).map(|c| c.keys().cloned().collect()).unwrap_or_default();
        let repos: Vec<String> = meta.get("repos").and_then(Value::as_array).map(|a| a.iter().filter_map(|r| r.as_str().map(str::to_string)).collect()).unwrap_or_default();
        let col_of = |c: &Map<String, Value>| c.get("column").and_then(Value::as_str).unwrap_or("").to_string();
        let known: Vec<i64> = cs.iter().filter_map(|c| c.get("progress").and_then(Value::as_i64)).collect();
        let newest = cs
            .iter()
            .filter_map(|c| c.get("updated").and_then(Value::as_str).filter(|u| !u.is_empty()))
            .max_by(|a, b| parse_ts(a).unwrap_or(0.0).total_cmp(&parse_ts(b).unwrap_or(0.0)))
            .map(|u| json!(u))
            .unwrap_or_else(|| meta.get("created").cloned().unwrap_or(Value::Null));
        let mut counts = Map::new();
        for k in &cols {
            counts.insert(k.clone(), json!(cs.iter().filter(|c| col_of(c) == *k).count()));
        }
        let sum = |k: &str| -> i64 { cs.iter().filter_map(|c| c.get(k).and_then(Value::as_i64)).sum() };
        row.insert("title".into(), meta.get("title").cloned().unwrap_or(json!(bid)));
        row.insert("cards".into(), json!(cs.len()));
        row.insert("done".into(), json!(cols.last().map(|l| cs.iter().filter(|c| col_of(c) == *l).count()).unwrap_or(0)));
        row.insert("group".into(), repos.first().map(|r| json!(r)).unwrap_or(Value::Null));
        row.insert(
            "group_name".into(),
            repos.first().map(|r| json!(Path::new(r).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())).unwrap_or(Value::Null),
        );
        row.insert("group_label".into(), repos.first().map(|r| json!(tilde(r))).unwrap_or(Value::Null));
        if let Some(g) = meta.get("home_group").filter(|g| g.as_str().is_some_and(|s| !s.is_empty())) {
            for k in ["group", "group_name", "group_label"] {
                row.insert(k.into(), g.clone());
            }
        }
        row.insert("counts".into(), Value::Object(counts));
        row.insert(
            "avg".into(),
            if known.is_empty() { Value::Null } else { json!(round_half_even(known.iter().sum::<i64>() as f64 / known.len() as f64)) },
        );
        row.insert("messages_open".into(), json!(sum("messages_open")));
        row.insert("requests_open".into(), json!(sum("requests_open")));
        row.insert("updated".into(), newest);
        out.push(row);
    }
    Ok(out)
}

impl Board {
    /// Returns the board's problems as readable lines (empty = healthy): unexpected files and orphan card texts in `cards/`, card rows whose id or fields are invalid, unreadable 0.x history lines and conflicting 0.x files met during import, attachments whose bytes are missing, and repos that do not exist.
    pub fn validate(&self, db: &Db) -> Result<Vec<String>> {
        let mut probs = Vec::new();
        let ids = self.card_ids(&db.conn)?;
        let cards_dir = self.dir.join("cards");
        if let Ok(rd) = std::fs::read_dir(&cards_dir) {
            let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            for name in names {
                if name.starts_with('.') {
                    continue;
                }
                let (stem, ext) = name.rsplit_once('.').map(|(s, e)| (s.to_string(), format!(".{e}"))).unwrap_or((name.clone(), String::new()));
                if ext != ".md" || !is_id(&stem) {
                    probs.push(format!("unexpected file cards/{name}"));
                } else if !ids.contains(&stem) {
                    probs.push(format!("orphan cards/{stem}.md (no {stem}.json)"));
                }
            }
        }
        for cid in &ids {
            let (card, _, _) = self.read_card(&db.conn, cid)?;
            if card.get("id").and_then(Value::as_str) != Some(cid.as_str()) {
                let shown = card.get("id").and_then(Value::as_str).map(py_repr).unwrap_or_else(|| "None".into());
                probs.push(format!("cards/{cid}.json: id {shown} differs from the file name"));
            }
            let fields: Map<String, Value> = card.into_iter().filter(|(k, _)| k != "id" && k != "updated").collect();
            if let Err(e) = validate_changes(fields) {
                probs.push(format!("cards/{cid}.json: {}", e.message()));
            }
        }
        for key in [format!("torn:{}", self.id), format!("conflicts:{}", self.id)] {
            let lines: Option<String> = db.conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).ok();
            for line in lines.unwrap_or_default().lines() {
                probs.push(line.to_string());
            }
        }
        for cid in &ids {
            for f in files_of(&self.events(&db.conn, cid)?) {
                let name = f.get("name").and_then(Value::as_str).unwrap_or("");
                let p = if f.get("mode").and_then(Value::as_str) == Some("link") {
                    std::path::PathBuf::from(f.get("path").and_then(Value::as_str).unwrap_or(""))
                } else {
                    self.files_dir(cid).join(name)
                };
                if !p.is_file() {
                    probs.push(format!("cards/{cid}: attachment {name} is missing ({})", p.display()));
                }
            }
        }
        for r in self.meta.get("repos").and_then(Value::as_array).cloned().unwrap_or_default() {
            if let Some(r) = r.as_str() {
                if !Path::new(r).exists() {
                    probs.push(format!("board.json: repo {r} does not exist"));
                }
            }
        }
        Ok(probs)
    }

    /// Replays every card's `create` and `set` events and compares the result with the stored fields (id and updated excluded, null and empty lists ignored); returns {card: [fields that differ]} for cards changed outside devboard.
    pub fn audit(&self, conn: &rusqlite::Connection) -> Result<BTreeMap<String, Vec<String>>> {
        let mut drift = BTreeMap::new();
        for cid in self.card_ids(conn)? {
            let (card, _, _) = self.read_card(conn, &cid)?;
            let mut state: Map<String, Value> = Map::new();
            let mut opaque: Vec<String> = Vec::new();
            for ev in self.events(conn, &cid)? {
                if !matches!(ev.get("kind").and_then(Value::as_str), Some("create") | Some("set")) {
                    continue;
                }
                if let Some(Value::Object(ch)) = ev.get("changes") {
                    for (k, pair) in ch {
                        match pair.as_array().filter(|a| a.len() == 2) {
                            Some(a) => {
                                state.insert(k.clone(), a[1].clone());
                                opaque.retain(|o| o != k);
                            }
                            None => {
                                state.insert(k.clone(), Value::Null);
                                opaque.push(k.clone());
                            }
                        }
                    }
                }
            }
            let empty = |v: &Value| v.is_null() || v.as_array().is_some_and(|a| a.is_empty());
            let stored: Map<String, Value> = card.into_iter().filter(|(k, _)| k != "id" && k != "updated").collect();
            let replay: Map<String, Value> = state.into_iter().filter(|(k, v)| !empty(v) || opaque.contains(k)).collect();
            let mut keys: Vec<String> = stored.keys().chain(replay.keys()).cloned().collect();
            keys.sort();
            keys.dedup();
            let bad: Vec<String> = keys.into_iter().filter(|k| opaque.contains(k) || !py_eq(stored.get(k), replay.get(k))).collect();
            if !bad.is_empty() {
                drift.insert(cid, bad);
            }
        }
        Ok(drift)
    }
}
