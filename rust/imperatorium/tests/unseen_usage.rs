//! Usage from outside Imperatorium's view (2026-12-10, src/unseen.rs)
//! against the real dispatcher: the account's usage answer comes from a
//! local stand-in whose weekly window climbs with nothing running here, and
//! the window's meters (GET /api/usage) name it. Nothing real is asked.
//! The account poll needs feature `tls` (account_spend::enabled); a build
//! without it (Linux CI, remote hosts) never asks.
#![cfg(feature = "tls")]

mod common;
use common::*;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// A stand-in for `GET /api/oauth/usage`: the week 40% plus `step` per answer.
fn usage_server(step: f64) -> (String, Arc<AtomicU32>) {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}/api/oauth/usage", server.server_addr().to_ip().unwrap());
    let asked = Arc::new(AtomicU32::new(0));
    let n = Arc::clone(&asked);
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            let i = n.fetch_add(1, Ordering::SeqCst) as f64;
            let ok = req.headers().iter().any(|h| h.field.equiv("Authorization") && h.value.as_str() == "Bearer rig-token");
            let body = json!({"five_hour": null, "seven_day": {"utilization": (40.0 + step * i).round(),
                              "utilization_precise": 40.0 + step * i, "resets_at": "2099-01-01T00:00:00+00:00"},
                              "spend": {"enabled": false}});
            let resp = tiny_http::Response::from_string(body.to_string()).with_status_code(if ok { 200 } else { 401 });
            let _ = req.respond(resp);
        }
    });
    (url, asked)
}

fn start(url: &str) -> Dispatcher {
    let d = Dispatcher::start(Options {
        env: vec![("IMPERATORIUM_ACCOUNT_SPEND".into(), "on".into()),
                  ("IMPERATORIUM_ACCOUNT_SPEND_URL".into(), url.into()),
                  // A reading every 6 s, judged over 24 s at the least.
                  ("IMPERATORIUM_TEST_TIME_SCALE".into(), "0.02".into())],
        ..Options::new()
    });
    std::fs::create_dir_all(&d.claude).unwrap();
    std::fs::write(d.claude.join(".credentials.json"),
                   json!({"claudeAiOauth": {"accessToken": "rig-token"}}).to_string()).unwrap();
    d
}

fn unseen(d: &Dispatcher) -> Vec<Value> {
    d.get("/api/usage").1["unseen"].as_array().cloned().unwrap_or_default()
}

#[test]
fn a_week_climbing_with_nothing_seen_here_is_named_in_the_meters() {
    let (url, asked) = usage_server(1.5);
    let d = start(&url);
    let got = wait_until(Duration::from_secs(120), || unseen(&d).into_iter().next())
        .unwrap_or_else(|| panic!("never named after {} readings: {}", asked.load(Ordering::SeqCst), d.get("/api/usage").1));
    assert_eq!(got["window"], "seven_day", "{got}");
    assert!(got["risen"].as_f64().unwrap() >= 2.0, "{got}");
    assert_eq!(got["seen_usd"].as_f64(), Some(0.0), "{got}");
    assert!(got["text"].as_str().unwrap().contains("something else is using this login"), "{got}");
    // Logged as an event too.
    let events = d.get("/api/events?limit=200").1;
    let text = events.to_string();
    assert!(text.contains("unseen_usage"), "{text}");
}

#[test]
fn a_flat_week_names_nothing() {
    let (url, asked) = usage_server(0.0);
    let d = start(&url);
    // Enough readings to judge (the span is 20 rig-minutes).
    wait_until(Duration::from_secs(120), || (asked.load(Ordering::SeqCst) >= 7).then_some(()))
        .expect("the account was asked");
    assert!(unseen(&d).is_empty(), "{}", d.get("/api/usage").1);
}
