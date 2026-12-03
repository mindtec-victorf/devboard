pub mod live;
mod ops;

use crate::error::{BoardError, Result};
use crate::model::pyjson::dumps;
use crate::special::link_view;
use crate::store::db::Db;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method};
use axum::response::Response;
use axum::Router;
use rust_embed::RustEmbed;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::Arc;

const MAX_BODY: usize = 256_000;
const MAX_BACKGROUND: usize = 10 * 1024 * 1024;
const BACKGROUND_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "avif"];

/// Stores an uploaded background of a regular board as `<board folder>/_bg.<ext>` (replacing any earlier one) and sets the board's background to {kind: upload, id: the first 8 hex digits of the image's sha1} (a new image gets a new id, so pages fetch it again); fails with a usage error for a file name whose extension is not png, jpg, jpeg, webp, gif or avif, and with the read-only error for the user and rollout boards. Answers 200 {background}.
fn save_background(home: &std::path::Path, bid: &str, name: &str, bytes: &[u8]) -> Result<(u16, Value)> {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    let mut db = Db::open_rw(home)?;
    let b = crate::special::open(&db, bid)?;
    let dir = b.writable()?.dir.clone();
    if !BACKGROUND_EXTS.contains(&ext.as_str()) {
        return Err(BoardError::Usage(format!("background must be an image ({})", BACKGROUND_EXTS.join(", "))));
    }
    for old in BACKGROUND_EXTS {
        let _ = std::fs::remove_file(dir.join(format!("_bg.{old}")));
    }
    let tmp = dir.join(format!("_bg.{ext}.tmp"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, dir.join(format!("_bg.{ext}")))?;
    let id: String = {
        use sha1::{Digest, Sha1};
        Sha1::digest(bytes).iter().take(4).map(|b| format!("{b:02x}")).collect()
    };
    let value = json!({"kind": "upload", "id": id});
    crate::store::admin::set_background(&mut db, bid, value.clone(), "human")?;
    Ok((200, json!({"background": value})))
}

/// Returns a built-in background photo (`p<n>.jpg`, 1920 px, or `p<n>-sm.jpg`, 600 px) for an id listed in the embedded `backgrounds/credits.json`. The first request downloads it with `curl` from Pexels (`DEVBOARD_BACKGROUNDS_URL`, with `{n}` and `{w}` placeholders, replaces the source) into `<home>/_backgrounds/`; later requests read that copy. Returns None for an unlisted id, or when the photo is not cached and cannot be downloaded (no network, no curl).
fn builtin_background(home: &std::path::Path, name: &str) -> Option<Vec<u8>> {
    let (stem, small) = match name.strip_suffix("-sm.jpg") {
        Some(s) => (s, true),
        None => (name.strip_suffix(".jpg")?, false),
    };
    let listed: Value = serde_json::from_slice(&Web::get("backgrounds/credits.json")?.data).ok()?;
    if !listed.as_array()?.iter().any(|c| c["id"] == stem) {
        return None;
    }
    let n = stem.strip_prefix('p').filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))?;
    let dir = home.join("_backgrounds");
    let path = dir.join(name);
    if let Ok(bytes) = std::fs::read(&path) {
        return Some(bytes);
    }
    let template = std::env::var("DEVBOARD_BACKGROUNDS_URL").unwrap_or_else(|_| "https://images.pexels.com/photos/{n}/pexels-photo-{n}.jpeg?auto=compress&cs=tinysrgb&w={w}".into());
    let url = template.replace("{n}", n).replace("{w}", if small { "600" } else { "1920" });
    std::fs::create_dir_all(&dir).ok()?;
    let tmp = dir.join(format!("{name}.{}.tmp", std::process::id()));
    let ok = std::process::Command::new("curl").args(["-fsSL", "--max-time", "30", "-o"]).arg(&tmp).arg(&url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success());
    if !ok {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    std::fs::rename(&tmp, &path).ok()?;
    std::fs::read(&path).ok()
}

