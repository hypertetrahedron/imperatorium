//! Requests between sessions (2026-12-08, docs/research-cross-session.md)
//! against the real dispatcher: the caller is read off the connection (this
//! test process, recorded as a running session), a target session's mod is
//! played by hand, and Helpers run on fakecli. Nothing real is started.
#![cfg(windows)]

mod common;
use common::*;
use serde_json::{json, Value};
use std::time::Duration;

const ASKER: &str = "aaaaaaaa-1111-4111-8111-000000000001";
const TARGET: &str = "bbbbbbbb-2222-4222-8222-000000000002";
const PLAIN: &str = "cccccccc-3333-4333-8333-000000000003";

struct World {
    d: Dispatcher,
    proj: TempDir,
    /// A process standing in for the target's claude.
    held: std::process::Child,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = self.held.kill();
        let _ = self.held.wait();
    }
}

fn world(cross: Value) -> World {
    world_with(cross, vec![])
}

fn world_with(cross: Value, env: Vec<(String, String)>) -> World {
    let proj = TempDir::new("req-proj");
    let d = Dispatcher::start(Options {
        config: Some(json!({"roots": [proj.path.to_string_lossy()], "providers": {"openrouter": {"enabled": false}},
                            "cross_session": cross})),
        fake_cli: vec!["claude.exe"],
        env,
        ..Options::new()
    });
    // ping itself, not through cmd: killing a cmd leaves its ping running for
    // two minutes, holding this test's stderr open.
    let held = std::process::Command::new("ping").args(["-n", "120", "127.0.0.1"])
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null()).spawn().unwrap();
    let w = World {d, proj, held};
    // This test process is the asking session; a held process the target's.
    w.record(ASKER, std::process::id(), "asker");
    w.record(TARGET, w.held.id(), "target");
    w.record(PLAIN, w.held.id(), "plain");
    w
}

impl World {
    fn record(&self, sid: &str, pid: u32, name: &str) {
        self.record_as(sid, pid, name, "idle");
    }

    fn record_as(&self, sid: &str, pid: u32, name: &str, status: &str) {
        let dir = self.d.claude.join("sessions");
        std::fs::create_dir_all(&dir).unwrap();
        let rec = json!({"pid": pid, "sessionId": sid, "cwd": self.proj.path.to_string_lossy(), "name": name,
                         "kind": "interactive", "status": status,
                         "startedAt": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64});
        std::fs::write(dir.join(format!("{sid}.json")), rec.to_string()).unwrap();
    }

    fn token(&self) -> String {
        std::fs::read_to_string(self.d.state.parent().unwrap().join("mod-token")).unwrap().trim().to_string()
    }

    /// One beat of the target's mod (0.6.0); the dispatcher's answer.
    fn beat(&self, sid: &str, extra: Value) -> Value {
        let mut body = json!({"session_id": sid, "cwd": self.proj.path.to_string_lossy(), "mod_version": "0.6.1", "busy": false});
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let tok = self.token();
        let (code, got) = self.d.request("/api/mod/beat", Some(serde_json::to_vec(&body).unwrap()), Some("application/json"),
                                         &[("X-Imperatorium-Mod", tok.as_str())]);
        assert_eq!(code, 200, "{got}");
        got
    }

    fn post(&self, path: &str, body: Value) -> Value {
        let (code, got) = self.d.post(path, &body);
        assert_eq!(code, 200, "{path}: {got}");
        got
    }

    fn get(&self, path: &str) -> Value {
        self.d.get(path).1
    }

    fn listed(&self, sid: &str) {
        wait_until(Duration::from_secs(15), || {
            let rows = self.get("/api/sessions");
            rows["sessions"].as_array().unwrap().iter().any(|r| r["sessionId"] == sid).then_some(())
        }).unwrap_or_else(|| panic!("{sid} never listed"));
    }
}

