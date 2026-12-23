//! Constellations in the dispatcher (crate::constellation): start one from
//! its file - a led one's lead as a new session told its roster, a flow's
//! steps on a thread of their own - start each member as a Helper with its
//! own instructions, keep writing members to one at a time, hold the whole
//! to its budget, and stop it as one. The record is kept in
//! `<state>/constellations/<id>/constellation.json`.
//!
//! A led constellation's members are started on the first request sent to
//! them (requests.rs routes a member's short name here); a flow's, on its
//! first step.

use super::*;
use crate::constellation as cn;
use crate::helpers as hp;
use crate::relay as rl;

/// A member's turn that ended: (member, its Helper, how the turn ended).
type Turned = (String, String, Map<String, Value>);
/// Why a flow ended early: (its outcome, why).
type Ended = (String, Option<String>);

/// How long one wait on a member lasts before the flow looks at its stop flag.
const WAIT_SLICE: f64 = 20.0;
/// A lead session that has not shown up this long after its start is taken
/// to have failed to start (or the person closed it before it reported in).
const LEAD_GRACE_S: f64 = 180.0;

/// `constellations/<id>/constellation.json` (records.rs): the newest hundred.
const RECORDS: super::records::Folder = super::records::Folder {
    what: "constellation", nested: Some("constellation.json"), valid_id: cn::valid_id, is_final: cn::is_final,
    // A flow takes its next task when one run is over (2026-12-22), so a
    // final record can be running again.
    order: "started_at", keep: 100, reopens: true,
};

#[derive(Default)]
pub(super) struct Constellations {
    book: Mutex<indexmap::IndexMap<String, Map<String, Value>>>,
    loaded: std::sync::atomic::AtomicBool,
    /// Held while members' queued requests are handed out (requests.rs
    /// constellation_pump): two pumps cannot both find no writer at work.
    pub(super) pump: Mutex<()>,
    /// Each flow's file as it was read at its start, for its next run; after
    /// a restart it is read again (constellation_spec).
    specs: Mutex<HashMap<String, cn::Spec>>,
}

fn s<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str).filter(|v| !v.is_empty())
}

/// What a step's record keeps of a member's answer (cn::STEP_ANSWER_CHARS).
fn cn_answer(end: &Map<String, Value>) -> Value {
    match s(end, "answer") {
        Some(a) => json!(crate::pyish::take(a, cn::STEP_ANSWER_CHARS)),
        None => Value::Null,
    }
}

/// Whether a record lets `from` ask `to` (crate::constellation::Spec::may_ask,
/// from what the record keeps).
pub(super) fn rec_may_ask(rec: &Map<String, Value>, from: &str, to: &str) -> bool {
    let Some(members) = rec.get("members").and_then(Value::as_object) else { return false };
    if from == to || !members.contains_key(to) {
        return false;
    }
    let Some(m) = members.get(from) else { return false };
    let asks: Vec<&str> = m.get("can_ask").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    if asks.is_empty() {
        return s(rec, "lead") == Some(from);
    }
    asks.contains(&to)
}

impl Shared {
    fn constellations_dir(&self) -> PathBuf {
        self.state_dir().join("constellations")
    }

