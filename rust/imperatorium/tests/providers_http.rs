//! Provider profiles (2026-12-02, docs/research-openrouter.md) against the
//! real dispatcher, with fakecli as claude.exe and wt.exe: a key saved and
//! only ever shown masked, the profile's models beside Claude's in the
//! catalog, a session started on one of them carrying `--settings`, a
//! resume going back to the provider its SessionStart reported, and the
//! profile's settings file pointing Claude Code at the gateway with the key
//! helper rather than the key. A gateway on a closed local port: nothing
//! reaches the network.
#![cfg(windows)]

mod common;
use common::*;
use serde_json::{json, Value};
use std::time::Duration;

const B: &str = "8888bbbb-2222-4222-8222-222222222222";
const KEY: &str = "test-key-0123456789abcdef";

fn args(c: &Value) -> Vec<String> {
    c["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap_or("").to_string()).collect()
}

fn wt_calls(d: &Dispatcher, n: usize) -> Vec<Vec<String>> {
    wait_until(Duration::from_secs(15), || {
        let c: Vec<Vec<String>> = d.fake_log().iter().filter(|c| c["prog"] == "wt").map(args).collect();
        (c.len() >= n).then_some(c)
    })
    .unwrap_or_else(|| panic!("fewer than {n} wt calls: {:?}", d.fake_log()))
}

/// The claude command line inside a wt call.
fn claude_part(tab: &[String]) -> Vec<String> {
    let at = tab.iter().position(|a| a == "claude").unwrap();
    tab[at..].to_vec()
}

#[test]
fn a_session_starts_and_resumes_on_the_provider_it_was_given() {
    let tmp = TempDir::new("providers");
    let proj = tmp.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let p = proj.to_string_lossy().into_owned();
    let gw = format!("http://127.0.0.1:{}/gw", free_port());
    let d = Dispatcher::start(Options {
        config: Some(json!({"roots": [tmp.path.to_string_lossy()],
            "providers": {"openrouter": {"enabled": false},
                          "local": {"label": "Local GW", "base_url": gw, "models": ["acme/coder-1", "acme/coder-2"],
                                    "haiku": "acme/coder-2"}}})),
        fake_cli: vec!["claude.exe", "wt.exe"],
        home: Some(tmp.join("home")),
        ..Options::new()
    });
    let token = d.window_token();

    // No key yet: listed, but nothing in the pickers, and no session on it.
    let (_, pv) = d.get("/api/providers");
    let local = pv["providers"].as_array().unwrap().iter().find(|x| x["name"] == "local").unwrap().clone();
    assert_eq!((local["key"].as_bool(), local["label"].as_str()), (Some(false), Some("Local GW")), "{pv}");
    let (_, cat) = d.get("/api/claude/catalog");
    assert_eq!(cat["providers"], json!([]), "{cat}");
    let (_, r) = d.post_window("/api/spawn", &json!({"kind": "new", "where": "window", "cwd": p,
        "model": "acme/coder-1", "provider": "local"}), &token);
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("no API key"), "{r}");

    // Only the window sets a key; it is kept, and shown masked.
    let (code, _) = d.post("/api/providers/key", &json!({"name": "local", "key": KEY}));
    assert_eq!(code, 403);
    let (_, r) = d.post_window("/api/providers/key", &json!({"name": "local", "key": KEY}), &token);
    assert_eq!(r["ok"], true, "{r}");
    let (_, pv) = d.get("/api/providers");
    assert!(!pv.to_string().contains(KEY), "the key itself never leaves: {pv}");
    let local = pv["providers"].as_array().unwrap().iter().find(|x| x["name"] == "local").unwrap().clone();
    assert_eq!(local["key"], true);
    assert_eq!(local["key_masked"], "test-k\u{2026}cdef");
    // The gateway is not there: said, not fatal.
    assert!(local["error"].as_str().unwrap_or("").contains("model list"), "{local}");

    // The CLI hands Claude Code the key (its apiKeyHelper).
    let mut cmd = std::process::Command::new(bin());
    cmd.args(["provider", "key", "local", "--home"]).arg(&d.home);
    clean_env(&mut cmd, None);
    isolate(&mut cmd, Some(&tmp.path));
    let (code, out, _) = run(&mut cmd, b"");
    assert_eq!((code, String::from_utf8_lossy(&out).trim()), (0, KEY));

    // Now in the pickers, beside Claude's own models.
    let (_, cat) = d.get("/api/claude/catalog");
    let models: Vec<&str> = cat["providers"][0]["models"].as_array().unwrap().iter()
        .map(|m| m["value"].as_str().unwrap()).collect();
    assert_eq!((cat["providers"][0]["name"].as_str(), models), (Some("local"), vec!["acme/coder-1", "acme/coder-2"]));

    // A new session on one of its models: its settings file, its model,
    // the profile's starting mode, and the profile remembered.
    let (_, r) = d.post_window("/api/spawn", &json!({"kind": "new", "where": "window", "cwd": p,
        "model": "acme/coder-1", "worktree": false}), &token);
    assert_eq!(r["ok"], true, "{r}");
    let sid = r["session_id"].as_str().unwrap().to_string();
    let cl = claude_part(&wt_calls(&d, 1)[0]);
    let settings = d.state.parent().unwrap().join("profiles").join("local.settings.json");
    assert_eq!(cl[1..3], ["--settings".to_string(), settings.to_string_lossy().into_owned()], "{cl:?}");
    assert!(cl.windows(2).any(|w| w == ["--model", "acme/coder-1"]), "{cl:?}");
    assert_eq!(d.state_json()["profiles"][&sid], "local");
    let s: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(s["env"]["ANTHROPIC_BASE_URL"], json!(gw));
    assert_eq!(s["env"]["ANTHROPIC_API_KEY"], "");
    assert_eq!(s["env"]["ANTHROPIC_DEFAULT_SONNET_MODEL"], "acme/coder-1");
    assert_eq!(s["env"]["ANTHROPIC_DEFAULT_HAIKU_MODEL"], "acme/coder-2");
    assert_eq!(s["env"]["IMPERATORIUM_PROFILE"], "local");
    assert_eq!(s["permissions"]["defaultMode"], "acceptEdits");
    assert!(s["apiKeyHelper"].as_str().unwrap().contains("provider key local --home"), "{s}");
    assert!(!std::fs::read_to_string(&settings).unwrap().contains(KEY), "never the key in the file");
    assert_eq!(s["modelPicker"]["options"].as_array().unwrap().len(), 2);

    // A Claude model in the same dialog: the login, no settings file.
    let (_, r) = d.post_window("/api/spawn", &json!({"kind": "new", "where": "window", "cwd": p,
        "model": "opus", "worktree": false}), &token);
    assert_eq!(r["ok"], true, "{r}");
    let cl = claude_part(&wt_calls(&d, 2)[1]);
    assert!(!cl.contains(&"--settings".to_string()), "{cl:?}");
    assert!(d.state_json()["profiles"][r["session_id"].as_str().unwrap()].is_null(), "nothing kept for the login");

    // A session whose SessionStart says it ran on the profile, ended:
    // resumed, it goes back there.
    let hook = |event: &str| {
        d.post("/hook", &json!({"hook_event_name": event, "session_id": B, "cwd": p, "imperatorium_profile": "local"}))
    };
    hook("SessionStart");
    hook("SessionEnd");
    assert_eq!(d.state_json()["profiles"][B], "local");
    // Its model wrote tool-call ids the Anthropic API refuses (Kimi's, seen
    // 2026-12-02): renamed in the transcript before it is resumed.
    let dir = d.claude.join("projects").join("proj");
    std::fs::create_dir_all(&dir).unwrap();
    let transcript = dir.join(format!("{B}.jsonl"));
    std::fs::write(&transcript, concat!(
        r#"{"type":"assistant","sessionId":"8888bbbb-2222-4222-8222-222222222222","message":{"model":"acme/coder-1","content":[{"type":"tool_use","id":"functions.Read:0","name":"Read","input":{}}]}}"#, "\n",
        r#"{"type":"user","sessionId":"8888bbbb-2222-4222-8222-222222222222","message":{"content":[{"type":"tool_result","tool_use_id":"functions.Read:0","content":"x"}]}}"#, "\n")).unwrap();
    let (_, r) = d.post_window("/api/resume", &json!({"session_id": B, "where": "window", "cwd": p}), &token);
    assert_eq!(r["ok"], true, "{r}");
    let cl = claude_part(&wt_calls(&d, 3)[2]);
    assert_eq!(cl[1], "--settings", "{cl:?}");
    assert!(cl.windows(2).any(|w| w == ["--resume", B]), "{cl:?}");
    // On the model its transcript ends on, not the profile's main one.
    assert!(cl.windows(2).any(|w| w == ["--model", "acme/coder-1"]), "{cl:?}");
    let fixed = std::fs::read_to_string(&transcript).unwrap();
    assert!(!fixed.contains("functions.Read:0") && fixed.matches("\"functions_Read_0\"").count() == 2, "{fixed}");
    // The window is told the mode its sessions start in.
    let (_, cat) = d.get("/api/claude/catalog");
    assert_eq!(cat["providers"][0]["permission_mode"], "acceptEdits", "{cat}");

    // Switching needs a running, idle session here.
    let (_, r) = d.post_window("/api/session/switch", &json!({"session_id": B, "model": "opus"}), &token);
    assert_eq!(r["ok"], false, "{r}");
    let (_, r) = d.post_window("/api/session/switch", &json!({"session_id": B, "model": "a;b"}), &token);
    assert!(r["error"].as_str().unwrap().contains("not a model name"), "{r}");
    let (_, r) = d.post_window("/api/session/switch", &json!({"session_id": B, "permission_mode": "yolo"}), &token);
    assert!(r["error"].as_str().unwrap().contains("unknown permission mode"), "{r}");

    // Settings > Providers saves to config.json, and the pickers follow.
    let (_, r) = d.post_window("/api/providers/save", &json!({"name": "local", "models": ["acme/coder-2"],
        "permission_mode": null}), &token);
    assert_eq!(r["ok"], true, "{r}");
    let cfg: Value = serde_json::from_str(&std::fs::read_to_string(d.home.join("config.json")).unwrap()).unwrap();
    assert_eq!(cfg["providers"]["local"]["models"], json!(["acme/coder-2"]));
    assert_eq!(cfg["providers"]["local"]["label"], "Local GW", "the rest is kept");
    let (_, cat) = d.get("/api/claude/catalog");
    assert_eq!(cat["providers"][0]["models"].as_array().unwrap().len(), 1);
    // So does the settings file running sessions were given: Claude Code's
    // own /model reads it (2026-12-06), not only the next launch.
    let s: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(s["modelPicker"]["options"], json!([{"model": "acme/coder-2", "description": "Local GW"}]), "{s}");
    assert!(s.get("permissions").is_none(), "{s}");
    // A profile never launched gets no file from a save.
    let (_, r) = d.post_window("/api/providers/save", &json!({"name": "openrouter", "models": ["a/b"]}), &token);
    assert_eq!(r["ok"], true, "{r}");
    assert!(!settings.with_file_name("openrouter.settings.json").exists());
    let (_, r) = d.post_window("/api/providers/save", &json!({"name": "local", "models": ["--bad"]}), &token);
    assert_eq!(r["ok"], false);

    // Forgotten: the pickers drop it again.
    let (_, r) = d.post_window("/api/providers/key", &json!({"name": "local", "forget": true}), &token);
    assert_eq!(r["ok"], true);
    let (_, cat) = d.get("/api/claude/catalog");
    assert_eq!(cat["providers"], json!([]));
}
