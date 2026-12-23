//! The session snapshot: building it, caching it, invalidating it, and the event streams that wait on it.

use super::*;

impl Shared {
    /// GET /api/matrix: Control.matrix - each running session's replies and
    /// the step it is on, plus what they have cost between them.
    pub(super) fn api_matrix(&self) -> Value {
        let mut rows: Vec<Row> = self
            .sessions(2.0)
            .iter()
            .filter(|r| matrix_active(r))
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            let k = |r: &Row| {
                (
                    r.get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_lowercase(),
                    r.get("key")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                )
            };
            k(a).cmp(&k(b))
        });
        let now = Self::now();
        let account = self.usage.summary(now);
        let limits = account["limits"].clone();
        let spent = self.spend(now, 1.0, &limits);
        let per: HashMap<String, Value> = spent["current"]["each"]
            .as_array()
            .into_iter()
            .flatten()
            // By the row's key: two hosts' sessions can share an id.
            .map(|e| (e["key"].as_str().or(e["sessionId"].as_str()).unwrap_or("").to_string(), e.clone()))
            .collect();
        let mut tiles: Vec<Map<String, Value>> = Vec::new();
        for row in &rows {
            let sid = row
                .get("sessionId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut tile = Map::new();
            for k in [
                "key",
                "sessionId",
                "name",
                "cwd",
                // Decided once (registry): the tile's dot and its project.
                "category",
                "project",
                "status",
                "state",
                "attention",
                "attention_kind",
                "attention_reason",
                "waitingFor",
                "last_notification",
                "background_tasks",
                "remote",
                "host",
                "work",
                "reviewed",
                "tasks",
                "waiting_tasks",
            ] {
                tile.insert(k.into(), row.get(k).cloned().unwrap_or(Value::Null));
            }
            let key = row.get("key").and_then(Value::as_str).unwrap_or(&sid);
            let mine = per.get(key).cloned().unwrap_or(json!({}));
            tile.insert(
                "cost_usd".into(),
                mine.get("cost_usd").cloned().unwrap_or(Value::Null),
            );
            tile.insert(
                "context_pct".into(),
                row.get("usage")
                    .and_then(|u| u.get("context_pct"))
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            let (items, error) = if truthy(row.get("remote")) {
                // The tail only, over SSH on every poll: the replies a tile
                // keeps are recent anyway (MATRIX_REMOTE_ITEMS).
                let got = self.remote_conversation(row, 150);
                (
                    got.get("items").and_then(Value::as_array).cloned().unwrap_or_default(),
                    got.get("error").filter(|e| truthy(Some(e))).map(crate::pyish::py_str),
                )
            } else {
                let got = match self.conversation(&sid) {
                    Ok(c) => (c.merged.clone(), None),
                    Err(e) => (vec![], Some(format!("RuntimeError: {e}"))),
                };
                tile.insert(
                    "tokens".into(),
                    mine.get("tokens").cloned().unwrap_or(Value::Null),
                );
                got
            };
            let live = crate::matrix::working(row) || truthy(row.get("attention"));
            tile.extend(crate::matrix::focus(&items, live));
            if let Some(e) = error {
                tile.insert("error".into(), json!(e));
            }
            tiles.push(tile);
        }
        let mut spend = crate::matrix::spend(&tiles, &limits);
        spend.insert("plan".into(), account["plan"].clone());
        spend.insert("unseen".into(), self.unseen_now());
        // The usage tile's meters show each provider key beside Claude's.
        spend.insert("providers".into(), self.provider_meters());
        spend.insert("global".into(), spent["global"].clone());
        spend.insert("models".into(), spent["current"]["models"].clone());
        spend.insert(
            "complete".into(),
            spent.get("complete").cloned().unwrap_or(json!(true)),
        );
        let always = truthy(Some(&settings::value(&self.config(), "chat.matrix_status")));
        json!({"tiles": tiles, "now": now, "spend": spend, "status_always": always})
    }

    /// Control.invalidate: the next look rebuilds the snapshot, and the
    /// window's event streams are woken to look.
    pub(super) fn invalidate(&self) {
        *self.snap.lk() = None;
        *self.changes.lk() += 1;
        self.changed.notify_all();
    }

    fn generation(&self) -> u64 {
        *self.changes.lk()
    }

    /// Control.wait_change: until something invalidates after `seen`, or
    /// `timeout` seconds.
    fn wait_change(&self, seen: u64, timeout: f64) {
        let g = self.changes.lk();
        let _ = self
            .changed
            .wait_timeout_while(g, std::time::Duration::from_secs_f64(timeout), |g| *g == seen);
    }

    // A POST, with the dispatcher's checks: no foreign Origin, a JSON body
    // of 1..MAX_BODY bytes.
    // The request's parts, as Handler reads them off the request.

    /// Control.sessions(max_age): the rows, cached briefly.
    pub fn sessions(&self, max_age: f64) -> Arc<Vec<Row>> {
        self.snapshot(max_age).1
    }

    /// (when the snapshot was taken, its rows). As registry.snapshot,
    /// `at` is read before `claude agents` runs.
    pub fn snapshot(&self, max_age: f64) -> (f64, Arc<Vec<Row>>) {
        let s = self.snap_of(max_age);
        (s.at, Arc::clone(&s.rows))
    }

    /// The cached snapshot if it is younger than `max_age` and no
    /// invalidate() came since it was begun; else one built now. Builds are
    /// single-flight: whoever waited on another's build takes its rows.
    fn snap_of(&self, max_age: f64) -> Arc<Snap> {
        let fresh = |max_age: f64| {
            let s = self.snap.lk().clone()?;
            (Self::now() - s.at < max_age && s.generation == self.generation()).then_some(s)
        };
        if let Some(s) = fresh(max_age) {
            return s;
        }
        let asked = Self::now();
        let _building = self.snap_build.lk();
        if let Some(s) = fresh(max_age) {
            return s;
        }
        // One whose build finished while this waited for it: as fresh as
        // this could have had. Its `at` is when its build began, so a build
        // longer than `max_age` read as stale - and every waiter began
        // another, one after another (2026-12-12 review, P1).
        // Never one begun before a change since: a reader after its own
        // invalidate() must see that change.
        if let Some(s) = self.snap_last.lk().clone().filter(|s| s.done >= asked && s.generation == self.generation()) {
            return s;
        }
        let generation = self.generation();
        let now = Self::now();
        let rows = Arc::new(self.build_snapshot());
        let s = Arc::new(Snap {
            at: now,
            done: Self::now(),
            generation,
            rows,
            public: std::sync::OnceLock::new(),
        });
        *self.snap.lk() = Some(Arc::clone(&s));
        *self.snap_last.lk() = Some(Arc::clone(&s));
        s
    }

    /// The snapshot's public JSON, serialised once per snapshot.
    fn public_snap(&self, max_age: f64) -> Arc<PublicSnap> {
        let s = self.snap_of(max_age);
        Arc::clone(s.public.get_or_init(|| {
            let mut body = json!({"at": s.at, "sessions": public(&s.rows)});
            let data = body.to_string();
            if let Some(o) = body.as_object_mut() {
                o.shift_remove("at");
            }
            Arc::new(PublicSnap {
                data,
                same: json_dumps_sorted(&body),
            })
        }))
    }

    fn build_snapshot(&self) -> Vec<Row> {
        // Before the state: a raise while this builds (it can take seconds)
        // then shows as a newer revision, and is not cleared as stale.
        let revs = self.store.attention_revs();
        let rev = |k: &str| revs.get(k).copied().unwrap_or(0);
        // What the rows are built from; the events and the rest stay put.
        let st = self.store.parts(&["tokens", "sessions", "queue", "dismissed"]);
        let creds = registry::credentials(&st);
        let mut rows = registry::merge(
            &registry::agents(std::time::Duration::from_secs(20)),
            &registry::session_files(),
            &creds,
        );
        // Ask's own `claude -p` (server/fleet.rs) is not a session of yours.
        rows.retain(|r| !self.is_ask_row(r));
        procs::annotate(&mut rows);
        let empty = Map::new();
        let known = st
            .get("sessions")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let mut titled = Vec::new();
        for (i, row) in rows.iter_mut().enumerate() {
            let sid = row
                .get("sessionId")
                .map(crate::pyish::py_str)
                .unwrap_or_default();
            let Some(Value::Object(extra)) = known.get(&sid) else {
                continue;
            };
            if extra.is_empty() {
                continue;
            }
            // Only a failure, or a "waiting for you" the session seems to
            // have left, needs the transcript: did it get past it?
            let failure = extra.get("attention_kind").and_then(Value::as_str) == Some("failure");
            let left = waiting_for_you(extra)
                && registry::moved_on(row, extra.get("attention_since").and_then(Value::as_f64));
            let past = if failure || left {
                self.stats.read(&sid, Self::now()).as_ref().and_then(moved_past)
            } else {
                None
            };
            if overlay(row, extra, past) {
                self.store.clear_attention_seen(&sid, rev(&sid));
            }
            titled.push(i);
        }
        let ids: Vec<String> = titled
            .iter()
            .filter_map(|&i| {
                rows[i]
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect();
        if let Value::Object(found) = sessions::titles_json(&ids) {
            for &i in &titled {
                let sid = rows[i]
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                rows[i].insert(
                    "window_title".into(),
                    found.get(&sid).cloned().unwrap_or(json!("")),
                );
            }
        }
        rows.extend(self.remote_with_hooks(known, &creds, &revs));
        let queue = st
            .get("queue")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for row in rows.iter_mut() {
            self.decorate(row, &queue);
        }
        let dismissed = st
            .get("dismissed")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        // _undismissed: a dismissed session that has a process again was
        // resumed, so it comes back - and stays back once that process ends.
        let mut resumed = Vec::new();
        rows.retain(|r| {
            let key = r.get("key").and_then(Value::as_str).unwrap_or("");
            let Some(mark) = dismissed.get(key) else {
                return true;
            };
            // Removed anyway while this very process ran: still off.
            if still_dismissed(mark, r.get("pid")) {
                return false;
            }
            if truthy(r.get("pid")) {
                resumed.push(key.to_string());
                return true;
            }
            false
        });
        let store = &self.store;
        for key in &resumed {
            store.undismiss(key);
        }
        let hours = hide_finished_hours(&self.config());
        if hours > 0.0 {
            let cutoff = Self::now() - hours * 3600.0;
            rows.retain(|r| !(registry::finished(r) && finished_at(r) < cutoff));
        }
        for r in rows.iter_mut() {
            registry::classify(r);
            // The window asks this before it marks a session reviewed; it
            // reads the answer rather than keeping a copy of the rule.
            let busy = registry::in_progress(r);
            r.insert("in_progress".into(), json!(busy));
        }
        let store = &self.store;
        registry::apply_reviewed(&mut rows, &store.reviewed());
        // The state each is in, decided here once (registry::category): the
        // window, Fleet, the Task Map and waits all read it.
        for r in rows.iter_mut() {
            let c = registry::category(r);
            r.insert("category".into(), json!(c));
        }
        rows
    }

    /// Control._remote_with_hooks: remote rows, with what that host's hooks
    /// reported folded in - kept under host-qualified keys, so nothing a
    /// host posts can overwrite, forget or re-point a session here.
    fn remote_with_hooks(
        &self,
        known: &Map<String, Value>,
        creds: &HashMap<String, (Value, Value)>,
        revs: &HashMap<String, u64>,
    ) -> Vec<Row> {
        let Some(fleet) = &self.fleet else {
            return vec![];
        };
        let mut out = Vec::new();
        for mut row in fleet.rows() {
            let host = row.get("host").map(crate::pyish::py_str).unwrap_or_default();
            let sid = row.get("sessionId").map(crate::pyish::py_str).unwrap_or_default();
            let key = remote_key(&host, &sid);
            let extra = known
                .get(&key)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if !truthy(row.get("socket")) && truthy(extra.get("socket")) {
                row.insert("socket".into(), extra["socket"].clone());
            }
            // registry.attach_credentials, for this one row.
            if let Some((token, recorded)) = creds.get(&key) {
                if truthy(Some(token)) {
                    let live = row.get("socket").cloned().unwrap_or(Value::Null);
                    if truthy(Some(recorded)) && truthy(Some(&live)) && *recorded == live {
                        row.insert("token".into(), token.clone());
                    } else {
                        row.insert("stale_credential".into(), json!(true));
                    }
                }
            }
            let d = truthy(row.get("socket")) && truthy(row.get("token"));
            row.insert("dispatchable".into(), json!(d));
            if !extra.is_empty() && overlay(&mut row, &extra, None) {
                self.store.clear_attention_seen(&key, revs.get(&key).copied().unwrap_or(0));
            }
            out.push(row);
        }
        out
    }

    /// Control._decorate, less what only the Python dispatcher knows.
    fn decorate(&self, row: &mut Row, queue: &Map<String, Value>) {
        let sid = row
            .get("sessionId")
            .map(crate::pyish::py_str)
            .unwrap_or_default();
        let remote = truthy(row.get("remote"));
        let key = if remote {
            remote_key(&row.get("host").map(crate::pyish::py_str).unwrap_or_default(), &sid)
        } else {
            sid.clone()
        };
        row.insert("key".into(), json!(key));
        // A running Helper's own session: the window nests it under the
        // session that started it.
        if !remote {
            if let Some(h) = self.helper_of_session(&sid) {
                // A constellation's member is named for its work (2026-12-22,
                // user request): "council · first: why does…", not the
                // brief's first line.
                if h.get("constellation").is_some_and(|c| !c.is_null()) {
                    if let Some(t) = h.get("title").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                        row.insert("display_name".into(), json!(t));
                    }
                }
                row.insert("helper".into(), h);
            }
        }
        // The provider profile it runs on (providers.rs), for its badge and
        // the model picker; none on the login.
        if let Some(name) = self.store.profile(&key).filter(|n| !n.is_empty()) {
            row.insert("provider_label".into(), json!(self.profile_label(&name)));
            row.insert("provider".into(), json!(name));
        }
        let state = row.get("state").and_then(Value::as_str).map(str::to_string);
        let ended = matches!(
            state.as_deref(),
            Some("done") | Some("failed") | Some("stopped")
        );
        let current = self.live.current(&key, Self::now());
        if let Value::Object(c) = &current {
            let summary = activity::first_line(c.get("summary"));
            let tool = c
                .get("tool")
                .map(crate::pyish::py_str)
                .unwrap_or_else(|| "None".into());
            row.insert("doing".into(), json!(format!("{tool} {summary}")));
            row.insert(
                "doing_since".into(),
                c.get("since").cloned().unwrap_or(Value::Null),
            );
        } else if !ended && !remote {
            let line = self.doing_line(&sid);
            row.insert("doing".into(), json!(line));
        }
        // How it runs: its permission mode (a badge for one that asks
        // nobody) and effort, which a switch or restart carries over.
        let seen = self.seen(&key);
        // The model it started on, for the status bar until a reply or
        // usage report names it (2026-12-08).
        for (k, v) in [("permission_mode", seen.mode), ("effort", seen.effort), ("start_model", seen.model)] {
            if let Some(v) = v {
                row.insert(k.into(), json!(v));
            }
        }
        // Started, but not one hook since: Claude Code is most likely asking
        // something in its terminal first (trust, MCP servers, a resume
        // choice...), which the window cannot see (2026-12-08).
        if !remote {
            if let Some(since) = terminal_wait_since(row, Self::now()) {
                let cwd = row.get("cwd").and_then(Value::as_str).unwrap_or("").to_string();
                let mode = row.get("permission_mode").and_then(Value::as_str).map(str::to_string);
                let hints = crate::preflight::for_start_cached(&cwd, mode.as_deref());
                row.insert("terminal_wait".into(), json!({"since": since, "hints": crate::preflight::hints_json(&hints)}));
            }
        }
        let mut gateway_window: Option<u64> = None;
        if let Some(got) = self.usage.session(&key) {
            let mut u = Map::new();
            for k in [
                "context_pct",
                "context_size",
                "cost_usd",
                "model",
                "at",
                "duration_ms",
                "api_duration_ms",
                "lines_added",
                "lines_removed",
            ] {
                u.insert(k.into(), got.get(k).cloned().unwrap_or(Value::Null));
            }
            // A gateway model's own window, not the 1M Claude Code assumes
            // for a model it does not know (put right once `work` is in).
            if truthy(row.get("provider")) {
                gateway_window = [got.get("model_id"), u.get("model")].into_iter().flatten()
                    .filter_map(Value::as_str).find_map(crate::providers::context_of).filter(|c| *c > 0);
            }
            row.insert("usage".into(), Value::Object(u));
        }
        if !truthy(row.get("remote")) {
            if let Some(cwd) = row.get("cwd").and_then(Value::as_str).filter(|c| !c.is_empty()) {
                if let Some(pr) = self.prs.get(cwd).filter(|p| truthy(Some(p))) {
                    row.insert("pr".into(), pr);
                }
            }
        }
        if let Some(Value::Array(q)) = queue.get(&key) {
            if !q.is_empty() {
                row.insert("queued".into(), json!(q.len()));
            }
        }
        {
            if let Some(link) = &self.modlink {
                if let Some(m) = link.state(&key, Self::now()) {
                    // The mod reaches the session without its socket, and
                    // knows the moment a turn starts or ends.
                    let pick = |k: &str| m.get(k).cloned().unwrap_or(Value::Null);
                    row.insert("mod".into(), json!({"busy": pick("busy"), "since": pick("since"),
                                                    "version": pick("version"), "mod_version": pick("mod_version")}));
                    row.insert("dispatchable".into(), json!(true));
                    let status = match row.get("status") {
                        None | Some(Value::Null) => Some(""),
                        Some(v) => v.as_str(),
                    };
                    if matches!(status, Some("") | Some("idle") | Some("busy"))
                        && !truthy(row.get("attention"))
                    {
                        let busy = truthy(m.get("busy"));
                        row.insert("status".into(), json!(if busy { "busy" } else { "idle" }));
                    }
                }
                let n = link.pending(&key).len();
                if n > 0 {
                    row.insert("mod_pending".into(), json!(n));
                }
            }
        }
        let bg_idle = row.get("kind").and_then(Value::as_str) == Some("background")
            && !truthy(row.get("pid"))
            && !truthy(row.get("status"));
        // Resume only what has no process left: Claude Code calls a job
        // `done` while its process still runs and takes prompts, and that
        // one is answered by sending to it, not by resuming (2026-11-24).
        if (ended && !truthy(row.get("pid"))) || bg_idle {
            row.insert("resumable".into(), json!(true));
        }
        row.insert(
            "resume_command".into(),
            json!(format!("claude --resume {sid}")),
        );
        // A remote row's numbers were read on its host by the poll that
        // found it (remote.Stats).
        let stat = if remote {
            Some(row.remove("stat").unwrap_or_else(|| json!({})))
        } else {
            None
        };
        let (work, map_work) = self.work(row, stat);
        // What the Map draws of it (taskmap::session_work), never sent with
        // the row: PRIVATE_ROW_FIELDS.
        row.insert("map_work".into(), map_work);
        // The share of a gateway model's window: from the tokens in context
        // where known, else the statusline's whole-number share of 1M scaled.
        if let (Some(ctx), Some(Value::Object(u))) = (gateway_window, row.get_mut("usage")) {
            let said = u.get("context_size").and_then(Value::as_f64).filter(|s| *s > 0.0);
            let pct = match (work.get("context_tokens").and_then(Value::as_f64), said, u.get("context_pct").and_then(Value::as_f64)) {
                (Some(t), _, _) if t > 0.0 => Some(t * 100.0 / ctx as f64),
                (_, Some(said), Some(p)) => Some(p * said / ctx as f64),
                _ => None,
            };
            if let Some(p) = pct {
                u.insert("context_pct".into(), json!((p * 10.0).round() / 10.0));
            }
            u.insert("context_size".into(), json!(ctx as f64));
        }
        row.insert("work".into(), work);
    }

    /// Control._doing_line: activity.doing over the last 8 messages,
    /// remembered for DOING_EVERY (10 s).
    fn doing_line(&self, sid: &str) -> String {
        let now = Self::now();
        let hit = self.doing.lk().get(sid).cloned();
        if let Some((at, line)) = &hit {
            if now - at < 10.0 {
                return line.clone();
            }
        }
        let line = match self.conversation(sid) {
            Ok(c) => {
                let start = c.raw.len().saturating_sub(8);
                activity::doing(&conversation::merge_turns(c.raw[start..].to_vec()))
            }
            Err(_) => hit.map(|h| h.1).unwrap_or_default(),
        };
        self.doing
            .lk()
            .insert(sid.to_string(), (now, line.clone()));
        line
    }

    /// Control._work: what the tile shows at a glance; and what the Map
    /// draws of what the session has going (taskmap::session_work).
    fn work(&self, row: &Row, stat: Option<Value>) -> (Value, Value) {
        let sid = row
            .get("sessionId")
            .map(crate::pyish::py_str)
            .unwrap_or_default();
        let stat = stat.unwrap_or_else(|| {
            self.stats
                .read(&sid, Self::now())
                .unwrap_or_else(|| json!({}))
        });
        let alive =
            row.get("pid").is_some_and(|p| p.is_u64() || p.is_i64()) && truthy(row.get("status"));
        let cache = stat.get("cache").cloned().unwrap_or_else(|| json!({}));
        let mut out = Map::new();
        out.insert(
            "cache_expires_at".into(),
            cache.get("expires_at").cloned().unwrap_or(Value::Null),
        );
        // Its whole lifetime (300 or 3600 s), so the tile can draw what is
        // left of it as a draining bar.
        if let Some(ttl) = cache.get("ttl").filter(|t| t.is_number()) {
            out.insert("cache_ttl".into(), ttl.clone());
        }
        out.insert(
            "context_tokens".into(),
            stat.get("context_tokens").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "cold_tokens".into(),
            get(&self.config(), "chat.cold_cache_tokens")
                .cloned()
                .unwrap_or(json!(0)),
        );
        out.insert(
            "resume_cost_usd".into(),
            costs::rewrite_cost(
                stat.get("model_id"),
                stat.get("context_tokens"),
                cache.get("ttl"),
            ),
        );
        out.insert("alive".into(), json!(alive));
        // The session this one was forked from, so the list can nest it.
        if let Some(p) = stat.get("forked_from").filter(|p| p.is_string()) {
            out.insert("forked_from".into(), p.clone());
        }
        let mut soonest = None;
        if alive {
            for name in ["agents", "shells", "monitors", "wakeups"] {
                let n = stat
                    .get(name)
                    .and_then(Value::as_array)
                    .map(|a| a.len())
                    .unwrap_or(0);
                out.insert(name.into(), json!(n));
            }
            // What it set to run later, soonest first (scheduled.rs: a
            // recurring job's next run), short: the Map draws each.
            let scheduled = crate::scheduled::from_stat(&stat, crate::timing::now());
            soonest = scheduled.first().and_then(|x| x.get("fires_at").and_then(Value::as_f64));
            if !scheduled.is_empty() {
                out.insert("scheduled".into(), Value::Array(scheduled.iter().map(crate::scheduled::brief).collect()));
            }
        }
        // Jobs it left to the machine's scheduler outlive it (later.rs).
        let os = self.os_scheduled_for(&crate::fleet::key_of(row), crate::timing::now());
        if !os.is_empty() {
            let mut all: Vec<Value> = out.get("scheduled").and_then(Value::as_array).cloned().unwrap_or_default();
            all.extend(os.iter().map(crate::scheduled::brief));
            crate::scheduled::sort(&mut all);
            out.insert("scheduled".into(), Value::Array(all));
        }
        if alive {
            out.insert(
                "wakes_at".into(),
                soonest.map(|f| json!(f)).unwrap_or(Value::Null),
            );
            let n = row
                .get("shell_processes")
                .filter(|v| truthy(Some(v)))
                .cloned()
                .unwrap_or(json!(0));
            out.insert("processes".into(), n);
        }
        (Value::Object(out), crate::taskmap::session_work(&stat, alive))
    }

    /// GET /api/sessions: the snapshot as it may leave the process.
    pub(super) fn api_sessions(&self) -> String {
        // The Stream Deck polls once a second; a snapshot STREAM_EVERY old
        // is as good for a key colour and saves a fork.
        self.public_snap(stream_every()).data.clone()
    }

    /// GET /api/stream: server-sent events, the session list whenever it
    /// changes - looked at every STREAM_EVERY seconds, never more often
    /// than STREAM_MIN_GAP, a keepalive after STREAM_KEEPALIVE of quiet.
    /// HTTP/1.0 and no length, as the Python handler answers.
    ///
    /// Unlike Python it never ends the stream itself: it runs until a write
    /// fails, which the keepalive makes happen within STREAM_KEEPALIVE of
    /// the page going away. Python closes after 600 s and the page
    /// reconnects, but tiny_http cannot close a keep-alive connection:
    /// dropping the writer leaves the socket open for a next request, so
    /// the browser would wait on a stream that never ends and never says
    /// anything again - the window froze ten minutes after each load
    /// (2026-11-13).
    ///
    /// As in Python, it is also woken early by whatever invalidates the
    /// snapshot (a hook event, a remote poll landing), then looks once
    /// STREAM_MIN_GAP has passed. Every stream sends the same snapshot's
    /// JSON, serialised once.
    ///
    /// `/api/stream?matrix=1` is the Chat Matrix's: not the session list but
    /// `event: matrix`, the whole of /api/matrix, sent once on connecting and
    /// again whenever it changes (see `stream_matrix`). Python answers it
    /// with the session list, which the matrix page does not count as a push
    /// and so keeps polling.
    pub fn stream(&self, out: &mut dyn std::io::Write, matrix: bool) {
        let head = "HTTP/1.0 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\n\
                    Cache-Control: no-store\r\n\r\n";
        if out
            .write_all(head.as_bytes())
            .and_then(|_| out.flush())
            .is_err()
        {
            return;
        }
        if matrix {
            return self.stream_matrix(out);
        }
        let (mut quiet, mut looked) = (Self::now(), 0.0);
        let mut last: Option<Arc<PublicSnap>> = None;
        let mut asked = self.pending.version();
        loop {
            let gap = stream_min_gap() - (Self::now() - looked);
            if gap > 0.0 {
                std::thread::sleep(std::time::Duration::from_secs_f64(gap));
            }
            looked = Self::now();
            let seen = self.generation();
            let snap = self.public_snap(stream_every());
            let moved = last
                .as_ref()
                .is_none_or(|l| !Arc::ptr_eq(l, &snap) && l.same != snap.same);
            // A permission request or question came or went: the page reads
            // /api/pending at once (it polled every 3 s).
            let now_asked = self.pending.version();
            if now_asked != asked {
                asked = now_asked;
                quiet = Self::now();
                if out.write_all(b"event: pending\ndata: {}\n\n").and_then(|_| out.flush()).is_err() {
                    return;
                }
            }
            let sent = if moved {
                let r = write!(out, "event: sessions\ndata: {}\n\n", snap.data)
                    .and_then(|_| out.flush());
                last = Some(snap);
                quiet = Self::now();
                r
            } else if Self::now() - quiet >= stream_keepalive() {
                // A named event, not a `:` comment (2026-11-21): a page cannot see
                // comments, so it could not tell a quiet stream from a dead one.
                quiet = Self::now();
                out.write_all(b"event: ping\ndata: {}\n\n").and_then(|_| out.flush())
            } else {
                Ok(())
            };
            if sent.is_err() {
                return; // the page went away
            }
            self.wait_change(seen, stream_every());
        }
    }

    /// `api_matrix`, worked out once per interval for every open Matrix
    /// window: each stream used to read every session's transcript (and each
    /// host's over ssh) on its own (2026-12-12 review, P5). Held while it is
    /// worked out, so streams that ask together wait for the one answer.
    fn matrix_shared(&self) -> Value {
        let mut cache = self.matrix_cache.lk();
        if let Some((at, v)) = cache.as_ref() {
            if Self::now() - at < matrix_every() * 0.9 {
                return v.clone();
            }
        }
        let v = self.api_matrix();
        *cache = Some((Self::now(), v.clone()));
        v
    }

    /// The matrix's stream: what its page would have polled for every
    /// MATRIX_EVERY seconds, sent only when it differs from the last send
    /// (`now` aside, which the page does not read). The same work as the
    /// poll, minus the requests, the parsing and the redraws when nothing
    /// has moved.
    fn stream_matrix(&self, out: &mut dyn std::io::Write) {
        let (mut last, mut quiet) = (String::new(), Self::now());
        loop {
            let mut body = self.matrix_shared();
            if let Some(o) = body.as_object_mut() {
                o.remove("now");
            }
            let same = json_dumps_sorted(&body);
            let sent = if same != last {
                last = same;
                quiet = Self::now();
                write!(out, "event: matrix\ndata: {body}\n\n").and_then(|_| out.flush())
            } else if Self::now() - quiet >= stream_keepalive() {
                quiet = Self::now();
                out.write_all(b": keepalive\n\n").and_then(|_| out.flush())
            } else {
                Ok(())
            };
            if sent.is_err() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_secs_f64(matrix_every()));
        }
    }

    /// Control._row(id): the row whose sessionId or key is `id`.
    /// The row a session is named by: its key (an id here, host/id on a
    /// host) first; a bare id only when one row has it - two hosts' sessions
    /// can share an id, and a guess would act on the wrong one (D5).
    pub(super) fn row(&self, id: &str) -> Option<Row> {
        find_row(&self.sessions(2.0), id)
    }

    /// `row` for a view (a chat, a status panel): a snapshot up to 15 s old
    /// will do, and a fresh one is asked only when the session is not in it
    /// (convcache._row's LOOKUP_AGE). The one lookup the views share (D16).
    /// Shortened in tests, to no less than twice `row`'s two seconds (so a
    /// test can tell the two apart); never lengthened.
    pub(super) fn lookup_row(&self, id: &str) -> Option<Row> {
        find_row(&self.sessions(crate::timing::secs(15.0).clamp(4.0, 15.0)), id).or_else(|| self.row(id))
    }
}

