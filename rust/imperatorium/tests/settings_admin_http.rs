//! Settings' controls for what only the command line did (2026-11-30): the
//! service (`/api/service`), dictation's files (`/api/voice/status`,
//! `/api/voice/fetch`, `/api/job`), and an update by version or a rollback
//! (`/api/update/apply`). Every check here stops before anything would run:
//! the dispatcher is a test copy (no `--live`), so it never touches the
//! machine's service, and nothing is downloaded or installed.
#![cfg(windows)]

mod common;
use common::*;
use serde_json::json;

#[test]
fn the_service_answers_but_a_test_copy_leaves_it_alone() {
    let d = Dispatcher::start(Options::new());
    let token = d.window_token();
    let (code, got) = d.get("/api/service");
    assert_eq!(code, 200, "{got}");
    let parts: Vec<&str> = got["parts"].as_array().unwrap().iter().map(|p| p["part"].as_str().unwrap()).collect();
    assert_eq!(parts, ["dispatcher", "streamdeck", "hotkey"], "{got}");
    assert_eq!(got["can_control"], json!(false), "a test copy never controls the real service: {got}");

    // Only the window, only known parts and verbs, never "start" the
    // dispatcher, and here never at all.
    let (code, _) = d.post("/api/service", &json!({"op": "stop", "part": "hotkey"}));
    assert_eq!(code, 403);
    for (op, part) in [("kill", "hotkey"), ("stop", "--purge"), ("start", "dispatcher")] {
        let (_, got) = d.post_window("/api/service", &json!({"op": op, "part": part}), &token);
        assert_eq!(got["ok"], json!(false), "{op} {part}: {got}");
    }
    let (_, got) = d.post_window("/api/service", &json!({"op": "restart", "part": "hotkey"}), &token);
    assert_eq!(got["ok"], json!(false), "{got}");
    assert!(got["error"].as_str().unwrap().contains("not the one the service runs"), "{got}");
}

#[test]
fn dictation_files_are_listed_and_fetched_only_from_the_window() {
    let d = Dispatcher::start(Options::new());
    let (code, got) = d.get("/api/voice/status");
    assert_eq!(code, 200, "{got}");
    assert_eq!(got["ok"], json!(true), "{got}");
    assert!(got["devices"].is_null(), "the worker is only asked with devices=1: {got}");
    let files: Vec<&str> = got["models"].as_array().unwrap().iter().map(|m| m["file"].as_str().unwrap()).collect();
    assert!(files.contains(&"ggml-silero-v6.2.0.bin"), "{files:?}");

    let (code, _) = d.post("/api/voice/fetch", &json!({}));
    assert_eq!(code, 403);
    let (_, j) = d.get("/api/job?kind=voice-fetch");
    assert_eq!(j["job"], serde_json::Value::Null, "{j}");
    let (_, j) = d.get("/api/job?kind=update");
    assert_eq!(j["ok"], json!(false), "only the window's own kinds: {j}");
}

#[test]
fn a_version_or_a_rollback_is_refused_before_anything_runs() {
    let d = Dispatcher::start(Options::new());
    let token = d.window_token();
    let (code, _) = d.post("/api/update/apply", &json!({"version": "0.1.0"}));
    assert_eq!(code, 403);
    let (_, got) = d.post_window("/api/update/apply", &json!({"version": "nonsense"}), &token);
    assert!(got["error"].as_str().unwrap().contains("not a version"), "{got}");
    let (_, status) = d.get("/api/update");
    let (_, got) = d.post_window("/api/update/apply", &json!({"version": status["current"]}), &token);
    assert!(got["error"].as_str().unwrap().contains("running now"), "{got}");
    // A rollback only where a previous binary is kept beside this one; a
    // build folder that has one is left alone rather than rolled back.
    if status["previous"].is_null() {
        let (_, got) = d.post_window("/api/update/apply", &json!({"rollback": true}), &token);
        assert!(got["error"].as_str().unwrap().contains("nothing to roll back"), "{got}");
    }
}
