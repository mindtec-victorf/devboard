use crate::cli::apply::{self, OpSet};
use crate::error::{BoardError, Result};
use crate::model::ids::check_by;
use crate::store::db::{sql_err, Db};
use serde_json::{json, Map, Value};
use std::path::Path;

/// Runs a `POST /api/ops` body {board, ops, by?} as one validated batch with the page op set: nothing is written unless every op is valid. `by` defaults to `human`. Answers 200 with {applied, seq: the highest event number after the batch, cards: {card id as sent: its view}}; errors are a usage error (400, `op <n>: ...`), a conflict (409, with the card view) or a read-only board (405).
pub fn batch(home: &Path, body: Map<String, Value>) -> Result<(u16, Value)> {
    let bid = body.get("board").and_then(Value::as_str).filter(|b| !b.is_empty()).ok_or_else(|| BoardError::Usage("board required".into()))?;
    let ops = body.get("ops").and_then(Value::as_array).ok_or_else(|| BoardError::Usage("ops must be a list".into()))?;
    let by = check_by(body.get("by").and_then(Value::as_str).unwrap_or("human"))?;
    let mut db = Db::open_rw(home)?;
    let b = crate::special::open(&db, bid)?;
    let planned = apply::plan(&db, &b, ops, OpSet::Page)?;
    let touched: Vec<String> = planned.iter().filter_map(|o| o.card().map(str::to_string)).collect();
    let applied = apply::run(&mut db, &b, planned, None, &by)?;
    let mut cards = Map::new();
    for cid in touched {
        if let Ok(v) = b.view(&db, &cid) {
            cards.insert(cid, Value::Object(v));
        }
    }
    let seq: i64 = db.conn.query_row("SELECT coalesce(max(seq), 0) FROM events", [], |r| r.get(0)).map_err(sql_err)?;
    Ok((200, json!({"applied": applied, "seq": seq, "cards": cards})))
}