/// How long a session may run before its first hook and still be just
/// starting; past a day it is not waiting on a dialog but has no hooks.
const TERMINAL_WAIT_AFTER: f64 = 15.0;
const TERMINAL_WAIT_LIMIT: f64 = 86400.0;

/// When a local terminal session's process started, if it has run past
/// TERMINAL_WAIT_AFTER with no hook since (its SessionStart comes only once
/// a startup dialog is answered); None otherwise.
pub(super) fn terminal_wait_since(row: &Row, now: f64) -> Option<f64> {
    if !truthy(row.get("pid")) || row.get("kind").and_then(Value::as_str) != Some("interactive") {
        return None;
    }
    if truthy(row.get("desktop_app")) || truthy(row.get("ide")) || truthy(row.get("helper")) {
        return None;
    }
    if row.get("status").and_then(Value::as_str) == Some("busy") {
        return None;
    }
    let started = row.get("startedAt").and_then(Value::as_f64)? / 1000.0;
    let age = now - started;
    if !(TERMINAL_WAIT_AFTER..TERMINAL_WAIT_LIMIT).contains(&age) {
        return None;
    }
    // A hook since it started (a second's slack for the two clocks).
    if row.get("last_event_at").and_then(Value::as_f64).is_some_and(|t| t >= started - 1.0) {
        return None;
    }
    Some(started)
}

