use crate::error::{BoardError, Result};
use crate::model::derive::round_half_even;
use crate::model::paths::{expand_user, resolve_path};
use crate::model::py::{py_repr, py_value_repr};
use crate::model::pyjson::dumps;
use crate::model::time::parse_ts;
use crate::store::read::py_head;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const READ_ONLY: &str = "rollout boards are read-only; write through the command-center's scripts/lib/ledger.py";

#[derive(Debug, Clone)]
pub struct RolloutBoard {
    pub id: String,
    pub path: PathBuf,
    pub meta: Map<String, Value>,
    units: Map<String, Value>,
    phases: Vec<String>,
}

/// Returns the first of `keys` present in `d`.
fn get<'a>(d: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|k| d.get(*k))
}

/// Returns a rollout id slug of a folder name: lowercase, runs of other characters than a-z and 0-9 become `-`, trimmed of `-`, cut to 30, trimmed again, `x` when empty.
fn slug(name: &str) -> String {
    let mut s = String::new();
    let mut dash = false;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            s.push(c);
            dash = false;
        } else if !dash {
            s.push('-');
            dash = true;
        }
    }
    let t: String = s.trim_matches('-').chars().take(30).collect();
    let t = t.trim_matches('-').to_string();
    if t.is_empty() { "x".into() } else { t }
}

/// Returns the folders scanned for `<rollout>/STATUS.json`: `DEVBOARD_ROLLOUTS` split on the OS path separator (empty parts skipped, `~` expanded), else `<home>/rollouts`.
fn rollout_dirs(home: &Path) -> Vec<PathBuf> {
    match std::env::var("DEVBOARD_ROLLOUTS").ok().filter(|r| !r.is_empty()) {
        Some(raw) => std::env::split_paths(&raw).filter(|p| !p.as_os_str().is_empty()).map(|p| expand_user(&p.to_string_lossy())).collect(),
        None => vec![home.join("rollouts")],
    }
}

/// Returns the paths listed in `<home>/_rollouts.json` (strings only; an unreadable file counts as empty).
fn extra_paths(home: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(home.join("_rollouts.json")) else { return vec![] };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Array(a)) => a.into_iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => vec![],
    }
}

/// Returns every rollout ledger as (id, resolved STATUS.json path): first `<dir>/*/STATUS.json` of each scanned folder (sorted), then the linked paths that exist; duplicates (same resolved path) are dropped, ids are `rollout-<folder slug>` with `-2`, `-3`… on collisions.
pub fn sources(home: &Path) -> Vec<(String, PathBuf)> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for base in rollout_dirs(home) {
        let Ok(rd) = std::fs::read_dir(&base) else { continue };
        let mut found: Vec<PathBuf> = rd.flatten().map(|e| e.path().join("STATUS.json")).filter(|p| p.is_file()).collect();
        found.sort();
        paths.extend(found);
    }
    paths.extend(extra_paths(home).into_iter().map(PathBuf::from).filter(|p| p.exists()));
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    let cwd = std::env::current_dir().unwrap_or_default();
    for p in paths {
        let rp = resolve_path(&p.to_string_lossy(), &cwd);
        if out.iter().any(|(_, q)| *q == rp) {
            continue;
        }
        let folder = rp.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let base = format!("rollout-{}", slug(&folder));
        let mut bid = base.clone();
        let mut n = 2;
        while out.iter().any(|(b, _)| *b == bid) {
            bid = format!("{base}-{n}");
            n += 1;
        }
        out.push((bid, rp));
    }
    out
}

/// Registers a STATUS.json outside the scanned folders (appended to `<home>/_rollouts.json` once) and returns its rollout id; fails with `cannot read <path>: <reason>` or `<path> is not a ledger STATUS.json (no 'units'/'unidades')`.
pub fn link(home: &Path, path: &str, cwd: &Path) -> Result<String> {
    let p = resolve_path(path, cwd);
    let data: Value = std::fs::read_to_string(&p)
        .map_err(|e| BoardError::Usage(format!("cannot read {}: {}", p.display(), py_io(&e, &p))))
        .and_then(|t| serde_json::from_str(&t).map_err(|e| BoardError::Usage(format!("cannot read {}: {e}", p.display()))))?;
    let ok = data.as_object().is_some_and(|o| o.contains_key("units") || o.contains_key("unidades"));
    if !ok {
        return Err(BoardError::Usage(format!("{} is not a ledger STATUS.json (no 'units'/'unidades')", p.display())));
    }
    let mut current = extra_paths(home);
    let ps = p.to_string_lossy().into_owned();
    if !current.contains(&ps) {
        current.push(ps);
        let text = dumps(&json!(current), Some(2), false) + "\n";
        crate::store::db::atomic_write(&home.join("_rollouts.json"), text.as_bytes())?;
    }
    sources(home).into_iter().find(|(_, sp)| *sp == p).map(|(b, _)| b).ok_or_else(|| BoardError::Io("rollout vanished".into()))
}

