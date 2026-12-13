//! The Task Map (2026-12-11, user request; mockup in ROADMAP.md): how the
//! sessions, Helpers, Relays and shared evaluators working on each task are
//! arranged - who started whom, who asked whom - and what each has been
//! doing. The dispatcher gives the window nodes, request links and each
//! node's state over the last two hours; the window lays them out.
//!
//! - A node is a session (its key), a Helper (its h- id) or a Relay (its r-
//!   id). `parent` is the node that started it: a Helper's session, a
//!   Relay's session, or the session a fork was made from.
//! - A Relay's own Helpers (implementer, reviewers) are not nodes: they are
//!   its steps. A fresh evaluator's forks are not nodes either: they are
//!   `forks` on the evaluator, one per request.
//! - A request links the node that asked (`from`; none when the person
//!   asked from the window) to the node asked (`to`). A Helper's brief is
//!   not a request here: the start link already says it.
//! - Finished Helpers, Relays and requests stay for an hour.

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use crate::pyish::truthy;

/// How long a finished Helper, Relay or request stays on the map.
pub const KEEP_DONE_S: f64 = 3600.0;
/// How far back each node's states are kept.
pub const HISTORY_S: f64 = 2.0 * 3600.0;
/// Runs kept per node, so a node flapping all day cannot grow without end.
const MAX_RUNS: usize = 240;

fn s<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str).filter(|v| !v.is_empty())
}

fn num(m: &Map<String, Value>, k: &str) -> Option<f64> {
    m.get(k).and_then(Value::as_f64).filter(|v| v.is_finite())
}

use crate::fleet::cut;

fn money(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// A session's state word (fleet::state_word) in the Map's words.
pub fn session_state(word: &str) -> &'static str {
    match word {
        "waiting for you" | "blocked" | "waiting at its terminal" => "needs_you",
        "working" => "working",
        "waiting on background work" => "background",
        "finished" => "finished",
        "complete" | "reviewed" => "complete",
        "failed" => "failed",
        _ => "idle",
    }
}

/// A Helper's state (helpers.rs) in the Map's words.
pub fn helper_state(state: &str) -> &'static str {
    match state {
        "done" => "complete",
        "failed" | "over_budget" => "failed",
        "stopped" => "stopped",
        _ => "working",
    }
}

/// What a running Relay is doing now: the step one of its Helpers is
/// running, else its check (which runs in the dispatcher itself). `running`
/// is its Helpers still running, by their titles.
pub fn relay_phase(rec: &Map<String, Value>, running: &[&str]) -> &'static str {
    let steps = rec.get("steps").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
    if running.iter().any(|t| t.contains(": review")) {
        return "review";
    }
    if running.iter().any(|t| t.ends_with(": plan")) {
        return "plan";
    }
    if running.iter().any(|t| t.ends_with(": implement")) {
        let implemented = rec.get("steps").and_then(Value::as_array).into_iter().flatten()
            .any(|st| st.get("kind").and_then(Value::as_str) == Some("implement"));
        return if implemented { "fix" } else { "implement" };
    }
    if steps == 0 {
        return "implement";
    }
    "check"
}

/// A Relay's state in the Map's words: its outcome, or the kind of step
/// it is on.
pub fn relay_state(rec: &Map<String, Value>, phase: &str) -> &'static str {
    match s(rec, "state").unwrap_or("running") {
        "approved" => "complete",
        "unresolved" => "unresolved",
        "failed" => "failed",
        "stopped" => "stopped",
        _ => match phase {
            "review" => "review",
            "check" => "check",
            _ => "working",
        },
    }
}

/// Still on the map: running, or ended within the hour.
fn recent(rec: &Map<String, Value>, is_final: bool, now: f64) -> bool {
    if !is_final {
        return true;
    }
    let end = num(rec, "ended_at").or_else(|| num(rec, "started_at")).or_else(|| num(rec, "created_at"));
    end.is_some_and(|e| now - e <= KEEP_DONE_S)
}

/// One Helper as a node. `forks` are its fresh forks, when it is a fresh
/// evaluator.
pub fn helper_node(h: &Map<String, Value>, forks: Vec<Value>) -> Value {
    let id = s(h, "id").unwrap_or("");
    let state = s(h, "state").unwrap_or("running");
    let shared = truthy(h.get("serve")) && state != "stopped";
    let name = s(h, "name").map(str::to_string).unwrap_or_else(|| format!("Helper {id}"));
    let mut n = json!({
        "id": id, "kind": "helper", "name": name, "state": helper_state(state), "raw_state": state,
        "model": s(h, "label").or(s(h, "model")), "access": s(h, "access"), "where": s(h, "where"),
        "title": s(h, "title").map(|t| cut(t, 160)), "parent": s(h, "parent_key").or(s(h, "parent")),
        "session": s(h, "session_id"), "cwd": s(h, "cwd"), "worktree": s(h, "worktree"), "branch": s(h, "branch"),
        "host": s(h, "host"), "shared": shared, "fresh": truthy(h.get("fresh")), "keep": truthy(h.get("outlive")),
        "cost": num(h, "cost").map(money), "started_at": num(h, "started_at"), "ended_at": num(h, "ended_at"),
        "forked": s(h, "fork_from").is_some(),
    });
    if !forks.is_empty() {
        n["forks"] = json!(forks);
    }
    n
}

