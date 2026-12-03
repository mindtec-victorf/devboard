use std::path::Path;

use devboard::agent::{prompt, terminals};

#[test]
fn prompt_names_the_card_and_holds_no_shell_characters() {
    let p = prompt("anyboard", "11");
    assert_eq!(p, "Take card 11 on the anyboard board: read it with devboard show 11 --board anyboard, claim it and work on it.");
    assert!(!p.chars().any(|c| "\";&|<>^".contains(c)));
}

#[test]
fn terminals_run_the_agent_with_the_prompt_as_last_argument() {
    let lines = terminals(Path::new("/w/my repo"), &["claude".into(), "--x".into()], "do it");
    assert!(!lines.is_empty());
    if cfg!(windows) {
        assert_eq!(lines[0], ["wt", "-d", "/w/my repo", "cmd", "/k", "claude", "--x", "do it"]);
        assert_eq!(lines[1], ["cmd", "/c", "start", "", "/D", "/w/my repo", "cmd", "/k", "claude", "--x", "do it"]);
    } else if cfg!(target_os = "macos") {
        assert_eq!(lines[0][0], "osascript");
        assert!(lines[0][2].contains("cd '/w/my repo' && 'claude' '--x' 'do it'"));
    } else {
        assert_eq!(lines[0], ["x-terminal-emulator", "-e", "claude", "--x", "do it"]);
    }
}
