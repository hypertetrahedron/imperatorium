//! The prompt cache's lifetimes (2026-12-23) against the real dispatcher,
//! with fakecli as claude.exe: Settings > Providers' "Claude login" choices
//! reach a session it starts on the login (here a Helper's print run) as
//! Claude Code's two variables, a save applies to the next one, and a
//! provider profile keeps its own lifetimes, offered where it lists a Claude
//! model. Nothing real is started.
#![cfg(windows)]

mod common;
use common::*;
use serde_json::{json, Value};
use std::time::Duration;

/// The lifetimes each print run was given, in order.
fn print_ttls(d: &Dispatcher, n: usize) -> Vec<Value> {
    wait_until(Duration::from_secs(15), || {
        let c: Vec<Value> = d
            .fake_log()
            .into_iter()
            .filter(|c| c["prog"] == "claude" && c.get("stdin").is_some())
            .map(|c| c["cache_ttl"].clone())
            .collect();
        (c.len() >= n).then_some(c)
    })
    .unwrap_or_else(|| panic!("fewer than {n} print runs: {:?}", d.fake_log()))
}

#[test]
fn the_cache_lifetimes_reach_sessions_and_a_profile_keeps_its_own() {
    let tmp = TempDir::new("cache-ttl");
    let proj = tmp.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let p = proj.to_string_lossy().into_owned();
    let d = Dispatcher::start(Options {
        config: Some(json!({"roots": [tmp.path.to_string_lossy()], "cache": {"conversation": "1h"},
                            "providers": {"openrouter": {"enabled": false},
                                          "local": {"label": "Local GW", "base_url": "http://127.0.0.1:9",
                                                    "models": ["acme/coder-1", "anthropic/claude-sonnet-5.5"]}}})),
        fake_cli: vec!["claude.exe"],
        ..Options::new()
    });

    // The login's conversation lifetime, and Claude Code's own for the rest.
    let (_, r) = d.post("/api/helper", &json!({"model": "haiku", "brief": "one", "cwd": p}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(print_ttls(&d, 1)[0], json!(["1h", null]));

    // Saved in Settings: the next session takes it, no restart.
    let (_, bad) = d.post_as_window("/api/settings", &json!({"changes": {"cache.subagents": "2h"}}));
    assert_ne!(bad["ok"], true, "{bad}");
    let (_, ok) = d.post_as_window("/api/settings", &json!({"changes": {"cache.subagents": "5m"}}));
    assert_eq!(ok["restart"], json!([]), "{ok}");
    let (_, r) = d.post("/api/helper", &json!({"model": "haiku", "brief": "two", "cwd": p}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(print_ttls(&d, 2)[1], json!(["1h", "5m"]));

    // A profile: its own lifetimes, offered because it lists a Claude model,
    // and each model's row says what its cache does.
    let (_, list) = d.get("/api/providers");
    let local = list["providers"].as_array().unwrap().iter().find(|p| p["name"] == "local").unwrap().clone();
    assert_eq!((local["claude_models"].as_bool(), local["cache_conversation"].is_null()), (Some(true), true), "{local}");
    let notes: Vec<&str> = local["models"].as_array().unwrap().iter().map(|m| m["cache"].as_str().unwrap()).collect();
    assert!(notes[0].contains("up to the host serving it") && notes[1].contains("1 hour"), "{notes:?}");
    let (_, r) = d.post_as_window("/api/providers/save", &json!({"name": "local", "cache_subagents": "2h"}));
    assert!(r["error"].as_str().unwrap_or("").contains("5m or 1h"), "{r}");
    let (_, r) = d.post_as_window("/api/providers/save", &json!({"name": "local", "cache_conversation": "1h"}));
    assert_eq!(r["ok"], true, "{r}");
    let cfg: Value = serde_json::from_str(&std::fs::read_to_string(d.home.join("config.json")).unwrap()).unwrap();
    assert_eq!(cfg["providers"]["local"]["cache_conversation"], "1h", "{cfg}");
    let (_, list) = d.get("/api/providers");
    let local = list["providers"].as_array().unwrap().iter().find(|p| p["name"] == "local").unwrap().clone();
    assert_eq!((local["cache_conversation"].as_str(), local["cache_subagents"].is_null()), (Some("1h"), true), "{local}");
    // Back to Claude Code's default.
    let (_, r) = d.post_as_window("/api/providers/save", &json!({"name": "local", "cache_conversation": ""}));
    assert_eq!(r["ok"], true, "{r}");
    let (_, list) = d.get("/api/providers");
    assert!(list["providers"].as_array().unwrap().iter().any(|p| p["name"] == "local" && p["cache_conversation"].is_null()));
}
