use crate::error::{BoardError, Result};
use serde_json::{Map, Value};

const KEYS: &str = "for, is, col, tag, p, due, claimed, board, has";

#[derive(Debug, Clone, PartialEq)]
enum Cmp {
    Eq,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq)]
enum Term {
    For(String),
    Is(String),
    Col(String),
    Tag(String),
    Prio(Cmp, i64),
    Due(Cmp, String),
    Claimed(String),
    Board(String),
    Has(String),
    Text(String),
}

#[derive(Debug, Clone)]
pub struct Query {
    terms: Vec<(bool, Term)>,
}

/// Returns `s` lowercased with the accents of Latin-1 letters removed (`Ação` → `acao`).
pub fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            other => other,
        })
        .collect()
}

/// Splits a query into words on whitespace, keeping `"..."` together and dropping the quotes.
fn words(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in q.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Splits a leading comparison (`<=`, `>=`, `<`, `>`) off a value.
fn cmp(v: &str) -> (Cmp, &str) {
    for (p, c) in [("<=", Cmp::Le), (">=", Cmp::Ge), ("<", Cmp::Lt), (">", Cmp::Gt)] {
        if let Some(rest) = v.strip_prefix(p) {
            return (c, rest);
        }
    }
    (Cmp::Eq, v)
}

/// Returns the usage error for a value a key does not take.
fn bad(key: &str, v: &str, allowed: &str) -> BoardError {
    BoardError::Usage(format!("unknown value '{v}' for {key}: ({allowed})"))
}

/// Parses one `key:value` word into a term.
fn term(key: &str, v: &str) -> Result<Term> {
    Ok(match key {
        "for" => Term::For(if v == "me" { "user".into() } else { v.to_string() }),
        "is" => match v {
            "blocked" | "waiting" | "open" | "claimed" | "done" => Term::Is(v.into()),
            _ => return Err(bad(key, v, "blocked, waiting, open, claimed, done")),
        },
        "col" => Term::Col(v.into()),
        "tag" => Term::Tag(fold(v)),
        "p" => match v {
            "high" => Term::Prio(Cmp::Eq, 1),
            "medium" => Term::Prio(Cmp::Eq, 2),
            "low" => Term::Prio(Cmp::Ge, 3),
            _ => {
                let (c, n) = cmp(v);
                Term::Prio(c, n.parse().map_err(|_| bad(key, v, "N, <=N, >=N, <N, >N, high, medium, low"))?)
            }
        },
        "due" => {
            let (c, d) = cmp(v);
            Term::Due(c, d.to_string())
        }
        "claimed" => Term::Claimed(v.into()),
        "board" => Term::Board(v.into()),
        "has" => match v {
            "files" | "messages" => Term::Has(v.into()),
            _ => return Err(bad(key, v, "files, messages")),
        },
        _ => return Err(BoardError::Usage(format!("unknown filter '{key}' ({KEYS})"))),
    })
}

/// Parses a query: words are ANDed, `-word` negates, `key:value` filters on for, is, col, tag, p, due, claimed, board and has (values may be `"quoted"`), and other words are free text. Aliases: `for:me` = `for:user`; `p:high` = `p:1`, `p:medium` = `p:2`, `p:low` = `p:>=3`. Fails with `unknown filter '<key>' (...)` for an unknown key and `unknown value '<v>' for <key>: (...)` for a value a key does not take.
pub fn parse(q: &str) -> Result<Query> {
    let mut terms = Vec::new();
    for w in words(q) {
        let (neg, w) = match w.strip_prefix('-') {
            Some(rest) if !rest.is_empty() => (true, rest.to_string()),
            _ => (false, w),
        };
        let t = match w.split_once(':') {
            Some((k, v)) => term(k, v)?,
            None => Term::Text(fold(&w)),
        };
        terms.push((neg, t));
    }
    Ok(Query { terms })
}

impl Query {
    /// Returns whether the query names done cards (`is:done` or `col:done`, not negated), which are otherwise left out.
    pub fn wants_done(&self) -> bool {
        self.terms.iter().any(|(n, t)| !n && (*t == Term::Is("done".into()) || *t == Term::Col("done".into())))
    }

    /// Returns whether the query names board `id` with a `board:` term that is not negated.
    pub fn names_board(&self, id: &str) -> bool {
        self.terms.iter().any(|(n, t)| !n && *t == Term::Board(id.into()))
    }
}

/// Returns the text of a card field, empty when missing.
fn text<'a>(c: &'a Map<String, Value>, k: &str) -> &'a str {
    c.get(k).and_then(Value::as_str).unwrap_or("")
}

