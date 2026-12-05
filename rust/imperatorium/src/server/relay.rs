//! Relays in the dispatcher (crate::relay): one thread per Relay runs its
//! Helpers in turn - implement, check, review, fix - and keeps the record in
//! `<state>/relays/<id>/relay.json`. Its Helpers are quiet: the Relay takes
//! their answers, and only its own outcome is queued into the session that
//! started it.

use super::*;
use crate::helpers::{self as hp, Candidate, Resolved};
use crate::relay as rl;

/// How long one wait on a Helper lasts before the Relay looks at its own
/// stop flag again.
const WAIT_SLICE: f64 = 20.0;
/// A check (the project's tests) is given this long.
const CHECK_LIMIT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

fn s<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str).filter(|v| !v.is_empty())
}

impl Shared {
    fn relays_dir(&self) -> PathBuf {
        self.state_dir().join("relays")
    }

    /// The Relays, read from disk the first time: one that was running when
    /// the dispatcher stopped is failed, since its thread is gone.
    fn relay_book(&self) -> std::sync::MutexGuard<'_, indexmap::IndexMap<String, Map<String, Value>>> {
        let mut book = self.helpers.relays.lk();
        if book.is_empty() && !self.helpers.relays_loaded.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let mut found: Vec<Map<String, Value>> = std::fs::read_dir(self.relays_dir()).into_iter().flatten().flatten()
                .filter_map(|e| std::fs::read_to_string(e.path().join("relay.json")).ok())
                .filter_map(|t| serde_json::from_str::<Value>(&t).ok().and_then(|v| v.as_object().cloned()))
                .filter(|m| s(m, "id").is_some_and(rl::valid_id))
                .collect();
            found.sort_by(|a, b| {
                let at = |m: &Map<String, Value>| m.get("started_at").and_then(Value::as_f64).unwrap_or(0.0);
                at(a).total_cmp(&at(b))
            });
            for mut m in found.into_iter().rev().take(100).rev() {
                if !rl::is_final(s(&m, "state").unwrap_or("")) {
                    m.insert("state".into(), json!("failed"));
                    m.insert("error".into(), json!("the dispatcher restarted while it ran"));
                    self.save_relay(&m);
                }
                let id = s(&m, "id").unwrap_or_default().to_string();
                book.insert(id, m);
            }
        }
        book
    }

    fn save_relay(&self, r: &Map<String, Value>) {
        let Some(id) = s(r, "id").filter(|i| rl::valid_id(i)) else { return };
        let dir = self.relays_dir().join(id);
        if std::fs::create_dir_all(&dir).is_ok() {
            if let Ok(t) = serde_json::to_string_pretty(&Value::Object(r.clone())) {
                let _ = crate::paths::write_atomic(&dir.join("relay.json"), t.as_bytes());
            }
        }
    }

    fn relay_update(&self, id: &str, change: Value) -> Option<Map<String, Value>> {
        let rec = {
            let mut book = self.relay_book();
            let r = book.get_mut(id)?;
            for (k, v) in change.as_object().into_iter().flatten() {
                r.insert(k.clone(), v.clone());
            }
            r.clone()
        };
        self.save_relay(&rec);
        self.invalidate();
        Some(rec)
    }

    /// A model named in words, for one end of a Relay.
    fn relay_model(&self, asked: &str, provider: Option<&str>) -> Result<Candidate, String> {
        let all = self.helper_candidates();
        match hp::resolve(asked, provider, &all) {
            Resolved::One(c) => Ok(c),
            Resolved::Many(m) => Err(hp::ambiguity(asked, &m)),
            Resolved::None => Err(format!("no model called {asked:?}")),
        }
    }

    /// POST /api/relay/plan {text}: what a sentence would start, the models
    /// found - or why not; nothing is started. `relay: null` for a sentence
    /// that asks for no Relay.
    pub(super) fn relay_plan(&self, p: &Map<String, Value>) -> Value {
        let text = p.get("text").and_then(Value::as_str).unwrap_or("");
        let Some(a) = rl::parse(text) else {
            return json!({"ok": true, "relay": null});
        };
        let mut plan = rl::plan_json(&a);
        let mut errors = Vec::new();
        for (k, asked) in [("implement", a.implement.clone()), ("review", Some(a.review.clone()))] {
            match asked.map(|m| self.relay_model(&m, None)) {
                Some(Ok(c)) => plan[k] = json!({"asked": plan[k], "model": c.model, "label": c.label,
                                                "provider": c.provider.clone().unwrap_or_else(|| "claude".into())}),
                Some(Err(e)) => errors.push(e),
                None => {}
            }
        }
        json!({"ok": errors.is_empty(), "relay": plan, "error": (!errors.is_empty()).then(|| errors.join("; "))})
    }

    /// POST /api/relay {task, review, implement?, rounds?, check?, cwd?,
    /// parent?, parent_pid(s)?, depth?}: starts one and answers with its id.
    pub(super) fn relay_start(&self, store: &crate::store::Store, p: &Map<String, Value>) -> Value {
        let fail = |e: String| json!({"ok": false, "error": e});
        if !self.helpers_enabled() {
            return fail("Helpers are turned off (Settings > Helpers), and a Relay runs on them".into());
        }
        let text = |k: &str| p.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
        let Some(task) = text("task") else { return fail("say what the Relay should do (task)".into()) };
        let Some(review_asked) = text("review") else { return fail("name the model that reviews (review)".into()) };
        let parent = self.helper_parent(p);
        let parent_model = parent.as_ref().and_then(|r| r.get("model").and_then(Value::as_str)).map(str::to_string);
        let Some(impl_asked) = text("implement").or(parent_model) else {
            return fail("name the model that implements (implement)".into());
        };
        let implement = match self.relay_model(&impl_asked, text("implement_provider").as_deref()) {
            Ok(c) => c,
            Err(e) => return fail(format!("implement: {e}")),
        };
        let review = match self.relay_model(&review_asked, text("review_provider").as_deref()) {
            Ok(c) => c,
            Err(e) => return fail(format!("review: {e}")),
        };
        if implement.model == review.model && implement.provider == review.provider {
            return fail("the reviewer must be another model than the implementer".into());
        }
        let rounds = rl::rounds_of(p.get("rounds").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))));
        let id = rl::new_id();
        let mut rec = Map::new();
        for (k, v) in [
            ("id", json!(id)), ("state", json!("running")), ("task", json!(task)), ("rounds", json!(rounds)), ("round", json!(0)),
            ("implement_model", json!(implement.model)), ("implement_provider", json!(implement.provider)),
            ("implement_label", json!(implement.label)), ("review_model", json!(review.model)),
            ("review_provider", json!(review.provider)), ("review_label", json!(review.label)),
            ("check", json!(text("check"))), ("started_at", json!(Self::now())), ("steps", json!([])),
        ] {
            rec.insert(k.into(), v);
        }
        // Who started it, for its Helpers and its outcome.
        for k in ["parent", "parent_pid", "parent_pids", "depth", "cwd", "fallback_cwd", "budget"] {
            if let Some(v) = p.get(k).filter(|v| !v.is_null()) {
                rec.insert(format!("ask_{k}"), v.clone());
            }
        }
        if let Some(ps) = parent.as_ref().and_then(|r| r.get("key").or(r.get("sessionId"))).cloned() {
            rec.insert("parent".into(), ps);
        }
        self.save_relay(&rec);
        self.relay_book().insert(id.clone(), rec.clone());
        store.add_event_json(json!({"kind": "relay_start", "session_id": rec.get("parent"),
            "summary": format!("Relay {id}: {} builds, {} reviews: {}", implement.label, review.label, crate::pyish::take(&task, 200)),
            "relay": id}));
        let Some(me) = self.me.get().and_then(std::sync::Weak::upgrade) else {
            return fail("the dispatcher is stopping".into());
        };
        let rid = id.clone();
        let spawned = std::thread::Builder::new().name(format!("relay-{id}")).spawn(move || {
            let Some(store) = me.store.as_ref() else { return };
            let end = me.relay_run(store, &rid);
            me.relay_finish(store, &rid, end);
        });
        if let Err(e) = spawned {
            self.relay_update(&id, json!({"state": "failed", "error": e.to_string()}));
            return fail(e.to_string());
        }
        json!({"ok": true, "id": id, "implement": implement.label, "review": review.label, "rounds": rounds})
    }

    fn relay_stopping(&self, id: &str) -> bool {
        self.relay_book().get(id).is_some_and(|r| truthy(r.get("stop_requested")))
    }

    /// Start one of the Relay's Helpers with the asker's identity.
    fn relay_helper(&self, store: &crate::store::Store, id: &str, mut body: Map<String, Value>) -> Result<String, String> {
        let rec = self.relay_book().get(id).cloned().ok_or("no such Relay")?;
        for (k, v) in &rec {
            if let Some(name) = k.strip_prefix("ask_") {
                if !(name == "cwd" && body.contains_key("cwd")) {
                    body.entry(name.to_string()).or_insert(v.clone());
                }
            }
        }
        body.insert("relay".into(), json!(id));
        let got = self.helper_start(store, &body);
        if got.get("ok") != Some(&json!(true)) {
            return Err(got.get("error").map(crate::pyish::py_str).unwrap_or_else(|| "the Helper did not start".into()));
        }
        let hid = got["id"].as_str().unwrap_or("").to_string();
        self.relay_update(id, json!({"current_helper": hid}));
        Ok(hid)
    }

    /// Wait for a Helper to end, a slice at a time, minding the Relay's stop.
    fn relay_wait(&self, id: &str, hid: &str) -> Map<String, Value> {
        loop {
            if self.relay_stopping(id) {
                let mut p = Map::new();
                p.insert("id".into(), json!(hid));
                p.insert("why".into(), json!("the Relay was stopped"));
                self.helper_stop(&p);
            }
            let got = self.helper_get(hid, WAIT_SLICE);
            let state = got["state"].as_str().unwrap_or("");
            if hp::is_final(state) || got.get("ok") == Some(&json!(false)) {
                return got.as_object().cloned().unwrap_or_default();
            }
        }
    }

    fn relay_step(&self, id: &str, step: Value) {
        let mut book = self.relay_book();
        if let Some(r) = book.get_mut(id) {
            if let Some(Value::Array(steps)) = r.get_mut("steps") {
                steps.push(step);
            }
        }
    }

    /// The project's check, in the worktree: Some(text) when it fails.
    fn relay_check(cmd: &str, cwd: &str) -> (bool, String) {
        let mut c = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", cmd]);
            c
        } else {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", cmd]);
            c
        };
        c.current_dir(cwd);
        crate::proc::no_window(&mut c);
        match crate::proc::run_timeout(&mut c, CHECK_LIMIT) {
            Ok(out) => {
                let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
                (out.status.success(), rl::check_text(out.status.code(), &text))
            }
            Err(e) => (false, format!("the check could not run: {e}")),
        }
    }

    /// The Relay itself: (its outcome, why, the reviewer's last word).
    fn relay_run(&self, store: &crate::store::Store, id: &str) -> (String, Option<String>) {
        let rec = match self.relay_book().get(id).cloned() {
            Some(r) => r,
            None => return ("failed".into(), Some("lost its record".into())),
        };
        let task = s(&rec, "task").unwrap_or("").to_string();
        let check = s(&rec, "check").map(str::to_string);
        let rounds = rec.get("rounds").and_then(Value::as_u64).unwrap_or(rl::DEFAULT_ROUNDS);
        let review_label = s(&rec, "review_label").unwrap_or("the reviewer").to_string();
        let stopped = |me: &Self| me.relay_stopping(id).then(|| ("stopped".to_string(), Some("stopped on request".to_string())));
        let ended = |h: &Map<String, Value>, what: &str| -> Option<(String, Option<String>)> {
            match s(h, "state") {
                Some("done") => None,
                Some("stopped") => Some(("stopped".into(), Some(format!("its {what} was stopped")))),
                other => Some(("failed".into(), Some(format!("its {what} {}: {}", other.unwrap_or("ended"), s(h, "error").unwrap_or("no answer"))))),
            }
        };
        // 1. Implement, in a worktree of its own.
        let mut body = Map::new();
        for (k, v) in [("model", json!(rec["implement_model"])), ("provider", rec["implement_provider"].clone()),
                       ("brief", json!(rl::implement_brief(&task))), ("access", json!("write")), ("where", json!("worktree")),
                       ("title", json!(format!("Relay {id}: implement")))] {
            body.insert(k.into(), v);
        }
        if body["provider"].is_null() {
            body.insert("provider".into(), json!("claude"));
        }
        let implementer = match self.relay_helper(store, id, body) {
            Ok(h) => h,
            Err(e) => return ("failed".into(), Some(format!("the implementer did not start: {e}"))),
        };
        let h = self.relay_wait(id, &implementer);
        self.relay_step(id, json!({"kind": "implement", "helper": implementer, "state": h.get("state"), "at": Self::now()}));
        let worktree = s(&h, "worktree").unwrap_or("").to_string();
        // The commit the work started from - not the branch's name, which
        // may move on while the Relay runs.
        let start_ref = s(&h, "start").unwrap_or("HEAD").to_string();
        let start = crate::changes::git(&worktree, &["merge-base", "HEAD", &start_ref], false)
            .map(|t| t.trim().to_string())
            .ok()
            .filter(|t| t.len() >= 7 && t.chars().all(|c| c.is_ascii_hexdigit()))
            .unwrap_or(start_ref);
        self.relay_update(id, json!({"implementer": implementer, "worktree": h.get("worktree"), "branch": h.get("branch"),
                                     "base": h.get("base"), "start": start}));
        if let Some(e) = stopped(self).or_else(|| ended(&h, "implementer")) {
            return e;
        }
        let mut account = s(&h, "answer").unwrap_or("").to_string();
        let mut earlier: Option<(String, String)> = None;
        // 2. Rounds of check, review and fix.
        for round in 1..=rounds {
            self.relay_update(id, json!({"round": round}));
            let mut check_text = None;
            if let Some(cmd) = &check {
                let (ok, out) = Self::relay_check(cmd, &worktree);
                self.relay_step(id, json!({"kind": "check", "round": round, "ok": ok, "at": Self::now()}));
                let _ = std::fs::write(self.relays_dir().join(id).join(format!("check-{round}.log")), &out);
                if !ok {
                    if round == rounds {
                        return ("unresolved".into(), Some(format!("the check still fails:\n{out}")));
                    }
                    let mut p = Map::new();
                    p.insert("id".into(), json!(implementer));
                    p.insert("text".into(), json!(rl::fix_brief("the project's check", "The check failed; see below.", Some(&out))));
                    let sent = self.helper_send(store, &p);
                    if sent.get("ok") != Some(&json!(true)) {
                        return ("failed".into(), Some(format!("could not ask for a fix: {}", crate::pyish::py_str(&sent["error"]))));
                    }
                    let h = self.relay_wait(id, &implementer);
                    self.relay_step(id, json!({"kind": "fix", "round": round, "after": "check", "state": h.get("state"), "at": Self::now()}));
                    if let Some(e) = stopped(self).or_else(|| ended(&h, "fix")) {
                        return e;
                    }
                    account = s(&h, "answer").unwrap_or("").to_string();
                    continue;
                }
                check_text = Some(out);
            }
            let mut body = Map::new();
            let earlier_ref = earlier.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            for (k, v) in [("model", json!(rec["review_model"])), ("provider", rec["review_provider"].clone()),
                           ("brief", json!(rl::review_brief(&task, &account, check_text.as_deref(), earlier_ref))),
                           ("access", json!("read")), ("cwd", json!(worktree)), ("attach", json!([format!("diff:{start}")])),
                           ("title", json!(format!("Relay {id}: review {round}")))] {
                body.insert(k.into(), v);
            }
            if body["provider"].is_null() {
                body.insert("provider".into(), json!("claude"));
            }
            let reviewer = match self.relay_helper(store, id, body) {
                Ok(h) => h,
                Err(e) => return ("failed".into(), Some(format!("the reviewer did not start: {e}"))),
            };
            let r = self.relay_wait(id, &reviewer);
            if let Some(e) = stopped(self).or_else(|| ended(&r, "review")) {
                return e;
            }
            let review = s(&r, "answer").unwrap_or("").to_string();
            let _ = std::fs::write(self.relays_dir().join(id).join(format!("review-{round}.md")), &review);
            // No verdict line: read as "changes", the safe side.
            let approved = rl::verdict(&review).unwrap_or(false);
            self.relay_step(id, json!({"kind": "review", "round": round, "helper": reviewer, "approved": approved,
                                       "verdict_given": rl::verdict(&review).is_some(), "at": Self::now()}));
            self.relay_update(id, json!({"last_review": review}));
            if approved {
                return ("approved".into(), None);
            }
            if round == rounds {
                return ("unresolved".into(), None);
            }
            let mut p = Map::new();
            p.insert("id".into(), json!(implementer));
            p.insert("text".into(), json!(rl::fix_brief(&review_label, &review, None)));
            let sent = self.helper_send(store, &p);
            if sent.get("ok") != Some(&json!(true)) {
                return ("failed".into(), Some(format!("could not ask for a fix: {}", crate::pyish::py_str(&sent["error"]))));
            }
            let h = self.relay_wait(id, &implementer);
            self.relay_step(id, json!({"kind": "fix", "round": round, "state": h.get("state"), "at": Self::now()}));
            if let Some(e) = stopped(self).or_else(|| ended(&h, "fix")) {
                return e;
            }
            let answer = s(&h, "answer").unwrap_or("").to_string();
            earlier = Some((review, answer.clone()));
            account = answer;
        }
        ("unresolved".into(), None)
    }

    /// The Relay is over: its cost (every Helper it ran), the record, an
    /// event, and the outcome queued into the session that started it,
    /// where it starts a turn.
    fn relay_finish(&self, store: &crate::store::Store, id: &str, (state, why): (String, Option<String>)) {
        let cost: f64 = self.helper_book().recs.values()
            .filter(|h| h.get("relay").and_then(Value::as_str) == Some(id))
            .filter_map(|h| h.get("cost").and_then(Value::as_f64))
            .fold(0.0, |a, b| a + b);
        let Some(rec) = self.relay_update(id, json!({"state": state, "error": why, "ended_at": Self::now(), "cost": cost,
                                                     "current_helper": null, "stop_requested": null})) else { return };
        store.add_event_json(json!({"kind": "relay_done", "session_id": rec.get("parent"),
            "summary": format!("Relay {id} {state}: {}", crate::pyish::take(s(&rec, "task").unwrap_or(""), 200)),
            "relay": id, "cost": cost}));
        if let Some(parent) = s(&rec, "parent").filter(|_| state != "stopped") {
            let sent = self.enqueue(store, parent, &rl::outcome_note(&rec), false);
            let how = if sent.get("ok") == Some(&json!(true)) { json!("queued") } else { json!("failed") };
            self.relay_update(id, json!({"delivered": how}));
        }
    }

    /// GET /api/relay?id=: one Relay.
    pub(super) fn relay_get(&self, id: &str) -> Value {
        match self.relay_book().get(id) {
            Some(r) => {
                let mut out = Value::Object(r.clone());
                out["ok"] = json!(true);
                out
            }
            None => json!({"ok": false, "error": "no such Relay"}),
        }
    }

    /// GET /api/relays: the newest first, reviews cut short.
    pub(super) fn relay_list(&self) -> Value {
        let list: Vec<Value> = self.relay_book().values().rev().map(|r| {
            let mut r = r.clone();
            if let Some(Value::String(t)) = r.get_mut("last_review") {
                *t = crate::pyish::take(t, 300);
            }
            Value::Object(r)
        }).collect();
        json!({"ok": true, "relays": list})
    }

    /// POST /api/relay/stop {id}: the Helper running now is stopped, and
    /// the Relay ends as `stopped`.
    pub(super) fn relay_stop(&self, p: &Map<String, Value>) -> Value {
        let id = p.get("id").and_then(Value::as_str).unwrap_or("");
        let current = {
            let mut book = self.relay_book();
            let Some(r) = book.get_mut(id) else { return json!({"ok": false, "error": "no such Relay"}) };
            if rl::is_final(s(r, "state").unwrap_or("")) {
                return json!({"ok": true, "already": r.get("state")});
            }
            r.insert("stop_requested".into(), json!(true));
            s(r, "current_helper").map(str::to_string)
        };
        if let Some(h) = current {
            let mut q = Map::new();
            q.insert("id".into(), json!(h));
            q.insert("why".into(), json!("the Relay was stopped"));
            self.helper_stop(&q);
        }
        json!({"ok": true, "stopping": id})
    }
}