/// Returns the bytes and content type of a board's uploaded background (`<board folder>/_bg.<ext>`), or None when the board has none.
fn background_file(home: &std::path::Path, bid: &str) -> Option<(Vec<u8>, String)> {
    let db = ro(home).ok()?;
    let dir = crate::store::board::Board::open(&db.conn, &db.home, bid).ok()?.dir;
    BACKGROUND_EXTS.iter().find_map(|e| {
        let p = dir.join(format!("_bg.{e}"));
        std::fs::read(&p).ok().map(|b| (b, mime_guess::from_path(&p).first_or_octet_stream().essence_str().to_string()))
    })
}
const MAX_UPLOAD: u64 = 2 * 1024 * 1024 * 1024;
const TEXT_EXT: [&str; 13] = ["md", "markdown", "txt", "log", "json", "jsonl", "csv", "yaml", "yml", "xml", "sql", "ini", "toml"];

#[derive(RustEmbed)]
#[folder = "skills/devboard/web/"]
struct Web;

struct App {
    home: PathBuf,
    port: u16,
}

/// Returns the embedded page file name and content type for a static path: `/` and `/index.html` give `index.html`; `/favicon.svg`, `/agent-icons.js` and any file under `/js/`, `/css/`, `/fonts/` or `/backgrounds/` give that file, typed by its extension (text types in UTF-8); anything else is None.
fn static_file(path: &str) -> Option<(String, String)> {
    let name = match path {
        "/" | "/index.html" => "index.html",
        "/favicon.svg" => "favicon.svg",
        "/agent-icons.js" => "agent-icons.js",
        p if ["/js/", "/css/", "/fonts/", "/backgrounds/"].iter().any(|d| p.starts_with(d)) && !p.contains("..") => &p[1..],
        _ => return None,
    };
    let mime = mime_guess::from_path(name).first_or_octet_stream();
    let ctype = if mime.type_() == "text" || mime.subtype() == "javascript" { format!("{}; charset=utf-8", mime.essence_str().replace("application/javascript", "text/javascript")) } else { mime.essence_str().to_string() };
    Some((name.to_string(), ctype))
}

/// Returns the page languages: `en` first, then the other embedded `i18n/<lang>.json` names sorted.
fn languages() -> Vec<String> {
    let mut found: Vec<String> = Web::iter()
        .filter_map(|f| f.strip_prefix("i18n/").and_then(|n| n.strip_suffix(".json")).map(str::to_string))
        .filter(|n| n != "en")
        .collect();
    found.sort();
    let mut out = vec!["en".to_string()];
    out.extend(found);
    out
}

/// Returns what the page needs first: the UI language (DEVBOARD_LANG matched exactly ignoring case, else by its primary subtag, else `en`), the languages available, and the data folder with the home folder written as `~`.
fn config(home: &std::path::Path) -> Value {
    let langs = languages();
    let want = std::env::var("DEVBOARD_LANG").unwrap_or_else(|_| "en".into()).to_lowercase();
    let primary = want.split('-').next().unwrap_or("").to_string();
    let lang = langs
        .iter()
        .find(|l| l.to_lowercase() == want)
        .or_else(|| langs.iter().find(|l| l.split('-').next().unwrap_or("").to_lowercase() == primary))
        .cloned()
        .unwrap_or_else(|| "en".into());
    let data = home.to_string_lossy().into_owned();
    let h = crate::model::paths::home_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let shown = if !h.is_empty() && data.starts_with(&h) { format!("~{}", &data[h.len()..]) } else { data };
    json!({"lang": lang, "langs": langs, "home": shown})
}

/// Decodes `%XX` escapes of a URL part (invalid escapes are kept as is; the result is read as UTF-8 with replacement).
fn unquote(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(v) = hex {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Returns a JSON response with devboard's headers: compact Python-style JSON, `application/json; charset=utf-8`, `Cache-Control: no-store` and `X-Content-Type-Options: nosniff`.
fn json_resp(code: u16, v: &Value) -> Response {
    Response::builder()
        .status(code)
        .header("Content-Type", "application/json; charset=utf-8")
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .body(Body::from(dumps(v, None, false)))
        .expect("response")
}

/// Answers one MCP JSON-RPC message posted to `/mcp` (Streamable HTTP without sessions): 200 with the JSON answer, 202 for a notification. Refuses with 403 a request whose `Origin` is not a loopback page and with 415 a body that is not `application/json`, 400 when the body is not JSON.
async fn mcp(req: Request) -> Response {
    let h = req.headers();
    let origin = h.get("origin").and_then(|v| v.to_str().ok()).unwrap_or("");
    let local = ["http://127.0.0.1", "http://localhost", "tauri://localhost", "http://tauri.localhost"];
    if !origin.is_empty() && !local.iter().any(|l| origin == *l || origin.strip_prefix(l).is_some_and(|r| r.starts_with(':'))) {
        return err(403, "origin not allowed");
    }
    if !h.get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|c| c.starts_with("application/json")) {
        return err(415, "send Content-Type: application/json");
    }
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), MAX_BODY).await else { return err(413, "body too large") };
    let Ok(msg) = serde_json::from_slice::<Value>(&bytes) else { return err(400, "body is not JSON") };
    match tokio::task::spawn_blocking(move || crate::mcp::handle(&msg, &mut crate::mcp::Session::default())).await {
        Ok(Some(v)) => json_resp(200, &v),
        Ok(None) => Response::builder().status(202).body(axum::body::Body::empty()).unwrap_or_default(),
        Err(_) => err(500, "the request crashed"),
    }
}