/// Returns the number in a card field, 0 when missing.
fn num(c: &Map<String, Value>, k: &str) -> i64 {
    c.get(k).and_then(Value::as_i64).unwrap_or(0)
}

/// Returns whether `a` compares to `b` as `c` says.
fn compare<T: PartialOrd>(c: &Cmp, a: T, b: T) -> bool {
    match c {
        Cmp::Eq => a == b,
        Cmp::Lt => a < b,
        Cmp::Le => a <= b,
        Cmp::Gt => a > b,
        Cmp::Ge => a >= b,
    }
}

/// Returns whether one term holds for a card view of board `board` whose text is `md`.
fn holds(t: &Term, board: &str, c: &Map<String, Value>, md: &str) -> bool {
    let assignee = text(c, "assignee");
    match t {
        Term::For(w) if w == "user" => assignee == "user" || assignee.starts_with("user:") || num(c, "requests_open") > 0,
        Term::For(w) if w == "agent" => assignee == "agent" || assignee.starts_with("agent:") || assignee.starts_with("agent@"),
        Term::For(w) => assignee == w,
        Term::Is(s) => match s.as_str() {
            "blocked" => !text(c, "blocked").is_empty(),
            "waiting" => !text(c, "waiting").is_empty(),
            "open" => text(c, "column") != "done",
            "claimed" => c.get("claimed_by").is_some_and(|v| !v.is_null()),
            _ => text(c, "column") == "done",
        },
        Term::Col(col) => text(c, "column") == col,
        Term::Tag(tag) => c.get("tags").and_then(Value::as_array).is_some_and(|ts| ts.iter().any(|x| x.as_str().is_some_and(|x| fold(x) == *tag))),
        Term::Prio(cm, n) => c.get("priority").and_then(Value::as_i64).is_some_and(|p| compare(cm, p, *n)),
        Term::Due(cm, d) => c.get("due").and_then(Value::as_str).is_some_and(|due| compare(cm, due, d.as_str())),
        Term::Claimed(a) => c.get("claimed_by").and_then(|v| v.get("agent")).and_then(Value::as_str) == Some(a.as_str()),
        Term::Board(b) => board == b,
        Term::Has(h) if h == "files" => num(c, "files_count") > 0,
        Term::Has(_) => num(c, "messages_open") + num(c, "requests_open") > 0,
        Term::Text(w) => [text(c, "title"), text(c, "next"), text(c, "situation"), md].iter().any(|f| fold(f).contains(w.as_str())),
    }
}

/// Returns whether a card view of board `board`, whose text is `md`, matches every term (negated terms must not hold); cards in done match only when the query names done (`is:done` or `col:done`). `has:messages` counts open messages and requests.
pub fn matches(q: &Query, board: &str, c: &Map<String, Value>, md: &str) -> bool {
    if text(c, "column") == "done" && !q.wants_done() {
        return false;
    }
    q.terms.iter().all(|(neg, t)| holds(t, board, c, md) != *neg)
}

/// Returns (board id, card view) of every card matching the query across the regular boards, boards in id order and cards in board order; archived boards are searched only when a `board:` term names them.
pub fn search(db: &crate::store::db::Db, q: &Query) -> Result<Vec<(String, Map<String, Value>)>> {
    let hidden = crate::store::home::archived(Some(db))?;
    let mut ids: Vec<String> = crate::store::home::list_boards(Some(db))?.into_iter().filter(|(_, k)| k == "board").map(|(b, _)| b).collect();
    ids.sort();
    let mut out = Vec::new();
    for bid in ids {
        if (hidden.contains(&bid) && !q.names_board(&bid)) || bid == crate::store::board::USER_BOARD {
            continue;
        }
        let Ok(b) = crate::store::board::Board::open(&db.conn, &db.home, &bid) else { continue };
        for c in b.cards(&db.conn)? {
            let cid = c.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let md = String::from_utf8_lossy(&b.read_md(&db.conn, &cid)).into_owned();
            if matches(q, &bid, &c, &md) {
                out.push((bid.clone(), c));
            }
        }
    }
    Ok(out)
}
