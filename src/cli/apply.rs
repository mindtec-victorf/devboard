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

pub enum Op {
    Add { card: String, title: String, fields: Map<String, Value>, md: Option<String> },
    Set { card: String, changes: Map<String, Value>, note: Option<String> },
    Note { card: String, text: String },
    Ask { card: String, text: String },
    Check { card: String, item: i64, done: bool },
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
fn plan_one(board: &Board, op: &Value, known: &mut HashMap<String, String>) -> Result<Op> {
    let Some(o) = op.as_object() else { return Err(BoardError::Usage("must be an object".into())) };
    let cid = match o.get("card") {
        Some(Value::String(s)) => {
            check_id("card", s)?;
            s.clone()
        }
        other => {
            let shown = other.map(py_value_repr).unwrap_or_else(|| "None".into());
            return Err(BoardError::Usage(format!("invalid card id {shown}: lowercase letters, digits and '-', max 41 chars")));
        }
    };
    let kind = o.get("op").cloned().unwrap_or(Value::Null);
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
        _ => Err(BoardError::Usage(format!("unknown op {} (add, set, note, check, ask)", py_value_repr(&kind)))),
    }
}

/// Validates every op of a batch against the board and the earlier ops, writing nothing; errors are prefixed `op <n>: ` (1-based); read-only boards fail with `rollout boards are read-only`.
pub fn plan(db: &Db, board: &AnyBoard, ops: &[Value]) -> Result<Vec<Op>> {
    let b = match board {
        AnyBoard::Board(b) => b,
        _ => return Err(BoardError::ReadOnly("rollout boards are read-only".into())),
    };
    let mut known: HashMap<String, String> = HashMap::new();
    for cid in b.card_ids(&db.conn)? {
        let (_, md, _) = b.read_card(&db.conn, &cid)?;
        known.insert(cid, md);
    }
    let mut out = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        match plan_one(b, op, &mut known) {
            Ok(o) => out.push(o),
            Err(e) => return Err(BoardError::Usage(format!("op {}: {}", i + 1, e.message()))),
        }
    }
    Ok(out)
}

/// Runs validated ops in order through the normal card writes (notices, unpinning and hand-back included), every event carrying `src`; returns how many ran.
pub fn run(db: &mut Db, board: &Board, ops: Vec<Op>, src: &str, by: &str) -> Result<usize> {
    let n = ops.len();
    for op in ops {
        match op {
            Op::Add { card, title, fields, md } => {
                board.add(db, &card, &title, fields, md, by, Some(src))?;
            }
            Op::Set { card, changes, note } => {
                board.set(db, &card, changes, note.as_deref(), by, None, Some(src))?;
            }
            Op::Note { card, text } => {
                board.note(db, &card, &text, by, Some(src))?;
            }
            Op::Ask { card, text } => {
                board.ask(db, &card, &text, by, Some(src))?;
            }
            Op::Check { card, item, done } => {
                board.check(db, &card, item, done, by, None, Some(src))?;
            }
        }
    }
    Ok(n)
}
