use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

struct Srv {
    child: Child,
    port: u16,
    home: PathBuf,
    _t: tempfile::TempDir,
}

impl Drop for Srv {
    /// Stops the server process.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Resp {
    /// Returns the body parsed as JSON (Null when it is not JSON).
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    /// Returns a response header by case-insensitive name.
    fn header(&self, name: &str) -> Option<String> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone())
    }
}

/// Runs the devboard CLI against a data root.
fn dev(home: &Path, args: &[&str]) {
    let st = Command::new(env!("CARGO_BIN_EXE_devboard")).args(args).env_remove("DEVBOARD_ROLLOUTS").env("DEVBOARD_HOME", home).env("DEVBOARD_NOTIFY", "0").status().unwrap();
    assert!(st.success(), "{args:?}");
}

/// Starts `devboard serve --port 0` on a fresh data root with board p and card 1 (text `- [ ] a\n`) after running `setup` on the home; returns the server.
fn start(setup: impl FnOnce(&Path)) -> Srv {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let md = t.path().join("a.md");
    std::fs::write(&md, "- [ ] a\n").unwrap();
    dev(&home, &["init", "p", "--title", "P"]);
    dev(&home, &["add", "1", "--title", "A", "--board", "p", "--md-file", &md.to_string_lossy()]);
    setup(&home);
    let mut child = Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(["serve", "--port", "0"])
        .env_remove("DEVBOARD_ROLLOUTS")
        .env_remove("DEVBOARD_AGENT")
        .env("DEVBOARD_HOME", &home)
        .env("DEVBOARD_NOTIFY", "0")
        .env("DEVBOARD_LANG", "pt-BR")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let port: u16 = line.split("127.0.0.1:").nth(1).unwrap().split('/').next().unwrap().parse().unwrap();
    assert!(line.starts_with("board: serving http://127.0.0.1:") && line.trim_end().ends_with("(Ctrl+C stops)"), "{line}");
    Srv { child, port, home, _t: t }
}

/// Sends one HTTP/1.1 request with `Connection: close` and returns the parsed response.
fn raw(port: u16, method: &str, path: &str, headers: &[(&str, String)], body: &[u8], host: Option<&str>) -> Resp {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let host = host.map(str::to_string).unwrap_or_else(|| format!("127.0.0.1:{port}"));
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(body).unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&buf[..split]).into_owned();
    let mut lines = head.split("\r\n");
    let status: u16 = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(": ").map(|(k, v)| (k.to_string(), v.to_string()))).collect();
    let mut body = buf[split + 4..].to_vec();
    if headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("transfer-encoding") && v == "chunked") {
        body = dechunk(&body);
    }
    Resp { status, headers, body }
}

/// Decodes a chunked HTTP body.
fn dechunk(mut b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let pos = b.windows(2).position(|w| w == b"\r\n").unwrap();
        let size = usize::from_str_radix(String::from_utf8_lossy(&b[..pos]).trim(), 16).unwrap();
        if size == 0 {
            return out;
        }
        out.extend_from_slice(&b[pos + 2..pos + 2 + size]);
        b = &b[pos + 4 + size..];
    }
}

/// Sends a JSON request (`X-Board: 1` when `board_header`) and returns the response.
fn req(srv: &Srv, method: &str, path: &str, body: Option<Value>, board_header: bool) -> Resp {
    let data = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
    let mut h: Vec<(&str, String)> = vec![("Content-Length", data.len().to_string()), ("Content-Type", "application/json".into())];
    if board_header {
        h.push(("X-Board", "1".into()));
    }
    raw(srv.port, method, path, &h, &data, None)
}

/// Uploads bytes as an attachment of card 1 with the given file name header.
fn upload(srv: &Srv, name: &str, data: &[u8], board_header: bool) -> Resp {
    let mut h: Vec<(&str, String)> = vec![("Content-Length", data.len().to_string()), ("X-Filename", name.into())];
    if board_header {
        h.push(("X-Board", "1".into()));
    }
    raw(srv.port, "POST", "/api/b/p/cards/1/files", &h, data, None)
}

/// Returns the current etag of card 1.
fn etag(srv: &Srv) -> String {
    req(srv, "GET", "/api/b/p/cards/1", None, false).json()["etag"].as_str().unwrap().to_string()
}