/// Whether a row with process `pid` stays off the list under its dismissed
/// mark: only a mark taken while that same process ran (the tile's "Remove
/// anyway") holds one with a process; any other process is a resume.
pub(super) fn still_dismissed(mark: &Value, pid: Option<&Value>) -> bool {
    match (mark.get("pid"), pid.filter(|p| truthy(Some(p)))) {
        (Some(m), Some(p)) => crate::pyish::py_str(m) == crate::pyish::py_str(p),
        _ => false,
    }
}

/// dispatcher.remote_key: where a remote session's hook records live.
pub(super) fn remote_key(host: &str, sid: &str) -> String {
    format!("{host}/{sid}")
}

/// One session snapshot: when it was taken, which invalidate() it
/// followed, its rows, and their public JSON, made at most once however
/// many streams and polls send it.
pub(super) struct Snap {
    at: f64,
    /// When its build finished.
    done: f64,
    generation: u64,
    rows: Arc<Vec<Row>>,
    public: std::sync::OnceLock<Arc<PublicSnap>>,
}

/// A snapshot as it leaves the process: `data` is `{"at", "sessions"}` as
/// sent, `same` the sessions alone, sorted, to tell whether anything moved.
struct PublicSnap {
    data: String,
    same: String,
}

fn stream_every() -> f64 { crate::timing::t().stream_every }

