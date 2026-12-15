//! Regression tests for the 2026-12-12 review (docs/review-2026-12-12.md),
//! Tier 1, against the real dispatcher: a session cannot answer permission
//! requests, and a check command a session names does not run unprompted.
#![cfg(windows)]

mod common;
use common::*;
use serde_json::{json, Value};
use std::time::Duration;

#[test]
fn a_session_cannot_answer_a_permission_request() {
    // This test's process is the "session": its record carries our pid, so
    // the connection's owner is read as that session.
    let fx = common::features::Fx::start("decide-gate", vec![], vec![], &[]);
    fx.record("w", json!({"kind": "interactive", "status": "idle"}));
    fx.session_start("w", None, None);
    let (code, got) = fx.d.post_raw("/api/decide", &json!({"id": "nope", "verdict": "allow", "who": "window"}));
    assert_eq!(code, 403, "{got}");
    assert!(got["error"].as_str().unwrap_or("").contains("cannot answer permission requests"), "{got}");
    // The window still can (409: no such request, but not refused).
    let (code, got) = fx.d.post_window("/api/decide", &json!({"id": "nope", "verdict": "allow"}), &fx.d.window_token());
    assert_eq!(code, 409, "{got}");
}

#[test]
fn a_person_outside_any_session_still_answers_from_the_cli() {
    // No session record carries our pid: an ordinary process (the CLI, the
    // Stream Deck) is not refused, and cannot claim to be the window.
    let d = Dispatcher::start(Options::new());
    let (code, got) = d.post_raw("/api/decide", &json!({"id": "nope", "verdict": "deny", "who": "cli"}));
    // Run by Claude Code, this test is itself inside a session (Claude Code
    // gives what it runs CLAUDE_PID): then it is refused, as it should be,
    // however its parents ended (a git hook, `sh -c`).
    let inside = ["CLAUDE_PID", "CLAUDECODE"].iter().any(|v| std::env::var(v).is_ok_and(|v| !v.is_empty()));
    assert_eq!(code, if inside { 403 } else { 409 }, "{got}");
}

/// A command a session ran, whose parents have exited (Git Bash runs every
/// program so; `sh -c`, `start` and `nohup` do the same), has no claude
/// process above it any more. Its environment still names one (CLAUDE_PID,
/// inherited from the Bash tool), and that is enough to refuse it.
#[test]
fn a_command_a_session_ran_is_refused_however_its_parents_ended() {
    let d = Dispatcher::start(Options::new());
    let mut cmd = std::process::Command::new(bin());
    clean_env(&mut cmd, None);
    cmd.args(["allow", "nope", "--json"])
        .env("IMPERATORIUM_URL", d.url(""))
        .env("CLAUDE_PID", "4242");
    let out = cmd.output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(text.contains("cannot answer permission requests"), "{text}");
}

#[test]
fn a_check_a_session_names_does_not_run_unprompted() {
    // This test's process is the session (its record carries our pid).
    let fx = common::features::Fx::start("relay-check", vec!["claude.exe"], vec![], &[]);
    fx.record("w", json!({"kind": "interactive", "status": "idle"}));
    fx.session_start("w", None, None);
    let marker = fx.cfg.join("ran.txt");
    let check = format!("echo ran> \"{}\"", marker.display());
    let (_, r) = fx.d.post_raw("/api/relay", &json!({"task": "x", "implement": "sonnet", "review": "haiku",
                                                 "check": check, "cwd": fx.proj_a.to_string_lossy()}));
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap_or("").contains("would run unprompted"), "{r}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!marker.exists(), "the check ran");
    let runs: Vec<Value> = fx.d.fake_log().into_iter().filter(|c| c.get("stdin").is_some()).collect();
    assert!(runs.is_empty(), "a Relay started: {runs:?}");
}
