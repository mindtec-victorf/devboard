use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::Command;

/// Sends one GET to 127.0.0.1:`port` with the matching Host header and returns the raw HTTP answer.
fn get(port: u16, path: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[test]
fn spawn_serves_on_a_free_port_and_returns() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let made = Command::new(env!("CARGO_BIN_EXE_devboard")).args(["init", "p", "--title", "Project", "--repo", "."]).current_dir(t.path()).env("DEVBOARD_HOME", &home).env("DEVBOARD_NOTIFY", "0").status().unwrap();
    assert!(made.success());
    let port = devboard::server::spawn(home).unwrap();
    assert_ne!(port, 0);
    let boards = get(port, "/api/boards");
    assert!(boards.starts_with("HTTP/1.1 200"), "{boards}");
    assert!(boards.contains("\"id\": \"p\""), "{boards}");
    assert!(get(port, "/").contains("<title>devboard</title>"));
}
