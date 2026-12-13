//! A host's tunnel is up only once the host's end reaches this dispatcher
//! (2026-12-09): after a restart an old ssh session on a host could keep
//! 127.0.0.1:8792 while the tunnel said up. The stub `ssh` answers the
//! check from the host by asking the hook-only listener, or as reach.out
//! says; it records what it was asked to end in free.log.
#![cfg(windows)]

mod common;
use common::dispatch::{eventually, Rig};
use serde_json::{json, Value};

fn tunnel(rig: &Rig) -> Value {
    let (_, d) = rig.d.get("/api/hosts");
    d["hosts"][0]["tunnel_status"].clone()
}

#[test]
fn a_tunnel_is_up_once_the_host_reaches_here_and_a_stale_port_is_freed() {
    let rig = Rig::remote(json!({}));
    let dir = rig.ssh.as_ref().unwrap().path.clone();
    // The stub asks the hook-only listener, which answers with this
    // dispatcher's id: up.
    eventually("the tunnel is checked and up", || tunnel(&rig)["up"] == true);
    assert!(tunnel(&rig)["checking"].is_null(), "checked: {}", tunnel(&rig));
    assert!(tunnel(&rig)["error"].is_null(), "{}", tunnel(&rig));
    let calls = std::fs::read_to_string(dir.join("stub.log")).unwrap();
    assert!(calls.contains("tunnel-check --port 8792"), "{calls}");
    assert!(calls.contains("-R 127.0.0.1:8792:127.0.0.1:"), "{calls}");
    assert!(calls.contains("imperatorium/tunnels") && calls.contains("$d/8792.$PPID"), "the tunnel records its sshd on the host: {calls}");

    // The connection drops; on the next one the host's port takes
    // connections and never answers (an old session holds it): the
    // recorded sessions but this run's own are ended, and the tunnel
    // connects afresh and reaches here.
    std::fs::write(dir.join("reach.out"), "reach silent timed out\n").unwrap();
    std::fs::write(dir.join("free.out"), "ended 7777\n").unwrap();
    std::fs::write(dir.join("drop-tunnel"), "").unwrap();
    eventually("the stale port is freed", || std::fs::read_to_string(dir.join("free.log")).is_ok());
    let freed = std::fs::read_to_string(dir.join("free.log")).unwrap();
    assert!(freed.contains("\"$d\"/8792.*") && freed.contains("grep -q sshd") && freed.contains("kill"), "{freed}");
    eventually("up again after freeing", || tunnel(&rig)["up"] == true && tunnel(&rig)["error"].is_null());

    // Held by something else that answers: said, and nothing ended.
    let _ = std::fs::remove_file(dir.join("free.log"));
    std::fs::write(dir.join("reach.out"), "reach answer <html>grafana</html>\n").unwrap();
    std::fs::write(dir.join("drop-tunnel"), "").unwrap();
    eventually("the other holder is named", || tunnel(&rig)["error"].as_str().is_some_and(|e| e.contains("held by something else") && e.contains("grafana")));
    assert_eq!(tunnel(&rig)["up"], false);
    assert!(!dir.join("free.log").exists(), "a port that answers is never freed");
}
