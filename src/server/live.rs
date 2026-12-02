use crate::error::Result;
use crate::store::db::{sql_err, Db};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

type Stamps = HashMap<(String, String), (i64, i64)>;

pub struct Watch {
    pub since: i64,
    stamps: Stamps,
    primed: bool,
}

pub struct Changes {
    pub reset: bool,
    pub events: Vec<Value>,
    pub md: Vec<(String, String)>,
}

impl Watch {
    /// Starts watching after event `since`; None starts at the newest event, so only later changes are reported.
    pub fn new(db: &Db, since: Option<i64>) -> Result<Watch> {
        let since = match since {
            Some(s) => s,
            None => max_seq(db)?,
        };
        Ok(Watch { since, stamps: HashMap::new(), primed: false })
    }

    /// Returns what changed since the last call: `reset` when `since` is past the newest event (a replaced database; watching then goes on from the newest event), the events after `since` as {seq, board, card, kind} (at most 500 per call), and the cards whose `cards/<id>.md` size or modification time changed. The first call only records the `.md` stamps.
    pub fn poll(&mut self, db: &Db) -> Result<Changes> {
        let max = max_seq(db)?;
        let reset = self.since > max;
        if reset {
            self.since = max;
        }
        let mut st = db.conn.prepare_cached("SELECT seq, board, card, kind FROM events WHERE seq > ?1 ORDER BY seq LIMIT 500").map_err(sql_err)?;
        let events: Vec<Value> = st
            .query_map([self.since], |r| Ok(json!({"seq": r.get::<_, i64>(0)?, "board": r.get::<_, String>(1)?, "card": r.get::<_, String>(2)?, "kind": r.get::<_, Option<String>>(3)?})))
            .map_err(sql_err)?
            .flatten()
            .collect();
        if let Some(last) = events.last().and_then(|e| e["seq"].as_i64()) {
            self.since = last;
        }
        let now = md_stamps(db)?;
        let md = if self.primed { now.iter().filter(|(k, v)| self.stamps.get(*k) != Some(*v)).map(|(k, _)| k.clone()).collect() } else { Vec::new() };
        self.stamps = now;
        self.primed = true;
        Ok(Changes { reset, events, md })
    }
}

/// Returns the highest event number, 0 for an empty history.
pub fn max_seq(db: &Db) -> Result<i64> {
    db.conn.query_row("SELECT coalesce(max(seq), 0) FROM events", [], |r| r.get(0)).map_err(sql_err)
}

/// Returns (modification time in ns, size) of every `<board>/cards/*.md` of the boards in the database.
fn md_stamps(db: &Db) -> Result<Stamps> {
    let mut out = HashMap::new();
    for (bid, _) in crate::store::home::list_boards(Some(db))? {
        let dir = db.home.join(&bid).join("cards");
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("md") {
                continue;
            }
            if let (Some(stem), Some(st)) = (p.file_stem().and_then(|s| s.to_str()), stamp(&p)) {
                out.insert((bid.clone(), stem.to_string()), st);
            }
        }
    }
    Ok(out)
}

/// Returns (modification time in ns, size) of a file.
fn stamp(p: &Path) -> Option<(i64, i64)> {
    let m = std::fs::metadata(p).ok()?;
    let ns = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as i64;
    Some((ns, m.len() as i64))
}

/// Formats changes as Server-Sent Events: `reset` first when set, then `ev` (id = seq) per event and `md_changed` per card text.
pub fn sse_text(c: &Changes) -> String {
    let mut s = String::new();
    if c.reset {
        s.push_str("event: reset\ndata: {}\n\n");
    }
    for e in &c.events {
        s.push_str(&format!("event: ev\nid: {}\ndata: {}\n\n", e["seq"], e));
    }
    for (b, card) in &c.md {
        s.push_str(&format!("event: md_changed\ndata: {}\n\n", json!({"board": b, "card": card})));
    }
    s
}
