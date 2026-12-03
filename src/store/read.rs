use crate::error::Result;
use crate::model::derive;
use crate::model::ids::is_agent_name;
use crate::model::time::{now_ts, parse_ts};
use crate::store::board::{etag_of, Board};
use crate::store::db::sql_err;
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// Sorts card ids like devboard 0.7: numeric ids by value first, then the others alphabetically.
pub fn sort_ids(ids: &mut [String]) {
    ids.sort_by_cached_key(|s| {
        if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) {
            (0u8, s.parse::<u128>().unwrap_or(u128::MAX), String::new())
        } else {
            (1u8, 0, s.clone())
        }
    });
}

/// Replays a card's events into its messages: each `message` event opens message n (`to` defaults to `agent`, `prev_assignee` kept when present, `replies` empty); each `reply` to it adds {ts, by, text} to `replies` in order. A reply marked `reopen` leaves the message open for the agents (`to` becomes `agent`); any other reply closes an open message, and the first reply that closes it is its `reply`.
pub fn messages_of(evs: &[Map<String, Value>]) -> Vec<Map<String, Value>> {
    let mut out: Vec<(i64, Map<String, Value>)> = Vec::new();
    for ev in evs {
        match ev.get("kind").and_then(Value::as_str) {
            Some("message") => {
                let Some(n) = ev.get("n").and_then(Value::as_i64) else { continue };
                let mut m = Map::new();
                m.insert("n".into(), json!(n));
                m.insert("ts".into(), ev.get("ts").cloned().unwrap_or(Value::Null));
                m.insert("by".into(), ev.get("by").cloned().unwrap_or(Value::Null));
                m.insert("text".into(), ev.get("note").cloned().unwrap_or(json!("")));
                m.insert("to".into(), ev.get("to").cloned().unwrap_or(json!("agent")));
                m.insert("open".into(), json!(true));
                m.insert("reply".into(), Value::Null);
                m.insert("replies".into(), json!([]));
                if let Some(p) = ev.get("prev_assignee") {
                    m.insert("prev_assignee".into(), p.clone());
                }
                match out.iter_mut().find(|(k, _)| *k == n) {
                    Some(slot) => slot.1 = m,
                    None => out.push((n, m)),
                }
            }
            Some("reply") => {
                let Some(n) = ev.get("reply_to").and_then(Value::as_i64) else { continue };
                if let Some((_, m)) = out.iter_mut().find(|(k, _)| *k == n) {
                    let r = json!({"ts": ev.get("ts").cloned().unwrap_or(Value::Null), "by": ev.get("by").cloned().unwrap_or(Value::Null), "text": ev.get("note").cloned().unwrap_or(json!(""))});
                    if ev.get("reopen") == Some(&json!(true)) {
                        m.insert("open".into(), json!(true));
                        m.insert("to".into(), json!("agent"));
                    } else if m.get("open") == Some(&json!(true)) {
                        m.insert("open".into(), json!(false));
                        if m.get("reply").is_none_or(Value::is_null) {
                            m.insert("reply".into(), r.clone());
                        }
                    }
                    if let Some(Value::Array(list)) = m.get_mut("replies") {
                        list.push(r);
                    }
                }
            }
            _ => {}
        }
    }
    out.into_iter().map(|(_, m)| m).collect()
}

/// Returns who gets a card back once the person answers a request: the agent assignee it had before (`prev_assignee`, unless that was `user`), else `agent:<asker>` when the asker is a real agent name, else `agent`.
pub fn hand_back(msg: &Map<String, Value>) -> String {
    if let Some(p) = msg.get("prev_assignee").and_then(Value::as_str).filter(|p| !p.is_empty() && *p != "user") {
        return p.to_string();
    }
    match msg.get("by").and_then(Value::as_str) {
        Some(a) if a != "agent" && a != "human" && is_agent_name(a) => format!("agent:{a}"),
        _ => "agent".into(),
    }
}

/// Replays a card's events into its current attachments (the last `attach` of a name wins; `detach` removes it), each as {name, size, sha1, mode, path, ts, by}.
pub fn files_of(evs: &[Map<String, Value>]) -> Vec<Map<String, Value>> {
    let mut out: Vec<(String, Map<String, Value>)> = Vec::new();
    for ev in evs {
        let name = ev.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        match ev.get("kind").and_then(Value::as_str) {
            Some("attach") => {
                let mut rec = Map::new();
                for k in ["name", "size", "sha1", "mode", "path", "ts", "by"] {
                    rec.insert(k.into(), ev.get(k).cloned().unwrap_or(Value::Null));
                }
                match out.iter_mut().find(|(n, _)| *n == name) {
                    Some(slot) => slot.1 = rec,
                    None => out.push((name, rec)),
                }
            }
            Some("detach") => out.retain(|(n, _)| *n != name),
            _ => {}
        }
    }
    out.into_iter().map(|(_, r)| r).collect()
}

