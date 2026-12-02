use crate::error::{BoardError, Result};
use crate::model::derive::COLUMNS;
use crate::model::ids::normalize_assignee;
use chrono::NaiveDate;
use serde_json::{Map, Value};

pub const FIELD_ORDER: [&str; 17] = [
    "id", "title", "status", "started", "progress", "blocked", "waiting", "assignee", "priority", "rank", "tags",
    "estimate", "spent", "due", "situation", "next", "updated",
];
pub const TEXT_FIELDS: [&str; 7] = ["title", "blocked", "waiting", "estimate", "spent", "situation", "next"];

/// Returns the card fields a write may change, sorted: every field of FIELD_ORDER except `id` and `updated`.
pub fn allowed_fields() -> Vec<&'static str> {
    let mut v: Vec<&str> = FIELD_ORDER.iter().copied().filter(|f| *f != "id" && *f != "updated").collect();
    v.sort_unstable();
    v
}

/// Returns the card file text: the fields of FIELD_ORDER in that order (unknown keys dropped, null and empty lists dropped) as JSON indented by 2 with non-ASCII kept, followed by a newline; the same card always gives the same bytes.
pub fn canonical(card: &Map<String, Value>) -> String {
    let mut out = Map::new();
    for k in FIELD_ORDER {
        match card.get(k) {
            None | Some(Value::Null) => {}
            Some(Value::Array(a)) if a.is_empty() => {}
            Some(v) => {
                out.insert(k.to_string(), v.clone());
            }
        }
    }
    let mut s = crate::model::pyjson::dumps(&Value::Object(out), Some(2), false);
    s.push('\n');
    s
}

/// Returns whether a JSON value is an integer (not a bool, not a float) at least `low`.
fn int_at_least(v: &Value, low: i64) -> bool {
    match v {
        Value::Number(n) if !n.is_f64() => n.as_i64().is_some_and(|i| i >= low),
        _ => false,
    }
}

/// Validates and normalises card changes in their given order, failing on the first problem: unknown fields, text fields that are not text (text is stripped and empty becomes null; title may not be empty), status outside the columns, non-bool started, progress outside 0–100, priority below 1, tags that are not non-empty texts (stripped and de-duplicated in order), rank that is not a finite number within 1e15, an invalid assignee (normalised, repos resolved against the process directory) and due dates that are not real YYYY-MM-DD dates; every message matches devboard 0.7 word for word.
pub fn validate_changes(changes: Map<String, Value>) -> Result<Map<String, Value>> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let err = |m: String| Err(BoardError::Usage(m));
    let mut out = Map::new();
    for (k, v) in changes {
        let fields = allowed_fields();
        if !fields.contains(&k.as_str()) {
            return err(format!("unknown field {}; allowed: {}", crate::model::py::py_repr(&k), fields.join(", ")));
        }
        let value = if TEXT_FIELDS.contains(&k.as_str()) {
            let text = match &v {
                Value::Null => String::new(),
                Value::String(s) => s.clone(),
                _ => return err(format!("{k} must be text")),
            };
            let t = text.trim();
            if t.is_empty() {
                if k == "title" {
                    return err("title cannot be empty".into());
                }
                Value::Null
            } else {
                Value::String(t.to_string())
            }
        } else {
            match k.as_str() {
                "status" => {
                    if !v.is_null() && !v.as_str().is_some_and(|s| COLUMNS.contains(&s)) {
                        return err("status must be one of todo, blocked, doing, final, done (or null for automatic)".into());
                    }
                    v
                }
                "started" => {
                    if !v.is_boolean() {
                        return err("started must be true/false".into());
                    }
                    v
                }
                "progress" => {
                    if !(v.is_null() || (int_at_least(&v, 0) && v.as_i64().unwrap_or(101) <= 100)) {
                        return err("progress must be an integer 0-100 or null".into());
                    }
                    v
                }
                "priority" => {
                    if !(v.is_null() || int_at_least(&v, 1)) {
                        return err("priority must be an integer >= 1 or null".into());
                    }
                    v
                }
                "tags" => {
                    let bad = || BoardError::Usage("tags must be a list of non-empty texts".into());
                    let list = v.as_array().ok_or_else(bad)?;
                    let mut seen: Vec<String> = Vec::new();
                    for t in list {
                        let s = t.as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(bad)?;
                        if !seen.iter().any(|x| x == s) {
                            seen.push(s.to_string());
                        }
                    }
                    Value::Array(seen.into_iter().map(Value::String).collect())
                }
                "rank" => {
                    let ok = match &v {
                        Value::Null => true,
                        Value::Number(n) => n.as_f64().is_some_and(|f| f.is_finite() && f.abs() <= 1e15),
                        _ => false,
                    };
                    if !ok {
                        return err("rank must be a number (the card's place in its column; lower goes first) or null".into());
                    }
                    v
                }
                "assignee" => match &v {
                    Value::Null => Value::Null,
                    Value::String(s) if s.is_empty() => Value::Null,
                    Value::String(s) => Value::String(normalize_assignee(s, &cwd)?),
                    other => Value::String(normalize_assignee(&other.to_string(), &cwd)?),
                },
                "due" => {
                    if !v.is_null() {
                        let ok = v.as_str().is_some_and(|s| {
                            let b = s.as_bytes();
                            b.len() == 10
                                && b[4] == b'-'
                                && b[7] == b'-'
                                && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
                                && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
                        });
                        if !ok {
                            return err("due must be a date YYYY-MM-DD".into());
                        }
                    }
                    v
                }
                _ => v,
            }
        };
        out.insert(k, value);
    }
    Ok(out)
}
