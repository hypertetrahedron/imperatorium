//! The Task Map (2026-12-11; src/taskmap.rs, server/taskmap.rs): GET
//! /api/map through the binary's HTTP API - the sessions as nodes, and each
//! node's states as the watch loop samples them - and the window's page
//! loading the Map's script and styles.
#![cfg(windows)]

mod common;
use common::features::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn sid(n: u32) -> String {
    format!("5f100000-0000-4000-8000-{n:012}")
}

fn map(fx: &Fx) -> Value {
    let (code, v) = fx.d.get("/api/map");
    assert_eq!(code, 200);
    v
}

fn wait_for(limit: Duration, mut f: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

#[test]
fn the_map_lists_sessions_and_keeps_their_states() {
    let fx = Fx::start("taskmap", vec![], vec![("IMPERATORIUM_TEST_TIME_SCALE", "0.05")], &[]);
    let worker = (sid(1), Pipe::new("taskmap-worker"));
    fx.record(&worker.0, json!({"status": "busy", "name": "worker-one", "messagingSocketPath": worker.1.path}));
    fx.session_start(&worker.0, Some(&worker.1.path), Some("tok-worker"));

    let m = map(&fx);
    assert_eq!(m["ok"], true, "{m}");
    assert!(m["note"].as_str().unwrap().contains("not instructions"));
    assert_eq!(m["history_s"], 7200.0);
    let node = m["nodes"].as_array().unwrap().iter().find(|n| n["id"] == json!(worker.0)).cloned().expect("listed");
    assert_eq!(node["kind"], "session");
    assert_eq!(node["name"], "worker-one");
    assert_eq!(node["state"], "working");
    assert!(node["parent"].is_null(), "started by the person");
    assert_eq!(m["requests"], json!([]));

    // The watch loop samples it: working, then idle.
    assert!(wait_for(Duration::from_secs(15), || map(&fx)["history"][&worker.0]["runs"][0][1] == "working"),
            "sampled: {}", map(&fx)["history"]);
    fx.record(&worker.0, json!({"status": "idle", "name": "worker-one", "messagingSocketPath": worker.1.path}));
    fx.stop(&worker.0);
    assert!(wait_for(Duration::from_secs(15), || {
        let runs = map(&fx)["history"][&worker.0]["runs"].as_array().cloned().unwrap_or_default();
        runs.len() >= 2 && runs.last().unwrap()[1] != "working"
    }), "a new run when its state changed: {}", map(&fx)["history"]);

    // The window loads the Map.
    let (code, page) = fx.d.get("/");
    assert_eq!(code, 200);
    let page = page.as_str().expect("the page is text").to_string();
    assert!(page.contains("/ui/taskmap.js?v=") && page.contains("/ui/taskmap.css?v="), "linked from the page");
    assert!(page.find("/ui/boot.js").unwrap() < page.find("/ui/taskmap.js").unwrap(), "after the window script (boot.js is its last piece), whose globals it uses");
    let (code, js) = fx.d.get("/ui/taskmap.js");
    assert_eq!(code, 200);
    let js = js.as_str().expect("the script is text").to_string();
    assert!(js.contains("function mapLayout("));
}

/// This machine's address on its network, if it has one: what the route
/// to a documentation address would leave from (a UDP connect sends nothing).
fn lan_ip() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

fn net_link(m: &Value, from: &str, to: &str) -> Option<Value> {
    m["network"]["links"].as_array()?.iter().find(|l| l["from"] == from && l["to"] == to).cloned()
}

/// The Network area (2026-12-12; src/network.rs): a host a session's tool
/// call names (the PreToolUse hook's `net`) is joined to the connection
/// its process opens to that host's address. The session's record names
/// this test's process, so the test's own connection is the session's.
#[test]
fn the_network_area_joins_what_a_session_named_to_what_it_connected_to() {
    let Some(lan) = lan_ip() else {
        eprintln!("no network address on this machine: skipped");
        return;
    };
    let fx = Fx::start("taskmap-net", vec![], vec![("IMPERATORIUM_TEST_TIME_SCALE", "0.05")], &[]);
    let s = sid(2);
    fx.record(&s, json!({"status": "busy", "name": "netter"}));
    fx.session_start(&s, None, None);
    let host = lan.to_string();
    let rid = format!("net:{host}");

    // Named first, before any connection: on the map, named only.
    fx.hook(json!({"hook_event_name": "PreToolUse", "session_id": s, "cwd": fx.proj_a.to_string_lossy(), "tool_name": "Bash",
                   "tool_use_id": "t1", "tool_input": {"command": format!("ssh {host}")},
                   "net": [{"kind": "ssh", "host": host, "via": "ssh"}, {"kind": "web", "host": "bad host", "via": "x"}]}));
    let m = map(&fx);
    let l = net_link(&m, &s, &rid).unwrap_or_else(|| panic!("named: {}", m["network"]));
    assert_eq!((l["live"].as_bool(), l["confirmed"].as_bool()), (Some(true), Some(false)), "running, no connection yet: {l}");
    assert!(!m["network"].to_string().contains("bad host"), "a malformed entry is dropped");

    // The connection: listed by the dispatcher's sampler and joined.
    let listener = std::net::TcpListener::bind((lan, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let conn = std::net::TcpStream::connect((lan, port)).unwrap();
    let (accepted, _) = listener.accept().unwrap();
    assert!(wait_for(Duration::from_secs(15), || net_link(&map(&fx), &s, &rid).is_some_and(|l| l["confirmed"] == true)),
            "joined to its connection: {}", map(&fx)["network"]);
    let m = map(&fx);
    let res = m["network"]["resources"].as_array().unwrap().iter().find(|r| r["id"] == json!(rid)).cloned().unwrap();
    assert_eq!(res["group"], "ssh");
    assert!(res["ports"].as_array().unwrap().contains(&json!(port)), "{res}");

    // The call ends and the connection closes: still on the map, not live.
    fx.hook(json!({"hook_event_name": "PostToolUse", "session_id": s, "cwd": fx.proj_a.to_string_lossy(), "tool_name": "Bash",
                   "tool_use_id": "t1", "tool_input": {"command": format!("ssh {host}")}}));
    drop(conn);
    drop(accepted);
    assert!(wait_for(Duration::from_secs(15), || net_link(&map(&fx), &s, &rid).is_some_and(|l| l["live"] == false)),
            "ended: {}", map(&fx)["network"]);
}

/// A process outside its session's tree - Git Bash's programs on Windows,
/// whose parent has exited - is the session's when its environment names
/// the session's claude process (CLAUDE_PID, as the Bash tool's are).
#[test]
fn a_connection_outside_the_tree_is_the_session_its_environment_names() {
    let Some(lan) = lan_ip() else {
        eprintln!("no network address on this machine: skipped");
        return;
    };
    let fx = Fx::start("taskmap-orphan", vec![], vec![("IMPERATORIUM_TEST_TIME_SCALE", "0.05")], &[]);
    // The "session": a process of its own, not this test's (nothing beneath it).
    let mut root = std::process::Command::new("ping").args(["-n", "60", "127.0.0.1"])
        .stdout(std::process::Stdio::null()).spawn().unwrap();
    let s = sid(3);
    fx.record(&s, json!({"status": "busy", "name": "orphaned", "pid": root.id()}));
    fx.session_start(&s, None, None);
    let listener = std::net::TcpListener::bind((lan, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    // A connection from a process that is not beneath it, carrying its pid.
    let script = format!("$c = New-Object Net.Sockets.TcpClient('{lan}', {port}); Start-Sleep 30");
    let mut orphan = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script])
        .env("CLAUDE_PID", root.id().to_string()).stdout(std::process::Stdio::null()).spawn().unwrap();
    let (_accepted, _) = listener.accept().unwrap();
    let rid = format!("net:ip:{lan}");
    let found = wait_for(Duration::from_secs(15), || net_link(&map(&fx), &s, &rid).is_some_and(|l| l["live"] == true && l["confirmed"] == true));
    let m = map(&fx);
    let _ = orphan.kill();
    let _ = root.kill();
    let _ = (orphan.wait(), root.wait());
    assert!(found, "attributed by its environment: {}", m["network"]);
    let res = m["network"]["resources"].as_array().unwrap().iter().find(|r| r["id"] == json!(rid)).cloned().unwrap();
    assert_eq!(res["group"], "address", "nothing named it");
    assert!(res["exe"].as_array().unwrap().contains(&json!("powershell")), "{res}");
}

/// 2026-12-14 (Scheduled): work a session's command left to the machine's
/// scheduler is on its Map node and its tile's task list, outlives nothing
/// it should not: a Windows task Windows does not have is dropped once
/// Windows is asked, and one deleted the same way is gone at once.
#[test]
fn jobs_left_to_the_machines_scheduler_are_listed_and_checked() {
    let fx = Fx::start("taskmap-os", vec![], vec![], &[]);
    let s = sid(7);
    fx.record(&s, json!({"status": "idle", "name": "sched"}));
    fx.session_start(&s, None, None);
    let post = |jobs: Value, id: &str| {
        fx.hook(json!({"hook_event_name": "PostToolUse", "session_id": s, "cwd": fx.proj_a.to_string_lossy(), "tool_name": "Bash",
                       "tool_use_id": id, "tool_input": {"command": "..."}, "os_scheduled": jobs}));
    };
    let scheduled = || -> Vec<Value> {
        map(&fx)["nodes"].as_array().unwrap().iter().find(|n| n["session"] == json!(s))
            .and_then(|n| n["scheduled"].as_array().cloned()).unwrap_or_default()
    };
    let ids = || scheduled().iter().map(|j| j["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    post(json!([{"scheduler": "crontab", "op": "create", "name": null, "when": "15 3 * * 1", "command": "/home/me/backup.sh"},
                {"scheduler": "schtasks", "op": "create", "name": "Imperatorium no such task 9c1d", "when": "/sc DAILY /st 02:30",
                 "command": "C:\\tools\\x.cmd"}]), "toolu_os1");
    assert!(wait_for(Duration::from_secs(10), || ids().contains(&"os:crontab:15 3 * * 1 /home/me/backup.sh".to_string())), "{:?}", scheduled());
    let cron = scheduled().into_iter().find(|j| j["source"] == "crontab").unwrap();
    assert_eq!((cron["outlives_session"].clone(), cron["confirmed"].clone(), cron["tool_id"].clone()),
               (json!(true), json!(false), json!("toolu_os1")), "{cron}");
    // Windows has no such task: once asked, it leaves the list.
    assert!(wait_for(Duration::from_secs(30), || !ids().iter().any(|i| i.starts_with("os:windows:"))), "{:?}", scheduled());
    // The tile's task list has it too, as a scheduled row.
    let (_, aw) = fx.d.get(&format!("/api/awaited?session={s}"));
    let row = aw["tasks"].as_array().unwrap().iter().find(|t| t["source"] == "crontab").cloned()
        .unwrap_or_else(|| panic!("{aw}"));
    assert_eq!((row["kind"].clone(), row["label"].clone()), (json!("wakeup"), json!("/home/me/backup.sh")), "{row}");
    // `crontab -r` removes every cron line kept for this machine.
    post(json!([{"scheduler": "crontab", "op": "delete", "name": null, "when": "", "command": ""}]), "toolu_os2");
    assert!(wait_for(Duration::from_secs(10), || scheduled().is_empty()), "{:?}", scheduled());
}
