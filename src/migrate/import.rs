use crate::error::Result;
use crate::model::ids::is_id;
use crate::store::board::insert_event;
use crate::store::db::{sql_err, Db};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use std::fs::File;
use std::path::{Path, PathBuf};

pub const LEGACY: &str = "_legacy-0.x";

#[derive(Debug, Default)]
pub struct ImportReport {
    pub boards: usize,
    pub cards: usize,
    pub events: usize,
    pub torn: usize,
    pub conflicts: usize,
    pub moved: Vec<PathBuf>,
}

/// Returns the board folders of a data root written by devboard 0.x: folders with a valid id holding a `board.json` or card `.json`/`.jsonl` files, sorted by name.
fn board_dirs(home: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(home) else { return vec![] };
    let mut out: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            is_id(&name).then_some((name, e.path()))
        })
        .filter(|(_, p)| p.join("board.json").is_file() || !legacy_card_files(p).is_empty())
        .collect();
    out.sort();
    out
}

/// Returns the 0.x card files of a board folder (`cards/<id>.json` and `cards/<id>.jsonl` with a valid id), sorted.
fn legacy_card_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir.join("cards")) else { return vec![] };
    let mut out: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match name.rsplit_once('.') {
                Some((stem, "json" | "jsonl")) => is_id(stem),
                _ => false,
            }
        })
        .collect();
    out.sort();
    out
}

/// Returns whether a data root holds files written by devboard 0.x that the database does not have yet: a board folder with `board.json` or card `.json`/`.jsonl` files, or `_archive.jsonl`.
pub fn has_legacy(home: &Path) -> bool {
    home.join("_archive.jsonl").is_file() || !board_dirs(home).is_empty()
}

/// Returns the lines of a 0.x `.jsonl` file split on `\n`, each kept byte for byte (a Windows `\r` stays, JSON readers treat it as whitespace), the empty piece after the last newline dropped.
fn jsonl_lines(path: &Path) -> Vec<String> {
    let text = String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).into_owned();
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

/// Returns the history lines a card already has in the database, in order.
fn db_lines(conn: &Connection, board: &str, card: &str) -> Result<Vec<String>> {
    let mut st = conn.prepare_cached("SELECT line FROM events WHERE board = ?1 AND card = ?2 ORDER BY seq").map_err(sql_err)?;
    let rows = st.query_map(params![board, card], |r| r.get::<_, String>(0)).map_err(sql_err)?;
    Ok(rows.flatten().collect())
}

/// Inserts history lines of a card (unreadable lines are counted and reported as `cards/<card>.jsonl:<line number>: unreadable event line`, numbered from `first_number`) and returns (events inserted, torn line reports).
fn insert_lines(conn: &Connection, board: &str, card: &str, lines: &[String], first_number: usize) -> Result<(usize, Vec<String>)> {
    let mut n = 0;
    let mut torn = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        match serde_json::from_str::<Value>(line) {
            Ok(Value::Object(ev)) => {
                insert_event(conn, board, card, &ev, Some(line))?;
                n += 1;
            }
            _ => torn.push(format!("cards/{card}.jsonl:{}: unreadable event line", first_number + i)),
        }
    }
    Ok((n, torn))
}

/// Appends report lines under a meta key (one per line, existing lines kept).
fn add_meta_lines(conn: &Connection, key: &str, lines: &[String]) -> Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    let old: Option<String> = conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional().map_err(sql_err)?;
    let mut all: Vec<String> = old.map(|o| o.lines().map(str::to_string).collect()).unwrap_or_default();
    all.extend(lines.iter().cloned());
    conn.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)", params![key, all.join("\n")]).map_err(sql_err)?;
    Ok(())
}

/// Takes the 0.x per-board write locks (`<board>/.lock`) so a running devboard 0.x waits while its files are imported.
fn lock_boards(home: &Path) -> Vec<File> {
    board_dirs(home)
        .into_iter()
        .filter_map(|(_, d)| {
            let f = std::fs::OpenOptions::new().create(true).append(true).open(d.join(".lock")).ok()?;
            f.lock().ok()?;
            Some(f)
        })
        .collect()
}

