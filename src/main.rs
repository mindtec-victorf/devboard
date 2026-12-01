use devboard::cli::{args, commands};
use std::io::Write;

/// Parses the command line (help exits 0, usage errors exit 2) and runs the command; an error is printed to stderr as `error: …` or `conflict: …` and becomes the exit code (1 findings, 2 errors, 3 conflicts).
fn main() {
    let cli = args::parse();
    if let Err(e) = commands::run(cli) {
        let msg = e.render();
        if !msg.is_empty() {
            let _ = writeln!(std::io::stderr(), "{msg}");
        }
        std::process::exit(e.exit_code());
    }
}
