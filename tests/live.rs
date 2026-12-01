use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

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

/// Runs the devboard CLI against a data root and returns its exit code.
fn dev(home: &Path, args: &[&str]) -> i32 {
    Command::new(env!("CARGO_BIN_EXE_devboard")).args(args).env_remove("DEVBOARD_ROLLOUTS").env_remove("DEVBOARD_AGENT").env("DEVBOARD_HOME", home).env("DEVBOARD_NOTIFY", "0").status().unwrap().code().unwrap_or(-1)
}

/// Starts `devboard serve --port 0` on a fresh home with board p and card 1.
fn start() -> Srv {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    dev(&home, &["init", "p", "--title", "P"]);
    dev(&home, &["add", "1", "--title", "A", "--board", "p"]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(["serve", "--port", "0"])
        .env_remove("DEVBOARD_ROLLOUTS")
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

/// Opens `/api/events?since=<since>` and returns the connection with the response head already read.
fn stream(s: &Srv, since: &str) -> TcpStream {
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    c.write_all(format!("GET /api/events?since={since} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", s.port).as_bytes()).unwrap();
    c.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
    c
}

/// Reads from the stream until `needle` shows up or `limit` passes; returns everything read.
fn read_until(c: &mut TcpStream, needle: &str, limit: Duration) -> String {
    let start = Instant::now();
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    while start.elapsed() < limit {
        if let Ok(n) = c.read(&mut buf) {
            got.extend_from_slice(&buf[..n]);
        }
        if String::from_utf8_lossy(&got).contains(needle) {
            break;
        }
    }
    String::from_utf8_lossy(&got).into_owned()
}

#[test]
fn sse_sees_cli_write() {
    let s = start();
    let mut c = stream(&s, "");
    let head = read_until(&mut c, "\r\n\r\n", Duration::from_secs(2));
    assert!(head.contains("text/event-stream"), "{head}");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(dev(&s.home, &["note", "1", "x", "--board", "p"]), 0);
    let got = read_until(&mut c, "\"kind\":\"note\"", Duration::from_secs(2));
    assert!(got.contains("event: ev") && got.contains("\"kind\":\"note\"") && got.contains("\"board\":\"p\""), "{got}");
}

#[test]
fn sse_md_changed() {
    let s = start();
    let mut c = stream(&s, "");
    read_until(&mut c, "\r\n\r\n", Duration::from_secs(2));
    std::thread::sleep(Duration::from_millis(700));
    std::fs::write(s.home.join("p/cards/1.md"), "# A\n\nedited by hand\n").unwrap();
    let got = read_until(&mut c, "md_changed", Duration::from_secs(2));
    assert!(got.contains("event: md_changed") && got.contains("\"card\":\"1\""), "{got}");
}

#[test]
fn sse_reset_on_future_since() {
    let s = start();
    let mut c = stream(&s, "999999");
    let got = read_until(&mut c, "event: reset", Duration::from_secs(2));
    assert!(got.contains("event: reset"), "{got}");
}

#[test]
fn watch_reprints_summary() {
    let s = start();
    let child = Command::new(env!("CARGO_BIN_EXE_devboard"))
        .args(["summary", "--board", "p", "--watch"])
        .env_remove("DEVBOARD_ROLLOUTS")
        .env("DEVBOARD_HOME", &s.home)
        .env("DEVBOARD_NOTIFY", "0")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(dev(&s.home, &["note", "1", "x", "--board", "p"]), 0);
    std::thread::sleep(Duration::from_millis(1500));
    let mut child = child;
    let _ = child.kill();
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    assert_eq!(out.matches("p — P").count(), 2, "{out}");
    assert!(out.contains("\n\np — P"), "{out}");
}