/// Returns `{"error": msg}` with the given status.
fn err(code: u16, msg: &str) -> Response {
    json_resp(code, &json!({"error": msg}))
}

/// Maps an error to its HTTP answer: a stale etag is 409 with the current card, read-only boards 405 (writes only), missing things 404, other devboard errors 400, and anything else (I/O, malformed data) 500 `<Type>: <message>`.
fn error_resp(e: BoardError, post: bool) -> Response {
    match e {
        BoardError::Conflict(m, card) => json_resp(409, &json!({"error": m, "card": card})),
        BoardError::ReadOnly(m) if post => err(405, &m),
        BoardError::NotFound(m) => err(404, &m),
        BoardError::Io(_) => err(500, &e.python_message()),
        other => err(400, &other.message()),
    }
}

/// Runs blocking database work on the blocking pool and turns its result into a response.
async fn blocking(f: impl FnOnce() -> Result<(u16, Value)> + Send + 'static, post: bool) -> Response {
    match tokio::task::spawn_blocking(f).await {
        Ok(Ok((code, v))) => json_resp(code, &v),
        Ok(Err(e)) => error_resp(e, post),
        Err(e) => err(500, &format!("RuntimeError: {e}")),
    }
}

/// Opens the data root read-only (an empty in-memory database when it has none yet).
fn ro(home: &std::path::Path) -> Result<Db> {
    match Db::open_ro(home)? {
        Some(d) => Ok(d),
        None => Db::empty(home),
    }
}

/// Returns the value of a query parameter (percent-decoded).
fn query(q: &str, key: &str) -> Option<String> {
    q.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (unquote(k) == key).then(|| unquote(&v.replace('+', " ")))
    })
}

/// Returns an integer query parameter clamped at 0, or `default` when missing or not an integer.
fn int_query(q: &str, key: &str, default: i64) -> i64 {
    match query(q, key) {
        Some(v) => v.trim().parse::<i64>().map(|n| n.max(0)).unwrap_or(default),
        None => default,
    }
}

/// Serves the page and the JSON API on 127.0.0.1:`port` (0 picks a free port), printing `board: serving http://127.0.0.1:<port>/ (Ctrl+C stops)` and, with `open`, opening the browser; keeps the git backup current (`backup::watch`) and blocks until stopped.
pub fn serve(home: PathBuf, port: u16, open: bool) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    rt.block_on(async move {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
        let port = listener.local_addr()?.port();
        let url = format!("http://127.0.0.1:{port}/");
        crate::cli::fmt::out(&format!("board: serving {url} (Ctrl+C stops)\n"));
        if open {
            open_browser(&url);
        }
        crate::backup::watch(home.clone());
        let app = Router::new().fallback(handle).with_state(Arc::new(App { home, port }));
        axum::serve(listener, app).await?;
        Ok(())
    })
}

/// Serves the page and the JSON API for the data root `home` on a free port of 127.0.0.1 from a thread of its own, for an app that embeds the board, keeping the git backup current (`backup::watch`): returns the port once it listens, and the server runs until the process ends. Fails when no runtime can start or no port can be bound.
pub fn spawn(home: PathBuf) -> Result<u16> {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let listener = rt.block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))?;
    let port = listener.local_addr()?.port();
    crate::backup::watch(home.clone());
    std::thread::spawn(move || {
        rt.block_on(async move {
            let app = Router::new().fallback(handle).with_state(Arc::new(App { home, port }));
            let _ = axum::serve(listener, app).await;
        })
    });
    Ok(port)
}

