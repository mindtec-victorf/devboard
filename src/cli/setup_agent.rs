use crate::error::Result;
use std::path::{Path, PathBuf};

pub const START: &str = "<!-- devboard:start -->";
pub const END: &str = "<!-- devboard:end -->";
const CURSOR_HEAD: &str = "---\ndescription: devboard — the project board (inbox first, then summary; write only through the CLI)\nalwaysApply: true\n---\n\n";

/// Returns the instruction block written for other agents, between the devboard markers and ending with a newline; its last line names `cli` as the command to use when `devboard` is not on the PATH.
pub fn snippet(cli: &str) -> String {
    format!(
        "{START}
## devboard — the project board

This machine tracks development work with devboard (https://github.com/mindtec-victorf/devboard).
In any folder that has a board, follow this round:

1. Pick one name for the session and export it: `export DEVBOARD_AGENT=<tool>-<role>` (e.g. `codex-tests`).
2. Run `devboard hint`. If it prints a board, run `devboard inbox` and answer every message with
   `devboard reply <card> <n> \"what you did\"` before anything else.
3. Run `devboard summary` and `devboard who`. Work only on a card nobody holds:
   `devboard claim <card> --note \"what you will do\"` (claim again to renew; claims expire after 2 h).
4. Record as you go, one command per fact: `note`, `check`, `attach`, `set --next/--situation/--wait`.
   Never read or edit the board files; many changes go in one `apply` file. Need the person (a decision,
   a credential, a manual test)? `devboard ask <card> \"question\"`; their answer comes back on the card.
   Leave cards `--for agent:<other-name>` to that agent.
5. When you stop: `devboard release <card> --note \"done / next / watch out\"`. `devboard --help` lists everything.

If `devboard` is not on the PATH, use `{cli}` instead.
{END}
"
    )
}

/// Returns where an agent's instructions go: `~/.codex/AGENTS.md` and `~/.gemini/GEMINI.md` (global), or `.cursor/rules/devboard.mdc`, `.github/copilot-instructions.md` and `AGENTS.md` under the project folder.
pub fn target_path(agent: &str, home: &Path, project: &Path) -> PathBuf {
    match agent {
        "codex" => home.join(".codex/AGENTS.md"),
        "gemini" => home.join(".gemini/GEMINI.md"),
        "cursor" => project.join(".cursor/rules/devboard.mdc"),
        "copilot" => project.join(".github/copilot-instructions.md"),
        _ => project.join("AGENTS.md"),
    }
}

/// Returns `existing` with the marked block replaced by `block` when both markers are present (the text around it kept), else with `block` appended after one blank line (or alone when `existing` is blank).
pub fn merge(existing: &str, block: &str) -> String {
    if let (Some(s), Some(_)) = (existing.find(START), existing.find(END)) {
        let head = &existing[..s];
        let rest = &existing[s + START.len()..];
        let tail = rest.split_once(END).map(|(_, t)| t).unwrap_or("");
        return format!("{head}{}{tail}", block.trim_end_matches('\n'));
    }
    if existing.trim().is_empty() {
        block.to_string()
    } else {
        format!("{}\n\n{block}", existing.trim_end_matches('\n'))
    }
}

/// Writes an agent's instructions (Cursor: the rule file is replaced by its header plus the block; others: merged into the file) and returns the path written.
pub fn setup(agent: &str, home: &Path, project: &Path, cli: &str) -> Result<PathBuf> {
    let path = target_path(agent, home, project);
    let block = snippet(cli);
    let text = if agent == "cursor" {
        format!("{CURSOR_HEAD}{block}")
    } else {
        merge(&std::fs::read_to_string(&path).unwrap_or_default(), &block)
    };
    std::fs::create_dir_all(path.parent().unwrap_or(project))?;
    std::fs::write(&path, text)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_replaces_block_and_keeps_text() {
        let first = merge("# Mine\n\nkeep me\n", &snippet("x"));
        assert!(first.starts_with("# Mine\n\nkeep me\n\n<!-- devboard:start -->"));
        let again = merge(&format!("{first}after\n"), &snippet("y"));
        assert_eq!(again.matches(START).count(), 1);
        assert!(again.contains("use `y` instead") && again.ends_with("<!-- devboard:end -->\nafter\n"));
    }
}