fn stream_min_gap() -> f64 { crate::timing::t().stream_min_gap }

fn stream_keepalive() -> f64 { crate::timing::t().stream_keepalive }
fn matrix_every() -> f64 { crate::timing::t().matrix_every }

/// matrix.active: whether a session gets a tile - its process is up and it
/// has not ended.
pub(super) fn matrix_active(row: &Row) -> bool {
    truthy(row.get("status"))
        && !matches!(
            row.get("state").and_then(Value::as_str),
            Some("done") | Some("failed") | Some("stopped")
        )
}

/// Row fields that never leave the process (dispatcher.PRIVATE_ROW_FIELDS).
const PRIVATE_ROW_FIELDS: &[&str] = &["token", "map_work"];

fn public(rows: &[Row]) -> Vec<Value> {
    rows.iter()
        .map(|r| {
            let mut r = r.clone();
            for k in PRIVATE_ROW_FIELDS {
                r.shift_remove(*k);
            }
            Value::Object(r)
        })
        .collect()
}

/// `list.hide_finished_hours`: only a positive number hides finished jobs;
/// anything else (nothing, a string, a boolean, a list) is 0, never hide.
fn hide_finished_hours(config: &Value) -> f64 {
    get(config, "list.hide_finished_hours")
        .filter(|v| v.is_number())
        .and_then(Value::as_f64)
        .filter(|h| *h > 0.0)
        .unwrap_or(0.0)
}

