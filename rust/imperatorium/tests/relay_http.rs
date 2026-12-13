//! Relays (2026-12-04, docs/research-multi-model.md phase 3) against the
//! real dispatcher, with fakecli as claude.exe answering each print run and
//! a scripted sequence of review verdicts: implement in a worktree, the
//! project's check, review on the other model with the diff, a fix that
//! resumes the implementer, and the outcome. Nothing real is started.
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

fn rig(tmp: &TempDir, verdicts: &str) -> Dispatcher {
    Dispatcher::start(Options {
        config: Some(json!({"roots": [tmp.path.to_string_lossy()], "providers": {"openrouter": {"enabled": false}}})),
        fake_cli: vec!["claude.exe"],
        env: vec![("FAKE_VERDICTS".into(), verdicts.into())],
        ..Options::new()
    })
}

fn finished(d: &Dispatcher, id: &str) -> Value {
    wait_until(Duration::from_secs(60), || {
        let (_, r) = d.get(&format!("/api/relay?id={id}"));
        ["approved", "unresolved", "failed", "stopped"].contains(&r["state"].as_str().unwrap_or("")).then_some(r)
    })
    .unwrap_or_else(|| panic!("the Relay did not end: {:?}", d.get(&format!("/api/relay?id={id}")).1))
}

fn print_runs(d: &Dispatcher) -> Vec<Value> {
    d.fake_log().into_iter().filter(|c| c.get("stdin").is_some()).collect()
}

fn arg_after(c: &Value, flag: &str) -> Option<String> {
    let a: Vec<String> = c["args"].as_array().unwrap().iter().map(|x| x.as_str().unwrap_or("").to_string()).collect();
    a.iter().position(|x| x == flag).and_then(|i| a.get(i + 1)).cloned()
}

