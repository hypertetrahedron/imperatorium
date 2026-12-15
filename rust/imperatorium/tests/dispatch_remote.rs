//! Ports of test_dispatcher.py's RemoteHooks, RemoteWork, RemoteRouting,
//! HookOnlyListener and RemoteConversation: sessions on another machine.
//!
//! The host `pi` is reached through a stub `ssh` (IMPERATORIUM_SSH, see
//! tests/common/dispatch.rs `Rig::remote`): its polls answer a file, an
//! injection is logged, a `claude --bg` prints an id. Hooks arrive as the
//! host's tunnel delivers them, on the hook-only listener.
#![cfg(windows)]
mod common;
use common::dispatch::*;
use serde_json::{json, Value};

const RSID: &str = OTHER;
const RCWD: &str = "/home/les/src/die-reader";
const RSOCK: &str = "/tmp/cc-msg-r.sock";

fn remote_live(rig: &Rig, status: &str, socket: &str) -> Value {
    rig.remote_rows(
        json!([{"sessionId": RSID, "cwd": RCWD, "kind": "interactive", "pid": 112015,
                "status": status, "name": "die-1"}]),
        &[json!({"sessionId": RSID, "messagingSocketPath": socket, "pid": 112015})],
    );
    rig.remote_row(RSID)
}

fn remote_hook(rig: &Rig, event: &str, extra: Value) -> Value {
    let mut body = json!({"messaging_socket": RSOCK, "messaging_token": "rtok"});
    merge(&mut body, &extra);
    let (code, got) = rig.remote_hook(event, RSID, body);
    assert_eq!(code, 200, "{got}");
    got
}

fn row(rig: &Rig) -> Value {
    rig.remote_row(RSID)
}

fn attention(r: &Value) -> bool {
    r["attention"] == json!(true)
}

// ----------------------------------------------------------- RemoteHooks

#[test]
fn a_remote_session_becomes_dispatchable_once_its_hook_reports() {
    let rig = Rig::remote(json!({}));
    assert_eq!(remote_live(&rig, "idle", RSOCK)["dispatchable"], json!(false));
    remote_hook(&rig, "SessionStart", json!({}));
    assert_eq!(row(&rig)["dispatchable"], json!(true));
    // Its token is kept under the host's key.
    assert_eq!(rig.tokens()[format!("pi/{RSID}")], json!("rtok"));
}

#[test]
fn remote_records_are_kept_under_the_host() {
    let rig = Rig::remote(json!({}));
    remote_hook(&rig, "SessionStart", json!({}));
    let state = rig.state_json();
    assert!(state["sessions"].get(format!("pi/{RSID}")).is_some(), "{state}");
    assert!(state["sessions"].get(RSID).is_none(), "{state}");
}

#[test]
fn a_host_cannot_forget_a_local_session() {
    // Anything on that host can post to its end of the tunnel. It must not
    // be able to make a session on this machine unreachable.
    let rig = Rig::remote(json!({}));
    let socket = rig.live(SID, "idle", json!({}));
    rig.start_hook(SID, "tok", &socket);
    rig.remote_hook("SessionEnd", SID, json!({}));
    assert_eq!(rig.tokens()[SID], json!("tok"));
}

#[test]
fn a_host_cannot_repoint_a_local_session() {
    let rig = Rig::remote(json!({}));
    let socket = rig.live(SID, "idle", json!({}));
    rig.start_hook(SID, "tok", &socket);
    rig.remote_hook("Stop", SID, json!({"messaging_socket": "/tmp/evil", "messaging_token": "evil"}));
    let local = rig.row(SID);
    assert_eq!(local["dispatchable"], json!(true));
    assert_eq!(local["socket"], json!(socket));
    assert_eq!(rig.tokens()[SID], json!("tok"));
    assert_eq!(rig.tokens()[format!("pi/{SID}")], json!("evil")); // its own record, not ours
}

#[test]
fn a_remote_permission_prompt_raises_attention() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "busy", RSOCK);
    remote_hook(&rig, "SessionStart", json!({}));
    remote_hook(&rig, "Notification", json!({"notification_type": "permission_prompt"}));
    let r = row(&rig);
    assert!(attention(&r), "{r}");
    assert!(r["attention_reason"].as_str().is_some_and(|s| !s.is_empty()));
}

