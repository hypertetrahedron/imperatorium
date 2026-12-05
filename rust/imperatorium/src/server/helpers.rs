//! Helpers in the dispatcher (crate::helpers): start one for a session, run
//! it as a print-mode Claude Code process on the model's own provider,
//! keep it to its budget, and hand its answer back - to a caller waiting on
//! it, or queued into the parent session, where it starts a turn.
//!
//! Each Helper is kept as `<state>/helpers/<id>/helper.json` beside its
//! brief, its answer and the run's output, and in memory for the API.

use super::*;
use crate::helpers::{self as hp, Attach, Candidate, Resolved};
use crate::providers as prov;

/// Helpers kept in memory and listed (the newest).
const KEEP: usize = 200;
/// How often a running Helper's cost is checked against its budget.
const COST_EVERY_S: f64 = 5.0;
/// Fields that stay in memory, never in helper.json or an answer.
const PRIVATE: &[&str] = &["stop_requested"];

#[derive(Default)]
pub(super) struct Book {
    pub(super) recs: indexmap::IndexMap<String, Map<String, Value>>,
    /// Callers blocked in a wait, per Helper: when one finishes with a
    /// caller waiting, that caller takes the answer and nothing is queued.
    waiters: HashMap<String, usize>,
    /// Bumped when the waiting callers let go (their tool call was
    /// cancelled): they return at once, and the answer is queued instead.
    released: HashMap<String, u64>,
    loaded: bool,
}

#[derive(Default)]
pub(super) struct Helpers {
    book: Mutex<Book>,
    changed: std::sync::Condvar,
    /// Relays (relay.rs): id -> record, the newest last.
    pub(super) relays: Mutex<indexmap::IndexMap<String, Map<String, Value>>>,
    pub(super) relays_loaded: std::sync::atomic::AtomicBool,
    /// What Stop all stopped, per session key, by task id (stopall.rs).
    pub(super) stopped_tasks: Mutex<HashMap<String, Vec<String>>>,
}

fn s<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str).filter(|v| !v.is_empty())
}

fn public(rec: &Map<String, Value>, with_answer: bool) -> Value {
    let mut out = rec.clone();
    for k in PRIVATE {
        out.remove(*k);
    }
    if !with_answer {
        if let Some(a) = out.remove("answer").and_then(|a| a.as_str().map(str::to_string)) {
            out.insert("answer_preview".into(), json!(crate::pyish::take(&a, 300)));
        }
    }
    Value::Object(out)
}

impl Shared {
    fn helpers_dir(&self) -> PathBuf {
        self.state_dir().join("helpers")
    }