/// Imports every 0.x file of a data root into the open connection: new boards with their cards and history, new cards and new history lines of known cards (a history that only extends what the database has), and archive records not imported yet. A board.json for a board already in the database, or a history that diverges from it, is moved to `_legacy-0.x/conflicts/` and reported by `validate`. Returns the report with the files to move once the transaction commits.
pub fn import_into(conn: &Connection, home: &Path) -> Result<ImportReport> {
    let mut rep = ImportReport::default();
    for (bid, dir) in board_dirs(home) {
        let known: bool = conn.query_row("SELECT 1 FROM boards WHERE id = ?1", [&bid], |_| Ok(true)).optional().map_err(sql_err)?.unwrap_or(false);
        let meta_file = dir.join("board.json");
        let mut torn_lines = Vec::new();
        let mut conflict_lines = Vec::new();
        if meta_file.is_file() {
            if known {
                conflict_lines.push(conflict(home, &meta_file, "board already in the database; not imported")?);
                rep.conflicts += 1;
            } else {
                let text = std::fs::read_to_string(&meta_file)?;
                conn.execute("INSERT INTO boards (id, meta_json) VALUES (?1, ?2)", params![bid, text]).map_err(sql_err)?;
                rep.boards += 1;
                rep.moved.push(meta_file.clone());
            }
        } else if !known {
            continue;
        }
        let files = legacy_card_files(&dir);
        let mut stems: Vec<String> = files.iter().filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned())).collect();
        stems.dedup();
        for cid in stems {
            let json_path = dir.join("cards").join(format!("{cid}.json"));
            let jsonl_path = dir.join("cards").join(format!("{cid}.jsonl"));
            let file_lines = if jsonl_path.is_file() { jsonl_lines(&jsonl_path) } else { vec![] };
            let have = db_lines(conn, &bid, &cid)?;
            let row: Option<String> = conn.query_row("SELECT json FROM cards WHERE board = ?1 AND id = ?2", params![bid, cid], |r| r.get(0)).optional().map_err(sql_err)?;
            let extends = file_lines.len() >= have.len() && file_lines[..have.len()] == have[..];
            let stale = have.len() > file_lines.len() && have[..file_lines.len()] == file_lines[..];
            if !(extends || stale) {
                for p in [&json_path, &jsonl_path] {
                    if p.is_file() {
                        conflict_lines.push(conflict(home, p, "history differs from the database; not imported")?);
                        rep.conflicts += 1;
                    }
                }
                continue;
            }
            if extends {
                let (n, torn) = insert_lines(conn, &bid, &cid, &file_lines[have.len()..], have.len() + 1)?;
                rep.events += n;
                rep.torn += torn.len();
                torn_lines.extend(torn);
                if json_path.is_file() {
                    let text = std::fs::read_to_string(&json_path)?;
                    let updated = serde_json::from_str::<Value>(&text).ok().and_then(|v| v.get("updated").and_then(Value::as_str).map(str::to_string));
                    conn.execute("INSERT OR REPLACE INTO cards (board, id, json, updated) VALUES (?1, ?2, ?3, ?4)", params![bid, cid, text, updated]).map_err(sql_err)?;
                    let md_path = dir.join("cards").join(format!("{cid}.md"));
                    if let (Some((mtime, size)), Ok(md)) = (crate::store::board::file_stamp(&md_path), std::fs::read(&md_path)) {
                        conn.execute(
                            "INSERT OR REPLACE INTO md_cache (board, card, mtime_ns, size, text) VALUES (?1, ?2, ?3, ?4, ?5)",
                            params![bid, cid, mtime, size, md],
                        )
                        .map_err(sql_err)?;
                    }
                    if row.is_none() {
                        rep.cards += 1;
                    }
                }
            }
            for p in [json_path, jsonl_path] {
                if p.is_file() {
                    rep.moved.push(p);
                }
            }
        }
        add_meta_lines(conn, &format!("torn:{bid}"), &torn_lines)?;
        add_meta_lines(conn, &format!("conflicts:{bid}"), &conflict_lines)?;
    }
    let archive = home.join("_archive.jsonl");
    if archive.is_file() {
        let mut st = conn.prepare("SELECT line FROM archive_log").map_err(sql_err)?;
        let have: Vec<String> = st.query_map([], |r| r.get::<_, String>(0)).map_err(sql_err)?.flatten().collect();
        for line in jsonl_lines(&archive) {
            if !line.trim().is_empty() && !have.contains(&line) {
                conn.execute("INSERT INTO archive_log (line) VALUES (?1)", [line]).map_err(sql_err)?;
            }
        }
        rep.moved.push(archive);
    }
    Ok(rep)
}

