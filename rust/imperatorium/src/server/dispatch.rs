//! Sending to sessions: resume, new, close, focus, type, the queue of prompts and the dictation that feeds it.

use super::*;

/// Why a session on a host that stopped answering cannot be sent to.
pub(super) fn unreachable_why(row: &Row) -> String {
    let host = row.get("host").map(crate::pyish::py_str).unwrap_or_else(|| "its host".into());
    let error = row.get("unreachable_error").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let next = row.get("next_try").and_then(Value::as_f64).map(|t| (t - Shared::now()).max(0.0).round() as i64);
    let mut out = format!("{host} is not answering");
    if !error.is_empty() {
        out += &format!(" ({error})");
    }
    match next {
        Some(s) if s > 0 => out += &format!(" - next try in {s}s, or Retry now"),
        _ => out += " - trying again now",
    }
    out
}

/// The modes `/api/dispatch` takes (README); anything else is refused.
const DISPATCH_MODES: &[&str] = &["auto", "inject", "launch", "background", "dry-run"];

/// The most prompts one session's queue holds.
pub(super) const QUEUE_MAX: usize = 100;

/// How long the queue sweep leaves a session after delivering to it.
const DRAIN_GAP_S: f64 = 10.0;

impl Shared {
    /// Control.resume: resume or fork a local session, in a new tab or in
    /// the background.
    pub(super) fn resume(
        &self,
        store: &crate::store::Store,
        session_id: &str,
        where_: &str,
        fork: bool,
        prompt: Option<&str>,
        cwd: Option<String>,
    ) -> Value {
        let row = self.row(session_id);
        if let Some(r) = row.as_ref().filter(|r| truthy(r.get("remote"))) {
            return json!({"ok": false, "error": format!("resuming a session on {} is not supported yet",
                crate::pyish::py_str(r.get("host").unwrap_or(&Value::Null)))});
        }
        let text = |r: &Row, k: &str| {
            r.get(k)
                .filter(|v| truthy(Some(v)))
                .map(crate::pyish::py_str)
        };
        let mut cwd = cwd.or_else(|| row.as_ref().and_then(|r| text(r, "cwd")));
        if cwd.is_none() {
            cwd = self
                .history
                .list()
                .iter()
                .find(|h| h.get("session_id").and_then(Value::as_str) == Some(session_id))
                .and_then(|h| {
                    h.get("cwd")
                        .filter(|v| truthy(Some(v)))
                        .map(crate::pyish::py_str)
                });
        }
        if let Some(r) = &row {
            if (truthy(r.get("pid")) || truthy(r.get("status"))) && !fork && where_ == "window" {
                return json!({"ok": false, "error": "that session is still running - focus it, or fork it to branch off"});
            }
        }
        let mut options = self
            .config()
            .get("background")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        // It goes back to the provider it was on (providers.rs).
        let profile = self.session_profile(session_id);
        if let Err(e) = self.with_profile(&mut options, profile.as_deref()) {
            return json!({"ok": false, "error": e});
        }
        // In the mode it ran in, not Settings > Background's (2026-12-03).
        let kind = if fork { crate::spawn::Kind::Fork } else { crate::spawn::Kind::Resume };
        if let Err(e) = self.choose_mode(&mut options, kind, where_ == "background", None, Some(session_id),
                                         profile.as_deref()) {
            return json!({"ok": false, "error": e});
        }
        self.api_safe_when_stopped(session_id);
        self.keep_model(&mut options, session_id, profile.as_deref());
        // A fork runs beside the session it came from, so it gets a worktree
        // of its own, made from the branch that session has checked out -
        // else both edit the same files. A resume by id finds the session
        // from any directory (checked 2026-11-21 against 2.1.330).
        let made = match cwd.as_deref() {
            Some(c) if fork && std::path::Path::new(c).is_dir() => {
                let name = format!("fork-{}", session_id.chars().take(8).collect::<String>());
                match crate::changes::make_worktree(c, &name) {
                    Ok(m) => m,
                    Err(e) => return json!({"ok": false, "error": format!("could not make its worktree: {e}")}),
                }
            }
            _ => None,
        };
        let run_in = made
            .as_ref()
            .and_then(|m| m["path"].as_str().map(str::to_string))
            .or_else(|| cwd.clone());
        let mut got =
            match crate::launch::resume(session_id, run_in.as_deref(), where_, fork, prompt, &options)
            {
                Ok(g) => g,
                Err(e) => {
                    if let Some(m) = &made {
                        crate::changes::drop_worktree(m);
                    }
                    return json!({"ok": false, "error": e});
                }
            };
        if where_ == "background" {
            self.record_background(got.get("id").and_then(Value::as_str), profile.as_deref());
        }
        let mut e = json!({"kind": if fork { "fork" } else { "resume" }, "session_id": session_id,
                           "cwd": cwd, "summary": got["command"]});
        if let Some(m) = &made {
            let base = match m["base"].as_str() {
                Some(b) => b.to_string(),
                None => m["start"].as_str().unwrap_or("").chars().take(12).collect(),
            };
            for (k, v) in [("worktree", m["path"].clone()), ("branch", m["branch"].clone()),
                           ("base", json!(base))] {
                e[k] = v.clone();
                got[k] = v;
            }
        }
        store.add_event_json(e);
        self.invalidate();
        got
    }

    /// Control.new_session: a fresh session in the same project, in a new
    /// tab; with `close`, the old one ends once the new one is launched.
    pub(super) fn new_session(
        &self,
        store: &crate::store::Store,
        session_id: Option<&str>,
        cwd: Option<String>,
        close: bool,
        start: crate::launch::Start,
    ) -> Value {
        let row = session_id.and_then(|s| self.row(s));
        if let Some(r) = row.as_ref().filter(|r| truthy(r.get("remote"))) {
            return json!({"ok": false, "error": format!("starting a session on {} is not supported yet",
                crate::pyish::py_str(r.get("host").unwrap_or(&Value::Null)))});
        }
        if close && !row.as_ref().is_some_and(|r| truthy(r.get("pid"))) {
            return json!({"ok": false, "error": NOT_RUNNING});
        }
        let cwd = cwd.or_else(|| {
            row.as_ref().and_then(|r| {
                r.get("cwd")
                    .filter(|v| truthy(Some(v)))
                    .map(crate::pyish::py_str)
            })
        });
        let sid = uuid4();
        let profile = self.choose_profile(start.provider.map(|v| json!(v)).as_ref(), start.model, None);
        let settings = match profile.as_deref().map(|n| self.profile_settings(n)).transpose() {
            Ok(s) => s,
            Err(e) => return json!({"ok": false, "error": e}),
        };
        let mut got = match crate::launch::new_session(cwd.as_deref(), &sid, start.permission_mode, start.model, start.effort,
                                                       settings.as_deref()) {
            Ok(g) => g,
            Err(e) => return json!({"ok": false, "error": e}),
        };
        store.set_profile(&sid, profile.as_deref());
        let named = start.model.filter(|m| !m.is_empty() && *m != "default").map(str::to_string)
            .or_else(|| if profile.is_none() { cwd.as_deref().and_then(crate::preflight::settings_model) } else { None });
        self.live.note_start(&sid, start.permission_mode, named.as_deref());
        let e = json!({"kind": "new", "cwd": cwd, "summary": got["command"], "session_id": got["session_id"]});
        store.add_event_json(e);
        if close {
            got["closed"] = self.close_row(store, row.as_ref().unwrap());
        }
        self.invalidate();
        got
    }

    /// Control.close_session: end a local session and, with it, its tab; a
    /// host's session ends over SSH (close_remote).
    pub(super) fn close_session(&self, store: &crate::store::Store, session_id: Option<&str>) -> Value {
        let row = session_id.and_then(|s| self.row(s));
        if let Some(r) = row.as_ref().filter(|r| truthy(r.get("remote"))) {
            return self.close_remote(store, r);
        }
        // Nothing left to end (2026-12-08): the ✕ was meant to take the tile
        // away, so a row with no process goes the way a dismiss would, and
        // one no longer listed at all is already gone.
        let Some(row) = row else {
            if session_id.is_some_and(|s| !s.is_empty()) {
                return json!({"ok": true, "how": "gone"});
            }
            return json!({"ok": false, "error": NOT_RUNNING});
        };
        if !truthy(row.get("pid")) {
            let id = row.get("key").cloned().unwrap_or(Value::Null);
            let got = self.dismiss_session(store, Some(&id), false);
            return if got.get("ok") == Some(&json!(true)) { json!({"ok": true, "how": "gone"}) } else { got };
        }
        // A `claude --bg` session is run by Claude Code's supervisor, which
        // starts a killed one again (~20 s later, seen 2026-11-23 on
        // 2.1.330): it is stopped through `claude stop`, which it honours.
        let got = match bg_id(&row) {
            Some(id) => self.stop_background(store, &row, &id),
            None => self.close_row(store, &row),
        };
        // The ✕ ends the session and takes its tile off the list
        // (2026-11-23): the conversation is still in History to resume.
        if got.get("ok") == Some(&json!(true)) {
            self.forget_row(store, &row);
        }
        self.invalidate();
        got
    }