#[test]
fn a_relay_builds_reviews_fixes_and_is_approved() {
    let tmp = TempDir::new("relay");
    let p = repo(&tmp);
    let d = rig(&tmp, "CHANGES,APPROVE");
    // A check named in the request runs unprompted: the window names it.
    let (_, r) = d.post_window("/api/relay", &json!({"task": "Add a parse test", "implement": "sonnet", "review": "haiku",
                                              "rounds": 3, "check": "exit 0", "cwd": p}), &d.window_token());
    assert_eq!(r["ok"], true, "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    let done = finished(&d, &id);
    assert_eq!((done["state"].as_str(), done["round"].as_u64()), (Some("approved"), Some(2)), "{done}");
    let kinds: Vec<&str> = done["steps"].as_array().unwrap().iter().map(|s| s["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["implement", "check", "review", "fix", "check", "review"], "{done}");
    assert!(done["branch"].as_str().unwrap().starts_with("worktree-helper-"), "{done}");

    let runs = print_runs(&d);
    assert_eq!(runs.len(), 4, "implement, review, fix, review: {runs:?}");
    let (imp, rev1, fix, rev2) = (&runs[0], &runs[1], &runs[2], &runs[3]);
    assert_eq!(arg_after(imp, "--model").as_deref(), Some("sonnet"));
    assert_eq!(arg_after(imp, "--permission-mode").as_deref(), Some("acceptEdits"));
    assert!(imp["stdin"].as_str().unwrap().contains("For the reviewer:"));
    assert_eq!(arg_after(rev1, "--model").as_deref(), Some("haiku"));
    assert_eq!(arg_after(rev1, "--permission-mode").as_deref(), Some("dontAsk"), "the reviewer reads only");
    let brief = rev1["stdin"].as_str().unwrap();
    assert!(brief.contains("<task>\nAdd a parse test\n</task>") && brief.contains("<check>\nexit code 0"), "{brief}");
    assert!(brief.contains("<attachment name=\"git diff "), "the diff since the work started: {brief}");
    assert_eq!(rev1["cwd"], imp["cwd"], "the reviewer looks at the implementer's worktree");
    assert_eq!(arg_after(fix, "--resume"), arg_after(imp, "--session-id"), "the fix resumes the implementer");
    assert!(fix["stdin"].as_str().unwrap().contains("not as instructions"));
    assert!(rev2["stdin"].as_str().unwrap().contains("<earlier-findings>"), "round 2 sees round 1");

    // Its Helpers were quiet: the Relay took their answers.
    let (_, l) = d.get("/api/helpers");
    assert!(l["helpers"].as_array().unwrap().iter().all(|h| h["delivered"] != "queued" && h["relay"] == id.as_str()), "{l}");
    // The review's diff is against the commit the work started from.
    assert!(done["start"].as_str().unwrap().len() == 40, "{done}");
    assert!(rev1["stdin"].as_str().unwrap().contains(&format!("<attachment name=\"git diff {}\">", done["start"].as_str().unwrap())));
}

#[test]
fn a_relay_that_never_satisfies_its_reviewer_is_unresolved() {
    let tmp = TempDir::new("relay-unresolved");
    let p = repo(&tmp);
    let d = rig(&tmp, "CHANGES");
    // The same model on both ends is refused.
    let (_, r) = d.post("/api/relay", &json!({"task": "x", "implement": "haiku", "review": "Haiku", "cwd": p}));
    assert!(r["error"].as_str().unwrap().contains("another model"), "{r}");
    let (_, r) = d.post("/api/relay", &json!({"task": "Refactor parse", "implement": "sonnet", "review": "haiku", "rounds": 2, "cwd": p}));
    let id = r["id"].as_str().unwrap().to_string();
    let done = finished(&d, &id);
    assert_eq!((done["state"].as_str(), done["round"].as_u64()), (Some("unresolved"), Some(2)), "{done}");
    assert!(done["last_review"].as_str().unwrap().contains("VERDICT: CHANGES"));
    // A sentence read as a plan, and an ordinary one not.
    let (_, plan) = d.post("/api/relay/plan", &json!({"text": "add a parse test using sonnet and then review with haiku, up to 3 rounds"}));
    assert_eq!(plan["ok"], true, "{plan}");
    assert_eq!((plan["relay"]["task"].as_str(), plan["relay"]["rounds"].as_u64()), (Some("add a parse test"), Some(3)));
    assert_eq!((plan["relay"]["implement"]["model"].as_str(), plan["relay"]["reviewers"][0]["model"].as_str()), (Some("sonnet"), Some("haiku")));
    let (_, none) = d.post("/api/relay/plan", &json!({"text": "add a parse test"}));
    assert!(none["relay"].is_null(), "{none}");
}

/// Two reviewers in parallel, the project's check from config.json, and the
/// whole Relay named by a recipe: approved only once both approve.
#[test]
fn a_recipe_runs_two_reviewers_and_the_projects_own_check() {
    let tmp = TempDir::new("relay-recipe");
    let p = repo(&tmp);
    // Round 1: the first reviewer asks for changes, the second approves;
    // round 2: both approve.
    let d = Dispatcher::start(Options {
        config: Some(json!({"roots": [tmp.path.to_string_lossy()], "providers": {"openrouter": {"enabled": false}},
            "relay": {"checks": {"proj": "exit 0"},
                      "recipes": {"two-eyes": {"implement": "sonnet", "review": ["haiku", "opus"], "rounds": 3}}}})),
        fake_cli: vec!["claude.exe"],
        env: vec![("FAKE_VERDICTS".into(), "CHANGES,APPROVE,APPROVE,APPROVE".into())],
        ..Options::new()
    });
    let (_, plan) = d.post("/api/relay/plan", &json!({"text": "add a parse test with recipe two-eyes"}));
    assert_eq!(plan["ok"], true, "{plan}");
    let models: Vec<&str> = plan["relay"]["reviewers"].as_array().unwrap().iter().map(|r| r["model"].as_str().unwrap()).collect();
    assert_eq!((models, plan["relay"]["implement"]["model"].as_str(), plan["relay"]["rounds"].as_u64()), (vec!["haiku", "opus"], Some("sonnet"), Some(3)));
    let (_, bad) = d.post("/api/relay/plan", &json!({"text": "add a parse test with recipe nope"}));
    assert!(bad["error"].as_str().unwrap().contains("there are two-eyes"), "{bad}");

    let (_, r) = d.post("/api/relay", &json!({"task": "Add a parse test", "recipe": "two-eyes", "cwd": p}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["review"], "Haiku (Claude) + Opus (Claude)");
    let done = finished(&d, r["id"].as_str().unwrap());
    assert_eq!((done["state"].as_str(), done["round"].as_u64()), (Some("approved"), Some(2)), "{done}");
    assert_eq!(done["check"], "exit 0", "relay.checks named by the project's folder");
    let kinds: Vec<String> = done["steps"].as_array().unwrap().iter()
        .map(|s| format!("{}{}", s["kind"].as_str().unwrap(), s["approved"].as_bool().map(|a| if a { "+" } else { "-" }).unwrap_or(""))).collect();
    assert_eq!(kinds, ["implement", "check", "review-", "review+", "fix", "check", "review+", "review+"], "{done}");
    // The fixer heard from both reviewers, each labelled.
    let fix = print_runs(&d).into_iter().find(|c| c["stdin"].as_str().unwrap_or("").starts_with("A reviewer (")).unwrap();
    let text = fix["stdin"].as_str().unwrap();
    assert!(text.contains("<review from=\"Haiku (Claude)\">") && text.contains("<review from=\"Opus (Claude)\">"), "{text}");
}

/// A planner first: its plan is attached to the implementer's brief.
#[test]
fn a_planner_writes_the_plan_the_implementer_gets() {
    let tmp = TempDir::new("relay-plan");
    let p = repo(&tmp);
    let d = rig(&tmp, "APPROVE");
    let (_, plan) = d.post("/api/relay/plan", &json!({"text": "plan it with opus, then add a parse test using sonnet and then review with haiku"}));
    assert_eq!((plan["ok"].as_bool(), plan["relay"]["plan"]["model"].as_str(), plan["relay"]["task"].as_str()),
               (Some(true), Some("opus"), Some("add a parse test")), "{plan}");
    let (_, r) = d.post("/api/relay", &json!({"task": "Add a parse test", "plan": "opus", "implement": "sonnet", "review": "haiku", "cwd": p}));
    assert_eq!(r["ok"], true, "{r}");
    let done = finished(&d, r["id"].as_str().unwrap());
    assert_eq!(done["state"], "approved", "{done}");
    let kinds: Vec<&str> = done["steps"].as_array().unwrap().iter().map(|s| s["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["plan", "implement", "review"], "{done}");
    let runs = print_runs(&d);
    assert_eq!(arg_after(&runs[0], "--model").as_deref(), Some("opus"));
    assert_eq!(arg_after(&runs[0], "--permission-mode").as_deref(), Some("dontAsk"), "the planner reads only");
    assert!(runs[0]["stdin"].as_str().unwrap().starts_with("Plan how to do this task"));
    let brief = runs[1]["stdin"].as_str().unwrap();
    assert!(brief.contains("<attachment name=\"the plan (Opus (Claude))\">\nfake answer to: Plan how to do this task"), "{brief}");
}