/// Returns an I/O error as Python prints it inside messages: `[Errno <n>] <message>: '<path>'`.
fn py_io(e: &std::io::Error, p: &Path) -> String {
    let msg = if e.kind() == std::io::ErrorKind::NotFound { "No such file or directory".to_string() } else { e.to_string() };
    format!("[Errno {}] {msg}: {}", e.raw_os_error().unwrap_or(0), py_repr(&p.to_string_lossy()))
}

impl RolloutBoard {
    /// Opens a rollout board by id; fails with `rollout board <repr> not found (devboard.py boards lists them)` or with a read error for a malformed ledger.
    pub fn open(home: &Path, bid: &str) -> Result<RolloutBoard> {
        let Some((_, path)) = sources(home).into_iter().find(|(b, _)| b == bid) else {
            return Err(BoardError::NotFound(format!("rollout board {} not found (devboard.py boards lists them)", py_repr(bid))));
        };
        let text = std::fs::read_to_string(&path)?;
        let data: Value = serde_json::from_str(&text).map_err(|e| BoardError::Io(format!("JSONDecodeError: {e}")))?;
        let empty = Map::new();
        let obj = data.as_object().unwrap_or(&empty);
        let meta_in = obj.get("meta").and_then(Value::as_object).cloned().unwrap_or_default();
        let units = get(obj, &["units", "unidades"]).and_then(Value::as_object).cloned().unwrap_or_default();
        for (k, u) in &units {
            if !u.is_object() {
                return Err(BoardError::Io(format!("AttributeError: unit {} is not an object", py_repr(k))));
            }
        }
        let phases: Vec<String> = get(&meta_in, &["phases", "fases"])
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let mut columns: Vec<String> = phases.clone();
        for u in units.values() {
            if let Some(f) = u.as_object().and_then(|u| get(u, &["phase", "fase"])).and_then(Value::as_str).filter(|f| !f.is_empty()) {
                if !columns.iter().any(|c| c == f) {
                    columns.push(f.to_string());
                }
            }
        }
        let mut cols = Map::new();
        for f in &columns {
            let label = f.replace('_', " ");
            let mut ch = label.chars();
            let cap = match ch.next() {
                Some(first) => first.to_uppercase().collect::<String>() + &ch.as_str().to_lowercase(),
                None => String::new(),
            };
            cols.insert(f.clone(), json!(cap));
        }
        let folder = path.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let title = get(&meta_in, &["project", "projeto"]).filter(|t| crate::model::py::truthy(Some(t))).cloned().unwrap_or(json!(folder));
        let mut meta = Map::new();
        meta.insert("id".into(), json!(bid));
        meta.insert("title".into(), title);
        meta.insert("repos".into(), json!([]));
        meta.insert("columns".into(), Value::Object(cols));
        meta.insert("source".into(), json!(path.to_string_lossy()));
        meta.insert("objective".into(), get(&meta_in, &["goal", "objetivo"]).cloned().unwrap_or(Value::Null));
        Ok(RolloutBoard { id: bid.to_string(), path, meta, units, phases })
    }

