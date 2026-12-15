//! Telling you a session wants you when you are not looking at the window,
//! from `imperatorium/notify.py`: a push through an ntfy server, and
//! Windows' speech synthesiser. Both are off until config.json turns them on.
//!
//! Each channel waits its `delay` and then checks that the session is
//! *still* waiting before it fires, so answering at the desk within that
//! window buzzes nothing.

use crate::locks::LockExt;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value};

use crate::pyish::{py_float, py_str, strip, truthy};

/// notify.headline: "gem-trip: needs permission".
pub fn headline(name: Option<&str>, reason: Option<&str>) -> String {
    format!(
        "{}: {}",
        name.filter(|n| !n.is_empty()).unwrap_or("a session"),
        reason
            .filter(|r| !r.is_empty())
            .unwrap_or("waiting for you")
    )
}

/// notify.spoken: hyphens read badly aloud.
pub fn spoken(name: Option<&str>, reason: Option<&str>) -> String {
    let name = name.filter(|n| !n.is_empty()).unwrap_or("a session");
    format!(
        "{} {}",
        name.replace(['-', '_'], " "),
        reason
            .filter(|r| !r.is_empty())
            .unwrap_or("is waiting for you")
    )
}

/// notify.speak_command: PowerShell that says `text` with System.Speech.
pub fn speak_command(text: &str, rate: i64) -> Vec<String> {
    let safe = text.replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Speech; \
         $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
         $s.Rate = {rate}; $s.Speak('{safe}')"
    );
    [
        "powershell",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &script,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// One push: (url, headers, body).
pub type Push = (String, Vec<(String, String)>, Vec<u8>);

/// notify.ntfy_request: one push. Pure.
pub fn ntfy_request(
    cfg: &Map<String, Value>,
    title: &str,
    message: &str,
    tags: &[&str],
) -> Result<Push, String> {
    let text = |k: &str| cfg.get(k).filter(|v| truthy(Some(v))).map(py_str);
    let topic = text("topic").unwrap_or_default();
    let topic = strip(&topic).trim_matches('/');
    if topic.is_empty() {
        return Err("ValueError: ntfy topic is not set".into());
    }
    let server = text("server").unwrap_or_else(|| "https://ntfy.sh".into());
    let url = format!("{}/{}", server.trim_end_matches('/'), topic);
    let mut headers = vec![
        ("Title".to_string(), title.to_string()),
        (
            "Priority".to_string(),
            text("priority").unwrap_or_else(|| "default".into()),
        ),
    ];
    if !tags.is_empty() {
        headers.push(("Tags".into(), tags.join(",")));
    }
    if let Some(t) = text("token") {
        headers.push(("Authorization".into(), format!("Bearer {t}")));
    }
    Ok((url, headers, message.as_bytes().to_vec()))
}

/// Channel settings with whether each is on right now.
pub type Channels = Vec<(&'static str, Map<String, Value>, bool)>;

fn channel<'a>(
    channels: &'a Channels,
    name: &str,
) -> Option<&'a (&'static str, Map<String, Value>, bool)> {
    channels.iter().find(|(n, _, _)| *n == name)
}

/// What a firing needs to know at the moment it fires: whether the channel
/// is still on, and whether the session is still waiting on that raise.
pub trait Waiting: Send + Sync {
    fn channels(&self) -> Channels;
    fn still_waiting(&self, key: &str, since: &Value) -> bool;
}

#[derive(Default)]
pub struct Notifier {
    scheduled: Mutex<HashSet<(String, String, String)>>,
    last_error: Mutex<Option<String>>,
    sent: AtomicU64,
}

impl Notifier {
    pub fn last_error(&self) -> Option<String> {
        self.last_error.lk().clone()
    }

    pub fn sent(&self) -> u64 {
        self.sent.load(Ordering::SeqCst)
    }