/// Opens a URL in the default browser without waiting (xdg-open, open, or cmd start).
pub fn open_browser(url: &str) {
    let mut c = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/c", "start", "", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    let _ = c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
}

/// Answers one request: the Host must be `127.0.0.1:<port>` or `localhost:<port>` (403 otherwise); GET serves static files, translations and reads; POST (which needs `X-Board: 1`) serves writes; other methods are 501.
async fn handle(State(app): State<Arc<App>>, req: Request) -> Response {
    let host = req.headers().get("host").and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
    if host != format!("127.0.0.1:{}", app.port) && host != format!("localhost:{}", app.port) {
        return err(403, "bad Host header");
    }
    let path = req.uri().path().to_string();
    let q = req.uri().query().unwrap_or("").to_string();
    let parts: Vec<String> = path.split('/').filter(|p| !p.is_empty()).map(unquote).collect();
    match *req.method() {
        Method::GET => get(app, &path, parts, &q, req.headers().clone()).await,
        Method::POST => post(app, parts, req).await,
        _ => Response::builder().status(501).body(Body::from("Unsupported method")).expect("response"),
    }
}

/// Serves GET routes (see the HTTP API section of the compatibility contract).
async fn get(app: Arc<App>, path: &str, parts: Vec<String>, q: &str, headers: HeaderMap) -> Response {
    if let Some(name) = path.strip_prefix("/backgrounds/").filter(|n| n.ends_with(".jpg") && !n.contains('/')) {
        let (home, name) = (app.home.clone(), name.to_string());
        return match tokio::task::spawn_blocking(move || builtin_background(&home, &name)).await {
            Ok(Some(bytes)) => Response::builder().status(200).header("Content-Type", "image/jpeg").header("Cache-Control", "max-age=86400").body(Body::from(bytes)).expect("response"),
            _ => err(404, "not found"),
        };
    }
    if let Some((name, ctype)) = static_file(path) {
        if let Some(f) = Web::get(&name) {
            return Response::builder().status(200).header("Content-Type", ctype).header("Cache-Control", "no-store").body(Body::from(f.data.into_owned())).expect("response");
        }
    }
    if let Some(lang) = path.strip_prefix("/i18n/").and_then(|p| p.strip_suffix(".json")) {
        let ok = lang.len() <= 8 && is_lang(lang);
        return match Web::get(&format!("i18n/{lang}.json")).filter(|_| ok) {
            Some(f) => Response::builder().status(200).header("Content-Type", "application/json; charset=utf-8").body(Body::from(f.data.into_owned())).expect("response"),
            None => err(404, "not found"),
        };
    }
    let home = app.home.clone();
    let p: Vec<&str> = parts.iter().map(String::as_str).collect();
    match p.as_slice() {
        ["api", "config"] => json_resp(200, &config(&home)),
        ["api", "events"] => events(home, query(q, "since").and_then(|s| s.trim().parse::<i64>().ok())),
        ["api", "search"] => {
            let text = query(q, "q").unwrap_or_default();
            blocking(move || {
                let parsed = crate::query::parse(&text)?;
                let found = crate::query::search(&ro(&home)?, &parsed)?;
                Ok((200, Value::Array(found.into_iter().map(|(b, c)| json!({"board": b, "card": c})).collect())))
            }, false)
            .await
        }
        ["api", "boards"] => blocking(move || Ok((200, json!(crate::store::admin::overview(Some(&ro(&home)?))?))), false).await,
        ["api", "rev"] => {
            let bid = query(q, "board").unwrap_or_default();
            blocking(move || {
                let db = ro(&home)?;
                Ok((200, json!({"rev": crate::special::open(&db, &bid)?.rev(&db)?})))
            }, false)
            .await
        }
        ["api", "b", bid, "background"] => {
            let bid = bid.to_string();
            match tokio::task::spawn_blocking(move || background_file(&home, &bid)).await {
                Ok(Some((bytes, ctype))) => Response::builder().status(200).header("Content-Type", ctype).header("Cache-Control", "no-store").body(Body::from(bytes)).expect("response"),
                _ => err(404, "not found"),
            }
        }
        ["api", "b", bid, rest @ ..] => {
            let bid = bid.to_string();
            let rest: Vec<String> = rest.iter().map(|s| s.to_string()).collect();
            if rest.len() == 4 && rest[0] == "cards" && rest[2] == "files" {
                return download(home, bid, rest[1].clone(), rest[3].clone(), headers).await;
            }
            let limit = int_query(q, "limit", 200);
            let events = int_query(q, "events", 0);
            blocking(move || {
                let db = ro(&home)?;
                let b = crate::special::open(&db, &bid)?;
                let r: Vec<&str> = rest.iter().map(String::as_str).collect();
                let arr = |v: Vec<Map<String, Value>>| Value::Array(v.into_iter().map(Value::Object).collect());
                Ok((200, match r.as_slice() {
                    [] => json!({"board": b.meta(), "kind": b.kind(), "readonly": b.readonly(), "rev": b.rev(&db)?, "cards": arr(b.cards(&db)?)}),
                    ["history"] => arr(b.history(&db, limit)?),
                    ["pending"] => arr(b.pending(&db)?),
                    ["inbox"] => arr(b.inbox(&db, "agent")?),
                    ["requests"] => arr(b.inbox(&db, "user")?),
                    ["claims"] => arr(b.claims(&db)?),
                    ["cards", cid] => Value::Object(b.detail(&db, cid, events)?),
                    _ => return Err(BoardError::NotFound("not found".into())),
                }))
            }, false)
            .await
        }
        _ => err(404, "not found"),
    }
}