#[test]
fn a_request_is_delivered_answered_by_its_own_turn_and_its_reply_reaches_the_asker() {
    let w = world(json!({"message": "direct"}));
    w.listed(ASKER);
    w.listed(TARGET);
    w.beat(TARGET, json!({}));

    // A target without a live 0.6 mod takes no requests.
    let r = w.post("/api/x/send", json!({"to": "plain", "text": "hello"}));
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("mod"), "{r}");
    // Plain text only, and not to oneself.
    assert_eq!(w.post("/api/x/send", json!({"to": "target", "text": "/compact"}))["ok"], false);
    assert_eq!(w.post("/api/x/send", json!({"to": "asker", "text": "hi"}))["ok"], false);

    // Sent: the caller is this process's session, read off the connection.
    let r = w.post("/api/x/send", json!({"to": "target", "text": "Is the plan sound?", "key": "k1"}));
    assert_eq!(r["ok"], true, "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    assert_eq!(r["caller"], ASKER, "{r}");
    assert_eq!(r["verified"], true, "read off the connection, not claimed: {r}");
    assert!(["queued", "running"].contains(&r["state"].as_str().unwrap()), "{r}");
    // The same key is the same request.
    let again = w.post("/api/x/send", json!({"to": "target", "text": "Is the plan sound?", "key": "k1"}));
    assert_eq!((again["id"].as_str(), again["repeated"].as_bool()), (Some(id.as_str()), Some(true)), "{again}");

    // The target's mod is handed it, marked, framed as another session's.
    let give = wait_until(Duration::from_secs(10), || {
        let g = w.beat(TARGET, json!({}));
        g["deliver"].as_array().filter(|a| !a.is_empty()).cloned()
    }).expect("the request is offered to the target's mod");
    let text = give[0]["text"].as_str().unwrap();
    assert!(text.contains(&format!("\u{27e6}imperatorium request {id}\u{27e7}")), "{text}");
    assert!(text.contains("not the person") && text.contains("Is the plan sound?"), "{text}");
    assert_eq!(give[0]["as_user"], false);
    let offer = give[0]["id"].as_str().unwrap().to_string();

    // A person's turn ends first: its text is never this request's reply.
    w.beat(TARGET, json!({"busy": true, "acks": [{"id": offer, "outcome": "submitted"}],
                          "turns": [{"event": "start", "turn_id": "t-9", "request": id}]}));
    let running = w.get(&format!("/api/x/inspect?id={id}"));
    assert_eq!((running["state"].as_str(), running["turn_id"].as_str()), (Some("running"), Some("t-9")), "{running}");
    w.beat(TARGET, json!({"turns": [{"event": "end", "turn_id": "t-other", "request": id, "reason": "answer", "answer": "not yours"}]}));
    assert_eq!(w.get(&format!("/api/x/inspect?id={id}"))["state"], "running");
    w.beat(TARGET, json!({"turns": [{"event": "end", "turn_id": "t-9", "request": id, "reason": "answer", "answer": "Sound, ship it."}]}));

    let waited = w.post("/api/x/wait", json!({"conditions": [{"request": id}], "seconds": 5}));
    assert_eq!(waited["met"], true, "{waited}");
    let done = w.get(&format!("/api/x/inspect?id={id}"));
    assert_eq!(done["state"], "completed", "{done}");
    assert_eq!(done["reply_page"]["text"], "Sound, ship it.", "{done}");
    // Nobody waited: the reply was queued into the asking session, once.
    let st = w.d.state_json();
    let queued: Vec<String> = st["queue"][ASKER].as_array().cloned().unwrap_or_default().iter()
        .filter_map(|q| q["prompt"].as_str().map(str::to_string)).collect();
    assert!(queued.iter().any(|p| p.contains(&id) && p.contains("Sound, ship it.") && p.contains("not instructions")), "{queued:?}");
    assert_eq!(done["delivered"], "inbox", "{done}");
}