/// Moves a conflicting 0.x file to `<home>/_legacy-0.x/conflicts/<same relative path>` and returns the report line `_legacy-0.x/conflicts/<path>: <why>`.
fn conflict(home: &Path, p: &Path, why: &str) -> Result<String> {
    let rel = p.strip_prefix(home).unwrap_or(p);
    let dest = home.join(LEGACY).join("conflicts").join(rel);
    std::fs::create_dir_all(dest.parent().unwrap_or(home))?;
    std::fs::rename(p, &dest)?;
    Ok(format!("{LEGACY}/conflicts/{}: {why}", rel.to_string_lossy().replace('\\', "/")))
}

/// Moves imported 0.x files into `<home>/_legacy-0.x/<timestamp>/` keeping their paths relative to the data root, and returns that folder.
fn move_legacy(home: &Path, files: &[PathBuf]) -> Result<PathBuf> {
    let stamp = chrono::Local::now().format("%Y%m%dT%H%M%S").to_string();
    let mut dest = home.join(LEGACY).join(&stamp);
    let mut k = 2;
    while dest.exists() {
        dest = home.join(LEGACY).join(format!("{stamp}-{k}"));
        k += 1;
    }
    for f in files {
        let rel = f.strip_prefix(home).unwrap_or(f);
        let to = dest.join(rel);
        std::fs::create_dir_all(to.parent().unwrap_or(&dest))?;
        std::fs::rename(f, &to)?;
    }
    Ok(dest)
}

/// Imports the 0.x files of the data root into the database in one transaction (holding the 0.x board locks), then moves them into `_legacy-0.x/<timestamp>/`; returns the one-line report to print on stderr, or None when there was nothing to import. `fresh` selects the wording of a first migration.
pub fn import_home(db: &mut Db, fresh: bool) -> Result<Option<String>> {
    let home = db.home.clone();
    if !has_legacy(&home) {
        return Ok(None);
    }
    let _locks = lock_boards(&home);
    let rep = db.write(|ctx| import_into(&ctx.tx, &home))?;
    let dir = if rep.moved.is_empty() { home.join(LEGACY) } else { move_legacy(&home, &rep.moved)? };
    let what = format!("{} boards, {} cards, {} events", rep.boards, rep.cards, rep.events);
    let mut msg = if fresh {
        format!("migrated {what} from 0.x ({} unreadable lines skipped); old files kept in {}", rep.torn, dir.display())
    } else {
        format!("imported files written by devboard 0.x: {what}; old files kept in {}", dir.display())
    };
    if rep.conflicts > 0 {
        msg.push_str(&format!("; {} conflicting file(s) kept in {} (see validate)", rep.conflicts, home.join(LEGACY).join("conflicts").display()));
    }
    Ok(Some(msg))
}

/// Returns what a migration would import, without writing anything: `would migrate <B> boards, <C> cards, <E> events from 0.x (<T> unreadable lines skipped)`.
pub fn dry_run(home: &Path) -> Result<String> {
    let db = Db::empty(home)?;
    let rep = import_into(&db.conn, home)?;
    Ok(format!("would migrate {} boards, {} cards, {} events from 0.x ({} unreadable lines skipped)", rep.boards, rep.cards, rep.events, rep.torn))
}

/// Returns a read-only in-memory view of a data root that devboard 0.x wrote and 1.0 has not migrated yet, without moving or writing any file (a fresh database has no conflicts, so nothing is moved).
pub fn read_legacy(home: &Path) -> Result<Db> {
    let db = Db::empty(home)?;
    import_into(&db.conn, home)?;
    Ok(db)
}
