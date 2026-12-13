//! Per-session tool events from hooks, newest last, bounded: a port of
//! `activity.Live`. In memory only, as in Python.

use crate::locks::LockExt;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use serde_json::{json, Map, Value};

use crate::pyish::{py_str, take, truthy};

const MAX_EVENTS: usize = 200;
pub const TOOL_EVENTS: &[&str] = &["PreToolUse", "PostToolUse", "PostToolUseFailure"];

/// activity.summarise_input, the hooks' version.
fn summarise_input(input: Option<&Value>) -> String {
    let Some(Value::Object(ti)) = input else {
        let empty = json!("");
        return take(
            &py_str(if truthy(input) {
                input.unwrap()
            } else {
                &empty
            }),
            200,
        );
    };
    for key in [
        "command",
        "file_path",
        "path",
        "pattern",
        "url",
        "prompt",
        "query",
        "description",
    ] {
        if let Some(v) = ti.get(key).filter(|v| truthy(Some(v))) {
            return take(&py_str(v), 200);
        }
    }
    let mut keys: Vec<&String> = ti.keys().collect();
    keys.sort();
    keys.iter()
        .take(6)
        .map(|k| k.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Default)]
pub struct Live {
    events: Mutex<HashMap<String, VecDeque<Map<String, Value>>>>,
    /// Each session's permission mode and effort, as its hooks report them
    /// (or as its transcript last said). Kept past SessionEnd: a session
    /// restarted by id - a resume, a switch - is the same conversation.
    modes: Mutex<HashMap<String, Seen>>,
    /// A /clear half seen, by the Claude Code process it happened in
    /// (`claude_pid`): the old id's SessionEnd or the new id's SessionStart,
    /// whichever came first, and when. The other half carries the old id's
    /// model and mode over (2026-12-08).
    clears: Mutex<HashMap<String, (String, bool, f64)>>,
    /// Each /clear paired: old id -> new id (a request may follow it).
    cleared: Mutex<HashMap<String, String>>,
}

/// How long the two halves of a /clear may be apart.
const CLEAR_PAIR_SECS: f64 = 60.0;

/// What a session's hooks said of how it runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    /// Its permission mode now.
    pub mode: Option<String>,
    /// The mode it was in before the last change.
    pub before: Option<String>,
    /// Its effort level, from the hooks that carry one.
    pub effort: Option<String>,
    /// The model it started on, before any reply says (2026-12-08): what a
    /// start asked for, SessionStart's `model`, or a /clear's old session's.
    pub model: Option<String>,
}

impl Seen {
    /// A mode change, `before` kept when the mode really changed.
    pub fn set_mode(&mut self, mode: &str) {
        if self.mode.as_deref() != Some(mode) {
            self.before = self.mode.take();
            self.mode = Some(mode.to_string());
        }
    }
}

