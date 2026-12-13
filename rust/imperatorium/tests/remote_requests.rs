//! Requests to sessions on remote hosts, and forks into their Helpers
//! (2026-12-09). A host's sessions load the mod (installed by host-tools),
//! which beats through the tunnel with the host's token: its session is
//! known here as `host/sid` only. Requests reach it in a beat's reply and
//! its turn reports end them, as on this machine. A remote session's Helper
//! forks its conversation on the host, where it already is.
#![cfg(windows)]

mod common;
use common::dispatch::{eventually, merge, Rig};
use common::*;
use serde_json::{json, Value};
use std::time::Duration;

const S: &str = "dddddddd-1111-4111-8111-00000000000d";
const S2: &str = "dddddddd-2222-4222-8222-00000000000e";

fn call(rig: &Rig, method: &str, path: &str, body: Option<&Value>, header: Option<(&str, &str)>) -> (u16, Value) {
    let url = format!("http://127.0.0.1:{}{path}", rig.hook_port);
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(60)).build();
    let mut req = if method == "POST" { agent.post(&url) } else { agent.get(&url) };
    req = req.set("Content-Type", "application/json");
    if let Some((k, v)) = header {
        req = req.set(k, v);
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

fn tool(rig: &Rig, tok: &str, method: &str, path: &str, body: Option<&Value>) -> Value {
    call(rig, method, path, body, Some(("X-Imperatorium-Host-Token", tok))).1
}

/// One beat of `sid`'s mod on the host, as register.ts sends it.
fn beat(rig: &Rig, tok: &str, sid: &str, extra: Value) -> (u16, Value) {
    let mut b = json!({"session_id": sid, "cwd": "/home/les/src/die-reader", "busy": false,
                       "version": "2.1.340", "mod_version": "0.6.1", "interactive": true});
    merge(&mut b, &extra);
    call(rig, "POST", "/api/mod/beat", Some(&b), Some(("X-Imperatorium-Mod", tok)))
}

fn two_sessions(rig: &Rig) {
    rig.remote_rows(json!([
        {"sessionId": S, "cwd": "/home/les/src/die-reader", "kind": "interactive", "pid": 4242, "status": "idle", "name": "die-1"},
        {"sessionId": S2, "cwd": "/home/les/src/die-reader", "kind": "interactive", "pid": 4343, "status": "idle", "name": "die-2"}]),
        &[json!({"sessionId": S, "pid": 4242}), json!({"sessionId": S2, "pid": 4343})]);
    rig.remote_row(S);
    rig.remote_row(S2);
}

#[test]
fn a_remote_session_takes_requests_through_its_mod() {
    let rig = Rig::remote(json!({"providers": {"openrouter": {"enabled": false}},
                                 "cross_session": {"message": "direct", "stop_turn": "direct", "command": "direct"}}));
    two_sessions(&rig);
    let tok = token(&rig);
    let send = json!({"to": format!("pi/{S}"), "text": "Is the reader sound?", "caller_sid": S2, "wait": 0});

    // No mod beating for it yet: refused before anything is queued.
    let r = tool(&rig, &tok, "POST", "/api/x/send", Some(&send));
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("no live Imperatorium mod"), "{r}");

    // A mod beat needs the host's token, and a session id that is one.
    assert_eq!(beat(&rig, "wrong", S, json!({})).0, 403);
    assert_eq!(beat(&rig, &tok, "../x", json!({})).0, 400);
    let (code, b) = beat(&rig, &tok, S, json!({}));
    assert_eq!((code, &b["ok"]), (200, &json!(true)), "{b}");
    // It is that host's session, under its key, and now takes requests.
    let list = tool(&rig, &tok, "GET", &format!("/api/x/sessions?caller_sid={S2}"), None);
    let me = list["sessions"].as_array().unwrap().iter().find(|x| x["handle"] == format!("pi/{S}")).cloned().unwrap_or(Value::Null);
    assert_eq!(me["takes_requests"], true, "{list}");

    // The request reaches it in a beat's reply, marked with its id.
    let r = tool(&rig, &tok, "POST", "/api/x/send", Some(&send));
    assert_eq!(r["ok"], true, "{r}");
    let q = r["id"].as_str().unwrap().to_string();
    let mut offered = Value::Null;
    eventually("the request is offered to the host's mod", || {
        let (_, b) = beat(&rig, &tok, S, json!({}));
        offered = b["deliver"].as_array().and_then(|d| d.first()).cloned().unwrap_or(Value::Null);
        !offered.is_null()
    });
    let text = offered["text"].as_str().unwrap_or("").to_string();
    assert!(text.contains(&format!("⟦imperatorium request {q}⟧")) && text.contains("Is the reader sound?"), "{offered}");

    // Its turn starts and ends: the answer is the request's reply.
    beat(&rig, &tok, S, json!({"busy": true, "turn_id": "t1", "acks": [{"id": offered["id"], "outcome": "submitted"}],
                               "turns": [{"event": "start", "turn_id": "t1", "request": q}]}));
    beat(&rig, &tok, S, json!({"busy": false, "turns": [{"event": "end", "turn_id": "t1", "request": q, "reason": "answer",
                                                           "answer": "Sound, but the last line is skipped."}]}));
    let got = tool(&rig, &tok, "POST", "/api/x/wait", Some(&json!({"conditions": [{"request": q}], "seconds": 10, "caller_sid": S2})));
    assert_eq!(got["met"], true, "{got}");
    let got = tool(&rig, &tok, "GET", &format!("/api/x/inspect?id={q}&caller_sid={S2}"), None);
    assert_eq!(got["state"], "completed", "{got}");
    assert_eq!(got["reply_page"]["text"], "Sound, but the last line is skipped.", "{got}");

    // Another session's turn end never answers for it.
    let r = tool(&rig, &tok, "POST", "/api/x/send", Some(&send));
    let q2 = r["id"].as_str().unwrap().to_string();
    beat(&rig, &tok, S2, json!({"turns": [{"event": "end", "turn_id": "x", "request": q2, "answer": "not mine"}]}));
    let got = tool(&rig, &tok, "GET", &format!("/api/x/inspect?id={q2}&caller_sid={S2}"), None);
    assert_ne!(got["state"], "completed", "{got}");

    // Stopping its turn goes through its mod: there is no console of it here.
    beat(&rig, &tok, S, json!({"busy": true, "turn_id": "t2"}));
    let st = tool(&rig, &tok, "POST", "/api/x/control", Some(&json!({"target": format!("pi/{S}"), "action": "stop_turn", "caller_sid": S2})));
    assert_eq!(st["ok"], true, "{st}");
    let (_, b) = beat(&rig, &tok, S, json!({"busy": true, "turn_id": "t2"}));
    assert!(!b["stop"].is_null(), "the stop is handed to the mod: {b}");

    // A slash command goes to its mod as an op, under its key (found live
    // 2026-12-09: it was refused, and the op filed under the bare id).
    beat(&rig, &tok, S, json!({"busy": false}));
    let c = tool(&rig, &tok, "POST", "/api/x/control", Some(&json!({"target": format!("pi/{S}"), "action": "compact", "caller_sid": S2})));
    assert_ne!(c["ok"], false, "{c}");
    let mut ops = Value::Null;
    eventually("the command reaches the host's mod", || {
        let (_, b) = beat(&rig, &tok, S, json!({"busy": false}));
        ops = b["ops"].clone();
        ops.as_array().is_some_and(|o| !o.is_empty())
    });
    assert_eq!((ops[0]["op"].as_str(), ops[0]["args"]["command"].as_str()), (Some("command"), Some("compact")), "{ops}");

    // The permission check through the tunnel defers to the session.
    let (code, c) = call(&rig, "POST", "/api/mod/check", Some(&json!({"tool_name": "Bash", "tool_input": {"command": "ls"}})),
                         Some(("X-Imperatorium-Mod", &tok)));
    assert_eq!((code, c["verdict"].as_str()), (200, Some("ask")), "{c}");
}

