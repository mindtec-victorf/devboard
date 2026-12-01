use crate::error::{BoardError, Result};
use crate::model::derive::round_half_even;
use crate::model::py::{py_repr, truthy};
use crate::model::time::parse_ts;
use crate::store::board::{Board, USER_BOARD};
use crate::store::db::Db;
use crate::store::home::{archived, list_boards};
use crate::store::read::py_head;
use serde_json::{json, Map, Value};

pub const TITLE: &str = "For you";
pub const READ_ONLY: &str = "the 'user' board is built from the other boards; write on the original card";
const COLUMNS: [(&str, &str); 4] = [("todo", "To do"), ("blocked", "Blocked / waiting"), ("doing", "In progress"), ("final", "Final touches")];

/// Returns the metadata of the automatic board: {id: user, title: For you, repos: [], columns: todo, blocked, doing, final}.
pub fn meta() -> Map<String, Value> {
    let mut cols = Map::new();
    for (k, v) in COLUMNS {
        cols.insert(k.into(), json!(v));
    }
    json!({"id": USER_BOARD, "title": TITLE, "repos": [], "columns": cols}).as_object().cloned().unwrap_or_default()
}

/// Returns the regular, non-archived boards the automatic board reads from (boards that fail to open are skipped).
pub fn sources(db: &Db) -> Result<Vec<Board>> {
    let hidden = archived(Some(db))?;
    Ok(list_boards(Some(db))?
        .into_iter()
        .filter(|(b, k)| k == "board" && !hidden.contains(b) && b != USER_BOARD)
        .filter_map(|(b, _)| Board::open(&db.conn, &db.home, &b).ok())
        .collect())
}

/// Returns a source card view as shown on the automatic board: id `<board>:<card>`, source_board, source_title, source_id and an empty etag.
pub fn wrap(b: &Board, mut c: Map<String, Value>) -> Map<String, Value> {
    let id = c.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    c.insert("id".into(), json!(format!("{}:{id}", b.id)));
    c.insert("source_board".into(), json!(b.id));
    c.insert("source_title".into(), b.meta.get("title").cloned().unwrap_or(json!(b.id)));
    c.insert("source_id".into(), json!(id));
    c.insert("etag".into(), json!(""));
    c
}

/// Splits a `<board>:<card>` id into its source board and card id; fails with `card <repr> not found in 'user' (ids look like <board>:<card>)` for an id without `:`.
pub fn split(db: &Db, cid: &str) -> Result<(Board, String)> {
    let Some((bid, card)) = cid.split_once(':') else {
        return Err(BoardError::NotFound(format!("card {} not found in 'user' (ids look like <board>:<card>)", py_repr(cid))));
    };
    Ok((Board::open(&db.conn, &db.home, bid)?, card.to_string()))
}

/// Returns every open card that is for the person: not done, and assigned to `user` or carrying an open request; sorted by priority (missing = 99), then source board, then source card id as text.
pub fn cards(db: &Db) -> Result<Vec<Map<String, Value>>> {
    let mut out = Vec::new();
    for b in sources(db)? {
        for c in b.cards(&db.conn)? {
            let done = c.get("column").and_then(Value::as_str) == Some("done");
            if !done && (c.get("assignee").and_then(Value::as_str) == Some("user") || truthy(c.get("requests_open"))) {
                out.push(wrap(&b, c));
            }
        }
    }
    let prio = |c: &Map<String, Value>| c.get("priority").and_then(Value::as_i64).filter(|p| *p != 0).unwrap_or(99);
    let s = |c: &Map<String, Value>, k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    out.sort_by(|a, b| prio(a).cmp(&prio(b)).then_with(|| s(a, "source_board").cmp(&s(b, "source_board"))).then_with(|| s(a, "source_id").cmp(&s(b, "source_id"))));
    let order = order(db)?;
    let at = |c: &Map<String, Value>| order.iter().position(|o| Some(o.as_str()) == c.get("id").and_then(Value::as_str)).unwrap_or(usize::MAX);
    out.sort_by_key(at);
    Ok(out)
}

/// Returns the person's own order of the automatic board (card ids `<board>:<card>`), empty until they reorder it.
pub fn order(db: &Db) -> Result<Vec<String>> {
    let raw: Option<String> = db.conn.query_row("SELECT value FROM meta WHERE key = 'user_order'", [], |r| r.get(0)).ok();
    Ok(raw.and_then(|r| serde_json::from_str::<Vec<String>>(&r).ok()).unwrap_or_default())
}