    /// The book, read from disk the first time. A flow that was running when
    /// the dispatcher stopped is failed (its thread is gone); a led one goes
    /// on, since its lead session may still be open and its members start
    /// from what the record keeps.
    pub(super) fn constellation_book(&self) -> std::sync::MutexGuard<'_, indexmap::IndexMap<String, Map<String, Value>>> {
        let mut book = self.constellations.book.lk();
        if book.is_empty() && !self.constellations.loaded.swap(true, std::sync::atomic::Ordering::SeqCst) {
            for mut m in RECORDS.load(&self.constellations_dir()) {
                // One waiting for its task has no thread to lose.
                let state = s(&m, "state").unwrap_or("");
                if !cn::is_final(state) && state != "waiting" && s(&m, "mode") == Some("flow") {
                    m.insert("state".into(), json!("failed"));
                    m.insert("error".into(), json!("the dispatcher restarted while it ran"));
                    m.insert("ended_at".into(), json!(Self::now()));
                    self.written.write(&RECORDS, &self.constellations_dir(), &m);
                }
                let id = s(&m, "id").unwrap_or_default().to_string();
                book.insert(id, m);
            }
        }
        book
    }

    fn constellation_save(&self, rec: &Map<String, Value>) {
        self.written.write(&RECORDS, &self.constellations_dir(), rec);
    }

    pub(super) fn constellation_update(&self, id: &str, change: Value) -> Option<Map<String, Value>> {
        let rec = {
            let mut book = self.constellation_book();
            let r = book.get_mut(id)?;
            for (k, v) in change.as_object().into_iter().flatten() {
                r.insert(k.clone(), v.clone());
            }
            r.clone()
        };
        self.constellation_save(&rec);
        self.invalidate();
        Some(rec)
    }

    /// Every record, for the Task Map and the session list.
    pub(super) fn constellation_snapshot(&self) -> Vec<Map<String, Value>> {
        self.constellation_book().values().cloned().collect()
    }

    /// Where constellations are looked for from `cwd`, and its main checkout.
    fn constellation_dirs(&self, cwd: &str) -> (Vec<PathBuf>, Option<String>) {
        let main = crate::spawn::main_checkout(cwd);
        let dirs = cn::search_dirs(cwd, main.as_deref(), &paths::config_home(self.home.as_deref()));
        (dirs, main)
    }

    /// The folder a call is about: as asked, else its session's, else where
    /// the asker runs.
    fn constellation_cwd(&self, p: &Map<String, Value>) -> Option<String> {
        let text = |k: &str| p.get(k).and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty()).map(str::to_string);
        text("cwd")
            .or_else(|| self.helper_parent(p).and_then(|r| r.get("cwd").and_then(Value::as_str).map(str::to_string)))
            .or_else(|| text("fallback_cwd"))
            .filter(|c| std::path::Path::new(c).is_dir())
    }

    /// GET /api/constellation/files?cwd=: the constellations a folder can start.
    pub(super) fn constellation_files(&self, cwd: &str) -> Value {
        if cwd.is_empty() || !std::path::Path::new(cwd).is_dir() {
            return json!({"ok": false, "error": "name a folder (cwd)"});
        }
        let (dirs, main) = self.constellation_dirs(cwd);
        let agents = cn::agent_dirs(cwd, main.as_deref(), &paths::claude_home());
        json!({"ok": true, "constellations": cn::list(&dirs, &agents),
               "dirs": dirs.iter().map(|d| d.to_string_lossy().into_owned()).collect::<Vec<_>>(),
               "templates": cn::TEMPLATES.iter().map(|(n, _)| *n).collect::<Vec<_>>()})
    }

    /// The file a start or check names, read and checked.
    fn constellation_read(&self, p: &Map<String, Value>, cwd: &str) -> Result<cn::Spec, String> {
        let (dirs, main) = self.constellation_dirs(cwd);
        let what = p.get("file").or(p.get("name")).and_then(Value::as_str).unwrap_or("").trim().to_string();
        // A path is taken from where the caller is, not from the dispatcher's own folder.
        let what = if (what.contains(['/', '\\']) || what.ends_with(".yaml") || what.ends_with(".yml"))
            && std::path::Path::new(&what).is_relative() {
            std::path::Path::new(cwd).join(&what).to_string_lossy().into_owned()
        } else {
            what
        };
        match cn::find(&what, &dirs) {
            Ok(path) => cn::load(&path, cwd, main.as_deref()).map_err(|e| e.join("; ")),
            // No file of that name: a built-in, if it is one.
            Err(e) => cn::load_template(&what, cwd, main.as_deref()).unwrap_or(Err(vec![e])).map_err(|e| e.join("; ")),
        }
    }

    /// POST /api/constellation/check {file|name, cwd?}: whether it reads, and
    /// whether every model it names can be found; nothing is started.
    pub(super) fn constellation_check(&self, p: &Map<String, Value>) -> Value {
        let Some(cwd) = self.constellation_cwd(p) else {
            return json!({"ok": false, "error": "no folder to look from (cwd)"});
        };
        let spec = match self.constellation_read(p, &cwd) {
            Ok(s) => s,
            Err(e) => return json!({"ok": false, "error": e}),
        };
        let mut errors = Vec::new();
        let mut members = Vec::new();
        for m in &spec.members {
            match self.relay_model(m.model.as_deref().unwrap_or(""), m.provider.as_deref()) {
                Ok(c) => members.push(json!({"name": m.name, "model": c.model, "label": c.label,
                                             "provider": c.provider.clone().unwrap_or_else(|| "claude".into()), "access": m.access})),
                Err(e) => errors.push(format!("{}: {e}", m.name)),
            }
        }
        let mut out = spec.to_json();
        out["resolved"] = json!(members);
        out["ok"] = json!(errors.is_empty());
        if !errors.is_empty() {
            out["error"] = json!(errors.join("; "));
        }
        out
    }

    /// POST /api/constellation {file|name, task?, inputs?, cwd?, parent...}:
    /// start one. `by_agent`: a session or Helper asked (not the window nor
    /// the person's own command line), so a check command the file names
    /// runs only if config.json already lists it.
    pub(super) fn constellation_start(&self, store: &crate::store::Store, p: &Map<String, Value>, by_agent: bool) -> Value {
        let fail = |e: String| json!({"ok": false, "error": e});
        if !self.helpers_enabled() {
            return fail("Helpers are turned off (Settings > Helpers), and a constellation's members are Helpers".into());
        }
        let Some(cwd) = self.constellation_cwd(p) else {
            return fail("no folder to start it in (cwd)".into());
        };
        let spec = match self.constellation_read(p, &cwd) {
            Ok(s) => s,
            Err(e) => return fail(e),
        };
        if by_agent && spec.mode() == "led" {
            return fail(format!("{} is a led constellation: its lead is a new session, and only the person starts sessions (the window, or imperatorium constellation start at a terminal); a session can start a flow constellation", spec.name));
        }
        let task = p.get("task").and_then(Value::as_str).unwrap_or("").trim().to_string();
        // A flow started with no task opens and waits for it, as a session
        // does for its first prompt (2026-12-22, user request); a session
        // starting one has nothing to wait for, so it says the task.
        if task.is_empty() && spec.mode() == "flow" && by_agent {
            return fail("say what the constellation should do (task)".into());
        }
        let waiting = task.is_empty() && spec.mode() == "flow";
        // Its own inputs: each one given.
        let given = p.get("inputs").and_then(Value::as_object).cloned().unwrap_or_default();
        let missing: Vec<&String> = spec.inputs.iter().filter(|i| given.get(*i).and_then(Value::as_str).is_none_or(|v| v.trim().is_empty())).collect();
        if !missing.is_empty() {
            return fail(format!("{} needs {} (inputs)", spec.name,
                                missing.iter().map(|m| m.as_str()).collect::<Vec<_>>().join(", ")));
        }
        // Every model found before anything starts.
        let mut resolved: Vec<(cn::Member, hp::Candidate)> = Vec::new();
        let mut errors = Vec::new();
        for m in &spec.members {
            match self.relay_model(m.model.as_deref().unwrap_or(""), m.provider.as_deref()) {
                Ok(c) => resolved.push((m.clone(), c)),
                Err(e) => errors.push(format!("{}: {e}", m.name)),
            }
        }
        if !errors.is_empty() {
            return fail(errors.join("; "));
        }
        // A check runs unprompted, as the person: one an agent starts must be
        // the project's own (`check: project`) or one config.json lists.
        if by_agent {
            for n in &spec.flow {
                if let cn::Node::ReviewLoop(l) = n {
                    if let Some(c) = l.check.as_deref().filter(|c| *c != "project") {
                        if !self.relay_check_configured(c) {
                            return fail(format!("the check {c:?} would run unprompted, so a constellation a session starts \
                                                 can only name check: project or one config.json lists (relay.checks); \
                                                 or ask the person to start it"));
                        }
                    }
                }
            }
        }
        let id = loop {
            let id = cn::new_id();
            if !self.constellation_book().contains_key(&id) && !self.constellations_dir().join(&id).exists() {
                break id;
            }
        };
        // One worktree for the whole constellation when a member writes.
        let made = if spec.writes() && spec.where_ == "worktree" {
            match crate::changes::make_worktree(&cwd, &format!("helper-constellation-{}", &id[2..])) {
                Ok(m) => m,
                Err(e) => return fail(format!("could not make its worktree: {e}")),
            }
        } else {
            None
        };
        let run_in = made.as_ref().and_then(|m| m["path"].as_str()).map(str::to_string).unwrap_or_else(|| cwd.clone());
        let start = crate::git::git(&run_in, &["rev-parse", "HEAD"], false).map(|t| t.trim().to_string())
            .ok().filter(|t| t.len() >= 7 && t.chars().all(|c| c.is_ascii_hexdigit())).unwrap_or_default();
        let mut vars = Map::new();
        for (k, v) in [("task", task.clone()), ("name", spec.name.clone()), ("id", id.clone()), ("start", start.clone()), ("cwd", run_in.clone())] {
            vars.insert(k.into(), json!(v));
        }
        for i in &spec.inputs {
            vars.insert(i.clone(), given.get(i).cloned().unwrap_or(json!("")));
        }
        let mut members = Map::new();
        for (m, c) in &resolved {
            members.insert(m.name.clone(), json!({
                "model": c.model, "provider": c.provider.clone().unwrap_or_else(|| "claude".into()), "label": c.label,
                "access": m.access, "description": m.description, "can_ask": m.can_ask, "budget_usd": m.budget_usd,
                "role": cn::member_prompt(&spec, &id, m, &vars), "helper": null,
            }));
        }
        let parent = self.helper_parent(p);
        let mut rec = Map::new();
        for (k, v) in [
            ("id", json!(id)), ("name", json!(spec.name)), ("mode", json!(spec.mode())),
            ("state", json!(if waiting { "waiting" } else { "running" })), ("run_started_at", if waiting { Value::Null } else { json!(Self::now()) }),
            ("task", json!(task)), ("project", json!(cwd)), ("cwd", json!(run_in)), ("start", json!(start)),
            ("path", json!(spec.path)), ("description", json!(spec.description)), ("lead", json!(spec.lead)),
            ("budget_usd", json!(spec.budget_usd)), ("members", Value::Object(members)), ("vars", Value::Object(vars.clone())),
            ("spec", spec.to_json()), ("started_at", json!(Self::now())), ("steps", json!([])),
        ] {
            rec.insert(k.into(), v);
        }
        if let Some(m) = &made {
            for (k, v) in [("worktree", &m["path"]), ("branch", &m["branch"]), ("base", &m["base"]), ("main", &m["main"])] {
                rec.insert(k.into(), v.clone());
            }
        }
        if let Some(r) = &parent {
            rec.insert("parent".into(), r.get("sessionId").cloned().unwrap_or(Value::Null));
            rec.insert("parent_key".into(), r.get("key").cloned().unwrap_or(Value::Null));
        }
        self.constellation_book().insert(id.clone(), rec.clone());
        self.constellation_save(&rec);
        store.add_event_json(json!({"kind": "constellation_start", "session_id": rec.get("parent"), "cwd": run_in,
            "summary": format!("Constellation {id} ({}, {}): {}", spec.name, spec.mode(), crate::pyish::take(&task, 200)),
            "constellation": id}));
        let mut out = json!({"ok": true, "id": id, "name": spec.name, "mode": spec.mode(), "cwd": run_in, "waiting": waiting,
                             "members": resolved.iter().map(|(m, c)| json!({"name": m.name, "label": c.label, "access": m.access})).collect::<Vec<_>>()});
        if let Some(m) = &made {
            out["worktree"] = m["path"].clone();
            out["branch"] = m["branch"].clone();
        }
        self.constellations.specs.lk().insert(id.clone(), spec.clone());
        let started = match spec.mode() {
            "led" => self.constellation_lead(store, &id, &spec, &resolved, &vars, &task, &run_in).map(|sid| {
                out["lead_session"] = json!(sid);
            }),
            _ if waiting => Ok(()),
            _ => self.constellation_run(&id, spec),
        };
        if let Err(e) = started {
            self.constellation_update(&id, json!({"state": "failed", "error": e, "ended_at": Self::now()}));
            if let Some(m) = &made {
                crate::changes::drop_worktree(m);
            }
            return fail(e);
        }
        out
    }

    /// A flow's run on a thread of its own: its steps, then its finish.
    fn constellation_run(&self, id: &str, spec: cn::Spec) -> Result<(), String> {
        let me = self.me.get().and_then(std::sync::Weak::upgrade).ok_or("the dispatcher is stopping")?;
        let cid = id.to_string();
        std::thread::Builder::new().name(format!("constellation-{id}")).spawn(move || {
            let store = &me.store;
            let end = me.constellation_flow(store, &cid, &spec);
            me.constellation_finish(store, &cid, end);
        }).map(|_| ()).map_err(|e| e.to_string())
    }

    /// A flow's file for its next run: as it was read at its start, else
    /// (after a restart) read again, so long as it still names the same
    /// agents.
    fn constellation_spec(&self, rec: &Map<String, Value>) -> Result<cn::Spec, String> {
        let id = s(rec, "id").unwrap_or("");
        if let Some(spec) = self.constellations.specs.lk().get(id) {
            return Ok(spec.clone());
        }
        let mut p = Map::new();
        p.insert("file".into(), json!(s(rec, "path").or(s(rec, "name")).unwrap_or("")));
        let cwd = s(rec, "project").unwrap_or("").to_string();
        let spec = self.constellation_read(&p, &cwd).map_err(|e| format!("its file no longer reads: {e}"))?;
        let mut had: Vec<&String> = rec.get("members").and_then(Value::as_object).map(|m| m.keys().collect()).unwrap_or_default();
        let mut now: Vec<&String> = spec.members.iter().map(|m| &m.name).collect();
        had.sort();
        now.sort();
        if had != now {
            return Err("its file names other agents now: start it again".into());
        }
        self.constellations.specs.lk().insert(id.to_string(), spec.clone());
        Ok(spec)
    }

    /// POST /api/constellation/task {id, task}: a flow's task - the first
    /// for one that opened waiting, or the next run of one that is over
    /// (2026-12-22, user request: a constellation is opened, then prompted,
    /// as a session is). The run before is kept in `runs`; its members keep
    /// their conversations, so a follow-up reaches them with what they did.
    /// A session may give one only to a flow it started (route.rs).
    pub(super) fn constellation_task(&self, p: &Map<String, Value>) -> Value {
        let fail = |e: String| json!({"ok": false, "error": e});
        let id = p.get("id").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let task = p.get("task").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if task.is_empty() {
            return fail("say what the constellation should do (task)".into());
        }
        let Some(rec) = self.constellation_book().get(&id).cloned() else {
            return fail("no such constellation".into());
        };
        if let Some(why) = cn::task_refusal(&rec, self.constellation_cost(&id)) {
            return fail(why);
        }
        if !self.helpers_enabled() {
            return fail("Helpers are turned off (Settings > Helpers), and a constellation's members are Helpers".into());
        }
        let spec = match self.constellation_spec(&rec) {
            Ok(s) => s,
            Err(e) => return fail(e),
        };
        let run_in = s(&rec, "cwd").unwrap_or("").to_string();
        // A later run's review reads the change since it began.
        let start = crate::git::git(&run_in, &["rev-parse", "HEAD"], false).map(|t| t.trim().to_string())
            .ok().filter(|t| t.len() >= 7 && t.chars().all(|c| c.is_ascii_hexdigit()))
            .or_else(|| s(&rec, "start").map(str::to_string)).unwrap_or_default();
        let mut vars = rec.get("vars").and_then(Value::as_object).cloned().unwrap_or_default();
        vars.insert("task".into(), json!(task));
        vars.insert("start".into(), json!(start));
        let mut members = rec.get("members").and_then(Value::as_object).cloned().unwrap_or_default();
        let name = s(&rec, "name").unwrap_or("constellation").to_string();
        for m in &spec.members {
            let role = cn::member_prompt(&spec, &id, m, &vars);
            if let Some(entry) = members.get_mut(&m.name).and_then(Value::as_object_mut) {
                entry.insert("role".into(), json!(role));
                // A member that has run takes its next turns as told now.
                if let Some(h) = entry.get("helper").and_then(Value::as_str) {
                    self.helper_update_saved(h, json!({"role": role, "title": cn::member_title(&name, &m.name, &task)}));
                }
            }
        }
        let mut runs = rec.get("runs").and_then(Value::as_array).cloned().unwrap_or_default();
        if s(&rec, "state") != Some("waiting") {
            runs.push(cn::run_summary(&rec));
        }
        let run = runs.len() + 1;
        if self.constellation_update(&id, json!({
            "state": "running", "task": task, "vars": vars, "start": start, "members": members, "runs": runs,
            "run_started_at": Self::now(), "steps": [], "round": null, "error": null, "ended_at": null, "delivered": null,
            "last_output": null, "last_review": null, "stop_requested": null, "dismissed": null,
        })).is_none() {
            return fail("no such constellation".into());
        }
        self.store.add_event_json(json!({"kind": "constellation_start", "session_id": rec.get("parent"), "cwd": run_in,
            "summary": format!("Constellation {id} ({name}, run {run}): {}", crate::pyish::take(&task, 200)),
            "constellation": id}));
        if let Err(e) = self.constellation_run(&id, spec) {
            self.constellation_update(&id, json!({"state": "failed", "error": e, "ended_at": Self::now()}));
            return fail(e);
        }
        json!({"ok": true, "id": id, "name": name, "run": run})
    }

    /// POST /api/constellation/dismiss {id}: a flow that is not running is
    /// taken off the session list (the window only). One still waiting for
    /// its first task has run nothing: it ends.
    pub(super) fn constellation_dismiss(&self, p: &Map<String, Value>) -> Value {
        let id = p.get("id").and_then(Value::as_str).unwrap_or("");
        let Some(rec) = self.constellation_book().get(id).cloned() else {
            return json!({"ok": false, "error": "no such constellation"});
        };
        let state = s(&rec, "state").unwrap_or("");
        if state != "waiting" && !cn::is_final(state) {
            return json!({"ok": false, "error": "it is running: stop it first"});
        }
        let change = if state == "waiting" {
            json!({"dismissed": true, "state": "stopped", "error": "closed before it was given a task", "ended_at": Self::now()})
        } else {
            json!({"dismissed": true})
        };
        self.constellation_update(id, change);
        json!({"ok": true, "id": id})
    }

    /// A led constellation's lead: a new session in a terminal tab, its
    /// first message its instructions, roster and task.
    #[allow(clippy::too_many_arguments)]
    fn constellation_lead(&self, store: &crate::store::Store, id: &str, spec: &cn::Spec, resolved: &[(cn::Member, hp::Candidate)],
                          vars: &Map<String, Value>, task: &str, run_in: &str) -> Result<String, String> {
        let lead_name = spec.lead.clone().unwrap_or_default();
        let (lead, chosen) = resolved.iter().find(|(m, _)| m.name == lead_name).ok_or("the lead is not among the agents")?;
        let sid = hp::uuid4();
        let mut cmd = crate::launch::new_command(&sid, lead.permission_mode.as_deref())?;
        crate::launch::add_model(&mut cmd, Some(&chosen.model), lead.effort.as_deref())?;
        let settings = match &chosen.provider {
            Some(name) => Some(self.profile_settings(name)?),
            None => None,
        };
        crate::launch::with_settings(&mut cmd, settings.as_deref());
        // A lead that reads only cannot edit; it may still ask the person
        // for a command, as any session does.
        if lead.access != "write" {
            cmd.push("--disallowedTools".into());
            cmd.extend(["Edit", "Write", "NotebookEdit"].iter().map(|t| t.to_string()));
        }
        let terminal = crate::launch::open_terminal(run_in, &cmd)?;
        store.set_profile(&sid, chosen.provider.as_deref());
        self.live.note_start(&sid, lead.permission_mode.as_deref(), Some(&chosen.model));
        store.enqueue(&sid, &cn::lead_brief(spec, id, lead, vars, task, run_in), true);
        self.constellation_update(id, json!({"lead_session": sid, "lead_terminal": terminal, "lead_label": chosen.label}));
        Ok(sid)
    }

    /// The running led constellation `caller` belongs to - as its lead
    /// session or one of its members - and which member it is.
    pub(super) fn constellation_of(&self, caller_sid: &str, caller_key: &str, helper: Option<&str>) -> Option<(String, String)> {
        let book = self.constellation_book();
        for (id, r) in book.iter().rev() {
            if cn::is_final(s(r, "state").unwrap_or("")) || s(r, "mode") != Some("led") {
                continue;
            }
            let lead_sid = s(r, "lead_session").unwrap_or("");
            if !lead_sid.is_empty() && (lead_sid == caller_sid || lead_sid == caller_key) {
                return Some((id.clone(), s(r, "lead").unwrap_or("").to_string()));
            }
            if let Some(h) = helper {
                for (name, m) in r.get("members").and_then(Value::as_object).into_iter().flatten() {
                    if m.get("helper").and_then(Value::as_str) == Some(h) {
                        return Some((id.clone(), name.clone()));
                    }
                }
            }
        }
        None
    }

    /// Start member `member` of constellation `cid` as a Helper, its first
    /// turn `brief`; `request` when that turn answers a request.
    pub(super) fn constellation_member_start(&self, store: &crate::store::Store, cid: &str, member: &str, brief: &str,
                                             request: Option<&str>) -> Result<String, String> {
        let rec = self.constellation_book().get(cid).cloned().ok_or("no such constellation")?;
        if cn::is_final(s(&rec, "state").unwrap_or("")) {
            return Err(format!("constellation {cid} is {}", s(&rec, "state").unwrap_or("over")));
        }
        let m = rec.get("members").and_then(|x| x.get(member)).and_then(Value::as_object).cloned()
            .ok_or_else(|| format!("{member} is not one of constellation {cid}'s agents"))?;
        let led = s(&rec, "mode") == Some("led");
        let owner = if led { s(&rec, "lead_session") } else { s(&rec, "parent") }.map(str::to_string);
        let owner_key = if led { s(&rec, "lead_session") } else { s(&rec, "parent_key").or(s(&rec, "parent")) }.map(str::to_string);
        let mut body = Map::new();
        for (k, v) in [("model", m.get("model").cloned().unwrap_or(Value::Null)), ("provider", m.get("provider").cloned().unwrap_or(json!("claude"))),
                       ("brief", json!(brief)), ("access", m.get("access").cloned().unwrap_or(json!("read"))), ("where", json!("here")),
                       ("cwd", json!(s(&rec, "cwd").unwrap_or(""))),
                       ("title", json!(cn::member_title(s(&rec, "name").unwrap_or("constellation"), member, s(&rec, "task").unwrap_or(""))))] {
            body.insert(k.into(), v);
        }
        if let Some(b) = m.get("budget_usd").filter(|b| !b.is_null()) {
            body.insert("budget".into(), b.clone());
        }
        if let Some(o) = &owner {
            body.insert("parent".into(), json!(o));
        }
        let mut extra = Map::new();
        for (k, v) in [("name", json!(cn::helper_name(member, cid))), ("constellation", json!(cid)), ("member", json!(member)),
                       ("role", m.get("role").cloned().unwrap_or(Value::Null)), ("cwd_checked", json!(true))] {
            extra.insert(k.into(), v);
        }
        if led {
            extra.insert("serve".into(), json!(true));
        } else {
            extra.insert("quiet".into(), json!(true));
        }
        if let Some(r) = request {
            extra.insert("request".into(), json!(r));
        }
        if let Some(o) = &owner {
            extra.insert("parent".into(), json!(o));
        }
        if let Some(k) = &owner_key {
            extra.insert("parent_key".into(), json!(k));
        }
        let got = self.helper_start_with(store, &body, &extra);
        if got.get("ok") != Some(&json!(true)) {
            return Err(got.get("error").map(crate::pyish::py_str).unwrap_or_else(|| "the member did not start".into()));
        }
        let hid = got["id"].as_str().unwrap_or("").to_string();
        {
            let mut book = self.constellation_book();
            if let Some(m) = book.get_mut(cid).and_then(|r| r.get_mut("members")).and_then(|x| x.get_mut(member)) {
                m["helper"] = json!(hid);
            }
        }
        let saved = self.constellation_book().get(cid).cloned();
        if let Some(r) = saved {
            self.constellation_save(&r);
        }
        Ok(hid)
    }

    /// Whether member `member`'s next turn must wait: it writes, and another
    /// writing member of its constellation is working now.
    pub(super) fn constellation_writer_busy(&self, cid: &str, member: &str) -> bool {
        let Some(rec) = self.constellation_book().get(cid).cloned() else { return false };
        let members = rec.get("members").and_then(Value::as_object).cloned().unwrap_or_default();
        let writes = |m: &Value| m.get("access").and_then(Value::as_str) == Some("write");
        if !members.get(member).is_some_and(writes) {
            return false;
        }
        let book = self.helper_book();
        members.iter().filter(|(n, m)| n.as_str() != member && writes(m)).any(|(_, m)| {
            m.get("helper").and_then(Value::as_str)
                .and_then(|h| book.recs.get(h))
                .is_some_and(|h| !hp::is_final(s(h, "state").unwrap_or("")))
        })
    }

    /// Every member's Helper, for a stop or a budget.
    fn constellation_helpers(&self, rec: &Map<String, Value>) -> Vec<String> {
        rec.get("members").and_then(Value::as_object).into_iter().flatten()
            .filter_map(|(_, m)| m.get("helper").and_then(Value::as_str).map(str::to_string)).collect()
    }

    /// What its members have spent.
    fn constellation_cost(&self, id: &str) -> f64 {
        self.helper_book().recs.values()
            .filter(|h| s(h, "constellation") == Some(id))
            .filter_map(|h| h.get("cost").and_then(Value::as_f64))
            .sum()
    }

    /// POST /api/constellation/stop {id, why?}: every member stopped, queued
    /// requests to them cancelled, a flow's next step never started. A led
    /// constellation's lead session stays open for the person.
    pub(super) fn constellation_stop(&self, p: &Map<String, Value>) -> Value {
        let id = p.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let why = p.get("why").and_then(Value::as_str).filter(|w| !w.is_empty()).unwrap_or("stopped on request").to_string();
        let rec = {
            let mut book = self.constellation_book();
            let Some(r) = book.get_mut(&id) else { return json!({"ok": false, "error": "no such constellation"}) };
            if cn::is_final(s(r, "state").unwrap_or("")) {
                return json!({"ok": true, "already": r.get("state")});
            }
            r.insert("stop_requested".into(), json!(true));
            r.clone()
        };
        for h in self.constellation_helpers(&rec) {
            let mut q = Map::new();
            q.insert("id".into(), json!(h));
            q.insert("why".into(), json!("its constellation was stopped"));
            self.helper_stop(&q);
        }
        self.requests_cancel_constellation(&id, &why);
        if s(&rec, "mode") == Some("led") {
            self.constellation_end(&id, "stopped", Some(why));
        }
        json!({"ok": true, "stopping": id})
    }

    /// A led constellation is over: its record, an event.
    fn constellation_end(&self, id: &str, state: &str, why: Option<String>) {
        let cost = self.constellation_cost(id);
        let Some(rec) = self.constellation_update(id, json!({"state": state, "error": why, "ended_at": Self::now(), "cost": cost,
                                                              "stop_requested": null})) else { return };
        self.store.add_event_json(json!({"kind": "constellation_done", "session_id": rec.get("lead_session").or(rec.get("parent")),
            "summary": format!("Constellation {id} ({}) {state}", s(&rec, "name").unwrap_or("")), "constellation": id, "cost": cost}));
    }

    /// Every sweep: a led constellation whose lead session has gone is
    /// ended; one past its budget is stopped.
    pub(super) fn constellations_sweep(&self) {
        let open: Vec<Map<String, Value>> = self.constellation_book().values()
            .filter(|r| !cn::is_final(s(r, "state").unwrap_or(""))).cloned().collect();
        if open.is_empty() {
            return;
        }
        let now = Self::now();
        let rows = self.sessions(5.0);
        for r in open {
            let id = s(&r, "id").unwrap_or_default().to_string();
            if let Some(budget) = r.get("budget_usd").and_then(Value::as_f64) {
                let cost = self.constellation_cost(&id);
                if cost > budget {
                    // Said before the stop: a flow's thread ends it as stopped,
                    // and its finish keeps this.
                    self.constellation_update(&id, json!({"over_budget": true}));
                    let mut p = Map::new();
                    p.insert("id".into(), json!(id));
                    p.insert("why".into(), json!(format!("over its {} budget ({} spent)", hp::money(budget), hp::money(cost))));
                    self.constellation_stop(&p);
                    self.constellation_update(&id, json!({"state": "over_budget"}));
                    if let Some(lead) = s(&r, "lead_session") {
                        let note = format!("[Imperatorium constellation {id} \u{b7} stopped over its budget]\nIts members spent {}, over the {} the file allows. \
                                            They have been stopped; tell the person.", hp::money(cost), hp::money(budget));
                        self.enqueue(&self.store, lead, &note, false);
                    }
                    continue;
                }
            }
            if s(&r, "mode") != Some("led") {
                continue;
            }
            let Some(lead) = s(&r, "lead_session") else { continue };
            let listed = rows.iter().any(|x| s(x, "sessionId") == Some(lead) || s(x, "key") == Some(lead));
            let seen = r.get("lead_seen").and_then(Value::as_bool) == Some(true);
            if listed && !seen {
                self.constellation_update(&id, json!({"lead_seen": true}));
            } else if !listed && (seen || now - r.get("started_at").and_then(Value::as_f64).unwrap_or(now) > LEAD_GRACE_S) {
                let why = if seen { "its lead session ended" } else { "its lead session never showed up" };
                for h in self.constellation_helpers(&r) {
                    let mut q = Map::new();
                    q.insert("id".into(), json!(h));
                    q.insert("why".into(), json!(why));
                    self.helper_stop(&q);
                    self.helper_update_saved(&h, json!({"serve": false}));
                }
                self.requests_cancel_constellation(&id, why);
                self.constellation_end(&id, "ended", Some(why.into()));
            }
        }
    }

    // -- a flow ---------------------------------------------------------------------

    fn constellation_stopping(&self, id: &str) -> bool {
        self.constellation_book().get(id).is_some_and(|r| truthy(r.get("stop_requested")))
    }

    fn constellation_step(&self, id: &str, step: Value) {
        let rec = {
            let mut book = self.constellation_book();
            let Some(r) = book.get_mut(id) else { return };
            if let Some(Value::Array(steps)) = r.get_mut("steps") {
                steps.push(step);
            }
            r.clone()
        };
        self.constellation_save(&rec);
        self.invalidate();
    }

    /// One turn of a flow's member: its first starts its Helper, later ones
    /// resume it. Attachments are read in the constellation's folder.
    fn constellation_turn(&self, store: &crate::store::Store, id: &str, member: &str, brief: &str, attach: &[String]) -> Result<String, String> {
        let rec = self.constellation_book().get(id).cloned().ok_or("lost its record")?;
        let start = s(&rec, "start").unwrap_or("HEAD").to_string();
        let asked: Vec<Value> = attach.iter().map(|a| if a == "diff:start" { json!(format!("diff:{start}")) } else { json!(a) }).collect();
        let list = hp::parse_attach(Some(&Value::Array(asked)))?;
        let parts = self.helper_attachments(&list, s(&rec, "parent"), s(&rec, "cwd").unwrap_or(""), false)?;
        let text = hp::compose_brief(brief, &parts);
        let existing = rec.get("members").and_then(|m| m.get(member)).and_then(|m| m.get("helper")).and_then(Value::as_str).map(str::to_string);
        match existing {
            Some(h) => {
                let mut p = Map::new();
                p.insert("id".into(), json!(h));
                p.insert("text".into(), json!(text));
                let sent = self.helper_send(store, &p);
                if sent.get("ok") != Some(&json!(true)) {
                    return Err(sent.get("error").map(crate::pyish::py_str).unwrap_or_else(|| "it could not take another turn".into()));
                }
                Ok(h)
            }
            None => self.constellation_member_start(store, id, member, &text, None),
        }
    }

    /// Wait for a member's turn to end, a slice at a time, minding the stop.
    fn constellation_wait(&self, id: &str, hid: &str) -> Map<String, Value> {
        loop {
            if self.constellation_stopping(id) {
                let mut p = Map::new();
                p.insert("id".into(), json!(hid));
                p.insert("why".into(), json!("its constellation was stopped"));
                self.helper_stop(&p);
            }
            let got = self.helper_get(hid, WAIT_SLICE);
            let state = got["state"].as_str().unwrap_or("");
            if hp::is_final(state) || got.get("ok") == Some(&json!(false)) {
                return got.as_object().cloned().unwrap_or_default();
            }
        }
    }

    /// Several members' turns at once: (member, Helper, its end) each.
    fn constellation_together(&self, store: &crate::store::Store, id: &str, turns: &[(String, String, Vec<String>)])
                              -> Result<Vec<Turned>, Ended> {
        let mut started = Vec::new();
        for (member, brief, attach) in turns {
            match self.constellation_turn(store, id, member, brief, attach) {
                Ok(h) => started.push((member.clone(), h)),
                Err(e) => {
                    for (_, h) in &started {
                        let mut p = Map::new();
                        p.insert("id".into(), json!(h));
                        self.helper_stop(&p);
                    }
                    return Err(("failed".into(), Some(format!("{member} did not start: {e}"))));
                }
            }
        }
        let mut out = Vec::new();
        for (member, h) in started {
            let end = self.constellation_wait(id, &h);
            out.push((member, h, end));
        }
        Ok(out)
    }

    /// The flow itself: (its outcome, why).
    fn constellation_flow(&self, store: &crate::store::Store, id: &str, spec: &cn::Spec) -> (String, Option<String>) {
        let Some(rec) = self.constellation_book().get(id).cloned() else {
            return ("failed".into(), Some("lost its record".into()));
        };
        let mut vars = rec.get("vars").and_then(Value::as_object).cloned().unwrap_or_default();
        let task = s(&rec, "task").unwrap_or("").to_string();
        let run_in = s(&rec, "cwd").unwrap_or("").to_string();
        let ended = |end: &Map<String, Value>, who: &str| -> Option<(String, Option<String>)> {
            match s(end, "state") {
                Some("done") => None,
                Some("stopped") => Some(("stopped".into(), Some(format!("{who} was stopped")))),
                Some("over_budget") => Some(("over_budget".into(), s(end, "error").map(|e| format!("{who}: {e}")))),
                other => Some(("failed".into(), Some(format!("{who} {}: {}", other.unwrap_or("ended"), s(end, "error").unwrap_or("no answer"))))),
            }
        };
        let stopped = |me: &Self| me.constellation_stopping(id).then(|| ("stopped".to_string(), Some("stopped on request".to_string())));
        let mut first = true;
        let mut outcome = "done".to_string();
        for (n, node) in spec.flow.iter().enumerate() {
            if let Some(e) = stopped(self) {
                return e;
            }
            match node {
                cn::Node::Step(st) => {
                    let brief = cn::step_prompt(st, &vars, first);
                    let got = match self.constellation_together(store, id, &[(st.member.clone(), brief, st.attach.clone())]) {
                        Ok(g) => g,
                        Err(e) => return e,
                    };
                    let (member, h, end) = &got[0];
                    self.constellation_step(id, json!({"kind": "step", "n": n + 1, "member": member, "helper": h, "state": end.get("state"), "answer": cn_answer(end), "at": Self::now()}));
                    if let Some(e) = stopped(self).or_else(|| ended(end, member)) {
                        return e;
                    }
                    let answer = s(end, "answer").unwrap_or("").to_string();
                    vars.insert(format!("{member}.output"), json!(answer));
                    vars.insert("previous.output".into(), json!(answer));
                    self.constellation_update(id, json!({"last_output": answer}));
                    outcome = "done".into();
                }
                cn::Node::Parallel(steps) => {
                    let turns: Vec<(String, String, Vec<String>)> = steps.iter()
                        .map(|st| (st.member.clone(), cn::step_prompt(st, &vars, first), st.attach.clone())).collect();
                    let got = match self.constellation_together(store, id, &turns) {
                        Ok(g) => g,
                        Err(e) => return e,
                    };
                    let mut joined = Vec::new();
                    for (member, h, end) in &got {
                        self.constellation_step(id, json!({"kind": "parallel", "n": n + 1, "member": member, "helper": h, "state": end.get("state"), "answer": cn_answer(end), "at": Self::now()}));
                    }
                    for (member, _, end) in &got {
                        if let Some(e) = stopped(self).or_else(|| ended(end, member)) {
                            return e;
                        }
                        let answer = s(end, "answer").unwrap_or("").to_string();
                        vars.insert(format!("{member}.output"), json!(answer));
                        joined.push(format!("<output from=\"{member}\">\n{}\n</output>", answer.trim()));
                    }
                    let all = joined.join("\n\n");
                    vars.insert("previous.output".into(), json!(all));
                    self.constellation_update(id, json!({"last_output": all}));
                    outcome = "done".into();
                }
                cn::Node::ReviewLoop(l) => {
                    match self.constellation_review_loop(store, id, l, &task, &run_in, &mut vars) {
                        Ok(state) if state == "approved" => outcome = state,
                        Ok(state) => return (state, None),
                        Err(e) => return e,
                    }
                }
            }
            first = false;
        }
        (outcome, None)
    }

    /// A review loop: the check, every reviewer at once on the change since
    /// the constellation started, the fixer on their findings, in rounds.
    fn constellation_review_loop(&self, store: &crate::store::Store, id: &str, l: &cn::Loop, task: &str, run_in: &str,
                                 vars: &mut Map<String, Value>) -> Result<String, (String, Option<String>)> {
        let ended = |end: &Map<String, Value>, who: &str| -> Option<(String, Option<String>)> {
            match s(end, "state") {
                Some("done") => None,
                Some("stopped") => Some(("stopped".into(), Some(format!("{who} was stopped")))),
                other => Some(("failed".into(), Some(format!("{who} {}: {}", other.unwrap_or("ended"), s(end, "error").unwrap_or("no answer"))))),
            }
        };
        let check = match l.check.as_deref() {
            Some("project") => {
                let main = self.constellation_book().get(id).and_then(|r| s(r, "main").or(s(r, "project")).map(str::to_string));
                rl::check_for(get(&self.config(), "relay.checks"), run_in, main.as_deref())
            }
            Some(c) => Some(c.to_string()),
            None => None,
        };
        let mut account = vars.get(&format!("{}.output", l.fixer)).and_then(Value::as_str)
            .or(vars.get("previous.output").and_then(Value::as_str)).unwrap_or("").to_string();
        let mut earlier: Option<(String, String)> = None;
        let labels: Vec<String> = l.reviewers.clone();
        for round in 1..=l.rounds {
            if self.constellation_stopping(id) {
                return Err(("stopped".into(), Some("stopped on request".into())));
            }
            self.constellation_update(id, json!({"round": round}));
            let mut check_text = None;
            if let Some(cmd) = &check {
                let (ok, out) = Self::relay_check(cmd, run_in);
                self.constellation_step(id, json!({"kind": "check", "round": round, "ok": ok, "at": Self::now()}));
                let _ = std::fs::write(self.constellations_dir().join(id).join(format!("check-{round}.log")), &out);
                if !ok {
                    if round == l.rounds {
                        self.constellation_update(id, json!({"last_review": format!("the check still fails:\n{out}")}));
                        return Ok("unresolved".into());
                    }
                    let got = self.constellation_together(store, id, &[(l.fixer.clone(),
                        rl::fix_brief("the project's check", "The check failed; see below.", Some(&out)), vec![])])?;
                    let (_, h, end) = &got[0];
                    self.constellation_step(id, json!({"kind": "fix", "round": round, "after": "check", "member": l.fixer, "helper": h,
                                                       "state": end.get("state"), "answer": cn_answer(end), "at": Self::now()}));
                    if let Some(e) = ended(end, &l.fixer) {
                        return Err(e);
                    }
                    account = s(end, "answer").unwrap_or("").to_string();
                    continue;
                }
                check_text = Some(out);
            }
            let earlier_ref = earlier.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            let brief = rl::review_brief(task, &account, check_text.as_deref(), earlier_ref);
            let turns: Vec<(String, String, Vec<String>)> = l.reviewers.iter()
                .map(|r| (r.clone(), brief.clone(), vec!["diff:start".to_string()])).collect();
            let got = self.constellation_together(store, id, &turns)?;
            let mut reviews = Vec::new();
            let mut approved = true;
            for (member, h, end) in &got {
                if let Some(e) = ended(end, member) {
                    return Err(e);
                }
                let text = s(end, "answer").unwrap_or("").to_string();
                let yes = rl::verdict(&text).unwrap_or(false);
                approved &= yes;
                self.constellation_step(id, json!({"kind": "review", "round": round, "member": member, "helper": h, "approved": yes,
                                                   "verdict_given": rl::verdict(&text).is_some(), "answer": cn_answer(end), "at": Self::now()}));
                vars.insert(format!("{member}.output"), json!(text));
                reviews.push((member.clone(), text));
            }
            let review = rl::merge_reviews(&reviews);
            let _ = std::fs::write(self.constellations_dir().join(id).join(format!("review-{round}.md")), &review);
            self.constellation_update(id, json!({"last_review": review}));
            vars.insert("previous.output".into(), json!(review));
            if approved {
                return Ok("approved".into());
            }
            if round == l.rounds {
                return Ok("unresolved".into());
            }
            let got = self.constellation_together(store, id, &[(l.fixer.clone(), rl::fix_brief(&labels.join(" and "), &review, None), vec![])])?;
            let (_, h, end) = &got[0];
            self.constellation_step(id, json!({"kind": "fix", "round": round, "member": l.fixer, "helper": h, "state": end.get("state"), "answer": cn_answer(end), "at": Self::now()}));
            if let Some(e) = ended(end, &l.fixer) {
                return Err(e);
            }
            let answer = s(end, "answer").unwrap_or("").to_string();
            vars.insert(format!("{}.output", l.fixer), json!(answer));
            earlier = Some((review, answer.clone()));
            account = answer;
        }
        Ok("unresolved".into())
    }

    /// A flow is over: its cost, the record, an event, and the outcome
    /// queued into the session that started it.
    fn constellation_finish(&self, store: &crate::store::Store, id: &str, (state, why): (String, Option<String>)) {
        let cost = self.constellation_cost(id);
        let over = self.constellation_book().get(id).is_some_and(|r| truthy(r.get("over_budget")));
        let (state, why) = if over && state == "stopped" {
            ("over_budget".to_string(), Some(format!("its members spent {}, over its budget", hp::money(cost))))
        } else {
            (state, why)
        };
        let Some(rec) = self.constellation_update(id, json!({"state": state, "error": why, "ended_at": Self::now(), "cost": cost,
                                                              "stop_requested": null})) else { return };
        store.add_event_json(json!({"kind": "constellation_done", "session_id": rec.get("parent"),
            "summary": format!("Constellation {id} ({}) {state}", s(&rec, "name").unwrap_or("")), "constellation": id, "cost": cost}));
        if let Some(parent) = s(&rec, "parent_key").or(s(&rec, "parent")).filter(|_| state != "stopped") {
            let sent = self.enqueue(store, parent, &cn::outcome_note(&rec), false);
            let how = if sent.get("ok") == Some(&json!(true)) { json!("queued") } else { json!("failed") };
            self.constellation_update(id, json!({"delivered": how}));
        }
    }

    // -- reading --------------------------------------------------------------------

    /// GET /api/constellation?id=: one, without its members' instructions.
    pub(super) fn constellation_get(&self, id: &str) -> Value {
        // Cloned first: the book is not held while the Helpers are read.
        let rec = self.constellation_book().get(id).cloned();
        match rec {
            Some(r) => {
                let mut out = Value::Object(r);
                Self::constellation_public(&mut out);
                self.constellation_live(&mut out);
                out["ok"] = json!(true);
                out
            }
            None => json!({"ok": false, "error": "no such constellation"}),
        }
    }

    /// GET /api/constellations: the newest first.
    pub(super) fn constellation_list(&self) -> Value {
        let recs: Vec<Map<String, Value>> = self.constellation_book().values().rev().cloned().collect();
        let list: Vec<Value> = recs.into_iter().map(|r| {
            let mut v = Value::Object(r);
            Self::constellation_public(&mut v);
            self.constellation_live(&mut v);
            if let Some(Value::String(t)) = v.get_mut("last_review") {
                *t = crate::pyish::take(t, 300);
            }
            if let Some(Value::String(t)) = v.get_mut("last_output") {
                *t = crate::pyish::take(t, 300);
            }
            // The answers are read one constellation at a time (GET ?id=).
            Self::without_answers(&mut v);
            v
        }).collect();
        json!({"ok": true, "constellations": list})
    }

    /// A member's role text is long and the same every turn: left out.
    fn constellation_public(v: &mut Value) {
        if let Some(members) = v.get_mut("members").and_then(Value::as_object_mut) {
            for (_, m) in members.iter_mut() {
                if let Some(o) = m.as_object_mut() {
                    o.remove("role");
                }
            }
        }
    }

    /// Its steps (this run's and the runs before) without the answers.
    fn without_answers(v: &mut Value) {
        let strip = |steps: Option<&mut Value>| {
            for st in steps.and_then(Value::as_array_mut).into_iter().flatten() {
                if let Some(o) = st.as_object_mut() {
                    o.remove("answer");
                }
            }
        };
        strip(v.get_mut("steps"));
        for r in v.get_mut("runs").and_then(Value::as_array_mut).into_iter().flatten() {
            strip(r.get_mut("steps"));
            if let Some(o) = r.as_object_mut() {
                o.remove("last_output");
                o.remove("last_review");
            }
        }
    }

    /// Each member's Helper as it is now: its state and cost.
    fn constellation_live(&self, v: &mut Value) {
        let book = self.helper_book();
        if let Some(members) = v.get_mut("members").and_then(Value::as_object_mut) {
            for (_, m) in members.iter_mut() {
                let Some(h) = m.get("helper").and_then(Value::as_str).and_then(|h| book.recs.get(h)) else { continue };
                m["state"] = h.get("state").cloned().unwrap_or(Value::Null);
                m["cost"] = h.get("cost").cloned().unwrap_or(Value::Null);
                m["turns"] = h.get("turns").cloned().unwrap_or(Value::Null);
                // Its conversation, to read when it is over (the window).
                m["session"] = h.get("session_id").cloned().unwrap_or(Value::Null);
            }
        }
        if v.get("cost").is_none_or(Value::is_null) {
            let id = v.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let cost: f64 = book.recs.values().filter(|h| s(h, "constellation") == Some(id.as_str()))
                .filter_map(|h| h.get("cost").and_then(Value::as_f64)).sum();
            v["cost"] = json!(cost);
        }
    }

    /// POST /api/constellation/new {cwd?, template?, home?, force?}: the
    /// built-in templates written into the project's (or the person's)
    /// constellation folder, to edit. An existing file is left alone.
    pub(super) fn constellation_new(&self, p: &Map<String, Value>) -> Value {
        let home = p.get("home").and_then(Value::as_bool) == Some(true);
        let dir = if home {
            paths::config_home(self.home.as_deref()).join(cn::HOME_DIR)
        } else {
            let Some(cwd) = self.constellation_cwd(p) else { return json!({"ok": false, "error": "no folder (cwd)"}) };
            std::path::Path::new(&cwd).join(cn::PROJECT_DIR)
        };
        let want = p.get("template").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty());
        let chosen: Vec<&(&str, &str)> = cn::TEMPLATES.iter().filter(|(n, _)| want.is_none_or(|w| w == *n)).collect();
        if chosen.is_empty() {
            return json!({"ok": false, "error": format!("no template called {:?}; there are {}", want.unwrap_or(""),
                                                       cn::TEMPLATES.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", "))});
        }
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return json!({"ok": false, "error": format!("{}: {e}", dir.display())});
        }
        let (mut written, mut kept) = (Vec::new(), Vec::new());
        for (name, text) in chosen {
            let f = dir.join(format!("{name}.yaml"));
            if f.exists() {
                kept.push(f.to_string_lossy().into_owned());
                continue;
            }
            match std::fs::write(&f, text) {
                Ok(()) => written.push(f.to_string_lossy().into_owned()),
                Err(e) => return json!({"ok": false, "error": format!("{}: {e}", f.display())}),
            }
        }
        json!({"ok": true, "dir": dir.to_string_lossy(), "written": written, "kept": kept})
    }
}