/// One fresh fork as its evaluator lists it: the request it answers.
fn fork_entry(f: &Map<String, Value>, requests: &HashMap<&str, &Map<String, Value>>) -> Value {
    let q = s(f, "request").and_then(|q| requests.get(q).copied());
    json!({"id": s(f, "id"), "request": s(f, "request"), "state": helper_state(s(f, "state").unwrap_or("running")),
           "from": q.and_then(|q| s(q, "caller_name")), "cost": num(f, "cost").map(money),
           "started_at": num(f, "started_at"), "ended_at": num(f, "ended_at")})
}

/// One Relay as a node, with its own Helpers.
pub fn relay_node(r: &Map<String, Value>, own: &[&Map<String, Value>]) -> Value {
    let id = s(r, "id").unwrap_or("");
    let running: Vec<&str> = own.iter()
        .filter(|h| !crate::helpers::is_final(s(h, "state").unwrap_or("")))
        .map(|h| s(h, "title").unwrap_or(""))
        .collect();
    let phase = if crate::relay::is_final(s(r, "state").unwrap_or("")) { "" } else { relay_phase(r, &running) };
    let cost = num(r, "cost").unwrap_or_else(|| own.iter().filter_map(|h| num(h, "cost")).sum());
    let reviewers: Vec<Value> = r.get("reviewers").and_then(Value::as_array).into_iter().flatten()
        .filter_map(|v| v.get("label").and_then(Value::as_str).map(|l| json!(l)))
        .collect();
    let steps: Vec<Value> = r.get("steps").and_then(Value::as_array).into_iter().flatten()
        .map(|st| json!({"kind": st.get("kind"), "round": st.get("round"), "ok": st.get("ok"), "approved": st.get("approved"),
                         "reviewer": st.get("reviewer")}))
        .collect();
    let session = own.iter().find(|h| s(h, "title").is_some_and(|t| t.ends_with(": implement"))).and_then(|h| s(h, "session_id"));
    json!({
        "id": id, "kind": "relay", "name": format!("Relay {id}"), "task": s(r, "task").map(|t| cut(t, 200)),
        "state": relay_state(r, phase), "raw_state": s(r, "state"), "phase": phase,
        "round": r.get("round"), "rounds": r.get("rounds"), "model": s(r, "implement_label"),
        "reviewers": reviewers, "check": r.get("check").filter(|c| !c.is_null()).is_some(), "steps": steps,
        "parent": s(r, "parent"), "worktree": s(r, "worktree"), "branch": s(r, "branch"), "session": session,
        "cost": money(cost), "started_at": num(r, "started_at"), "ended_at": num(r, "ended_at"),
        "error": s(r, "error").map(|e| cut(e, 300)),
    })
}

/// One request as a link, unless it is a Helper's brief.
pub fn request_link(q: &Map<String, Value>) -> Option<Value> {
    if truthy(q.get("brief")) {
        return None;
    }
    let from = match s(q, "caller_kind") {
        Some("helper") => s(q, "caller_helper").or(s(q, "caller")),
        Some("person") => None,
        _ => s(q, "caller"),
    };
    Some(json!({
        "id": s(q, "id"), "from": from, "from_name": s(q, "caller_name"), "to": s(q, "target"),
        "to_name": s(q, "target_name"), "state": s(q, "state"), "open": !crate::requests::is_final(s(q, "state").unwrap_or("")),
        "text": s(q, "text").map(|t| cut(t, 160)), "via": s(q, "via"),
        "created_at": num(q, "created_at"), "ended_at": num(q, "ended_at"),
    }))
}