    /// A limit from config.json: a positive number, or none (the default).
    fn helper_limit(&self, key: &str) -> Option<f64> {
        get(&self.config(), key).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0)
    }

    /// On unless config.json says `helpers.enabled: false` (user decision,
    /// 2026-12-04).
    pub(super) fn helpers_enabled(&self) -> bool {
        get(&self.config(), "helpers.enabled").and_then(Value::as_bool).unwrap_or(true)
    }

    /// The book, read from disk the first time: Helpers that were running
    /// when the dispatcher stopped are failed, since nothing watches them.
    pub(super) fn helper_book(&self) -> std::sync::MutexGuard<'_, Book> {
        let mut b = self.helpers.book.lk();
        if !b.loaded {
            b.loaded = true;
            let mut found: Vec<Map<String, Value>> = std::fs::read_dir(self.helpers_dir())
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| std::fs::read_to_string(e.path().join("helper.json")).ok())
                .filter_map(|t| serde_json::from_str::<Value>(&t).ok())
                .filter_map(|v| v.as_object().cloned())
                .filter(|m| s(m, "id").is_some_and(hp::valid_id))
                .collect();
            found.sort_by(|a, b| {
                let at = |m: &Map<String, Value>| m.get("started_at").and_then(Value::as_f64).unwrap_or(0.0);
                at(a).total_cmp(&at(b))
            });
            for mut m in found.into_iter().rev().take(KEEP).rev() {
                if !hp::is_final(s(&m, "state").unwrap_or("")) {
                    m.insert("state".into(), json!("failed"));
                    m.insert("error".into(), json!("the dispatcher restarted while it ran"));
                    self.save_helper(&m);
                }
                let id = s(&m, "id").unwrap_or_default().to_string();
                b.recs.insert(id, m);
            }
        }
        b
    }

    fn save_helper(&self, rec: &Map<String, Value>) {
        let Some(id) = s(rec, "id").filter(|i| hp::valid_id(i)) else { return };
        let dir = self.helpers_dir().join(id);
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        if let Ok(text) = serde_json::to_string_pretty(&public(rec, true)) {
            let _ = crate::paths::write_atomic(&dir.join("helper.json"), text.as_bytes());
        }
    }

    /// Every model a Helper can run on: the login's, and each enabled
    /// profile's whole cached list (not only the models picked in Settings).
    pub(super) fn helper_candidates(&self) -> Vec<Candidate> {
        let mut all = hp::login_candidates(self.catalog.get().as_ref());
        if all.is_empty() {
            all = hp::login_fallback();
        }
        let home = self.key_home();
        for p in self.profiles().into_iter().filter(|p| p.enabled && prov::has_key(&home, &p.name)) {
            let (models, _) = prov::cached_models(&self.state_dir(), &p.name);
            let list: Vec<(String, String)> = models.iter().map(|m| (m.id.clone(), m.name.clone())).collect();
            all.extend(hp::profile_candidates(&p.name, &p.label, &list, &p.models));
        }
        all
    }

    /// The session that asked: by its process (stable across /clear), else
    /// by its session id.
    pub(super) fn helper_parent(&self, p: &Map<String, Value>) -> Option<Row> {
        let rows = self.sessions(2.0);
        let num = |v: &Value| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()));
        // The MCP server's own ancestors (nearest first): one of them is
        // the claude process that started it.
        let pids: Vec<u64> = p.get("parent_pid").and_then(num).into_iter()
            .chain(p.get("parent_pids").and_then(Value::as_array).into_iter().flatten().filter_map(num))
            .collect();
        for pid in pids {
            if let Some(r) = rows.iter().find(|r| r.get("pid").and_then(Value::as_u64) == Some(pid) && !truthy(r.get("remote"))) {
                return Some(r.clone());
            }
        }
        let sid = p.get("parent").and_then(Value::as_str).filter(|s| !s.is_empty())?;
        rows.iter()
            .find(|r| r.get("sessionId").and_then(Value::as_str) == Some(sid) || r.get("key").and_then(Value::as_str) == Some(sid))
            .cloned()
    }

    /// Where Claude Code writes plan files (`plansDirectory`, else
    /// `~/.claude/plans`).
    fn plans_dir(&self) -> PathBuf {
        let home = crate::paths::claude_home();
        let set = std::fs::read_to_string(home.join("settings.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v["plansDirectory"].as_str().map(str::to_string))
            .filter(|d| !d.trim().is_empty());
        match set {
            Some(d) if std::path::Path::new(&d).is_absolute() => PathBuf::from(d),
            Some(d) => home.join(d),
            None => home.join("plans"),
        }
    }

    fn last_plan_of(&self, sid: &str) -> Option<String> {
        if let Some(path) = crate::sessionstat::transcript_path(sid) {
            let (tail, _, _) = crate::taskout::tail(std::path::Path::new(&path), 512 * 1024);
            if let Some(slug) = hp::plan_slug(&tail) {
                if let Ok(text) = std::fs::read_to_string(self.plans_dir().join(format!("{slug}.md"))) {
                    if !text.trim().is_empty() {
                        return Some(text);
                    }
                }
            }
        }
        match crate::sessions::chain_json(sid) {
            Ok(Value::Array(chain)) => hp::last_plan(&chain),
            _ => None,
        }
    }

    /// Each asked-for attachment as (title, text), or why one cannot be had.
    fn helper_attachments(&self, list: &[Attach], parent: Option<&str>, cwd: &str, mid_turn: bool) -> Result<Vec<(String, String)>, String> {
        let mut out = Vec::new();
        let need = |what: &str| format!("{what} needs the asking session, and none was found");
        for a in list {
            match a {
                Attach::LastPlan => {
                    let sid = parent.ok_or_else(|| need("last_plan"))?;
                    let plan = self.last_plan_of(sid).ok_or(
                        "this conversation has no plan (none was written in plan mode): put it in the brief, or attach last_reply")?;
                    out.push(("the plan".to_string(), plan));
                }
                Attach::LastReply | Attach::Turns(_) => {
                    let sid = parent.ok_or_else(|| need("last_reply and turns"))?;
                    let conv = self.conversation(sid)?;
                    let got = match a {
                        Attach::LastReply => hp::last_reply(&conv.raw, mid_turn).map(|t| ("the last reply".to_string(), t)),
                        Attach::Turns(n) => hp::last_turns(&conv.raw, *n, mid_turn).map(|t| (format!("the last {n} turns"), t)),
                        _ => None,
                    };
                    out.push(got.ok_or("the conversation has no earlier reply to attach")?);
                }
                Attach::Files(files) => {
                    for f in files {
                        let path = std::path::Path::new(cwd).join(f);
                        let meta = std::fs::metadata(&path).map_err(|e| format!("{f}: {e}"))?;
                        if meta.len() > 400_000 {
                            return Err(format!("{f} is {} KB; attach a smaller file or let the Helper read it", meta.len() / 1024));
                        }
                        let text = std::fs::read(&path).map_err(|e| format!("{f}: {e}"))?;
                        out.push((f.clone(), String::from_utf8_lossy(&text).into_owned()));
                    }
                }
                // Not text: the Helper starts on a copy (helper_start).
                Attach::Fork => {}
                Attach::Diff(base) => {
                    if !crate::changes::is_repo(cwd) {
                        return Err(format!("{cwd} is not a git repository, so there is no diff"));
                    }
                    let diff = crate::changes::git(cwd, &["diff", "--no-color", base.as_str(), "--"], true)?;
                    let untracked = crate::changes::git(cwd, &["ls-files", "--others", "--exclude-standard"], false).unwrap_or_default();
                    let mut text = if diff.trim().is_empty() { format!("(no changes against {base})") } else { diff };
                    if !untracked.trim().is_empty() {
                        text.push_str(&format!("\n\nNew files not yet added to git (read them if they matter):\n{}", untracked.trim()));
                    }
                    out.push((format!("git diff {base}"), text));
                }
            }
        }
        Ok(out)
    }

    /// Today's spend by the Helpers one session started.
    fn helper_spent_today(&self, parent: &str) -> f64 {
        let today = crate::paths::local_date(Self::now());
        self.helper_book()
            .recs
            .values()
            .filter(|r| s(r, "parent") == Some(parent))
            .filter(|r| r.get("started_at").and_then(Value::as_f64).is_some_and(|t| crate::paths::local_date(t) == today))
            .filter_map(|r| r.get("cost").and_then(Value::as_f64))
            .sum()
    }

    /// POST /api/helper: start one. {model, brief, provider?, attach?,
    /// access?, where?, outlive?, cwd?, title?, budget?, parent?,
    /// parent_pid(s)?, depth?, mid_turn?}. Answers at once with its id; the
    /// run goes on in a thread.
    pub(super) fn helper_start(&self, store: &crate::store::Store, p: &Map<String, Value>) -> Value {
        let fail = |e: String| json!({"ok": false, "error": e});
        if !self.helpers_enabled() {
            return fail("Helpers are turned off (config.json helpers.enabled)".into());
        }
        let depth = p.get("depth").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0);
        let nesting = get(&self.config(), "helpers.nesting").and_then(Value::as_bool).unwrap_or(false);
        if depth >= 1 && !nesting {
            return fail("a Helper cannot start Helpers of its own".into());
        }
        let brief = p.get("brief").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if brief.is_empty() {
            return fail("say what the Helper should do (brief)".into());
        }
        let access = p.get("access").and_then(Value::as_str).filter(|a| !a.is_empty()).unwrap_or("read");
        if !hp::ACCESS.contains(&access) {
            return fail(format!("access is one of {}", hp::ACCESS.join(", ")));
        }
        // Where it works: a Helper that writes gets a worktree of its own
        // unless asked to work in the session's folder, so two models never
        // edit one checkout at once.
        let where_ = p.get("where").and_then(Value::as_str).filter(|w| !w.is_empty())
            .unwrap_or(if access == "write" { "worktree" } else { "here" });
        if !["here", "worktree"].contains(&where_) {
            return fail("where is here or worktree".into());
        }
        let attach = match hp::parse_attach(p.get("attach")) {
            Ok(a) => a,
            Err(e) => return fail(e),
        };
        let fork = attach.contains(&Attach::Fork);
        let parent = self.helper_parent(p);
        let parent_sid = parent.as_ref().and_then(|r| r.get("sessionId").and_then(Value::as_str)).map(str::to_string);
        if let Some(ps) = &parent_sid {
            let is_helper = self.helper_book().recs.values().any(|r| s(r, "session_id") == Some(ps.as_str()));
            if is_helper && !nesting {
                return fail("a Helper cannot start Helpers of its own".into());
            }
        }
        // The folder: as asked, else the asking session's, else where the
        // asker runs (`fallback_cwd`: the MCP server's own folder).
        let text_of = |k: &str| p.get(k).and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_string);
        let cwd = text_of("cwd")
            .or_else(|| parent.as_ref().and_then(|r| r.get("cwd").and_then(Value::as_str)).map(str::to_string))
            .or_else(|| text_of("fallback_cwd"))
            .unwrap_or_default();
        if cwd.is_empty() || !std::path::Path::new(&cwd).is_dir() {
            return fail(format!("not a folder to run in: {cwd:?}"));
        }
        // The model.
        let asked = p.get("model").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let provider = p.get("provider").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let all = self.helper_candidates();
        let chosen = match hp::resolve(&asked, provider, &all) {
            Resolved::One(c) => c,
            Resolved::Many(m) => return json!({"ok": false, "error": hp::ambiguity(&asked, &m),
                                               "candidates": m.iter().map(Candidate::to_json).collect::<Vec<_>>()}),
            Resolved::None => {
                let hint = if all.iter().any(|c| c.provider.is_some()) { "" }
                           else { " (no provider has a key yet, so only Claude's own models are on offer: Settings > Providers)" };
                return fail(format!("no model called {asked:?}{hint}"));
            }
        };
        let settings = match &chosen.provider {
            Some(name) => match self.profile_settings(name) {
                Ok(path) => Some(path),
                Err(e) => return fail(e),
            },
            None => None,
        };
        // The limits: each only when the person set it (none by default).
        let asked_budget = p.get("budget").and_then(Value::as_f64).filter(|b| b.is_finite() && *b > 0.0)
            .or_else(|| self.helper_limit("helpers.budget_usd"));
        let budget = match (asked_budget, self.helper_limit("helpers.max_budget_usd")) {
            (Some(b), Some(most)) => Some(b.min(most)),
            (None, Some(most)) => Some(most),
            (b, None) => b,
        };
        if let Some(most) = self.helper_limit("helpers.max_running") {
            let running = self.helper_book().recs.values().filter(|r| !hp::is_final(s(r, "state").unwrap_or(""))).count();
            if running as f64 >= most.floor().max(1.0) {
                return fail(format!("{running} Helpers are running already (the most at once is {most}, config.json helpers.max_running); wait for one"));
            }
        }
        if let (Some(ps), Some(daily)) = (&parent_sid, self.helper_limit("helpers.daily_usd")) {
            let spent = self.helper_spent_today(ps);
            if spent + budget.unwrap_or(0.0) > daily + 1e-9 || spent >= daily {
                return fail(format!("this session's Helpers have spent {} today; the daily limit is {} (config.json helpers.daily_usd)",
                                    hp::money(spent), hp::money(daily)));
            }
        }
        let mid_turn = p.get("mid_turn").and_then(Value::as_bool).unwrap_or(false);
        let parts = match self.helper_attachments(&attach, parent_sid.as_deref(), &cwd, mid_turn) {
            Ok(x) => x,
            Err(e) => return fail(e),
        };
        // `fork`: the Helper starts on a copy of the conversation, cut at the
        // asker's last finished turn when it is in a turn now (the turn that
        // asks has a tool call with no answer yet).
        let fork_from = if fork {
            let Some(ps) = parent_sid.clone() else {
                return fail("fork needs the asking session, and none was found".into());
            };
            let text = crate::sessionstat::transcript_path(&ps).and_then(|t| std::fs::read_to_string(t).ok()).unwrap_or_default();
            if text.is_empty() {
                return fail("the asking session has no conversation to fork yet".into());
            }
            // Some providers' tool-call ids are refused by Anthropic's API
            // (docs/openrouter-spike.md): a running session's transcript is
            // not rewritten, so such a conversation cannot go to the login.
            if chosen.provider.is_none() && crate::providers::api_safe_transcript(&text).1 > 0 {
                return fail("this conversation has tool calls from another provider that Claude's API refuses, so it cannot be forked onto a Claude model; attach turns:N instead".into());
            }
            let busy = parent.as_ref().and_then(|r| r.get("status").and_then(Value::as_str)) == Some("busy");
            let cut = if mid_turn || busy {
                let entries = crate::transcript::objects(&text, crate::transcript::Split::Newline);
                match crate::spawn::last_finished_turn(&entries) {
                    Some(c) => Some(c),
                    None => return fail("the asking session has not finished a turn yet, so there is no conversation to fork".into()),
                }
            } else {
                None
            };
            Some((ps, cut))
        } else {
            None
        };
        let mut text = hp::compose_brief(&brief, &parts);
        if text.chars().count() > hp::MAX_BRIEF {
            text = crate::pyish::take(&text, hp::MAX_BRIEF) + "\n[the rest was cut: too long]";
        }
        // A note when the Helper is the parent's own model: a second opinion
        // from the same model is worth less.
        let same = parent.as_ref().and_then(|r| r.get("model").and_then(Value::as_str))
            .is_some_and(|m| hp::words(m) == hp::words(&chosen.model));
        let id = hp::new_id();
        let session_id = hp::uuid4();
        let title = p.get("title").and_then(Value::as_str).map(|t| crate::pyish::take(t.trim(), 80))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| crate::pyish::take(brief.lines().next().unwrap_or(""), 80));
        let dir = self.helpers_dir().join(&id);
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join("brief-1.md"), &text)) {
            return fail(format!("could not write the brief: {e}"));
        }
        // Its worktree, from the branch the asking session has checked out.
        let made = if where_ == "worktree" {
            match crate::changes::make_worktree(&cwd, &format!("helper-{}", &id[2..])) {
                Ok(Some(m)) => Some(m),
                Ok(None) => return fail(format!("{cwd} is not a git repository, so the Helper cannot have a worktree of its own; \
                                                 pass where: here to let it work in this folder")),
                Err(e) => return fail(format!("could not make its worktree: {e}")),
            }
        } else {
            None
        };
        let run_in = made.as_ref().and_then(|m| m["path"].as_str()).map(str::to_string).unwrap_or_else(|| cwd.clone());
        let mut rec = Map::new();
        for (k, v) in [
            ("id", json!(id)), ("state", json!("running")), ("model", json!(chosen.model)),
            ("provider", json!(chosen.provider.clone().unwrap_or_else(|| "claude".into()))),
            ("label", json!(chosen.label)), ("listed", json!(chosen.listed)), ("access", json!(access)),
            ("cwd", json!(run_in)), ("title", json!(title)), ("budget", json!(budget)), ("where", json!(where_)),
            ("session_id", json!(session_id)), ("started_at", json!(Self::now())), ("turns", json!(1)),
            ("attached", json!(parts.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>())),
        ] {
            rec.insert(k.into(), v);
        }
        if let Some(ps) = &parent_sid {
            rec.insert("parent".into(), json!(ps));
            if let Some(k) = parent.as_ref().and_then(|r| r.get("key")).cloned() {
                rec.insert("parent_key".into(), k);
            }
        }
        if let Some(st) = &settings {
            rec.insert("settings".into(), json!(st));
        }
        if let Some(m) = &made {
            for (k, v) in [("worktree", &m["path"]), ("branch", &m["branch"]), ("base", &m["base"]), ("start", &m["start"]),
                           ("main", &m["main"])] {
                rec.insert(k.into(), v.clone());
            }
        }
        if let Some((from, cut)) = &fork_from {
            rec.insert("fork_from".into(), json!(from));
            rec.insert("fork_cut".into(), json!(cut));
        }
        if let Some(relay) = p.get("relay").and_then(Value::as_str).filter(|r| crate::relay::valid_id(r)) {
            rec.insert("relay".into(), json!(relay));
            rec.insert("quiet".into(), json!(true));
        }
        if p.get("outlive").and_then(Value::as_bool) == Some(true) {
            rec.insert("outlive".into(), json!(true));
        }
        self.save_helper(&rec);
        {
            let mut b = self.helper_book();
            b.recs.insert(id.clone(), rec.clone());
            while b.recs.len() > KEEP {
                let oldest_final = b.recs.iter().find(|(_, r)| hp::is_final(s(r, "state").unwrap_or(""))).map(|(k, _)| k.clone());
                match oldest_final {
                    Some(k) => { b.recs.shift_remove(&k); }
                    None => break,
                }
            }
        }
        store.add_event_json(json!({"kind": "helper_start", "session_id": parent_sid, "cwd": cwd,
            "summary": format!("Helper {id} on {}: {title}", chosen.label), "helper": id}));
        self.invalidate();
        if let Err(e) = self.helper_launch(&id, &text, false) {
            if let Some(m) = &made {
                crate::changes::drop_worktree(m);
            }
            self.helper_finish(&id, json!({"state": "failed", "error": e}));
        }
        let mut out = json!({"ok": true, "id": id, "model": chosen.model, "label": chosen.label,
                             "provider": rec["provider"], "session_id": session_id, "budget": budget,
                             "attached": rec["attached"], "access": access, "where": where_});
        if let Some(m) = &made {
            out["worktree"] = m["path"].clone();
            out["branch"] = m["branch"].clone();
        }
        if fork {
            out["forked"] = json!(true);
        }
        if !chosen.listed {
            out["note"] = json!("this model is not on the provider's list in Settings, so it has not been tried there");
        }
        if same {
            out["warning"] = json!("the Helper runs on the same model as the session asking; a second opinion from another model is usually worth more");
        }
        out
    }

    /// Run one turn of a Helper: a new session, or (`resume`) a follow-up.
    fn helper_launch(&self, id: &str, brief: &str, resume: bool) -> Result<(), String> {
        let rec = self.helper_book().recs.get(id).cloned().ok_or("no such Helper")?;
        let (sid, model, access, cwd) = (
            s(&rec, "session_id").unwrap_or_default().to_string(),
            s(&rec, "model").unwrap_or_default().to_string(),
            s(&rec, "access").unwrap_or("read").to_string(),
            s(&rec, "cwd").unwrap_or_default().to_string(),
        );
        let settings = s(&rec, "settings").map(str::to_string);
        let fork = s(&rec, "fork_from").map(|f| (f, s(&rec, "fork_cut")));
        let cmd = hp::print_command(&sid, resume, &model, settings.as_deref(), &access, fork);
        let turn = rec.get("turns").and_then(Value::as_u64).unwrap_or(1);
        let dir = self.helpers_dir().join(id);
        let out = std::fs::File::create(dir.join(format!("out-{turn}.json"))).map_err(|e| e.to_string())?;
        let err = std::fs::File::create(dir.join(format!("err-{turn}.log"))).map_err(|e| e.to_string())?;
        let mut c = std::process::Command::new(&cmd[0]);
        c.args(&cmd[1..])
            .current_dir(&cwd)
            .env_clear()
            .envs(crate::launch::launch_env())
            .env("IMPERATORIUM_HELPER", id)
            .env("IMPERATORIUM_HELPER_DEPTH", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(out)
            .stderr(err);
        crate::proc::no_window(&mut c);
        let mut child = match c.spawn() {
            Ok(ch) => ch,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err("claude is not on PATH".into()),
            Err(e) => return Err(e.to_string()),
        };
        if let Some(mut stdin) = child.stdin.take() {
            let brief = brief.to_string();
            // Written from its own thread: a brief bigger than the pipe's
            // buffer must not hold up the watcher.
            std::thread::spawn(move || {
                let _ = std::io::Write::write_all(&mut stdin, brief.as_bytes());
            });
        }
        let me = self.me.get().and_then(std::sync::Weak::upgrade).ok_or("the dispatcher is stopping")?;
        let (id, sid) = (id.to_string(), sid.to_string());
        std::thread::Builder::new()
            .name(format!("helper-{id}"))
            .spawn(move || me.helper_watch(&id, &sid, turn, child))
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The Helper's cost so far, from its transcript.
    fn helper_cost(sid: &str) -> Option<f64> {
        let path = crate::sessionstat::transcript_path(sid)?;
        let text = std::fs::read_to_string(path).ok()?;
        Some(crate::costs::transcript_cost(&text).0)
    }

    /// Watch one run to its end: stop it when asked or over budget, then
    /// read its result.
    fn helper_watch(&self, id: &str, sid: &str, turn: u64, mut child: std::process::Child) {
        let started = Self::now();
        let mut checked = started;
        let mut ended_by: Option<(&str, String)> = None;
        loop {
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) => {}
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
            let (stop, budget) = {
                let b = self.helper_book();
                let r = b.recs.get(id);
                (r.is_some_and(|r| truthy(r.get("stop_requested"))),
                 r.and_then(|r| r.get("budget").and_then(Value::as_f64)))
            };
            if stop {
                ended_by = Some(("stopped", "stopped on request".into()));
            } else if Self::now() - checked >= COST_EVERY_S {
                checked = Self::now();
                if let Some(cost) = Self::helper_cost(sid) {
                    self.helper_update(id, json!({"cost": cost}));
                    if let Some(budget) = budget.filter(|b| cost > *b) {
                        ended_by = Some(("over_budget", format!("stopped at {}, over its {} budget",
                                                                 hp::money(cost), hp::money(budget))));
                    }
                }
            }
            if ended_by.is_some() {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
        let dir = self.helpers_dir().join(id);
        let stdout = std::fs::read_to_string(dir.join(format!("out-{turn}.json"))).unwrap_or_default();
        let mut got = hp::parse_result(&stdout);
        if got.get("error").is_some() && stdout.trim().is_empty() {
            let err = std::fs::read_to_string(dir.join(format!("err-{turn}.log"))).unwrap_or_default();
            if !err.trim().is_empty() {
                got["error"] = json!(crate::pyish::take(err.trim(), 400));
            }
        }
        let mut change = json!({"ended_at": Self::now(), "seconds": (Self::now() - started).round()});
        if let Some(cost) = Self::helper_cost(sid) {
            change["cost"] = json!(cost);
        }
        for k in ["claude_cost", "denied"] {
            if let Some(v) = got.get(k).filter(|v| !v.is_null()) {
                change[k] = v.clone();
            }
        }
        match ended_by {
            Some((state, why)) => {
                change["state"] = json!(state);
                change["error"] = json!(why);
            }
            None => match got.get("error").and_then(Value::as_str) {
                Some(e) => {
                    change["state"] = json!("failed");
                    change["error"] = json!(e);
                }
                None => {
                    change["state"] = json!("done");
                    change["error"] = Value::Null;
                }
            },
        }
        if let Some(a) = got.get("answer").and_then(Value::as_str) {
            change["answer"] = json!(a);
            let file = dir.join("answer.md");
            if std::fs::write(&file, a).is_ok() {
                change["answer_file"] = json!(file.to_string_lossy());
            }
        }
        self.helper_finish(id, change);
    }

    fn helper_update(&self, id: &str, change: Value) {
        let mut b = self.helper_book();
        if let (Some(r), Some(c)) = (b.recs.get_mut(id), change.as_object()) {
            for (k, v) in c {
                r.insert(k.clone(), v.clone());
            }
        }
    }

    /// A Helper is over: keep the outcome, wake whoever waits for it, and
    /// if nobody does, queue the answer into the parent session - where it
    /// starts a turn by itself (user decision, 2026-12-04).
    fn helper_finish(&self, id: &str, change: Value) {
        let (rec, deliver) = {
            let mut b = self.helper_book();
            let waiting = b.waiters.get(id).copied().unwrap_or(0) > 0;
            let Some(r) = b.recs.get_mut(id) else { return };
            for (k, v) in change.as_object().into_iter().flatten() {
                r.insert(k.clone(), v.clone());
            }
            r.remove("stop_requested");
            let stopped = s(r, "state") == Some("stopped");
            let deliver = if stopped {
                // Stopped on purpose (Esc on the wait, helper_stop, the
                // parent ending): whoever stopped it knows, and a note
                // would start a turn nobody asked for.
                r.insert("delivered".into(), json!("none"));
                false
            } else if waiting {
                r.insert("delivered".into(), json!("tool"));
                false
            } else if truthy(r.get("quiet")) {
                // A Relay's Helper: the Relay takes its answer.
                r.insert("delivered".into(), json!("relay"));
                false
            } else if s(r, "parent").is_some() {
                r.insert("delivered".into(), json!("queued"));
                true
            } else {
                r.insert("delivered".into(), json!("none"));
                false
            };
            (r.clone(), deliver)
        };
        self.save_helper(&rec);
        self.helpers.changed.notify_all();
        let summary = format!("Helper {id} {}: {}", s(&rec, "state").unwrap_or("ended"),
                              s(&rec, "title").unwrap_or(""));
        if let Some(store) = &self.store {
            store.add_event_json(json!({"kind": "helper_done", "session_id": rec.get("parent"), "cwd": rec.get("cwd"),
                                        "summary": summary, "helper": id, "state": rec.get("state"), "cost": rec.get("cost")}));
            if deliver {
                let target = s(&rec, "parent_key").or(s(&rec, "parent")).unwrap_or_default().to_string();
                let file = self.helpers_dir().join(id).join("answer.md");
                let note = hp::answer_note(&rec, &file.to_string_lossy());
                let sent = self.enqueue(store, &target, &note, false);
                if sent.get("ok") != Some(&json!(true)) {
                    let why = sent.get("error").map(crate::pyish::py_str).unwrap_or_else(|| "not delivered".into());
                    self.helper_update(id, json!({"delivered": "failed", "delivery_error": why}));
                    if let Some(r) = self.helper_book().recs.get(id).cloned() {
                        self.save_helper(&r);
                    }
                }
            }
        }
        self.invalidate();
    }

    /// GET /api/helper?id=&wait=S: one Helper, with its answer; with `wait`,
    /// once it is over or S seconds have passed. A caller that gets the
    /// answer this way is the one it is delivered to.
    pub(super) fn helper_get(&self, id: &str, wait: f64) -> Value {
        if !hp::valid_id(id) {
            return json!({"ok": false, "error": "not a Helper id"});
        }
        let wait = wait.clamp(0.0, hp::MAX_WAIT_S);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs_f64(wait);
        let mut b = self.helper_book();
        let generation = b.released.get(id).copied().unwrap_or(0);
        loop {
            let Some(r) = b.recs.get(id) else {
                return json!({"ok": false, "error": "no such Helper"});
            };
            let state = s(r, "state").unwrap_or("").to_string();
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let let_go = b.released.get(id).copied().unwrap_or(0) != generation;
            if hp::is_final(&state) || left.is_zero() || let_go {
                let mut out = public(r, true);
                out["ok"] = json!(true);
                if !hp::is_final(&state) {
                    out["note"] = json!("still running: wait again, or carry on - its answer is queued into your session when it finishes");
                    // A writing Helper's permission prompts wait for the
                    // person in the window: say so, so the asker can tell them.
                    let sid = s(r, "session_id").unwrap_or("").to_string();
                    drop(b);
                    let asks: Vec<Value> = self.pending.waiting().into_iter()
                        .filter(|i| i["session_id"].as_str() == Some(sid.as_str()))
                        .map(|i| json!({"tool": i["tool"], "input": crate::pyish::take(&crate::pyish::py_str(&i["input"]), 200)}))
                        .collect();
                    if !asks.is_empty() {
                        out["waiting_for_person"] = json!(asks);
                    }
                }
                return out;
            }
            *b.waiters.entry(id.to_string()).or_default() += 1;
            let (g, _) = self.helpers.changed.wait_timeout(b, left).unwrap_or_else(|e| e.into_inner());
            b = g;
            if let Some(n) = b.waiters.get_mut(id) {
                *n = n.saturating_sub(1);
            }
        }
    }

    /// POST /api/helper/release {id}: whoever waits for this Helper stops
    /// waiting (the tool call that waited was cancelled), so its answer is
    /// queued into the parent session when it comes.
    pub(super) fn helper_release(&self, p: &Map<String, Value>) -> Value {
        let id = p.get("id").and_then(Value::as_str).unwrap_or("");
        let mut b = self.helper_book();
        if !b.recs.contains_key(id) {
            return json!({"ok": false, "error": "no such Helper"});
        }
        *b.released.entry(id.to_string()).or_default() += 1;
        b.waiters.remove(id);
        drop(b);
        self.helpers.changed.notify_all();
        json!({"ok": true, "released": id})
    }

    /// GET /api/helper/wait?ids=a,b&wait=S&all=1: several Helpers at once -
    /// when the first of them is over (or, with `all`, every one), or S
    /// seconds have passed. For asking several models and comparing, or
    /// competing attempts. Each is answered as `helper_get` answers.
    pub(super) fn helper_wait_many(&self, ids: &[String], wait: f64, all: bool) -> Value {
        let ids: Vec<String> = ids.iter().filter(|i| hp::valid_id(i)).cloned().collect();
        if ids.is_empty() {
            return json!({"ok": false, "error": "name the Helpers (ids)"});
        }
        let wait = wait.clamp(0.0, hp::MAX_WAIT_S);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs_f64(wait);
        let mut b = self.helper_book();
        loop {
            if let Some(missing) = ids.iter().find(|i| !b.recs.contains_key(*i)) {
                return json!({"ok": false, "error": format!("no such Helper: {missing}")});
            }
            let over: Vec<bool> = ids.iter().map(|i| hp::is_final(s(&b.recs[i], "state").unwrap_or(""))).collect();
            let met = if all { over.iter().all(|x| *x) } else { over.iter().any(|x| *x) };
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if met || left.is_zero() {
                let list: Vec<Value> = ids.iter().map(|i| public(&b.recs[i], true)).collect();
                return json!({"ok": true, "helpers": list, "all_done": over.iter().all(|x| *x)});
            }
            for i in &ids {
                *b.waiters.entry(i.clone()).or_default() += 1;
            }
            let (g, _) = self.helpers.changed.wait_timeout(b, left).unwrap_or_else(|e| e.into_inner());
            b = g;
            for i in &ids {
                if let Some(n) = b.waiters.get_mut(i) {
                    *n = n.saturating_sub(1);
                }
            }
        }
    }

    /// GET /api/helpers?parent=: the newest first, answers cut short.
    pub(super) fn helper_list(&self, parent: &str) -> Value {
        let b = self.helper_book();
        let list: Vec<Value> = b.recs.values().rev()
            .filter(|r| parent.is_empty() || s(r, "parent") == Some(parent) || s(r, "parent_key") == Some(parent))
            .map(|r| public(r, false))
            .collect();
        json!({"ok": true, "helpers": list, "enabled": self.helpers_enabled()})
    }

    /// POST /api/helper/stop {id}.
    pub(super) fn helper_stop(&self, p: &Map<String, Value>) -> Value {
        let id = p.get("id").and_then(Value::as_str).unwrap_or("");
        let mut b = self.helper_book();
        let Some(r) = b.recs.get_mut(id) else {
            return json!({"ok": false, "error": "no such Helper"});
        };
        if hp::is_final(s(r, "state").unwrap_or("")) {
            return json!({"ok": true, "already": s(r, "state")});
        }
        r.insert("stop_requested".into(), json!(true));
        if let Some(why) = p.get("why").and_then(Value::as_str).filter(|w| !w.is_empty()) {
            r.insert("stopped_because".into(), json!(crate::pyish::take(why, 120)));
        }
        // Its watcher ends it within half a second; whoever waits then gets
        // the outcome, `stopped`, and nothing is queued.
        json!({"ok": true, "stopping": id})
    }

    /// The session's Helpers as rows of its tile's task list (/api/awaited):
    /// those running, and those that ended in the last half hour.
    pub(super) fn helper_tasks(&self, key: &str, sid: &str, now: f64) -> Vec<Value> {
        let recs: Vec<Map<String, Value>> = self.helper_book().recs.values()
            .filter(|r| [Some(key), Some(sid)].contains(&s(r, "parent")) || [Some(key), Some(sid)].contains(&s(r, "parent_key")))
            .filter(|r| {
                let ended = r.get("ended_at").and_then(Value::as_f64);
                !hp::is_final(s(r, "state").unwrap_or("")) || ended.is_some_and(|e| now - e < 1800.0)
            })
            .cloned()
            .collect();
        let waiting = self.pending.waiting();
        recs.iter().map(|r| {
            let id = s(r, "id").unwrap_or_default();
            let state = s(r, "state").unwrap_or("");
            let label = s(r, "label").unwrap_or("another model");
            let short = label.rsplit_once(" (").map(|(m, _)| m).unwrap_or(label);
            let mut item = json!({
                "id": format!("helper:{id}"), "kind": "helper", "helper": id,
                "label": format!("{short} \u{b7} {}", s(r, "title").unwrap_or("")),
                "started": r.get("started_at"), "model": r.get("model"), "provider_label": label,
                "access": r.get("access"), "cost": r.get("cost"), "branch": r.get("branch"), "worktree": r.get("worktree"),
                "session": r.get("session_id"),
            });
            if hp::is_final(state) {
                item["done"] = json!(true);
                item["ended"] = r.get("ended_at").cloned().unwrap_or(Value::Null);
                item["status"] = json!(match state { "done" => "completed", "over_budget" => "over budget", x => x });
            }
            let hsid = s(r, "session_id").unwrap_or("");
            let asks: Vec<String> = waiting.iter().filter(|w| w["session_id"].as_str() == Some(hsid))
                .map(|w| format!("{}: {}", crate::pyish::py_str(&w["tool"]), crate::pyish::take(&crate::pyish::py_str(&w["input"]), 120)))
                .collect();
            if !asks.is_empty() {
                item["waiting_for_person"] = json!(asks);
            }
            let brief = std::fs::read_to_string(self.helpers_dir().join(id).join("brief-1.md")).unwrap_or_default();
            let mut text = format!("{label} \u{b7} {} access{}\n\nBrief:\n{}\n",
                s(r, "access").unwrap_or("read"),
                s(r, "branch").map(|b| format!(" \u{b7} works on branch {b}")).unwrap_or_default(),
                crate::pyish::take(&brief, 4000));
            if !asks.is_empty() {
                text.push_str(&format!("\nWaiting for you to answer: {}\n", asks.join("; ")));
            }
            if let Some(e) = s(r, "error") {
                text.push_str(&format!("\n{e}\n"));
            }
            if let Some(a) = s(r, "answer") {
                text.push_str(&format!("\nAnswer:\n{a}\n"));
            }
            item["text"] = json!(text);
            item
        }).collect()
    }

    /// A row is a running Helper's own session: who started it, on what.
    pub(super) fn helper_of_session(&self, sid: &str) -> Option<Value> {
        if sid.is_empty() {
            return None;
        }
        let b = self.helper_book();
        let r = b.recs.values().find(|r| s(r, "session_id") == Some(sid) && !hp::is_final(s(r, "state").unwrap_or("")))?;
        Some(json!({"id": r.get("id"), "parent": r.get("parent_key").or(r.get("parent")), "label": r.get("label"),
                    "title": r.get("title"), "access": r.get("access")}))
    }

    /// The session `key` ended: stop the Helpers it started that are still
    /// running, unless one was started to outlive it.
    pub(super) fn helpers_end_with(&self, key: &str) {
        let ids: Vec<String> = self.helper_book().recs.values()
            .filter(|r| !hp::is_final(s(r, "state").unwrap_or("")) && !truthy(r.get("outlive")))
            .filter(|r| s(r, "parent") == Some(key) || s(r, "parent_key") == Some(key))
            .filter_map(|r| s(r, "id").map(str::to_string))
            .collect();
        for id in ids {
            let mut p = Map::new();
            p.insert("id".into(), json!(id));
            p.insert("why".into(), json!("the session that started it ended"));
            self.helper_stop(&p);
        }
    }

    /// POST /api/helper/send {id, text}: a follow-up turn for a Helper that
    /// has finished; it keeps its conversation.
    pub(super) fn helper_send(&self, store: &crate::store::Store, p: &Map<String, Value>) -> Value {
        let id = p.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let text = p.get("text").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if text.is_empty() {
            return json!({"ok": false, "error": "say what to send (text)"});
        }
        let turn = {
            let mut b = self.helper_book();
            let Some(r) = b.recs.get_mut(&id) else {
                return json!({"ok": false, "error": "no such Helper"});
            };
            let state = s(r, "state").unwrap_or("").to_string();
            if !hp::is_final(&state) {
                return json!({"ok": false, "error": "it is still working; wait for its answer first"});
            }
            if state == "over_budget" {
                return json!({"ok": false, "error": "it was stopped over its budget; start a new Helper"});
            }
            let turn = r.get("turns").and_then(Value::as_u64).unwrap_or(1) + 1;
            for (k, v) in [("state", json!("running")), ("turns", json!(turn)), ("answer", Value::Null),
                           ("error", Value::Null), ("delivered", Value::Null), ("ended_at", Value::Null)] {
                r.insert(k.into(), v);
            }
            turn
        };
        let _ = std::fs::write(self.helpers_dir().join(&id).join(format!("brief-{turn}.md")), &text);
        store.add_event_json(json!({"kind": "helper_send", "summary": format!("Helper {id}: {}", crate::pyish::take(&text, 200)), "helper": id}));
        if let Err(e) = self.helper_launch(&id, &text, true) {
            self.helper_finish(&id, json!({"state": "failed", "error": e}));
            return json!({"ok": false, "error": e});
        }
        json!({"ok": true, "id": id, "turn": turn})
    }
}