#[test]
fn get_board_detail_and_rev() {
    let s = start(|_| {});
    let j = req(&s, "GET", "/api/b/p", None, false).json();
    assert_eq!((j["cards"][0]["id"].as_str(), j["readonly"].as_bool(), j["kind"].as_str()), (Some("1"), Some(false), Some("board")));
    let d = req(&s, "GET", "/api/b/p/cards/1", None, false).json();
    assert_eq!((d["md"].as_str(), d["events"][0]["kind"].as_str()), (Some("- [ ] a\n"), Some("create")));
    assert_eq!(req(&s, "GET", "/api/rev?board=p", None, false).json()["rev"], j["rev"]);
    assert_eq!(req(&s, "GET", "/api/rev", None, false).status, 400);
    let r = req(&s, "GET", "/api/b/p/", None, false);
    assert_eq!((r.status, r.header("content-type").as_deref(), r.header("cache-control").as_deref()), (200, Some("application/json; charset=utf-8"), Some("no-store")));
}

#[test]
fn static_files_and_traversal() {
    let s = start(|_| {});
    assert_eq!(req(&s, "GET", "/", None, false).status, 200);
    assert_eq!(req(&s, "GET", "/js/main.js", None, false).header("content-type").as_deref(), Some("text/javascript; charset=utf-8"));
    assert_eq!(req(&s, "GET", "/css/page.css", None, false).header("content-type").as_deref(), Some("text/css; charset=utf-8"));
    assert_eq!(req(&s, "GET", "/fonts/inter.woff2", None, false).header("content-type").as_deref(), Some("font/woff2"));
    assert_eq!(req(&s, "GET", "/js/../index.html", None, false).status, 404);
    assert_eq!(req(&s, "GET", "/../SKILL.md", None, false).status, 404);
    assert_eq!(req(&s, "GET", "/web/js/main.js", None, false).status, 404);
    let f = req(&s, "GET", "/favicon.svg", None, false);
    assert!(f.status == 200 && f.header("content-type").unwrap().starts_with("image/svg+xml") && String::from_utf8_lossy(&f.body).contains("<svg"));
    assert_eq!(req(&s, "GET", "/i18n/es.json", None, false).status, 200);
    assert_eq!(req(&s, "GET", "/i18n/xx.json", None, false).status, 404);
    assert_eq!(req(&s, "GET", "/i18n/..%2Fjs%2Fmain.js", None, false).status, 404);
    let c = req(&s, "GET", "/api/config", None, false).json();
    assert_eq!(c["lang"], "pt-BR");
    assert_eq!(c["langs"][0], "en");
}

#[test]
fn host_and_board_header_guards() {
    let s = start(|_| {});
    assert_eq!(raw(s.port, "GET", "/api/boards", &[], b"", Some("evil.com")).status, 403);
    assert_eq!(raw(s.port, "GET", "/api/boards", &[], b"", Some(&format!("evil.com:{}", s.port))).status, 403);
    assert_eq!(raw(s.port, "GET", "/api/boards", &[], b"", Some(&format!("localhost:{}", s.port))).status, 200);
    assert_eq!(req(&s, "POST", "/api/b/p/cards/1", Some(json!({"etag": etag(&s), "changes": {}})), false).status, 403);
}

#[test]
fn set_then_stale_conflict_and_validation() {
    let s = start(|_| {});
    let e = etag(&s);
    let r = req(&s, "POST", "/api/b/p/cards/1", Some(json!({"etag": e, "changes": {"next": "x"}})), true);
    assert_eq!((r.status, r.json()["next"].as_str()), (200, Some("x")));
    let r = req(&s, "POST", "/api/b/p/cards/1", Some(json!({"etag": e, "changes": {"next": "y"}})), true);
    assert_eq!((r.status, r.json()["card"]["next"].as_str()), (409, Some("x")));
    assert_eq!(r.json()["error"], "card changed since you read it; reload and retry");
    assert_eq!(req(&s, "POST", "/api/b/p/cards/1", Some(json!({"etag": etag(&s), "changes": {"progress": 101}})), true).status, 400);
    assert_eq!(req(&s, "POST", "/api/b/p/cards/1", Some(json!({"changes": {"next": "x"}})), true).status, 400);
    assert_eq!(req(&s, "POST", "/api/b/p/cards/1", Some(json!([1, 2])), true).status, 400);
    assert_eq!(req(&s, "POST", "/api/b/p/cards/1", Some(json!({"etag": null, "changes": {"next": "z"}})), true).status, 200);
    let d = req(&s, "GET", "/api/b/p/cards/1", None, false).json();
    assert_eq!(d["events"].as_array().unwrap().last().unwrap()["by"], "human");
}

