mod error;

use clap::Parser;

const ABOUT: &str = "devboard.py — local project board (cards + checklist + history) for agents and humans.

Data: $DEVBOARD_HOME/<board>/ (default ~/.devboard). Never inside a repo.
The board is found from --board, or from the current folder (board.json \"repos\").
Exit codes: 0 ok · 1 findings (validate/audit) · 2 usage error · 3 conflict.
Run `devboard.py <command> --help` for the flags of each command.";

#[derive(Parser)]
#[command(name = "devboard.py", about = ABOUT, disable_version_flag = true)]
struct Cli {}

/// Parses the command line (printing help and exiting 0 for `--help`, exiting 2 on a usage error) and runs the command; a `BoardError` is printed to stderr and becomes the exit code.
fn main() {
    let _cli = Cli::parse();
}
