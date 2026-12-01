use crate::cli::commands::py_os_error;
use crate::error::{BoardError, Result};
use crate::model::card::validate_changes;
use crate::model::derive;
use crate::model::ids::check_id;
use crate::model::py::py_value_repr;
use crate::special::AnyBoard;
use crate::store::board::Board;
use crate::store::db::Db;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OpSet {
    Apply07,
    Page,
}

pub enum Op {
    Add { card: String, title: String, fields: Map<String, Value>, md: Option<String> },
    Set { card: String, changes: Map<String, Value>, note: Option<String> },
    Note { card: String, text: String },
    Ask { card: String, text: String },
    Check { card: String, item: i64, done: bool },
    Move { card: String, status: String, rank: Option<Value>, force: bool },
    Message { card: String, text: String },
    Reply { card: String, n: i64, text: String },
    Detach { card: String, name: String },
    Archive { on: bool },
    Background { value: Value },
    UserOrder { cards: Vec<String> },
}

impl Op {
    /// Returns the card id the op writes on, or None for board-level ops.
    pub fn card(&self) -> Option<&str> {
        match self {
            Op::Add { card, .. } | Op::Set { card, .. } | Op::Note { card, .. } | Op::Ask { card, .. } | Op::Check { card, .. } => Some(card),
            Op::Move { card, .. } | Op::Message { card, .. } | Op::Reply { card, .. } | Op::Detach { card, .. } => Some(card),
            Op::Archive { .. } | Op::Background { .. } | Op::UserOrder { .. } => None,
        }
    }
}

/// Returns the trimmed non-empty text under `key`, or the usage error `<kind> needs <key>`.
fn need_text(o: &Map<String, Value>, kind: &str, key: &str) -> Result<String> {
    o.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .ok_or_else(|| BoardError::Usage(format!("{kind} needs {key}")))
}

/// Returns the source board and card id a page op writes on: `<board>:<card>` on the `user` board, a linked id on a regular board, else the board's own card; fails with `card <repr> not found` for an unknown card.
fn locate(db: &Db, board: &AnyBoard, cid: &str) -> Result<(Board, String)> {
    let (tb, tc) = match board {
        AnyBoard::User => crate::special::userboard::split(db, cid)?,
        _ => {
            let (tb, tc, _) = board.target(db, cid)?;
            (tb, tc)
        }
    };
    tb.read_card(&db.conn, &tc).map_err(|_| BoardError::Usage(format!("card {} not found", crate::model::py::py_repr(cid))))?;
    Ok((tb, tc))
}

/// Checks the page-only rules of an op on an existing card: a given `etag` must equal the card's current etag, and a `move` to done of a card an agent holds needs `force`; both fail with a conflict carrying the card view.
fn guard_page(db: &Db, tb: &Board, tc: &str, o: &Map<String, Value>) -> Result<()> {
    if let Some(e) = o.get("etag").and_then(Value::as_str) {
        let (_, _, current) = tb.read_card(&db.conn, tc)?;
        if e != current {
            return Err(BoardError::Conflict("card changed since you read it; reload and retry".into(), Value::Object(tb.view(&db.conn, tc)?)));
        }
    }
    let force = o.get("force").and_then(Value::as_bool).unwrap_or(false);
    let to_done = o.get("op").and_then(Value::as_str) == Some("move") && o.get("status").and_then(Value::as_str) == Some("done");
    if to_done && !force {
        if let Some(c) = crate::store::read::claim_of(&tb.events(&db.conn, tc)?) {
            let agent = c.get("agent").and_then(Value::as_str).unwrap_or("");
            let msg = format!("card {} is claimed by {agent}; send force to deliver it anyway", crate::model::py::py_repr(tc));
            return Err(BoardError::Conflict(msg, Value::Object(tb.view(&db.conn, tc)?)));
        }
    }
    Ok(())
}