/// dispatcher.finished_at: a finished job's last hook event, else its start.
fn finished_at(row: &Row) -> f64 {
    let num = |k: &str| {
        row.get(k)
            .filter(|v| v.is_number())
            .and_then(Value::as_f64)
            .filter(|v| *v > 0.0)
    };
    num("last_event_at")
        .or_else(|| num("startedAt").map(|s| s / 1000.0))
        .unwrap_or(0.0)
}

/// When a transcript summary last showed the session going on: the later of
/// its newest prompt and its last real reply.
fn moved_past(stat: &Value) -> Option<f64> {
    ["last_prompt_at", "last_reply_at"]
        .iter()
        .filter_map(|k| stat.get(*k).and_then(Value::as_f64))
        .fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v))))
}

/// The recorded attention is the turn-is-over kind ("waiting for you", the
/// row's "complete"), not a permission, a question or a failure.
fn waiting_for_you(extra: &Map<String, Value>) -> bool {
    extra.get("attention_kind").and_then(Value::as_str) != Some("failure")
        && extra.get("last_notification").and_then(Value::as_str) == Some("idle_prompt")
}

/// Control._overlay: fold what hooks recorded into a row. Read-only here:
/// where Python would also clear stale attention in the store, this only
/// leaves it off the row (Python's next snapshot does the same).
/// Control._overlay. True when the recorded attention is settled and the
/// store should clear it (Python clears it right there).
///
/// `past` is when the session's transcript last showed it going on - a new
/// prompt or a real reply (sessionstat's `last_prompt_at`/`last_reply_at`).
fn overlay(row: &mut Row, extra: &Map<String, Value>, past: Option<f64>) -> bool {
    for field in [
        "socket",
        "name",
        "cwd",
        "last_notification",
        "last_event",
        "last_event_at",
        "last_stop_at",
        "last_failure",
        "last_failure_detail",
        "window_title",
        // What the last Stop hook said the session still waits on.
        "stop_background_tasks",
        "stop_crons",
    ] {
        if truthy(extra.get(field)) && !truthy(row.get(field)) {
            row.insert(field.into(), extra[field].clone());
        }
    }
    let dispatchable = |row: &Row| truthy(row.get("socket")) && truthy(row.get("token"));
    if registry::finished(row) {
        // A finished background job waits for nobody, whatever its last
        // hook said.
        let d = dispatchable(row);
        row.insert("dispatchable".into(), json!(d));
        return truthy(extra.get("attention_since"));
    }
    let since = extra.get("attention_since").filter(|v| truthy(Some(v)));
    let kind = extra.get("attention_kind").and_then(Value::as_str);
    let failure = kind == Some("failure");
    // A failure is not settled by the session merely working again (the
    // retry after a 529 would wipe it), but it is by a prompt or a real reply
    // after it: the user went on (a /login reruns the failed prompt with no
    // new one; its reply follows), or the API answered. 2026-11-18: "login
    // required" stayed up until the rerun's turn ended.
    let stale = if failure {
        let failed_at = ["last_failure_at", "attention_since"]
            .iter()
            .find_map(|k| extra.get(*k).and_then(Value::as_f64).filter(|v| *v > 0.0));
        matches!((failed_at, past), (Some(f), Some(p)) if p > f)
    } else if waiting_for_you(extra) {
        // Busy again is not enough: Claude Code's idle compaction makes the
        // session busy with no prompt, no reply and no Stop, and clearing
        // here left a finished session "ready" for good (2026-11-23). It
        // takes a prompt or reply after the wait began; until then
        // still_running hides it, and a real turn's Stop clears it anyway.
        let since = since.and_then(Value::as_f64);
        registry::moved_on(row, since)
            && matches!((since, past), (Some(s), Some(p)) if p > s)
    } else {
        registry::moved_on(row, since.and_then(Value::as_f64))
    };
    let mut clear = false;
    if since.is_some() && stale {
        clear = true;
    } else if since.is_some()
        && !failure
        && registry::still_running(row, extra.get("last_notification"))
    {
        // hidden while the work goes on
    } else if let Some(since) = since {
        row.insert("attention_since".into(), since.clone());
        row.insert("attention".into(), json!(true));
        row.insert(
            "attention_reason".into(),
            extra
                .get("attention_reason")
                .cloned()
                .unwrap_or(Value::Null),
        );
        row.insert(
            "attention_kind".into(),
            extra.get("attention_kind").cloned().unwrap_or(Value::Null),
        );
    }
    let d = dispatchable(row);
    row.insert("dispatchable".into(), json!(d));
    clear
}

