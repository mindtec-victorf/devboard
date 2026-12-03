use clap::{Args, Parser, Subcommand};

pub const ABOUT: &str = "devboard.py — local project board (cards + checklist + history) for agents and humans.

Data: $DEVBOARD_HOME/<board>/ (default ~/.devboard). Never inside a repo.
The board is found from --board, or from the current folder (board.json \"repos\").
Exit codes: 0 ok · 1 findings (validate/audit) · 2 usage error · 3 conflict.
Run `devboard.py <command> --help` for the flags of each command.";

#[derive(Parser, Debug)]
#[command(name = "devboard.py", about = ABOUT, disable_version_flag = true)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Args, Debug, Clone)]
pub struct Common {
    #[arg(long, help = "board id (default: found from the current folder)")]
    pub board: Option<String>,
    #[arg(long, help = "who writes (default: $DEVBOARD_AGENT, else agent)")]
    pub by: Option<String>,
    #[arg(long, help = "machine-readable output")]
    pub json: bool,
}

#[derive(Args, Debug, Clone, Default)]
pub struct Fields {
    #[arg(long, help = "0-100 (refused when the card has a checklist)", allow_negative_numbers = true)]
    pub progress: Option<i64>,
    #[arg(long, help = "mark as started")]
    pub start: bool,
    #[arg(long, value_name = "TEXT", conflicts_with = "unblock")]
    pub block: Option<String>,
    #[arg(long)]
    pub unblock: bool,
    #[arg(long, value_name = "TEXT", help = "waiting on a third party", conflicts_with = "unwait")]
    pub wait: Option<String>,
    #[arg(long)]
    pub unwait: bool,
    #[arg(long = "for", alias = "para", value_name = "WHO", conflicts_with = "unassign",
          help = "who the card is for: user, agent, agent:<name>, agent@<repo>, agent:<name>@<repo>")]
    pub assignee: Option<String>,
    #[arg(long, help = "the card is for nobody in particular")]
    pub unassign: bool,
    #[arg(long, conflicts_with = "no_priority", allow_negative_numbers = true)]
    pub priority: Option<i64>,
    #[arg(long)]
    pub no_priority: bool,
    #[arg(long)]
    pub tag: Vec<String>,
    #[arg(long)]
    pub untag: Vec<String>,
    #[arg(long)]
    pub estimate: Option<String>,
    #[arg(long, help = "time spent so far, such as 12h37 or 3d")]
    pub spent: Option<String>,
    #[arg(long, help = "YYYY-MM-DD")]
    pub due: Option<String>,
    #[arg(long)]
    pub situation: Option<String>,
    #[arg(long, help = "the next action (what makes the card delegable)")]
    pub next: Option<String>,
    #[arg(long, value_parser = ["todo", "blocked", "doing", "final", "done", "auto"], help = "pin the column (auto = derived again)")]
    pub status: Option<String>,
}