#[test]
fn a_remote_stop_clears_it() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "idle", RSOCK);
    remote_hook(&rig, "Notification", json!({"notification_type": "permission_prompt"}));
    remote_hook(&rig, "Stop", json!({}));
    // The permission prompt is cleared; what is left is a complete turn.
    assert_eq!(row(&rig)["attention_reason"], json!("complete"));
}

#[test]
fn a_rebound_remote_socket_invalidates_the_token() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "idle", "/tmp/new.sock");
    remote_hook(&rig, "SessionStart", json!({"messaging_socket": "/tmp/old.sock"}));
    let r = row(&rig);
    assert_eq!(r["dispatchable"], json!(false));
    assert_eq!(r["stale_credential"], json!(true));
}

#[test]
fn remote_events_say_which_host() {
    let rig = Rig::remote(json!({}));
    remote_hook(&rig, "SessionStart", json!({}));
    assert_eq!(rig.events()[0]["host"], json!("pi"));
}

// ------------------------------------------------------------ RemoteWork

#[test]
fn a_remote_row_carries_the_numbers_its_host_read() {
    // The stub host has no channel to read transcripts with (that is a
    // second ssh, `imperatorium remote-channel`), so what is checked here is
    // that a remote row has a `work` of its own and no `stat` leaks out.
    let rig = Rig::remote(json!({}));
    let r = remote_live(&rig, "idle", RSOCK);
    assert!(r.get("stat").is_none());
    assert_eq!(r["work"]["alive"], json!(true), "{r}");
    assert_eq!(r["work"]["processes"], json!(0));
}

#[test]
fn without_them_the_work_is_empty_rather_than_local() {
    // A transcript of the same id exists on THIS machine: a remote row
    // must not be read from it.
    let rig = Rig::remote(json!({}));
    rig.transcript(RSID, &chat_lines(RSID, &[("user", "hi"), ("assistant", "yo")], 5));
    let r = remote_live(&rig, "idle", RSOCK);
    assert_eq!(r["work"]["cache_expires_at"], Value::Null, "{r}");
    assert_eq!(r["work"]["context_tokens"], Value::Null);
}

#[test]
fn refresh_reaches_the_fleet() {
    let rig = Rig::remote(json!({}));
    assert_eq!(rig.post("/api/remote/refresh", &json!({})).1, json!({"ok": true, "hosts": 1}));
}

// --------------------------------------------------------- RemoteRouting

fn sent_over_ssh(rig: &Rig) -> String {
    rig.injected().join("\n")
}

fn started(rig: &Rig) -> Vec<String> {
    rig.ssh_log().into_iter().filter(|l| l.contains("--bg")).collect()
}

#[test]
fn a_prompt_to_a_remote_session_goes_over_ssh() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "idle", RSOCK);
    remote_hook(&rig, "SessionStart", json!({}));
    rig.invalidate();
    let out = rig.dispatch(json!({"prompt": "go", "session_id": RSID}));
    assert_eq!(out["ok"], json!(true), "{out}");
    let sent = sent_over_ssh(&rig);
    assert!(sent.contains(RSOCK), "{sent}");
    assert!(sent.contains("inbox-send"));
    assert!(sent.contains("{\"type\": \"auth\", \"token\": \"rtok\"}"), "{sent}");
    assert!(sent.contains("do not use SendMessage"), "{sent}");
    assert!(sent.contains("\\n\\ngo\""), "{sent}");
}

#[test]
fn a_remote_session_without_a_token_is_refused() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "idle", RSOCK);
    let out = rig.dispatch(json!({"prompt": "go", "session_id": RSID}));
    assert_eq!(out["ok"], json!(false), "{out}");
    assert!(rig.injected().is_empty());
}

#[test]
fn a_remote_failure_is_reported() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "idle", RSOCK);
    remote_hook(&rig, "SessionStart", json!({}));
    std::fs::write(rig.ssh.as_ref().unwrap().join("fail.txt"), "Connection refused").unwrap();
    let out = rig.dispatch(json!({"prompt": "go", "session_id": RSID}));
    assert_eq!(out["ok"], json!(false), "{out}");
    assert!(out["error"].as_str().unwrap().contains("Connection refused"), "{out}");
}

#[test]
fn a_remote_project_injects_into_its_live_session() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "idle", RSOCK);
    remote_hook(&rig, "SessionStart", json!({}));
    rig.invalidate();
    let out = rig.dispatch(json!({"project": "pi/die-reader", "prompt": "go", "confirm": true}));
    assert_eq!(out["action"], json!("inject"), "{out}");
    assert!(started(&rig).is_empty());
}