    /// Notifier.attention: a session just started waiting; schedule each
    /// enabled channel, once per (channel, session, raise). `urgent` sends it
    /// at once, past the channel's delay: a session that ran without asking
    /// anyone, now waiting, may have been left alone for hours.
    pub fn attention(
        self: &Arc<Self>,
        owner: Arc<dyn Waiting>,
        key: &str,
        name: Option<String>,
        reason: Option<String>,
        since: Value,
        urgent: bool,
    ) {
        let channels = owner.channels();
        for ch in ["ntfy", "speak"] {
            let Some((_, cfg, true)) = channel(&channels, ch) else {
                continue;
            };
            let mark = (ch.to_string(), key.to_string(), py_str(&since));
            if !self.scheduled.lk().insert(mark.clone()) {
                continue;
            }
            let delay = cfg
                .get("delay")
                .filter(|v| truthy(Some(v)) && !urgent)
                .and_then(py_float)
                .unwrap_or(0.0);
            let (me, owner, key) = (Arc::clone(self), Arc::clone(&owner), key.to_string());
            let (name, reason, since) = (name.clone(), reason.clone(), since.clone());
            std::thread::spawn(move || {
                if delay > 0.0 && delay.is_finite() {
                    std::thread::sleep(std::time::Duration::from_secs_f64(crate::timing::secs(delay)));
                }
                let now = owner.channels();
                let on = channel(&now, ch).is_some_and(|c| c.2);
                if on && owner.still_waiting(&key, &since) {
                    if ch == "ntfy" {
                        let text = headline(name.as_deref(), reason.as_deref());
                        me.push(
                            &channel(&now, "ntfy").unwrap().1,
                            &text,
                            "Imperatorium",
                            &["warning"],
                        );
                    } else {
                        me.say(
                            &channel(&now, "speak").unwrap().1,
                            &spoken(name.as_deref(), reason.as_deref()),
                        );
                    }
                }
                me.scheduled.lk().remove(&mark);
            });
        }
    }

    /// Notifier.budget: a usage threshold was crossed - at once, since no
    /// one answers these. The line, which the event records too.
    pub fn budget(&self, channels: &Channels, crossing: &Value) -> String {
        let window = crossing["window"].as_str().unwrap_or("");
        let label = match window {
            "five_hour" => "5-hour",
            "seven_day" => "weekly",
            "spend_limit" => "spend",
            other => other,
        };
        let used = crossing["used"].as_f64().unwrap_or(0.0);
        let mut text = format!("{label} limit at {}%", crate::pyish::py_round(used));
        if let Some(r) = crossing
            .get("resets_at")
            .and_then(Value::as_f64)
            .filter(|r| *r != 0.0)
        {
            text.push_str(&format!(", resets {}", crate::paths::local_hm(r)));
        }
        // Overflow (2026-12-02): where work can go on when the plan runs low.
        if let Some(h) = crossing.get("hint").and_then(Value::as_str).filter(|h| !h.is_empty()) {
            text.push_str(&format!(" - {h}"));
        }
        if let Some((_, cfg, true)) = channel(channels, "ntfy") {
            self.push(
                cfg,
                &text,
                "Imperatorium: usage",
                &["chart_with_upwards_trend"],
            );
        }
        if let Some((_, cfg, true)) = channel(channels, "speak") {
            self.say(cfg, &text.replace('%', " percent"));
        }
        text
    }

    /// Usage from outside Imperatorium's view (unseen.rs): at once.
    pub fn unseen(&self, channels: &Channels, text: &str) {
        if let Some((_, cfg, true)) = channel(channels, "ntfy") {
            self.push(cfg, text, "Imperatorium: usage elsewhere", &["warning"]);
        }
        if let Some((_, cfg, true)) = channel(channels, "speak") {
            let short = text.split(';').next().unwrap_or(text);
            self.say(cfg, &format!("{short}, from something Imperatorium does not see").replace('%', " percent"));
        }
    }