#[cfg(test)]
mod overlay_tests {
    use super::*;

    fn obj(v: Value) -> Row {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn only_a_positive_number_hides_finished_jobs() {
        for bad in [json!(-1), json!(0), json!("24"), json!(true), json!(null), json!([24])] {
            assert_eq!(hide_finished_hours(&json!({"list": {"hide_finished_hours": bad}})), 0.0, "{bad}");
        }
        assert_eq!(hide_finished_hours(&json!({})), 0.0);
        assert_eq!(hide_finished_hours(&json!({"list": {"hide_finished_hours": 24}})), 24.0);
        assert_eq!(hide_finished_hours(&json!({"list": {"hide_finished_hours": 0.5}})), 0.5);
    }

    /// The store's record after a "login required" StopFailure at 1000.
    fn failed() -> Row {
        obj(json!({"attention_since": 1000.0, "attention_kind": "failure",
                   "attention_reason": "login required - run /login",
                   "last_failure": "authentication_failed", "last_failure_at": 1000.0}))
    }

    #[test]
    fn a_failure_stays_while_the_session_only_works_again() {
        // The retry after a 529, or a /login's rerun before its reply.
        let mut row = obj(json!({"status": "busy", "status_at_change": "busy",
                                 "status_changed_at": 1500.0}));
        assert!(!overlay(&mut row, &failed(), None));
        assert_eq!(row["attention"], true);
        assert_eq!(row["attention_kind"], "failure");
        // what the transcript showed before the failure proves nothing
        let mut row = obj(json!({"status": "busy"}));
        assert!(!overlay(&mut row, &failed(), Some(990.0)));
        assert_eq!(row["attention"], true);
    }

    #[test]
    fn a_prompt_or_reply_after_the_failure_clears_it() {
        let mut row = obj(json!({"status": "busy"}));
        assert!(overlay(&mut row, &failed(), Some(1010.0)));
        assert!(!row.contains_key("attention"));
        // A record from before last_failure_at goes by the attention clock.
        let mut old = failed();
        old.shift_remove("last_failure_at");
        let mut row = obj(json!({"status": "idle"}));
        assert!(overlay(&mut row, &old, Some(1010.0)));
        // A permission wait showing since 500, then the failure at 1000: a
        // prompt at 800 was before the failure.
        let mut both = failed();
        both.insert("attention_since".into(), json!(500.0));
        let mut row = obj(json!({"status": "idle"}));
        assert!(!overlay(&mut row, &both, Some(800.0)));
        assert_eq!(row["attention"], true);
    }

    /// The store's record after the turn ended and Claude Code said
    /// idle_prompt at 1000.
    fn waiting() -> Row {
        obj(json!({"attention_since": 1000.0, "attention_kind": "notification",
                   "attention_reason": "waiting for you", "last_notification": "idle_prompt",
                   "last_event": "Notification"}))
    }

    #[test]
    fn idle_compaction_does_not_settle_waiting_for_you() {
        // 2026-11-23, imperatorium-0a: compacted while idle - busy with no
        // prompt and no reply after the wait began. Hidden while it runs...
        let mut row = obj(json!({"status": "busy", "status_at_change": "busy",
                                 "status_changed_at": 1500.0}));
        assert!(!overlay(&mut row, &waiting(), Some(990.0)));
        assert!(!row.contains_key("attention"));
        assert!(!overlay(&mut row, &waiting(), None));
        // ...and back when it is idle again, still "waiting for you".
        let mut row = obj(json!({"status": "idle", "status_at_change": "idle",
                                 "status_changed_at": 1600.0}));
        assert!(!overlay(&mut row, &waiting(), Some(990.0)));
        assert_eq!(row["attention"], true);
        assert_eq!(row["attention_since"], 1000.0);
    }

    #[test]
    fn a_new_prompt_settles_waiting_for_you() {
        let mut row = obj(json!({"status": "busy", "status_at_change": "busy",
                                 "status_changed_at": 1500.0}));
        assert!(overlay(&mut row, &waiting(), Some(1490.0)));
        assert!(!row.contains_key("attention"));
    }

    #[test]
    fn a_permission_wait_is_still_settled_by_working_again() {
        // Answered in the terminal: no prompt follows, only the work.
        let mut rec = waiting();
        rec.insert("last_notification".into(), json!("permission_prompt"));
        rec.insert("attention_reason".into(), json!("needs permission"));
        let mut row = obj(json!({"status": "busy", "status_at_change": "busy",
                                 "status_changed_at": 1500.0}));
        assert!(overlay(&mut row, &rec, None));
        assert!(!row.contains_key("attention"));
    }

    #[test]
    fn moved_past_is_the_later_of_prompt_and_reply() {
        assert_eq!(moved_past(&json!({"last_prompt_at": 5.0, "last_reply_at": 9.0})), Some(9.0));
        assert_eq!(moved_past(&json!({"last_prompt_at": 5.0})), Some(5.0));
        assert_eq!(moved_past(&json!({})), None);
    }
}

#[cfg(test)]
mod dismissed_tests {
    use super::*;

