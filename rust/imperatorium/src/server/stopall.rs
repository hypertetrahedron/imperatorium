//! Stop all (2026-12-05, docs/research-stop-all.md): everything a session
//! has going, in one action - its turn, its Helpers and Relays, and every
//! background task (shells, subagents, monitors, teammates), each stopped
//! by the session's mod with Claude Code's own TaskStop, no model turn.
//!
//! The transcript does not record a stop made that way, so what was stopped
//! is remembered here and the session's task list shows it as stopped.

use super::*;

/// The task kinds a background task can be: what TaskStop takes.
const STOPPABLE: &[&str] = &["shell", "monitor", "agent", "other", "wakeup"];

impl Shared {
    /// What Stop all stopped for a session, by task id.
    pub(super) fn stopped_tasks_of(&self, key: &str) -> Vec<String> {
        self.helpers.stopped_tasks.lk().get(key).cloned().unwrap_or_default()
    }

    /// One background task, through the session's mod: Ok, or why not.
    pub(super) fn stop_task(&self, row: &Row, task_id: &str) -> Result<(), String> {
        let Some(link) = self.ops_mod(row) else {
            return Err("the session has no Imperatorium mod that can stop tasks".into());
        };
        let sid = row.get("sessionId").and_then(Value::as_str).unwrap_or("").to_string();
        let opid = link.request_op(&super::dispatch::mod_key(row), "task_stop", json!({"task_id": task_id}), Self::now());
        match link.wait_result(&opid, std::time::Duration::from_secs(8)) {
            Some(r) if r.get("ok") == Some(&json!(true)) => {
                let key = row.get("key").and_then(Value::as_str).unwrap_or(&sid).to_string();
                let mut book = self.helpers.stopped_tasks.lk();
                let ids = book.entry(key).or_default();
                if !ids.iter().any(|i| i == task_id) {
                    ids.push(task_id.to_string());
                }
                Ok(())
            }
            Some(r) => {
                let why = r.get("error").map(crate::pyish::py_str).unwrap_or_else(|| "refused".into());
                Err(if why.contains("unknown op") {
                    "the session's mod is older than Stop all: update it with `imperatorium install`".into()
                } else {
                    why
                })
            }
            None => Err("the session's mod did not answer in time".into()),
        }
    }

    /// POST /api/stop_all {session_id}: the window's Stop all.
    pub(super) fn stop_all(&self, store: &crate::store::Store, p: &Map<String, Value>) -> Value {
        let id = p.get("session_id").filter(|v| truthy(Some(v))).map(crate::pyish::py_str);
        let Some(row) = id.as_deref().and_then(|i| self.row(i)) else {
            return json!({"ok": false, "error": "no such session"});
        };
        if truthy(row.get("remote")) {
            return json!({"ok": false, "error": "Stop all is for sessions on this machine"});
        }
        let key = row.get("key").and_then(Value::as_str).unwrap_or("").to_string();
        let sid = row.get("sessionId").and_then(Value::as_str).unwrap_or("").to_string();
        // 1. The turn, as Stop does; "not working" is not a failure here.
        let turn = self.stop_turn(store, p.get("session_id"), None);
        let turn_note = if turn.get("ok") == Some(&json!(true)) { json!("stopped") }
            else { json!(turn.get("error").map(crate::pyish::py_str).unwrap_or_default()) };
        // 2. Its Relays, then its Helpers (a Relay's own Helpers included).
        let relays: Vec<String> = self.helpers.relays.lk().values()
            .filter(|r| [Some(key.as_str()), Some(sid.as_str())].contains(&r.get("parent").and_then(Value::as_str)))
            .filter(|r| !crate::relay::is_final(r.get("state").and_then(Value::as_str).unwrap_or("")))
            .filter_map(|r| r.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        for r in &relays {
            let mut q = Map::new();
            q.insert("id".into(), json!(r));
            self.relay_stop(&q);
        }
        let helpers: Vec<String> = self.helper_book().recs.values()
            .filter(|h| [Some(key.as_str()), Some(sid.as_str())].contains(&h.get("parent").and_then(Value::as_str))
                        || [Some(key.as_str()), Some(sid.as_str())].contains(&h.get("parent_key").and_then(Value::as_str)))
            .filter(|h| !crate::helpers::is_final(h.get("state").and_then(Value::as_str).unwrap_or("")))
            .filter_map(|h| h.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        for h in &helpers {
            let mut q = Map::new();
            q.insert("id".into(), json!(h));
            q.insert("why".into(), json!("Stop all"));
            self.helper_stop(&q);
        }
        // 3. Every background task still running, each with TaskStop.
        let awaited = self.api_awaited(&key);
        let wanted: Vec<(String, String, Value)> = awaited["tasks"].as_array().into_iter().flatten()
            .filter(|t| STOPPABLE.contains(&t["kind"].as_str().unwrap_or("")) && !truthy(t.get("done")))
            .filter_map(|t| {
                let tid = t["id"].as_str().filter(|i| !i.is_empty() && !i.contains(':'))?;
                Some((tid.to_string(), t["kind"].as_str().unwrap_or("").to_string(), t.get("label").cloned().unwrap_or(Value::Null)))
            })
            .collect();
        // All at once: each waits up to seconds on the mod, and one after
        // another held a worker for the sum (2026-12-12 review, P11).
        let row = &row;
        let tasks: Vec<Value> = std::thread::scope(|sc| {
            let running: Vec<_> = wanted.iter().map(|(tid, kind, label)| {
                (tid, kind, label, sc.spawn(move || self.stop_task(row, tid)))
            }).collect();
            running.into_iter().map(|(tid, kind, label, h)| {
                let got = h.join().unwrap_or_else(|_| Err("it failed".into()));
                json!({"id": tid, "kind": kind, "label": label, "ok": got.is_ok(), "error": got.err()})
            }).collect()
        });
        let stopped = tasks.iter().filter(|t| t["ok"] == json!(true)).count();
        let summary = format!("Stop all: turn {}, {} Helper(s), {} Relay(s), {} of {} background task(s)",
                              if turn_note == json!("stopped") { "stopped" } else { "idle" }, helpers.len(), relays.len(), stopped, tasks.len());
        store.add_event_json(json!({"kind": "stop_all", "session_id": sid, "cwd": row.get("cwd"), "summary": summary}));
        self.invalidate();
        json!({"ok": true, "turn": turn_note, "helpers": helpers, "relays": relays, "tasks": tasks, "summary": summary})
    }
}
