use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

use crate::error::{BoardError, Result};
use crate::store::board::Board;
use crate::store::db::Db;

/// Returns the request an agent gets for card `card` of board `board`: read the card, claim it and work on it.
pub fn prompt(board: &str, card: &str) -> String {
    format!("Take card {card} on the {board} board: read it with devboard show {card} --board {board}, claim it and work on it.")
}

/// Returns the agent command: `DEVBOARD_AGENT_CMD` split on whitespace when set and not blank, else `claude`.
pub fn agent_cmd() -> Vec<String> {
    let v = std::env::var("DEVBOARD_AGENT_CMD").unwrap_or_default();
    let parts: Vec<String> = v.split_whitespace().map(str::to_string).collect();
    if parts.is_empty() { vec!["claude".into()] } else { parts }
}

/// Returns, in the order to try, the command lines that open a new terminal window in `dir` running `cmd` followed by `prompt` as one argument: on Windows Windows Terminal (`wt -d <dir> cmd /k ...`) then a console window (`cmd /c start "" /D <dir> cmd /k ...`); on macOS Terminal through `osascript`; elsewhere `x-terminal-emulator -e` (run with `dir` as working folder). `prompt` must hold no `"`, `;`, `&`, `|`, `<`, `>` or `^`, which those shells would read.
pub fn terminals(dir: &Path, cmd: &[String], prompt: &str) -> Vec<Vec<String>> {
    let d = dir.to_string_lossy().into_owned();
    let mut run: Vec<String> = cmd.to_vec();
    run.push(prompt.to_string());
    if cfg!(windows) {
        let mut wt = vec!["wt".into(), "-d".into(), d.clone(), "cmd".into(), "/k".into()];
        wt.extend(run.iter().cloned());
        let mut start = vec!["cmd".into(), "/c".into(), "start".into(), String::new(), "/D".into(), d, "cmd".into(), "/k".into()];
        start.extend(run);
        vec![wt, start]
    } else if cfg!(target_os = "macos") {
        let q = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
        let line = format!("cd {} && {}", q(&d), run.iter().map(|a| q(a)).collect::<Vec<_>>().join(" "));
        let script = format!("tell application \"Terminal\" to do script \"{}\"", line.replace('\\', "\\\\").replace('"', "\\\""));
        vec![vec!["osascript".into(), "-e".into(), script, "-e".into(), "tell application \"Terminal\" to activate".into()]]
    } else {
        let mut x = vec!["x-terminal-emulator".into(), "-e".into()];
        x.extend(run);
        vec![x]
    }
}

/// Returns whether `s` is a non-empty id made of ASCII letters, digits, `-`, `_` and `.` only.
fn plain(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Opens a terminal window running the agent (`agent_cmd`) on card `card` of regular board `board`, in the board's first repository folder that exists. Returns (202, {dir, prompt}) when a terminal started; (400, {error}) for ids outside letters, digits, `-`, `_` and `.`; (409, {error}) when the board has no existing repository folder; (500, {error}) when no terminal program could start; `NotFound` for an unknown board or card.
pub fn launch(home: &Path, board: &str, card: &str) -> Result<(u16, Value)> {
    if !plain(board) || !plain(card) {
        return Ok((400, json!({"error": "board and card ids must be letters, digits, -, _ or ."})));
    }
    let Some(db) = Db::open_ro(home)? else { return Err(BoardError::NotFound(format!("board {board} not found"))) };
    let b = Board::open(&db.conn, &db.home, board)?;
    b.read_card(&db.conn, card)?;
    let repos = b.meta.get("repos").and_then(Value::as_array).cloned().unwrap_or_default();
    let Some(dir) = repos.iter().filter_map(Value::as_str).map(PathBuf::from).find(|p| p.is_dir()) else {
        return Ok((409, json!({"error": format!("board {board} has no repository folder on this machine")})));
    };
    let text = prompt(board, card);
    for line in terminals(&dir, &agent_cmd(), &text) {
        if Command::new(&line[0]).args(&line[1..]).current_dir(&dir).spawn().is_ok() {
            return Ok((202, json!({"dir": dir.to_string_lossy(), "prompt": text})));
        }
    }
    Ok((500, json!({"error": "no terminal program could start"})))
}