/// Replays a card's events into its active claim {agent, since, until, note, and session when the claim came from an agent session}: a claim by the same agent before expiry keeps `since`, a release clears it, and a claim whose `until_ts` has passed counts as none.
pub fn claim_of(evs: &[Map<String, Value>]) -> Option<Map<String, Value>> {
    let mut cur: Option<(Map<String, Value>, f64)> = None;
    for ev in evs {
        match ev.get("kind").and_then(Value::as_str) {
            Some("claim") => {
                let agent = ev.get("agent").cloned().unwrap_or(Value::Null);
                let ev_ts = ev.get("ts").and_then(Value::as_str).and_then(parse_ts).unwrap_or(0.0);
                let since = match &cur {
                    Some((c, u)) if c.get("agent") == Some(&agent) && *u > ev_ts => c["since"].clone(),
                    _ => ev.get("ts").cloned().unwrap_or(Value::Null),
                };
                let mut c = Map::new();
                c.insert("agent".into(), agent);
                c.insert("since".into(), since);
                c.insert("until".into(), ev.get("until").cloned().unwrap_or(Value::Null));
                c.insert("note".into(), ev.get("note").cloned().unwrap_or(Value::Null));
                if let Some(s) = ev.get("session") {
                    c.insert("session".into(), s.clone());
                }
                cur = Some((c, ev.get("until_ts").and_then(Value::as_f64).unwrap_or(0.0)));
            }
            Some("release") => cur = None,
            _ => {}
        }
    }
    cur.filter(|(_, u)| *u > now_ts()).map(|(c, _)| c)
}

pub struct Projections {
    pub messages_open: HashMap<String, i64>,
    pub requests_open: HashMap<String, i64>,
    pub files_count: HashMap<String, i64>,
    pub claims: HashMap<String, Map<String, Value>>,
}

impl Board {
    /// Returns the board's card ids in display order (numeric ids by value, then the others alphabetically).
    pub fn card_ids(&self, conn: &Connection) -> Result<Vec<String>> {
        let mut st = conn.prepare_cached("SELECT id FROM cards WHERE board = ?1").map_err(sql_err)?;
        let mut ids: Vec<String> = st.query_map([&self.id], |r| r.get(0)).map_err(sql_err)?.filter_map(|r| r.ok()).collect();
        sort_ids(&mut ids);
        Ok(ids)
    }

    /// Returns a card's events in history order, each as the JSON object devboard 0.7 wrote (ts, by, kind, then the other keys).
    pub fn events(&self, conn: &Connection, cid: &str) -> Result<Vec<Map<String, Value>>> {
        let mut st = conn.prepare_cached("SELECT line FROM events WHERE board = ?1 AND card = ?2 ORDER BY seq").map_err(sql_err)?;
        let lines: Vec<String> = st.query_map(params![self.id, cid], |r| r.get(0)).map_err(sql_err)?.filter_map(|r| r.ok()).collect();
        Ok(lines.iter().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter_map(|v| v.as_object().cloned()).collect())
    }