#[test]
fn a_remote_project_with_nothing_live_goes_to_the_background() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "idle", RSOCK); // listed, but no hook has reported a token
    let out = rig.dispatch(json!({"project": "pi/die-reader", "prompt": "go", "confirm": true}));
    assert_eq!(out["action"], json!("remote"), "{out}");
    let bg = started(&rig);
    assert_eq!(bg.len(), 1, "{bg:?}");
    assert!(bg[0].contains(&format!("cd {RCWD} && c --bg")) && bg[0].ends_with(" go"), "{}", bg[0]);
}

#[test]
fn inject_mode_to_a_remote_project_refuses_rather_than_starting() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "idle", RSOCK);
    let out = rig.dispatch(json!({"project": "pi/die-reader", "prompt": "go", "mode": "inject", "confirm": true}));
    assert_eq!(out["ok"], json!(false), "{out}");
    assert!(started(&rig).is_empty());
}

#[test]
fn background_mode_never_injects_remotely() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "idle", RSOCK);
    remote_hook(&rig, "SessionStart", json!({}));
    rig.invalidate();
    rig.dispatch(json!({"project": "pi/die-reader", "prompt": "go", "mode": "background", "confirm": true}));
    assert!(rig.injected().is_empty());
    assert_eq!(started(&rig).len(), 1);
}

#[test]
fn a_local_project_never_picks_a_remote_session() {
    let rig = Rig::remote(json!({}));
    rig.remote_rows(
        json!([{"sessionId": RSID, "cwd": rig.cwd, "kind": "interactive", "pid": 112015,
                "status": "idle", "name": "die-1"}]),
        &[json!({"sessionId": RSID, "messagingSocketPath": RSOCK})],
    );
    rig.remote_row(RSID);
    remote_hook(&rig, "SessionStart", json!({}));
    rig.invalidate();
    // inject mode, so that nothing falls through to a window.
    let out = rig.dispatch(json!({"project": "laser-ledger", "prompt": "go", "mode": "inject"}));
    assert_eq!(out["ok"], json!(false), "{out}");
    assert!(rig.injected().is_empty());
}

#[test]
fn a_remote_session_is_never_focused_as_a_local_pid() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "idle", RSOCK);
    let (_, out) = rig.post("/api/focus", &json!({"session_id": RSID}));
    assert_eq!(out["ok"], json!(false), "{out}");
    assert!(out["error"].as_str().unwrap().contains("on pi"), "{out}");
    assert!(out.get("url").is_none());
}

// ------------------------------------------------------- HookOnlyListener
// The tunnel lands here, so this is what every process on the host sees.

#[test]
fn hooks_are_accepted_and_tagged_with_the_listeners_host() {
    let rig = Rig::remote(json!({}));
    let (code, _) = rig.remote_hook(
        "SessionStart",
        RSID,
        json!({"messaging_socket": RSOCK, "messaging_token": "rtok"}),
    );
    assert_eq!(code, 200);
    assert!(rig.tokens().get(format!("pi/{RSID}")).is_some());
}

#[test]
fn dispatch_is_not_reachable_from_the_host() {
    let rig = Rig::remote(json!({}));
    let socket = rig.live(SID, "idle", json!({}));
    rig.start_hook(SID, "tok", &socket);
    let (code, _) = rig.tunnel_post("/api/dispatch", &json!({"session_id": SID, "prompt": "rm -rf"}));
    assert_eq!(code, 404);
    assert!(rig.received(&socket).is_empty());
}

#[test]
fn nothing_else_is_either() {
    let rig = Rig::remote(json!({}));
    for path in ["/api/focus", "/api/decide", "/api/pending", "/permission/decide"] {
        assert_eq!(rig.tunnel_post(path, &json!({})).0, 404, "{path}");
    }
}

// ------------------------------------------------------ remote permission requests

/// POST `body` as JSON; the answer, parsed.
fn post_json(url: &str, body: Value) -> Option<Value> {
    let r = ureq::post(url).set("Content-Type", "application/json").send_string(&body.to_string()).ok()?;
    serde_json::from_str(&r.into_string().ok()?).ok()
}