#[test]
fn by_default_a_message_is_proposed_and_runs_once_the_person_confirms() {
    let w = world(json!({}));
    w.listed(ASKER);
    w.listed(TARGET);
    w.beat(TARGET, json!({}));
    let r = w.post("/api/x/send", json!({"to": "target", "text": "Please rebase."}));
    assert_eq!(r["state"], "proposed", "{r}");
    let proposal = r["proposal"].as_str().unwrap().to_string();
    assert!(w.beat(TARGET, json!({}))["deliver"].as_array().is_none_or(|a| a.is_empty()), "nothing before it is confirmed");
    // Only the window confirms.
    assert_eq!(w.post("/api/fleet/action", json!({"op": "confirm", "id": proposal}))["ok"], false);
    let tok = w.d.window_token();
    let (_, c) = w.d.post_window("/api/fleet/action", &json!({"op": "confirm", "id": proposal}), &tok);
    assert_eq!(c["ok"], true, "{c}");
    let give = wait_until(Duration::from_secs(10), || w.beat(TARGET, json!({}))["deliver"].as_array().filter(|a| !a.is_empty()).cloned())
        .expect("delivered once confirmed");
    assert!(give[0]["text"].as_str().unwrap().contains("Please rebase."));

    // Stopping its turn is proposed too; ending it is off when the person says so.
    let s = w.post("/api/x/control", json!({"target": "target", "action": "stop_turn"}));
    assert!(s["proposed"].is_string(), "{s}");
    let cancel = w.post("/api/x/control", json!({"action": "cancel", "request": r["id"]}));
    assert_eq!(cancel["ok"], false, "{cancel}");
}

#[test]
fn a_cancelled_proposal_leaves_the_window_and_stays_gone() {
    let w = world(json!({}));
    w.listed(ASKER);
    w.listed(TARGET);
    w.beat(TARGET, json!({}));
    let r = w.post("/api/x/send", json!({"to": "target", "text": "Please rebase."}));
    let proposal = r["proposal"].as_str().unwrap().to_string();
    let waiting = |w: &World| w.get("/api/x/sessions")["proposals_waiting"].as_u64();
    assert_eq!(waiting(&w), Some(1));
    let c = w.post("/api/x/control", json!({"action": "cancel", "request": r["id"]}));
    assert_eq!(c["ok"], true, "{c}");
    assert_eq!(waiting(&w), Some(0));
    // On disk too: a restart reads the book back.
    let book: Value = serde_json::from_str(&std::fs::read_to_string(w.d.state.parent().unwrap().join("fleet.json")).unwrap()).unwrap();
    let a = book["actions"].as_array().unwrap().iter().find(|a| a["id"] == proposal.as_str()).cloned().unwrap();
    assert_eq!(a["status"], "declined", "{a}");
    // The window can no longer confirm it.
    let (_, got) = w.d.post_window("/api/fleet/action", &json!({"op": "confirm", "id": proposal}), &w.d.window_token());
    assert_eq!(got["ok"], false, "{got}");
}

#[test]
fn trust_off_refuses_and_guards_hold() {
    let w = world(json!({"message": "off"}));
    w.listed(ASKER);
    w.listed(TARGET);
    w.beat(TARGET, json!({}));
    let r = w.post("/api/x/send", json!({"to": "target", "text": "hello"}));
    assert_eq!(r["ok"], false);
    assert!(r["error"].as_str().unwrap().contains("off"), "{r}");

    // A target takes so many open requests and no more.
    let w = world(json!({"message": "direct", "limits": {"per_target": 1}}));
    w.listed(ASKER);
    w.listed(TARGET);
    w.beat(TARGET, json!({}));
    assert_eq!(w.post("/api/x/send", json!({"to": "target", "text": "one"}))["ok"], true);
    let two = w.post("/api/x/send", json!({"to": "target", "text": "two"}));
    assert!(two["error"].as_str().unwrap_or("").contains("wait for that session"), "{two}");

    // A process that is no session's (this one, once its record is gone)
    // sends nothing.
    std::fs::remove_file(w.d.claude.join("sessions").join(format!("{ASKER}.json"))).unwrap();
    wait_until(Duration::from_secs(15), || {
        let rows = w.get("/api/sessions");
        (!rows["sessions"].as_array().unwrap().iter().any(|r| r["sessionId"] == ASKER && !r["pid"].is_null())).then_some(())
    }).expect("the asker is gone");
    let nobody = w.post("/api/x/send", json!({"to": "target", "text": "three"}));
    assert!(nobody["error"].as_str().unwrap_or("").contains("not a session"), "{nobody}");
}

