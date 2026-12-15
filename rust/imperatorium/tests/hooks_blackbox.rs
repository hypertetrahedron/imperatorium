//! The hook processes as Claude Code sees them (cases recorded at the git tag
//! `last-python` by rust/conformance/hooks_blackbox.py): each recorded case runs `imperatorium hook|statusline|
//! permission` with the same stdin, environment and policy against a fake
//! dispatcher answering /permission/park as recorded, and must match what
//! the Python hooks did byte for byte: exit code, stdout, every request
//! (path and body), their Content-Types, and the audit log
//! (decisions.jsonl) minus its timestamps.
#![cfg(windows)]

mod common;
use common::*;
use serde_json::{json, Value};
use std::process::Command;

fn audit(state: &std::path::Path) -> Value {
    let log = state.join("imperatorium").join("decisions.jsonl");
    let text = std::fs::read_to_string(log).unwrap_or_default();
    Value::Array(
        text.lines()
            .map(|l| {
                let mut r: Value = serde_json::from_str(l).unwrap();
                r.as_object_mut().unwrap().remove("at");
                r
            })
            .collect(),
    )
}

fn label_of(case: &Value) -> String {
    format!("{} {}", case["test"].as_str().unwrap_or(""), case["which"].as_str().unwrap_or(""))
}

