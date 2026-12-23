//! Constellations (2026-12-20, docs/research-agent-teams.md) against the
//! real dispatcher, with fakecli as claude.exe (each member's print run)
//! and wt.exe (a led constellation's lead): a flow's steps and review loop,
//! a led one's lead session and members started on their first request,
//! one writing member at a time, a stop, and the gates. Nothing real starts.
#![cfg(windows)]

mod common;
use common::*;
use serde_json::{json, Value};
use std::time::Duration;

fn repo(tmp: &TempDir) -> String {
    let proj = tmp.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    git::git(&proj, &["init", "-q", "-b", "main"]);
    git::write(&proj.join("lib.rs"), "fn parse() {}\n");
    git::git(&proj, &["add", "."]);
    git::git(&proj, &["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "init"]);
    proj.to_string_lossy().into_owned()
}

fn rig(tmp: &TempDir, env: Vec<(String, String)>) -> Dispatcher {
    Dispatcher::start(Options {
        config: Some(json!({"roots": [tmp.path.to_string_lossy()], "providers": {"openrouter": {"enabled": false}},
                            "relay": {"checks": {"proj": "exit 0"}}})),
        fake_cli: vec!["claude.exe", "wt.exe"],
        env,
        ..Options::new()
    })
}

/// A POST from a session: this test's process is one only while the post
/// runs (a record under its pid), so the gate refuses it also on CI, which
/// runs no Claude above the test.
fn post_as_session(d: &Dispatcher, path: &str, body: &Value) -> (u16, Value) {
    let sid = "eeeeeeee-5555-4555-8555-000000000005";
    d.session_record(sid, json!({"name": "asker", "kind": "interactive", "status": "busy"}));
    let got = d.post_raw(path, body);
    let _ = std::fs::remove_file(d.claude.join("sessions").join(format!("{sid}.json")));
    got
}

fn put(proj: &str, name: &str, text: &str) {
    let dir = std::path::Path::new(proj).join(".imperatorium").join("constellations");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{name}.yaml")), text).unwrap();
}

fn finished(d: &Dispatcher, id: &str) -> Value {
    wait_until(Duration::from_secs(90), || {
        let (_, r) = d.get(&format!("/api/constellation?id={id}"));
        ["done", "approved", "unresolved", "failed", "stopped", "ended", "over_budget"]
            .contains(&r["state"].as_str().unwrap_or("")).then_some(r)
    })
    .unwrap_or_else(|| panic!("the constellation did not end: {:?}", d.get(&format!("/api/constellation?id={id}")).1))
}

fn print_runs(d: &Dispatcher) -> Vec<Value> {
    d.fake_log().into_iter().filter(|c| c.get("stdin").is_some()).collect()
}

fn args(c: &Value) -> Vec<String> {
    c["args"].as_array().unwrap().iter().map(|x| x.as_str().unwrap_or("").to_string()).collect()
}

fn arg_after(c: &Value, flag: &str) -> Option<String> {
    let a = args(c);
    a.iter().position(|x| x == flag).and_then(|i| a.get(i + 1)).cloned()
}

const FLOW: &str = "version: 1
name: build-review
description: build, then review until approved
flow:
  - step: coder
  - review_loop:
      fixer: coder
      reviewers: [reviewer]
      check: project
      rounds: 3
agents:
  coder:
    model: sonnet
    access: write
    instructions: Build it small and commit. Task given as {{task}}.
  reviewer:
    model: haiku
    access: read
    instructions: Review strictly.
";

#[test]
fn a_flow_builds_checks_reviews_and_fixes_until_approved() {
    let tmp = TempDir::new("cst-flow");
    let p = repo(&tmp);
    put(&p, "build-review", FLOW);
    let d = rig(&tmp, vec![("FAKE_VERDICTS".into(), "CHANGES,APPROVE".into())]);
    // Started by a session (this test runs as one): a flow may be, with the
    // project's own check.
    let (_, r) = d.post("/api/constellation", &json!({"file": "build-review", "task": "Add a parse test", "cwd": p}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["mode"], "flow");
    assert!(r["branch"].as_str().unwrap().starts_with("worktree-helper-constellation-"), "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    let done = finished(&d, &id);
    assert_eq!(done["state"], "approved", "{done}");
    let kinds: Vec<String> = done["steps"].as_array().unwrap().iter()
        .map(|s| format!("{}{}", s["kind"].as_str().unwrap(), s["member"].as_str().map(|m| format!(":{m}")).unwrap_or_default())).collect();
    assert_eq!(kinds, ["step:coder", "check", "review:reviewer", "fix:coder", "check", "review:reviewer"], "{done}");

    let runs = print_runs(&d);
    assert_eq!(runs.len(), 4, "build, review, fix, review: {runs:?}");
    let (build, rev1, fix, rev2) = (&runs[0], &runs[1], &runs[2], &runs[3]);
    let role = arg_after(build, "--append-system-prompt").unwrap();
    assert!(role.starts_with("You are \"coder\", a member of the constellation \"build-review\""), "{role}");
    assert!(role.ends_with("Your instructions:\nBuild it small and commit. Task given as Add a parse test."), "{role}");
    assert_eq!(arg_after(build, "--model").as_deref(), Some("sonnet"));
    assert_eq!(arg_after(build, "--permission-mode").as_deref(), Some("acceptEdits"));
    assert_eq!(build["stdin"], "Add a parse test", "the first step is the task");
    assert_eq!(arg_after(rev1, "--model").as_deref(), Some("haiku"));
    assert_eq!(arg_after(rev1, "--permission-mode").as_deref(), Some("dontAsk"), "the reviewer reads only");
    assert!(arg_after(rev1, "--append-system-prompt").unwrap().contains("Review strictly."));
    let brief = rev1["stdin"].as_str().unwrap();
    assert!(brief.contains("<check>\nexit code 0") && brief.contains("<attachment name=\"git diff "), "{brief}");
    assert_eq!(rev1["cwd"], build["cwd"], "both work in the constellation's worktree");
    assert_eq!(arg_after(fix, "--resume"), arg_after(build, "--session-id"), "the fix is the coder's next turn");
    assert!(arg_after(fix, "--append-system-prompt").unwrap().contains("Build it small"), "told its instructions every turn");
    assert_eq!(arg_after(rev2, "--resume"), arg_after(rev1, "--session-id"), "the reviewer keeps its conversation");
    assert!(rev2["stdin"].as_str().unwrap().contains("<earlier-findings>"));
    // Its members were quiet: the flow took their answers.
    let (_, l) = d.get("/api/helpers");
    assert!(l["helpers"].as_array().unwrap().iter().all(|h| h["delivered"] != "queued" && h["constellation"] == id.as_str()), "{l}");
    assert!(done["members"]["coder"]["helper"].as_str().unwrap().starts_with("h-"), "{done}");
    assert!(done["members"]["coder"].get("role").is_none(), "the role text stays out of the API");
    let (_, list) = d.get("/api/constellations");
    assert_eq!(list["constellations"][0]["id"], id.as_str());
}

#[test]
fn a_project_with_no_files_offers_and_reads_the_built_ins() {
    let tmp = TempDir::new("cst-builtin");
    let p = repo(&tmp);
    let d = rig(&tmp, vec![]);
    let (_, files) = d.get(&format!("/api/constellation/files?cwd={}", quote(&p)));
    let names: Vec<&str> = files["constellations"].as_array().unwrap().iter().filter_map(|c| c["path"].as_str()).collect();
    assert_eq!(names, ["build-test-review", "build-review", "plan-build-review", "council"], "{files}");
    // What the window sends back as the file is the stem; it reads without a file.
    let (_, c) = d.post("/api/constellation/check", &json!({"file": "build-review", "cwd": p}));
    assert_eq!((c["name"].as_str(), c["path"].as_str()), (Some("build-review"), Some("built-in build-review")), "{c}");
}

#[test]
fn a_led_constellation_opens_its_lead_and_starts_members_on_their_first_request() {
    let tmp = TempDir::new("cst-led");
    let p = repo(&tmp);
    // Each print run takes a moment, so two writers would overlap.
    let d = rig(&tmp, vec![("FAKE_PRINT_SECONDS".into(), "2".into())]);
    let (_, n) = d.post("/api/constellation/new", &json!({"cwd": p, "template": "build-test-review"}));
    assert_eq!(n["ok"], true, "{n}");
    // A session cannot open a lead session; the person can.
    let (_, r) = post_as_session(&d, "/api/constellation", &json!({"file": "build-test-review", "task": "add export", "cwd": p}));
    assert!(r["error"].as_str().unwrap_or("").contains("led constellation"), "{r}");
    let (_, files) = d.get(&format!("/api/constellation/files?cwd={}", quote(&p)));
    assert_eq!(files["constellations"][0]["name"], "build-test-review", "{files}");
    let (_, r) = d.post_as_window("/api/constellation", &json!({"file": "build-test-review", "task": "Add CSV export", "cwd": p}));
    assert_eq!(r["ok"], true, "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    let lead = r["lead_session"].as_str().unwrap().to_string();
    let worktree = r["worktree"].as_str().unwrap().to_string();
    // The lead: a new session in a tab, on its model, unable to edit.
    let tab = wait_until(Duration::from_secs(15), || d.fake_log().into_iter().find(|c| c["prog"] == "wt"))
        .unwrap_or_else(|| panic!("a terminal tab for the lead: {r} {:?}", d.fake_log()));
    let a = args(&tab);
    assert!(a.iter().any(|x| x == &lead) && a.iter().any(|x| x == "--disallowedTools"), "{a:?}");
    assert_eq!(a.iter().position(|x| x == "--model").and_then(|i| a.get(i + 1)).map(String::as_str), Some("opus"), "{a:?}");
    // Its first message: its instructions, its roster, the task.
    let first = d.state_json()["queue"][&lead][0]["prompt"].as_str().unwrap_or("").to_string();
    assert!(first.starts_with(&format!("[Imperatorium constellation {id} \u{b7} build-test-review]")), "{first}");
    assert!(first.contains("- coder - Implements one step") && first.contains("- reviewer - ") && first.ends_with("Add CSV export"), "{first}");
    // No member has started yet.
    assert!(print_runs(&d).is_empty());

    // This test process stands in for the lead session from here on.
    d.session_record(&lead, json!({"cwd": worktree, "name": "lead", "kind": "interactive", "status": "idle",
        "startedAt": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64}));
    wait_until(Duration::from_secs(15), || {
        d.get("/api/sessions").1["sessions"].as_array().unwrap().iter().any(|s| s["sessionId"] == lead.as_str()).then_some(())
    }).expect("the lead listed");
    // A member by its short name: started now, its first turn this request.
    let (_, got) = d.post_raw("/api/x/send", &json!({"to": "reviewer", "text": "Is the plan sound?", "wait": 15}));
    assert_eq!(got["state"], "completed", "{got} {:?} {:?}", d.get("/api/helpers").1, d.get(&format!("/api/constellation?id={id}")).1);
    assert_eq!(got["reply"], "fake answer to: Is the plan sound?", "{got}");
    let rev = print_runs(&d).into_iter().next().unwrap();
    assert!(arg_after(&rev, "--append-system-prompt").unwrap().starts_with("You are \"reviewer\", a member of the constellation \"build-test-review\""));
    assert_eq!(rev["cwd"].as_str().unwrap().replace('\\', "/").to_lowercase(), worktree.replace('\\', "/").to_lowercase());
    // Its next request is the same member's next turn.
    let (_, again) = d.post_raw("/api/x/send", &json!({"to": "reviewer", "text": "And now?", "wait": 60}));
    assert_eq!(again["state"], "completed", "{again}");
    let runs = print_runs(&d);
    assert_eq!(arg_after(&runs[1], "--resume"), arg_after(&runs[0], "--session-id"), "{runs:?}");

    // Two writers asked at once: the second waits for the first.
    let (_, c) = d.post_raw("/api/x/send", &json!({"to": "coder", "text": "Build step 1"}));
    let (_, t) = d.post_raw("/api/x/send", &json!({"to": "tester", "text": "Test step 1"}));
    let (cq, tq) = (c["id"].as_str().unwrap().to_string(), t["id"].as_str().unwrap().to_string());
    let (_, tnow) = d.get(&format!("/api/x/inspect?id={tq}"));
    assert_eq!(tnow["state"], "queued", "the tester waits while the coder writes: {tnow}");
    let (_, w) = d.post_raw("/api/x/wait", &json!({"conditions": [{"request": cq}, {"request": tq}], "mode": "all", "seconds": 60}));
    assert_eq!(w["met"], true, "{w}");
    let runs = print_runs(&d);
    let starts = |text: &str| runs.iter().position(|r| r["stdin"].as_str() == Some(text)).unwrap();
    assert!(starts("Build step 1") < starts("Test step 1"));
    let (_, shown) = d.get(&format!("/api/constellation?id={id}"));
    assert_eq!(shown["members"]["coder"]["state"], "done", "{shown}");
    assert!(shown["members"]["lead"]["helper"].is_null(), "the lead is a session, not a Helper");

    // Stopped: every member, and the record.
    let (_, s) = d.post("/api/constellation/stop", &json!({"id": id}));
    assert_eq!(s["ok"], true, "{s}");
    assert_eq!(finished(&d, &id)["state"], "stopped");
    let (_, after) = d.post_raw("/api/x/send", &json!({"to": "coder", "text": "more"}));
    assert_eq!(after["ok"], false, "a stopped constellation's members are no longer named: {after}");
}

#[test]
fn a_file_is_checked_and_a_sessions_start_cannot_name_a_command() {
    let tmp = TempDir::new("cst-check");
    let p = repo(&tmp);
    let d = rig(&tmp, vec![]);
    put(&p, "bad", "version: 1\nname: bad\nlead: boss\nagents:\n  boss: {model: opus, instructions: lead}\n  x: {model: nope-9, instructions: work}\n");
    let (_, c) = d.post("/api/constellation/check", &json!({"file": "bad", "cwd": p}));
    assert_eq!(c["ok"], false, "{c}");
    assert!(c["error"].as_str().unwrap().contains("x: no model called \"nope-9\""), "{c}");
    let (_, missing) = d.post("/api/constellation/check", &json!({"file": "nothing", "cwd": p}));
    assert!(missing["error"].as_str().unwrap().contains("there are bad"), "{missing}");
    put(&p, "cmd", &FLOW.replace("check: project", "check: echo hi").replace("name: build-review", "name: cmd"));
    let (_, r) = post_as_session(&d, "/api/constellation", &json!({"file": "cmd", "task": "x", "cwd": p}));
    assert!(r["error"].as_str().unwrap_or("").contains("would run unprompted"), "{r}");
    let (_, ok) = d.post_as_window("/api/constellation", &json!({"file": "cmd", "task": "x", "cwd": p}));
    assert_eq!(ok["ok"], true, "the person may: {ok}");
    let (_, s) = d.post("/api/constellation/stop", &json!({"id": ok["id"]}));
    assert_eq!(s["ok"], true, "{s}");
}

const DUO: &str = "version: 1
name: duo
description: two answer at once, a chair merges
where: here
flow:
  - parallel:
      - step: a
      - step: b
  - step: chair
    prompt: \"Merge: {{a.output}} / {{b.output}}\"
agents:
  a:
    model: haiku
    access: read
    instructions: \"Answer this: {{task}}\"
  b:
    model: haiku
    access: read
    instructions: Answer briefly.
  chair:
    model: haiku
    access: read
    instructions: Merge them.
";

/// 2026-12-22 (user request): a flow is opened, then prompted, as a session
/// is; each later prompt is another run, its agents keeping their
/// conversations; each agent a card of its own on the Map.
#[test]
fn a_flow_opens_waiting_takes_its_task_and_runs_again() {
    let tmp = TempDir::new("cst-wait");
    let p = repo(&tmp);
    put(&p, "duo", DUO);
    let d = rig(&tmp, vec![]);
    // A session has nothing to wait for: it says the task.
    let (_, r) = post_as_session(&d, "/api/constellation", &json!({"file": "duo", "cwd": p}));
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("(task)"), "{r}");
    let (_, r) = d.post_as_window("/api/constellation", &json!({"file": "duo", "cwd": p}));
    assert_eq!((r["ok"].as_bool(), r["waiting"].as_bool()), (Some(true), Some(true)), "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    let (_, c) = d.get(&format!("/api/constellation?id={id}"));
    assert_eq!(c["state"], "waiting", "{c}");
    assert!(print_runs(&d).is_empty(), "nothing runs before its task");
    // Not the session that started it (none did: the window did).
    let (_, r) = post_as_session(&d, "/api/constellation/task", &json!({"id": id, "task": "x"}));
    assert_eq!(r["ok"], false, "{r}");

    let (_, r) = d.post_as_window("/api/constellation/task", &json!({"id": id, "task": "Why does parse miss?"}));
    assert_eq!((r["ok"].as_bool(), r["run"].as_u64()), (Some(true), Some(1)), "{r}");
    let one = finished(&d, &id);
    assert_eq!(one["state"], "done", "{one}");
    let steps = one["steps"].as_array().unwrap();
    assert_eq!(steps.iter().map(|s| s["member"].as_str().unwrap()).collect::<Vec<_>>(), ["a", "b", "chair"], "{one}");
    assert!(steps.iter().all(|s| s["answer"].as_str().is_some_and(|a| !a.is_empty())), "each step keeps its answer: {one}");
    let first = print_runs(&d);
    assert_eq!(first.len(), 3, "{first:?}");
    assert!(arg_after(&first[0], "--append-system-prompt").unwrap().ends_with("Answer this: Why does parse miss?"));

    // Its map: the flow's card, each agent a card under it.
    let (_, map) = d.get("/api/map");
    let members: Vec<&Value> = map["nodes"].as_array().unwrap().iter().filter(|n| n["constellation"] == id.as_str()).collect();
    assert_eq!(members.len(), 3, "{map}");
    assert!(members.iter().all(|n| n["parent"] == id.as_str()), "{members:?}");

    // The next prompt is the next run; the agents remember the first.
    let (_, r) = d.post_as_window("/api/constellation/task", &json!({"id": id, "task": "And the fix?"}));
    assert_eq!(r["run"], 2, "{r}");
    let two = finished(&d, &id);
    assert_eq!((two["state"].as_str(), two["task"].as_str()), (Some("done"), Some("And the fix?")), "{two}");
    let runs = two["runs"].as_array().unwrap();
    assert_eq!((runs.len(), runs[0]["task"].as_str(), runs[0]["steps"].as_array().map(Vec::len)), (1, Some("Why does parse miss?"), Some(3)), "{two}");
    let all = print_runs(&d);
    assert_eq!(all.len(), 6, "{all:?}");
    let again = all.iter().skip(3).find(|c| arg_after(c, "--resume") == arg_after(&first[0], "--session-id"));
    let again = again.expect("a's second turn resumes its own conversation");
    assert!(arg_after(again, "--append-system-prompt").unwrap().ends_with("Answer this: And the fix?"), "told the new task");

    // Closed: off the session list and the map.
    let (_, r) = d.post_as_window("/api/constellation/dismiss", &json!({"id": id}));
    assert_eq!(r["ok"], true, "{r}");
    let (_, list) = d.get("/api/constellations");
    let rec = list["constellations"].as_array().unwrap().iter().find(|c| c["id"] == id.as_str()).cloned().unwrap();
    assert_eq!(rec["dismissed"], true);
    assert!(rec["steps"][0].get("answer").is_none(), "the list leaves the answers out");
}