    /// A watch came true (fleet.rs): at once, on every channel that is on.
    pub fn watch(&self, channels: &Channels, text: &str) {
        if let Some((_, cfg, true)) = channel(channels, "ntfy") {
            self.push(cfg, text, "Imperatorium: watch", &["eyes"]);
        }
        if let Some((_, cfg, true)) = channel(channels, "speak") {
            self.say(cfg, &text.replace(['-', '_'], " "));
        }
    }

    fn push(&self, cfg: &Map<String, Value>, message: &str, title: &str, tags: &[&str]) {
        let sent = ntfy_request(cfg, title, message, tags).and_then(|(url, headers, body)| {
            let mut req = crate::http::agent_builder().build().post(&url).timeout(std::time::Duration::from_secs(10));
            for (k, v) in &headers {
                req = req.set(k, v);
            }
            req.send_bytes(&body).map(|_| ()).map_err(|e| e.to_string())
        });
        match sent {
            Ok(()) => {
                self.sent.fetch_add(1, Ordering::SeqCst);
                *self.last_error.lk() = None;
            }
            Err(e) => *self.last_error.lk() = Some(format!("ntfy: {e}")),
        }
    }

    fn say(&self, cfg: &Map<String, Value>, text: &str) {
        if !cfg!(windows) {
            return;
        }
        let rate = cfg
            .get("rate")
            .filter(|v| truthy(Some(v)))
            .and_then(py_float)
            .map(|r| r.trunc() as i64)
            .unwrap_or(0);
        let argv = speak_command(text, rate);
        let mut cmd = std::process::Command::new(&argv[0]);
        cmd.args(&argv[1..]);
        crate::proc::no_window(&mut cmd);
        if let Err(e) = cmd.spawn() {
            *self.last_error.lk() = Some(format!("speak: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_budget_alert_says_where_work_can_go_on() {
        let n = Notifier::default();
        // No channels: only the text.
        assert_eq!(n.budget(&vec![], &json!({"window": "five_hour", "used": 81.4})), "5-hour limit at 81%");
        assert_eq!(
            n.budget(&vec![], &json!({"window": "seven_day", "used": 95, "hint": "pick one with /model"})),
            "weekly limit at 95% - pick one with /model"
        );
    }

    #[test]
    fn lines_match_python() {
        assert_eq!(
            headline(Some("gem-trip"), Some("needs permission")),
            "gem-trip: needs permission"
        );
        assert_eq!(headline(None, None), "a session: waiting for you");
        assert_eq!(
            spoken(Some("gem-trip_2"), None),
            "gem trip 2 is waiting for you"
        );
        // python: notify.speak_command("it's 5", 2)[-1]
        assert_eq!(
            speak_command("it's 5", 2)[4],
            "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
             $s.Rate = 2; $s.Speak('it''s 5')"
        );
    }

    #[test]
    fn ntfy_request_matches_python() {
        let cfg = json!({"server": "https://n.example/", "topic": " /t1/ ", "priority": null, "token": "k"});
        let (url, headers, body) =
            ntfy_request(cfg.as_object().unwrap(), "T", "m\u{e9}", &["a", "b"]).unwrap();
        assert_eq!(url, "https://n.example/t1");
        assert_eq!(
            headers,
            vec![
                ("Title".into(), "T".into()),
                ("Priority".into(), "default".into()),
                ("Tags".into(), "a,b".into()),
                ("Authorization".into(), "Bearer k".into())
            ]
        );
        assert_eq!(body, "m\u{e9}".as_bytes());
        let none = json!({"topic": ""});
        assert!(ntfy_request(none.as_object().unwrap(), "T", "m", &[]).is_err());
    }
}

/// Ported from the Python suite (test_features.py `NotifierTests`): the
/// ntfy channel against a throwaway local server. The speak channel is never
/// switched on here (it would run PowerShell speech).
#[cfg(test)]
mod features_tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    struct Owner {
        cfg: Map<String, Value>,
        waiting: bool,
    }

    impl Waiting for Owner {
        fn channels(&self) -> Channels {
            vec![("ntfy", self.cfg.clone(), true)]
        }
        fn still_waiting(&self, _key: &str, _since: &Value) -> bool {
            self.waiting
        }
    }

    fn owner(server: &str, waiting: bool) -> Arc<dyn Waiting> {
        let cfg = json!({"enabled": true, "topic": "t", "server": server, "delay": 0.4});
        Arc::new(Owner { cfg: cfg.as_object().unwrap().clone(), waiting })
    }

    /// A server that answers 200 to everything and counts the requests.
    fn counting_server() -> (String, Arc<AtomicU64>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let seen = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&seen);
        std::thread::spawn(move || {
            // A connection each, with a read timeout: another test's
            // connection that lands here (a "dead" port it freed and this
            // listener took) must not hold up the request being waited for.
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let counter = Arc::clone(&counter);
                std::thread::spawn(move || {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                    // The whole request, body too, before answering: closing
                    // with some of it unread resets the connection, and the
                    // client sees its request aborted.
                    let mut req = Vec::new();
                    let mut buf = [0u8; 4096];
                    let whole = loop {
                        match s.read(&mut buf) {
                            Ok(0) | Err(_) => break false,
                            Ok(n) => req.extend_from_slice(&buf[..n]),
                        }
                        let Some(end) = req.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                        let head = String::from_utf8_lossy(&req[..end]).to_ascii_lowercase();
                        let len = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        if req.len() >= end + 4 + len {
                            break true;
                        }
                    };
                    if !whole || !req.starts_with(b"POST") {
                        return;
                    }
                    counter.fetch_add(1, Ordering::SeqCst);
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
                });
            }
        });
        (url, seen)
    }

