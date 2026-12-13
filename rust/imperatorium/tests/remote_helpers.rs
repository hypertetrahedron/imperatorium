//! Helpers on remote hosts (2026-12-08): a session on a host uses the tools
//! through its tunnel, with the host's token; its Helper runs on the host
//! over ssh (the stub `ssh` answers as `claude -p` would there); the host
//! gets its token and MCP registration at start. Nothing real is reached.
#![cfg(windows)]

mod common;
use common::dispatch::Rig;
use common::*;
use serde_json::{json, Value};
use std::time::Duration;

const S: &str = "dddddddd-1111-4111-8111-00000000000d";

fn call(rig: &Rig, method: &str, path: &str, body: Option<&Value>, token: Option<&str>) -> (u16, Value) {
    let url = format!("http://127.0.0.1:{}{path}", rig.hook_port);
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(60)).build();
    let mut req = if method == "POST" { agent.post(&url) } else { agent.get(&url) };
    req = req.set("Content-Type", "application/json");
    if let Some(t) = token {
        req = req.set("X-Imperatorium-Host-Token", t);
    }
    let got = match body {
        Some(b) => req.send_string(&b.to_string()),
        None => req.call(),
    };
    match got {
        Ok(r) => (r.status(), serde_json::from_str(&r.into_string().unwrap_or_default()).unwrap_or(Value::Null)),
        Err(ureq::Error::Status(c, r)) => (c, serde_json::from_str(&r.into_string().unwrap_or_default()).unwrap_or(Value::Null)),
        Err(e) => panic!("{e}"),
    }
}

fn token(rig: &Rig) -> String {
    let path = rig.d.state.parent().unwrap().join("provider-host-tokens.json");
    let t = wait_until(Duration::from_secs(15), || std::fs::read_to_string(&path).ok()).expect("the host token is made");
    serde_json::from_str::<Value>(&t).unwrap()["pi"].as_str().unwrap().to_string()
}