    #[test]
    fn a_terminal_session_with_no_hook_since_it_started_is_waiting_there() {
        let now = 10_000.0;
        let row = |extra: Value| {
            let mut r = json!({"pid": 7, "kind": "interactive", "status": "idle", "startedAt": (now - 60.0) * 1000.0})
                .as_object().unwrap().clone();
            for (k, v) in extra.as_object().unwrap() {
                r.insert(k.clone(), v.clone());
            }
            r
        };
        assert_eq!(terminal_wait_since(&row(json!({})), now), Some(now - 60.0));
        // An old hook (from before a resume) does not count.
        assert_eq!(terminal_wait_since(&row(json!({"last_event_at": now - 600.0})), now), Some(now - 60.0));
        // A hook since it started, a busy one, a young one, a background,
        // IDE or desktop session, or one with no process: not waiting.
        assert_eq!(terminal_wait_since(&row(json!({"last_event_at": now - 50.0})), now), None);
        assert_eq!(terminal_wait_since(&row(json!({"status": "busy"})), now), None);
        assert_eq!(terminal_wait_since(&row(json!({"startedAt": (now - 5.0) * 1000.0})), now), None);
        assert_eq!(terminal_wait_since(&row(json!({"kind": "background"})), now), None);
        assert_eq!(terminal_wait_since(&row(json!({"ide": "vscode"})), now), None);
        assert_eq!(terminal_wait_since(&row(json!({"desktop_app": true})), now), None);
        assert_eq!(terminal_wait_since(&row(json!({"pid": null})), now), None);
        // A day on with no hook at all is a session without hooks.
        assert_eq!(terminal_wait_since(&row(json!({"startedAt": (now - 90_000.0) * 1000.0})), 100_000.0), None);
    }

    #[test]
    fn a_removed_anyway_mark_holds_only_for_its_own_process() {
        let mark = json!({"at": 1.0, "pid": 4242});
        assert!(still_dismissed(&mark, Some(&json!(4242))));
        assert!(!still_dismissed(&mark, Some(&json!(5151))), "another process is a resume");
        assert!(!still_dismissed(&mark, None), "no process: the plain dismissal rule decides");
        // A plain dismissal (a timestamp) never holds a row with a process.
        assert!(!still_dismissed(&json!(1.0), Some(&json!(4242))));
    }
}

/// The row named `id`: by its key first (an id here, host/id on a host),
/// then by a bare id (or `id`) only one row has.
fn find_row(rows: &[Row], id: &str) -> Option<Row> {
    if let Some(r) = rows.iter().find(|r| r.get("key").and_then(Value::as_str) == Some(id)) {
        return Some(r.clone());
    }
    let mut by_id = rows.iter().filter(|r| {
        r.get("sessionId").and_then(Value::as_str) == Some(id) || r.get("id").and_then(Value::as_str) == Some(id)
    });
    match (by_id.next(), by_id.next()) {
        (Some(r), None) => Some(r.clone()),
        _ => None,
    }
}
