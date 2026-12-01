use crate::error::{BoardError, Result};
use crate::model::paths::{is_within, resolve_path};
use crate::model::py::py_repr;
use std::path::Path;

/// Checks a board or card id against `^[a-z0-9][a-z0-9-]{0,40}$`; otherwise fails with `invalid <kind> id <repr>: lowercase letters, digits and '-', max 41 chars`.
pub fn check_id(kind: &str, v: &str) -> Result<()> {
    if is_id(v) {
        Ok(())
    } else {
        Err(BoardError::Usage(format!(
            "invalid {kind} id {}: lowercase letters, digits and '-', max 41 chars",
            py_repr(v)
        )))
    }
}

/// Returns whether `v` matches `^[a-z0-9][a-z0-9-]{0,40}$`.
pub fn is_id(v: &str) -> bool {
    let b = v.as_bytes();
    !b.is_empty()
        && b.len() <= 41
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// Returns whether `v` matches the agent-name pattern `^[A-Za-z0-9][A-Za-z0-9._-]{0,39}$`.
pub fn is_agent_name(v: &str) -> bool {
    let b = v.as_bytes();
    !b.is_empty()
        && b.len() <= 40
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// Returns the agent name when it matches the agent-name pattern; otherwise fails with `agent name must be 1-40 letters, digits, '.', '_' or '-' (e.g. codex-1, claude-review)`.
pub fn check_agent(name: &str) -> Result<String> {
    if is_agent_name(name) {
        Ok(name.to_string())
    } else {
        Err(BoardError::Usage(
            "agent name must be 1-40 letters, digits, '.', '_' or '-' (e.g. codex-1, claude-review)".into(),
        ))
    }
}

/// Returns the writer name stripped of surrounding whitespace; fails with `by must be a short non-empty text (agent, human, ...)` when it is blank or longer than 40 characters before stripping.
pub fn check_by(by: &str) -> Result<String> {
    if by.trim().is_empty() || by.chars().count() > 40 {
        return Err(BoardError::Usage("by must be a short non-empty text (agent, human, ...)".into()));
    }
    Ok(by.trim().to_string())
}

/// Returns a claim length in seconds from `<N>m`, `<N>h` or `<N>d` with N > 0 (surrounding whitespace ignored); otherwise fails with `ttl must look like 30m, 2h or 1d`.
pub fn parse_ttl(ttl: &str) -> Result<i64> {
    let bad = || BoardError::Usage("ttl must look like 30m, 2h or 1d".into());
    let t = ttl.trim();
    let (num, unit) = t.split_at(t.len().saturating_sub(1));
    if num.is_empty() || !num.bytes().all(|c| c.is_ascii_digit()) {
        return Err(bad());
    }
    let n: i64 = num.parse().map_err(|_| bad())?;
    let mult = match unit {
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => return Err(bad()),
    };
    if n <= 0 {
        return Err(bad());
    }
    Ok(n * mult)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Assignee {
    pub user: bool,
    pub name: Option<String>,
    pub repo: Option<String>,
}

/// Parses who a card is for: `user`, or `agent[:<name>][@<repo>]` with the repo expanded and resolved against `cwd`; fails with `assignee must be user, agent, agent:<name>, agent@<repo> or agent:<name>@<repo>`, or `assignee repo after '@' is empty` for a blank repo.
pub fn parse_assignee(value: &str, cwd: &Path) -> Result<Assignee> {
    let bad = || {
        BoardError::Usage("assignee must be user, agent, agent:<name>, agent@<repo> or agent:<name>@<repo>".into())
    };
    let text = value.trim();
    if text == "user" {
        return Ok(Assignee { user: true, name: None, repo: None });
    }
    let rest = text.strip_prefix("agent").ok_or_else(bad)?;
    let (name, after) = match rest.strip_prefix(':') {
        Some(r) => {
            let end = r.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))).unwrap_or(r.len());
            let n = &r[..end];
            if !is_agent_name(n) {
                return Err(bad());
            }
            (Some(n.to_string()), &r[end..])
        }
        None => (None, rest),
    };
    let repo = if after.is_empty() {
        None
    } else {
        let r = after.strip_prefix('@').ok_or_else(bad)?;
        if r.is_empty() {
            return Err(bad());
        }
        let r = r.trim();
        if r.is_empty() {
            return Err(BoardError::Usage("assignee repo after '@' is empty".into()));
        }
        Some(resolve_path(r, cwd).to_string_lossy().into_owned())
    };
    Ok(Assignee { user: false, name, repo })
}

/// Returns the stored form of an assignee: `user`, or `agent` followed by `:<name>` and `@<repo>` when present.
pub fn format_assignee(a: &Assignee) -> String {
    if a.user {
        return "user".into();
    }
    let mut s = String::from("agent");
    if let Some(n) = &a.name {
        s.push(':');
        s.push_str(n);
    }
    if let Some(r) = &a.repo {
        s.push('@');
        s.push_str(r);
    }
    s
}

/// Parses and re-formats an assignee value (see `parse_assignee`), resolving any repo against `cwd`.
pub fn normalize_assignee(value: &str, cwd: &Path) -> Result<String> {
    Ok(format_assignee(&parse_assignee(value, cwd)?))
}

/// Returns whether a card assigned to `value` belongs to agent `agent` working in `cwd`: the assignee must be an agent; a name in it must equal `agent` when `agent` is given; a repo in it must equal `cwd` or contain it. Missing or unparsable values return false.
pub fn assignee_for(value: Option<&str>, cwd: &Path, agent: Option<&str>) -> bool {
    let Some(v) = value.filter(|v| !v.is_empty()) else { return false };
    let Ok(a) = parse_assignee(v, cwd) else { return false };
    if a.user {
        return false;
    }
    if let (Some(n), Some(ag)) = (&a.name, agent.filter(|a| !a.is_empty())) {
        if n != ag {
            return false;
        }
    }
    if let Some(r) = &a.repo {
        let here = resolve_path(&cwd.to_string_lossy(), cwd);
        if !is_within(&here, Path::new(r)) {
            return false;
        }
    }
    true
}