    /// Returns the unit ids sorted by code point.
    pub fn card_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.units.keys().cloned().collect();
        ids.sort();
        ids
    }

    /// Returns the card view of one unit: id = title = unit key, column = its phase (else the first phase), progress = phase index × 100 / (phases − 1) rounded half to even when the phase is known, status (default `pending`), started, tags from the status and the needs-human flag, blocked (blockers joined by `; `), situation (`k=v` pairs of the result, sorted), updated and an empty etag; fails with `unit <repr> not found in <repr>`.
    pub fn card(&self, cid: &str) -> Result<Map<String, Value>> {
        let Some(u) = self.units.get(cid).and_then(Value::as_object) else {
            return Err(BoardError::NotFound(format!("unit {} not found in {}", py_repr(cid), py_repr(&self.id))));
        };
        let phase = get(u, &["phase", "fase"])
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.phases.first().cloned().unwrap_or_default());
        let prog = match self.phases.iter().position(|p| *p == phase) {
            Some(i) if self.phases.len() > 1 => json!(round_half_even(i as f64 * 100.0 / (self.phases.len() - 1) as f64)),
            _ => Value::Null,
        };
        let status = u.get("status").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("pending").to_string();
        let mut tags: Vec<String> = match status.as_str() {
            "falhou" | "failed" => vec!["failed".into()],
            "revisar_humano" | "needs_human" => vec!["needs human".into()],
            "held" => vec!["held".into()],
            _ => vec![],
        };
        if crate::model::py::truthy(get(u, &["needs_human", "revisar_humano"])) && !tags.iter().any(|t| t == "needs human") {
            tags.push("needs human".into());
        }
        let blockers: Vec<String> = get(u, &["blockers", "bloqueios"])
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|b| b.as_str().map(str::to_string).unwrap_or_else(|| py_value_repr(b))).collect())
            .unwrap_or_default();
        let mut res: Vec<(String, String)> = get(u, &["result", "resultado"])
            .and_then(Value::as_object)
            .map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().map(str::to_string).unwrap_or_else(|| py_value_repr(v)))).collect())
            .unwrap_or_default();
        res.sort();
        let situation = res.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ");
        let mut c = Map::new();
        c.insert("id".into(), json!(cid));
        c.insert("title".into(), json!(cid));
        c.insert("column".into(), json!(phase));
        c.insert("progress".into(), prog);
        c.insert("progress_source".into(), json!("phase"));
        c.insert("status".into(), json!(status));
        c.insert("started".into(), json!(status != "pendente" && status != "pending"));
        c.insert("tags".into(), json!(tags));
        c.insert("blocked".into(), if blockers.is_empty() { Value::Null } else { json!(blockers.join("; ")) });
        c.insert("situation".into(), if situation.is_empty() { Value::Null } else { json!(situation) });
        c.insert("updated".into(), u.get("ts").cloned().unwrap_or(Value::Null));
        c.insert("etag".into(), json!(""));
        Ok(c)
    }

    /// Returns every unit's card view in id order.
    pub fn cards(&self) -> Result<Vec<Map<String, Value>>> {
        self.card_ids().iter().map(|c| self.card(c)).collect()
    }

    /// Returns one synthetic `state` event per unit ({ts or "", by: ledger, kind: state, card, seq: 0, note: `phase <phase> · <status>`}), newest first by (time, card), cut like a Python slice `[:limit]` (0 = all).
    pub fn history(&self, limit: i64) -> Vec<Map<String, Value>> {
        let mut evs: Vec<(f64, String, Map<String, Value>)> = self
            .units
            .iter()
            .map(|(cid, u)| {
                let u = u.as_object().cloned().unwrap_or_default();
                let ts = u.get("ts").and_then(Value::as_str).unwrap_or("").to_string();
                let phase = get(&u, &["phase", "fase"]).map(crate::cli::fmt::py_str).unwrap_or_else(|| "None".into());
                let status = u.get("status").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("pending");
                let mut e = Map::new();
                e.insert("ts".into(), json!(ts));
                e.insert("by".into(), json!("ledger"));
                e.insert("kind".into(), json!("state"));
                e.insert("card".into(), json!(cid));
                e.insert("seq".into(), json!(0));
                e.insert("note".into(), json!(format!("phase {phase} · {status}")));
                (parse_ts(&ts).unwrap_or(0.0), cid.clone(), e)
            })
            .collect();
        evs.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        py_head(evs.into_iter().map(|e| e.2).collect(), limit)
    }

    /// Returns a unit card view plus an empty `md`, its events, and empty messages and files.
    pub fn detail(&self, cid: &str) -> Result<Map<String, Value>> {
        let mut v = self.card(cid)?;
        let evs: Vec<Value> = self.history(0).into_iter().filter(|e| e.get("card").and_then(Value::as_str) == Some(cid)).map(Value::Object).collect();
        v.insert("md".into(), json!(""));
        v.insert("events".into(), Value::Array(evs));
        v.insert("messages".into(), json!([]));
        v.insert("files".into(), json!([]));
        Ok(v)
    }

    /// Returns the units that are blocked or carry a tag.
    pub fn pending(&self) -> Result<Vec<Map<String, Value>>> {
        Ok(self.cards()?.into_iter().filter(|c| crate::model::py::truthy(c.get("blocked")) || crate::model::py::truthy(c.get("tags"))).collect())
    }

    /// Returns the change token of the ledger file: `<mtime_ns hex>-<size hex>`.
    pub fn rev(&self) -> Result<String> {
        let m = std::fs::metadata(&self.path)?;
        let ns = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
        Ok(format!("{ns:x}-{:x}", m.len()))
    }
}