impl Live {
    /// The permission mode and effort a hook payload carries
    /// (`permission_mode`, `effort.level`); a subagent's are its own.
    pub fn note_mode(&self, key: &str, payload: &Map<String, Value>) {
        if truthy(payload.get("agent_id")) {
            return;
        }
        let mode = payload.get("permission_mode").and_then(Value::as_str).filter(|m| !m.is_empty());
        let effort = payload.get("effort").and_then(|e| e.get("level")).and_then(Value::as_str).filter(|e| !e.is_empty());
        // Only SessionStart's `model` is the session's own.
        let model = payload
            .get("model")
            .filter(|_| payload.get("hook_event_name").and_then(Value::as_str) == Some("SessionStart"))
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty());
        if mode.is_none() && effort.is_none() && model.is_none() {
            return;
        }
        let mut all = self.modes.lk();
        let seen = all.entry(key.to_string()).or_default();
        if let Some(m) = mode {
            seen.set_mode(m);
        }
        if let Some(e) = effort {
            seen.effort = Some(e.to_string());
        }
        if let Some(m) = model {
            seen.model = Some(m.to_string());
        }
    }

    /// What a start asked for, noted before the session reports in: its
    /// mode and model (none for "default", which only Claude Code knows).
    pub fn note_start(&self, key: &str, mode: Option<&str>, model: Option<&str>) {
        let mode = mode.filter(|m| !m.is_empty());
        let model = model.filter(|m| !m.is_empty() && *m != "default");
        if mode.is_none() && model.is_none() {
            return;
        }
        let mut all = self.modes.lk();
        let seen = all.entry(key.to_string()).or_default();
        if let Some(m) = mode {
            seen.set_mode(m);
        }
        if let Some(m) = model {
            seen.model = Some(m.to_string());
        }
    }

    /// The model a session was last seen on (its usage report's), kept
    /// past its end so a /clear can carry it over.
    pub fn note_model(&self, key: &str, model: &str) {
        if !model.is_empty() {
            self.modes.lk().entry(key.to_string()).or_default().model = Some(model.to_string());
        }
    }

    /// One half of a /clear in Claude Code process `pid`: `ended` for the
    /// old id's SessionEnd, else the new id's SessionStart. When the other
    /// half is already here, the new id takes what the old one had and it
    /// has not said itself. True when it carried something over.
    pub fn clear_half(&self, pid: &str, key: &str, ended: bool, now: f64) -> bool {
        if pid.is_empty() || key.is_empty() {
            return false;
        }
        let other = {
            let mut clears = self.clears.lk();
            clears.retain(|_, (_, _, at)| now - *at <= CLEAR_PAIR_SECS);
            match clears.remove(pid) {
                Some((k, was_end, _)) if was_end != ended && k != key => Some(k),
                _ => {
                    clears.insert(pid.to_string(), (key.to_string(), ended, now));
                    None
                }
            }
        };
        let Some(other) = other else { return false };
        let (old, new) = if ended { (key.to_string(), other) } else { (other, key.to_string()) };
        {
            let mut c = self.cleared.lk();
            if c.len() > 500 {
                c.clear();
            }
            c.insert(old.clone(), new.clone());
        }
        let mut all = self.modes.lk();
        let Some(from) = all.get(&old).cloned() else { return false };
        let to = all.entry(new).or_default();
        let mut carried = false;
        if to.mode.is_none() && from.mode.is_some() {
            to.mode = from.mode;
            carried = true;
        }
        if to.effort.is_none() && from.effort.is_some() {
            to.effort = from.effort;
            carried = true;
        }
        if to.model.is_none() && from.model.is_some() {
            to.model = from.model;
            carried = true;
        }
        carried
    }

    /// The id a /clear of `old` went on under, once both halves were seen.
    pub fn cleared_into(&self, old: &str) -> Option<String> {
        self.cleared.lk().get(old).cloned()
    }

    /// What is known of `key`'s mode; `read` (its transcript) fills it in
    /// once when the hooks have said nothing yet.
    pub fn seen_or(&self, key: &str, read: impl FnOnce() -> Seen) -> Seen {
        if let Some(s) = self.modes.lk().get(key) {
            return s.clone();
        }
        let got = read();
        self.modes.lk().entry(key.to_string()).or_insert(got).clone()
    }

    /// Live.ingest: True when the event was a tool event (taken or skipped).
    pub fn ingest(&self, key: &str, payload: &Map<String, Value>, now: f64) -> bool {
        let event = payload
            .get("hook_event_name")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !TOOL_EVENTS.contains(&event) {
            return false;
        }
        // A subagent's calls are its own story.
        if truthy(payload.get("agent_id")) {
            return true;
        }
        let tid = payload.get("tool_use_id").cloned().unwrap_or(Value::Null);
        let mut all = self.events.lk();
        let events = all.entry(key.to_string()).or_default();
        let fresh = |start: Value| {
            json!({"id": tid, "tool": payload.get("tool_name").cloned().unwrap_or(Value::Null),
                   "summary": summarise_input(payload.get("tool_input")),
                   "start": start, "end": null, "ok": null, "error": null})
            .as_object()
            .unwrap()
            .clone()
        };
        if event == "PreToolUse" {
            events.push_back(fresh(json!(now)));
            while events.len() > MAX_EVENTS {
                events.pop_front();
            }
            return true;
        }
        let at = match events.iter().rposition(|e| e.get("id") == Some(&tid)) {
            Some(i) => i,
            None => {
                // The Pre was missed (dispatcher restarted mid-call).
                events.push_back(fresh(Value::Null));
                while events.len() > MAX_EVENTS {
                    events.pop_front();
                }
                events.len() - 1
            }
        };
        let e = &mut events[at];
        e.insert("end".into(), json!(now));
        let ok = event == "PostToolUse";
        e.insert("ok".into(), json!(ok));
        if !ok {
            let src = [payload.get("error"), payload.get("tool_response")]
                .into_iter()
                .flatten()
                .find(|v| truthy(Some(v)));
            e.insert(
                "error".into(),
                json!(crate::activity::first_line_n(src, 200)),
            );
        }
        true
    }

    pub fn events(&self, key: &str) -> Vec<Value> {
        self.events
            .lk()
            .get(key)
            .map(|q| q.iter().cloned().map(Value::Object).collect())
            .unwrap_or_default()
    }

    /// Live.current: the call still running, or None.
    pub fn current(&self, key: &str, now: f64) -> Value {
        let all = self.events.lk();
        let Some(last) = all.get(key).and_then(|q| q.back()) else {
            return Value::Null;
        };
        if !last.get("end").is_none_or(Value::is_null) {
            return Value::Null;
        }
        let Some(start) = last.get("start").and_then(Value::as_f64) else {
            return Value::Null;
        };
        // A Pre with no Post for ten minutes is a lost Post, not a long call.
        if now - start > 600.0 {
            return Value::Null;
        }
        json!({"tool": last.get("tool").cloned().unwrap_or(Value::Null),
               "summary": last.get("summary").cloned().unwrap_or(Value::Null), "since": start})
    }

    pub fn forget(&self, key: &str) {
        self.events.lk().remove(key);
    }
}

