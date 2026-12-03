use crate::cli::{args, commands, fmt};
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};

const GUIDE: &str = include_str!("../skills/devboard/SKILL.md");
const PROTOCOL: &str = "2025-06-18";
const INSTRUCTIONS: &str = "AnyBoard keeps one Kanban board per project for agents and people. Start a round with `inbox` (messages people left you) and `summary` (the cards). Write with `update` (one batch of ops, all or nothing), say you are on a card with `claim`, ask the person with `ask`. The full guide is the resource anyboard://guide.";

#[derive(Default)]
pub struct Session {
    by: Option<String>,
}

/// Returns the tool list: name, description and JSON Schema of the arguments of every tool.
fn tools() -> Value {
    let board = json!({"type": "string", "description": "board id, as `boards` lists it"});
    let card = json!({"type": ["string", "integer"], "description": "card id"});
    let by = json!({"type": "string", "description": "who writes (default: DEVBOARD_AGENT, else the MCP client's name)"});
    let tool = |name: &str, desc: &str, props: Value, req: &[&str]| json!({"name": name, "description": desc, "inputSchema": {"type": "object", "properties": props, "required": req}});
    json!([
        tool("boards", "List the boards: id, title, card counts and who is working where.", json!({"all": {"type": "boolean", "description": "include archived boards"}}), &[]),
        tool("summary", "One line per card of a board: id, column, priority, title and next action.", json!({"board": board, "column": {"type": "string", "description": "only this column: todo, blocked, doing, final or done"}}), &["board"]),
        tool("show", "A card in full: fields, its markdown text (goal, checklist, decisions), messages and its latest events.", json!({"board": board, "card": card, "events": {"type": "integer", "description": "how many events (0 = all, default 5)"}}), &["board", "card"]),
        tool("search", "Find cards across boards. Query words: for:user is:blocked tag:x p:1 col:doing claimed:<agent> board:<id> has:files, plus free text.", json!({"query": {"type": "string"}, "board": board}), &["query"]),
        tool("inbox", "Messages people left for the agents on a board, unanswered first. Read it at the start of a round.", json!({"board": board}), &["board"]),
        tool("requests", "Questions agents left for the person, on one board or on every board.", json!({"board": board}), &[]),
        tool("update", "Write to a board in one batch: all ops apply or none do. Ops: {op:add, card, title, fields}, {op:set, card, changes, note?}, {op:note, card, text}, {op:check, card, item (1-based)}, {op:ask, card, text}, {op:move, card, status}, {op:message, card, text}, {op:reply, card, n, text}. Fields: progress, priority (1-4), next, situation, due (YYYY-MM-DD), estimate, spent, tags, started, block, wait, for.", json!({"board": board, "ops": {"type": "array", "items": {"type": "object"}}, "by": by}), &["board", "ops"]),
        tool("ask", "Ask the person something on a card; the card waits for them until they answer.", json!({"board": board, "card": card, "text": {"type": "string"}, "by": by}), &["board", "card", "text"]),
        tool("reply", "Answer message number n of a card: the first answer closes it, later answers continue its thread.", json!({"board": board, "card": card, "n": {"type": "integer"}, "text": {"type": "string"}, "by": by}), &["board", "card", "n", "text"]),
        tool("claim", "Tell the other agents you are working on a card for the next 2 hours; claim again to renew.", json!({"board": board, "card": card, "note": {"type": "string"}, "by": by}), &["board", "card"]),
        tool("release", "Drop your claim on a card, with a note on what is done and what is next.", json!({"board": board, "card": card, "note": {"type": "string"}, "by": by}), &["board", "card"]),
        tool("create_board", "Create a board.", json!({"board": {"type": "string", "description": "new board id (letters, digits, - and _)"}, "title": {"type": "string"}, "repo": {"type": "array", "items": {"type": "string"}, "description": "folders linked to the board"}, "template": {"type": "string", "description": "board template (default: stages)"}, "by": by}), &["board", "title"]),
    ])
}