/// Validates one page-only op on an existing card: move (status one of the columns, optional numeric rank, optional force), message (text), reply (integer n, text) or detach (name).
fn plan_page_card(kind: &str, cid: String, o: &Map<String, Value>) -> Result<Op> {
    Ok(match kind {
        "move" => {
            let status = o.get("status").and_then(Value::as_str).unwrap_or("").to_string();
            if !derive::COLUMNS.contains(&status.as_str()) {
                return Err(BoardError::Usage(format!("status must be one of {}", derive::COLUMNS.join(", "))));
            }
            let rank = o.get("rank").filter(|r| !r.is_null()).cloned();
            if rank.as_ref().is_some_and(|r| !r.is_number()) {
                return Err(BoardError::Usage("rank must be a number".into()));
            }
            Op::Move { card: cid, status, rank, force: o.get("force").and_then(Value::as_bool).unwrap_or(false) }
        }
        "message" => Op::Message { card: cid, text: need_text(o, kind, "text")? },
        "reply" => {
            let Some(n) = o.get("n").filter(|v| v.is_i64() || v.is_u64()).and_then(Value::as_i64) else {
                return Err(BoardError::Usage("n must be the message number".into()));
            };
            Op::Reply { card: cid, n, text: need_text(o, kind, "text")? }
        }
        _ => Op::Detach { card: cid, name: need_text(o, kind, "name")? },
    })
}

/// Validates a board-level page op: archive, unarchive, or background whose value is {kind: builtin|gradient|upload, id: lowercase letters, digits and '-'}.
fn plan_board_op(kind: &str, o: &Map<String, Value>) -> Result<Op> {
    if kind != "background" {
        return Ok(Op::Archive { on: kind == "archive" });
    }
    let v = o.get("value").cloned().unwrap_or(Value::Null);
    let k = v.get("kind").and_then(Value::as_str).unwrap_or("");
    let id = v.get("id").and_then(Value::as_str).unwrap_or("");
    if !["builtin", "gradient", "upload"].contains(&k) || !crate::model::ids::is_id(id) {
        return Err(BoardError::Usage("background needs value {kind: builtin|gradient|upload, id}".into()));
    }
    Ok(Op::Background { value: json!({"kind": k, "id": id}) })
}

/// Validates one op of a page batch on the `user` board: `move` of a `<board>:<card>` id (etag and claim rules as on any board) or `user_order {cards: [ids]}`; anything else fails with the board's read-only message.
fn plan_user(db: &Db, op: &Value) -> Result<Op> {
    let Some(o) = op.as_object() else { return Err(BoardError::Usage("must be an object".into())) };
    match o.get("op").and_then(Value::as_str) {
        Some("user_order") => {
            let cards = o.get("cards").and_then(Value::as_array).filter(|a| a.iter().all(Value::is_string));
            let Some(cards) = cards else { return Err(BoardError::Usage("user_order needs cards: a list of <board>:<card> ids".into())) };
            Ok(Op::UserOrder { cards: cards.iter().filter_map(|c| c.as_str().map(str::to_string)).collect() })
        }
        Some("move") => {
            let cid = o.get("card").and_then(Value::as_str).unwrap_or("").to_string();
            let (tb, tc) = locate(db, &AnyBoard::User, &cid)?;
            guard_page(db, &tb, &tc, o)?;
            plan_page_card("move", cid, o)
        }
        _ => Err(BoardError::ReadOnly(crate::special::userboard::READ_ONLY.into())),
    }
}

/// Reads a batch file and returns (spec, src) where src is `apply:` + the first 8 hex digits of the sha1 of the file bytes; fails with the OS error, `<path>: invalid JSON (<reason>)` or `<path>: expected {"board": "<id>", "ops": [...]}`.
pub fn load(path: &str) -> Result<(Map<String, Value>, String)> {
    use sha1::{Digest, Sha1};
    let raw = std::fs::read(path).map_err(|e| py_os_error(&e, path))?;
    let spec: Value = serde_json::from_slice(&raw).map_err(|e| BoardError::Usage(format!("{path}: invalid JSON ({e})")))?;
    let ok = spec.as_object().is_some_and(|o| o.get("ops").is_some_and(Value::is_array));
    if !ok {
        return Err(BoardError::Usage(format!("{path}: expected {{\"board\": \"<id>\", \"ops\": [...]}}")));
    }
    let src: String = Sha1::digest(&raw).iter().map(|b| format!("{b:02x}")).collect::<String>()[..8].to_string();
    Ok((spec.as_object().cloned().unwrap_or_default(), format!("apply:{src}")))
}

