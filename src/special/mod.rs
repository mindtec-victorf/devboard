pub mod rollout;
pub mod userboard;

use crate::error::{BoardError, Result};
use crate::model::ids::check_id;
use crate::model::py::py_repr;
use crate::model::pyjson::dumps;
use crate::store::board::{Board, ROLLOUT_PREFIX, USER_BOARD};
use crate::store::db::{sql_err, Db};
use crate::store::read::py_head;
use rollout::RolloutBoard;
use serde_json::{json, Map, Value};

pub const MISSING: &str = "source card not found (devboard.py unlink-card removes the link)";

pub enum AnyBoard {
    Board(Board),
    User,
    Rollout(RolloutBoard),
}

/// Opens any board by id: `rollout-…` ids are rollout ledgers, `user` is the automatic board of what is for the person, anything else is a regular board (with its linked cards).
pub fn open(db: &Db, bid: &str) -> Result<AnyBoard> {
    if bid.starts_with(ROLLOUT_PREFIX) {
        check_id("board", bid)?;
        return Ok(AnyBoard::Rollout(RolloutBoard::open(&db.home, bid)?));
    }
    if bid == USER_BOARD {
        return Ok(AnyBoard::User);
    }
    Ok(AnyBoard::Board(Board::open(&db.conn, &db.home, bid)?))
}