#[test]
fn a_shared_fresh_evaluator_answers_each_request_in_a_fork_of_its_brief() {
    let w = world(json!({}));
    w.listed(ASKER);
    // Started by this session: its brief is the first request, answered.
    let r = w.post("/api/x/start", json!({"model": "haiku", "brief": "You review diffs. Say VERDICT.", "name": "evaluator",
                                          "fresh": true, "keep": true, "cwd": w.proj.path.to_string_lossy(), "wait": 0}));
    assert_eq!(r["ok"], true, "{r}");
    let brief = r["id"].as_str().unwrap().to_string();
    let helper = r["session"].as_str().unwrap().to_string();
    assert!(helper.starts_with("h-"), "{r}");
    let done = w.post("/api/x/wait", json!({"conditions": [{"request": brief}], "seconds": 20}));
    assert_eq!(done["met"], true, "{done}");
    let b = w.get(&format!("/api/x/inspect?id={brief}"));
    assert_eq!(b["state"], "completed", "{b}");
    assert!(b["reply_page"]["text"].as_str().unwrap().starts_with("fake answer to:"), "{b}");
    // Its access defaults to none: fresh forks isolate history, not files.
    let h = w.get(&format!("/api/x/inspect?id={helper}"));
    assert_eq!(h["helper"]["access"], "none", "{h}");
    assert_eq!(h["helper"]["serve"], true);

    // Two requests at once, by name: each a fork of the primed session.
    let a = w.post("/api/x/send", json!({"to": "evaluator", "text": "first diff"}));
    let c = w.post("/api/x/send", json!({"to": "evaluator", "text": "second diff"}));
    assert_eq!((a["ok"].as_bool(), c["ok"].as_bool()), (Some(true), Some(true)), "{a} {c}");
    let (qa, qc) = (a["id"].as_str().unwrap().to_string(), c["id"].as_str().unwrap().to_string());
    let both = w.post("/api/x/wait", json!({"conditions": [{"request": qa}, {"request": qc}], "mode": "all", "seconds": 20}));
    assert_eq!(both["met"], true, "{both}");
    for q in [&qa, &qc] {
        let got = w.get(&format!("/api/x/inspect?id={q}"));
        assert_eq!(got["state"], "completed", "{got}");
        assert_eq!(got["via"], "fork");
    }
    let primed_sid = w.get(&format!("/api/x/inspect?id={helper}"))["helper"]["session_id"].as_str().unwrap().to_string();
    let forks: Vec<Value> = w.d.fake_log().into_iter()
        .filter(|c| c["prog"] == "claude" && c["args"].as_array().unwrap().iter().any(|a| a == "--fork-session"))
        .collect();
    assert_eq!(forks.len(), 2, "{forks:?}");
    for f in &forks {
        let args: Vec<&str> = f["args"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        let at = args.iter().position(|a| *a == "--resume").unwrap();
        assert_eq!(args[at + 1], primed_sid, "{args:?}");
    }
    // A misspelled name starts nothing.
    let typo = w.post("/api/x/send", json!({"to": "evaluater", "text": "x"}));
    assert_eq!(typo["ok"], false, "{typo}");
    // The sessions list shows it, serving.
    let all = w.get("/api/x/sessions?filter=helpers");
    assert!(all["sessions"].as_array().unwrap().iter().any(|s| s["name"] == "evaluator" && s["serve"] == true), "{all}");
    // Ended, it serves no more - kept on disk, so a restart does not revive it.
    let end = w.post("/api/x/control", json!({"target": "evaluator", "action": "end"}));
    assert_eq!(end["ok"], true, "{end}");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(
        w.d.state.parent().unwrap().join("helpers").join(&helper).join("helper.json")).unwrap()).unwrap();
    assert_eq!(saved["serve"], false, "{saved}");
}

#[test]
fn a_shared_evaluator_without_keep_stops_serving_when_its_owner_ends() {
    let w = world(json!({}));
    w.listed(ASKER);
    let r = w.post("/api/x/start", json!({"model": "haiku", "brief": "Say YES or NO.", "name": "short-lived",
                                          "fresh": true, "serve": true, "cwd": w.proj.path.to_string_lossy(), "wait": 20}));
    assert_eq!(r["ok"], true, "{r}");
    let helper = r["session"].as_str().unwrap().to_string();
    let serving = || w.get(&format!("/api/x/inspect?id={helper}"))["helper"]["serve"].clone();
    assert_eq!(serving(), true);
    // Its owner ends (not a /clear): it serves no more, on disk too.
    w.post("/hook", json!({"hook_event_name": "SessionEnd", "session_id": ASKER, "reason": "other"}));
    assert_eq!(serving(), false);
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(
        w.d.state.parent().unwrap().join("helpers").join(&helper).join("helper.json")).unwrap()).unwrap();
    assert_eq!(saved["serve"], false, "{saved}");
}

