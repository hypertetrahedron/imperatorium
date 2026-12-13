//! Helpers (2026-12-04, docs/research-multi-model.md) against the real
//! dispatcher, with fakecli as claude.exe: a Helper starts as a print-mode
//! run with its brief on stdin and its fences on the command line, answers a
//! caller that waits, takes a follow-up in the same session, and stops when
//! asked. Nothing real is started.
#![cfg(windows)]

mod common;
use common::*;
use serde_json::{json, Value};
use std::time::Duration;

fn args(c: &Value) -> Vec<String> {
    c["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap_or("").to_string()).collect()
}

/// The print-mode calls fakecli logged, in order.
fn print_calls(d: &Dispatcher, n: usize) -> Vec<Value> {
    wait_until(Duration::from_secs(15), || {
        let c: Vec<Value> = d.fake_log().into_iter().filter(|c| c["prog"] == "claude" && c.get("stdin").is_some()).collect();
        (c.len() >= n).then_some(c)
    })
    .unwrap_or_else(|| panic!("fewer than {n} print runs: {:?}", d.fake_log()))
}

fn after(a: &[String], flag: &str) -> Option<String> {
    a.iter().position(|x| x == flag).and_then(|i| a.get(i + 1)).cloned()
}

#[test]
fn a_helper_answers_takes_a_follow_up_and_never_writes() {
    let tmp = TempDir::new("helpers");
    let proj = tmp.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("notes.md"), "the plan: ship it").unwrap();
    let p = proj.to_string_lossy().into_owned();
    let d = Dispatcher::start(Options {
        config: Some(json!({"roots": [tmp.path.to_string_lossy()], "providers": {"openrouter": {"enabled": false}}})),
        fake_cli: vec!["claude.exe"],
        ..Options::new()
    });

    // Refused before anything runs.
    let (_, r) = d.post("/api/helper", &json!({"model": "haiku", "brief": "x", "cwd": p, "access": "write"}));
    assert_eq!(r["ok"], false, "{r}");
    let (_, r) = d.post("/api/helper", &json!({"model": "gpt-9 nova", "brief": "x", "cwd": p}));
    assert!(r["error"].as_str().unwrap().contains("no model called"), "{r}");
    let (_, r) = d.post("/api/helper", &json!({"model": "haiku", "brief": "", "cwd": p}));
    assert_eq!(r["ok"], false, "{r}");
    let (_, r) = d.post("/api/helper", &json!({"model": "haiku", "brief": "x", "cwd": p, "depth": 1}));
    assert!(r["error"].as_str().unwrap().contains("cannot start Helpers"), "{r}");

    // Started, answered to the caller that waits.
    let (_, r) = d.post("/api/helper", &json!({"model": "Haiku", "brief": "Is this plan sound?", "cwd": p,
                                               "attach": ["files:notes.md"], "title": "plan check"}));
    assert_eq!(r["ok"], true, "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    let sid = r["session_id"].as_str().unwrap().to_string();
    assert_eq!((r["model"].as_str(), r["provider"].as_str()), (Some("haiku"), Some("claude")), "{r}");
    assert!(r["budget"].is_null(), "no spend limit unless the person sets one: {r}");
    let (_, h) = d.get(&format!("/api/helper?id={id}&wait=20"));
    assert_eq!(h["state"], "done", "{h}");
    assert_eq!(h["answer"], "fake answer to: Is this plan sound?");
    assert_eq!(h["delivered"], "tool", "the caller that waited took it: {h}");

    // What ran: print mode, the brief and the attachment on stdin, read-only
    // fences, its own permission mode, and the Helper's id for its MCP server.
    let run = &print_calls(&d, 1)[0];
    let a = args(run);
    assert_eq!(after(&a, "--session-id").as_deref(), Some(sid.as_str()));
    assert_eq!(after(&a, "--model").as_deref(), Some("haiku"));
    assert_eq!(after(&a, "--permission-mode").as_deref(), Some("dontAsk"));
    assert_eq!(after(&a, "--tools").as_deref(), Some("Read,Grep,Glob,Bash"));
    let dis = a.iter().position(|x| x == "--disallowedTools").unwrap();
    assert!(a[dis..].iter().any(|x| x == "Edit") && a[dis..].iter().any(|x| x == "Write"), "{a:?}");
    assert!(!a.iter().any(|x| x.contains("bypass")), "{a:?}");
    let stdin = run["stdin"].as_str().unwrap();
    assert!(stdin.starts_with("Is this plan sound?"), "{stdin}");
    assert!(stdin.contains("<attachment name=\"notes.md\">\nthe plan: ship it\n</attachment>"), "{stdin}");
    assert_eq!(run["helper"], id.as_str());
    assert!(run["session_env"].as_array().unwrap().is_empty(), "no session's variables leak in: {run}");

    // A follow-up resumes the same session.
    let (_, r) = d.post("/api/helper/send", &json!({"id": id, "text": "And the risks?"}));
    assert_eq!(r["ok"], true, "{r}");
    let (_, h) = d.get(&format!("/api/helper?id={id}&wait=20"));
    assert_eq!((h["state"].as_str(), h["turns"].as_u64()), (Some("done"), Some(2)), "{h}");
    let run = &print_calls(&d, 2)[1];
    assert_eq!(after(&args(run), "--resume").as_deref(), Some(sid.as_str()));
    assert_eq!(run["stdin"], "And the risks?");

    // Listed, and kept on disk.
    let (_, l) = d.get("/api/helpers");
    assert_eq!(l["helpers"][0]["id"], id.as_str(), "{l}");
    assert!(l["helpers"][0].get("answer").is_none(), "the list cuts answers: {l}");
    assert!(d.state.parent().unwrap().join("helpers").join(&id).join("helper.json").is_file());
}

#[test]
fn a_helper_stops_when_asked_and_a_released_wait_returns() {
    let tmp = TempDir::new("helpers-stop");
    let proj = tmp.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let p = proj.to_string_lossy().into_owned();
    let d = Dispatcher::start(Options {
        config: Some(json!({"roots": [tmp.path.to_string_lossy()], "providers": {"openrouter": {"enabled": false}},
                            "helpers": {"max_running": 1, "budget_usd": 3}})),
        fake_cli: vec!["claude.exe"],
        env: vec![("FAKE_PRINT_SECONDS".into(), "60".into())],
        ..Options::new()
    });
    let (_, r) = d.post("/api/helper", &json!({"model": "haiku", "brief": "take your time", "cwd": p, "access": "none"}));
    assert_eq!(r["budget"], 3.0, "a limit the person set applies: {r}");
    let id = r["id"].as_str().unwrap().to_string();
    print_calls(&d, 1);
    // One at a time here.
    let (_, r2) = d.post("/api/helper", &json!({"model": "haiku", "brief": "another", "cwd": p}));
    assert!(r2["error"].as_str().unwrap().contains("running already"), "{r2}");
    // A wait that is let go returns at once, still running.
    let base = format!("http://127.0.0.1:{}", d.port);
    let waiter = std::thread::spawn(move || {
        let t = std::time::Instant::now();
        let body = ureq::get(&format!("{base}/api/helper?id={id}&wait=60")).call().unwrap().into_string().unwrap();
        let v: Value = serde_json::from_str(&body).unwrap();
        (v, t.elapsed())
    });
    std::thread::sleep(Duration::from_millis(800));
    let id = r["id"].as_str().unwrap().to_string();
    let (_, rel) = d.post("/api/helper/release", &json!({"id": id}));
    assert_eq!(rel["ok"], true, "{rel}");
    let (v, took) = waiter.join().unwrap();
    assert_eq!(v["state"], "running", "{v}");
    assert!(took < Duration::from_secs(20), "released, not timed out: {took:?}");
    // Stopped.
    let (_, s) = d.post("/api/helper/stop", &json!({"id": id}));
    assert_eq!(s["ok"], true, "{s}");
    let (_, h) = d.get(&format!("/api/helper?id={id}&wait=20"));
    assert_eq!(h["state"], "stopped", "{h}");
    assert_eq!(h["delivered"], "none", "stopped on purpose: nothing is queued: {h}");
}

/// Esc on the turn that waits: Claude Code cancels the MCP call, and the
/// Helper it waited for is stopped, as a foreground subagent is.
#[test]
fn a_cancelled_wait_stops_its_helper() {
    use std::io::{BufRead, Write};
    let tmp = TempDir::new("helpers-cancel");
    let proj = tmp.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let d = Dispatcher::start(Options {
        config: Some(json!({"roots": [tmp.path.to_string_lossy()], "providers": {"openrouter": {"enabled": false}}})),
        fake_cli: vec!["claude.exe"],
        env: vec![("FAKE_PRINT_SECONDS".into(), "60".into())],
        ..Options::new()
    });
    // This test process is the asking session: the MCP server below is its
    // child, so the dispatcher finds the session by the connection's owner.
    d.session_record("dddddddd-4444-4444-8444-000000000004",
                     json!({"cwd": proj.to_string_lossy(), "name": "asker", "kind": "interactive", "status": "idle"}));
    wait_until(Duration::from_secs(15), || {
        let (_, l) = d.get("/api/sessions");
        l["sessions"].as_array()?.iter().any(|r| r["name"] == "asker").then_some(())
    }).expect("the asking session is listed");
    let mut mcp = std::process::Command::new(bin())
        .arg("mcp")
        .current_dir(&proj)
        .env("IMPERATORIUM_URL", format!("http://127.0.0.1:{}", d.port))
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env_remove("IMPERATORIUM_HELPER_DEPTH")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = mcp.stdin.take().unwrap();
    let call = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "start",
        "arguments": {"model": "haiku", "brief": "think hard", "access": "none", "wait": 120}}});
    writeln!(stdin, "{call}").unwrap();
    let running = wait_until(Duration::from_secs(15), || {
        let (_, l) = d.get("/api/helpers");
        let h = l["helpers"].get(0)?.clone();
        (h["state"] == "running").then_some(h)
    }).expect("the Helper started");
    std::thread::sleep(Duration::from_millis(500));
    writeln!(stdin, "{}", json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 7}})).unwrap();
    let id = running["id"].as_str().unwrap();
    let (_, h) = d.get(&format!("/api/helper?id={id}&wait=20"));
    assert_eq!(h["state"], "stopped", "{h}");
    assert!(h["stopped_because"].as_str().is_some_and(|w| w.contains("cancelled")), "{h}");
    assert_eq!(h["delivered"], "request", "{h}");
    // The cancelled call still gets its reply line (Claude Code drops it).
    let mut line = String::new();
    std::io::BufReader::new(mcp.stdout.take().unwrap()).read_line(&mut line).unwrap();
    assert!(line.contains("\"id\":7"), "{line}");
    drop(stdin);
    let _ = mcp.kill();
    let _ = mcp.wait();
}

