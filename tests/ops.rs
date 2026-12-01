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

/// Runs the devboard CLI against a data root and returns (stdout, exit code).
fn dev(home: &Path, args: &[&str]) -> (String, i32) {
    let o = Command::new(env!("CARGO_BIN_EXE_devboard")).args(args).env_remove("DEVBOARD_ROLLOUTS").env_remove("DEVBOARD_AGENT").env("DEVBOARD_HOME", home).env("DEVBOARD_NOTIFY", "0").output().unwrap();
    (String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr), o.status.code().unwrap_or(-1))
}

/// Starts `devboard serve --port 0` on a fresh home with board p, card 1 (text `- [ ] a\n`) and card 2 (no checklist).
fn start() -> Srv {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let md = t.path().join("a.md");
    std::fs::write(&md, "- [ ] a\n").unwrap();
    dev(&home, &["init", "p", "--title", "P"]);
    dev(&home, &["add", "1", "--title", "A", "--board", "p", "--md-file", &md.to_string_lossy()]);
    dev(&home, &["add", "2", "--title", "B", "--board", "p"]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(["serve", "--port", "0"])
        .env_remove("DEVBOARD_ROLLOUTS")
        .env_remove("DEVBOARD_AGENT")
        .env("DEVBOARD_HOME", &home)
        .env("DEVBOARD_NOTIFY", "0")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let port: u16 = line.split("127.0.0.1:").nth(1).unwrap().split('/').next().unwrap().parse().unwrap();
    Srv { child, port, home, _t: t }
}

/// Sends one JSON request (with `X-Board: 1` on POST) and returns (status, body as JSON).
fn req(s: &Srv, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let data = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\nX-Board: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        s.port,
        data.len()
    );
    c.write_all(head.as_bytes()).unwrap();
    c.write_all(&data).unwrap();
    let mut buf = Vec::new();
    c.read_to_end(&mut buf).unwrap();
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let status: u16 = String::from_utf8_lossy(&buf[..split]).split(' ').nth(1).unwrap().parse().unwrap();
    (status, serde_json::from_slice(&buf[split + 4..]).unwrap_or(Value::Null))
}

/// Posts a batch to /api/ops.
fn ops(s: &Srv, board: &str, ops: Value) -> (u16, Value) {
    req(s, "POST", "/api/ops", Some(json!({"board": board, "ops": ops})))
}

/// Returns a card of board p as the API shows it.
fn card(s: &Srv, cid: &str) -> Value {
    req(s, "GET", &format!("/api/b/p/cards/{cid}"), None).1
}

#[test]
fn ops_batch_all_or_nothing() {
    let s = start();
    let (code, body) = ops(&s, "p", json!([{"op": "set", "card": "2", "changes": {"next": "x"}}, {"op": "check", "card": "1", "item": 9}]));
    assert_eq!(code, 400, "{body}");
    assert_eq!(body["error"], "op 2: checklist has 1 item(s); got 9");
    assert!(card(&s, "2")["next"].is_null());
    let (code, body) = ops(&s, "p", json!([{"op": "set", "card": "2", "changes": {"next": "x"}}, {"op": "check", "card": "1", "item": 1}]));
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["applied"], 2);
    assert!(body["seq"].as_i64().unwrap() > 0);
    assert_eq!(body["cards"]["2"]["next"], "x");
    assert_eq!(card(&s, "1")["progress"], 100);
}

#[test]
fn ops_stale_etag_conflicts() {
    let s = start();
    let old = card(&s, "2")["etag"].as_str().unwrap().to_string();
    assert_eq!(ops(&s, "p", json!([{"op": "set", "card": "2", "changes": {"situation": "moved on"}}])).0, 200);
    let (code, body) = ops(&s, "p", json!([{"op": "set", "card": "2", "changes": {"next": "y"}, "etag": old}]));
    assert_eq!(code, 409, "{body}");
    assert_eq!(body["card"]["id"], "2");
    assert!(card(&s, "2")["next"].is_null());
}

