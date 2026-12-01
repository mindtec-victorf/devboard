use crate::error::{BoardError, Result};
use crate::model::py::truthy;
use serde_json::{Map, Value};

pub const COLUMNS: [&str; 5] = ["todo", "blocked", "doing", "final", "done"];
const BOM: char = '\u{feff}';

/// Splits card text like the page does: on `\n` only, after removing a leading BOM, with each line's trailing `\r` removed.
fn lines(md: &str) -> Vec<&str> {
    let body = md.strip_prefix(BOM).unwrap_or(md);
    body.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect()
}

/// Matches one checklist line `^([ \t]*[-*][ \t]+)\[( |x|X)\]([ \t][^\n]*)?$` and returns (prefix, done, rest), where rest is everything after `]` (empty or starting with a space or tab).
fn match_item(line: &str) -> Option<(&str, bool, &str)> {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if i >= b.len() || !(b[i] == b'-' || b[i] == b'*') {
        return None;
    }
    i += 1;
    let ws = i;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if i == ws || b.len() < i + 3 || b[i] != b'[' || b[i + 2] != b']' {
        return None;
    }
    let done = match b[i + 1] {
        b' ' => false,
        b'x' | b'X' => true,
        _ => return None,
    };
    let rest = &line[i + 3..];
    if !(rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t')) {
        return None;
    }
    Some((&line[..i], done, rest))
}

/// Returns whether a line opens or closes a fenced code block (optional spaces or tabs, then three backticks).
fn is_fence(line: &str) -> bool {
    line.trim_start_matches([' ', '\t']).starts_with("```")
}

/// Returns the checklist items of card text as (line index, done, item text stripped), skipping lines inside fenced code blocks.
pub fn checklist(md: &str) -> Vec<(usize, bool, String)> {
    let mut items = Vec::new();
    let mut fenced = false;
    for (i, line) in lines(md).into_iter().enumerate() {
        if is_fence(line) {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if let Some((_, done, rest)) = match_item(line) {
            items.push((i, done, rest.trim().to_string()));
        }
    }
    items
}

/// Returns a value rounded to the nearest integer with ties to even, like Python's `round()` (12.5 → 12, 13.5 → 14).
pub fn round_half_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// Returns the card's progress: ticked items × 100 / items (rounded half to even) when the text has a checklist, else the card's own `progress` integer, else None.
pub fn progress(card: &Map<String, Value>, md: &str) -> Option<i64> {
    let items = checklist(md);
    if !items.is_empty() {
        let done = items.iter().filter(|i| i.1).count();
        return Some(round_half_even(done as f64 * 100.0 / items.len() as f64));
    }
    card.get("progress").and_then(Value::as_i64)
}

/// Returns `checklist` when the card text has checklist items, else `manual`.
pub fn progress_source(md: &str) -> &'static str {
    if checklist(md).is_empty() {
        "manual"
    } else {
        "checklist"
    }
}

/// Returns the card's column: its pinned `status` when it is one of the five columns; else `blocked` when blocked or waiting is set; else `done` at 100, `final` at 90–99, `doing` when started or above 0, and `todo` otherwise.
pub fn column(card: &Map<String, Value>, prog: Option<i64>) -> &'static str {
    if let Some(s) = card.get("status").and_then(Value::as_str) {
        if let Some(c) = COLUMNS.iter().find(|c| **c == s) {
            return c;
        }
    }
    if truthy(card.get("blocked")) || truthy(card.get("waiting")) {
        return "blocked";
    }
    match prog {
        Some(100) => "done",
        Some(p) if p >= 90 => "final",
        _ if truthy(card.get("started")) || prog.unwrap_or(0) > 0 => "doing",
        _ => "todo",
    }
}

/// Returns (new text, item text) with checklist item `n` (1-based) set to done or not done, keeping the BOM, the line's `\r` and everything else byte for byte; fails with `checklist has <N> item(s); got <n>` when `n` is out of range.
pub fn toggle(md: &str, n: i64, done: bool) -> Result<(String, String)> {
    let items = checklist(md);
    if n < 1 || n as usize > items.len() {
        return Err(BoardError::Usage(format!("checklist has {} item(s); got {n}", items.len())));
    }
    let (idx, _, text) = items[n as usize - 1].clone();
    let bom = if md.starts_with(BOM) { "\u{feff}" } else { "" };
    let mut raw: Vec<String> = md[bom.len()..].split('\n').map(str::to_string).collect();
    let line = raw[idx].clone();
    let cr = if line.ends_with('\r') { "\r" } else { "" };
    let body = &line[..line.len() - cr.len()];
    let (prefix, _, rest) = match_item(body).expect("checklist line");
    raw[idx] = format!("{prefix}[{}]{rest}{cr}", if done { 'x' } else { ' ' });
    Ok((format!("{bom}{}", raw.join("\n")), text))
}