/// Returns the linked refs of a regular board (`<board>:<card>`, in order).
pub fn links(b: &Board) -> Vec<String> {
    b.meta.get("links").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// Returns a source card view as shown on a delivery board: id `<board>:<card>`, source_board, source_id, source_title and a null rank; messages and files (objects without a column) are returned unchanged.
pub fn link_view(src: &Board, mut c: Map<String, Value>) -> Map<String, Value> {
    if !c.contains_key("column") {
        return c;
    }
    let id = c.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    c.insert("id".into(), json!(format!("{}:{id}", src.id)));
    c.insert("source_board".into(), json!(src.id));
    c.insert("source_id".into(), json!(id));
    c.insert("source_title".into(), src.meta.get("title").cloned().unwrap_or(json!(src.id)));
    c.insert("rank".into(), Value::Null);
    c
}

/// Returns the placeholder shown for a link whose source card is gone: a blocked card telling to unlink it.
fn missing(r: &str) -> Map<String, Value> {
    let (bid, card) = r.split_once(':').unwrap_or((r, ""));
    json!({"id": r, "title": r, "status": "blocked", "column": "blocked", "progress": null, "blocked": MISSING,
           "source_board": bid, "source_id": card, "source_title": bid, "missing": true, "etag": "",
           "messages_open": 0, "requests_open": 0, "files_count": 0})
    .as_object()
    .cloned()
    .unwrap_or_default()
}

/// Returns where a card id of a regular board lives: None for its own cards, or the source board and card for a `<board>:<card>` id listed in its links; an id with `:` that is not linked fails with `card <repr> is not linked on board <repr>`.
pub fn route(db: &Db, b: &Board, cid: &str) -> Result<Option<(Board, String)>> {
    let refs = links(b);
    if refs.is_empty() {
        return Ok(None);
    }
    let Some((bid, card)) = cid.split_once(':') else { return Ok(None) };
    if !refs.iter().any(|r| r == cid) {
        return Err(BoardError::NotFound(format!("card {} is not linked on board {}", py_repr(cid), py_repr(&b.id))));
    }
    Ok(Some((Board::open(&db.conn, &db.home, bid)?, card.to_string())))
}

/// Returns whether a linked ref still points to an existing card.
fn live(db: &Db, r: &str) -> bool {
    let Some((bid, card)) = r.split_once(':') else { return false };
    Board::open(&db.conn, &db.home, bid).and_then(|s| s.read_card(&db.conn, card)).is_ok()
}

/// Rewrites a board's links with `f` (the key is removed when the list ends empty).
fn edit_links(db: &mut Db, bid: &str, f: impl FnOnce(Vec<String>) -> Result<Vec<String>>) -> Result<usize> {
    let b = Board::open(&db.conn, &db.home, bid)?;
    let new = f(links(&b))?;
    let mut meta = b.meta.clone();
    if new.is_empty() {
        meta.remove("links");
    } else {
        meta.insert("links".into(), json!(new));
    }
    let text = dumps(&Value::Object(meta), Some(2), false) + "\n";
    db.write(|ctx| {
        ctx.tx.execute("UPDATE boards SET meta_json = ?1 WHERE id = ?2", rusqlite::params![text, bid]).map_err(sql_err)?;
        Ok(())
    })?;
    Ok(new.len())
}

/// Returns a link ref in its stored form `<board>:<card>` from `board/card` or `board:card`, both parts checked; fails with `link <repr> must look like <board>/<card>`.
pub fn parse_ref(r: &str) -> Result<String> {
    let norm = r.replace('/', ":");
    let Some((bid, card)) = norm.split_once(':') else {
        return Err(BoardError::Usage(format!("link {} must look like <board>/<card>", py_repr(r))));
    };
    check_id("board", bid)?;
    check_id("card", card)?;
    Ok(format!("{bid}:{card}"))
}

/// Links a card of another regular board onto `bid` (linking twice is a no-op) and returns the number of links; refuses the board itself, `user` and rollouts (`cannot link <repr>: link a card of another regular board`) and missing cards.
pub fn link(db: &mut Db, bid: &str, r: &str) -> Result<usize> {
    let r = parse_ref(r)?;
    let (src, card) = r.split_once(':').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or_default();
    if src == bid || src == USER_BOARD || src.starts_with(ROLLOUT_PREFIX) {
        return Err(BoardError::Usage(format!("cannot link {}: link a card of another regular board", py_repr(&r))));
    }
    Board::open(&db.conn, &db.home, &src)?.read_card(&db.conn, &card)?;
    edit_links(db, bid, |mut refs| {
        if !refs.contains(&r) {
            refs.push(r.clone());
        }
        Ok(refs)
    })
}

/// Removes a link and returns the number left; fails with `<repr> is not linked on board <repr>`.
pub fn unlink(db: &mut Db, bid: &str, r: &str) -> Result<usize> {
    let r = parse_ref(r)?;
    edit_links(db, bid, |refs| {
        if !refs.contains(&r) {
            return Err(BoardError::NotFound(format!("{} is not linked on board {}", py_repr(&r), py_repr(bid))));
        }
        Ok(refs.into_iter().filter(|x| *x != r).collect())
    })
}

impl AnyBoard {
    /// Returns the board id.
    pub fn id(&self) -> String {
        match self {
            AnyBoard::Board(b) => b.id.clone(),
            AnyBoard::User => USER_BOARD.into(),
            AnyBoard::Rollout(r) => r.id.clone(),
        }
    }

    /// Returns the board metadata.
    pub fn meta(&self) -> Map<String, Value> {
        match self {
            AnyBoard::Board(b) => b.meta.clone(),
            AnyBoard::User => userboard::meta(),
            AnyBoard::Rollout(r) => r.meta.clone(),
        }
    }

    /// Returns the kind: `board`, `user` or `rollout`.
    pub fn kind(&self) -> &'static str {
        match self {
            AnyBoard::Board(_) => "board",
            AnyBoard::User => "user",
            AnyBoard::Rollout(_) => "rollout",
        }
    }

    /// Returns whether writes are refused (the user and rollout boards).
    pub fn readonly(&self) -> bool {
        !matches!(self, AnyBoard::Board(_))
    }

    /// Returns the regular board to write on; fails with the read-only message of the user or rollout board.
    pub fn writable(&self) -> Result<&Board> {
        match self {
            AnyBoard::Board(b) => Ok(b),
            AnyBoard::User => Err(BoardError::ReadOnly(userboard::READ_ONLY.into())),
            AnyBoard::Rollout(_) => Err(BoardError::ReadOnly(rollout::READ_ONLY.into())),
        }
    }

    /// Returns (board, card id, linked) to write a card on: the source board for a linked card, else this board; fails for read-only boards.
    pub fn target(&self, db: &Db, cid: &str) -> Result<(Board, String, bool)> {
        let b = self.writable()?;
        Ok(match route(db, b, cid)? {
            Some((src, card)) => (src, card, true),
            None => (b.clone(), cid.to_string(), false),
        })
    }

    /// Returns every card view like `cards`, skipping the etag of own cards when `with_etag` is false (text output never shows it).
    pub fn cards_with(&self, db: &Db, with_etag: bool) -> Result<Vec<Map<String, Value>>> {
        match self {
            AnyBoard::Board(b) if !with_etag && links(b).is_empty() => b.cards_with(&db.conn, false),
            _ => self.cards(db),
        }
    }

    /// Returns every card view: own cards then linked cards (a gone source shows as a blocked placeholder) for a regular board; the person's cards for `user`; the units for a rollout.
    pub fn cards(&self, db: &Db) -> Result<Vec<Map<String, Value>>> {
        match self {
            AnyBoard::Board(b) => {
                let mut out = b.cards(&db.conn)?;
                for r in links(b) {
                    match route(db, b, &r)? {
                        Some((src, card)) if live(db, &r) => out.push(link_view(&src, src.view(&db.conn, &card)?)),
                        _ => out.push(missing(&r)),
                    }
                }
                Ok(out)
            }
            AnyBoard::User => userboard::cards(db),
            AnyBoard::Rollout(r) => r.cards(),
        }
    }

    /// Returns the card ids of the board, linked cards included only while their source exists.
    pub fn card_ids(&self, db: &Db) -> Result<Vec<String>> {
        match self {
            AnyBoard::Board(b) => {
                let mut ids = b.card_ids(&db.conn)?;
                ids.extend(links(b).into_iter().filter(|r| live(db, r)));
                Ok(ids)
            }
            AnyBoard::User => Ok(userboard::cards(db)?.into_iter().filter_map(|c| c.get("id").and_then(Value::as_str).map(str::to_string)).collect()),
            AnyBoard::Rollout(r) => Ok(r.card_ids()),
        }
    }

    /// Returns one card view (routed to the source for linked and user-board ids).
    pub fn view(&self, db: &Db, cid: &str) -> Result<Map<String, Value>> {
        match self {
            AnyBoard::Board(b) => match route(db, b, cid)? {
                Some((src, card)) => Ok(link_view(&src, src.view(&db.conn, &card)?)),
                None => b.view(&db.conn, cid),
            },
            AnyBoard::User => {
                let (src, card) = userboard::split(db, cid)?;
                Ok(userboard::wrap(&src, src.view(&db.conn, &card)?))
            }
            AnyBoard::Rollout(r) => r.card(cid),
        }
    }

    /// Returns a card's detail (view plus md, events, messages, files), routed like `view`.
    pub fn detail(&self, db: &Db, cid: &str, events: i64) -> Result<Map<String, Value>> {
        match self {
            AnyBoard::Board(b) => match route(db, b, cid)? {
                Some((src, card)) => Ok(link_view(&src, src.detail(&db.conn, &card, events)?)),
                None => b.detail(&db.conn, cid, events),
            },
            AnyBoard::User => {
                let (src, card) = userboard::split(db, cid)?;
                Ok(userboard::wrap(&src, src.detail(&db.conn, &card, events)?))
            }
            AnyBoard::Rollout(r) => r.detail(cid),
        }
    }

    /// Returns the board timeline newest first, linked cards included with `<board>:<card>` ids, cut like `[:limit]` (0 = all).
    pub fn history(&self, db: &Db, limit: i64) -> Result<Vec<Map<String, Value>>> {
        match self {
            AnyBoard::Board(b) => {
                if links(b).is_empty() {
                    return b.history(&db.conn, limit);
                }
                let mut evs: Vec<(f64, String, i64, Map<String, Value>)> = b
                    .history(&db.conn, 0)?
                    .into_iter()
                    .map(|e| (ts_of(&e), e["card"].as_str().unwrap_or("").to_string(), e["seq"].as_i64().unwrap_or(0), e))
                    .collect();
                for r in links(b).into_iter().filter(|r| live(db, r)) {
                    let Some((src, card)) = route(db, b, &r)? else { continue };
                    for (i, mut ev) in src.events(&db.conn, &card)?.into_iter().enumerate() {
                        ev.insert("card".into(), json!(r));
                        ev.insert("seq".into(), json!(i));
                        evs.push((ts_of(&ev), r.clone(), i as i64, ev));
                    }
                }
                evs.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| b.2.cmp(&a.2)));
                Ok(py_head(evs.into_iter().map(|e| e.3).collect(), limit))
            }
            AnyBoard::User => userboard::history(db, limit),
            AnyBoard::Rollout(r) => Ok(r.history(limit)),
        }
    }

    /// Returns the blocked and waiting cards (and cards in the blocked column).
    pub fn pending(&self, db: &Db) -> Result<Vec<Map<String, Value>>> {
        match self {
            AnyBoard::Rollout(r) => r.pending(),
            _ => Ok(self
                .cards(db)?
                .into_iter()
                .filter(|c| {
                    crate::model::py::truthy(c.get("blocked"))
                        || crate::model::py::truthy(c.get("waiting"))
                        || c.get("column").and_then(Value::as_str) == Some("blocked")
                })
                .collect()),
        }
    }

    /// Returns the open messages addressed to `to` (`agent` or `user`), linked cards included; the user board has requests only, rollouts have none.
    pub fn inbox(&self, db: &Db, to: &str) -> Result<Vec<Map<String, Value>>> {
        match self {
            AnyBoard::Board(b) => {
                let mut msgs = b.inbox(&db.conn, to)?;
                if !links(b).is_empty() {
                    for r in links(b).into_iter().filter(|r| live(db, r)) {
                        let Some((src, card)) = route(db, b, &r)? else { continue };
                        for mut m in src.inbox(&db.conn, to)?.into_iter().filter(|m| m.get("card").and_then(Value::as_str) == Some(card.as_str())) {
                            m.insert("card".into(), json!(r));
                            msgs.push(m);
                        }
                    }
                    msgs.sort_by(|a, b| {
                        ts_of(a).total_cmp(&ts_of(b)).then_with(|| a["card"].as_str().cmp(&b["card"].as_str())).then_with(|| a["n"].as_i64().cmp(&b["n"].as_i64()))
                    });
                }
                Ok(msgs)
            }
            AnyBoard::User => if to == "user" { userboard::requests(db) } else { Ok(vec![]) },
            AnyBoard::Rollout(_) => Ok(vec![]),
        }
    }

    /// Returns the active claims, linked cards included with `<board>:<card>` ids; none on the user and rollout boards.
    pub fn claims(&self, db: &Db) -> Result<Vec<Map<String, Value>>> {
        match self {
            AnyBoard::Board(b) => {
                let mut out = b.claims(&db.conn)?;
                for r in links(b).into_iter().filter(|r| live(db, r)) {
                    let Some((src, card)) = route(db, b, &r)? else { continue };
                    for mut c in src.claims(&db.conn)?.into_iter().filter(|c| c.get("card").and_then(Value::as_str) == Some(card.as_str())) {
                        c.insert("card".into(), json!(r));
                        out.push(c);
                    }
                }
                Ok(out)
            }
            _ => Ok(vec![]),
        }
    }

    /// Returns a card's attachments, routed like `view`; rollouts have none.
    pub fn files(&self, db: &Db, cid: &str) -> Result<Vec<Map<String, Value>>> {
        match self {
            AnyBoard::Board(b) => match route(db, b, cid)? {
                Some((src, card)) => src.files(&db.conn, &card),
                None => b.files(&db.conn, cid),
            },
            AnyBoard::User => {
                let (src, card) = userboard::split(db, cid)?;
                src.files(&db.conn, &card)
            }
            AnyBoard::Rollout(_) => Ok(vec![]),
        }
    }

    /// Returns where an attachment's bytes live, routed like `view`; rollouts fail with `rollout boards have no attachments`.
    pub fn file_path(&self, db: &Db, cid: &str, name: &str) -> Result<std::path::PathBuf> {
        match self {
            AnyBoard::Board(b) => match route(db, b, cid)? {
                Some((src, card)) => src.file_path(&db.conn, &card, name),
                None => b.file_path(&db.conn, cid, name),
            },
            AnyBoard::User => {
                let (src, card) = userboard::split(db, cid)?;
                src.file_path(&db.conn, &card, name)
            }
            AnyBoard::Rollout(_) => Err(BoardError::NotFound("rollout boards have no attachments".into())),
        }
    }

    /// Returns the board's change token; for a board with links it also follows the source boards (`-` for a gone source).
    pub fn rev(&self, db: &Db) -> Result<String> {
        match self {
            AnyBoard::Board(b) => {
                let own = b.rev(&db.conn)?;
                let refs = links(b);
                if refs.is_empty() {
                    return Ok(own);
                }
                use sha1::{Digest, Sha1};
                let mut parts = vec![own];
                let mut seen: Vec<String> = Vec::new();
                for r in refs {
                    let bid = r.split(':').next().unwrap_or("").to_string();
                    if seen.contains(&bid) {
                        continue;
                    }
                    seen.push(bid.clone());
                    parts.push(Board::open(&db.conn, &db.home, &bid).and_then(|s| s.rev(&db.conn)).unwrap_or_else(|_| "-".into()));
                }
                Ok(Sha1::digest(parts.join(";")).iter().map(|b| format!("{b:02x}")).collect::<String>()[..12].to_string())
            }
            AnyBoard::User => userboard::rev(db),
            AnyBoard::Rollout(r) => r.rev(),
        }
    }

    /// Returns the board's problems; a regular board also reports links whose source card is gone; the user and rollout boards report none.
    pub fn validate(&self, db: &Db) -> Result<Vec<String>> {
        match self {
            AnyBoard::Board(b) => {
                let mut probs = b.validate(db)?;
                probs.extend(links(b).into_iter().filter(|r| !live(db, r)).map(|r| format!("board.json: link {r} points to a missing card")));
                Ok(probs)
            }
            _ => Ok(vec![]),
        }
    }

    /// Returns cards changed outside devboard (own cards only); none for the user and rollout boards.
    pub fn audit(&self, db: &Db) -> Result<std::collections::BTreeMap<String, Vec<String>>> {
        match self {
            AnyBoard::Board(b) => b.audit(&db.conn),
            _ => Ok(Default::default()),
        }
    }
}

/// Returns the epoch time of an event or message (`ts`), 0 when missing or unreadable.
fn ts_of(e: &Map<String, Value>) -> f64 {
    e.get("ts").and_then(Value::as_str).and_then(crate::model::time::parse_ts).unwrap_or(0.0)
}