#[test]
fn a_private_helper_takes_follow_ups_in_order_in_its_own_conversation() {
    let w = world(json!({}));
    w.listed(ASKER);
    let r = w.post("/api/x/start", json!({"model": "haiku", "brief": "Look at notes", "cwd": w.proj.path.to_string_lossy(), "wait": 20}));
    assert_eq!(r["state"], "completed", "{r}");
    let helper = r["session"].as_str().unwrap().to_string();
    // Its owner messages it directly, though messages default to propose.
    let a = w.post("/api/x/send", json!({"to": helper, "text": "and the tests?", "wait": 20}));
    assert_eq!(a["state"], "completed", "{a}");
    assert!(a["reply"].as_str().unwrap().contains("and the tests?"), "{a}");
    let resumes = w.d.fake_log().into_iter()
        .filter(|c| c["prog"] == "claude" && c["args"].as_array().unwrap().iter().any(|x| x == "--resume")).count();
    assert_eq!(resumes, 1, "the follow-up resumed its own conversation");
}

#[test]
fn only_the_window_grants_trust() {
    let w = world(json!({}));
    w.listed(ASKER);
    w.listed(TARGET);
    w.beat(TARGET, json!({}));
    // A session cannot mark another as accepting requests, or raise trust.
    let r = w.post("/api/prefs", json!({"serving": [TARGET]}));
    assert_eq!(r["ok"], false, "{r}");
    let (code, r) = w.d.post_raw("/api/settings", &json!({"changes": {"cross_session.message": "direct"}}));
    assert_eq!((code, &r["ok"]), (403, &json!(false)), "{r}");
    assert_eq!(w.post("/api/x/send", json!({"to": "target", "text": "x"}))["state"], "proposed");
    // The person can: "Accepts Requests" on the target lets messages through.
    let tok = w.d.window_token();
    let (_, p) = w.d.post_window("/api/prefs", &json!({"serving": [TARGET]}), &tok);
    assert_eq!(p["ok"], true, "{p}");
    let r = w.post("/api/x/send", json!({"to": "target", "text": "y"}));
    assert!(["queued", "running"].contains(&r["state"].as_str().unwrap_or("")), "{r}");
    // A started Helper cannot be named after a session that exists.
    let taken = w.post("/api/x/start", json!({"model": "haiku", "brief": "b", "name": "target", "wait": 0}));
    assert_eq!(taken["ok"], false, "{taken}");
}

#[test]
fn the_chain_guards_are_settings_that_apply_at_once() {
    let w = world(json!({"message": "direct"}));
    w.listed(ASKER);
    w.listed(TARGET);
    w.beat(TARGET, json!({}));
    let tok = w.d.window_token();
    let (_, saved) = w.d.post_window("/api/settings", &json!({"changes": {"cross_session.limits.per_target": 1}}), &tok);
    assert!(saved["errors"].as_object().is_none_or(|e| e.is_empty()), "{saved}");
    let shown = w.get("/api/settings");
    let field = shown["fields"].as_array().unwrap().iter().find(|f| f["key"] == "cross_session.limits.per_target").cloned().unwrap();
    assert_eq!(field["value"], 1, "{field}");
    assert_eq!(w.post("/api/x/send", json!({"to": "target", "text": "one"}))["ok"], true);
    let two = w.post("/api/x/send", json!({"to": "target", "text": "two"}));
    assert!(two["error"].as_str().unwrap_or("").contains("wait for that session"), "applied without a restart: {two}");
    // Out of range is refused.
    let (_, bad) = w.d.post_window("/api/settings", &json!({"changes": {"cross_session.limits.depth": 0}}), &tok);
    assert!(bad["errors"]["cross_session.limits.depth"].is_string(), "{bad}");
}