#[derive(Subcommand, Debug)]
pub enum Cmd {
    #[command(about = "list boards, rollouts included (archived ones with --all)")]
    Boards { #[command(flatten)] c: Common, #[arg(long, help = "include archived boards")] all: bool },
    #[command(about = "hide a board from the page, boards and the session hint (data stays)")]
    Archive { #[command(flatten)] c: Common, id: String },
    #[command(about = "bring an archived board back")]
    Unarchive { #[command(flatten)] c: Common, id: String },
    #[command(about = "create a board")]
    Init {
        #[command(flatten)] c: Common,
        id: String,
        #[arg(long)] title: String,
        #[arg(long, help = "folder linked to the board (repeatable)")] repo: Vec<String>,
        #[arg(long, help = "board template from templates/boards/ (default: stages)")] template: Option<String>,
    },
    #[command(about = "create a card")]
    Add {
        #[command(flatten)] c: Common,
        card: String,
        #[arg(long)] title: String,
        #[arg(long, help = "initial .md (default: the board's card template)")] md_file: Option<String>,
        #[command(flatten)] f: Fields,
    },
    #[command(about = "change card fields")]
    Set {
        #[command(flatten)] c: Common,
        card: String,
        #[arg(long)] title: Option<String>,
        #[arg(long)] note: Option<String>,
        #[command(flatten)] f: Fields,
    },
    #[command(about = "log a milestone on a card")]
    Note { #[command(flatten)] c: Common, card: String, text: String },
    #[command(about = "tick checklist item N (1-based)")]
    Check {
        #[command(flatten)] c: Common,
        card: String,
        #[arg(allow_negative_numbers = true)] item: i64,
        #[arg(long, help = "untick instead")] undo: bool,
    },
    #[command(about = "one line per card")]
    Summary { #[command(flatten)] c: Common, #[arg(long)] column: Option<String>, #[arg(long)] watch: bool },
    #[command(about = "card + .md + last events")]
    Show {
        #[command(flatten)] c: Common,
        card: String,
        #[arg(long, default_value_t = 5, allow_negative_numbers = true, help = "how many events (0 = all)")] events: i64,
    },
    #[command(about = "board timeline, newest first")]
    History { #[command(flatten)] c: Common, #[arg(long, default_value_t = 30, allow_negative_numbers = true)] limit: i64 },
    #[command(about = "blocked and waiting cards")]
    Pending { #[command(flatten)] c: Common },
    #[command(about = "check files and schema (exit 1 on problems)")]
    Validate { #[command(flatten)] c: Common },
    #[command(about = "replay history vs files (exit 1 on drift)")]
    Audit { #[command(flatten)] c: Common },
    #[command(about = "run a batch of ops from a JSON file")]
    Apply { #[command(flatten)] c: Common, file: String, #[arg(long)] dry_run: bool },
    #[command(about = "tell other agents you are working on a card (renew by claiming again)")]
    Claim {
        #[command(flatten)] c: Common,
        card: String,
        #[arg(long = "as", help = "your agent name (default: $DEVBOARD_AGENT)")] as_: Option<String>,
        #[arg(long, default_value = "2h", help = "how long the claim lasts: 30m, 2h, 1d (default 2h)")] ttl: String,
        #[arg(long, help = "what you are doing, for the others")] note: Option<String>,
        #[arg(long, help = "take over another agent's active claim (logged)")] force: bool,
    },
    #[command(about = "drop your claim on a card")]
    Release {
        #[command(flatten)] c: Common,
        card: String,
        #[arg(long = "as", help = "your agent name (default: $DEVBOARD_AGENT)")] as_: Option<String>,
        #[arg(long, help = "handoff note for whoever picks it up")] note: Option<String>,
    },
    #[command(about = "active claims: which agent works on which card")]
    Who { #[command(flatten)] c: Common },
    #[command(about = "move a card to a column (leaving blocked clears the reason)")]
    Move {
        #[command(flatten)] c: Common,
        card: String,
        #[arg(value_parser = ["todo", "blocked", "doing", "final", "done"])] status: String,
        #[arg(long, allow_negative_numbers = true, help = "place in the column (lower goes first); in the same column only the place changes")] rank: Option<f64>,
    },
    #[command(about = "messages the humans left for the agent (read at the start of a round)")]
    Inbox { #[command(flatten)] c: Common, #[arg(long)] watch: bool },
    #[command(about = "find cards across boards (for:user is:blocked tag:x p:1 col:doing claimed:<agent> board:<id> has:files, plus free text)")]
    Search { #[command(flatten)] c: Common, query: String },
    #[command(about = "ask the user for something; the card is for the user until they answer")]
    Ask { #[command(flatten)] c: Common, card: String, text: String },
    #[command(about = "requests the agents left for the user (--all: every board)")]
    Requests { #[command(flatten)] c: Common, #[arg(long, help = "across all boards (the automatic 'user' board)")] all: bool },
    #[command(about = "answer message N of a card (the first answer closes it; later ones continue its thread)")]
    Reply { #[command(flatten)] c: Common, card: String, #[arg(allow_negative_numbers = true)] n: i64, text: String },
    #[command(about = "attach a file to a card (copied; --link keeps it in place)")]
    Attach {
        #[command(flatten)] c: Common,
        card: String,
        path: String,
        #[arg(long, help = "reference the file in place (live PRD, big video)")] link: bool,
    },
    #[command(about = "remove an attachment")]
    Detach { #[command(flatten)] c: Common, card: String, name: String },
    #[command(about = "list a card's attachments")]
    Files { #[command(flatten)] c: Common, card: String },
    #[command(name = "link-card", about = "show cards of other boards on this one (a delivery board); writes go to the source")]
    LinkCard { #[command(flatten)] c: Common, #[arg(required = true, value_name = "BOARD/CARD")] refs: Vec<String> },
    #[command(name = "unlink-card", about = "stop showing a linked card (the source card stays)")]
    UnlinkCard { #[command(flatten)] c: Common, #[arg(required = true, value_name = "BOARD/CARD")] refs: Vec<String> },
    #[command(name = "link-rollout", about = "show a STATUS.json outside the rollout folders ($DEVBOARD_ROLLOUTS)")]
    LinkRollout { #[command(flatten)] c: Common, path: String },
    #[command(about = "import a devboard 0.x data folder into the database (runs on its own when needed)")]
    Migrate { #[command(flatten)] c: Common, #[arg(long, help = "show what would be imported, write nothing")] dry_run: bool },
    #[command(about = "write the boards as devboard 0.7 files (to go back to 0.7, or for a backup)")]
    Export {
        #[command(flatten)] c: Common,
        #[arg(long, value_parser = ["files"], default_value = "files")] format: String,
        #[arg(long, help = "folder to write into (default: the data folder itself, which moves the database aside)")] to: Option<String>,
        #[arg(long, help = "do not ask before writing into the data folder")] yes: bool,
    },
    #[command(about = "back up every board as text into a git folder (--to sets it, --off stops; the page and the app keep it current)")]
    Backup {
        #[command(flatten)] c: Common,
        #[arg(long, help = "git folder to back up into (created and git-initialised when needed)")] to: Option<String>,
        #[arg(long, help = "stop backing up")] off: bool,
    },
    #[command(about = "recompute messages, claims and attachments from the history")]
    Rebuild { #[command(flatten)] c: Common },
    #[command(about = "print the devboard version")]
    Version { #[command(flatten)] c: Common },
    #[command(about = "serve the page on 127.0.0.1")]
    Serve { #[command(flatten)] c: Common, #[arg(long, default_value_t = 8765)] port: u16, #[arg(long, help = "open the browser")] open: bool },
    #[command(about = "MCP server on stdin/stdout: the board commands as tools for agents and apps")]
    Mcp { #[command(flatten)] c: Common },
    #[command(about = "SessionStart hook entry point (reads the hook JSON on stdin)")]
    Hook { #[command(flatten)] c: Common },
    #[command(about = "one line about the board of this folder (prints nothing when there is none)")]
    Hint { #[command(flatten)] c: Common, #[arg(long, help = "folder to check (default: the current one)")] cwd: Option<String> },
    #[command(name = "setup-agent", about = "write devboard instructions for another agent (idempotent)")]
    SetupAgent {
        #[command(flatten)] c: Common,
        #[arg(value_parser = ["agents", "codex", "copilot", "cursor", "gemini"])] agent: String,
        #[arg(long, help = "project folder for cursor, copilot and agents (default: current folder)")] project: Option<String>,
        #[arg(long, help = "print the block instead of writing it")] print: bool,
    },
}

/// Parses the process arguments with long options accepted by unique prefix on every subcommand (`--prio` for `--priority`); prints help and exits 0 for `-h`/`--help`, prints the error and exits 2 on a usage error.
pub fn parse() -> Cli {
    use clap::{CommandFactory, FromArgMatches};
    let cmd = Cli::command().infer_long_args(true).mut_subcommands(|s| s.infer_long_args(true));
    let matches = cmd.get_matches();
    Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit())
}

/// Parses `args` (without the program name) as the command line would be, with the same abbreviated long flags; help and usage errors come back as `BoardError::Usage` with clap's text instead of exiting.
pub fn parse_from(args: &[String]) -> crate::error::Result<Cli> {
    use clap::{CommandFactory, FromArgMatches};
    let cmd = Cli::command().infer_long_args(true).mut_subcommands(|s| s.infer_long_args(true));
    let m = cmd.try_get_matches_from(std::iter::once("devboard".to_string()).chain(args.iter().cloned())).map_err(|e| crate::error::BoardError::Usage(e.to_string().trim().to_string()))?;
    Cli::from_arg_matches(&m).map_err(|e| crate::error::BoardError::Usage(e.to_string().trim().to_string()))
}

/// Returns the default writer name: `DEVBOARD_AGENT` when non-empty, else `BOARD_ACTOR` when non-empty, else `agent`.
pub fn default_by() -> String {
    ["DEVBOARD_AGENT", "BOARD_ACTOR"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|a| !a.is_empty()))
        .unwrap_or_else(|| "agent".into())
}