/// Every node and request link. `sessions` are the session nodes, already
/// made (they need the dispatcher's rows); a running Helper's own session
/// is left out of them here, as the Helper stands for it.
pub fn build(sessions: Vec<Value>, helpers: &[Map<String, Value>], relays: &[Map<String, Value>],
             requests: &[Map<String, Value>], now: f64) -> Value {
    let by_id: HashMap<&str, &Map<String, Value>> = requests.iter().filter_map(|q| Some((s(q, "id")?, q))).collect();
    let helper_sids: std::collections::HashSet<&str> = helpers.iter().filter_map(|h| s(h, "session_id")).collect();
    let mut nodes: Vec<Value> = sessions.into_iter()
        .filter(|n| !n["session"].as_str().is_some_and(|sid| helper_sids.contains(sid)))
        .collect();
    for h in helpers {
        let state = s(h, "state").unwrap_or("");
        let fin = crate::helpers::is_final(state);
        let shared = truthy(h.get("serve")) && state != "stopped";
        if s(h, "relay").is_some() || s(h, "fresh_of").is_some() || !(shared || recent(h, fin, now)) {
            continue;
        }
        let id = s(h, "id").unwrap_or("");
        let forks: Vec<Value> = helpers.iter()
            .filter(|f| s(f, "fresh_of") == Some(id))
            .filter(|f| recent(f, crate::helpers::is_final(s(f, "state").unwrap_or("")), now))
            .map(|f| fork_entry(f, &by_id))
            .collect();
        nodes.push(helper_node(h, forks));
    }
    for r in relays {
        let fin = crate::relay::is_final(s(r, "state").unwrap_or(""));
        if !recent(r, fin, now) {
            continue;
        }
        let id = s(r, "id");
        let own: Vec<&Map<String, Value>> = helpers.iter().filter(|h| s(h, "relay").is_some() && s(h, "relay") == id).collect();
        nodes.push(relay_node(r, &own));
    }
    let links: Vec<Value> = requests.iter()
        .filter(|q| recent(q, crate::requests::is_final(s(q, "state").unwrap_or("")), now))
        .filter_map(request_link)
        .collect();
    json!({"nodes": nodes, "requests": links})
}

/// Each node's states over the last two hours: runs of (since, state),
/// oldest first, and when it was last seen.
#[derive(Default)]
pub struct History {
    by: HashMap<String, (f64, Vec<(f64, String)>)>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    /// `id` is in `state` at `now`: a new run when that changed.
    pub fn record(&mut self, id: &str, state: &str, now: f64) {
        let (seen, runs) = self.by.entry(id.to_string()).or_insert_with(|| (now, Vec::new()));
        *seen = now;
        if runs.last().map(|(_, st)| st.as_str()) != Some(state) {
            runs.push((now, state.to_string()));
        }
        if runs.len() > MAX_RUNS {
            runs.drain(..runs.len() - MAX_RUNS);
        }
    }

    /// Forget what is older than the window: nodes not seen in it, and runs
    /// that ended before it (the one running when it starts is kept).
    pub fn prune(&mut self, now: f64) {
        let start = now - HISTORY_S;
        self.by.retain(|_, (seen, _)| *seen >= start);
        for (_, runs) in self.by.values_mut() {
            let first_kept = runs.iter().rposition(|(t, _)| *t <= start).unwrap_or(0);
            runs.drain(..first_kept);
        }
    }

    /// Since when `id` has been finished, when that is its state now.
    pub fn finished_since(&self, id: &str) -> Option<f64> {
        let (_, runs) = self.by.get(id)?;
        runs.last().filter(|(_, st)| st == "finished").map(|(t, _)| *t)
    }