/// Stores the person's order of the automatic board and logs a `user_order` board event on `user` with the ids, in one transaction; cards listed come first in that order, the others keep the default order after them.
pub fn set_order(db: &mut Db, cards: &[String], by: &str) -> Result<()> {
    let by = crate::model::ids::check_by(by)?;
    let text = serde_json::to_string(cards).map_err(|e| BoardError::Io(e.to_string()))?;
    db.write(|ctx| {
        ctx.tx.execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('user_order', ?1)", [&text]).map_err(crate::store::db::sql_err)?;
        let mut payload = Map::new();
        payload.insert("cards".into(), json!(cards));
        crate::store::board::append_board_event(ctx, USER_BOARD, "user_order", payload, &by)?;
        Ok(())
    })
}

/// Returns the events of every card on the automatic board, each with card `<board>:<card>` and seq, newest first, cut like `[:limit]` (0 = all).
pub fn history(db: &Db, limit: i64) -> Result<Vec<Map<String, Value>>> {
    let mut evs: Vec<(f64, String, i64, Map<String, Value>)> = Vec::new();
    for c in cards(db)? {
        let b = Board::open(&db.conn, &db.home, c["source_board"].as_str().unwrap_or(""))?;
        let id = c["id"].as_str().unwrap_or("").to_string();
        for (i, mut ev) in b.events(&db.conn, c["source_id"].as_str().unwrap_or(""))?.into_iter().enumerate() {
            ev.insert("card".into(), json!(id));
            ev.insert("seq".into(), json!(i));
            let t = ev.get("ts").and_then(Value::as_str).and_then(parse_ts).unwrap_or(0.0);
            evs.push((t, id.clone(), i as i64, ev));
        }
    }
    evs.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| b.2.cmp(&a.2)));
    Ok(py_head(evs.into_iter().map(|e| e.3).collect(), limit))
}

/// Returns the open requests to the person across all source boards, card ids written `<board>:<card>`, oldest first by (time, card, number).
pub fn requests(db: &Db) -> Result<Vec<Map<String, Value>>> {
    let mut out: Vec<(f64, String, i64, Map<String, Value>)> = Vec::new();
    for b in sources(db)? {
        for mut m in b.inbox(&db.conn, "user")? {
            let card = format!("{}:{}", b.id, m.get("card").and_then(Value::as_str).unwrap_or(""));
            m.insert("card".into(), json!(card));
            let t = m.get("ts").and_then(Value::as_str).and_then(parse_ts).unwrap_or(0.0);
            let n = m.get("n").and_then(Value::as_i64).unwrap_or(0);
            out.push((t, card, n, m));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    Ok(out.into_iter().map(|x| x.3).collect())
}

/// Returns the change token of the automatic board: 12 hex digits of sha1 over `<board>:<rev>;` of every source board.
pub fn rev(db: &Db) -> Result<String> {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    for b in sources(db)? {
        h.update(format!("{}:{};", b.id, b.rev(&db.conn)?));
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>()[..12].to_string())
}

/// Returns the home-screen row of the automatic `user` board (first on the home screen), or None while nothing is for the person.
pub fn overview_row(db: &Db) -> Result<Option<Map<String, Value>>> {
    let mine = cards(db)?;
    if mine.is_empty() {
        return Ok(None);
    }
    let known: Vec<i64> = mine.iter().filter_map(|c| c.get("progress").and_then(Value::as_i64)).collect();
    let newest = mine
        .iter()
        .filter_map(|c| c.get("updated").and_then(Value::as_str).filter(|u| !u.is_empty()))
        .max_by(|a, b| parse_ts(a).unwrap_or(0.0).total_cmp(&parse_ts(b).unwrap_or(0.0)))
        .map(|u| json!(u))
        .unwrap_or(Value::Null);
    let mut counts = Map::new();
    for (k, _) in COLUMNS {
        counts.insert(k.into(), json!(mine.iter().filter(|c| c.get("column").and_then(Value::as_str) == Some(k)).count()));
    }
    let row = json!({
        "id": USER_BOARD, "kind": "user", "archived": false, "title": TITLE, "cards": mine.len(), "done": 0,
        "group": null, "group_name": null, "group_label": null, "counts": counts,
        "avg": if known.is_empty() { Value::Null } else { json!(round_half_even(known.iter().sum::<i64>() as f64 / known.len() as f64)) },
        "messages_open": 0,
        "requests_open": mine.iter().filter_map(|c| c.get("requests_open").and_then(Value::as_i64)).sum::<i64>(),
        "updated": newest,
    });
    Ok(row.as_object().cloned())
}
