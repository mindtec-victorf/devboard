use crate::error::Result;
use crate::store::db::{sql_err, Db};
use std::path::Path;

/// Writes the database as devboard 0.7 files under `to`: `<board>/board.json`, `<board>/cards/<card>.json` and `<card>.jsonl` (the history lines byte for byte), and `_archive.jsonl`; with `copy_text` the card texts, `card.md.tmpl`, attachment copies and `_rollouts.json` are copied from the data root too. Returns the number of boards written.
pub fn export_files(db: &Db, to: &Path, copy_text: bool) -> Result<usize> {
    let home = db.home.clone();
    let mut st = db.conn.prepare("SELECT id, meta_json FROM boards ORDER BY id").map_err(sql_err)?;
    let boards: Vec<(String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql_err)?.flatten().collect();
    for (bid, meta) in &boards {
        let dir = to.join(bid);
        std::fs::create_dir_all(dir.join("cards"))?;
        std::fs::write(dir.join("board.json"), meta)?;
        let mut st = db.conn.prepare("SELECT id, json FROM cards WHERE board = ?1").map_err(sql_err)?;
        let cards: Vec<(String, String)> = st.query_map([bid], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql_err)?.flatten().collect();
        for (cid, json) in &cards {
            std::fs::write(dir.join("cards").join(format!("{cid}.json")), json)?;
        }
        let mut st = db.conn.prepare("SELECT card, line FROM events WHERE board = ?1 AND card <> '' ORDER BY seq").map_err(sql_err)?;
        let mut by_card: Vec<(String, String)> = Vec::new();
        for (card, line) in st.query_map([bid], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(sql_err)?.flatten() {
            match by_card.iter_mut().find(|(c, _)| *c == card) {
                Some((_, text)) => {
                    text.push_str(&line);
                    text.push('\n');
                }
                None => by_card.push((card, format!("{line}\n"))),
            }
        }
        for (card, text) in by_card {
            std::fs::write(dir.join("cards").join(format!("{card}.jsonl")), text)?;
        }
        if copy_text && to != home {
            copy_tree(&home.join(bid), &dir)?;
        }
    }
    let mut st = db.conn.prepare("SELECT line FROM archive_log ORDER BY seq").map_err(sql_err)?;
    let lines: Vec<String> = st.query_map([], |r| r.get::<_, String>(0)).map_err(sql_err)?.flatten().collect();
    if !lines.is_empty() {
        std::fs::create_dir_all(to)?;
        std::fs::write(to.join("_archive.jsonl"), lines.iter().map(|l| format!("{l}\n")).collect::<String>())?;
    }
    if copy_text && to != home && home.join("_rollouts.json").is_file() {
        std::fs::copy(home.join("_rollouts.json"), to.join("_rollouts.json"))?;
    }
    Ok(boards.len())
}

/// Copies the card texts (`cards/*.md`), `card.md.tmpl` and the `files/` folder of one board from the data root into an export folder, leaving files that already exist there alone.
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    let mut stack = vec![from.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let rel = p.strip_prefix(from).unwrap_or(&p).to_path_buf();
            let name = rel.to_string_lossy().replace('\\', "/");
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let wanted = name == "card.md.tmpl" || (name.starts_with("cards/") && name.ends_with(".md")) || name.starts_with("files/");
            let dest = to.join(&rel);
            if wanted && !dest.exists() {
                std::fs::create_dir_all(dest.parent().unwrap_or(to))?;
                std::fs::copy(&p, &dest)?;
            }
        }
    }
    Ok(())
}

/// Recomputes the message, claim and attachment projections from the full history and returns how many events were replayed.
pub fn rebuild(db: &mut Db) -> Result<usize> {
    db.write(|ctx| {
        ctx.tx.execute_batch("DELETE FROM messages; DELETE FROM claims; DELETE FROM files;").map_err(sql_err)?;
        let mut st = ctx.tx.prepare("SELECT board, card, line FROM events WHERE card <> '' ORDER BY seq").map_err(sql_err)?;
        let rows: Vec<(String, String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(sql_err)?.flatten().collect();
        drop(st);
        for (board, card, line) in &rows {
            if let Ok(serde_json::Value::Object(ev)) = serde_json::from_str(line) {
                crate::store::board::project(&ctx.tx, board, card, &ev)?;
            }
        }
        Ok(rows.len())
    })
}