/// A Helper that writes gets a git worktree of its own, from the branch the
/// session has checked out, asks in its own permission mode (so its prompts
/// park in the window), and its answer says where the work is.
#[test]
fn a_writing_helper_works_in_a_worktree_of_its_own() {
    let tmp = TempDir::new("helpers-write");
    let proj = tmp.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    git::git(&proj, &["init", "-q", "-b", "main"]);
    git::write(&proj.join("lib.rs"), "fn parse() {}\n");
    git::git(&proj, &["add", "."]);
    git::git(&proj, &["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "init"]);
    let p = proj.to_string_lossy().into_owned();
    let d = Dispatcher::start(Options {
        config: Some(json!({"roots": [tmp.path.to_string_lossy()], "providers": {"openrouter": {"enabled": false}}})),
        fake_cli: vec!["claude.exe"],
        ..Options::new()
    });
    let (_, r) = d.post("/api/helper", &json!({"model": "sonnet", "brief": "Write tests for parse", "cwd": p, "access": "write"}));
    assert_eq!(r["ok"], true, "{r}");
    let (wt, branch) = (r["worktree"].as_str().unwrap().to_string(), r["branch"].as_str().unwrap().to_string());
    assert!(branch.starts_with("worktree-helper-"), "{r}");
    assert!(std::path::Path::new(&wt).join("lib.rs").is_file(), "a checkout of the session's branch: {wt}");
    let id = r["id"].as_str().unwrap().to_string();
    let (_, h) = d.get(&format!("/api/helper?id={id}&wait=20"));
    assert_eq!(h["state"], "done", "{h}");
    assert_eq!((h["worktree"].as_str(), h["branch"].as_str(), h["base"].as_str()), (Some(wt.as_str()), Some(branch.as_str()), Some("main")));
    let run = &print_calls(&d, 1)[0];
    let a = args(run);
    assert_eq!(after(&a, "--permission-mode").as_deref(), Some("acceptEdits"));
    assert!(!a.iter().any(|x| x == "--disallowedTools" || x == "--tools"), "{a:?}");
    assert!(std::path::Path::new(run["cwd"].as_str().unwrap()).ends_with(std::path::Path::new(&wt).file_name().unwrap()), "{run}");
    // Not a repository: refused unless asked to work in place.
    let plain = tmp.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let (_, r) = d.post("/api/helper", &json!({"model": "sonnet", "brief": "x", "cwd": plain.to_string_lossy(), "access": "write"}));
    assert!(r["error"].as_str().unwrap().contains("not a git repository"), "{r}");
    let (_, r) = d.post("/api/helper", &json!({"model": "sonnet", "brief": "x", "cwd": plain.to_string_lossy(), "access": "write", "where": "here"}));
    assert_eq!((r["ok"].as_bool(), r["where"].as_str()), (Some(true), Some("here")), "{r}");
}

/// Several Helpers waited for together: asking two models and comparing.
#[test]
fn helpers_are_waited_for_together() {
    let tmp = TempDir::new("helpers-many");
    let proj = tmp.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let p = proj.to_string_lossy().into_owned();
    let d = Dispatcher::start(Options {
        config: Some(json!({"roots": [tmp.path.to_string_lossy()], "providers": {"openrouter": {"enabled": false}}})),
        fake_cli: vec!["claude.exe"],
        env: vec![("FAKE_PRINT_SECONDS".into(), "1".into())],
        ..Options::new()
    });
    let start = |m: &str| {
        let (_, r) = d.post("/api/helper", &json!({"model": m, "brief": format!("opinion from {m}"), "cwd": p, "access": "none"}));
        r["id"].as_str().unwrap().to_string()
    };
    let (a, b) = (start("haiku"), start("sonnet"));
    let (_, got) = d.get(&format!("/api/helper/wait?ids={a},{b}&wait=30&all=1"));
    assert_eq!(got["all_done"], true, "{got}");
    let answers: Vec<&str> = got["helpers"].as_array().unwrap().iter().map(|h| h["answer"].as_str().unwrap()).collect();
    assert_eq!(answers, ["fake answer to: opinion from haiku", "fake answer to: opinion from sonnet"]);
    let (_, bad) = d.get("/api/helper/wait?ids=h-000000&wait=1");
    assert!(bad["error"].as_str().unwrap().contains("no such Helper"), "{bad}");
}