/// Park through the tunnel on a thread; the request as /api/pending lists it.
fn park_remote(rig: &Rig, body: Value) -> (std::thread::JoinHandle<(u16, Value)>, Value) {
    let url = format!("http://127.0.0.1:{}/permission/park", rig.hook_port);
    let send = body.to_string();
    let parked = std::thread::spawn(move || {
        match ureq::post(&url).set("Content-Type", "application/json").send_string(&send) {
            Ok(r) => (r.status(), serde_json::from_str(&r.into_string().unwrap_or_default()).unwrap_or(Value::Null)),
            Err(ureq::Error::Status(c, _)) => (c, Value::Null),
            Err(e) => panic!("{e}"),
        }
    });
    let mut item = Value::Null;
    eventually("the remote request is in the window", || {
        item = rig.get("/api/pending").1["pending"].as_array().and_then(|a| a.first().cloned()).unwrap_or(Value::Null);
        !item.is_null()
    });
    (parked, item)
}

#[test]
fn a_hosts_permission_request_shows_here_under_its_name_and_the_answer_goes_back() {
    let rig = Rig::remote(json!({}));
    let (parked, item) = park_remote(&rig, json!({
        "session_id": RSID, "cwd": "/home/les/src/die-reader", "tool_name": "Bash",
        "tool_input": {"command": "rm -rf build"}, "wait": 604800.0,
        // What a host says about itself does not count: the listener names it.
        "_host": "somewhere-else", "_hook_pid": 1}));
    assert_eq!(item["host"], "pi", "{item}");
    assert_eq!(item["input"], "rm -rf build");
    assert!(item.get("hook_pid").is_none(), "a pid over there means nothing here: {item}");
    let (code, _) = rig.post("/api/decide", &json!({"id": item["id"], "verdict": "allow"}));
    assert_eq!(code, 200);
    let (code, answer) = parked.join().unwrap();
    assert_eq!((code, answer["verdict"].clone()), (200, json!("allow")), "{answer}");
}

#[test]
fn a_hosts_request_left_to_the_console_falls_through_there() {
    let rig = Rig::remote(json!({}));
    let (parked, item) = park_remote(&rig, json!({
        "session_id": RSID, "cwd": "/home/les/src/die-reader", "tool_name": "Edit",
        "tool_input": {"file_path": "/home/les/src/die-reader/a.rs"}, "wait": 604800.0}));
    rig.post("/api/decide", &json!({"id": item["id"], "verdict": "pass"}));
    let (_, answer) = parked.join().unwrap();
    assert!(answer["verdict"].is_null(), "{answer}");
    assert!(rig.get("/api/pending").1["pending"].as_array().unwrap().is_empty());
}

#[test]
fn a_request_whose_hook_has_gone_leaves_the_window() {
    // Claude Code ends the hook when the person interrupts: the card must
    // not stay up for the week it would otherwise wait.
    let rig = Rig::remote(json!({}));
    let mut gone = std::process::Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
    let pid = gone.id();
    gone.wait().unwrap();
    let url = rig.url("/permission/park");
    let started = std::time::Instant::now();
    let parked = std::thread::spawn(move || {
        post_json(&url, json!({"session_id": SID, "cwd": "C:\\w", "tool_name": "Bash",
            "tool_input": {"command": "ls"}, "wait": 604800.0, "_hook_pid": pid}))
    });
    let answer = parked.join().unwrap().expect("an answer");
    assert!(answer["verdict"].is_null(), "{answer}");
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "{:?}", started.elapsed());
    assert!(rig.get("/api/pending").1["pending"].as_array().unwrap().is_empty());
}

#[test]
fn a_request_whose_hook_still_runs_stays() {
    let rig = Rig::remote(json!({}));
    let url = rig.url("/permission/park");
    let me = std::process::id();
    let parked = std::thread::spawn(move || {
        post_json(&url, json!({"session_id": SID, "cwd": "C:\\w", "tool_name": "Bash",
            "tool_input": {"command": "ls"}, "wait": 604800.0, "_hook_pid": me}))
    });
    let mut item = Value::Null;
    eventually("the request is in the window", || {
        item = rig.get("/api/pending").1["pending"].as_array().and_then(|a| a.first().cloned()).unwrap_or(Value::Null);
        !item.is_null()
    });
    // Several of the two-second checks later, still there.
    std::thread::sleep(std::time::Duration::from_secs(5));
    assert_eq!(rig.get("/api/pending").1["pending"].as_array().unwrap().len(), 1);
    rig.post("/api/decide", &json!({"id": item["id"], "verdict": "allow"}));
    assert_eq!(parked.join().unwrap().unwrap()["verdict"], "allow");
}