    /// Returns the per-card counters of the board read from the projections: open messages to the agent, open requests to the user, attachments, and active (unexpired) claims.
    pub fn projections(&self, conn: &Connection) -> Result<Projections> {
        let mut p = Projections {
            messages_open: HashMap::new(),
            requests_open: HashMap::new(),
            files_count: HashMap::new(),
            claims: HashMap::new(),
        };
        let mut st = conn
            .prepare_cached("SELECT card, to_, count(*) FROM messages WHERE board = ?1 AND open = 1 GROUP BY card, to_")
            .map_err(sql_err)?;
        let rows = st.query_map([&self.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))).map_err(sql_err)?;
        for (card, to, n) in rows.flatten() {
            if to == "user" {
                p.requests_open.insert(card, n);
            } else if to == "agent" {
                p.messages_open.insert(card, n);
            }
        }
        let mut st = conn.prepare_cached("SELECT card, count(*) FROM files WHERE board = ?1 GROUP BY card").map_err(sql_err)?;
        for (card, n) in st.query_map([&self.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).map_err(sql_err)?.flatten() {
            p.files_count.insert(card, n);
        }
        let mut st = conn
            .prepare_cached("SELECT card, agent, since, until, note FROM claims WHERE board = ?1 AND until_ts > ?2")
            .map_err(sql_err)?;
        let rows = st
            .query_map(params![self.id, now_ts()], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, Option<String>>(4)?))
            })
            .map_err(sql_err)?;
        for (card, agent, since, until, note) in rows.flatten() {
            p.claims.insert(card, json!({"agent": agent, "since": since, "until": until, "note": note}).as_object().cloned().unwrap());
        }
        Ok(p)
    }

    /// Builds a card view: the stored fields followed by progress (derived), progress_source, checklist ([total, done] or null), column, etag, messages_open, requests_open, files_count and claimed_by.
    pub fn build_view(&self, card: Map<String, Value>, md: &str, etag: String, p: &Projections) -> Map<String, Value> {
        let cid = card.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let items = derive::checklist(md);
        let done = items.iter().filter(|i| i.1).count();
        let prog = if items.is_empty() {
            card.get("progress").and_then(Value::as_i64)
        } else {
            Some(derive::round_half_even(done as f64 * 100.0 / items.len() as f64))
        };
        let column = derive::column(&card, prog);
        let mut v = card;
        v.insert("progress".into(), json!(prog));
        v.insert("progress_source".into(), json!(if items.is_empty() { "manual" } else { "checklist" }));
        v.insert("checklist".into(), if items.is_empty() { Value::Null } else { json!([items.len(), done]) });
        v.insert("column".into(), json!(column));
        v.insert("etag".into(), json!(etag));
        v.insert("messages_open".into(), json!(p.messages_open.get(&cid).copied().unwrap_or(0)));
        v.insert("requests_open".into(), json!(p.requests_open.get(&cid).copied().unwrap_or(0)));
        v.insert("files_count".into(), json!(p.files_count.get(&cid).copied().unwrap_or(0)));
        v.insert("claimed_by".into(), p.claims.get(&cid).cloned().map(Value::Object).unwrap_or(Value::Null));
        v
    }

    /// Returns the view of one card (see `build_view`).
    pub fn view(&self, conn: &Connection, cid: &str) -> Result<Map<String, Value>> {
        let (card, md, etag) = self.read_card(conn, cid)?;
        let p = self.projections(conn)?;
        Ok(self.build_view(card, &md, etag, &p))
    }

    /// Returns the views of every card in display order, reading each card row once, the projections once, and each card text from the cache when its file has not changed (see `file_stamp`).
    pub fn cards(&self, conn: &Connection) -> Result<Vec<Map<String, Value>>> {
        self.cards_with(conn, true)
    }

    /// Returns the card views like `cards`, with an empty etag when `with_etag` is false (for text output, which never shows it).
    pub fn cards_with(&self, conn: &Connection, with_etag: bool) -> Result<Vec<Map<String, Value>>> {
        let p = self.projections(conn)?;
        let mut st = conn.prepare_cached("SELECT id, json FROM cards WHERE board = ?1").map_err(sql_err)?;
        let rows: Vec<(String, String)> =
            st.query_map([&self.id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql_err)?.filter_map(|r| r.ok()).collect();
        let mut by_id: HashMap<String, String> = rows.into_iter().collect();
        let mut ids: Vec<String> = by_id.keys().cloned().collect();
        sort_ids(&mut ids);
        let mut cache: HashMap<String, (i64, i64, Vec<u8>)> = HashMap::new();
        if let Ok(mut st) = conn.prepare_cached("SELECT card, mtime_ns, size, text FROM md_cache WHERE board = ?1") {
            if let Ok(rows) = st.query_map([&self.id], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))) {
                cache.extend(rows.flatten());
            }
        }
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let json = by_id.remove(&id).unwrap_or_default();
            let path = self.md_path(&id);
            let md = match (crate::store::board::file_stamp(&path), cache.remove(&id)) {
                (Some((m, s)), Some((cm, cs, text))) if m == cm && s == cs => text,
                (None, _) if !path.exists() => Vec::new(),
                _ => std::fs::read(&path).unwrap_or_default(),
            };
            let etag = if with_etag { etag_of(json.as_bytes(), &md) } else { String::new() };
            let card = match serde_json::from_str::<Value>(&json) {
                Ok(Value::Object(o)) => o,
                _ => Map::new(),
            };
            out.push(self.build_view(card, &String::from_utf8_lossy(&md), etag, &p));
        }
        Ok(out)
    }

    /// Returns a card view plus `md`, `events` (the last `events` of them; 0 means all, a negative n drops the first |n| like a Python slice), `messages` and `files`.
    pub fn detail(&self, conn: &Connection, cid: &str, events: i64) -> Result<Map<String, Value>> {
        let (card, md, etag) = self.read_card(conn, cid)?;
        let p = self.projections(conn)?;
        let mut v = self.build_view(card, &md, etag, &p);
        let evs = self.events(conn, cid)?;
        let shown: Vec<Value> = py_tail(&evs, events).iter().cloned().map(Value::Object).collect();
        v.insert("md".into(), json!(md));
        v.insert("events".into(), Value::Array(shown));
        v.insert("messages".into(), Value::Array(messages_of(&evs).into_iter().map(Value::Object).collect()));
        v.insert("files".into(), Value::Array(files_of(&evs).into_iter().map(Value::Object).collect()));
        Ok(v)
    }

    /// Returns the board timeline: every event with `card` and `seq` (its index in the card's history) added, sorted newest first by (time, card id as text, seq), limited like a Python slice `[:limit]` (0 means all).
    pub fn history(&self, conn: &Connection, limit: i64) -> Result<Vec<Map<String, Value>>> {
        let mut st = conn.prepare_cached("SELECT card, line FROM events WHERE board = ?1 AND card <> '' ORDER BY seq").map_err(sql_err)?;
        let rows: Vec<(String, String)> =
            st.query_map([&self.id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql_err)?.filter_map(|r| r.ok()).collect();
        let mut seqs: HashMap<String, i64> = HashMap::new();
        let mut evs: Vec<(f64, String, i64, Map<String, Value>)> = Vec::with_capacity(rows.len());
        for (card, line) in rows {
            let Some(mut ev) = serde_json::from_str::<Value>(&line).ok().and_then(|v| v.as_object().cloned()) else { continue };
            let seq = seqs.entry(card.clone()).or_insert(0);
            let t = ev.get("ts").and_then(Value::as_str).and_then(parse_ts).unwrap_or(0.0);
            ev.insert("card".into(), json!(card));
            ev.insert("seq".into(), json!(*seq));
            evs.push((t, card, *seq, ev));
            *seq += 1;
        }
        evs.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| b.2.cmp(&a.2)));
        let all: Vec<Map<String, Value>> = evs.into_iter().map(|e| e.3).collect();
        Ok(py_head(all, limit))
    }

    /// Returns the cards that are blocked or waiting, or sit in the blocked column.
    pub fn pending(&self, conn: &Connection) -> Result<Vec<Map<String, Value>>> {
        Ok(self
            .cards(conn)?
            .into_iter()
            .filter(|c| {
                crate::model::py::truthy(c.get("blocked"))
                    || crate::model::py::truthy(c.get("waiting"))
                    || c.get("column").and_then(Value::as_str) == Some("blocked")
            })
            .collect())
    }

    /// Returns an opaque change token of the board: 12 hex digits of sha1 over its metadata, its newest event number and the name, modification time and size of every card text file, so any write (including a text edit made outside devboard) changes it.
    pub fn rev(&self, conn: &Connection) -> Result<String> {
        use sha1::{Digest, Sha1};
        let mut h = Sha1::new();
        h.update(serde_json::to_string(&self.meta).unwrap_or_default());
        let seq: Option<i64> = conn.query_row("SELECT max(seq) FROM events WHERE board = ?1", [&self.id], |r| r.get(0)).map_err(sql_err)?;
        h.update(format!("{seq:?};"));
        if let Ok(rd) = std::fs::read_dir(self.dir.join("cards")) {
            let mut names: Vec<_> = rd.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).collect();
            names.sort_by_key(|e| e.file_name());
            for e in names {
                if let Ok(m) = e.metadata() {
                    let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
                    h.update(format!("{}:{}:{};", e.file_name().to_string_lossy(), mtime, m.len()));
                }
            }
        }
        Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>()[..12].to_string())
    }
}

/// Returns the last `n` items like the Python slice `items[-n:]` (all items for n = 0; a negative n drops the first |n|).
pub fn py_tail<T: Clone>(items: &[T], n: i64) -> Vec<T> {
    let len = items.len() as i64;
    let start = if n == 0 { 0 } else if n > 0 { (len - n).max(0) } else { (-n).min(len) };
    items[start as usize..].to_vec()
}

/// Returns the first `limit` items like the Python slice `items[:limit]` (all items for limit = 0; a negative limit drops the last |limit|).
pub fn py_head<T>(mut items: Vec<T>, limit: i64) -> Vec<T> {
    let len = items.len() as i64;
    let end = if limit == 0 { len } else if limit > 0 { limit.min(len) } else { (len + limit).max(0) };
    items.truncate(end as usize);
    items
}