    fn until(limit: Duration, mut f: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + limit;
        while Instant::now() < end {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        f()
    }

    #[test]
    fn features_attention_schedules_a_channel_once_per_raise() {
        let (url, seen) = counting_server();
        let n = Arc::new(Notifier::default());
        let o = owner(&url, true);
        n.attention(Arc::clone(&o), "k1", Some("proj".into()), Some("needs input".into()), json!(100.0), false);
        // The same (key, since) while the first is still waiting out its delay.
        n.attention(Arc::clone(&o), "k1", Some("proj".into()), Some("needs input".into()), json!(100.0), false);
        assert!(until(Duration::from_secs(15), || n.sent() >= 1), "not sent: {:?}", n.last_error());
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(seen.load(Ordering::SeqCst), 1);
        assert_eq!(n.sent(), 1);
        assert!(n.last_error().is_none());
    }

    #[test]
    fn an_urgent_one_goes_at_once_past_the_delay() {
        let (url, seen) = counting_server();
        let n = Arc::new(Notifier::default());
        let cfg = json!({"enabled": true, "topic": "t", "server": url, "delay": 3600});
        let o: Arc<dyn Waiting> = Arc::new(Owner { cfg: cfg.as_object().unwrap().clone(), waiting: true });
        n.attention(o, "k1", Some("proj".into()), Some("needs permission".into()), json!(5.0), true);
        assert!(until(Duration::from_secs(15), || n.sent() >= 1), "not sent: {:?}", n.last_error());
        assert_eq!(seen.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn features_a_send_failure_is_recorded_not_raised() {
        // A scheme no client speaks: fails at once, and no port is involved
        // that another test's listener could take.
        let dead = "nosuchscheme://nowhere/";
        let n = Arc::new(Notifier::default());
        n.attention(owner(dead, true), "k1", Some("proj".into()), Some("reason".into()), json!(1.0), false);
        assert!(until(Duration::from_secs(15), || n.last_error().is_some()));
        assert!(n.last_error().unwrap().starts_with("ntfy:"));
        assert_eq!(n.sent(), 0);
    }
}