#[test]
fn ops_move_claimed_needs_force() {
    let s = start();
    dev(&s.home, &["set", "2", "--board", "p", "--for", "user"]);
    dev(&s.home, &["claim", "2", "--board", "p", "--as", "codex-1"]);
    let (code, body) = ops(&s, "user", json!([{"op": "move", "card": "p:2", "status": "done"}]));
    assert_eq!(code, 409, "{body}");
    assert_eq!(body["card"]["claimed_by"]["agent"], "codex-1");
    assert_eq!(card(&s, "2")["column"], "todo");
    let (code, body) = ops(&s, "user", json!([{"op": "move", "card": "p:2", "status": "done", "force": true}]));
    assert_eq!(code, 200, "{body}");
    let c = card(&s, "2");
    assert_eq!(c["column"], "done");
    assert!(c["claimed_by"].is_null());
    let (hist, _) = dev(&s.home, &["show", "2", "--board", "p", "--json"]);
    assert!(hist.contains("\"forced_from\": \"codex-1\""), "{hist}");
}

#[test]
fn ops_user_order_keeps_sources() {
    let s = start();
    dev(&s.home, &["set", "1", "--board", "p", "--for", "user"]);
    dev(&s.home, &["set", "2", "--board", "p", "--for", "user"]);
    let ids = |b: &str| -> Vec<String> { req(&s, "GET", &format!("/api/b/{b}"), None).1["cards"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_string()).collect() };
    assert_eq!(ids("user"), ["p:1", "p:2"]);
    let (code, body) = ops(&s, "user", json!([{"op": "user_order", "cards": ["p:2", "p:1"]}]));
    assert_eq!(code, 200, "{body}");
    assert_eq!(ids("user"), ["p:2", "p:1"]);
    assert_eq!(ids("p"), ["1", "2"]);
    let (code, _) = ops(&s, "user", json!([{"op": "note", "card": "p:1", "text": "x"}]));
    assert_eq!(code, 405);
}

#[test]
fn ops_background_round_trip() {
    let s = start();
    let bg = json!({"kind": "builtin", "id": "dunes"});
    let (code, body) = ops(&s, "p", json!([{"op": "background", "value": bg}]));
    assert_eq!(code, 200, "{body}");
    assert_eq!(req(&s, "GET", "/api/b/p", None).1["board"]["background"], bg);
    let (code, _) = ops(&s, "p", json!([{"op": "background", "value": {"kind": "photo", "id": "x"}}]));
    assert_eq!(code, 400);
    let out = s._t.path().join("out");
    assert_eq!(dev(&s.home, &["export", "--format", "files", "--to", &out.to_string_lossy()]).1, 0);
    let meta: Value = serde_json::from_str(&std::fs::read_to_string(out.join("p/board.json")).unwrap()).unwrap();
    assert_eq!(meta["background"], bg);
}

#[test]
fn ops_messages_and_archive() {
    let s = start();
    let (code, body) = ops(&s, "p", json!([{"op": "message", "card": "2", "text": "hi"}, {"op": "archive"}]));
    assert_eq!(code, 200, "{body}");
    assert_eq!(card(&s, "2")["messages_open"], 1);
    let boards = req(&s, "GET", "/api/boards", None).1;
    assert_eq!(boards.as_array().unwrap().iter().find(|b| b["id"] == "p").unwrap()["archived"], true);
}

#[test]
fn apply_cli_unchanged() {
    let s = start();
    let f = s._t.path().join("ops.json");
    std::fs::write(&f, json!({"board": "p", "ops": [{"op": "move", "card": "1", "status": "done"}]}).to_string()).unwrap();
    let (out, code) = dev(&s.home, &["apply", &f.to_string_lossy()]);
    assert_eq!(code, 2);
    assert!(out.contains("op 1: unknown op 'move' (add, set, note, check, ask)"), "{out}");
}

#[test]
fn search_api() {
    let s = start();
    dev(&s.home, &["set", "2", "--board", "p", "--block", "DBA"]);
    let (code, body) = req(&s, "GET", "/api/search?q=is%3Ablocked", None);
    assert_eq!(code, 200, "{body}");
    assert_eq!(body, json!([{"board": "p", "card": card(&s, "2").as_object().map(|c| { let mut c = c.clone(); for k in ["md", "events", "messages", "files"] { c.remove(k); } c }).unwrap()}]));
    let (code, body) = req(&s, "GET", "/api/search?q=foo%3Abar", None);
    assert_eq!(code, 400);
    assert!(body["error"].as_str().unwrap().starts_with("unknown filter 'foo'"));
}

