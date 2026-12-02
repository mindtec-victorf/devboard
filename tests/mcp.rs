use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

/// Sends `msgs` to `devboard mcp` (one JSON line each) over a fresh data folder seeded by `setup` and returns the answers in order.
fn session(setup: &[&[&str]], msgs: &[Value]) -> Vec<Value> {
    let t = tempfile::tempdir().unwrap();
    let bin = env!("CARGO_BIN_EXE_devboard");
    for args in setup {
        assert!(Command::new(bin).args(*args).env("DEVBOARD_HOME", t.path()).env("DEVBOARD_NOTIFY", "0").status().unwrap().success());
    }
    let mut child = Command::new(bin)
        .arg("mcp")
        .env("DEVBOARD_HOME", t.path())
        .env("DEVBOARD_NOTIFY", "0")
        .env_remove("DEVBOARD_AGENT")
        .env_remove("DEVBOARD_SESSION")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for m in msgs {
        writeln!(input, "{m}").unwrap();
    }
    writeln!(input, "not json").unwrap();
    drop(input);
    let out = child.wait_with_output().unwrap();
    String::from_utf8(out.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

/// Returns a `tools/call` message for tool `name` with `args`.
fn call(id: i64, name: &str, args: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}})
}

/// Returns the text of a tool result.
fn text(v: &Value) -> String {
    v["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string()
}

#[test]
fn an_agent_creates_a_board_writes_and_reads_it_back_as_the_client() {
    let a = session(
        &[],
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "clientInfo": {"name": "CERNE Bot"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            call(2, "create_board", json!({"board": "demo", "title": "Demo"})),
            call(3, "update", json!({"board": "demo", "ops": [{"op": "add", "card": "1", "title": "First", "fields": {"priority": 1}}, {"op": "note", "card": "1", "text": "hello"}]})),
            call(4, "summary", json!({"board": "demo"})),
            call(5, "show", json!({"board": "demo", "card": 1, "events": 0})),
            call(6, "ask", json!({"board": "demo", "card": "1", "text": "Ship it?"})),
            call(7, "requests", json!({})),
        ],
    );
    assert_eq!(a.len(), 8, "the notification gets no answer and the bad line gets one: {a:?}");
    assert_eq!(a[0]["result"]["serverInfo"]["name"], "anyboard");
    assert!(a[1..7].iter().all(|r| r["result"]["isError"] == false), "{a:?}");
    assert!(text(&a[3]).contains("P1  First"), "{}", text(&a[3]));
    assert!(text(&a[4]).contains("hello") && text(&a[4]).contains("cerne-bot"), "{}", text(&a[4]));
    assert!(text(&a[6]).contains("Ship it?"), "{}", text(&a[6]));
    assert_eq!(a[7]["error"]["code"], -32700);
}

#[test]
fn errors_come_back_as_tool_errors_and_unknown_methods_as_rpc_errors() {
    let a = session(
        &[&["init", "p", "--title", "P"]],
        &[
            call(1, "summary", json!({"board": "nope"})),
            call(2, "show", json!({"board": "p"})),
            call(3, "update", json!({"board": "p", "ops": [{"op": "note", "card": "9", "text": "x"}]})),
            call(4, "teleport", json!({})),
            json!({"jsonrpc": "2.0", "id": 5, "method": "prompts/list"}),
            json!({"jsonrpc": "2.0", "id": 6, "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": 7, "method": "resources/read", "params": {"uri": "anyboard://guide"}}),
        ],
    );
    assert!(a[..4].iter().all(|r| r["result"]["isError"] == true), "{a:?}");
    assert!(text(&a[0]).contains("not found"));
    assert!(text(&a[1]).contains("missing argument card"));
    assert_eq!(a[4]["error"]["code"], -32601);
    assert!(a[5]["result"]["tools"].as_array().unwrap().len() >= 10);
    assert!(a[6]["result"]["contents"][0]["text"].as_str().unwrap().contains("devboard"));
}