#[test]
fn a_remote_sessions_helper_runs_on_its_host_through_the_tunnel() {
    let rig = Rig::remote(json!({"providers": {"openrouter": {"enabled": false}}}));
    rig.remote_rows(json!([{"sessionId": S, "cwd": "/home/les/src/die-reader", "kind": "interactive", "pid": 4242,
                            "status": "idle", "name": "die-1"}]),
                    &[json!({"sessionId": S, "pid": 4242})]);
    rig.remote_row(S);

    // Without the host's token nothing is answered; with it, only that
    // host's own sessions act.
    let (code, _) = call(&rig, "POST", "/api/x/start", Some(&json!({"model": "haiku", "brief": "x", "caller_sid": S})), None);
    assert_eq!(code, 403);
    let tok = token(&rig);
    let (code, _) = call(&rig, "POST", "/api/x/start", Some(&json!({"model": "haiku", "brief": "x", "caller_sid": S})), Some("wrong"));
    assert_eq!(code, 403);
    let (_, nobody) = call(&rig, "POST", "/api/x/start", Some(&json!({"model": "haiku", "brief": "x",
        "caller_sid": "eeeeeeee-0000-4000-8000-000000000000"})), Some(&tok));
    assert_eq!(nobody["ok"], false, "{nobody}");
    // A background session's MCP server is not told its session id: its
    // process lineage (the session's claude among its ancestors) finds it.
    let (_, by_pid) = call(&rig, "POST", "/api/x/start", Some(&json!({"model": "haiku", "brief": "by pid",
        "caller_pids": [999, 4242, 1], "wait": 0})), Some(&tok));
    assert_eq!(by_pid["caller"], format!("pi/{S}"), "{by_pid}");
    let (_, list) = call(&rig, "GET", "/api/x/sessions?filter=helpers&caller_pids=7,4242", None, Some(&tok));
    assert!(list["sessions"].is_array(), "{list}");
    // A session that calls before the host's next poll lists it: its own
    // SessionStart, through this tunnel, vouches for it.
    const NEW: &str = "eeeeeeee-2222-4222-8222-00000000000e";
    rig.remote_hook("SessionStart", NEW, json!({"cwd": "/home/les/src/die-reader", "source": "startup"}));
    let (_, early) = call(&rig, "POST", "/api/x/start", Some(&json!({"model": "haiku", "brief": "early", "caller_sid": NEW, "wait": 0})), Some(&tok));
    assert_eq!(early["caller"], format!("pi/{NEW}"), "{early}");
    // Paths that act on this machine's files are not reachable from a host.
    let (code, _) = call(&rig, "POST", "/api/relay", Some(&json!({"task": "x"})), Some(&tok));
    assert_eq!(code, 404);

    // The host's session starts a Helper: it runs there, in its checkout.
    let (_, r) = call(&rig, "POST", "/api/x/start", Some(&json!({"model": "haiku", "brief": "Is the reader sound?",
        "attach": ["files:notes.md"], "caller_sid": S, "wait": 0})), Some(&tok));
    assert_eq!(r["ok"], true, "{r}");
    let (q, helper) = (r["id"].as_str().unwrap().to_string(), r["session"].as_str().unwrap().to_string());
    assert_eq!(r["caller"], format!("pi/{S}"), "the caller is the host's session: {r}");
    let (_, done) = call(&rig, "POST", "/api/x/wait", Some(&json!({"conditions": [{"request": q}], "seconds": 20, "caller_sid": S})), Some(&tok));
    assert_eq!(done["met"], true, "{done}");
    let (_, got) = call(&rig, "GET", &format!("/api/x/inspect?id={q}&caller_sid={S}"), None, Some(&tok));
    assert_eq!(got["state"], "completed", "{got}");
    assert!(got["reply_page"]["text"].as_str().unwrap().starts_with("remote answer to: Is the reader sound?"), "{got}");
    let log = std::fs::read_to_string(rig.ssh.as_ref().unwrap().join("helper.log")).unwrap();
    assert!(log.contains("cd /home/les/src/die-reader "), "{log}");
    assert!(log.contains("exec c -p --output-format json"), "the host's own claude: {log}");
    assert!(log.contains(&format!("IMPERATORIUM_HELPER={helper}")), "{log}");
    assert!(log.contains("remote file text"), "the attachment was read on the host: {log}");
    let calls = std::fs::read_to_string(rig.ssh.as_ref().unwrap().join("stub.log")).unwrap();
    assert!(calls.contains(&format!("rm -f \"$HOME/.claude/imperatorium/helpers/{helper}.pid\"")), "its pid file is removed on the host: {calls}");

    // A follow-up resumes it there; its owner may message it directly.
    let (_, f) = call(&rig, "POST", "/api/x/send", Some(&json!({"to": helper, "text": "and the tests?", "wait": 20, "caller_sid": S})), Some(&tok));
    assert_eq!(f["state"], "completed", "{f}");
    let log = std::fs::read_to_string(rig.ssh.as_ref().unwrap().join("helper.log")).unwrap();
    assert!(log.contains("--resume"), "{log}");

    // The host's sessions see it, and a write Helper gets a worktree there.
    let (_, list) = call(&rig, "GET", &format!("/api/x/sessions?filter=helpers&caller_sid={S}"), None, Some(&tok));
    assert!(list["sessions"].as_array().unwrap().iter().any(|h| h["handle"] == helper.as_str()), "{list}");
    let (_, w) = call(&rig, "POST", "/api/x/start", Some(&json!({"model": "haiku", "brief": "write it", "access": "write",
        "caller_sid": S, "wait": 20})), Some(&tok));
    assert_eq!(w["ok"], true, "{w}");
    assert_eq!(w["worktree"], "/home/les/src/die-reader/.claude/worktrees/helper-1", "{w}");
    // A remote session whose mod is not beating takes no requests: said plainly.
    let (_, to_remote) = call(&rig, "POST", "/api/x/send", Some(&json!({"to": format!("pi/{S}"), "text": "hi"})), Some(&tok));
    assert_eq!(to_remote["ok"], false, "{to_remote}");

    // The host was set up at start: its token and port, for host-tools.
    let tools = wait_until(Duration::from_secs(30), || std::fs::read_to_string(rig.ssh.as_ref().unwrap().join("hosttools.log")).ok())
        .expect("host-tools ran");
    let sent: Value = serde_json::from_str(tools.trim()).unwrap();
    assert_eq!((sent["token"].as_str(), sent["port"].as_u64(), sent["claude"].as_str()), (Some(tok.as_str()), Some(8792), Some("c")));
}