/// Streams changes as Server-Sent Events (`text/event-stream`), checking every 500 ms for events after `since` (None = from now) and edited card texts (see `live::Watch::poll`), with a `: ping` comment every 15 s; a failed check ends the stream.
fn events(home: PathBuf, since: Option<i64>) -> Response {
    use futures_util::stream;
    let state = (home, since, None::<live::Watch>, 0u32);
    let s = stream::unfold(Some(state), |state| async move {
        let (home, since, watch, tick) = state?;
        if tick > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        let dir = home.clone();
        let polled = tokio::task::spawn_blocking(move || -> Result<(live::Watch, String)> {
            let db = ro(&dir)?;
            let mut w = match watch {
                Some(w) => w,
                None => live::Watch::new(&db, since)?,
            };
            let text = live::sse_text(&w.poll(&db)?);
            Ok((w, text))
        })
        .await;
        let Ok(Ok((w, mut text))) = polled else { return None };
        if tick % 30 == 29 {
            text.push_str(": ping\n\n");
        }
        Some((Ok::<_, std::io::Error>(axum::body::Bytes::from(text)), Some((home, since, Some(w), tick + 1))))
    });
    Response::builder()
        .status(200)
        .header("Content-Type", "text/event-stream")
        .header("Cache-Control", "no-cache")
        .body(Body::from_stream(s))
        .expect("response")
}