    /// End a session on a remote host and take it off the list (2026-12-21:
    /// "closing a session on developmenthost1 is not supported yet" for two
    /// finished `--bg` probes). One with nothing running there goes as the
    /// local ✕ takes a row with no process; a running one is stopped on the
    /// host first (remote::end_session). A host not answering is refused:
    /// Remove anyway is for that, and says it ends nothing.
    fn close_remote(&self, store: &crate::store::Store, row: &Row) -> Value {
        if truthy(row.get("unreachable")) {
            return json!({"ok": false, "unreachable": true, "error": unreachable_why(row)});
        }
        let host = row.get("host").map(crate::pyish::py_str).unwrap_or_default();
        let pid = row.get("pid").and_then(Value::as_u64).filter(|p| *p != 0);
        let bg = bg_id(row);
        let settled = matches!(row.get("state").and_then(Value::as_str), Some("stopped" | "done" | "failed"));
        let summary = if pid.is_none() && (bg.is_none() || settled) {
            "gone".to_string()
        } else {
            let Some(fleet) = self.fleet.as_ref().filter(|f| f.host(&host).is_some()) else {
                return json!({"ok": false, "error": format!("host {host} is not configured")});
            };
            match fleet.end_session(&host, bg.as_deref(), pid) {
                Ok(how) => how.to_string(),
                Err(e) => {
                    store.add_event_json(json!({"kind": "close", "host": host,
                        "cwd": row.get("cwd").cloned().unwrap_or(Value::Null),
                        "session_id": row.get("sessionId").cloned().unwrap_or(Value::Null), "summary": e}));
                    return json!({"ok": false, "error": format!("ending it on {host}: {e}")});
                }
            }
        };
        store.add_event_json(json!({"kind": "close", "host": host,
            "cwd": row.get("cwd").cloned().unwrap_or(Value::Null),
            "session_id": row.get("sessionId").cloned().unwrap_or(Value::Null), "summary": summary}));
        self.forget_row(store, row);
        self.invalidate();
        json!({"ok": true, "how": summary})
    }

    /// `claude stop <id>` for a background session: {ok, how: "stopped"}.
    fn stop_background(&self, store: &crate::store::Store, row: &Row, id: &str) -> Value {
        let got = run_claude_stop(id);
        let summary = got.get("how").or(got.get("error")).cloned().unwrap_or(Value::Null);
        let e = json!({"kind": "close", "cwd": row.get("cwd").cloned().unwrap_or(Value::Null),
                       "session_id": row.get("sessionId").cloned().unwrap_or(Value::Null), "summary": summary});
        store.add_event_json(e);
        got
    }

    /// Off the list until it has a process again (snapshot's undismiss).
    fn forget_row(&self, store: &crate::store::Store, row: &Row) {
        let key = row.get("key").and_then(Value::as_str).unwrap_or("");
        let sid = row.get("sessionId").and_then(Value::as_str).unwrap_or("");
        if !key.is_empty() {
            store.dismiss(key);
        }
        if !sid.is_empty() {
            store.forget(sid);
        }
        // A host's session is kept under its key, host/sid.
        if !key.is_empty() && key != sid {
            store.forget(key);
        }
    }

    /// Control._close_row.
    fn close_row(&self, store: &crate::store::Store, row: &Row) -> Value {
        let got = crate::closing::close(row.get("pid").unwrap_or(&Value::Null));
        let summary = got
            .get("how")
            .filter(|v| truthy(Some(v)))
            .or(got.get("error"))
            .cloned()
            .unwrap_or(Value::Null);
        let e = json!({"kind": "close", "cwd": row.get("cwd").cloned().unwrap_or(Value::Null),
                       "session_id": row.get("sessionId").cloned().unwrap_or(Value::Null), "summary": summary});
        store.add_event_json(e);
        got
    }

    /// POST /permission/park, from this machine's hook or (with `_host` set
    /// by the listener) a remote host's: the hook blocks here until a human
    /// answers, passes it to the terminal, or nobody waits for it any more.
    /// No verdict is a silent "ask": the terminal prompts.
    pub(super) fn park_request(&self, p: &Map<String, Value>) -> Value {
        let wait = self.park_wait(p);
        // Wake the window's stream: it says "pending" once the request is in.
        self.invalidate();
        let (verdict, who, answers) = self.pending.park_while(p, wait, |item| self.park_abandoned(item));
        if !verdict.is_null() {
            self.answered(p);
        }
        let mut reply = json!({"verdict": verdict, "decided_by": who});
        if truthy(Some(&answers)) {
            reply["answers"] = answers;
        }
        reply
    }

