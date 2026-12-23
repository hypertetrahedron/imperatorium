//! Settings > Remotes and Containers: Test, Add and Remove through the dispatcher
//! (`/api/remote/test`, `/api/remote/add`, `/api/remote/job`,
//! `/api/remote/remove` with `/api/job`), against the
//! fake ssh in its sh mode as tests/remote_cli.rs does: the probe, the binary
//! push and the settings edit are the real ones, run by `sh` in a sandbox
//! HOME, and nothing leaves this machine. Needs `sh` (Git for Windows');
//! says it is skipped without one.
//!
//! The dispatcher is a test copy (no `--live`), so it never offers to
//! restart itself, and the config starts with no hosts, so nothing is polled.
#![cfg(windows)]

mod common;
use common::fakessh::FakeSsh;
use common::safety::which_on;
use common::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn wait_job(d: &Dispatcher) -> Value {
    let began = Instant::now();
    loop {
        let (code, j) = d.get("/api/remote/job");
        assert_eq!(code, 200, "{j}");
        if j["running"] == json!(false) {
            return j;
        }
        assert!(began.elapsed() < Duration::from_secs(90), "the add never finished: {j}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn the_window_tests_and_adds_a_machine() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    if which_on("sh", &path).is_none() {
        skip_without("sh", "remote_settings_http");
        return;
    }
    let tmp = TempDir::new("remote-settings");
    let fakehome = tmp.join("hosthome");
    let builds = tmp.join("builds");
    let musl = builds.join("x86_64-unknown-linux-musl");
    for dir in [fakehome.join(".local").join("bin"), fakehome.join(".claude"), musl.clone()] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(fakehome.join(".local").join("bin").join("claude"), "#!/bin/sh\nif [ \"$1\" = agents ]; then echo '[]'; else echo \"2.1.300 (Claude Code)\"; fi\n").unwrap();
    std::fs::write(musl.join("imperatorium"), b"#!/bin/sh\n# not really an ELF\n").unwrap();
    let ssh = FakeSsh::new();
    let mut env = ssh.env(Some("sh"));
    env.push(("FAKEHOST_HOME".into(), fakehome.to_string_lossy().into_owned()));
    env.push(("IMPERATORIUM_REMOTE_BUILDS".into(), builds.to_string_lossy().into_owned()));
    // Key setup writes to ~/.ssh: this test's own, never this machine's.
    let userhome = tmp.join("userhome");
    std::fs::create_dir_all(&userhome).unwrap();
    env.push(("USERPROFILE".into(), userhome.to_string_lossy().into_owned()));
    env.push(("HOME".into(), userhome.to_string_lossy().into_owned()));
    let d = Dispatcher::start(Options { config: Some(json!({"roots": []})), env, ..Options::new() });
    let token = d.window_token();

    // Only the window: each of these runs ssh to a host the caller names.
    for p in ["/api/remote/test", "/api/remote/add", "/api/remote/key", "/api/remote/restart"] {
        let (code, got) = d.post(p, &json!({"host": "fakehost"}));
        assert_eq!(code, 403, "{p}: {got}");
    }
    // Never something ssh would read as an option.
    let (_, got) = d.post_window("/api/remote/test", &json!({"host": "-oProxyCommand=calc"}), &token);
    assert_eq!(got["ok"], json!(false), "{got}");
    assert!(got["error"].as_str().unwrap().contains("'-'"), "{got}");
    let (_, got) = d.post_window("/api/remote/add", &json!({"host": ""}), &token);
    assert_eq!(got["ok"], json!(false), "{got}");

    // A new host: reachable, Claude Code there, binary and hooks not yet.
    let (code, got) = d.post_window("/api/remote/test", &json!({"host": "fakehost", "tunnel": true}), &token);
    assert_eq!(code, 200);
    assert_eq!((got["reachable"].clone(), got["ok"].clone(), got["configured"].clone()), (json!(true), json!(false), json!(false)), "{got}");
    let marks: Vec<(&str, &str)> = got["rows"].as_array().unwrap().iter().map(|r| (r["what"].as_str().unwrap(), r["mark"].as_str().unwrap())).collect();
    assert_eq!(marks, [("ssh", "ok"), ("claude", "ok"), ("binary", "--"), ("hooks", "MISSING"), ("sessions", "ok")], "{got}");
    // Without a tunnel the hooks are not needed.
    let (_, got) = d.post_window("/api/remote/test", &json!({"host": "fakehost", "tunnel": false}), &token);
    assert_eq!(got["ok"], json!(true), "{got}");

    // A host that does not answer says why, and how to fix key login.
    let (_, got) = d.post_window("/api/remote/test", &json!({"host": "downhost"}), &token);
    assert_eq!((got["reachable"].clone(), got["ok"].clone()), (json!(false), json!(false)), "{got}");
    assert!(got["rows"][0]["detail"].as_str().unwrap().contains("Connection refused"), "{got}");
    assert_eq!(got["auth"], json!(false), "a host that does not answer is no key problem: {got}");

    // A refused login offers key setup: this machine's key, made once, and
    // the one command that copies it (the password goes to ssh, not here).
    let (_, got) = d.post_window("/api/remote/test", &json!({"host": "lockedhost"}), &token);
    assert_eq!((got["reachable"].clone(), got["auth"].clone()), (json!(false), json!(true)), "{got}");
    let (_, key) = d.post_window("/api/remote/key", &json!({"host": "lockedhost"}), &token);
    assert_eq!((key["ok"].clone(), key["made"].clone()), (json!(true), json!(true)), "{key}");
    let pubkey = userhome.join(".ssh").join("id_ed25519.pub");
    assert_eq!(std::path::PathBuf::from(key["key"].as_str().unwrap()), pubkey, "{key}");
    assert!(std::fs::read_to_string(&pubkey).unwrap().starts_with("ssh-ed25519 "));
    let cmd = key["command"].as_str().unwrap();
    assert!(cmd.contains("ssh lockedhost") && cmd.contains("authorized_keys") && cmd.contains("id_ed25519.pub"), "{cmd}");
    let before = std::fs::read(&pubkey).unwrap();
    let (_, again) = d.post_window("/api/remote/key", &json!({"host": "lockedhost"}), &token);
    assert_eq!(again["made"], json!(false), "{again}");
    assert_eq!(std::fs::read(&pubkey).unwrap(), before, "an existing key is never replaced");
    let (_, got) = d.post_window("/api/remote/key", &json!({"host": "-oX=y"}), &token);
    assert_eq!(got["ok"], json!(false), "{got}");

    let (_, j) = d.get("/api/remote/job");
    assert_eq!(j["job"], Value::Null, "{j}");

    // Add: the same five steps as `remote add`, with no questions.
    let (_, got) = d.post_window("/api/remote/add", &json!({"host": "fakehost", "label": "Fake", "tunnel": true}), &token);
    assert_eq!(got["ok"], json!(true), "{got}");
    let j = wait_job(&d);
    let log = j["log"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect::<Vec<_>>().join("\n");
    assert_eq!(j["added"], json!(true), "{log}");
    for want in ["== 1/5 SSH", "== 3/5 The binary on fakehost", "== 5/5 config.json", "added {"] {
        assert!(log.contains(want), "{want} not in\n{log}");
    }
    assert!(!log.contains("restart the dispatcher yourself"), "{log}");
    assert_eq!(j["can_restart"], json!(false), "a test dispatcher never restarts the real one");
    let cfg = read_json(&d.home.join("config.json"));
    let entry = &cfg["remote"]["hosts"][0];
    assert_eq!((entry["name"].clone(), entry["label"].clone(), entry["tunnel"].clone()), (json!("fakehost"), json!("Fake"), json!(true)), "{cfg}");
    assert!(fakehome.join(".claude").join("imperatorium").join("bin").join("imperatorium").exists());
    // The fleet is read at start: the form says it waits on a restart.
    let (_, view) = d.get("/api/settings");
    assert_eq!(view["waiting"], json!(["dispatcher"]), "{view}");
    assert_eq!(view["hosts"][0]["name"], json!("fakehost"), "{view}");

    // Now it tests clean, as configured.
    let (_, got) = d.post_window("/api/remote/test", &json!({"host": "fakehost"}), &token);
    assert_eq!((got["ok"].clone(), got["configured"].clone()), (json!(true), json!(true)), "{got}");

    // A failed add is not written and says why.
    let (_, got) = d.post_window("/api/remote/add", &json!({"host": "downhost"}), &token);
    assert_eq!(got["ok"], json!(true), "{got}");
    let j = wait_job(&d);
    let log = j["log"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect::<Vec<_>>().join("\n");
    assert_eq!(j["added"], json!(false), "{log}");
    assert!(log.contains("still cannot reach downhost") && log.contains("ssh-keygen"), "{log}");
    assert_eq!(read_json(&d.home.join("config.json"))["remote"]["hosts"].as_array().map(Vec::len), Some(1));

    // And the restart is refused here.
    let (_, got) = d.post_window("/api/remote/restart", &json!({}), &token);
    assert_eq!(got["ok"], json!(false), "{got}");

    // Remove (2026-11-30): only from the window, only a configured machine,
    // run as `remote remove HOST -y --no-restart --purge` and followed as a job.
    let (code, got) = d.post("/api/remote/remove", &json!({"host": "fakehost"}));
    assert_eq!(code, 403, "{got}");
    let (_, got) = d.post_window("/api/remote/remove", &json!({"host": "elsewhere"}), &token);
    assert!(got["error"].as_str().unwrap_or("").contains("not one of the remote machines"), "{got}");
    let (_, got) = d.post_window("/api/remote/remove", &json!({"host": "-oX=y"}), &token);
    assert_eq!(got["ok"], json!(false), "{got}");
    let (_, got) = d.post_window("/api/remote/remove", &json!({"host": "fakehost", "purge": true}), &token);
    assert_eq!(got["ok"], json!(true), "{got}");
    let began = Instant::now();
    let j = loop {
        let (_, j) = d.get("/api/job?kind=remote-remove");
        if j["running"] == json!(false) {
            break j;
        }
        assert!(began.elapsed() < Duration::from_secs(90), "the remove never finished: {j}");
        std::thread::sleep(Duration::from_millis(200));
    };
    let log = j["log"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect::<Vec<_>>().join("\n");
    assert_eq!(j["code"], json!(0), "{log}");
    assert!(log.contains("removed ~/.claude/imperatorium"), "{log}");
    let cfg = read_json(&d.home.join("config.json"));
    let names: Vec<Value> = cfg["remote"]["hosts"].as_array().cloned().unwrap_or_default();
    assert!(!names.iter().any(|h| h["name"] == "fakehost" || *h == "fakehost"), "{cfg}");
    assert!(!fakehome.join(".claude").join("imperatorium").exists(), "--purge deletes it there");
}

/// The fake `docker` on the SSH host: `ps` lists one dev container (devc,
/// VS Code's user vscode), `inspect` knows only it, and `exec` runs the
/// command with the container's own HOME, as the `-u` user (`id` answers
/// with it), its stdin passed through.
const FAKE_DOCKER: &str = r#"#!/bin/sh
cmd=$1; shift
case "$cmd" in
ps) printf '%s\n' '["devc","id1","mcr/base","Up 1 hour","bridge","/src/app","[{\"remoteUser\":\"vscode\"}]"]' ;;
inspect)
  for last; do :; done
  if [ "$last" = devc ]; then printf '%s\n' '["running","bridge","","[{\"remoteUser\":\"vscode\"}]"]'
  else echo "Error: No such object: $last" >&2; exit 1; fi ;;
exec)
  user=root
  while [ $# -gt 0 ]; do case "$1" in -i) shift;; -u) user=$2; shift 2;; *) break;; esac; done
  name=$1; shift
  [ "$name" = devc ] || { echo "Error: No such container: $name" >&2; exit 1; }
  FAKE_ID=$user HOME=$FAKECTR_HOME PATH="$FAKECTR_BIN:$PATH" exec "$@" ;;
*) echo "fake docker: $cmd?" >&2; exit 2 ;;
esac
"#;

/// A dev container on an SSH machine (2026-12-18): found from the window,
/// tested (its user, a container that is gone, a name already taken) and
/// added as an entry of its own, its hooks inside it without the
/// permission hook, the SSH machine itself untouched.
#[test]
fn the_window_finds_tests_and_adds_a_container() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    if which_on("sh", &path).is_none() {
        skip_without("sh", "remote_settings_http");
        return;
    }
    let tmp = TempDir::new("remote-containers");
    let hosthome = tmp.join("hosthome");
    let ctrhome = tmp.join("ctrhome");
    let dockerbin = tmp.join("dockerbin");
    let ctrbin = tmp.join("ctrbin");
    let builds = tmp.join("builds");
    let musl = builds.join("x86_64-unknown-linux-musl");
    for dir in [hosthome.join(".claude"), ctrhome.join(".local").join("bin"), ctrhome.join(".claude"), dockerbin.clone(), ctrbin.clone(), musl.clone()] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(
        ctrhome.join(".local").join("bin").join("claude"),
        "#!/bin/sh\nif [ \"$1\" = agents ]; then echo '[{\"sessionId\": \"s-in-ctr\", \"status\": \"busy\"}]'; else echo \"2.1.300 (Claude Code)\"; fi\n",
    )
    .unwrap();
    std::fs::write(dockerbin.join("docker"), FAKE_DOCKER).unwrap();
    std::fs::write(ctrbin.join("id"), "#!/bin/sh\necho \"$FAKE_ID\"\n").unwrap();
    std::fs::write(musl.join("imperatorium"), b"#!/bin/sh\n# not really an ELF\n").unwrap();
    let ssh = FakeSsh::new();
    let mut env = ssh.env(Some("sh"));
    // As the host's sh names a folder (C:\\x is /c/x): these are read inside it.
    let posix = |p: &std::path::Path| {
        let s = p.to_string_lossy().replace('\\', "/");
        match s.as_bytes() {
            [d, b':', ..] => format!("/{}{}", (*d as char).to_ascii_lowercase(), &s[2..]),
            _ => s,
        }
    };
    env.push(("FAKEHOST_HOME".into(), hosthome.to_string_lossy().into_owned()));
    env.push(("FAKECTR_HOME".into(), posix(&ctrhome)));
    env.push(("FAKECTR_BIN".into(), posix(&ctrbin)));
    env.push(("IMPERATORIUM_REMOTE_BUILDS".into(), builds.to_string_lossy().into_owned()));
    // The host's docker is the fake on its PATH; this computer has none.
    env.push(("FAKEHOST_PATH".into(), dockerbin.to_string_lossy().into_owned()));
    env.push(("IMPERATORIUM_DOCKER".into(), "imp-test-no-such-docker".into()));
    // The SSH machine is in config.json, but not polled (remote disabled).
    let cfg = json!({"roots": [], "remote": {"enabled": false, "hosts": [{"name": "fakehost", "claude": "$HOME/.local/bin/claude"}]}});
    let d = Dispatcher::start(Options { config: Some(cfg), env, ..Options::new() });
    let token = d.window_token();

    let (code, got) = d.post("/api/remote/containers", &json!({}));
    assert_eq!(code, 403, "only the window looks: {got}");
    let (_, found) = d.post_window("/api/remote/containers", &json!({}), &token);
    let places = found["places"].as_array().unwrap_or_else(|| panic!("{found}"));
    assert_eq!(places.len(), 2, "{found}");
    assert_eq!((places[0]["ssh"].clone(), places[0]["ok"].clone()), (Value::Null, json!(false)), "{found}");
    assert!(places[0]["error"].as_str().unwrap().contains("not installed on this computer"), "{found}");
    assert_eq!(places[1]["ssh"], json!("fakehost"), "{found}");
    let c = &places[1]["containers"][0];
    assert_eq!((c["name"].clone(), c["suggest"].clone(), c["remote_user"].clone(), c["folder"].clone()),
               (json!("devc"), json!("app"), json!("vscode"), json!("/src/app")), "{found}");

    let ask = |extra: Value| {
        let mut p = json!({"host": "app", "container": "devc", "ssh": "fakehost", "user": "vscode", "tunnel": true});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        d.post_window("/api/remote/test", &p, &token).1
    };
    let rows = |got: &Value| -> Vec<(String, String)> {
        got["rows"].as_array().unwrap_or_else(|| panic!("{got}")).iter()
            .map(|r| (r["what"].as_str().unwrap().to_string(), r["mark"].as_str().unwrap().to_string())).collect()
    };
    let got = ask(json!({}));
    assert_eq!(got["reachable"], json!(true), "{got}");
    let want: Vec<(String, String)> = [("container", "ok"), ("user", "ok"), ("claude", "ok"), ("binary", "--"), ("hooks", "MISSING"), ("sessions", "ok")]
        .iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    assert_eq!(rows(&got), want, "{got}");
    assert!(got["rows"][1]["detail"].as_str().unwrap().contains("run as vscode"), "{got}");
    assert!(got["rows"][5]["detail"].as_str().unwrap().contains("1 listed"), "{got}");
    assert_eq!(got["warn"], json!(false), "{got}");

    // Another user than VS Code's: a warning that says which to set.
    let got = ask(json!({"user": "root"}));
    assert!(rows(&got).contains(&("user".to_string(), "WARN".to_string())), "{got}");
    assert_eq!(got["warn"], json!(true), "{got}");
    assert!(got.to_string().contains("set the user to vscode"), "{got}");

    // A container that is not there says so and why it may have gone.
    let got = ask(json!({"container": "gone"}));
    assert_eq!((got["reachable"].clone(), got["ok"].clone()), (json!(false), json!(false)), "{got}");
    assert_eq!(rows(&got), [("container".to_string(), "MISSING".to_string())], "{got}");
    assert!(got["hint"].as_str().unwrap().contains("rebuilt"), "{got}");

    // A name another entry has, or a user that is not a plain word, is refused.
    let got = ask(json!({"host": "fakehost"}));
    assert!(got["error"].as_str().unwrap_or("").contains("already in config.json"), "{got}");
    let got = ask(json!({"user": "me;calc"}));
    assert!(got["error"].as_str().unwrap_or("").contains("container user"), "{got}");
    let (_, got) = d.post_window("/api/remote/add", &json!({"host": "app", "container": "devc", "user": "-x"}), &token);
    assert_eq!(got["ok"], json!(false), "{got}");

    // Add: the binary and the hooks go into the container, not the host.
    let (_, got) = d.post_window("/api/remote/add",
        &json!({"host": "app", "label": "App", "container": "devc", "ssh": "fakehost", "user": "vscode", "tunnel": true}), &token);
    assert_eq!(got["ok"], json!(true), "{got}");
    let j = wait_job(&d);
    let log = j["log"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect::<Vec<_>>().join("\n");
    assert_eq!(j["added"], json!(true), "{log}");
    for want in ["== 1/5 The container devc on fakehost", "ok  devc, as vscode", "== 5/5 config.json", "answered in their own terminal"] {
        assert!(log.contains(want), "{want} not in\n{log}");
    }
    let cfg = read_json(&d.home.join("config.json"));
    let entry = cfg["remote"]["hosts"].as_array().unwrap().iter().find(|h| h["name"] == "app").cloned().unwrap_or_else(|| panic!("{cfg}"));
    assert_eq!(entry, json!({"name": "app", "claude": "$HOME/.local/bin/claude", "label": "App", "tunnel": true,
                             "ssh": "fakehost", "container": "devc", "user": "vscode"}), "{cfg}");
    assert!(ctrhome.join(".claude").join("imperatorium").join("bin").join("imperatorium").exists(), "{log}");
    assert!(!hosthome.join(".claude").join("imperatorium").exists(), "the SSH machine is not touched");
    let settings = read_json(&ctrhome.join(".claude").join("settings.json"));
    assert!(settings["hooks"]["Stop"].is_array(), "{settings}");
    assert!(settings["hooks"].get("PermissionRequest").is_none(), "a container's relay cannot answer a park: {settings}");

    // Found again, it is the entry's; the form lists it with its route.
    let (_, found) = d.post_window("/api/remote/containers", &json!({}), &token);
    assert_eq!(found["places"][1]["containers"][0]["configured"], json!("app"), "{found}");
    let (_, view) = d.get("/api/settings");
    let shown = view["hosts"].as_array().unwrap().iter().find(|h| h["name"] == "app").cloned().unwrap();
    assert_eq!((shown["ssh"].clone(), shown["container"].clone(), shown["user"].clone()), (json!("fakehost"), json!("devc"), json!("vscode")), "{view}");
    let host = view["hosts"].as_array().unwrap().iter().find(|h| h["name"] == "fakehost").cloned().unwrap();
    assert_eq!((host["ssh"].clone(), host["container"].clone()), (json!("fakehost"), Value::Null), "{view}");

    // As configured it tests clean.
    let (_, got) = d.post_window("/api/remote/test", &json!({"host": "app"}), &token);
    assert_eq!((got["ok"].clone(), got["configured"].clone()), (json!(true), json!(true)), "{got}");
    // With polling switched off it is still the container, never ssh to "app".
    let mut cfg = read_json(&d.home.join("config.json"));
    cfg["remote"]["enabled"] = json!(false);
    std::fs::write(d.home.join("config.json"), cfg.to_string()).unwrap();
    let (_, got) = d.post_window("/api/remote/test", &json!({"host": "app"}), &token);
    assert_eq!((got["ok"].clone(), got["rows"][0]["what"].clone()), (json!(true), json!("container")), "{got}");
}