/// Validates one op against the board plus the earlier ops (`known` maps card ids to their text as it will be); the card id is checked before the op kind.
fn plan_one(db: &Db, any: &AnyBoard, board: &Board, op: &Value, known: &mut HashMap<String, String>, set: OpSet) -> Result<Op> {
    let Some(o) = op.as_object() else { return Err(BoardError::Usage("must be an object".into())) };
    if let Some(k @ ("archive" | "unarchive" | "background")) = o.get("op").and_then(Value::as_str).filter(|_| set == OpSet::Page) {
        return plan_board_op(k, o);
    }
    let cid = match o.get("card") {
        Some(Value::String(s)) => {
            match s.split_once(':').filter(|_| set == OpSet::Page) {
                Some((b, c)) => {
                    check_id("board", b)?;
                    check_id("card", c)?;
                }
                None => check_id("card", s)?,
            }
            s.clone()
        }
        other => {
            let shown = other.map(py_value_repr).unwrap_or_else(|| "None".into());
            return Err(BoardError::Usage(format!("invalid card id {shown}: lowercase letters, digits and '-', max 41 chars")));
        }
    };
    let kind = o.get("op").cloned().unwrap_or(Value::Null);
    if set == OpSet::Page && kind.as_str() != Some("add") {
        match locate(db, any, &cid) {
            Ok((tb, tc)) => {
                guard_page(db, &tb, &tc, o)?;
                if !known.contains_key(&cid) {
                    let (_, md, _) = tb.read_card(&db.conn, &tc)?;
                    known.insert(cid.clone(), md);
                }
            }
            Err(e) if !known.contains_key(&cid) => return Err(e),
            Err(_) => {}
        }
    }
    if let Some(k @ ("move" | "message" | "reply" | "detach")) = kind.as_str().filter(|_| set == OpSet::Page) {
        if !known.contains_key(&cid) {
            return Err(BoardError::Usage(format!("card {} not found", crate::model::py::py_repr(&cid))));
        }
        return plan_page_card(k, cid, o);
    }
    let has_checklist = |md: &str| !derive::checklist(md).is_empty();
    match kind.as_str() {
        Some("add") => {
            if known.contains_key(&cid) {
                return Err(BoardError::Usage(format!("card {} already exists", crate::model::py::py_repr(&cid))));
            }
            let mut all = o.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
            all.insert("title".into(), o.get("title").cloned().unwrap_or(Value::Null));
            let mut data = validate_changes(all)?;
            let md = match o.get("md") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.clone()),
                Some(_) => return Err(BoardError::Usage("md must be text".into())),
            };
            let title = data.remove("title").and_then(|t| t.as_str().map(str::to_string)).unwrap_or_default();
            let text = md.clone().unwrap_or_else(|| board.render_template(&title));
            if !data.get("progress").is_none_or(Value::is_null) && has_checklist(&text) {
                return Err(BoardError::Usage("progress comes from the checklist; use check".into()));
            }
            known.insert(cid.clone(), text);
            Ok(Op::Add { card: cid, title, fields: data, md })
        }
        Some("set") | Some("note") | Some("check") | Some("ask") => {
            let Some(md) = known.get(&cid).cloned() else {
                return Err(BoardError::Usage(format!("card {} not found", crate::model::py::py_repr(&cid))));
            };
            match kind.as_str() {
                Some("set") => {
                    let changes = validate_changes(o.get("changes").and_then(Value::as_object).cloned().unwrap_or_default())?;
                    let note = o.get("note").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
                    if !changes.get("progress").is_none_or(Value::is_null) && has_checklist(&md) {
                        return Err(BoardError::Usage("progress comes from the checklist; use check".into()));
                    }
                    if changes.is_empty() && note.is_none() {
                        return Err(BoardError::Usage("set needs changes or note".into()));
                    }
                    Ok(Op::Set { card: cid, changes, note })
                }
                Some(k @ ("note" | "ask")) => {
                    let text = o.get("text").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty());
                    let Some(text) = text else { return Err(BoardError::Usage(format!("{k} needs text"))) };
                    Ok(if k == "note" { Op::Note { card: cid, text: text.into() } } else { Op::Ask { card: cid, text: text.into() } })
                }
                _ => {
                    let item = o.get("item").filter(|v| v.is_i64() || v.is_u64()).and_then(Value::as_i64);
                    let done = o.get("done").cloned().unwrap_or(json!(true));
                    let (Some(item), Some(done)) = (item, done.as_bool()) else {
                        return Err(BoardError::Usage("check needs an integer item and a true/false done".into()));
                    };
                    let (new_md, _) = derive::toggle(&md, item, done)?;
                    known.insert(cid.clone(), new_md);
                    Ok(Op::Check { card: cid, item, done })
                }
            }
        }
        _ if set == OpSet::Page => Err(BoardError::Usage(format!(
            "unknown op {} (add, set, note, check, ask, move, message, reply, detach, archive, unarchive, background)",
            py_value_repr(&kind)
        ))),
        _ => Err(BoardError::Usage(format!("unknown op {} (add, set, note, check, ask)", py_value_repr(&kind)))),
    }
}