/// Returns argument `k` as text: a string as is, a number in decimal; None when absent or of another type.
fn text(a: &Map<String, Value>, k: &str) -> Option<String> {
    match a.get(k)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Returns argument `k` as non-empty text, or the error `missing argument <k>`.
fn need(a: &Map<String, Value>, k: &str) -> Result<String, String> {
    text(a, k).filter(|s| !s.is_empty()).ok_or_else(|| format!("missing argument {k}"))
}

/// Returns the CLI command line of tool `name` with arguments `a`, writing as `by`; `update` also returns the batch file it wrote, which the caller removes. Fails with a message for an unknown tool or a missing argument.
fn command(name: &str, a: &Map<String, Value>, by: &str) -> Result<(Vec<String>, Option<std::path::PathBuf>), String> {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let mut file = None;
    let mut cmd = match name {
        "boards" => s(&["boards"]).into_iter().chain(a.get("all").and_then(Value::as_bool).filter(|b| *b).map(|_| "--all".into())).collect(),
        "summary" => {
            let mut v = s(&["summary", "--board", &need(a, "board")?]);
            if let Some(c) = text(a, "column") {
                v.extend(["--column".into(), c]);
            }
            v
        }
        "show" => s(&["show", &need(a, "card")?, "--board", &need(a, "board")?, "--events", &text(a, "events").unwrap_or_else(|| "5".into())]),
        "search" => {
            let mut v = s(&["search", &need(a, "query")?]);
            if let Some(b) = text(a, "board") {
                v.extend(["--board".into(), b]);
            }
            v
        }
        "inbox" => s(&["inbox", "--board", &need(a, "board")?]),
        "requests" => match text(a, "board") {
            Some(b) => s(&["requests", "--board", &b]),
            None => s(&["requests", "--all"]),
        },
        "ask" => s(&["ask", &need(a, "card")?, &need(a, "text")?, "--board", &need(a, "board")?]),
        "reply" => s(&["reply", &need(a, "card")?, &need(a, "n")?, &need(a, "text")?, "--board", &need(a, "board")?]),
        "claim" | "release" => {
            let mut v = s(&[name, &need(a, "card")?, "--board", &need(a, "board")?]);
            if let Some(n) = text(a, "note") {
                v.extend(["--note".into(), n]);
            }
            v
        }
        "update" => {
            let board = need(a, "board")?;
            let ops = a.get("ops").filter(|o| o.is_array()).ok_or("ops must be a list of ops")?;
            let path = std::env::temp_dir().join(format!("devboard-mcp-{}-{:?}.json", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
            std::fs::write(&path, json!({"board": board, "ops": ops}).to_string()).map_err(|e| e.to_string())?;
            file = Some(path.clone());
            s(&["apply", &path.to_string_lossy(), "--board", &board])
        }
        "create_board" => {
            let mut v = s(&["init", &need(a, "board")?, "--title", &need(a, "title")?]);
            for r in a.get("repo").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                v.extend(["--repo".into(), r.into()]);
            }
            if let Some(t) = text(a, "template") {
                v.extend(["--template".into(), t]);
            }
            v
        }
        _ => return Err(format!("unknown tool {name}")),
    };
    cmd.extend(["--by".into(), by.into()]);
    Ok((cmd, file))
}

/// Runs tool `name` as the matching CLI command on a thread of this process and returns its MCP result: the command's text, with `isError` set and the error line appended when the command failed. The writer is the `by` argument, else `DEVBOARD_AGENT`, else the session's client name, else `agent`.
fn call(name: &str, a: &Map<String, Value>, session: &Session) -> Value {
    let by = text(a, "by")
        .or_else(|| std::env::var("DEVBOARD_AGENT").ok().filter(|v| !v.is_empty()))
        .or_else(|| session.by.clone())
        .unwrap_or_else(|| "agent".into());
    let (r, mut out) = match command(name, a, &by) {
        Ok((cmd, file)) => {
            let ran = std::thread::Builder::new()
                .stack_size(32 << 20)
                .spawn(move || fmt::capture(|| args::parse_from(&cmd).and_then(commands::run)))
                .map_err(|e| e.to_string())
                .and_then(|t| t.join().map_err(|_| "the command crashed".to_string()))
                .unwrap_or_else(|m| (Err(crate::error::BoardError::Io(m)), String::new()));
            if let Some(f) = file {
                let _ = std::fs::remove_file(f);
            }
            ran
        }
        Err(m) => (Err(crate::error::BoardError::Usage(m)), String::new()),
    };
    let failed = match r {
        Ok(()) | Err(crate::error::BoardError::Findings) => false,
        Err(e) => {
            out.push_str(&e.render());
            true
        }
    };
    let out = if out.trim().is_empty() { "ok".to_string() } else { out };
    json!({"content": [{"type": "text", "text": out}], "isError": failed})
}

/// Returns the client's name as a writer name: lowercase, every character outside letters, digits, `.`, `_` and `-` turned into `-`, trimmed to start and end on a letter or digit, at most 40 characters; None when nothing valid is left.
fn agent_name(client: &str) -> Option<String> {
    let s: String = client.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' }).collect();
    let s: String = s.trim_matches(|c: char| !c.is_ascii_alphanumeric()).chars().take(40).collect();
    Some(s).filter(|s| crate::model::ids::is_agent_name(s))
}

/// Answers one JSON-RPC message of an MCP connection: `initialize` (remembers the client's name in `session` as the default writer), `ping`, `tools/list`, `tools/call`, `resources/list` and `resources/read` (the agent guide at anyboard://guide); any other method gets error -32601. A notification (no `id`) gets no answer.
pub fn handle(msg: &Value, session: &mut Session) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let p = msg.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
    let result = match method {
        "initialize" => {
            session.by = p.get("clientInfo").and_then(|c| c.get("name")).and_then(Value::as_str).and_then(agent_name);
            let version = p.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL);
            json!({"protocolVersion": version, "capabilities": {"tools": {}, "resources": {}}, "serverInfo": {"name": "anyboard", "title": "AnyBoard", "version": env!("CARGO_PKG_VERSION")}, "instructions": INSTRUCTIONS})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => {
            let name = p.get("name").and_then(Value::as_str).unwrap_or("");
            let a = p.get("arguments").and_then(Value::as_object).cloned().unwrap_or_default();
            call(name, &a, session)
        }
        "resources/list" => json!({"resources": [{"uri": "anyboard://guide", "name": "guide", "title": "How agents use AnyBoard", "mimeType": "text/markdown"}]}),
        "resources/read" if p.get("uri").and_then(Value::as_str) == Some("anyboard://guide") => json!({"contents": [{"uri": "anyboard://guide", "mimeType": "text/markdown", "text": GUIDE}]}),
        "resources/read" => return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32602, "message": "unknown resource"}})),
        _ => return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("method not found: {method}")}})),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// Serves MCP over stdio: one JSON-RPC message per line on stdin, one answer per line on stdout, until stdin closes. A line that is not JSON gets error -32700.
pub fn stdio() -> crate::error::Result<()> {
    let mut session = Session::default();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(m) => handle(&m, &mut session),
            Err(_) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}})),
        };
        if let Some(a) = answer {
            let mut o = std::io::stdout().lock();
            let _ = writeln!(o, "{a}");
            let _ = o.flush();
        }
    }
    Ok(())
}