#[test]
fn check_create_move_message_inbox() {
    let s = start(|_| {});
    let r = req(&s, "POST", "/api/b/p/cards/1/check", Some(json!({"etag": etag(&s), "index": 1, "done": true})), true);
    assert_eq!((r.status, r.json()["progress"].as_i64(), r.json()["column"].as_str()), (200, Some(100), Some("done")));
    let r = req(&s, "POST", "/api/b/p/cards", Some(json!({"id": "2", "title": "B"})), true);
    assert_eq!((r.status, r.json()["id"].as_str()), (201, Some("2")));
    assert_eq!(req(&s, "POST", "/api/b/p/cards", Some(json!({"id": "2", "title": "B"})), true).status, 400);
    let e2 = req(&s, "GET", "/api/b/p/cards/2", None, false).json()["etag"].as_str().unwrap().to_string();
    let r = req(&s, "POST", "/api/b/p/cards/2/move", Some(json!({"etag": e2, "status": "doing"})), true);
    assert_eq!((r.status, r.json()["column"].as_str()), (200, Some("doing")));
    assert_eq!(req(&s, "POST", "/api/b/p/cards/2/move", Some(json!({"etag": e2, "status": "done"})), true).status, 409);
    let fresh = r.json()["etag"].as_str().unwrap().to_string();
    assert_eq!(req(&s, "POST", "/api/b/p/cards/2/move", Some(json!({"etag": fresh, "status": "zzz"})), true).status, 400);
    let m = req(&s, "POST", "/api/b/p/cards/2/message", Some(json!({"text": "check this"})), true);
    assert_eq!((m.status, m.json()["n"].as_i64(), m.json()["by"].as_str()), (201, Some(1), Some("human")));
    assert_eq!(req(&s, "POST", "/api/b/p/cards/2/message", Some(json!({"text": " "})), true).status, 400);
    assert_eq!(req(&s, "GET", "/api/b/p/inbox", None, false).json()[0]["text"], "check this");
    assert_eq!(req(&s, "GET", "/api/b/p/cards/2", None, false).json()["messages_open"], 1);
    assert_eq!(req(&s, "GET", "/api/b/p/history?limit=-5", None, false).json().as_array().unwrap().len(), 5);
    assert_eq!(req(&s, "GET", "/api/b/p/history?limit=1", None, false).json().as_array().unwrap().len(), 1);
}

#[test]
fn unknown_board_card_and_route() {
    let s = start(|_| {});
    assert_eq!(req(&s, "GET", "/api/b/nope", None, false).status, 404);
    assert_eq!(req(&s, "GET", "/api/b/BAD", None, false).status, 400);
    assert_eq!(req(&s, "GET", "/api/b/p/cards/9", None, false).status, 404);
    assert_eq!(req(&s, "GET", "/api/nothing", None, false).status, 404);
    assert_eq!(req(&s, "POST", "/api/b/p/cards/1/zap", Some(json!({})), true).status, 400);
    assert_eq!(req(&s, "POST", "/api/b/p/cards/1/zap", Some(json!({"etag": ""})), true).status, 404);
    assert_eq!(req(&s, "DELETE", "/api/b/p", None, false).status, 501);
}

#[test]
fn rollouts_readonly_hash_ids_and_500() {
    let s = start(|home| {
        for (name, ledger) in [
            ("r", json!({"meta": {"fases": ["a"]}, "unidades": {"u": {"fase": "a"}}})),
            ("logs", json!({"meta": {"fases": ["a"]}, "unidades": {"#1042": {"fase": "a"}}})),
            ("bad", json!({"meta": {"fases": ["a"]}, "unidades": {"u": "x"}})),
        ] {
            std::fs::create_dir_all(home.join("rollouts").join(name)).unwrap();
            std::fs::write(home.join("rollouts").join(name).join("STATUS.json"), ledger.to_string()).unwrap();
        }
    });
    assert_eq!(req(&s, "POST", "/api/b/rollout-r/cards/u", Some(json!({"etag": "", "changes": {}})), true).status, 405);
    assert_eq!(req(&s, "GET", "/api/b/rollout-r", None, false).json()["readonly"], true);
    let r = req(&s, "GET", "/api/b/rollout-logs/cards/%231042", None, false);
    assert_eq!((r.status, r.json()["id"].as_str()), (200, Some("#1042")));
    let r = req(&s, "GET", "/api/b/rollout-bad", None, false);
    assert!(r.status == 500 && r.json()["error"].is_string());
    assert_eq!(req(&s, "GET", "/api/boards", None, false).status, 200);
    assert_eq!(req(&s, "GET", "/api/b/rollout-r/requests", None, false).json(), json!([]));
}