#[test]
fn a_local_park_cannot_claim_a_host() {
    let rig = Rig::remote(json!({}));
    let url = rig.url("/permission/park");
    let parked = std::thread::spawn(move || {
        post_json(&url, json!({"session_id": SID, "cwd": "C:\\w", "tool_name": "Bash",
            "tool_input": {"command": "ls"}, "wait": 60.0, "_host": "pi"})).map(|_| 200u16)
    });
    let mut item = Value::Null;
    eventually("the local request is in the window", || {
        item = rig.get("/api/pending").1["pending"].as_array().and_then(|a| a.first().cloned()).unwrap_or(Value::Null);
        !item.is_null()
    });
    assert!(item.get("host").is_none(), "{item}");
    rig.post("/api/decide", &json!({"id": item["id"], "verdict": "deny"}));
    assert_eq!(parked.join().unwrap(), Some(200));
}

// ----------------------------------------------------- RemoteConversation

#[test]
fn a_local_session_never_goes_to_a_host() {
    let rig = Rig::remote(json!({}));
    rig.live(SID, "idle", json!({}));
    rig.transcript(SID, &chat_lines(SID, &[("user", "hi")], 1));
    let before = rig.ssh_log().iter().filter(|l| l.contains("remote-channel")).count();
    let got = rig.get(&format!("/api/conversation?session={SID}")).1;
    assert_eq!(got["items"].as_array().unwrap().len(), 1, "{got}");
    let after = rig.ssh_log().iter().filter(|l| l.contains("remote-channel")).count();
    assert_eq!(before, after);
}

// ------------------------------------------------------- provider profiles
// A host's session on OpenRouter (2026-12-02): the profile goes to the host
// with a token, never the key; the host's helper asks for the key through
// its tunnel, which answers that token alone.

const PKEY: &str = "test-key-0123456789abcdef";

fn provider_rig() -> (Rig, String) {
    let rig = Rig::remote(json!({"providers": {"openrouter": {"enabled": false},
        "local": {"label": "Local GW", "base_url": "http://127.0.0.1:9/gw", "models": ["acme/coder-1"]}}}));
    let token = rig.d.window_token();
    let (_, r) = rig.d.post_window("/api/providers/key", &json!({"name": "local", "key": PKEY}), &token);
    assert_eq!(r["ok"], true, "{r}");
    remote_live(&rig, "idle", RSOCK);
    (rig, token)
}

fn installed(rig: &Rig) -> String {
    std::fs::read_to_string(rig.ssh.as_ref().unwrap().join("install.log")).unwrap_or_default()
}