/// Validates every op of a batch against the board and the earlier ops, writing nothing. With `OpSet::Apply07` every error is a usage error prefixed `op <n>: ` (1-based) and read-only boards fail with `rollout boards are read-only`. With `OpSet::Page` usage errors are prefixed the same way, conflicts and read-only errors pass through unchanged, the `user` board takes `move` and `user_order`, and rollouts fail with their read-only message.
pub fn plan(db: &Db, board: &AnyBoard, ops: &[Value], set: OpSet) -> Result<Vec<Op>> {
    let wrap = |i: usize, e: BoardError| match e {
        BoardError::Conflict(..) | BoardError::ReadOnly(_) if set == OpSet::Page => e,
        other => BoardError::Usage(format!("op {}: {}", i + 1, other.message())),
    };
    let b = match board {
        AnyBoard::Board(b) => b,
        AnyBoard::User if set == OpSet::Page => return ops.iter().enumerate().map(|(i, op)| plan_user(db, op).map_err(|e| wrap(i, e))).collect(),
        AnyBoard::Rollout(_) if set == OpSet::Page => return Err(BoardError::ReadOnly(crate::special::rollout::READ_ONLY.into())),
        _ => return Err(BoardError::ReadOnly("rollout boards are read-only".into())),
    };
    let mut known: HashMap<String, String> = HashMap::new();
    for cid in b.card_ids(&db.conn)? {
        let (_, md, _) = b.read_card(&db.conn, &cid)?;
        known.insert(cid, md);
    }
    let mut out = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        out.push(plan_one(db, board, b, op, &mut known, set).map_err(|e| wrap(i, e))?);
    }
    Ok(out)
}

/// Runs validated ops in order through the normal writes (notices, unpinning and hand-back included), every card event carrying `src` when given. Ops on linked ids and on `<board>:<card>` ids of the `user` board write on the source card and drop `rank`; a forced `move` first releases the holder's claim with `forced_from`. Returns how many ran.
pub fn run(db: &mut Db, board: &AnyBoard, ops: Vec<Op>, src: Option<&str>, by: &str) -> Result<usize> {
    let n = ops.len();
    for op in ops {
        let target = match &op {
            Op::Add { .. } => None,
            o => o.card().map(|c| locate(db, board, c)).transpose()?,
        };
        let own = matches!((board, &target), (AnyBoard::Board(b), Some((tb, _))) if b.id == tb.id);
        match (op, target) {
            (Op::Add { card, title, fields, md }, _) => {
                board.writable()?.add(db, &card, &title, fields, md, by, src)?;
            }
            (Op::Set { changes, note, .. }, Some((tb, tc))) => {
                tb.set(db, &tc, changes, note.as_deref(), by, None, src)?;
            }
            (Op::Note { text, .. }, Some((tb, tc))) => {
                tb.note(db, &tc, &text, by, src)?;
            }
            (Op::Ask { text, .. }, Some((tb, tc))) => {
                tb.ask(db, &tc, &text, by, src)?;
            }
            (Op::Check { item, done, .. }, Some((tb, tc))) => {
                tb.check(db, &tc, item, done, by, None, src)?;
            }
            (Op::Move { status, rank, force, .. }, Some((tb, tc))) => {
                if force {
                    tb.force_release(db, &tc, by, src)?;
                }
                tb.move_(db, &tc, &status, by, None, src, if own { rank } else { None })?;
            }
            (Op::Message { text, .. }, Some((tb, tc))) => {
                tb.message(db, &tc, &text, by, src)?;
            }
            (Op::Reply { n, text, .. }, Some((tb, tc))) => {
                tb.reply(db, &tc, n, &text, by, src)?;
            }
            (Op::Detach { name, .. }, Some((tb, tc))) => {
                tb.detach(db, &tc, &name, by, src)?;
            }
            (Op::Archive { on }, _) => {
                crate::store::admin::set_archived(db, &board.id(), on, by)?;
            }
            (Op::Background { value }, _) => {
                crate::store::admin::set_background(db, &board.id(), value, by)?;
            }
            (Op::UserOrder { cards }, _) => {
                crate::special::userboard::set_order(db, &cards, by)?;
            }
            _ => return Err(BoardError::Usage("op has no card".into())),
        }
    }
    Ok(n)
}