#[test]
fn hooks_behave_as_the_python_hooks_did() {
    let cases = read_jsonl(&golden_dir("hooks_blackbox").join("cases.jsonl"));
    assert!(cases.len() > 40);
    let fake = FakeServer::start();
    let mut f = Failures::default();
    let pid = regex::Regex::new(r#", "_hook_pid": \d+"#).unwrap();
    for case in &cases {
        let state = TempDir::new("hook");
        let places = Places::new(&[("state", &state.path)]);
        let case = places.put(case);
        let which = case["which"].as_str().unwrap();
        let park = &case["park"];
        fake.set_answer(
            "/permission/park",
            park[0].as_u64().unwrap() as u16,
            park[1].as_str().unwrap().as_bytes(),
        );
        let mut cmd = Command::new(bin());
        cmd.arg(which).current_dir(repo());
        clean_env(&mut cmd, None);
        cmd.env("IMPERATORIUM_ENDPOINT", fake.url("/hook"))
            .env("IMPERATORIUM_PARK_ENDPOINT", fake.url("/permission/park"))
            .env("LOCALAPPDATA", &state.path)
            // Without IMPERATORIUM_POLICY the binary would look in
            // %APPDATA%\imperatorium: this machine's own policy.
            .env("APPDATA", state.join("roaming"))
            .env("XDG_CONFIG_HOME", state.join("config"))
            .env("XDG_STATE_HOME", &state.path)
            .env("CLAUDE_CONFIG_DIR", state.join("claude"));
        match &case["policy"] {
            Value::Null => {}
            p => {
                let path = state.join("policy.json");
                let text = match p {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                std::fs::write(&path, text).unwrap();
                cmd.env("IMPERATORIUM_POLICY", &path);
            }
        }
        for (k, v) in case["env"].as_object().unwrap() {
            cmd.env(k, v.as_str().unwrap());
        }
        fake.take();
        let (code, stdout, stderr) = run(&mut cmd, case["stdin"].as_str().unwrap().as_bytes());
        let seen = fake.take();
        let mut types: Vec<String> = seen.iter().filter_map(|(_, _, c, _)| c.clone()).collect();
        types.sort();
        types.dedup();
        // Since 2026-11-15 a park carries the hook's own pid (so the window
        // drops a request whose hook has gone): checked, then left out of
        // the comparison, since it differs every run.
        for (_, p, _, b) in &seen {
            if p == "/permission/park" {
                assert!(pid.is_match(&String::from_utf8_lossy(b)), "a park without the hook's pid: {}", label_of(&case));
            }
        }
        let got = json!({
            "code": code,
            "stdout": String::from_utf8_lossy(&stdout),
            "requests": seen.iter().map(|(_, p, _, b)| json!([p, pid.replace(&String::from_utf8_lossy(b), "").into_owned()])).collect::<Vec<_>>(),
            "content_types": types,
            "audit": audit(&state.path),
        });
        let want = &case["want"];
        let label = || {
            format!(
                "{} {} {:.100} (stderr {:.200})",
                case["test"].as_str().unwrap(),
                which,
                case["stdin"].as_str().unwrap(),
                String::from_utf8_lossy(&stderr)
            )
        };
        let diff = ["code", "stdout", "requests", "content_types"]
            .iter()
            .find_map(|k| first_difference(&want[*k], &got[*k], k, true))
            .or_else(|| first_difference(&want["audit"], &got["audit"], "audit", false));
        f.check(label, diff);
    }
    f.finish("hooks_blackbox");
}

/// The Network area (2026-12-12): a PreToolUse hook reads the hosts the
/// call names from the whole call, on the session's machine, and sends them
/// as `net` - hosts and ports only; its PostToolUse sends none.
#[test]
fn a_pre_tool_hook_names_the_hosts_its_call_reaches() {
    let fake = FakeServer::start();
    let state = TempDir::new("hook-net");
    let send = |stdin: Value| -> Value {
        let mut cmd = Command::new(bin());
        cmd.arg("hook").current_dir(repo());
        clean_env(&mut cmd, None);
        cmd.env("IMPERATORIUM_ENDPOINT", fake.url("/hook"))
            .env("IMPERATORIUM_PARK_ENDPOINT", fake.url("/permission/park"))
            .env("LOCALAPPDATA", &state.path)
            .env("APPDATA", state.join("roaming"))
            .env("CLAUDE_CONFIG_DIR", state.join("claude"));
        fake.take();
        let (code, _, stderr) = run(&mut cmd, stdin.to_string().as_bytes());
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
        let seen = fake.take();
        assert_eq!(seen.len(), 1);
        serde_json::from_slice(&seen[0].3).unwrap()
    };
    let long = format!("echo {} && ssh -p 2222 deploy@build01.example uptime", "x".repeat(400));
    let body = send(json!({"hook_event_name": "PreToolUse", "session_id": "s1", "cwd": state.path.to_string_lossy(),
                           "tool_name": "Bash", "tool_use_id": "t1", "tool_input": {"command": long}}));
    assert_eq!(body["net"], json!([{"kind": "ssh", "host": "build01.example", "port": 2222, "via": "ssh"}]),
               "read from the whole command, past the 300 characters the activity view keeps: {body}");
    let web = send(json!({"hook_event_name": "PreToolUse", "session_id": "s1", "cwd": "", "tool_name": "WebFetch",
                          "tool_use_id": "t2", "tool_input": {"url": "https://docs.example.com/a?token=secret", "prompt": "p"}}));
    assert_eq!(web["net"], json!([{"kind": "web", "host": "docs.example.com", "via": "WebFetch"}]));
    assert!(!web["net"].to_string().contains("secret"), "never a URL's path or query");
    let post = send(json!({"hook_event_name": "PostToolUse", "session_id": "s1", "cwd": "", "tool_name": "WebFetch",
                           "tool_use_id": "t2", "tool_input": {"url": "https://docs.example.com/a"}}));
    assert!(post.get("net").is_none(), "{post}");
    let plain = send(json!({"hook_event_name": "PreToolUse", "session_id": "s1", "cwd": "", "tool_name": "Read",
                            "tool_use_id": "t3", "tool_input": {"file_path": "a.txt"}}));
    assert!(plain.get("net").is_none(), "nothing named, nothing sent: {plain}");
    // The sessions a call started (launches.rs): from its command and the
    // id `claude --bg` printed, read before the output is dropped.
    let out = "  claude attach b27d9c75    open in this terminal\n  claude stop b27d9c75      stop this session\n";
    let started = send(json!({"hook_event_name": "PostToolUse", "session_id": "s1", "cwd": "", "tool_name": "Bash", "tool_use_id": "t4",
                              "tool_input": {"command": "ssh devhost 'cd x && claude --bg -n probe \"hi\"'"},
                              "tool_response": {"stdout": out, "stderr": "", "interrupted": false}}));
    assert_eq!(started["started"], json!([{"mode": "bg", "host": "devhost", "id": "b27d9c75", "name": "probe"}]), "{started}");
    assert!(started.get("tool_response").is_none(), "the output itself is not sent");
    // Work it left to the machine's scheduler (scheduled.rs, 2026-12-14),
    // read from the whole command, with the call's id kept.
    let task = send(json!({"hook_event_name": "PostToolUse", "session_id": "s1", "cwd": "", "tool_name": "PowerShell", "tool_use_id": "t5",
                           "tool_input": {"command": format!("# {}\nschtasks /Create /TN \"Nightly Build\" /TR \"C:\\tools\\build.cmd\" /SC DAILY /ST 02:30 /F", "x".repeat(400))}}));
    assert_eq!(task["os_scheduled"], json!([{"scheduler": "schtasks", "op": "create", "name": "Nightly Build",
                                            "when": "/sc DAILY /st 02:30", "command": "C:\\tools\\build.cmd"}]), "{task}");
    assert_eq!(task["tool_use_id"], "t5");
    let none = send(json!({"hook_event_name": "PostToolUse", "session_id": "s1", "cwd": "", "tool_name": "Bash", "tool_use_id": "t6",
                           "tool_input": {"command": "schtasks /query /fo list"}}));
    assert!(none.get("os_scheduled").is_none(), "a query makes nothing: {none}");
}
