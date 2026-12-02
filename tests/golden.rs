#![cfg(unix)]

use regex::Regex;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::io::Write;

const CLEARED: [&str; 9] = [
    "DEVBOARD_LANG", "DEVBOARD_TEMPLATE", "DEVBOARD_ROLLOUTS", "DEVBOARD_NOTIFY_CMD", "DEVBOARD_AGENT",
    "BOARD_ACTOR", "DEVBOARD_SHARED", "DEVBOARD_BINARY", "CLAUDE_PLUGIN_DATA",
];

/// Returns `text` with the same placeholders as tests/golden/record.py: the temp dir as <TMP>, ISO timestamps as <TS>, `YYYY-MM-DD HH:MM` as <TSM>, standalone `HH:MM` as <HM> (a claim's `until` time is always <HM>, also when it falls on another day and prints with its date), etags as <ETAG>, sha1 prefixes as <SHA>, apply sources as <SRC> and the CLI invocation as <CLI>.
fn normalize(text: &str, tmp: &Path) -> String {
    let t = tmp.to_string_lossy();
    let escaped = serde_json::to_string(&t).unwrap();
    let mut s = text.replace(&*t, "<TMP>").replace(&escaped[1..escaped.len() - 1], "<TMP>");
    let rules: [(&str, &str); 10] = [
        (r"until \d{4}-\d{2}-\d{2} (\d{2}:\d{2})", "until ${1}"),
        (r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:[+-]\d{2}:\d{2}|Z)", "<TS>"),
        (r"\d{4}-\d{2}-\d{2} \d{2}:\d{2}", "<TSM>"),
        (r"(^|[^\d:])\d{2}:\d{2}($|[^\d:])", "${1}<HM>${2}"),
        (r"etag: [0-9a-f]{12}", "etag: <ETAG>"),
        (r#""etag": "[0-9a-f]{12}""#, r#""etag": "<ETAG>""#),
        (r"sha1 [0-9a-f]{12}", "sha1 <SHA>"),
        (r"apply:[0-9a-f]{8}", "apply:<SRC>"),
        (r#""until_ts": [0-9.e+]+"#, r#""until_ts": <UTS>"#),
        (r#"(?:python3 "?\S*?devboard\.py"?|bash "[^"]*scripts/devboard"|bash \S*scripts/devboard|devboard( summary))"#, "<CLI>${1}"),
    ];
    for (pat, rep) in rules {
        let re = Regex::new(pat).unwrap();
        loop {
            let next = re.replace_all(&s, rep).into_owned();
            if next == s {
                break;
            }
            s = next;
        }
    }
    s
}

/// Returns `arg` with {tmp}, {home} and {repo} replaced by the case's temp paths.
fn expand(arg: &str, tmp: &Path) -> String {
    arg.replace("{tmp}", &tmp.to_string_lossy())
        .replace("{home}", &tmp.join("home").to_string_lossy())
        .replace("{repo}", &tmp.join("repo").to_string_lossy())
}

/// Runs the devboard binary with `argv` in `cwd` under `envs`, feeding `stdin` when given, and returns (stdout, stderr, exit code).
fn run(argv: &[String], cwd: &Path, envs: &[(String, String)], stdin: Option<&str>) -> (String, String, i32) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_devboard"));
    cmd.args(argv).current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for k in CLEARED {
        cmd.env_remove(k);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("spawn devboard");
    {
        let mut pipe = child.stdin.take().unwrap();
        if let Some(s) = stdin {
            pipe.write_all(s.as_bytes()).unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

/// Runs one golden case in a fresh temp dir and returns its normalised {stdout, stderr, code}.
fn run_case(case: &Value) -> (String, String, i32) {
    let dir = tempfile::tempdir().unwrap();
    let tmp: PathBuf = dir.path().canonicalize().unwrap();
    for d in ["home", "repo", "outside", "userhome"] {
        std::fs::create_dir_all(tmp.join(d)).unwrap();
    }
    if let Some(files) = case.get("files").and_then(Value::as_object) {
        for (rel, content) in files {
            let p = tmp.join(expand(rel, &tmp));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, expand(content.as_str().unwrap(), &tmp)).unwrap();
        }
    }
    let mut envs: Vec<(String, String)> = vec![
        ("DEVBOARD_HOME".into(), tmp.join("home").to_string_lossy().into_owned()),
        ("DEVBOARD_NOTIFY".into(), "0".into()),
        ("TZ".into(), "America/Sao_Paulo".into()),
        ("DEVBOARD_LAUNCHER".into(), "/opt/devboard/scripts/devboard".into()),
        ("HOME".into(), tmp.join("userhome").to_string_lossy().into_owned()),
    ];
    if let Some(extra) = case.get("env").and_then(Value::as_object) {
        for (k, v) in extra {
            envs.push((k.clone(), expand(v.as_str().unwrap(), &tmp)));
        }
    }
    let cwd = tmp.join(case.get("cwd").and_then(Value::as_str).unwrap_or("repo"));
    let argv = |v: &Value| -> Vec<String> {
        v.as_array().unwrap().iter().map(|a| expand(a.as_str().unwrap(), &tmp)).collect()
    };
    for step in case.get("setup").and_then(Value::as_array).cloned().unwrap_or_default() {
        let (_, err, code) = run(&argv(&step), &cwd, &envs, None);
        if code != 0 && !case.get("setup_may_fail").and_then(Value::as_bool).unwrap_or(false) {
            panic!("setup {step} failed ({code}): {err}");
        }
    }
    let stdin = case.get("stdin").and_then(Value::as_str).map(|s| expand(s, &tmp));
    let (out, err, code) = run(&argv(&case["run"]), &cwd, &envs, stdin.as_deref());
    (normalize(&out, &tmp), normalize(&err, &tmp), code)
}

/// Runs one case against its expected file and returns a failure report, or None when it matches; cases with "match": "contains" compare the exit code and the listed stdout substrings only.
fn check_case(root: &Path, path: &Path) -> Option<String> {
    let name = path.file_stem().unwrap().to_string_lossy().into_owned();
    let exp_text = std::fs::read_to_string(root.join("expected").join(format!("{name}.json"))).ok()?;
    let case: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let exp: Value = serde_json::from_str(&exp_text).unwrap();
    let (out, err, code) = run_case(&case);
    let want_code = exp["code"].as_i64().unwrap() as i32;
    let ok = if case.get("match").and_then(Value::as_str) == Some("contains") {
        code == want_code && case["contains"].as_array().unwrap().iter().all(|c| out.contains(c.as_str().unwrap()))
    } else {
        code == want_code && out == exp["stdout"].as_str().unwrap() && err == exp["stderr"].as_str().unwrap()
    };
    (!ok).then(|| {
        format!(
            "--- {name}\nexpected code {want_code}, got {code}\nexpected stdout:\n{}\ngot stdout:\n{out}\nexpected stderr:\n{}\ngot stderr:\n{err}",
            exp["stdout"].as_str().unwrap(),
            exp["stderr"].as_str().unwrap()
        )
    })
}

/// Replays every case in tests/golden/cases that has a recorded or hand-written expected file and asserts that the Rust binary matches it; cases with "match": "contains" compare the exit code and the listed stdout substrings only.
#[test]
fn golden_cases_match_v07() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut names: Vec<_> = std::fs::read_dir(root.join("cases")).unwrap().map(|e| e.unwrap().path()).collect();
    names.sort();
    let only = std::env::var("GOLDEN").ok();
    names.retain(|p| {
        let name = p.file_stem().unwrap().to_string_lossy().into_owned();
        only.as_deref().is_none_or(|o| name.contains(o)) && root.join("expected").join(format!("{name}.json")).exists()
    });
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8);
    let chunks: Vec<Vec<std::path::PathBuf>> = (0..workers).map(|w| names.iter().skip(w).step_by(workers).cloned().collect()).collect();
    let mut failures: Vec<String> = std::thread::scope(|sc| {
        let handles: Vec<_> = chunks.iter().map(|chunk| sc.spawn(|| chunk.iter().filter_map(|path| check_case(&root, path)).collect::<Vec<_>>())).collect();
        handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    failures.sort();
    assert!(failures.is_empty(), "{} golden case(s) differ:\n{}", failures.len(), failures.join("\n"));
}

/// Checks that a claim ending on another day normalizes to the same `until <HM>` the 0.7 recording holds.
#[test]
fn claim_until_on_another_day_is_hm() {
    let line = "conflict: card '1' is claimed by codex-1 until 2026-12-02 01:37 (on it); pick another card or use --force";
    assert_eq!(normalize(line, Path::new("/nowhere")), "conflict: card '1' is claimed by codex-1 until <HM> (on it); pick another card or use --force");
}