/// Ported from the Python suite (test_features.py `Live`).
#[cfg(test)]
mod features_tests {
    use super::*;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    fn pre(input: Value, extra: Value) -> Map<String, Value> {
        let mut m = obj(json!({"hook_event_name": "PreToolUse", "tool_name": "Bash",
                               "tool_input": input, "tool_use_id": "t1"}));
        for (k, v) in extra.as_object().into_iter().flatten() {
            m.insert(k.clone(), v.clone());
        }
        m
    }

    #[test]
    fn features_pre_then_post_pairs_into_one_finished_call() {
        let live = Live::default();
        live.ingest("k", &pre(json!({"command": "npm test"}), json!({})), 100.0);
        live.ingest(
            "k",
            &obj(json!({"hook_event_name": "PostToolUse", "tool_use_id": "t1"})),
            105.0,
        );
        let events = live.events("k");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["ok"], true);
        assert_eq!(live.current("k", 110.0), Value::Null);
    }

    #[test]
    fn features_a_running_call_is_current_until_it_ends_or_goes_stale() {
        let live = Live::default();
        live.ingest("k", &pre(json!({"command": "npm test"}), json!({})), 100.0);
        let cur = live.current("k", 105.0);
        assert_eq!(cur["tool"], "Bash");
        assert_eq!(cur["since"], 100.0);
        // Stuck for ten minutes: a lost Post, not a long call.
        assert_eq!(live.current("k", 100.0 + 601.0), Value::Null);
    }

    #[test]
    fn features_a_failure_event_is_recorded_not_ok() {
        let live = Live::default();
        live.ingest("k", &pre(json!({}), json!({})), 1.0);
        live.ingest(
            "k",
            &obj(json!({"hook_event_name": "PostToolUseFailure", "tool_use_id": "t1",
                        "error": "boom\nmore"})),
            2.0,
        );
        let e = &live.events("k")[0];
        assert_eq!(e["ok"], false);
        assert_eq!(e["error"], "boom");
    }

    #[test]
    fn a_sessions_mode_and_effort_come_from_its_hooks_and_outlive_its_end() {
        let live = Live::default();
        live.note_mode("k", &obj(json!({"hook_event_name": "Stop", "permission_mode": "bypassPermissions",
                                        "effort": {"level": "high"}})));
        // A subagent's own mode is not the session's.
        live.note_mode("k", &obj(json!({"permission_mode": "plan", "agent_id": "a1"})));
        live.note_mode("k", &obj(json!({"hook_event_name": "PreToolUse", "permission_mode": "bypassPermissions"})));
        let never = || panic!("the hooks have said");
        assert_eq!(live.seen_or("k", never), Seen {mode: Some("bypassPermissions".into()), before: None,
                                                   effort: Some("high".into()), model: None});
        live.note_mode("k", &obj(json!({"permission_mode": "acceptEdits"})));
        live.forget("k");
        let s = live.seen_or("k", never);
        assert_eq!((s.mode.as_deref(), s.before.as_deref()), (Some("acceptEdits"), Some("bypassPermissions")));
        // Nothing from hooks: the transcript's, read once.
        let t = Seen {mode: Some("plan".into()), ..Default::default()};
        assert_eq!(live.seen_or("other", || t.clone()), t);
        assert_eq!(live.seen_or("other", never), t);
    }

    #[test]
    fn a_start_notes_what_it_asked_for_and_session_start_its_model() {
        let live = Live::default();
        let never = || panic!("noted at the start");
        live.note_start("k", Some("acceptEdits"), Some("default"));
        let s = live.seen_or("k", never);
        assert_eq!((s.mode.as_deref(), s.model.as_deref()), (Some("acceptEdits"), None));
        live.note_start("k", None, Some("claude-sonnet-5-5"));
        assert_eq!(live.seen_or("k", never).model.as_deref(), Some("claude-sonnet-5-5"));
        // SessionStart's model is the session's; another hook's is not.
        live.note_mode("j", &obj(json!({"hook_event_name": "Stop", "model": "x"})));
        assert!(live.modes.lk().get("j").is_none());
        live.note_mode("j", &obj(json!({"hook_event_name": "SessionStart", "model": "claude-opus-5-5"})));
        assert_eq!(live.seen_or("j", never).model.as_deref(), Some("claude-opus-5-5"));
    }

    #[test]
    fn a_clear_carries_the_old_ids_model_and_mode_whichever_half_comes_first() {
        let never = || panic!("carried");
        for end_first in [true, false] {
            let live = Live::default();
            live.note_mode("old", &obj(json!({"hook_event_name": "Stop", "permission_mode": "bypassPermissions",
                                              "effort": {"level": "high"}})));
            live.note_model("old", "claude-opus-5-5");
            if end_first {
                assert!(!live.clear_half("77", "old", true, 100.0));
                assert!(live.clear_half("77", "new", false, 101.0));
            } else {
                assert!(!live.clear_half("77", "new", false, 100.0));
                assert!(live.clear_half("77", "old", true, 101.0));
            }
            let s = live.seen_or("new", never);
            assert_eq!((s.mode.as_deref(), s.effort.as_deref(), s.model.as_deref()),
                       (Some("bypassPermissions"), Some("high"), Some("claude-opus-5-5")));
        }
        // What the new id said itself wins; another process, or too late, is no pair.
        let live = Live::default();
        live.note_mode("old", &obj(json!({"permission_mode": "plan"})));
        live.note_mode("new", &obj(json!({"permission_mode": "default"})));
        live.clear_half("1", "old", true, 0.0);
        live.clear_half("1", "new", false, 1.0);
        assert_eq!(live.seen_or("new", never).mode.as_deref(), Some("default"));
        live.clear_half("2", "old", true, 0.0);
        assert!(!live.clear_half("3", "new2", false, 1.0));
        assert!(!live.clear_half("2", "new3", false, 1.0 + CLEAR_PAIR_SECS + 1.0));
    }

    #[test]
    fn features_a_subagents_calls_a_non_tool_event_and_forget() {
        let live = Live::default();
        let got = live.ingest("k", &pre(json!({}), json!({"agent_id": "sub1"})), 1.0);
        assert!(got);
        assert!(live.events("k").is_empty());
        assert!(!live.ingest("k", &obj(json!({"hook_event_name": "Stop"})), 1.0));
        live.ingest("k", &pre(json!({}), json!({})), 1.0);
        assert_eq!(live.events("k").len(), 1);
        live.forget("k");
        assert!(live.events("k").is_empty());
    }
}