#[test]
fn a_remote_sessions_helper_forks_its_conversation_and_reads_its_plan_on_the_host() {
    let rig = Rig::remote(json!({"providers": {"openrouter": {"enabled": false}}}));
    two_sessions(&rig);
    let tok = token(&rig);
    let dir = rig.ssh.as_ref().unwrap().path.clone();
    // As a resumed conversation has it: its own new slug, and its plan file
    // named only in a carried-over file-history snapshot.
    let lines = [
        json!({"type": "file-history-snapshot", "snapshot": {"trackedFileBackups": {"/home/les/.claude/plans/brave-plan.md": {"version": 1}}}}),
        json!({"type": "user", "uuid": "u1", "sessionId": S, "slug": "new-slug-of-dd", "message": {"role": "user", "content": "plan it"}}),
        json!({"type": "assistant", "uuid": "a1", "sessionId": S, "slug": "new-slug-of-dd",
               "message": {"role": "assistant", "stop_reason": "end_turn", "content": [{"type": "text", "text": "planned"}]}}),
        json!({"type": "user", "uuid": "u2", "sessionId": S, "message": {"role": "user", "content": "now ask a Helper"}}),
    ];
    std::fs::write(dir.join("transcript.jsonl"), lines.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
    // The host's answer: the first candidate that is there, after its name.
    std::fs::write(dir.join("plan.out"), "@@brave-plan\n1. Read the file.\n2. Fix the loop.\n").unwrap();

    // The plan, from the host's plan file the transcript names.
    let r = tool(&rig, &tok, "POST", "/api/x/start", Some(&json!({"model": "haiku", "brief": "Review the plan",
        "attach": ["last_plan"], "caller_sid": S, "wait": 20})));
    assert_eq!(r["ok"], true, "{r}");
    let log = std::fs::read_to_string(dir.join("helper.log")).unwrap();
    assert!(log.contains("2. Fix the loop."), "the plan went with the brief: {log}");
    assert!(!log.contains("@@brave-plan"), "{log}");
    let calls = std::fs::read_to_string(dir.join("stub.log")).unwrap();
    assert!(calls.contains("for s in new-slug-of-dd brave-plan;"), "the slug's file first, then the one it names: {calls}");

    // A fork resumes the conversation there, cut at its last finished turn
    // (the asking turn is still running).
    let r = tool(&rig, &tok, "POST", "/api/x/start", Some(&json!({"model": "haiku", "brief": "Carry on from here",
        "fork": true, "caller_sid": S, "wait": 20})));
    assert_eq!(r["ok"], true, "{r}");
    let log = std::fs::read_to_string(dir.join("helper.log")).unwrap();
    let last = log.rsplit("helpers/").next().unwrap_or("");
    assert!(last.contains(&format!("--resume {S} --resume-session-at a1 --fork-session")), "{log}");

    // No conversation on the host: said.
    std::fs::remove_file(dir.join("transcript.jsonl")).unwrap();
    let r = tool(&rig, &tok, "POST", "/api/x/start", Some(&json!({"model": "haiku", "brief": "x", "fork": true, "caller_sid": S, "wait": 0})));
    assert_eq!(r["ok"], false, "{r}");
}