/// Sends raw bytes as a POST with `X-Board: 1` and an `X-Filename`, returning (status, body bytes).
fn post_bytes(s: &Srv, path: &str, name: &str, data: &[u8]) -> (u16, Vec<u8>) {
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    let head = format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\nX-Board: 1\r\nX-Filename: {name}\r\nContent-Length: {}\r\n\r\n", s.port, data.len());
    c.write_all(head.as_bytes()).unwrap();
    c.write_all(data).unwrap();
    let mut buf = Vec::new();
    c.read_to_end(&mut buf).unwrap();
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let status: u16 = String::from_utf8_lossy(&buf[..split]).split(' ').nth(1).unwrap().parse().unwrap();
    (status, buf[split + 4..].to_vec())
}

#[test]
fn background_upload_survives_reload_and_export() {
    let s = start();
    let png = b"\x89PNG\r\n\x1a\nfake-image-bytes";
    let (code, body) = post_bytes(&s, "/api/b/p/background", "sky.png", png);
    assert_eq!(code, 200, "{}", String::from_utf8_lossy(&body));
    let bg = req(&s, "GET", "/api/b/p", None).1["board"]["background"].clone();
    assert_eq!(bg["kind"], "upload");
    assert_eq!(bg["id"].as_str().unwrap().len(), 8);
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    c.write_all(format!("GET /api/b/p/background HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n", s.port).as_bytes()).unwrap();
    let mut buf = Vec::new();
    c.read_to_end(&mut buf).unwrap();
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&buf[..split]).to_lowercase();
    assert!(head.starts_with("http/1.1 200") && head.contains("content-type: image/png"), "{head}");
    assert_eq!(&buf[split + 4..], png);
    assert_eq!(post_bytes(&s, "/api/b/p/background", "notes.txt", b"hi").0, 400);
    assert_eq!(post_bytes(&s, "/api/b/user/background", "a.png", png).0, 405);
    let out = s._t.path().join("out");
    assert_eq!(dev(&s.home, &["export", "--format", "files", "--to", &out.to_string_lossy()]).1, 0);
    let meta: Value = serde_json::from_str(&std::fs::read_to_string(out.join("p/board.json")).unwrap()).unwrap();
    assert_eq!(meta["background"]["kind"], "upload");
}

/// Sends a GET and returns (status, content type, body bytes).
fn get_raw(s: &Srv, path: &str) -> (u16, String, Vec<u8>) {
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    c.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n", s.port).as_bytes()).unwrap();
    let mut buf = Vec::new();
    c.read_to_end(&mut buf).unwrap();
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&buf[..split]).to_lowercase();
    let status: u16 = head.split(' ').nth(1).unwrap().parse().unwrap();
    let ctype = head.lines().find_map(|l| l.strip_prefix("content-type: ")).unwrap_or("").to_string();
    (status, ctype, buf[split + 4..].to_vec())
}

#[test]
fn builtin_backgrounds_download_once_and_cache() {
    let s = start();
    let src = s._t.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("417074-1920.jpg"), b"big-photo").unwrap();
    std::fs::write(src.join("417074-600.jpg"), b"small-photo").unwrap();
    let url = format!("file:///{}/{{n}}-{{w}}.jpg", src.to_string_lossy().replace('\\', "/").trim_start_matches('/'));
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(["serve", "--port", "0"])
        .env("DEVBOARD_HOME", &s.home)
        .env("DEVBOARD_NOTIFY", "0")
        .env("DEVBOARD_BACKGROUNDS_URL", &url)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let port: u16 = line.split("127.0.0.1:").nth(1).unwrap().split('/').next().unwrap().parse().unwrap();
    let s2 = Srv { child, port, home: s.home.clone(), _t: tempfile::tempdir().unwrap() };
    assert_eq!(get_raw(&s2, "/backgrounds/p417074.jpg"), (200, "image/jpeg".into(), b"big-photo".to_vec()));
    assert_eq!(get_raw(&s2, "/backgrounds/p417074-sm.jpg").2, b"small-photo");
    assert_eq!(std::fs::read(s.home.join("_backgrounds/p417074.jpg")).unwrap(), b"big-photo");
    std::fs::remove_dir_all(&src).unwrap();
    assert_eq!(get_raw(&s2, "/backgrounds/p417074.jpg").2, b"big-photo");
    assert_eq!(get_raw(&s2, "/backgrounds/p534164.jpg").0, 404);
    assert_eq!(get_raw(&s2, "/backgrounds/p999.jpg").0, 404);
    assert_eq!(get_raw(&s2, "/backgrounds/..%2Fdevboard.db").0, 404);
    let (code, ctype, body) = get_raw(&s2, "/backgrounds/credits.json");
    assert_eq!((code, ctype.as_str()), (200, "application/json"));
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap().as_array().unwrap().len(), 8);
}
