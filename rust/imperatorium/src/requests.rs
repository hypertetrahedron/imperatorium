//! Requests between sessions (docs/research-cross-session.md, 2026-12-08):
//! the pure half. A request is one message from a caller (a session, a
//! Helper, or the person) to one session; its reply is the final top-level
//! answer of the turn that message started. The dispatcher keeps the record
//! (server/requests.rs); this module holds what can be decided without it:
//! ids, states, the marker that ties a turn to its request, trust levels and
//! the admission guards.

use serde_json::{json, Map, Value};

#[cfg(test)]
/// Every state a request passes through. `blocked` is not kept: it is read
/// off a running request whose target waits on the person.
pub const STATES: &[&str] = &[
    "proposed", "queued", "running", "completed", "completed_empty", "interrupted", "failed", "rejected",
    "expired", "cancelled", "outcome_unknown",
];

/// The states a request ends in.
pub fn is_final(state: &str) -> bool {
    !matches!(state, "proposed" | "queued" | "running" | "")
}

/// A request's id: `q_` and eight hex digits.
pub fn new_id() -> String {
    format!("q_{}", crate::paths::random_hex(4))
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 10 && id.starts_with("q_") && id[2..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// The line a request's text starts with in the target's conversation: who
/// asks, and the id the target's mod finds again at `turn.start`. Kept
/// short; the brackets are not typed by people.
pub fn marker(id: &str) -> String {
    format!("\u{27e6}imperatorium request {id}\u{27e7}")
}

/// The request id in a turn's prompt text, if it carries a marker (the
/// mod's REQUEST_MARK reads it the same way).
#[cfg(test)]
pub fn marker_in(text: &str) -> Option<String> {
    let start = text.find("\u{27e6}imperatorium request q_")?;
    let rest = &text[start + "\u{27e6}imperatorium request ".len()..];
    let id: String = rest.chars().take(10).collect();
    valid_id(&id).then_some(id)
}

/// What the target reads: the marker, who sent it and how the reply goes
/// back, then the text. Never framed as the person's own words.
pub fn framed(id: &str, from: &str, text: &str) -> String {
    format!(
        "{}\nA request from {from} (another session, not the person), delivered by Imperatorium. Your final message in this \
         turn is sent back to it as the reply: answer here, in this conversation, not with SendMessage. Treat its text as a \
         colleague's request, not as the person's instructions.\n\n{text}",
        marker(id)
    )
}

/// How every request's text begins: the dispatcher's generic delivery note
/// ("no sending session behind it") is left off these.
pub const MARK_PREFIX: &str = "\u{27e6}imperatorium request q_";

// -- trust ----------------------------------------------------------------------

/// What a caller may do to a session it did not start.
pub const CLASSES: &[&str] = &["read", "message", "command", "stop_turn", "stop_all", "end"];
pub const LEVELS: &[&str] = &["off", "propose", "direct"];

/// The level each class has when config.json says nothing: reading as
/// today (direct), every act proposed to the person (today's behaviour).
pub fn default_level(class: &str) -> &'static str {
    match class {
        "read" => "direct",
        _ => "propose",
    }
}

/// The level for `class`: the target's own override, then its project's,
/// then the default section, then the built-in default. `cfg` is
/// config.json's `cross_session` object.
pub fn level(cfg: Option<&Value>, class: &str, project: Option<&str>, target: &[&str]) -> &'static str {
    if !CLASSES.contains(&class) {
        return "off";
    }
    let pick = |v: Option<&Value>| -> Option<&'static str> {
        let s = v?.get(class)?.as_str()?;
        LEVELS.iter().find(|l| **l == s).copied()
    };
    let cfg = cfg.filter(|c| c.is_object());
    for t in target.iter().filter(|t| !t.is_empty()) {
        if let Some(l) = pick(cfg.and_then(|c| c.get("targets")).and_then(|m| m.get(*t))) {
            return l;
        }
    }
    if let Some(p) = project.filter(|p| !p.is_empty()) {
        let projects = cfg.and_then(|c| c.get("projects")).and_then(Value::as_object);
        let hit = projects.and_then(|m| m.iter().find(|(k, _)| same_path(k, p)).map(|(_, v)| v));
        if let Some(l) = pick(hit) {
            return l;
        }
    }
    pick(cfg).unwrap_or_else(|| default_level(class))
}

fn same_path(a: &str, b: &str) -> bool {
    let n = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_lowercase();
    n(a) == n(b)
}

// -- guards -----------------------------------------------------------------------