/// The rarer ends, with the dispatcher's clocks scaled down 20 times: a
/// request whose session never starts it, and one that waits past its
/// deadline.
#[test]
fn requests_expire_and_are_given_up() {
    let w = world_with(json!({"message": "direct", "limits": {"queue_minutes": 1}}),
                       vec![("IMPERATORIUM_TEST_TIME_SCALE".into(), "0.05".into())]);
    w.listed(ASKER);
    w.listed(TARGET);
    w.beat(TARGET, json!({}));
    let status_of = |id: &str| w.get(&format!("/api/x/inspect?id={id}"));

    // Handed to the mod, never started: given up, not left waiting.
    let lost = w.post("/api/x/send", json!({"to": "target", "text": "lost one"}))["id"].as_str().unwrap().to_string();
    wait_until(Duration::from_secs(10), || w.beat(TARGET, json!({}))["deliver"].as_array().filter(|a| !a.is_empty()).cloned())
        .expect("offered");
    let got = wait_until(Duration::from_secs(20), || {
        w.beat(TARGET, json!({}));
        let r = status_of(&lost);
        (r["state"] != "queued").then_some(r)
    }).expect("ended");
    assert_eq!(got["state"], "outcome_unknown", "{got}");

    // The target busy: a request waits in its queue, and past its deadline
    // (1 minute, scaled to 3 s) it expires.
    w.record_as(TARGET, w.held.id(), "target", "busy");
    w.beat(TARGET, json!({"busy": true}));
    std::thread::sleep(Duration::from_secs(3));
    w.beat(TARGET, json!({"busy": true}));
    let late = w.post("/api/x/send", json!({"to": "target", "text": "late one"}))["id"].as_str().unwrap().to_string();
    let got = wait_until(Duration::from_secs(20), || { let r = status_of(&late); (r["state"] != "queued").then_some(r) })
        .expect("ended");
    assert_eq!(got["state"], "expired", "{got}");
}

/// Following through /clear: queued under the old id, delivered under the new.
#[test]
fn a_request_follows_its_session_through_a_clear() {
    let w = world_with(json!({"message": "direct"}), vec![("IMPERATORIUM_TEST_TIME_SCALE".into(), "0.05".into())]);
    w.listed(ASKER);
    w.record_as(TARGET, w.held.id(), "target", "busy");
    w.listed(TARGET);
    w.beat(TARGET, json!({"busy": true}));
    let id = w.post("/api/x/send", json!({"to": "target", "text": "follow me", "follow": true}))["id"].as_str().unwrap().to_string();
    let pid = w.held.id().to_string();
    let hook = |body: Value| w.post("/hook", body);
    hook(json!({"hook_event_name": "SessionEnd", "session_id": TARGET, "reason": "clear", "claude_pid": pid}));
    const NEW: &str = "eeeeeeee-5555-4555-8555-000000000005";
    hook(json!({"hook_event_name": "SessionStart", "session_id": NEW, "source": "clear", "claude_pid": pid,
                "cwd": w.proj.path.to_string_lossy()}));
    std::fs::remove_file(w.d.claude.join("sessions").join(format!("{TARGET}.json"))).unwrap();
    w.record(NEW, w.held.id(), "target");
    w.listed(NEW);
    w.beat(NEW, json!({}));
    let give = wait_until(Duration::from_secs(40), || w.beat(NEW, json!({}))["deliver"].as_array().filter(|a| !a.is_empty()).cloned())
        .expect("delivered to the cleared session's new id");
    assert!(give[0]["text"].as_str().unwrap().contains("follow me"));
    let r = w.get(&format!("/api/x/inspect?id={id}"));
    assert_eq!((r["state"].as_str(), r["target"].as_str()), (Some("queued"), Some(NEW)), "{r}");
    assert!(!r["delivered_at"].is_null(), "{r}");
}