    /// A parked request was answered: the session is no longer blocked on
    /// it, so the "needs permission" its Notification raised goes. It stayed
    /// while the session worked on after an Allow, until its turn ended - a
    /// working session read as blocked, and `n` went to it first (persona
    /// runs, 2026-11-24). A wait of any other kind is left alone.
    fn answered(&self, p: &Map<String, Value>) {
        let store = &self.store;
        let Some(sid) = p.get("session_id").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            return;
        };
        let key = match p.get("_host").and_then(Value::as_str).filter(|h| !h.is_empty()) {
            Some(host) => super::snapshot::remote_key(host, sid),
            None => sid.to_string(),
        };
        let rec = store.session(&key).unwrap_or_default();
        let blocked = rec.get("attention_kind").and_then(Value::as_str) == Some("notification")
            && matches!(rec.get("attention_reason").and_then(Value::as_str), Some("needs permission" | "input needed"));
        if blocked {
            store.clear_attention(&key);
            self.invalidate();
        }
    }

    /// Whether nobody waits for parked `item` any more: this machine's hook
    /// process has ended (Claude Code ends it when the person interrupts),
    /// or the session ended - or, for a remote one, whose hook cannot be
    /// looked at from here, its turn stopped.
    pub(super) fn park_abandoned(&self, item: &Map<String, Value>) -> bool {
        let host = item.get("host").and_then(Value::as_str);
        if host.is_none() {
            if let Some(pid) = item.get("hook_pid").and_then(Value::as_u64) {
                if !crate::proc::pid_alive(pid as u32) {
                    return true;
                }
            }
        }
        let Some(sid) = item.get("session_id").and_then(Value::as_str) else {
            return false;
        };
        let key = match host {
            Some(h) => super::snapshot::remote_key(h, sid),
            None => sid.to_string(),
        };
        let at = item.get("at").and_then(Value::as_f64).unwrap_or(0.0);
        self.row(&key).is_some_and(|r| {
            let after = r.get("last_event_at").and_then(Value::as_f64).is_some_and(|t| t > at);
            let ended = match r.get("last_event").and_then(Value::as_str) {
                Some("SessionEnd") => true,
                Some("Stop" | "StopFailure") => host.is_some(),
                _ => false,
            };
            after && ended
        })
    }

    /// Control.park_wait: how long a parked request is held. A background
    /// session has no terminal, so it gets `wait_background`; a question
    /// takes longer to answer than an Allow.
    pub(super) fn park_wait(&self, p: &Map<String, Value>) -> f64 {
        let num = |k: &str| {
            p.get(k)
                .filter(|v| truthy(Some(v)))
                .and_then(crate::pyish::py_float)
                .unwrap_or(0.0)
        };
        let mut wait = num("wait");
        if p.get("tool_name").and_then(Value::as_str) == Some(crate::pending::QUESTION_TOOL)
            && p.get("wait_question").is_some_and(|v| !v.is_null())
        {
            wait = wait.max(
                p.get("wait_question")
                    .and_then(crate::pyish::py_float)
                    .unwrap_or(0.0),
            );
        }
        let Some(bg) = p.get("wait_background").filter(|v| !v.is_null()) else {
            return wait;
        };
        let sid = p.get("session_id").and_then(Value::as_str);
        let background = self
            .sessions(2.0)
            .iter()
            .find(|r| r.get("sessionId").and_then(Value::as_str) == sid && sid.is_some())
            .is_some_and(|r| r.get("kind").and_then(Value::as_str) == Some("background"));
        if background {
            return crate::pyish::py_float(bg).unwrap_or(0.0);
        }
        wait
    }

    /// Control.enqueue: hold `prompt` until the session's turn ends; one
    /// that is idle and reachable gets it at once.
    pub(super) fn enqueue(
        &self,
        store: &crate::store::Store,
        session_id: &str,
        prompt: &str,
        as_user: bool,
    ) -> Value {
        let Some(row) = self.row(session_id) else {
            return json!({"ok": false, "error": "no such session"});
        };
        // Each queued prompt is rewritten with the whole state on every
        // change: a queue that only grows makes every write slower.
        let key = row.get("key").and_then(Value::as_str).unwrap_or(session_id);
        if store.queued(key).len() >= QUEUE_MAX {
            return json!({"ok": false, "error": format!("its queue already holds {QUEUE_MAX} prompts; let some run or remove some first")});
        }
        if crate::slash::is_command(prompt) {
            // Refuse now what could never be typed, rather than leave it at
            // the head of the queue failing on every sweep.
            // A remote session whose mod runs commands takes them through
            // it (2026-12-09); without one, nothing can type there.
            if let Some(why) = crate::slash::refusal_in(prompt, Some(&self.known_for(session_id)))
                .or_else(|| if self.ops_mod(&row).is_some() { None } else { crate::slash::unreachable(&row) })
            {
                return json!({"ok": false, "error": why});
            }
        }
        let key = row
            .get("key")
            .and_then(Value::as_str)
            .filter(|k| !k.is_empty())
            .unwrap_or(session_id)
            .to_string();
        let item = store.enqueue(&key, prompt, as_user);
        self.invalidate();
        if row.get("status").and_then(Value::as_str) == Some("idle")
            && !holds_queue(&row)
            && truthy(row.get("dispatchable"))
        {
            self.drain(store, &key);
        }
        json!({"ok": true, "queued": item, "session": session_id,
               "waiting": store.queued(&key).len()})
    }

    /// Control.drain: deliver the oldest queued prompt for `key`; its id.
    pub(super) fn drain(&self, store: &crate::store::Store, key: &str) -> Option<Value> {
        self.drain_row(store, key, None)
    }

    /// [`drain`](Self::drain) with the session's row when the caller has just
    /// read it (the sweep: one snapshot for every queued session, not one
    /// rebuild - a `claude agents` - each).
    fn drain_row(&self, store: &crate::store::Store, key: &str, row: Option<&Row>) -> Option<Value> {
        if store.queued(key).is_empty() {
            return None;
        }
        // One drain at a time per session; and the sweep, which judges
        // "idle" from a snapshot that can be seconds old, leaves a session
        // alone for a while after a delivery (the Stop hook's drain does not
        // wait: it comes after the turn). One queued prompt per turn.
        {
            let mut d = self.draining.lk();
            let recent = d.1.get(key).is_some_and(|t| Self::now() - t < DRAIN_GAP_S);
            if d.0.contains(key) || (row.is_some() && recent) {
                return None;
            }
            d.0.insert(key.to_string());
        }
        struct Done<'a>(&'a Mutex<(std::collections::HashSet<String>, HashMap<String, f64>)>, String, bool);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                let mut d = self.0.lk();
                d.0.remove(&self.1);
                if self.2 {
                    d.1.insert(self.1.clone(), std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH).map(|x| x.as_secs_f64()).unwrap_or(0.0));
                }
            }
        }
        let mut done = Done(&self.draining, key.to_string(), false);
        let row = match row {
            Some(r) => r.clone(),
            None => {
                self.invalidate();
                self.sessions(2.0)
                    .iter()
                    .find(|r| r.get("key").and_then(Value::as_str) == Some(key))
                    .cloned()?
            }
        };
        if !truthy(row.get("dispatchable")) {
            return None; // the sweep retries once it registers
        }
        // The head of the queue, left there until it is handed on: through a
        // mod it goes into the kept outbox under its own id first, so a
        // restart in between finds it in one place or the other - and the
        // mod, which knows the id, never submits it twice.
        let item = store.queued(key).into_iter().next()?;
        let prompt = item.get("prompt").and_then(Value::as_str).unwrap_or("");
        let error = if crate::slash::is_command(prompt) {
            let got = self.run_command(store, &row, prompt, false);
            if got["ok"] == json!(true) {
                None
            } else {
                Some(crate::pyish::py_str(&got["error"]))
            }
        } else {
            self.deliver_item(store, &row, prompt, truthy(item.get("as_user")), Some(&item))
        };
        if let Some(e) = error {
            store.queue_error(key, item.get("id").unwrap_or(&Value::Null), &e);
            return None;
        }
        store.unqueue(key, item.get("id").unwrap_or(&Value::Null));
        if let Some(req) = item.get("request").and_then(Value::as_str) {
            self.request_delivered(req);
        }
        done.2 = true;
        self.invalidate();
        item.get("id").cloned()
    }

    /// Control.sweep_queue: deliver to queued sessions that are idle and not
    /// waiting on you - a prompt queued before the session had a token, or a
    /// missed Stop.
    pub(super) fn sweep_queue(&self) -> Vec<Value> {
        let store = &self.store;
        self.requests_sweep();
        self.constellations_sweep();
        let keys = store.queued_keys();
        if keys.is_empty() {
            return vec![];
        }
        self.invalidate();
        let rows: HashMap<String, Row> = self
            .sessions(2.0)
            .iter()
            .filter_map(|r| Some((r.get("key")?.as_str()?.to_string(), r.clone())))
            .collect();
        let mut out = vec![];
        for key in keys {
            let Some(row) = rows.get(&key) else { continue };
            if row.get("status").and_then(Value::as_str) == Some("idle")
                && !holds_queue(row)
                && truthy(row.get("dispatchable"))
            {
                if let Some(id) = self.drain_row(store, &key, Some(row)) {
                    out.push(id);
                }
            }
        }
        out
    }

    /// Whether `deliver` hands this row's prompts to its mod (else its inbox).
    fn via_mod(&self, row: &Row) -> bool {
        self.modlink.as_ref().is_some_and(|l| l.live(&mod_key(row), Self::now()))
    }

    /// Control._deliver: put the prompt in the session's inbox. None, or the
    /// error. (The mod's path, for sessions whose mod is live, comes with the
    /// mod link; remote hosts with phase 4.)
    fn deliver(
        &self,
        store: &crate::store::Store,
        row: &Row,
        prompt: &str,
        as_user: bool,
    ) -> Option<String> {
        self.deliver_item(store, row, prompt, as_user, None)
    }

    /// [`deliver`](Self::deliver) of a queued prompt: through a mod it keeps
    /// the queue item's id (and its request's), see drain_row.
    fn deliver_item(
        &self,
        store: &crate::store::Store,
        row: &Row,
        prompt: &str,
        as_user: bool,
        item: Option<&Value>,
    ) -> Option<String> {
        let sid = row.get("sessionId").and_then(Value::as_str).unwrap_or("");
        let mk = mod_key(row);
        if let Some(link) = self
            .modlink
            .as_ref()
            .filter(|l| l.live(&mk, Self::now()))
        {
            // The mod submits it once the session is idle: as the person's
            // own words only when they sent it from the window.
            // A request between sessions (requests.rs) says who sent it and
            // how its reply goes back; the generic note ("no sending session
            // behind it") would contradict it.
            let text = if as_user || prompt.starts_with(crate::requests::MARK_PREFIX) {
                prompt.to_string()
            } else {
                crate::conversation::with_origin(prompt)
            };
            let queued = item.and_then(|i| i.get("id")).and_then(Value::as_str);
            let request = item.and_then(|i| i.get("request")).and_then(Value::as_str);
            let id = match queued {
                Some(q) => link.offer_with_id(&mk, q, &text, as_user, Self::now(), request),
                None => link.offer(&mk, &text, as_user, Self::now()),
            };
            self.save_mod_outbox();
            let e = json!({"kind": "dispatch_mod", "session_id": sid,
                           "cwd": row.get("cwd").cloned().unwrap_or(Value::Null), "as_user": as_user,
                           "mod_prompt": id, "summary": crate::pyish::take(prompt, 280)});
            store.add_event_json(e);
            self.invalidate();
            return None;
        }
        let text = crate::conversation::with_origin(prompt);
        let socket = row.get("socket").and_then(Value::as_str).unwrap_or("");
        let token = row.get("token").and_then(Value::as_str);
        let host = truthy(row.get("remote"))
            .then(|| row.get("host").map(crate::pyish::py_str).unwrap_or_default());
        let sent = match &host {
            Some(h) => match self.fleet.as_ref().filter(|f| f.host(h).is_some()) {
                None => return Some(format!("host {h} is not configured")),
                Some(f) => f.inject(h, socket, token, &text),
            },
            None => crate::inbox::send(socket, token, &text),
        };
        if let Err(e) = sent {
            return Some(e);
        }
        let sid = row.get("sessionId").cloned().unwrap_or(Value::Null);
        let summary = crate::pyish::take(&crate::conversation::strip_origin(&text), 280);
        let mut e = json!({"kind": "dispatch_inject", "session_id": sid,
                       "cwd": row.get("cwd").cloned().unwrap_or(Value::Null), "summary": summary});
        if let Some(h) = host.filter(|h| !h.is_empty()) {
            e["host"] = json!(h);
        }
        store.add_event_json(e);
        None
    }

    /// Control.dispatch: route an utterance. mode is auto | inject | launch |
    /// background | dry-run. `session_id` or `path` skip the name matching:
    /// the window has already chosen. Only from the window does a prompt
    /// speak as the person (as_user).
    pub(super) fn dispatch(
        &self,
        store: &crate::store::Store,
        p: &Map<String, Value>,
        as_user: bool,
    ) -> Value {
        let text = |k: &str| {
            p.get(k)
                .filter(|v| truthy(Some(v)))
                .map(crate::pyish::py_str)
        };
        let mode = match p.get("mode") {
            None => "auto".to_string(),
            Some(v) => crate::pyish::py_str(v),
        };
        // A mode it does not know is refused: a typo used to fall through to
        // launch and open a terminal window (persona runs, 2026-11-24).
        if !DISPATCH_MODES.contains(&mode.as_str()) {
            return json!({"ok": false, "error": format!(
                "mode is one of {} (not {})", DISPATCH_MODES.join(", "), crate::pyish::py_repr(&json!(mode)))});
        }
        let session_id = text("session_id");
        let mut prompt = text("prompt");
        let mut project = text("project");
        if let (Some(sid), Some(pr), "dry-run") = (&session_id, &prompt, mode.as_str()) {
            // What a send to this session would do, doing nothing: it used to
            // fall through to project routing and be refused ("no project named").
            let Some(row) = self.row(sid) else {
                return json!({"ok": false, "error": "no such session"});
            };
            let name = row.get("name").cloned().unwrap_or(Value::Null);
            let (would, reachable) = if crate::slash::is_command(pr) {
                ("command", true)
            } else if truthy(row.get("dispatchable")) || (!truthy(row.get("remote")) && self.via_mod(&row)) {
                ("inject", true)
            } else {
                ("inject", false)
            };
            let mut out = json!({"ok": true, "action": "dry-run", "session": sid, "session_name": name,
                                 "prompt": pr, "would": would, "reachable": reachable});
            if !reachable {
                out["note"] = json!("that session is not reachable yet - it registers on its next hook event");
            }
            return out;
        }
        if let (Some(sid), Some(pr)) = (&session_id, &prompt) {
            if mode == "auto" || mode == "inject" {
                // As the dry run reads it (row): by key, or an id only one has.
                let Some(row) = self.row(sid) else {
                    return json!({"ok": false, "error": "no such session"});
                };
                if truthy(row.get("unreachable")) {
                    // Its host stopped answering: the prompt would go nowhere.
                    return json!({"ok": false, "unreachable": true, "error": unreachable_why(&row)});
                }
                if crate::slash::is_command(pr) {
                    return self.run_command(store, &row, pr, true);
                }
                if !truthy(row.get("dispatchable")) {
                    // Claude Code relaunching a session (its daemon does, on an
                    // update) gives it a new inbox without a hook to say so.
                    if truthy(row.get("stale_credential")) {
                        return json!({"ok": false, "error":
                            "that session is not reachable (Claude Code restarted it, so its credential is out of date - it registers again on its next hook event)"});
                    }
                    return json!({"ok": false, "error":
                        "that session is not reachable (no credential yet - it registers on its next hook event)"});
                }
                // Which way it went, so the window says it rightly (it said
                // "inbox" for a prompt its mod took as the person's words).
                let via = if self.via_mod(&row) { "mod" } else { "inbox" };
                if let Some(e) = self.deliver(store, &row, pr, as_user) {
                    return json!({"ok": false, "error": e});
                }
                return json!({"ok": true, "action": "inject", "session": sid, "via": via,
                              "session_name": row.get("name").cloned().unwrap_or(Value::Null),
                              "host": row.get("host").cloned().unwrap_or(Value::Null)});
            }
        }
        if let (Some(t), None) = (text("text"), &prompt) {
            let (spoken, said) = crate::projects::parse_utterance(&t);
            prompt = Some(said).filter(|s| !s.is_empty());
            project = project.or(spoken);
        }
        let Some(prompt) = prompt else {
            return json!({"ok": false, "error": "no prompt"});
        };
        let res = if let Some(path) = text("path") {
            match self.exact_project(&path, text("host").as_deref()) {
                Some(r) => r,
                None => return json!({"ok": false, "error": format!("no project at {path}")}),
            }
        } else if let Some(name) = &project {
            crate::projects::resolve(name, &self.catalogue())
        } else {
            return json!({"ok": false, "error": "no project named"});
        };
        let heard = project
            .clone()
            .map(Value::from)
            .unwrap_or_else(|| res["match"]["name"].clone());
        let mut out = json!({"heard_project": heard, "prompt": prompt, "confidence": res["confidence"],
                             "score": res["score"], "candidates": res["candidates"]});
        let shown = crate::pyish::py_repr(&project.clone().map(Value::from).unwrap_or(Value::Null));
        let set = |out: &mut Value, more: Value| {
            if let Value::Object(more) = more {
                for (k, v) in more {
                    out[&k] = v;
                }
            }
        };
        if res["confidence"] == "none" {
            set(
                &mut out,
                json!({"ok": false, "error": format!("no project matched {shown}")}),
            );
            return out;
        }
        // A merely probable match is never acted on silently: a misheard
        // name costs a keystroke, not a prompt at the wrong repository.
        if res["confidence"] != "certain" && !truthy(p.get("confirm")) {
            set(
                &mut out,
                json!({"ok": false, "needs_confirmation": true,
                                 "error": format!("ambiguous project {shown}")}),
            );
            return out;
        }
        let m = res["match"].clone();
        out["project"] = m.clone();
        if mode == "dry-run" {
            set(&mut out, json!({"ok": true, "action": "dry-run"}));
            return out;
        }
        let path = m["path"].as_str().unwrap_or("").to_string();
        let remote = truthy(m.get("host"));
        if crate::slash::is_command(&prompt) {
            // Never a launch: a new session started on "/compact" would be a
            // stranger doing nothing useful.
            let target = if remote {
                None
            } else {
                self.session_for(&path)
            };
            let Some(target) = target else {
                set(
                    &mut out,
                    json!({"ok": false, "error":
                    "no running session on this machine for that project to run the command in"}),
                );
                return out;
            };
            let got = self.run_command(store, &target, &prompt, true);
            set(&mut out, got);
            return out;
        }
        let background_options = || -> Map<String, Value> {
            self.config()
                .get("background")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|(k, _)| {
                    ["model", "permission_mode", "agent", "name", "extra"].contains(&k.as_str())
                })
                .collect()
        };
        if remote {
            let name = crate::pyish::py_str(&m["host"]);
            let Some(host) = self
                .fleet
                .as_ref()
                .and_then(|f| f.host(&name).cloned())
            else {
                set(
                    &mut out,
                    json!({"ok": false, "error": format!("host {name} is not configured")}),
                );
                return out;
            };
            // A live session there whose hooks have reported in is reached
            // as a local one is. Otherwise - and always for launch or
            // background, with no window here to open - the work becomes a
            // background session over there.
            if mode == "auto" || mode == "inject" {
                let target = self.session_for_on(&path, Some(&name));
                let error = match &target {
                    Some(t) => self.deliver(store, t, &prompt, as_user),
                    None => Some("no dispatchable session for that project".to_string()),
                };
                match (error, target) {
                    (None, Some(t)) => {
                        set(
                            &mut out,
                            json!({"ok": true, "action": "inject", "host": name,
                                   "session": t.get("sessionId").cloned().unwrap_or(Value::Null),
                                   "session_name": t.get("name").cloned().unwrap_or(Value::Null)}),
                        );
                        return out;
                    }
                    (Some(e), _) if mode == "inject" => {
                        set(&mut out, json!({"ok": false, "error": e}));
                        return out;
                    }
                    _ => {}
                }
            }
            // A model or provider picked in the window (New session on a
            // host's project): the profile goes there first. Only the window
            // may spend a provider's key this way.
            let mut options = background_options();
            if as_user {
                if let Some(m) = text("model").filter(|m| m != "default") {
                    if !crate::providers::valid_model(&m) {
                        set(&mut out, json!({"ok": false, "error": format!("not a model name: {m}")}));
                        return out;
                    }
                    options.insert("model".into(), json!(m));
                }
                if let Some(name) = self.choose_profile(p.get("provider"), text("model").as_deref(), None) {
                    let installed = self.remote_profile_settings(&name).and_then(|settings| {
                        let token = self.host_token(&host.name)?;
                        self.fleet.as_ref().ok_or("no remote hosts".to_string())?
                            .install_profile(&host.name, &name, &settings, &token)
                    });
                    if let Err(e) = installed {
                        set(&mut out, json!({"ok": false, "error": e}));
                        return out;
                    }
                    // Its starting mode, as any new session's (crate::spawn::start_mode).
                    if let Err(e) = self.choose_mode(&mut options, crate::spawn::Kind::New, true, None, None,
                                                     Some(&name)) {
                        set(&mut out, json!({"ok": false, "error": e}));
                        return out;
                    }
                    options.insert("remote_profile".into(), json!(name));
                }
            }
            match crate::remote::start_background(&host, &path, &prompt, &options) {
                Err(e) => set(&mut out, json!({"ok": false, "error": e})),
                Ok(started) => {
                    let e = json!({"kind": "dispatch_remote", "cwd": path,
                                   "summary": crate::pyish::take(&prompt, 280),
                                   "host": name, "bg_id": started["id"]});
                    store.add_event_json(e);
                    set(
                        &mut out,
                        json!({"ok": true, "action": "remote", "host": name, "bg_id": started["id"]}),
                    );
                }
            }
            return out;
        }
        if mode == "background" {
            // In a worktree of its own, made here from the branch the chosen
            // session has checked out (else the project's): left to Claude
            // Code it would branch from the remote's default branch, which on
            // a long-lived feature branch is the wrong code.
            let options = background_options();
            let mut source = path.clone();
            if let Some(row) = session_id.as_deref().and_then(|sid| self.row(sid)) {
                let cwd = row.get("cwd").and_then(Value::as_str).unwrap_or("");
                if !truthy(row.get("remote")) && !cwd.is_empty() && std::path::Path::new(cwd).is_dir() {
                    source = cwd.to_string();
                }
            }
            let name = crate::background::short_name(&prompt)
                .or_else(|| options.get("name").filter(|v| truthy(Some(v))).map(crate::pyish::py_str))
                .unwrap_or_else(|| "bg".into());
            let made = match crate::changes::make_worktree(&source, &name) {
                Ok(m) => m,
                Err(e) => {
                    set(&mut out, json!({"ok": false, "error": format!("could not make its worktree: {e}")}));
                    return out;
                }
            };
            let run_in = made
                .as_ref()
                .and_then(|m| m["path"].as_str())
                .unwrap_or(&path)
                .to_string();
            match crate::background::start(&prompt, &run_in, &options) {
                Err(e) => {
                    if let Some(m) = &made {
                        crate::changes::drop_worktree(m);
                    }
                    set(&mut out, json!({"ok": false, "error": e}));
                }
                Ok(started) => {
                    let mut e = json!({"kind": "dispatch_background", "cwd": path,
                                   "summary": crate::pyish::take(&prompt, 280), "bg_id": started["id"]});
                    let mut done = json!({"ok": true, "action": "background", "bg_id": started["id"]});
                    if let Some(m) = &made {
                        let base = match m["base"].as_str() {
                            Some(b) => b.to_string(),
                            None => m["start"].as_str().unwrap_or("").chars().take(12).collect(),
                        };
                        let extra = [("worktree", m["path"].clone()), ("branch", m["branch"].clone()),
                                     ("base", json!(base))];
                        for (k, v) in extra {
                            e[k] = v.clone();
                            done[k] = v;
                        }
                    }
                    store.add_event_json(e);
                    self.invalidate();
                    set(&mut out, done);
                }
            }
            return out;
        }
        if mode == "auto" || mode == "inject" {
            match self.session_for(&path) {
                Some(target) => match self.deliver(store, &target, &prompt, as_user) {
                    None => {
                        set(
                            &mut out,
                            json!({"ok": true, "action": "inject",
                            "session": target.get("sessionId").cloned().unwrap_or(Value::Null),
                            "session_name": target.get("name").cloned().unwrap_or(Value::Null)}),
                        );
                        return out;
                    }
                    Some(e) if mode == "inject" => {
                        set(&mut out, json!({"ok": false, "error": e}));
                        return out;
                    }
                    Some(_) => {} // auto: a window instead
                },
                None if mode == "inject" => {
                    set(
                        &mut out,
                        json!({"ok": false, "error": "no dispatchable session for that project"}),
                    );
                    return out;
                }
                None => {}
            }
        }
        match crate::deeplink::launch(&path, &prompt) {
            Err(e) => set(&mut out, json!({"ok": false, "error": e})),
            Ok(url) => {
                let e = json!({"kind": "dispatch_launch", "cwd": path, "summary": crate::pyish::take(&prompt, 280)});
                store.add_event_json(e);
                set(
                    &mut out,
                    json!({"ok": true, "action": "launch", "url": url}),
                );
            }
        }
        out
    }

    /// Control._exact_project: the catalogue entry at `path`, as a certain
    /// match. (The catalogue holds this machine's projects only until remote
    /// hosts are ported.)
    fn exact_project(&self, path: &str, host: Option<&str>) -> Option<Value> {
        let host = host.filter(|h| !h.is_empty());
        let want = match host {
            // A remote path is the host's, compared as written.
            Some(_) => path.to_string(),
            None => paths::abs_normcase(path)?,
        };
        let proj = self.catalogue().into_iter().find(|p| {
            let theirs = p.get("host").filter(|h| truthy(Some(h))).map(crate::pyish::py_str);
            theirs.as_deref() == host
                && match host {
                    Some(_) => p["path"].as_str() == Some(want.as_str()),
                    None => {
                        p["path"].as_str().and_then(paths::abs_normcase).as_deref()
                            == Some(want.as_str())
                    }
                }
        })?;
        Some(json!({"match": proj, "score": 1.0, "confidence": "certain", "candidates": [proj]}))
    }

    /// Control._session_for: the best dispatchable session in `path` on this
    /// machine - an idle one if there is one, since a busy one would queue it
    /// behind its own work.
    fn session_for(&self, path: &str) -> Option<Row> {
        self.session_for_on(path, None)
    }

    /// The same on `host` (None: here). A remote path is the host's POSIX
    /// path, compared as written less a trailing slash: normcase/abspath
    /// here would make it a Windows path on the current drive.
    fn session_for_on(&self, path: &str, host: Option<&str>) -> Option<Row> {
        let want = match host {
            Some(_) => path.trim_end_matches('/').to_string(),
            None => paths::abs_normcase(path)?,
        };
        let same = |cwd: &str| match host {
            Some(_) => cwd.trim_end_matches('/') == want,
            None => paths::abs_normcase(cwd).as_deref() == Some(want.as_str()),
        };
        let mut best: Option<Row> = None;
        for row in self.sessions(2.0).iter() {
            let Some(cwd) = row
                .get("cwd")
                .and_then(Value::as_str)
                .filter(|c| !c.is_empty())
            else {
                continue;
            };
            if !truthy(row.get("dispatchable")) {
                continue;
            }
            let row_host = row.get("host").filter(|h| truthy(Some(h))).map(crate::pyish::py_str);
            if row_host.as_deref() != host || truthy(row.get("remote")) != host.is_some() {
                continue;
            }
            if !same(cwd) {
                continue;
            }
            let idle = |r: &Row| r.get("status").and_then(Value::as_str) == Some("idle");
            if best.is_none() || (idle(row) && !idle(best.as_ref().unwrap())) {
                best = Some(row.clone());
            }
        }
        best
    }

    /// Control.transcribe: browser-recorded audio to text in the dictation
    /// child, where the model stays loaded.
    pub(super) fn transcribe(&self, audio: &[u8]) -> Value {
        let Some(v) = &self.voice else {
            return json!({"ok": false, "error": "dictation is not available"});
        };
        if let Some(why) = v.missing() {
            return json!({"ok": false, "error": why});
        }
        match v.transcribe_bytes(audio, None) {
            Err(e) => json!({"ok": false, "error": format!("VoiceError: {e}")}),
            Ok(text) => {
                let mut out = v.where_().and_then(|w| w.as_object().cloned()).unwrap_or_default();
                out.insert("ok".into(), json!(true));
                out.insert("text".into(), json!(text));
                Value::Object(out)
            }
        }
    }

    /// Control.warm_voice: the mic was pressed - build the model while the
    /// person speaks, and say where the last load landed.
    pub(super) fn warm_voice(&self) -> Value {
        let Some(v) = &self.voice else {
            return json!({"ok": false, "error": "dictation is not available"});
        };
        if let Some(why) = v.missing() {
            return json!({"ok": false, "error": why});
        }
        v.warm();
        let mut out = v.where_().and_then(|w| w.as_object().cloned()).unwrap_or_default();
        out.insert("ok".into(), json!(true));
        out.insert("running".into(), json!(v.running()));
        // And how long the window may record: it stops itself there.
        out.insert("max_seconds".into(), v.settings.get("max_seconds").cloned().unwrap_or(Value::Null));
        Value::Object(out)
    }

    /// Control.focus_row: raise the window this session is in. One
    /// WindowsTerminal.exe hosts every session, so the process tree finds
    /// the terminal and the session's title picks its window. Three routes,
    /// best first, and the answer says which was used.
    fn focus_row(&self, store: &crate::store::Store, row: &Row) -> Option<Value> {
        let sid = row.get("sessionId").and_then(Value::as_str).unwrap_or("").to_string();
        let pid_v = row.get("pid").cloned().unwrap_or(Value::Null);
        let pid = crate::pyish::py_number(row.get("pid")).map(|f| f as u32).unwrap_or(0);
        let info = crate::sessions::info_json(&sid);
        let want = [info.get("custom_title"), info.get("summary")]
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .find(|t| !t.is_empty())
            .unwrap_or("")
            .to_string();
        let host = crate::winfocus::terminal_for(pid);
        let windows = host.map(|h| crate::winfocus::titled_windows(Some(h))).unwrap_or_default();
        let hwnd = if want.is_empty() { None } else { crate::winfocus::match_title(&want, &windows) };
        if let Some(hwnd) = hwnd.filter(|h| crate::winfocus::focus_hwnd(*h)) {
            let meta = json!({"window_hwnd": hwnd, "window_title": want});
            store.register(&sid, None, meta.as_object().unwrap());
            return Some(json!({"ok": true, "action": "focus", "session": sid, "pid": pid_v,
                               "how": "title", "title": want}));
        }
        // Its tab is not the one in front, so no title matches; a tab stays
        // in the window it opened in, so the window it was last seen in is
        // where it still is, just behind another tab.
        let remembered = store
            .session(&sid)
            .and_then(|r| r.get("window_hwnd").and_then(Value::as_i64))
            .filter(|h| *h != 0);
        if let Some(h) = remembered {
            if host.is_some() && crate::winfocus::owner_pid(h as isize) == host && crate::winfocus::focus_hwnd(h as isize) {
                return Some(json!({"ok": true, "action": "focus", "session": sid, "pid": pid_v,
                                   "how": "remembered", "title": want,
                                   "note": format!("its tab is not in front - look for {}",
                                                   crate::pyish::py_repr(&json!(want)))}));
            }
        }
        if crate::winfocus::focus_pid(pid) {
            return Some(json!({"ok": true, "action": "focus", "session": sid, "pid": pid_v,
                               "how": "terminal", "title": want,
                               "note": "raised its terminal; could not tell its window apart"}));
        }
        None
    }

    /// Control.focus: put a project's session in front, or open one when
    /// none is running, so a button press always does something.
    pub(super) fn focus(&self, store: &crate::store::Store, project: Option<&Value>, session_id: Option<&Value>) -> Value {
        let rows = self.sessions(2.0);
        let mut row: Option<Row> = None;
        let mut path: Option<String> = None;
        let gone = |name: &Value, host: &Value| {
            json!({"ok": false, "error": format!("{} is on {} - there is no window here to raise",
                crate::pyish::py_str(name), crate::pyish::py_str(host))})
        };
        if truthy(session_id) {
            let sid = session_id.unwrap();
            row = sid.as_str().and_then(|k| self.row(k)).or_else(|| rows.iter().find(|r| r.get("sessionId") == Some(sid)).cloned());
            if let Some(r) = &row {
                if truthy(r.get("remote")) {
                    // Its pid is a process on another machine.
                    let name = crate::pyish::or(r.get("name"), Some(sid)).unwrap().clone();
                    return gone(&name, r.get("host").unwrap_or(&Value::Null));
                }
            }
            path = row.as_ref().and_then(|r| r.get("cwd").and_then(Value::as_str).map(str::to_string));
        }
        if row.is_none() {
            if !truthy(project) {
                return json!({"ok": false, "error": "no project or session named"});
            }
            let project = project.unwrap();
            let res = crate::projects::resolve(&crate::pyish::py_str(project), &self.catalogue());
            if res["confidence"] == "none" {
                return json!({"ok": false, "error": format!("no project matched {}", crate::pyish::py_repr(project))});
            }
            if truthy(res["match"].get("host")) {
                return gone(&res["match"]["name"], &res["match"]["host"]);
            }
            let p = res["match"]["path"].as_str().unwrap_or("").to_string();
            let want = paths::abs_normcase(&p);
            let mut live: Vec<Row> = rows
                .iter()
                .filter(|r| {
                    let cwd = r.get("cwd").and_then(Value::as_str).filter(|c| !c.is_empty());
                    cwd.is_some_and(|c| paths::abs_normcase(c) == want) && truthy(r.get("pid"))
                })
                .cloned()
                .collect();
            // Whatever is asking for a human wins; otherwise the busy one.
            live.sort_by_key(|r| {
                (!truthy(r.get("attention")), r.get("status").and_then(Value::as_str) != Some("busy"))
            });
            row = live.into_iter().next();
            path = Some(p);
        }
        if let Some(r) = row.as_ref().filter(|r| truthy(r.get("pid"))) {
            if let Some(got) = self.focus_row(store, r) {
                return got;
            }
            // Running, so opening a window would start a second session on
            // the same project - worse than saying it could not be raised.
            return json!({"ok": false, "error": "could not raise its window",
                          "session": r.get("sessionId").cloned().unwrap_or(Value::Null),
                          "pid": r.get("pid").cloned().unwrap_or(Value::Null)});
        }
        let Some(path) = path.filter(|p| !p.is_empty()) else {
            return json!({"ok": false, "error": "nothing to focus and nowhere to open"});
        };
        match crate::deeplink::launch(&path, "") {
            Err(e) => json!({"ok": false, "error": e}),
            Ok(url) => json!({"ok": true, "action": "launch", "url": url}),
        }
    }

    /// What Claude Code says of its commands for session `sid`: the
    /// catalog's terminal-free ones, and the built-ins its mod listed.
    pub(super) fn known_for(&self, sid: &str) -> crate::slash::Known {
        let text = self
            .catalog
            .get()
            .map(|c| crate::claude_catalog::text_commands(&c))
            .unwrap_or_default();
        let builtin = self
            .modlink
            .as_ref()
            .and_then(|l| l.commands(sid))
            .and_then(|c| c.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter(|c| c["source"] == "builtin")
            .filter_map(|c| c["name"].as_str().map(str::to_string))
            .collect();
        crate::slash::Known { text, builtin }
    }

    /// The live mod of a session, when it runs ops (a remote session's
    /// beats through its host's tunnel, 2026-12-09).
    pub(super) fn ops_mod(&self, row: &Row) -> Option<&crate::modlink::ModLink> {
        let link = self.modlink.as_ref()?;
        let st = link.state(&mod_key(row), Self::now())?;
        crate::modlink::can_ops(st.get("mod_version")).then_some(link)
    }

    /// Control.run_command: slash command `text` in the row's session -
    /// through its mod where it has one that can (the output comes back;
    /// with `wait`, a few seconds are given for it), else typed at its
    /// prompt. A command the window does itself, or one only the terminal
    /// can, is refused with what it is (`how`, `what`) so the window can.
    fn run_command(&self, store: &crate::store::Store, row: &Row, text: &str, wait: bool) -> Value {
        let sid_s = row.get("sessionId").and_then(Value::as_str).unwrap_or("").to_string();
        let known = self.known_for(&sid_s);
        if let Some(why) = crate::slash::refusal_in(text, Some(&known)) {
            let mut out = json!({"ok": false, "error": why});
            if let Some((name, how)) = crate::slash::how_of(text, Some(&known)) {
                if how != crate::slash::How::Run && !text.contains(['\n', '\r']) {
                    out["how"] = json!(how.kind());
                    out["what"] = json!(how.what());
                    out["name"] = json!(name);
                    out["show_window"] = json!(matches!(how, crate::slash::How::Terminal(..)));
                }
            }
            return out;
        }
        if let Some(link) = self.ops_mod(row) {
            let (name, rest) = crate::slash::parse(text).unwrap_or_default();
            let t = crate::pyish::strip(text);
            let id = link.request_op(&mod_key(row), "command", json!({"command": name, "args": rest}), Self::now());
            store.add_event_json(json!({"kind": "command", "session_id": sid_s,
                "cwd": row.get("cwd").cloned().unwrap_or(Value::Null),
                "summary": crate::pyish::take(t, 280)}));
            self.invalidate();
            let mut out = json!({"ok": true, "action": "command", "via": "mod", "command": t,
                                 "session": sid_s, "op": id,
                                 "session_name": row.get("name").cloned().unwrap_or(Value::Null)});
            // A prompt-type command answers with a turn, not text: say so
            // rather than leave the window waiting for output.
            let turn = crate::slash::starts_turn(&name);
            if turn {
                out["turn"] = json!(true);
            }
            if wait {
                match link.wait_result(&id, std::time::Duration::from_secs(4)) {
                    Some(r) if r["ok"] == json!(false) => {
                        return json!({"ok": false, "error": format!("{t}: {}",
                            crate::pyish::py_str(r.get("error").unwrap_or(&json!("it failed"))))});
                    }
                    Some(r) => {
                        if let Some(o) = r["data"]["text"].as_str().filter(|o| !o.is_empty()) {
                            out["output"] = json!(crate::pyish::take(o, 20_000));
                        }
                    }
                    None if !turn => out["pending"] = json!(true),
                    None => {}
                }
            }
            return out;
        }
        // Status moves under us: decide on a fresh look.
        self.invalidate();
        let row = self.fresh_row(row);
        if let Some(why) = crate::slash::blocked(&row, &self.pending.waiting()) {
            return json!({"ok": false, "error": why});
        }
        if !self.type_into(&row, text) {
            return json!({"ok": false, "error": "could not type into its terminal"});
        }
        let sid = row.get("sessionId").cloned().unwrap_or(Value::Null);
        let t = crate::pyish::strip(text);
        let e = json!({"kind": "command", "session_id": sid,
                       "cwd": row.get("cwd").cloned().unwrap_or(Value::Null),
                       "summary": crate::pyish::take(t, 280)});
        store.add_event_json(e);
        self.invalidate();
        json!({"ok": true, "action": "command", "command": t, "session": sid,
               "session_name": row.get("name").cloned().unwrap_or(Value::Null)})
    }

    /// The row again, from a fresh look; the old one if it has gone.
    fn fresh_row(&self, row: &Row) -> Row {
        let id = row
            .get("key")
            .and_then(Value::as_str)
            .filter(|k| !k.is_empty())
            .or_else(|| row.get("sessionId").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();
        self.row(&id).unwrap_or_else(|| row.clone())
    }

    /// Control._type_into: one line and Enter at the row's prompt.
    fn type_into(&self, row: &Row, text: &str) -> bool {
        crate::slash::type_command(row.get("pid").unwrap_or(&Value::Null), text)
    }

    /// Control.send_typed: Send As Typed - the text typed at the session's
    /// prompt as one line, with the authority of the person at the
    /// terminal. Off until Settings turns it on; only from the window.
    pub(super) fn send_typed(
        &self,
        store: &crate::store::Store,
        session_id: Option<&Value>,
        text: Option<&Value>,
    ) -> Value {
        if !truthy(Some(&settings::value(&self.config(), "chat.send_as_typed"))) {
            return json!({"ok": false, "error": "Send As Typed is off - turn it on in Settings, under Chat"});
        }
        let id = session_id
            .filter(|v| truthy(Some(v)))
            .map(crate::pyish::py_str);
        let Some(row) = id.and_then(|i| self.row(&i)) else {
            return json!({"ok": false, "error": "no such session"});
        };
        let raw = text.and_then(Value::as_str).unwrap_or("");
        let (clean, changed) = crate::slash::clean_typed(raw);
        if let Some(why) = crate::slash::typed_refusal(&clean) {
            return json!({"ok": false, "error": why});
        }
        if crate::slash::is_command(&clean) {
            let mut got = self.run_command(store, &row, &clean, true);
            got["cleaned"] = json!(changed);
            return got;
        }
        let sid = row
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let name = row.get("name").cloned().unwrap_or(Value::Null);
        let mod_live = self
            .modlink
            .as_ref()
            .is_some_and(|l| l.live(&mod_key(&row), Self::now()));
        if mod_live {
            self.deliver(store, &row, &clean, true);
            return json!({"ok": true, "action": "typed", "via": "mod", "cleaned": changed,
                          "session": sid, "session_name": name});
        }
        self.invalidate();
        let row = self.fresh_row(&row);
        if let Some(why) = crate::slash::blocked(&row, &self.pending.waiting()) {
            return json!({"ok": false, "error": why});
        }
        if !self.type_into(&row, &clean) {
            return json!({"ok": false, "error": "could not type into its terminal"});
        }
        let e = json!({"kind": "typed", "session_id": sid,
                       "cwd": row.get("cwd").cloned().unwrap_or(Value::Null),
                       "summary": crate::pyish::take(&clean, 280)});
        store.add_event_json(e);
        self.invalidate();
        json!({"ok": true, "action": "typed", "cleaned": changed, "session": sid, "session_name": name})
    }

    /// Stop: end the session's running turn, as Esc at its terminal does.
    /// Through its mod when it has one that can (a clean `$.turn.abort`);
    /// otherwise Esc is pressed in its console, never twice within a few
    /// seconds (Esc Esc there opens the rewind menu). Only while it works:
    /// at an idle prompt Esc has nothing to stop. Local sessions only.
    /// `expected`: only this turn (an `expected_turn`, a request's own turn);
    /// then only through a mod, which can check it - the console cannot.
    pub(super) fn stop_turn(&self, store: &crate::store::Store, session_id: Option<&Value>, expected: Option<&str>) -> Value {
        let id = session_id.filter(|v| truthy(Some(v))).map(crate::pyish::py_str);
        let Some(row) = id.and_then(|i| self.row(&i)) else {
            return json!({"ok": false, "error": "no such session"});
        };
        let remote = truthy(row.get("remote"));
        let sid = row.get("sessionId").and_then(Value::as_str).unwrap_or("").to_string();
        let mk = mod_key(&row);
        let now = Self::now();
        let link = self.modlink.as_ref();
        let state = link.and_then(|l| l.state(&mk, now));
        // A remote session stops only through its mod: there is no console
        // of it here (its pid is the host's).
        if remote && !state.as_ref().is_some_and(|s| crate::modlink::can_stop(s.get("mod_version"))) {
            return json!({"ok": false, "error": format!("{} has no live Imperatorium mod to stop it with (restart it after the host's setup)",
                crate::pyish::py_str(row.get("host").unwrap_or(&Value::Null)))});
        }
        let working = matches!(row.get("status").and_then(Value::as_str), Some("busy") | Some("shell"))
            || row.get("state").and_then(Value::as_str) == Some("working")
            || state.as_ref().is_some_and(|s| truthy(s.get("busy")));
        if !working {
            return json!({"ok": false, "error": "it is not working on anything"});
        }
        if let Some(task) = background_only(&row, state.as_ref()) {
            return json!({"ok": false, "background": true, "task": task, "error": BACKGROUND_ONLY});
        }
        let event = |via: &str| json!({"kind": "stop", "session_id": sid,
            "cwd": row.get("cwd").cloned().unwrap_or(Value::Null), "summary": format!("asked to stop (via {via})")});
        if let (Some(l), Some(s)) = (link, state.as_ref()) {
            // A guarded stop only to a mod that checks the turn (0.6.1): an
            // older one would abort whatever runs.
            if expected.is_some() && !crate::modlink::can_stop_turn(s.get("mod_version")) {
                return json!({"ok": false, "error": "its mod is older than 0.6.1 and cannot tell which turn a stop is for; restart the session to load the new one"});
            }
            if crate::modlink::can_stop(s.get("mod_version")) {
                let stop = l.request_stop_turn(&mk, now, expected);
                // A request its turn waited on now answers to its inbox - for
                // a guarded stop once its mod says it aborted that turn.
                if expected.is_none() {
                    self.requests_detach_session(row.get("key").and_then(Value::as_str).unwrap_or(&sid), &sid);
                }
                store.add_event_json(event("mod"));
                return json!({"ok": true, "via": "mod", "stop_id": stop});
            }
        }
        if expected.is_some() {
            return json!({"ok": false, "error": "only its mod can tell which turn is running, and it has none live: nothing was stopped"});
        }
        let Some(pid) = row.get("pid").and_then(Value::as_u64) else {
            return json!({"ok": false, "error": "it has no terminal here to press Esc in"});
        };
        match crate::closing::press_escape(pid as u32) {
            Ok(()) => {
                self.requests_detach_session(row.get("key").and_then(Value::as_str).unwrap_or(&sid), &sid);
                store.add_event_json(event("console"));
                self.invalidate();
                json!({"ok": true, "via": "console"})
            }
            Err(e) => json!({"ok": false, "error": e}),
        }
    }

    /// What came of the session's last stop through its mod, once it says.
    pub(super) fn stop_result(&self, session_id: &str) -> Value {
        match self.modlink.as_ref().and_then(|l| l.stop_result(session_id)) {
            Some(r) => json!({"ok": true, "result": r}),
            None => json!({"ok": true, "result": null}),
        }
    }

    /// Control.dismiss_session: take a session with no process off the list.
    /// `force` (the tile's "Remove anyway" after a close failed, or for a
    /// host that stopped answering, 2026-12-08) takes it off even with a
    /// process: hidden while that process runs, nothing ended.
    pub(super) fn dismiss_session(&self, store: &crate::store::Store, session_id: Option<&Value>, force: bool) -> Value {
        let id = session_id
            .filter(|v| truthy(Some(v)))
            .map(crate::pyish::py_str)
            .unwrap_or_default();
        let Some(row) = (if id.is_empty() { None } else { self.row(&id) }) else {
            return json!({"ok": false, "error": "no such session"});
        };
        let remote = truthy(row.get("remote"));
        if force && (truthy(row.get("pid")) || remote) {
            let key = row.get("key").and_then(Value::as_str).unwrap_or("");
            if key.is_empty() {
                return json!({"ok": false, "error": "no such session"});
            }
            // Its store records stay: a process still running reports in
            // under them, and SessionEnd forgets them as usual.
            store.dismiss_running(key, row.get("pid"));
            let e = json!({"kind": "dismiss", "cwd": row.get("cwd").cloned().unwrap_or(Value::Null),
                           "session_id": row.get("sessionId").cloned().unwrap_or(Value::Null),
                           "name": row.get("name").cloned().unwrap_or(Value::Null), "summary": "removed anyway"});
            store.add_event_json(e);
            self.invalidate();
            return json!({"ok": true, "how": "removed", "pid": row.get("pid").cloned().unwrap_or(Value::Null)});
        }
        // A host's session leaves the list only once nothing of it runs
        // there: stopped, done or failed, with no process (2026-11-24: a
        // stopped job on a host could not be taken off the list at all).
        if remote
            && (truthy(row.get("pid"))
                || !matches!(row.get("state").and_then(Value::as_str), Some("stopped" | "done" | "failed")))
        {
            return json!({"ok": false, "error": format!("that session is still running on {} - stop it there first",
                crate::pyish::py_str(row.get("host").unwrap_or(&Value::Null)))});
        }
        if truthy(row.get("pid")) {
            return json!({"ok": false, "error": "that session is still running - close it instead"});
        }
        let sid = row
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        // A background session between processes (its supervisor restarting
        // it) would come back: stop it first. One already stopped or done
        // needs nothing, and a failed stop does not keep it on the list.
        if let Some(id) = bg_id(&row).filter(|_| {
            !remote && !matches!(row.get("state").and_then(Value::as_str), Some("stopped" | "done"))
        }) {
            let _ = run_claude_stop(&id);
        }
        self.forget_row(store, &row);
        let e = json!({"kind": "dismiss", "cwd": row.get("cwd").cloned().unwrap_or(Value::Null),
                       "session_id": sid, "name": row.get("name").cloned().unwrap_or(Value::Null)});
        store.add_event_json(e);
        self.invalidate();
        json!({"ok": true, "how": "dismissed"})
    }

    /// GET /api/claude/catalog: Claude Code's models, effort levels, output
    /// styles, agents and terminal-free commands (claude_catalog).
    pub(super) fn api_catalog(&self) -> Value {
        self.catalog.ensure(None, Self::now());
        json!({"ok": true, "catalog": self.catalog.get(), "probing": self.catalog.probing(),
               "providers": self.provider_catalog()})
    }

    /// GET /api/slash/commands?session=: every slash command the window
    /// knows of for the session, each with what becomes of it typed bare
    /// (slash::classify) - for the prompt box's list.
    pub(super) fn api_slash_commands(&self, session: &str) -> Value {
        let row = (!session.is_empty()).then(|| self.row(session)).flatten();
        let sid = row
            .as_ref()
            .and_then(|r| r.get("sessionId").and_then(Value::as_str))
            .unwrap_or(session)
            .to_string();
        let known = self.known_for(&sid);
        let mut seen: indexmap::IndexMap<String, Value> = indexmap::IndexMap::new();
        let mut add = |name: &str, description: &Value, hint: &Value, source: &str| {
            let e = seen.entry(name.to_string()).or_insert_with(|| {
                json!({"name": name, "description": "", "argumentHint": "", "source": source})
            });
            if e["description"] == "" && description.is_string() {
                e["description"] = description.clone();
            }
            if e["argumentHint"] == "" && hint.is_string() {
                e["argumentHint"] = hint.clone();
            }
        };
        let from_mod = self
            .modlink
            .as_ref()
            .and_then(|l| l.commands(&sid))
            .and_then(|c| c.as_array().cloned())
            .unwrap_or_default();
        for c in &from_mod {
            if let Some(n) = c["name"].as_str() {
                add(n, &c["description"], &c["argumentHint"], c["source"].as_str().unwrap_or("builtin"));
            }
        }
        if let Some(cat) = self.catalog.get() {
            for c in cat["commands"].as_array().into_iter().flatten() {
                if let Some(n) = c["name"].as_str() {
                    add(n, &c["description"], &c["argumentHint"], "builtin");
                }
            }
        }
        for n in crate::slash::ruled() {
            add(n, &Value::Null, &Value::Null, "builtin");
        }
        let commands: Vec<Value> = seen
            .into_values()
            .map(|mut e| {
                let name = e["name"].as_str().unwrap_or("").to_string();
                let how = crate::slash::classify(&name, "", Some(&known));
                e["how"] = json!(how.kind());
                e["what"] = json!(how.what());
                e["aliases"] = json!(crate::slash::aliases_of(&name));
                e["turn"] = json!(how == crate::slash::How::Run && crate::slash::starts_turn(&name));
                e
            })
            .collect();
        json!({"ok": true, "commands": commands, "from_mod": !from_mod.is_empty(),
               "catalog": self.catalog.get().is_some()})
    }

    /// POST /api/session/op (the window only): read the session's context,
    /// status, usage, settings or /config rows through its mod, or change
    /// one /config row; waits a few seconds for the answer.
    pub(super) fn session_op(&self, p: &Map<String, Value>) -> Value {
        const OPS: &[&str] = &["context", "status", "usage", "config", "config_set", "settings", "task_stop"];
        let op = p.get("op").and_then(Value::as_str).unwrap_or("");
        if !OPS.contains(&op) {
            return json!({"ok": false, "error": format!("unknown op: {op}")});
        }
        let id = p.get("session_id").filter(|v| truthy(Some(v))).map(crate::pyish::py_str);
        let Some(row) = id.and_then(|i| self.row(&i)) else {
            return json!({"ok": false, "error": "no such session"});
        };
        let Some(link) = self.ops_mod(&row) else {
            return json!({"ok": false, "no_mod": true, "error":
                "this needs the Imperatorium mod 0.4 or later in the session (a local one) - use Show Window and run it there"});
        };
        let args = p.get("args").filter(|a| a.is_object()).cloned().unwrap_or(json!({}));
        if op == "config_set" && !args["key"].is_string() {
            return json!({"ok": false, "error": "config_set needs a key"});
        }
        let sid = row.get("sessionId").and_then(Value::as_str).unwrap_or("").to_string();
        let opid = link.request_op(&mod_key(&row), op, args.clone(), Self::now());
        if op == "config_set" {
            let store = &self.store;
            store.add_event_json(json!({"kind": "config", "session_id": sid,
                "cwd": row.get("cwd").cloned().unwrap_or(Value::Null),
                "summary": crate::pyish::take(&format!("{} = {}", crate::pyish::py_str(&args["key"]), args["value"]), 280)}));
        }
        match link.wait_result(&opid, std::time::Duration::from_secs(8)) {
            Some(r) => r,
            None => json!({"ok": false, "error": "the session's mod did not answer in time - is the session busy starting up?"}),
        }
    }
}

/// dispatcher.NOT_RUNNING.
pub(super) const NOT_RUNNING: &str = "that session is not running here, so there is nothing to close";

/// The short id `claude stop` takes, for a `claude --bg` session's row.
/// Whether what a session waits on you for holds its queued prompts. A
/// finished turn does not: the prompt was queued to run once the turn
/// ended, and it has (2026-11-24: a confirmed Fleet prompt sat behind a
/// "complete" session for good). A failed turn, a permission request or a
/// question still holds them.
pub(super) fn holds_queue(row: &Row) -> bool {
    if !truthy(row.get("attention")) {
        return false;
    }
    let kind = row.get("attention_kind").and_then(Value::as_str);
    let note = row.get("last_notification").and_then(Value::as_str);
    !(kind == Some("complete") || (kind == Some("notification") && note == Some("idle_prompt")))
}

pub(super) fn bg_id(row: &Row) -> Option<String> {
    if row.get("kind").and_then(Value::as_str) != Some("background") {
        return None;
    }
    row.get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .map(str::to_string)
}

/// `claude stop <id>`: {ok, how: "stopped"} or {ok: false, error}.
fn run_claude_stop(id: &str) -> Value {
    let mut c = std::process::Command::new("claude");
    c.args(["stop", id])
        .env_clear()
        .envs(crate::launch::launch_env());
    crate::proc::no_window(&mut c);
    match crate::proc::run_timeout(&mut c, std::time::Duration::from_secs(30)) {
        Ok(o) if o.status.success() => json!({"ok": true, "how": "stopped"}),
        Ok(o) => {
            let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            let said = crate::pyish::take(crate::pyish::strip(&said), 300);
            json!({"ok": false, "error": if said.is_empty() { format!("claude stop {id} failed") } else { said }})
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({"ok": false, "error": "claude is not on PATH"}),
        Err(e) => json!({"ok": false, "error": format!("claude stop {id}: {e}")}),
    }
}

pub(super) use crate::paths::uuid4;

/// What Stop says to a session whose turn is over while a background shell
/// it started still runs: Esc would end nothing.
pub(super) const BACKGROUND_ONLY: &str =
    "its turn is over - what is still running is a background shell it started. End that from its task view: Stop on the task, or end its process.";

/// Pure: the task to show when Stop finds no turn to end, only a background
/// shell: Claude Code says `shell` and the session's mod says no turn is
/// running (Stop said "it had already finished" to one stuck on a dead
/// shell, 2026-11-24, imperatorium-c9). The running shell's task id when it
/// is known, else the process list. None while a turn may be running,
/// including when there is no mod to ask.
pub(super) fn background_only(row: &Row, mod_state: Option<&Map<String, Value>>) -> Option<Value> {
    if row.get("status").and_then(Value::as_str) != Some("shell")
        || row.get("state").and_then(Value::as_str) == Some("working")
    {
        return None;
    }
    if truthy(mod_state?.get("busy")) {
        return None;
    }
    let shell = row
        .get("stop_background_tasks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|t| t.get("type").and_then(Value::as_str) == Some("shell") && registry::awaited_at_stop(t))
        .and_then(|t| t.get("id").cloned())
        .filter(|id| truthy(Some(id)));
    Some(shell.unwrap_or_else(|| json!("processes")))
}

/// Who a row's mod beats as: its key - the session id here, `host/sid` for
/// a session on a remote host, whose beats come through that host's tunnel
/// under that name only (hook.rs tunnel_mod_call).
pub(super) fn mod_key(row: &Row) -> String {
    row.get("key").and_then(Value::as_str).filter(|k| !k.is_empty())
        .or_else(|| row.get("sessionId").and_then(Value::as_str))
        .unwrap_or("").to_string()
}

#[cfg(test)]
mod background_only_tests {
    use super::*;

    fn row(v: Value) -> Row {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn a_finished_turn_lets_queued_prompts_through() {
        assert!(!holds_queue(&row(json!({"attention": false}))));
        assert!(!holds_queue(&row(json!({"attention": true, "attention_kind": "complete"}))));
        assert!(!holds_queue(&row(json!({"attention": true, "attention_kind": "notification",
                                          "last_notification": "idle_prompt"}))));
        assert!(holds_queue(&row(json!({"attention": true, "attention_kind": "failure"}))));
        assert!(holds_queue(&row(json!({"attention": true, "attention_kind": "notification",
                                         "last_notification": "permission_prompt"}))));
        assert!(holds_queue(&row(json!({"attention": true, "attention_kind": "notification",
                                         "last_notification": "elicitation_dialog"}))));
    }

    #[test]
    fn a_dead_background_shell_is_not_a_turn_to_stop() {
        // imperatorium-c9 as the dispatcher saw it: turn over, one shell left.
        let c9 = row(json!({"status": "shell", "stop_background_tasks": [
            {"id": "bdone", "type": "shell", "status": "completed"},
            {"id": "bh85eoxtg", "type": "shell", "status": "running"}]}));
        let idle = row(json!({"busy": false}));
        assert_eq!(background_only(&c9, Some(&idle)), Some(json!("bh85eoxtg")));
        // No task id known: the process list, where the shell can be ended.
        let bare = row(json!({"status": "shell"}));
        assert_eq!(background_only(&bare, Some(&idle)), Some(json!("processes")));
    }

    #[test]
    fn a_running_turn_is_still_stopped() {
        let shell = row(json!({"status": "shell"}));
        assert_eq!(background_only(&shell, Some(&row(json!({"busy": true})))), None);
        // No mod to say whether a turn runs: Esc as before.
        assert_eq!(background_only(&shell, None), None);
        assert_eq!(background_only(&row(json!({"status": "busy"})), Some(&row(json!({"busy": false})))), None);
        let bg = row(json!({"status": "shell", "state": "working"}));
        assert_eq!(background_only(&bg, Some(&row(json!({"busy": false})))), None);
    }
}