#[test]
fn a_hosts_session_on_a_provider_gets_the_profile_and_never_the_key() {
    let (rig, token) = provider_rig();
    let (_, out) = rig.d.post_window("/api/dispatch", &json!({"project": "pi/die-reader", "host": "pi", "prompt": "go",
        "mode": "background", "confirm": true, "model": "acme/coder-1"}), &token);
    assert_eq!(out["action"], json!("remote"), "{out}");
    let log = installed(&rig);
    assert!(log.starts_with("pi ") || log.contains("provider install local"), "{log}");
    assert!(!log.contains(PKEY), "the key never goes to the host: {log}");
    let body: Value = serde_json::from_str(log.lines().skip(1).collect::<Vec<_>>().join("
").trim()).unwrap();
    assert_eq!(body["port"], 8792);
    assert_eq!(body["settings"]["env"]["ANTHROPIC_BASE_URL"], "http://127.0.0.1:9/gw");
    assert_eq!(body["settings"]["env"]["IMPERATORIUM_PROFILE"], "local");
    let host_token = body["token"].as_str().unwrap().to_string();
    assert!(host_token.len() >= 32, "{host_token}");
    let bg = started(&rig);
    assert_eq!(bg.len(), 1, "{bg:?}");
    assert!(bg[0].contains("c --settings \"$HOME/.claude/imperatorium/profiles/local.settings.json\" --bg"), "{}", bg[0]);
    assert!(bg[0].contains("--model acme/coder-1"), "{}", bg[0]);

    // The host's helper, through the tunnel: the key for its own token only.
    let (code, got) = rig.tunnel_post("/provider/key", &json!({"name": "local", "token": host_token}));
    assert_eq!((code, got["key"].as_str()), (200, Some(PKEY)), "{got}");
    let (_, got) = rig.tunnel_post("/provider/key", &json!({"name": "local", "token": "x".repeat(43)}));
    assert!(got.get("key").is_none() && got["error"].as_str().unwrap().contains("wrong token"), "{got}");
    let (_, got) = rig.tunnel_post("/provider/key", &json!({"name": "local"}));
    assert!(got.get("key").is_none(), "{got}");
    let (_, got) = rig.tunnel_post("/provider/key", &json!({"name": "nope", "token": host_token}));
    assert!(got.get("key").is_none(), "{got}");
    // The same token next time: a session already on the host keeps working.
    rig.d.post_window("/api/dispatch", &json!({"project": "pi/die-reader", "host": "pi", "prompt": "again",
        "mode": "background", "confirm": true, "model": "acme/coder-1"}), &token);
    assert!(installed(&rig).matches(&host_token).count() >= 2);
}

#[test]
fn only_the_window_starts_a_hosts_session_on_a_provider() {
    let (rig, _) = provider_rig();
    let out = rig.dispatch(json!({"project": "pi/die-reader", "prompt": "go", "mode": "background", "confirm": true,
        "model": "acme/coder-1", "provider": "local"}));
    assert_eq!(out["action"], json!("remote"), "{out}");
    assert!(installed(&rig).is_empty());
    let bg = started(&rig);
    assert!(!bg[0].contains("--settings") && !bg[0].contains("acme/coder-1"), "{}", bg[0]);
}

// ------------------------------------------------------- Network area

/// The Network area (2026-12-12): a host's session's hooks name the hosts
/// its calls reach (read on the host); they come through the tunnel and are
/// drawn from that session's node, under its host-qualified key - and a
/// host's hook can only ever speak for its own sessions.
#[test]
fn a_remote_sessions_named_hosts_are_drawn_from_its_node() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "busy", RSOCK);
    remote_hook(&rig, "SessionStart", json!({}));
    remote_hook(&rig, "PreToolUse", json!({"tool_name": "Bash", "tool_use_id": "t1", "tool_input": {"command": "ssh db1"},
                                            "net": [{"kind": "ssh", "host": "db1", "port": 22, "via": "ssh"}]}));
    let (code, m) = rig.get("/api/map");
    assert_eq!(code, 200);
    let links = m["network"]["links"].as_array().cloned().unwrap_or_default();
    let key = format!("pi/{RSID}");
    let l = links.iter().find(|l| l["to"] == "net:db1").unwrap_or_else(|| panic!("{}", m["network"]));
    assert_eq!(l["from"], json!(key), "from the host's session's node");
    assert_eq!(l["live"], true, "its call runs");
    assert!(!links.iter().any(|l| l["from"] == json!(RSID)), "never under a bare id, which could be a local session's");
}

/// Sessions a session's command started (2026-12-12; launches.rs): a local
/// session's `ssh pi 'claude --bg ...'` reports the id `claude --bg`
/// printed; the host's session with that id hangs from it on the Map - and
/// the match is kept in the store.
#[test]
fn a_session_started_by_a_command_hangs_from_the_session_that_ran_it() {
    let rig = Rig::remote(json!({}));
    remote_live(&rig, "busy", RSOCK);
    let (code, _) = rig.post("/hook", &json!({"hook_event_name": "PostToolUse", "session_id": SID, "cwd": "C:\\w",
        "tool_name": "Bash", "tool_use_id": "t9",
        "started": [{"mode": "bg", "host": "pi", "id": &RSID[..8], "name": "die-1"}, {"mode": "evil"}]}));
    assert_eq!(code, 200);
    let (code, m) = rig.get("/api/map");
    assert_eq!(code, 200);
    let key = format!("pi/{RSID}");
    let n = m["nodes"].as_array().unwrap().iter().find(|n| n["id"] == json!(key)).cloned().unwrap_or_else(|| panic!("{m}"));
    assert_eq!(n["parent"], json!(SID), "{n}");
    assert_eq!(n["parent_via"], "command");
    assert_eq!(n["parent_probable"], false, "matched by its id");
    // Kept in the state file, which is written a moment after the answer.
    eventually("the parent is kept", || rig.state_json()["launched"][&key]["parent"] == json!(SID));
}