    /// `{id: {"seen": t, "runs": [[since, state], ...]}}` for these ids.
    pub fn json<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> Value {
        let mut out = Map::new();
        for id in ids {
            if let Some((seen, runs)) = self.by.get(id) {
                out.insert(id.to_string(), json!({"seen": seen, "runs": runs.iter().map(|(t, st)| json!([t, st])).collect::<Vec<_>>()}));
            }
        }
        Value::Object(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn states_in_the_maps_words() {
        assert_eq!(session_state("waiting for you"), "needs_you");
        assert_eq!(session_state("blocked"), "needs_you");
        assert_eq!(session_state("waiting on background work"), "background");
        assert_eq!(session_state("anything else"), "idle");
        assert_eq!(helper_state("done"), "complete");
        assert_eq!(helper_state("over_budget"), "failed");
        assert_eq!(helper_state("running"), "working");
    }

    #[test]
    fn a_relay_is_on_the_step_its_helpers_are_running() {
        let fresh = m(json!({"state": "running", "steps": []}));
        assert_eq!(relay_phase(&fresh, &["Relay r-1: implement"]), "implement");
        let built = m(json!({"state": "running", "steps": [{"kind": "implement"}]}));
        assert_eq!(relay_phase(&built, &["Relay r-1: review 1 (2)"]), "review");
        assert_eq!(relay_phase(&built, &["Relay r-1: implement"]), "fix");
        assert_eq!(relay_phase(&built, &[]), "check", "nothing running between steps: its check");
        assert_eq!(relay_state(&built, "review"), "review");
        assert_eq!(relay_state(&m(json!({"state": "approved"})), ""), "complete");
    }

    #[test]
    fn helpers_relays_and_requests_become_nodes_and_links() {
        let now = 10_000.0;
        let helpers = vec![
            m(json!({"id": "h-a", "state": "done", "label": "gpt-6.2 sol", "parent_key": "S1", "started_at": now - 600.0, "ended_at": now - 300.0, "cost": 0.151})),
            m(json!({"id": "h-old", "state": "done", "parent": "S1", "ended_at": now - 7200.0})),
            m(json!({"id": "h-eval", "name": "evaluator", "state": "done", "serve": true, "fresh": true, "outlive": true, "parent": "S1", "ended_at": now - 9000.0, "session_id": "E1"})),
            m(json!({"id": "h-f1", "state": "running", "fresh_of": "h-eval", "request": "q_2", "started_at": now - 30.0})),
            m(json!({"id": "h-impl", "state": "running", "relay": "r-1", "title": "Relay r-1: implement", "session_id": "I1", "cost": 0.5})),
            m(json!({"id": "h-rev", "state": "done", "relay": "r-1", "title": "Relay r-1: review 1", "cost": 0.25})),
        ];
        let relays = vec![m(json!({"id": "r-1", "state": "running", "parent": "S1", "task": "export CSV", "round": 1, "rounds": 2,
                                   "steps": [{"kind": "implement"}, {"kind": "review", "round": 1, "approved": false}],
                                   "reviewers": [{"label": "gemini 4 neon"}]}))];
        let requests = vec![
            m(json!({"id": "q_1", "state": "running", "caller": "S1", "target": "h-a", "brief": true})),
            m(json!({"id": "q_2", "state": "running", "caller": "S2", "caller_kind": "session", "caller_name": "billing",
                     "target": "h-eval", "text": "review this", "created_at": now - 40.0})),
            m(json!({"id": "q_3", "state": "completed", "caller": "x", "caller_kind": "helper", "caller_helper": "h-a",
                     "target": "S2", "created_at": now - 5000.0, "ended_at": now - 4000.0})),
        ];
        let sessions = vec![json!({"id": "S1", "kind": "session", "session": "S1"}),
                            json!({"id": "E1", "kind": "session", "session": "E1"})];
        let v = build(sessions, &helpers, &relays, &requests, now);
        let ids: Vec<&str> = v["nodes"].as_array().unwrap().iter().map(|n| n["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["S1", "h-a", "h-eval", "r-1"], "the evaluator's own session, old, fork and relay Helpers are not nodes");
        let a = &v["nodes"][1];
        assert_eq!((a["state"].as_str(), a["parent"].as_str(), a["cost"].as_f64()), (Some("complete"), Some("S1"), Some(0.15)));
        let eval = &v["nodes"][2];
        assert_eq!(eval["shared"], true);
        assert_eq!(eval["forks"][0]["from"], "billing");
        assert_eq!(eval["forks"][0]["state"], "working");
        let relay = &v["nodes"][3];
        assert_eq!((relay["phase"].as_str(), relay["state"].as_str()), (Some("fix"), Some("working")));
        assert_eq!(relay["cost"], 0.75);
        assert_eq!(relay["session"], "I1");
        assert_eq!(relay["reviewers"][0], "gemini 4 neon");
        let links = v["requests"].as_array().unwrap();
        assert_eq!(links.len(), 1, "no brief, nothing ended over an hour ago: {links:?}");
        assert_eq!((links[0]["from"].as_str(), links[0]["to"].as_str(), links[0]["open"].as_bool()), (Some("S2"), Some("h-eval"), Some(true)));
    }

    #[test]
    fn a_helpers_request_comes_from_the_helper() {
        let q = m(json!({"id": "q_9", "state": "completed", "caller": "SID", "caller_kind": "helper", "caller_helper": "h-k", "target": "S"}));
        assert_eq!(request_link(&q).unwrap()["from"], "h-k");
        let person = m(json!({"id": "q_8", "state": "queued", "caller": "window", "caller_kind": "person", "target": "S"}));
        assert!(request_link(&person).unwrap()["from"].is_null());
    }

    #[test]
    fn history_keeps_runs_of_states_within_two_hours() {
        let mut h = History::new();
        h.record("a", "working", 0.0);
        h.record("a", "working", 5.0);
        h.record("a", "needs_you", 10.0);
        h.record("b", "idle", 10.0);
        let v = h.json(["a", "b", "c"]);
        assert_eq!(v["a"]["runs"], json!([[0.0, "working"], [10.0, "needs_you"]]));
        assert_eq!(v["a"]["seen"], 10.0);
        assert!(v.get("c").is_none());
        h.record("a", "working", HISTORY_S + 20.0);
        h.prune(HISTORY_S + 20.0);
        let v = h.json(["a", "b"]);
        assert_eq!(v["a"]["runs"], json!([[10.0, "needs_you"], [HISTORY_S + 20.0, "working"]]), "the run that was on when the window starts stays");
        assert!(v.get("b").is_none(), "not seen for two hours: forgotten");
    }
}