#[test]
fn upload_range_types_and_detach() {
    let s = start(|_| {});
    let data = b"0123456789";
    let f = upload(&s, "final%20video.mp4", data, true);
    assert_eq!((f.status, f.json()["name"].as_str(), f.json()["size"].as_i64(), f.json()["mode"].as_str()), (201, Some("final video.mp4"), Some(10), Some("copy")));
    assert_eq!(f.json()["path"], Value::Null);
    assert_eq!(upload(&s, "x", data, false).status, 403);
    let r = raw(s.port, "GET", "/api/b/p/cards/1/files/final%20video.mp4", &[("Range", "bytes=2-5".into())], b"", None);
    assert_eq!((r.status, r.body.as_slice(), r.header("content-range").as_deref()), (206, &b"2345"[..], Some("bytes 2-5/10")));
    assert!(r.header("content-security-policy").unwrap().contains("sandbox"));
    assert_eq!(r.header("content-type").as_deref(), Some("video/mp4"));
    let r = raw(s.port, "GET", "/api/b/p/cards/1/files/final%20video.mp4", &[("Range", "bytes=-3".into())], b"", None);
    assert_eq!((r.status, r.body.as_slice()), (206, &b"789"[..]));
    let r = raw(s.port, "GET", "/api/b/p/cards/1/files/final%20video.mp4", &[("Range", "bytes=8-2".into())], b"", None);
    assert_eq!((r.status, r.header("content-range").as_deref()), (416, Some("bytes */10")));
    let r = raw(s.port, "GET", "/api/b/p/cards/1/files/final%20video.mp4", &[], b"", None);
    assert_eq!((r.status, r.body.as_slice(), r.header("accept-ranges").as_deref()), (200, &data[..], Some("bytes")));
    assert_eq!(req(&s, "POST", "/api/b/p/cards/1/detach", Some(json!({"name": "final video.mp4"})), true).status, 200);
    assert_eq!(req(&s, "GET", "/api/b/p/cards/1/files/final%20video.mp4", None, false).status, 404);
    assert_eq!(raw(s.port, "POST", "/api/b/p/cards/1/files", &[("X-Board", "1".into()), ("Content-Length", "1".into())], b"x", None).status, 400);
    assert_eq!(raw(s.port, "POST", "/api/b/p/cards/1/files", &[("X-Board", "1".into()), ("X-Filename", "a".into()), ("Content-Length", "-1".into())], b"", None).status, 400);
    for (name, sandboxed) in [("a.pdf", false), ("b.html", true)] {
        upload(&s, name, b"x", true);
        let r = raw(s.port, "GET", &format!("/api/b/p/cards/1/files/{name}"), &[], b"", None);
        assert_eq!(r.header("content-security-policy").is_some_and(|c| c.contains("sandbox")), sandboxed, "{name}");
    }
    let body = "# PRD ç".as_bytes();
    upload(&s, "prd.md", body, true);
    let r = raw(s.port, "GET", "/api/b/p/cards/1/files/prd.md", &[], b"", None);
    assert_eq!((r.body.as_slice(), r.header("content-type").as_deref()), (body, Some("text/plain; charset=utf-8")));
    let _ = &s.home;
}

#[test]
fn archive_route() {
    let s = start(|_| {});
    assert_eq!(req(&s, "POST", "/api/boards/p/archive", Some(json!({"archived": true})), false).status, 403);
    let r = req(&s, "POST", "/api/boards/p/archive", Some(json!({"archived": true})), true);
    assert_eq!((r.status, r.json()["archived"].as_bool()), (200, Some(true)));
    assert_eq!(req(&s, "GET", "/api/boards", None, false).json()[0]["archived"], true);
    assert_eq!(req(&s, "POST", "/api/boards/p/archive", Some(json!({"archived": false})), true).json()["archived"], false);
    assert_eq!(req(&s, "POST", "/api/boards/nope/archive", Some(json!({"archived": true})), true).status, 404);
    assert_eq!(req(&s, "POST", "/api/boards/p/archive", Some(json!({"archived": "yes"})), true).status, 400);
}