/// Returns whether a language code looks like `xx`, `xxx` or `xx-YYYY` (letters, then an optional 2–4 letters/digits region).
fn is_lang(l: &str) -> bool {
    let (main, region) = l.split_once('-').map(|(a, b)| (a, Some(b))).unwrap_or((l, None));
    (2..=3).contains(&main.len())
        && main.chars().all(|c| c.is_ascii_alphabetic())
        && region.is_none_or(|r| (2..=4).contains(&r.len()) && r.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// Serves an attachment's bytes inline with a single byte range when asked (`bytes=a-b`, `a-`, `-z`; an empty or inverted range is 416 with `Content-Range: bytes */<size>`), text formats as UTF-8 plain text, other types by extension, every type but PDF sandboxed by CSP.
async fn download(home: PathBuf, bid: String, cid: String, name: String, headers: HeaderMap) -> Response {
    let found = tokio::task::spawn_blocking(move || -> Result<PathBuf> {
        let db = ro(&home)?;
        crate::special::open(&db, &bid)?.file_path(&db, &cid, &name)
    })
    .await;
    let path = match found {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return error_resp(e, false),
        Err(e) => return err(500, &e.to_string()),
    };
    let Ok(meta) = tokio::fs::metadata(&path).await.map_err(|_| ()).and_then(|m| if m.is_file() { Ok(m) } else { Err(()) }) else {
        return err(404, &format!("attachment file is missing: {}", path.display()));
    };
    let size = meta.len();
    let (mut start, mut end, mut code) = (0u64, size.saturating_sub(1), 200u16);
    let range = headers.get("range").and_then(|r| r.to_str().ok()).unwrap_or("");
    if let Some(spec) = range.strip_prefix("bytes=") {
        if let Some((a, z)) = spec.split_once('-') {
            let digits = |s: &str| s.bytes().all(|c| c.is_ascii_digit());
            if size > 0 && digits(a) && digits(z) {
                start = if a.is_empty() { size.saturating_sub(z.parse().unwrap_or(0)) } else { a.parse().unwrap_or(0) };
                end = if !a.is_empty() && !z.is_empty() { z.parse::<u64>().unwrap_or(0).min(size - 1) } else { size - 1 };
                if a.is_empty() && z.is_empty() {
                    start = size;
                }
                if start > end {
                    return Response::builder().status(416).header("Content-Range", format!("bytes */{size}")).body(Body::empty()).expect("response");
                }
                code = 206;
            }
        }
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let ctype = if TEXT_EXT.contains(&ext.as_str()) {
        "text/plain; charset=utf-8".to_string()
    } else {
        mime_guess::from_path(&path).first_raw().unwrap_or("application/octet-stream").to_string()
    };
    let len = if size == 0 { 0 } else { end - start + 1 };
    let mut b = Response::builder()
        .status(code)
        .header("Content-Type", &ctype)
        .header("Content-Length", len.to_string())
        .header("Accept-Ranges", "bytes")
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store");
    if code == 206 {
        b = b.header("Content-Range", format!("bytes {start}-{end}/{size}"));
    }
    if ctype != "application/pdf" {
        b = b.header("Content-Security-Policy", "sandbox");
    }
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let Ok(mut f) = tokio::fs::File::open(&path).await else { return err(404, &format!("attachment file is missing: {}", path.display())) };
    if f.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return err(500, "OSError: seek failed");
    }
    let stream = tokio_util::io::ReaderStream::new(f.take(len));
    b.body(Body::from_stream(stream)).expect("response")
}

/// Serves POST routes: MCP at `/mcp`, board creation (`/api/boards` with {id, title}: 201 {id}), a terminal with the agent on a card (`/api/b/<board>/cards/<card>/agent`: 202 {dir, prompt}, see `agent::launch`), the home group (`/api/boards/<id>/group` with {group}: 200 with the metadata), the archive switch and every card write, signed `human`; rollout and user boards answer 405.
async fn post(app: Arc<App>, parts: Vec<String>, req: Request) -> Response {
    if parts == ["mcp"] {
        return mcp(req).await;
    }
    if req.headers().get("x-board").and_then(|v| v.to_str().ok()) != Some("1") {
        return err(403, "missing X-Board header");
    }
    let n: i64 = match req.headers().get("content-length").map(|v| v.to_str().unwrap_or("x").trim().parse::<i64>()) {
        None => 0,
        Some(Ok(n)) if n >= 0 => n,
        _ => return err(400, "bad Content-Length"),
    };
    let home = app.home.clone();
    let p: Vec<String> = parts;
    if p.len() == 6 && p[0] == "api" && p[1] == "b" && p[3] == "cards" && p[5] == "agent" {
        let (bid, cid) = (p[2].clone(), p[4].clone());
        return blocking(move || crate::agent::launch(&home, &bid, &cid), true).await;
    }
    if p.len() == 4 && p[0] == "api" && p[1] == "b" && p[3] == "background" {
        if n as usize > MAX_BACKGROUND {
            return err(413, "background image too large (10 MB at most)");
        }
        let name = unquote(req.headers().get("x-filename").and_then(|v| v.to_str().ok()).unwrap_or(""));
        let Ok(bytes) = axum::body::to_bytes(req.into_body(), MAX_BACKGROUND).await else { return err(413, "background image too large (10 MB at most)") };
        let bid = p[2].clone();
        return blocking(move || save_background(&home, &bid, &name, &bytes), true).await;
    }
    if p == ["api", "ops"] {
        if n as usize > MAX_BODY {
            return err(413, "body too large");
        }
        let Ok(bytes) = axum::body::to_bytes(req.into_body(), MAX_BODY).await else { return err(400, "body is not JSON") };
        return match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(body)) => blocking(move || ops::batch(&home, body), true).await,
            Ok(_) => err(400, "body must be an object"),
            Err(_) => err(400, "body is not JSON"),
        };
    }
    if p == ["api", "boards"] {
        let Ok(bytes) = axum::body::to_bytes(req.into_body(), MAX_BODY).await else { return err(400, "body is not JSON") };
        let Ok(Value::Object(o)) = serde_json::from_slice::<Value>(&bytes) else { return err(400, "body must be an object") };
        let text = |k: &str| o.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        let (id, title) = (text("id"), text("title"));
        if id.is_empty() || title.is_empty() {
            return err(400, "id and title are required");
        }
        return blocking(move || {
            let mut db = Db::open_rw(&home)?;
            let b = crate::store::board::Board::init(&mut db, &id, &title, &[], None, &home)?;
            Ok((201, json!({"id": b.id})))
        }, true)
        .await;
    }
    if p.len() == 4 && p[0] == "api" && p[1] == "boards" && p[3] == "group" {
        let bid = p[2].clone();
        let Ok(bytes) = axum::body::to_bytes(req.into_body(), MAX_BODY).await else { return err(400, "body is not JSON") };
        let group = match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(o)) => match o.get("group") {
                Some(Value::String(s)) => Some(s.clone()),
                None | Some(Value::Null) => None,
                Some(_) => return err(400, "group must be text or null"),
            },
            _ => return err(400, "body must be an object"),
        };
        return blocking(move || {
            let mut db = Db::open_rw(&home)?;
            Ok((200, Value::Object(crate::store::admin::set_home_group(&mut db, &bid, group.as_deref(), "human")?)))
        }, true)
        .await;
    }
    if p.len() == 4 && p[0] == "api" && p[1] == "boards" && p[3] == "archive" {
        let bid = p[2].clone();
        let Ok(bytes) = axum::body::to_bytes(req.into_body(), MAX_BODY).await else { return err(400, "body is not JSON") };
        let on = match serde_json::from_slice::<Value>(if bytes.is_empty() { b"{}" } else { &bytes }) {
            Ok(Value::Object(o)) => o.get("archived").and_then(Value::as_bool),
            Ok(_) => None,
            Err(_) => return err(400, "body is not JSON"),
        };
        let Some(on) = on else { return err(400, "archived must be true/false") };
        return blocking(move || {
            let mut db = Db::open_rw(&home)?;
            Ok((200, Value::Object(crate::store::admin::set_archived(&mut db, &bid, on, "human")?)))
        }, true)
        .await;
    }
    if p.len() < 4 || p[0] != "api" || p[1] != "b" || p[3] != "cards" {
        return err(404, "not found");
    }
    let bid = p[2].clone();
    let rest: Vec<String> = p[4..].to_vec();
    let board_check = {
        let home = home.clone();
        let bid = bid.clone();
        tokio::task::spawn_blocking(move || -> Result<bool> {
            let db = ro(&home)?;
            Ok(crate::special::open(&db, &bid)?.readonly())
        })
        .await
    };
    match board_check {
        Ok(Ok(true)) => return err(405, &format!("board {} is read-only", crate::model::py::py_repr(&bid))),
        Ok(Ok(false)) => {}
        Ok(Err(e)) => return error_resp(e, true),
        Err(e) => return err(500, &e.to_string()),
    }
    if rest.len() == 2 && rest[1] == "files" {
        return upload(home, bid, rest[0].clone(), n as u64, req).await;
    }
    if n as usize > MAX_BODY {
        return err(413, "body too large");
    }
    let Ok(bytes) = axum::body::to_bytes(req.into_body(), MAX_BODY).await else { return err(400, "body is not JSON") };
    let body = match serde_json::from_slice::<Value>(if bytes.is_empty() { b"{}" } else { &bytes }) {
        Ok(Value::Object(o)) => o,
        Ok(_) => return err(400, "body must be an object"),
        Err(_) => return err(400, "body is not JSON"),
    };
    blocking(move || write(&home, &bid, &rest, body), true).await
}