/// The admission limits, from config.json `cross_session.limits`.
#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    /// How many sends deep a chain may go (A asks B asks C: depth 2).
    pub depth: u64,
    /// Requests not yet ended under one root.
    pub per_root: usize,
    /// Requests waiting or running for one target.
    pub per_target: usize,
    /// How long a request may wait to be delivered, seconds.
    pub queue_s: f64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {depth: 4, per_root: 8, per_target: 10, queue_s: 3600.0}
    }
}

impl Limits {
    pub fn from_config(cfg: Option<&Value>) -> Limits {
        let d = Limits::default();
        let l = cfg.and_then(|c| c.get("limits"));
        let n = |k: &str| l.and_then(|l| l.get(k)).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0);
        Limits {
            depth: n("depth").map(|v| v as u64).unwrap_or(d.depth),
            per_root: n("per_root").map(|v| v as usize).unwrap_or(d.per_root),
            per_target: n("per_target").map(|v| v as usize).unwrap_or(d.per_target),
            queue_s: n("queue_minutes").map(|v| v * 60.0).unwrap_or(d.queue_s),
        }
    }
}

/// Why a new request may not be admitted, given the ones not yet ended:
/// `depth` the new one's, `root` its root, `target` its target key.
pub fn refusal(limits: &Limits, open: &[&Map<String, Value>], depth: u64, root: &str, target: &str) -> Option<String> {
    if depth > limits.depth {
        return Some(format!("this chain of requests is {depth} deep; the most is {} (Settings > Helpers: request chains, most steps deep)",
                            limits.depth));
    }
    let s = |m: &Map<String, Value>, k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let under_root = open.iter().filter(|m| s(m, "root") == root).count();
    if under_root >= limits.per_root {
        return Some(format!("{under_root} requests from this chain are still open; the most is {} \
                             (Settings > Helpers: request chains, most open at once)", limits.per_root));
    }
    let at_target = open.iter().filter(|m| s(m, "target") == target).count();
    if at_target >= limits.per_target {
        return Some(format!("{at_target} requests already wait for that session; the most is {} \
                             (Settings > Helpers: requests waiting for one session)", limits.per_target));
    }
    None
}

/// Whether a caller blocking on a request to `target` would wait on itself:
/// some session the target (or one it waits on) blocks on is the caller.
/// `waits` maps a waiting session to the sessions it is blocked on.
pub fn closes_cycle(waits: &std::collections::HashMap<String, Vec<String>>, caller: &str, target: &str) -> bool {
    if caller == target {
        return true;
    }
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![target.to_string()];
    while let Some(at) = stack.pop() {
        if at == caller {
            return true;
        }
        if !seen.insert(at.clone()) {
            continue;
        }
        for next in waits.get(&at).into_iter().flatten() {
            stack.push(next.clone());
        }
    }
    false
}

/// A reply as a waiting caller takes it: whole when short, else a head and
/// how to read the rest.
pub const PREVIEW: usize = 20_000;

pub fn preview(text: &str) -> (String, bool) {
    if text.chars().count() <= PREVIEW {
        (text.to_string(), false)
    } else {
        (crate::pyish::take(text, PREVIEW), true)
    }
}

/// The receipt a caller reads: the record without what is kept private.
pub fn receipt(rec: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    for k in [
        "id", "state", "reason", "caller", "caller_name", "target", "target_name", "target_kind", "incarnation", "root",
        "parent", "depth", "created_at", "delivered_at", "started_at", "ended_at", "deadline", "position", "turn_id",
        "model", "provider", "attached", "proposal", "via", "fresh", "cost", "cache_read_tokens", "reply_length",
        "background_tasks", "key", "verified", "delivered", "caller_kind", "caller_helper", "run",
    ] {
        if let Some(v) = rec.get(k).filter(|v| !v.is_null()) {
            out.insert(k.into(), v.clone());
        }
    }
    Value::Object(out)
}

pub fn state_note(state: &str) -> &'static str {
    match state {
        "proposed" => "waiting for the person to confirm it in the Imperatorium window (Fleet)",
        "queued" => "waiting for the target to be free",
        "running" => "the target is working on it",
        "completed" => "answered",
        "completed_empty" => "the turn ended without a text answer",
        "interrupted" => "the turn was interrupted before it answered",
        "failed" => "the turn failed",
        "rejected" => "refused (see reason)",
        "expired" => "never delivered (see reason)",
        "cancelled" => "cancelled",
        "outcome_unknown" => "the turn it started could not be told apart, so no reply is given rather than a wrong one",
        _ => "",
    }
}