#[test]
fn claims_requests_reply_rank_and_user_board() {
    let s = start(|home| {
        let st = Command::new(env!("CARGO_BIN_EXE_devboard")).args(["claim", "1", "--board", "p", "--as", "codex-1", "--note", "tests"]).env("DEVBOARD_HOME", home).status().unwrap();
        assert!(st.success());
        dev(home, &["ask", "1", "Which domain?", "--board", "p", "--by", "codex"]);
    });
    assert_eq!(req(&s, "GET", "/api/b/p", None, false).json()["cards"][0]["claimed_by"]["agent"], "codex-1");
    assert_eq!(req(&s, "GET", "/api/b/p/claims", None, false).json()[0]["agent"], "codex-1");
    assert_eq!(req(&s, "GET", "/api/b/p/requests", None, false).json()[0]["text"], "Which domain?");
    let rows = req(&s, "GET", "/api/boards", None, false).json();
    assert_eq!((rows[0]["id"].as_str(), rows[0]["kind"].as_str()), (Some("user"), Some("user")));
    let ub = req(&s, "GET", "/api/b/user", None, false).json();
    assert_eq!(ub["readonly"], true);
    assert_eq!(ub["cards"][0]["id"], "p:1");
    assert_eq!(req(&s, "GET", "/api/b/user/cards/p:1", None, false).json()["source_board"], "p");
    assert_eq!(req(&s, "GET", "/api/b/user/cards/p%3A1", None, false).json()["source_board"], "p");
    assert_eq!(req(&s, "POST", "/api/b/user/cards/p:1/message", Some(json!({"text": "x"})), true).status, 405);
    assert_eq!(req(&s, "POST", "/api/b/p/cards/1/reply", Some(json!({"n": "1", "text": "x"})), true).status, 400);
    let r = req(&s, "POST", "/api/b/p/cards/1/reply", Some(json!({"n": 1, "text": "app.example.com"})), true);
    assert_eq!((r.status, r.json()["open"].as_bool()), (200, Some(false)));
    let c = req(&s, "GET", "/api/b/p/cards/1", None, false).json();
    assert_eq!(c["assignee"], "agent:codex");
    let r = req(&s, "POST", "/api/b/p/cards/1/move", Some(json!({"etag": c["etag"], "status": c["column"], "rank": -2})), true);
    assert_eq!((r.status, r.json()["rank"].as_i64(), r.json().get("status").cloned()), (200, Some(-2), None));
}

#[test]
fn mcp_over_http_runs_tools_and_refuses_foreign_pages() {
    let s = start(|_| {});
    let call = |args: Value| json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "update", "arguments": args}});
    let r = req(&s, "POST", "/mcp", Some(call(json!({"board": "p", "by": "cerne", "ops": [{"op": "note", "card": "1", "text": "from mcp"}]}))), false);
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["result"]["isError"], false, "{}", r.json());
    let shown = req(&s, "POST", "/mcp", Some(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "show", "arguments": {"board": "p", "card": 1}}})), false).json();
    let text = shown["result"]["content"][0]["text"].as_str().unwrap().to_string();
    assert!(text.contains("from mcp") && text.contains("cerne"), "{text}");
    let note = req(&s, "POST", "/mcp", Some(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})), false);
    assert_eq!(note.status, 202);
    let body = call(json!({"board": "p", "ops": []})).to_string().into_bytes();
    let foreign = raw(s.port, "POST", "/mcp", &[("Content-Length", body.len().to_string()), ("Content-Type", "application/json".into()), ("Origin", "https://evil.example".into())], &body, None);
    assert_eq!(foreign.status, 403);
    let form = raw(s.port, "POST", "/mcp", &[("Content-Length", body.len().to_string()), ("Content-Type", "text/plain".into())], &body, None);
    assert_eq!(form.status, 415);
}

#[test]
fn agent_route_checks_ids_card_and_folder() {
    let s = start(|_| {});
    assert_eq!(req(&s, "POST", "/api/b/p/cards/1/agent", None, false).status, 403);
    let r = req(&s, "POST", "/api/b/p/cards/1/agent", None, true);
    assert_eq!(r.status, 409, "{:?}", r.json());
    assert!(r.json()["error"].as_str().unwrap().contains("no repository folder"));
    assert_eq!(req(&s, "POST", "/api/b/p/cards/9/agent", None, true).status, 404);
    assert_eq!(req(&s, "POST", "/api/b/p/cards/a%26b/agent", None, true).status, 400);
}