/// Runs one card write from the page on the open board (linked cards are written on their source board and answered with their linked id).
fn write(home: &std::path::Path, bid: &str, rest: &[String], body: Map<String, Value>) -> Result<(u16, Value)> {
    let mut db = Db::open_rw(home)?;
    let b = crate::special::open(&db, bid)?;
    let text = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let r: Vec<&str> = rest.iter().map(String::as_str).collect();
    match r.as_slice() {
        [cid, "message"] => {
            let (tb, tc, _) = b.target(&db, cid)?;
            return Ok((201, Value::Object(tb.message(&mut db, &tc, &text("text"), "human", None)?)));
        }
        [cid, "reply"] => {
            let n = match body.get("n") {
                Some(Value::Number(n)) if !n.is_f64() => n.as_i64().unwrap_or(0),
                _ => return Err(BoardError::Usage("n must be the message number".into())),
            };
            let (tb, tc, _) = b.target(&db, cid)?;
            return Ok((200, Value::Object(tb.reply(&mut db, &tc, n, &text("text"), "human", None)?)));
        }
        [cid, "detach"] => {
            let (tb, tc, linked) = b.target(&db, cid)?;
            let v = tb.detach(&mut db, &tc, &text("name"), "human", None)?;
            return Ok((200, Value::Object(if linked { link_view(&tb, v) } else { v })));
        }
        [] => {
            let id = match body.get("id") {
                Some(Value::String(s)) => s.clone(),
                other => {
                    let shown = other.map(crate::model::py::py_value_repr).unwrap_or_else(|| "None".into());
                    return Err(BoardError::Usage(format!("invalid card id {shown}: lowercase letters, digits and '-', max 41 chars")));
                }
            };
            let fields = body.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
            let md = match body.get("md") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.clone()),
                Some(_) => return Err(BoardError::Usage("md must be text".into())),
            };
            let title = body.get("title").and_then(Value::as_str).unwrap_or("").to_string();
            return Ok((201, Value::Object(b.writable()?.add(&mut db, &id, &title, fields, md, "human", None)?)));
        }
        _ => {}
    }
    if !body.contains_key("etag") {
        return Err(BoardError::Usage("etag required".into()));
    }
    let etag = body.get("etag").and_then(Value::as_str).map(str::to_string);
    let shown = |tb: &crate::store::board::Board, linked: bool, v: Map<String, Value>| Value::Object(if linked { link_view(tb, v) } else { v });
    match r.as_slice() {
        [cid] => {
            let (tb, tc, linked) = b.target(&db, cid)?;
            let changes = body.get("changes").and_then(Value::as_object).cloned().unwrap_or_default();
            let note = body.get("note").and_then(Value::as_str).map(str::to_string);
            let (v, _) = tb.set(&mut db, &tc, changes, note.as_deref(), "human", etag.as_deref(), None)?;
            Ok((200, shown(&tb, linked, v)))
        }
        [cid, "check"] => {
            let index = match body.get("index") {
                Some(Value::Number(n)) if !n.is_f64() => n.as_i64().unwrap_or(0),
                _ => return Err(BoardError::Usage("item must be an integer (1 = first checklist line)".into())),
            };
            let done = match body.get("done") {
                None => true,
                Some(Value::Bool(d)) => *d,
                _ => return Err(BoardError::Usage("done must be true/false".into())),
            };
            let (tb, tc, linked) = b.target(&db, cid)?;
            let v = tb.check(&mut db, &tc, index, done, "human", etag.as_deref(), None)?;
            Ok((200, shown(&tb, linked, v)))
        }
        [cid, "move"] => {
            let (tb, tc, linked) = b.target(&db, cid)?;
            let rank = if linked { None } else { body.get("rank").filter(|r| !r.is_null()).cloned() };
            let v = tb.move_(&mut db, &tc, &text("status"), "human", etag.as_deref(), None, rank)?;
            Ok((200, shown(&tb, linked, v)))
        }
        _ => Err(BoardError::NotFound("not found".into())),
    }
}

/// Streams an upload of exactly `n` bytes into card `cid` as a copy named by the percent-decoded `X-Filename` header (required, 400 when blank; 413 above 2 GiB); answers 201 with the file record.
async fn upload(home: PathBuf, bid: String, cid: String, n: u64, req: Request) -> Response {
    let name = unquote(req.headers().get("x-filename").and_then(|v| v.to_str().ok()).unwrap_or(""));
    if name.trim().is_empty() {
        return err(400, "X-Filename header required");
    }
    if n > MAX_UPLOAD {
        return err(413, "file too large for upload; use devboard.py attach --link");
    }
    use futures_util::TryStreamExt;
    let stream = req.into_body().into_data_stream().map_err(std::io::Error::other);
    let reader = tokio_util::io::StreamReader::new(stream);
    let mut sync = tokio_util::io::SyncIoBridge::new(reader);
    blocking(move || {
        let mut db = Db::open_rw(&home)?;
        let b = crate::special::open(&db, &bid)?;
        let (tb, tc, _) = b.target(&db, &cid)?;
        Ok((201, Value::Object(tb.attach_stream(&mut db, &tc, &name, &mut sync, n, "human", None)?)))
    }, true)
    .await
}