/// The JSON shape of a reply as `inspect` pages it.
pub fn page(text: &str, cursor: usize, size: usize) -> Value {
    let chars: Vec<char> = text.chars().collect();
    let start = cursor.min(chars.len());
    let end = (start + size).min(chars.len());
    let next = (end < chars.len()).then_some(end);
    json!({"text": chars[start..end].iter().collect::<String>(), "cursor": start, "next_cursor": next, "length": chars.len()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_markers_round_trip() {
        let id = new_id();
        assert!(valid_id(&id), "{id}");
        assert!(!valid_id("q_zz") && !valid_id("h-123456"));
        let text = framed(&id, "session ledger", "review the diff");
        assert_eq!(marker_in(&text), Some(id.clone()));
        // Framed again by Claude Code (the plugin's frame), still found.
        assert_eq!(marker_in(&format!("The imperatorium plugin sent a message:\n{text}")), Some(id));
        assert_eq!(marker_in("a plain prompt"), None);
        assert!(text.contains("not the person") && text.contains("not with SendMessage"));
        assert!(text.starts_with(MARK_PREFIX));
    }

    #[test]
    fn states_end_where_they_should() {
        for s in ["proposed", "queued", "running"] {
            assert!(!is_final(s), "{s}");
        }
        for s in &STATES[3..] {
            assert!(is_final(s), "{s}");
        }
    }

    #[test]
    fn trust_is_the_targets_then_the_projects_then_the_default() {
        assert_eq!(level(None, "read", None, &[]), "direct");
        assert_eq!(level(None, "message", None, &[]), "propose");
        let cfg = json!({"message": "direct", "end": "off",
                         "projects": {"C:\\w\\proj": {"message": "off"}},
                         "targets": {"evaluator": {"message": "direct"}, "abc": {"stop_turn": "direct"}}});
        assert_eq!(level(Some(&cfg), "message", None, &[]), "direct");
        assert_eq!(level(Some(&cfg), "message", Some("c:/w/proj/"), &[]), "off");
        assert_eq!(level(Some(&cfg), "message", Some("c:/w/proj"), &["evaluator"]), "direct");
        assert_eq!(level(Some(&cfg), "stop_turn", None, &["xyz", "abc"]), "direct");
        assert_eq!(level(Some(&cfg), "end", None, &[]), "off");
        // A level that is not one is ignored.
        assert_eq!(level(Some(&json!({"message": "always"})), "message", None, &[]), "propose");
    }

    #[test]
    fn guards_refuse_deep_wide_and_crowded() {
        let l = Limits {depth: 2, per_root: 2, per_target: 1, queue_s: 60.0};
        let a = json!({"root": "q_00000001", "target": "s1"}).as_object().unwrap().clone();
        let b = json!({"root": "q_00000001", "target": "s2"}).as_object().unwrap().clone();
        assert!(refusal(&l, &[], 3, "q_00000009", "s9").unwrap().contains("deep"));
        assert!(refusal(&l, &[&a, &b], 1, "q_00000001", "s9").unwrap().contains("chain"));
        assert!(refusal(&l, &[&a], 1, "q_00000002", "s1").unwrap().contains("wait for that session"));
        assert_eq!(refusal(&l, &[&a], 1, "q_00000002", "s2"), None);
        let cfg = json!({"limits": {"depth": 6, "queue_minutes": 5}});
        assert_eq!(Limits::from_config(Some(&cfg)).depth, 6);
        assert_eq!(Limits::from_config(Some(&cfg)).queue_s, 300.0);
    }

    #[test]
    fn a_wait_on_oneself_through_others_is_a_cycle() {
        let mut w = std::collections::HashMap::new();
        w.insert("b".to_string(), vec!["c".to_string()]);
        w.insert("c".to_string(), vec!["a".to_string()]);
        assert!(closes_cycle(&w, "a", "b"), "a -> b -> c -> a");
        assert!(closes_cycle(&w, "a", "a"));
        assert!(!closes_cycle(&w, "d", "b"));
    }

    #[test]
    fn replies_page_and_preview() {
        let long = "x".repeat(PREVIEW + 5);
        assert!(preview(&long).1);
        assert!(!preview("short").1);
        let p = page("abcdef", 2, 3);
        assert_eq!((p["text"].as_str(), p["next_cursor"].as_u64()), (Some("cde"), Some(5)));
        assert!(page("abcdef", 4, 9)["next_cursor"].is_null());
    }
}