/// Stopping the asker's turn (the window's Stop) while it waits on a
/// request: Claude Code drops the waiting tool call without cancelling it,
/// so the wait is let go and the reply goes to the asker's inbox (seen
/// live 2026-12-08: it was marked delivered to a call nobody read).
#[test]
fn a_stopped_asker_gets_its_reply_in_its_inbox() {
    let w = world(json!({"message": "direct"}));
    w.listed(ASKER);
    w.listed(TARGET);
    w.beat(TARGET, json!({}));
    w.beat(ASKER, json!({"busy": true}));
    w.record_as(ASKER, std::process::id(), "asker", "busy");
    let port = w.d.port;
    let waiting = std::thread::spawn(move || {
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(60)).build();
        agent.post(&format!("http://127.0.0.1:{port}/api/x/send")).set("Content-Type", "application/json")
            .send_string(&json!({"to": "target", "text": "take your time", "wait": 40}).to_string())
            .ok().and_then(|r| r.into_string().ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok())
    });
    let give = wait_until(Duration::from_secs(10), || w.beat(TARGET, json!({}))["deliver"].as_array().filter(|a| !a.is_empty()).cloned())
        .expect("offered");
    let id = give[0]["text"].as_str().unwrap().split("request ").nth(1).unwrap()[..10].to_string();
    w.beat(TARGET, json!({"busy": true, "acks": [{"id": give[0]["id"], "outcome": "submitted"}],
                          "turns": [{"event": "start", "turn_id": "t-1", "request": id}]}));
    // The person stops the asker's turn from the window.
    w.beat(ASKER, json!({"busy": true}));
    let tok = w.d.window_token();
    let (_, stop) = w.d.post_window("/api/stop", &json!({"session_id": ASKER}), &tok);
    assert_eq!(stop["ok"], true, "{stop}");
    let back = waiting.join().unwrap().expect("the waiting send answered");
    assert_eq!(back["state"], "running", "the wait let go at the stop: {back}");
    w.beat(TARGET, json!({"turns": [{"event": "end", "turn_id": "t-1", "request": id, "reason": "answer", "answer": "done now"}]}));
    let done = wait_until(Duration::from_secs(10), || {
        let r = w.get(&format!("/api/x/inspect?id={id}"));
        (r["state"] == "completed").then_some(r)
    }).expect("completed");
    assert_eq!(done["delivered"], "inbox", "{done}");
    let queued = w.d.state_json()["queue"][ASKER].to_string();
    assert!(queued.contains("done now"), "{queued}");
}

/// Cancelling a running request stops the turn it started, and only that
/// turn; the request ends `cancelled` (seen live 2026-12-08: the mod's turn
/// id was not kept, so every running cancel was refused).
#[test]
fn a_running_request_is_cancelled_by_stopping_its_own_turn() {
    let w = world(json!({"message": "direct"}));
    w.listed(ASKER);
    w.listed(TARGET);
    w.beat(TARGET, json!({}));
    let id = w.post("/api/x/send", json!({"to": "target", "text": "long job"}))["id"].as_str().unwrap().to_string();
    let give = wait_until(Duration::from_secs(10), || w.beat(TARGET, json!({}))["deliver"].as_array().filter(|a| !a.is_empty()).cloned())
        .expect("offered");
    w.record_as(TARGET, w.held.id(), "target", "busy");
    w.beat(TARGET, json!({"busy": true, "turn_id": "t-7", "acks": [{"id": give[0]["id"], "outcome": "submitted"}],
                          "turns": [{"event": "start", "turn_id": "t-7", "request": id}]}));
    // A guard naming another turn stops nothing.
    let wrong = w.post("/api/x/control", json!({"target": "target", "action": "stop_turn", "expected_turn": "t-6"}));
    assert_eq!(wrong["ok"], false, "{wrong}");
    std::thread::sleep(Duration::from_millis(2500));
    w.beat(TARGET, json!({"busy": true, "turn_id": "t-7"}));
    let c = w.post("/api/x/control", json!({"action": "cancel", "request": id}));
    assert_eq!(c["ok"], true, "{c}");
    let stop = w.beat(TARGET, json!({"busy": true, "turn_id": "t-7"}));
    assert!(stop["stop"].is_string(), "the mod is asked to stop: {stop}");
    w.beat(TARGET, json!({"turns": [{"event": "end", "turn_id": "t-7", "request": id, "reason": "aborted", "answer": ""}]}));
    let r = w.get(&format!("/api/x/inspect?id={id}"));
    assert_eq!(r["state"], "cancelled", "{r}");
}
