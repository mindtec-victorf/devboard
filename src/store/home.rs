use crate::error::{BoardError, Result};
use crate::model::paths::{is_within, resolve_path};
use crate::model::py::py_repr;
use crate::special::AnyBoard;
use crate::store::board::Board;
use crate::store::db::{sql_err, Db};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};


/// Returns (id, kind) for every regular board in the database and every rollout ledger, sorted by id; an absent database has no boards.
pub fn list_boards(db: Option<&Db>) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    if let Some(db) = db {
        let mut st = db.conn.prepare_cached("SELECT id FROM boards").map_err(sql_err)?;
        for id in st.query_map([], |r| r.get::<_, String>(0)).map_err(sql_err)?.flatten() {
            out.push((id, "board".to_string()));
        }
        for (id, _) in crate::special::rollout::sources(&db.home) {
            out.push((id, "rollout".to_string()));
        }
    }
    out.sort();
    Ok(out)
}

/// Returns the ids of archived boards: replays the archive log, the last record of each board winning, and skips unreadable records.
pub fn archived(db: Option<&Db>) -> Result<HashSet<String>> {
    let mut state: HashMap<String, bool> = HashMap::new();
    if let Some(db) = db {
        let mut st = db.conn.prepare_cached("SELECT line FROM archive_log ORDER BY seq").map_err(sql_err)?;
        for line in st.query_map([], |r| r.get::<_, String>(0)).map_err(sql_err)?.flatten() {
            if let Ok(Value::Object(rec)) = serde_json::from_str::<Value>(&line) {
                if let (Some(b), Some(a)) = (rec.get("board").and_then(Value::as_str), rec.get("archived").and_then(Value::as_bool)) {
                    state.insert(b.to_string(), a);
                }
            }
        }
    }
    Ok(state.into_iter().filter(|(_, a)| *a).map(|(b, _)| b).collect())
}

/// Returns the board whose repos contain `cwd` (the folder itself or any folder under it, compared by whole path components): the deepest repo wins, ties go to the first id in sorted order, archived boards and boards that fail to load are skipped; None when no board matches.
pub fn resolve(db: Option<&Db>, cwd: &Path) -> Result<Option<String>> {
    let Some(d) = db else { return Ok(None) };
    let here = resolve_path(&cwd.to_string_lossy(), cwd);
    let hidden = archived(db)?;
    let mut best: Option<String> = None;
    let mut depth: i64 = -1;
    for (bid, kind) in list_boards(db)? {
        if kind != "board" || hidden.contains(&bid) {
            continue;
        }
        let Ok(b) = Board::open(&d.conn, &d.home, &bid) else { continue };
        for r in b.meta.get("repos").and_then(Value::as_array).cloned().unwrap_or_default() {
            let Some(r) = r.as_str() else { continue };
            let rp = PathBuf::from(r);
            let parts = rp.components().count() as i64;
            if is_within(&here, &rp) && parts > depth {
                best = Some(bid.clone());
                depth = parts;
            }
        }
    }
    Ok(best)
}

/// Opens the board named by `board`, else the board resolved from `cwd`; fails with `no board for <cwd>; pass --board (boards: <ids>)` (or `none yet (devboard.py init)`) when nothing resolves, and like `special::open` for unknown ids.
pub fn pick(db: Option<&Db>, board: Option<&str>, cwd: &Path) -> Result<AnyBoard> {
    let bid = match board.filter(|b| !b.is_empty()) {
        Some(b) => b.to_string(),
        None => match resolve(db, cwd)? {
            Some(b) => b,
            None => {
                let ids: Vec<String> = list_boards(db)?.into_iter().map(|(b, _)| b).collect();
                let names = if ids.is_empty() { "none yet (devboard.py init)".to_string() } else { ids.join(", ") };
                return Err(BoardError::Usage(format!("no board for {}; pass --board (boards: {names})", cwd.display())));
            }
        },
    };
    match db {
        Some(d) => crate::special::open(d, &bid),
        None => {
            if bid == crate::store::board::USER_BOARD {
                return Err(BoardError::NotFound("no boards yet".into()));
            }
            crate::model::ids::check_id("board", &bid)?;
            Err(BoardError::NotFound(format!("board {} not found (devboard.py boards lists them)", py_repr(&bid))))
        }
    }
}

/// Opens any board by id (regular, `user` or rollout); fails like `special::open`.
pub fn open_any(db: &Db, bid: &str) -> Result<AnyBoard> {
    crate::special::open(db, bid)
}
