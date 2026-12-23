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

/// `helpers/<id>/helper.json` (records.rs).
const HELPER_RECORDS: super::records::Folder = super::records::Folder {
    what: "Helper", nested: Some("helper.json"), valid_id: hp::valid_id, is_final: hp::is_final,
    order: "started_at", keep: KEEP, reopens: true,
};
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
    /// Helpers past the limit checks and not yet in the book: counted as
    /// running, so starts in parallel cannot pass max_running together.
    starting: std::sync::atomic::AtomicUsize,
}

/// Gives back a place `helper_start` reserved, however it ends.
struct Starting<'a>(&'a std::sync::atomic::AtomicUsize);
impl Drop for Starting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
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
            for mut m in HELPER_RECORDS.load(&self.helpers_dir()) {
                if !hp::is_final(s(&m, "state").unwrap_or("")) {
                    m.insert("state".into(), json!("failed"));
                    m.insert("error".into(), json!("the dispatcher restarted while it ran"));
                    m.insert("ended_at".into(), json!(Self::now()));
                    self.save_helper(&m);
                }
                let id = s(&m, "id").unwrap_or_default().to_string();
                b.recs.insert(id, m);
            }
        }
        b
    }

    fn save_helper(&self, rec: &Map<String, Value>) {
        if let Value::Object(shown) = public(rec, true) {
            self.written.write(&HELPER_RECORDS, &self.helpers_dir(), &shown);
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

    /// A model in the person's words: their aliases and "latest" understood
    /// (crate::helpers::resolve_named), release dates from the providers'
    /// cached lists.
    pub(super) fn model_named(&self, asked: &str, provider: Option<&str>, all: &[Candidate]) -> Resolved {
        let cfg = self.config();
        let created: HashMap<String, u64> = self.profiles().iter()
            .flat_map(|p| prov::cached_models(&self.state_dir(), &p.name).0)
            .filter_map(|m| m.created.map(|c| (m.id, c)))
            .collect();
        hp::resolve_named(asked, provider, all, get(&cfg, "helpers.aliases"), &created)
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
            for name in hp::plan_names(&tail) {
                if let Ok(text) = std::fs::read_to_string(self.plans_dir().join(format!("{name}.md"))) {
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
    pub(super) fn helper_attachments(&self, list: &[Attach], parent: Option<&str>, cwd: &str, mid_turn: bool) -> Result<Vec<(String, String)>, String> {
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
                    // Only the checkout's own files, and never a secret or one
                    // of Imperatorium's controls: what is attached is sent to
                    // another model, perhaps another company's.
                    let root = std::fs::canonicalize(cwd).map_err(|e| format!("{cwd}: {e}"))?;
                    for f in files {
                        let path = std::fs::canonicalize(std::path::Path::new(cwd).join(f)).map_err(|e| format!("{f}: {e}"))?;
                        if !path.starts_with(&root) {
                            return Err(format!("{f} is outside {cwd}: only the checkout's own files can be attached"));
                        }
                        let shown = json!(path.to_string_lossy());
                        if crate::policy::is_sensitive(Some(&shown)) || crate::policy::is_self_protected(Some(&shown)) {
                            return Err(format!("{f} looks like a secret or one of Imperatorium's own controls, so it is not sent to another model"));
                        }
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
                    let diff = crate::git::git(cwd, &["diff", "--no-color", base.as_str(), "--"], true)?;
                    let untracked = crate::git::git(cwd, &["ls-files", "--others", "--exclude-standard"], false).unwrap_or_default();
                    let mut text = if diff.trim().is_empty() { format!("(no changes against {base})") } else { diff };
                    // New files git does not track yet: their contents, since
                    // a reader in another checkout cannot open them (2026-12-08).
                    text.push_str(&untracked_text(cwd, &untracked));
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
        self.helper_start_with(store, p, &Map::new())
    }

    /// [`helper_start`] with what only the dispatcher itself sets
    /// (requests.rs): `request` (the request its first turn answers),
    /// `name`, `serve`, `fresh`, `outlive`, and for a fresh evaluator's fork
    /// `fork_from`/`fork_cut`, `quiet`, `fresh_of` and `parent`. None of it
    /// comes from an HTTP body.
    pub(super) fn helper_start_with(&self, store: &crate::store::Store, p: &Map<String, Value>, extra: &Map<String, Value>) -> Value {
        let fail = |e: String| json!({"ok": false, "error": e});
        let internal_fork = extra.get("fork_from").and_then(Value::as_str).filter(|f| !f.is_empty()).map(str::to_string);
        if !self.helpers_enabled() {
            return fail("Helpers are turned off (config.json helpers.enabled)".into());
        }
        let depth = p.get("depth").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0);
        let nesting = get(&self.config(), "helpers.nesting").and_then(Value::as_bool).unwrap_or(false);
        if depth >= 1 && !nesting && internal_fork.is_none() {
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
        // A Helper for a session on a remote host runs on that host, in its
        // checkout (2026-12-08): set only by requests.rs for a tunnel caller.
        let host = extra.get("host").and_then(Value::as_str).filter(|h| !h.is_empty()).map(str::to_string);
        let parent = if host.is_some() { None } else { self.helper_parent(p) };
        let parent_sid = parent.as_ref().and_then(|r| r.get("sessionId").and_then(Value::as_str)).map(str::to_string)
            .or_else(|| extra.get("parent").and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string));
        if let Some(ps) = parent_sid.as_ref().filter(|_| internal_fork.is_none()) {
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
        if cwd.is_empty() || (host.is_none() && !std::path::Path::new(&cwd).is_dir()) {
            return fail(format!("not a folder to run in: {cwd:?}"));
        }
        // A folder named in the request: a known project, or one inside the
        // asking session's own - not any folder on the machine, where a
        // write Helper would edit and run commands.
        // The folder used, whichever way it came - asked, or the asker's
        // own (`fallback_cwd`) - resolved through links and junctions first.
        let from_request = text_of("cwd").is_some()
            || (parent.as_ref().and_then(|r| r.get("cwd")).is_none() && text_of("fallback_cwd").is_some());
        // A constellation's member: its folder is the one the constellation
        // was started in (or its worktree), checked there (`cwd_checked`
        // is never from an HTTP body).
        let checked = extra.get("cwd_checked").and_then(Value::as_bool) == Some(true);
        if from_request && host.is_none() && !checked {
            let real = std::fs::canonicalize(&cwd).map(|p| p.to_string_lossy().trim_start_matches(r"\\?\").to_string())
                .unwrap_or_else(|_| cwd.clone());
            let inside = |child: &str, root: &str| match (paths::abs_normcase(child), paths::abs_normcase(root)) {
                (Some(c), Some(r)) => c == r || c.starts_with(&format!("{}{}", r.trim_end_matches(['\\', '/']), std::path::MAIN_SEPARATOR)),
                _ => false,
            };
            let parent_cwd = parent.as_ref().and_then(|r| r.get("cwd").and_then(Value::as_str));
            if !self.known_project_or_inside(&real, true) && !parent_cwd.is_some_and(|pc| inside(&real, pc)) {
                return fail(format!("{cwd:?} is not in a known project nor inside the asking session's folder"));
            }
        }
        // The model.
        let asked = p.get("model").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let provider = p.get("provider").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        let all = self.helper_candidates();
        let chosen = match self.model_named(&asked, provider, &all) {
            Resolved::One(c) => c,
            Resolved::Many(m) => return json!({"ok": false, "error": hp::ambiguity(&asked, &m),
                                               "candidates": m.iter().map(Candidate::to_json).collect::<Vec<_>>()}),
            Resolved::None => {
                let hint = if all.iter().any(|c| c.provider.is_some()) { "" }
                           else { " (no provider has a key yet, so only Claude's own models are on offer: Settings > Providers)" };
                let near = hp::nearest(&asked, &all);
                let near = if near.is_empty() { String::new() } else { format!(". Nearest: {}", near.join("; ")) };
                return fail(format!("no model called {asked:?}{hint}{near}"));
            }
        };
        let settings = match (&chosen.provider, &host) {
            (Some(name), None) => match self.profile_settings(name) {
                Ok(path) => Some(path),
                Err(e) => return fail(e),
            },
            // On a host: the profile is installed there (its key still
            // asked for through the tunnel, as a remote session's is).
            (Some(name), Some(h)) => {
                let installed = self.remote_profile_settings(name).and_then(|settings| {
                    let token = self.host_token(h)?;
                    self.fleet.as_ref().ok_or("no remote hosts".to_string())?.install_profile(h, name, &settings, &token)
                });
                match installed {
                    Ok(()) => Some(format!("$HOME/.claude/imperatorium/profiles/{name}.settings.json")),
                    Err(e) => return fail(e),
                }
            }
            (None, _) => None,
        };
        // The limits: each only when the person set it (none by default).
        let asked_budget = p.get("budget").and_then(Value::as_f64).filter(|b| b.is_finite() && *b > 0.0)
            .or_else(|| self.helper_limit("helpers.budget_usd"));
        let budget = match (asked_budget, self.helper_limit("helpers.max_budget_usd")) {
            (Some(b), Some(most)) => Some(b.min(most)),
            (None, Some(most)) => Some(most),
            (b, None) => b,
        };
        // A place among the running, reserved under the book's lock until
        // the record is in it (or the start fails): parallel starts cannot
        // all pass the check.
        let _place = {
            let b = self.helper_book();
            let running = b.recs.values().filter(|r| !hp::is_final(s(r, "state").unwrap_or(""))).count()
                + self.helpers.starting.load(std::sync::atomic::Ordering::SeqCst);
            if let Some(most) = self.helper_limit("helpers.max_running") {
                if running as f64 >= most.floor().max(1.0) {
                    return fail(format!("{running} Helpers are running already (the most at once is {most}, config.json helpers.max_running); wait for one"));
                }
            }
            self.helpers.starting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Starting(&self.helpers.starting)
        };
        if let (Some(ps), Some(daily)) = (&parent_sid, self.helper_limit("helpers.daily_usd")) {
            let spent = self.helper_spent_today(ps);
            if spent + budget.unwrap_or(0.0) > daily + 1e-9 || spent >= daily {
                return fail(format!("this session's Helpers have spent {} today; the daily limit is {} (config.json helpers.daily_usd)",
                                    hp::money(spent), hp::money(daily)));
            }
        }
        let mid_turn = p.get("mid_turn").and_then(Value::as_bool).unwrap_or(false);
        let got_parts = match &host {
            Some(h) => self.remote_attachments(h, &attach, parent_sid.as_deref(), &cwd),
            None => self.helper_attachments(&attach, parent_sid.as_deref(), &cwd, mid_turn),
        };
        let parts = match got_parts {
            Ok(x) => x,
            Err(e) => return fail(e),
        };
        // `fork`: the Helper starts on a copy of the conversation, cut at the
        // asker's last finished turn when it is in a turn now (the turn that
        // asks has a tool call with no answer yet).
        let fork_from = if let Some(from) = &internal_fork {
            Some((from.clone(), extra.get("fork_cut").and_then(Value::as_str).map(str::to_string)))
        } else if fork {
            let Some(ps) = parent_sid.clone() else {
                return fail("fork needs the asking session, and none was found".into());
            };
            // On a host the conversation is there, beside where the Helper
            // runs: `--resume --fork-session` finds it; it is read only for
            // the cut and the check below (2026-12-09).
            let text = match &host {
                Some(h) => match remote_transcript(self.fleet.as_deref(), h, &ps) {
                    Ok(t) => t,
                    Err(e) => return fail(e),
                },
                None => crate::sessionstat::transcript_path(&ps).and_then(|t| std::fs::read_to_string(t).ok()).unwrap_or_default(),
            };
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
        let attachments = attachment_record(&parts, &cwd);
        let mut text = hp::compose_brief(&brief, &parts);
        if text.chars().count() > hp::MAX_BRIEF {
            text = crate::pyish::take(&text, hp::MAX_BRIEF) + "\n[the rest was cut: too long]";
        }
        // A note when the Helper is the parent's own model: a second opinion
        // from the same model is worth less.
        let same = parent.as_ref().and_then(|r| r.get("model").and_then(Value::as_str))
            .is_some_and(|m| hp::words(m) == hp::words(&chosen.model));
        // Not one already used (in the book or on disk): ids are short.
        let id = loop {
            let id = hp::new_id();
            if !self.helper_book().recs.contains_key(&id) && !self.helpers_dir().join(&id).exists() {
                break id;
            }
        };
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
            let made = match &host {
                Some(h) => remote_worktree(h, &cwd, &format!("helper-{}", &id[2..])),
                None => crate::changes::make_worktree(&cwd, &format!("helper-{}", &id[2..])),
            };
            match made {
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
            ("attachments", attachments.clone()),
        ] {
            rec.insert(k.into(), v);
        }
        if let Some(ps) = &parent_sid {
            rec.insert("parent".into(), json!(ps));
            if let Some(k) = parent.as_ref().and_then(|r| r.get("key")).cloned()
                .or_else(|| extra.get("parent_key").filter(|k| !k.is_null()).cloned()) {
                rec.insert("parent_key".into(), k);
            }
        }
        if let Some(h) = &host {
            rec.insert("host".into(), json!(h));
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
        for k in ["request", "name", "serve", "fresh", "outlive", "quiet", "fresh_of", "constellation", "member", "role"] {
            if let Some(v) = extra.get(k).filter(|v| !v.is_null()) {
                rec.insert(k.into(), v.clone());
            }
        }
        self.save_helper(&rec);
        {
            let mut b = self.helper_book();
            b.recs.insert(id.clone(), rec.clone());
            // In the book now, counted there: the reservation goes (under
            // the same lock, so no check sees it twice or not at all).
            drop(_place);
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
                match &host {
                    Some(h) => remote_drop_worktree(h, m),
                    None => crate::changes::drop_worktree(m),
                }
            }
            self.helper_finish(&id, json!({"state": "failed", "error": e}));
        }
        let mut out = json!({"ok": true, "id": id, "model": chosen.model, "label": chosen.label,
                             "provider": rec["provider"], "session_id": session_id, "budget": budget,
                             "attached": rec["attached"], "attachments": attachments, "access": access, "where": where_});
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
        // A constellation's member is told its own instructions every turn.
        let cmd = hp::print_command(&sid, resume, &model, settings.as_deref(), &access, fork, s(&rec, "role"));
        let turn = rec.get("turns").and_then(Value::as_u64).unwrap_or(1);
        let dir = self.helpers_dir().join(id);
        let out = std::fs::File::create(dir.join(format!("out-{turn}.json"))).map_err(|e| e.to_string())?;
        let err = std::fs::File::create(dir.join(format!("err-{turn}.log"))).map_err(|e| e.to_string())?;
        let host = s(&rec, "host").map(str::to_string);
        let mut c = match &host {
            // On a host: the same command over ssh, in the host's checkout,
            // its brief on stdin and its result on stdout, as here.
            Some(h) => {
                let claude = self.fleet.as_ref().and_then(|f| f.host(h).map(|x| x.claude.clone()))
                    .unwrap_or_else(|| "$HOME/.local/bin/claude".into());
                let (prog, args) = crate::remote::argv_for(h, &remote_run_command(id, &cwd, &claude, &cmd));
                let mut c = std::process::Command::new(prog);
                c.args(args);
                c
            }
            None => {
                let mut c = std::process::Command::new(&cmd[0]);
                c.args(&cmd[1..])
                    .current_dir(&cwd)
                    .env_clear()
                    .envs(crate::launch::launch_env())
                    .env("IMPERATORIUM_HELPER", id)
                    .env("IMPERATORIUM_HELPER_DEPTH", "1");
                c
            }
        };
        c.stdin(std::process::Stdio::piped())
            .stdout(out)
            .stderr(err);
        // In a job of its own (proc::Job): a stop ends what it started too -
        // a build or a shell a write Helper ran - not only its claude.
        let (mut child, job) = match crate::proc::Job::spawn(&mut c) {
            Ok(x) => x,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err("claude is not on PATH".into()),
            Err(e) => return Err(e.to_string()),
        };
        // Its process: a request it sends is known to come from it (peer.rs).
        self.helper_update(id, json!({"pid": child.id()}));
        if let Some(mut stdin) = child.stdin.take() {
            let brief = brief.to_string();
            // Written from its own thread: a brief bigger than the pipe's
            // buffer must not hold up the watcher.
            std::thread::spawn(move || {
                let _ = std::io::Write::write_all(&mut stdin, brief.as_bytes());
            });
        }
        let pid = child.id();
        let Some(me) = self.me.get().and_then(std::sync::Weak::upgrade) else {
            job.kill(&mut child);
            return Err("the dispatcher is stopping".into());
        };
        let (id, sid) = (id.to_string(), sid.to_string());
        // Nothing may run unwatched: no watcher, no run.
        if let Err(e) = std::thread::Builder::new()
            .name(format!("helper-{id}"))
            .spawn(move || me.helper_watch(&id, &sid, turn, child, job))
        {
            crate::proc::kill_pid_tree(pid);
            return Err(e.to_string());
        }
        Ok(())
    }

    /// The Helper's cost so far, from its transcript.
    fn helper_cost(sid: &str) -> Option<f64> {
        // A run of a second or two is looked for before its transcript is
        // written, and that miss is remembered: look again past the memo
        // (2026-12-08: a quick evaluator fork recorded no cost).
        let path = crate::sessionstat::transcript_path(sid)
            .or_else(|| crate::transcript::locate_newest(&crate::paths::projects_dir(), sid))?;
        let text = std::fs::read_to_string(path).ok()?;
        Some(crate::costs::transcript_cost(&text).0)
    }

    /// Watch one run to its end: stop it when asked or over budget, then
    /// read its result.
    fn helper_watch(&self, id: &str, sid: &str, turn: u64, mut child: std::process::Child, job: crate::proc::Job) {
        let mut job = Some(job);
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
            let host = self.helper_book().recs.get(id).and_then(|r| s(r, "host").map(str::to_string));
            // A run on a host is priced from its transcript there: read less often.
            let every = if host.is_some() { COST_EVERY_S * 6.0 } else { COST_EVERY_S };
            if stop {
                ended_by = Some(("stopped", "stopped on request".into()));
            } else if Self::now() - checked >= every {
                checked = Self::now();
                let cost = match &host {
                    Some(h) => remote_cost(self.fleet.as_deref(), h, sid),
                    None => Self::helper_cost(sid),
                };
                if let Some(cost) = cost {
                    self.helper_update(id, json!({"cost": cost}));
                    if let Some(budget) = budget.filter(|b| cost > *b) {
                        ended_by = Some(("over_budget", format!("stopped at {}, over its {} budget",
                                                                 hp::money(cost), hp::money(budget))));
                    }
                }
            }
            if ended_by.is_some() {
                // The process on a host: ended there, by the pid it left.
                if let Some(h) = &host {
                    remote_kill(h, id);
                }
                // Its whole tree, and reaped.
                if let Some(j) = job.take() {
                    j.kill(&mut child);
                }
                break;
            }
        }
        // Ended by itself: what it left running carries on, as it would have
        // without a job.
        if let Some(j) = job.take() {
            j.release();
        }
        // A run on a host leaves its pid file there; it is only for a stop.
        if let Some(h) = self.helper_book().recs.get(id).and_then(|r| s(r, "host").map(str::to_string)) {
            if hp::valid_id(id) {
                let _ = crate::remote::run(&h, &format!("rm -f \"$HOME/.claude/imperatorium/helpers/{id}.pid\""), None, 15.0);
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
        let final_cost = match self.helper_book().recs.get(id).and_then(|r| s(r, "host").map(str::to_string)) {
            Some(h) => remote_cost(self.fleet.as_deref(), &h, sid),
            None => Self::helper_cost(sid),
        };
        if let Some(cost) = final_cost {
            change["cost"] = json!(cost);
        }
        for k in ["claude_cost", "denied", "cache_read_tokens"] {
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

    /// [`helper_update`], kept on disk too: a change that must outlive a
    /// restart (an evaluator ended: no longer serving).
    pub(super) fn helper_update_saved(&self, id: &str, change: Value) {
        self.helper_update(id, change);
        if let Some(r) = self.helper_book().recs.get(id).cloned() {
            self.save_helper(&r);
        }
    }

    pub(super) fn helper_update(&self, id: &str, change: Value) {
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
            let deliver = if s(r, "request").is_some() {
                // A request's run (requests.rs): the request takes the answer.
                r.insert("delivered".into(), json!("request"));
                false
            } else if stopped {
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
        let store = &self.store;
        self.request_from_helper(store, &rec);
        let summary = format!("Helper {id} {}: {}", s(&rec, "state").unwrap_or("ended"),
                              s(&rec, "title").unwrap_or(""));
        let store = &self.store;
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
    /// Whether Helper `id` was started by session `parent` (by id or key).
    pub(super) fn helper_owned_by(&self, id: &str, parent: Option<&str>) -> bool {
        let Some(parent) = parent.filter(|p| !p.is_empty()) else { return false };
        self.helper_book().recs.get(id).is_some_and(|r| s(r, "parent") == Some(parent) || s(r, "parent_key") == Some(parent))
    }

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
                    "title": r.get("title"), "access": r.get("access"), "constellation": r.get("constellation")}))
    }

    /// The session `key` ended: stop the Helpers it started that are still
    /// running, unless one was started to outlive it (`keep`); a finished
    /// one it shared (`serve`) stops serving, as `end` does (2026-12-09: it
    /// kept answering anyone after its owner was gone).
    pub(super) fn helpers_end_with(&self, key: &str) {
        let serving: Vec<String> = self.helper_book().recs.values()
            .filter(|r| hp::is_final(s(r, "state").unwrap_or("")) && truthy(r.get("serve")) && !truthy(r.get("outlive")))
            .filter(|r| s(r, "parent") == Some(key) || s(r, "parent_key") == Some(key))
            .filter_map(|r| s(r, "id").map(str::to_string))
            .collect();
        for id in serving {
            self.helper_update_saved(&id, json!({"serve": false}));
        }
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
        let most = self.helper_limit("helpers.max_running");
        let turn = {
            let mut b = self.helper_book();
            // A follow-up runs again: it counts against max_running as a new
            // Helper does, checked under the same lock it starts under.
            if let Some(most) = most {
                let running = b.recs.values().filter(|r| !hp::is_final(s(r, "state").unwrap_or(""))).count()
                    + self.helpers.starting.load(std::sync::atomic::Ordering::SeqCst);
                if running as f64 >= most.floor().max(1.0) {
                    return json!({"ok": false, "error": format!("{running} Helpers are running already (the most at once is {most}, config.json helpers.max_running); wait for one")});
                }
            }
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

/// Err for a path no attachment may name, wherever the checkout is: outside
/// it (absolute, or `..`), a secret, or one of Imperatorium's own controls.
/// Every attachment path goes through this - files, a diff's new files,
/// here and on a host.
fn attachable(name: &str) -> Result<(), String> {
    let p = std::path::Path::new(name);
    if p.is_absolute() || name.starts_with(['/', '\\', '~']) || p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(format!("{name} is outside the checkout: only its own files can be attached"));
    }
    let shown = json!(name);
    if crate::policy::is_sensitive(Some(&shown)) || crate::policy::is_self_protected(Some(&shown)) {
        return Err(format!("{name} looks like a secret or one of Imperatorium's own controls, so it is not sent to another model"));
    }
    Ok(())
}

/// A host's list of new files (`--- name (...)` then its text), without
/// the ones `attachable` refuses.
fn without_secret_files(listing: &str) -> String {
    let mut out = String::new();
    for (i, part) in listing.split("\n--- ").enumerate() {
        if i == 0 {
            out.push_str(part);
            continue;
        }
        let name = part.split(" (").next().unwrap_or("");
        if attachable(name).is_ok() {
            out.push_str("\n--- ");
            out.push_str(part);
        } else {
            out.push_str(&format!("\n--- {name} (looks like a secret: not included)\n"));
        }
    }
    out
}

/// The untracked files' contents, for a `diff:` attachment: each text file
/// up to 100 KB, 400 KB in all; the rest named with why it is left out.
fn untracked_text(cwd: &str, listing: &str) -> String {
    const ONE: u64 = 100_000;
    const ALL: usize = 400_000;
    let names: Vec<&str> = listing.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if names.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n\nNew files not yet added to git:\n");
    let mut used = 0usize;
    for n in names {
        let path = std::path::Path::new(cwd).join(n);
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let left_out = |why: &str| format!("\n--- {n} ({why}: not included)\n");
        // As an attached file would be: never a secret or one of
        // Imperatorium's controls, however routine the diff.
        if attachable(n).is_err() {
            out.push_str(&left_out("looks like a secret"));
            continue;
        }
        if size > ONE {
            out.push_str(&left_out(&format!("{} KB", size / 1024)));
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            out.push_str(&left_out("unreadable"));
            continue;
        };
        if bytes.contains(&0) {
            out.push_str(&left_out("binary"));
            continue;
        }
        if used + bytes.len() > ALL {
            out.push_str(&left_out("over the attachment limit"));
            continue;
        }
        used += bytes.len();
        out.push_str(&format!("\n--- {n} (new file)\n{}\n", String::from_utf8_lossy(&bytes)));
    }
    out
}

/// What was attached, checkably: each part's title, length and sha256, and
/// the checkout's revision when it is a git repository.
pub(super) fn attachment_record(parts: &[(String, String)], cwd: &str) -> Value {
    use sha2::{Digest as _, Sha256};
    let list: Vec<Value> = parts.iter().map(|(t, text)| {
        let digest = Sha256::digest(text.as_bytes());
        json!({"title": t, "chars": text.chars().count(),
               "sha256": digest.iter().map(|b| format!("{b:02x}")).collect::<String>()})
    }).collect();
    let revision = (!parts.is_empty() && crate::changes::is_repo(cwd))
        .then(|| crate::git::git(cwd, &["rev-parse", "HEAD"], false).ok()).flatten()
        .map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
    json!({"parts": list, "revision": revision, "resolved_in": if parts.is_empty() { Value::Null } else { json!(cwd) }})
}

#[cfg(test)]
mod attach_tests {
    use super::*;

    #[test]
    fn untracked_files_come_with_their_contents_within_limits() {
        let dir = std::env::temp_dir().join(format!("imp-untracked-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("new.rs"), "fn main() {}").unwrap();
        std::fs::write(dir.join("blob.bin"), [0u8, 1, 2]).unwrap();
        std::fs::write(dir.join("big.txt"), "x".repeat(150_000)).unwrap();
        let t = untracked_text(&dir.to_string_lossy(), "new.rs\nblob.bin\nbig.txt\n");
        assert!(t.contains("--- new.rs (new file)\nfn main() {}"), "{t}");
        assert!(t.contains("--- blob.bin (binary: not included)"), "{t}");
        assert!(t.contains("--- big.txt (146 KB: not included)"), "{t}");
        assert_eq!(untracked_text("x", ""), "");
        let rec = attachment_record(&[("the plan".into(), "abc".into())], &dir.to_string_lossy());
        assert_eq!(rec["parts"][0]["sha256"], "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// -- Helpers on remote hosts (2026-12-08) ------------------------------------------

/// The shell command that runs a Helper's `claude -p` on a host: in its
/// checkout, its pid left where a stop can find it, Claude Code called by
/// the host's own path (unquoted, so `$HOME` is the host's), a profile's
/// settings path double-quoted for the same reason.
pub(super) fn remote_run_command(id: &str, cwd: &str, claude: &str, cmd: &[String]) -> String {
    let q = crate::remote::sh_quote;
    let mut args = Vec::new();
    let mut settings_next = false;
    for a in cmd.iter().skip(1) {
        if settings_next {
            args.push(format!("\"{}\"", a.replace('"', "")));
            settings_next = false;
            continue;
        }
        settings_next = a == "--settings";
        args.push(q(a));
    }
    format!("mkdir -p \"$HOME/.claude/imperatorium/helpers\" && cd {} && echo $$ > \"$HOME/.claude/imperatorium/helpers/{id}.pid\" && \
             IMPERATORIUM_HELPER={id} IMPERATORIUM_HELPER_DEPTH=1 CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY=1 DISABLE_COST_WARNINGS=1 exec {claude} {}",
            q(cwd), args.join(" "))
}

/// End a Helper's run on a host by the pid it left.
fn remote_kill(host: &str, id: &str) {
    if !hp::valid_id(id) {
        return;
    }
    let pid = format!("\"$HOME/.claude/imperatorium/helpers/{id}.pid\"");
    let _ = crate::remote::run(host, &format!("kill $(cat {pid}) 2>/dev/null; rm -f {pid}; true"), None, 15.0);
}

/// A Helper's cost so far, priced on its host from its transcript there (the
/// host binary's `cost` op: the host's own CLAUDE_CONFIG_DIR, and only the
/// total crosses the link, not the whole file every half minute).
fn remote_cost(fleet: Option<&crate::remote::Fleet>, host: &str, sid: &str) -> Option<f64> {
    if !crate::sessions::valid_uuid(sid) {
        return None;
    }
    if let Some(Ok((cost, _))) = fleet.map(|f| f.cost(host, sid)) {
        return Some(cost);
    }
    // No channel to the host: the file itself, priced here.
    let text = remote_transcript_by_shell(host, sid, None).ok()?;
    (!text.trim().is_empty()).then(|| crate::costs::transcript_cost(&text).0)
}

/// A session's transcript on its host, by ssh: the newest copy under the
/// host's own Claude folder (CLAUDE_CONFIG_DIR there, else ~/.claude - it
/// was ~/.claude alone), its last `tail` bytes or all of it. Exit 4: none.
fn remote_transcript_by_shell(host: &str, sid: &str, tail: Option<usize>) -> Result<String, String> {
    let read = match tail {
        Some(n) => format!("tail -c {n} \"$f\""),
        None => "cat \"$f\"".to_string(),
    };
    let cmd = format!("f=$(ls -t \"${{CLAUDE_CONFIG_DIR:-$HOME/.claude}}\"/projects/*/{sid}.jsonl 2>/dev/null | head -1); [ -n \"$f\" ] || exit 4; {read}");
    let done = crate::remote::run(host, &cmd, None, 60.0)?;
    match done.code {
        0 => Ok(String::from_utf8_lossy(&done.stdout).into_owned()),
        4 => Err(format!("the asking session has no conversation on {host} yet")),
        c => {
            let said = crate::pyish::take(String::from_utf8_lossy(&done.stderr).trim(), 300);
            Err(format!("reading the conversation on {host}: {}", if said.is_empty() { format!("ssh exited {c}") } else { said }))
        }
    }
}

/// changes::make_worktree, on a host: a new worktree of the checkout at
/// `cwd`, from the branch it has out, under the main checkout's
/// `.claude/worktrees`. None when `cwd` is not a git repository.
pub(super) fn remote_worktree(host: &str, cwd: &str, name: &str) -> Result<Option<Value>, String> {
    let stem: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c.to_ascii_lowercase() } else { '-' })
        .collect::<String>().trim_matches('-').chars().take(40).collect();
    let stem = if stem.is_empty() { "helper".to_string() } else { stem };
    let script = format!(r#"cd {cwd} 2>/dev/null || exit 3
main=$(git worktree list --porcelain 2>/dev/null | head -1 | sed 's/^worktree //')
[ -n "$main" ] || exit 4
base=$(git symbolic-ref --quiet --short HEAD 2>/dev/null)
start=${{base:-$(git rev-parse HEAD)}}
leaf={stem}; n=1
while [ -e "$main/.claude/worktrees/$leaf" ] || git -C "$main" show-ref --verify --quiet "refs/heads/worktree-$leaf"; do
  n=$((n+1)); leaf={stem}-$n; [ $n -gt 99 ] && exit 5
done
git -C "$main" worktree add -q -b "worktree-$leaf" "$main/.claude/worktrees/$leaf" "$start" >&2 || exit 6
[ -n "$base" ] && git -C "$main" config "branch.worktree-$leaf.imperatoriumbase" "$base"
printf '%s\n%s\n%s\n%s\n%s\n' "$main/.claude/worktrees/$leaf" "worktree-$leaf" "$base" "$start" "$main""#, cwd = crate::remote::sh_quote(cwd));
    let done = crate::remote::run(host, &script, None, 60.0)?;
    match done.code {
        0 => {}
        4 => return Ok(None),
        3 => return Err(format!("{cwd} is not a folder on {host}")),
        _ => return Err(crate::pyish::take(String::from_utf8_lossy(&done.stderr).trim(), 300)),
    }
    let out = String::from_utf8_lossy(&done.stdout).into_owned();
    let l: Vec<&str> = out.lines().collect();
    if l.len() < 5 {
        return Err("the worktree was not made".into());
    }
    Ok(Some(json!({"path": l[0], "branch": l[1], "base": if l[2].is_empty() { Value::Null } else { json!(l[2]) },
                   "start": l[3], "main": l[4], "host": host})))
}

/// changes::drop_worktree, on a host.
fn remote_drop_worktree(host: &str, made: &Value) {
    let q = crate::remote::sh_quote;
    let (main, path, branch) = (made["main"].as_str().unwrap_or(""), made["path"].as_str().unwrap_or(""), made["branch"].as_str().unwrap_or(""));
    if main.is_empty() || path.is_empty() {
        return;
    }
    let _ = crate::remote::run(host, &format!("git -C {m} worktree remove --force {p}; git -C {m} branch -D {b}; true",
        m = q(main), p = q(path), b = q(branch)), None, 30.0);
}

impl Shared {
    /// A remote caller's attachments, read on its host: files and a diff
    /// from its checkout, last_reply and turns from its conversation there.
    fn remote_attachments(&self, host: &str, list: &[Attach], parent: Option<&str>, cwd: &str) -> Result<Vec<(String, String)>, String> {
        let q = crate::remote::sh_quote;
        let mut out = Vec::new();
        for a in list {
            match a {
                Attach::Files(files) => {
                    for f in files {
                        attachable(f)?;
                        let done = crate::remote::run(host, &format!("cd {} && s=$(wc -c < {f}) && [ \"$s\" -le 400000 ] && cat -- {f}",
                            q(cwd), f = q(f)), None, 20.0)?;
                        if done.code != 0 {
                            return Err(format!("{f}: not readable on {host}, or over 400 KB"));
                        }
                        out.push((f.clone(), String::from_utf8_lossy(&done.stdout).into_owned()));
                    }
                }
                Attach::Diff(base) => {
                    let script = format!(r#"cd {cwd} || exit 3
git rev-parse --git-dir >/dev/null 2>&1 || exit 4
git diff --no-color {base} --
echo "@@IMP-UNTRACKED@@"
git ls-files --others --exclude-standard | head -50 | while IFS= read -r f; do
  s=$(wc -c < "$f" 2>/dev/null || echo 0)
  if [ "$s" -gt 100000 ]; then printf '\n--- %s (%s KB: not included)\n' "$f" $((s/1024));
  elif grep -Iq . "$f" 2>/dev/null || [ "$s" -eq 0 ]; then printf '\n--- %s (new file)\n' "$f"; cat -- "$f";
  else printf '\n--- %s (binary: not included)\n' "$f"; fi
done"#, cwd = q(cwd), base = q(base));
                    let done = crate::remote::run(host, &script, None, 40.0)?;
                    if done.code == 4 {
                        return Err(format!("{cwd} on {host} is not a git repository, so there is no diff"));
                    }
                    if done.code != 0 {
                        return Err(format!("git diff on {host}: {}", crate::pyish::take(String::from_utf8_lossy(&done.stderr).trim(), 300)));
                    }
                    let all = String::from_utf8_lossy(&done.stdout).into_owned();
                    let (diff, new) = all.split_once("@@IMP-UNTRACKED@@").unwrap_or((&all, ""));
                    let mut text = if diff.trim().is_empty() { format!("(no changes against {base})") } else { diff.to_string() };
                    let new = without_secret_files(new);
                    if !new.trim().is_empty() {
                        text.push_str(&format!("\n\nNew files not yet added to git:{}", crate::pyish::take(&new, 400_000)));
                    }
                    out.push((format!("git diff {base}"), text));
                }
                Attach::LastReply | Attach::Turns(_) => {
                    let sid = parent.ok_or("last_reply and turns need the asking session, and none was found")?;
                    let n = match a { Attach::Turns(n) => *n, _ => 6 };
                    let (items, _) = self.fleet.as_ref().ok_or("no remote hosts")?.read(host, sid, (n * 4).max(12), Some(cwd))?;
                    let text = remote_turns_text(&items, a);
                    out.push((match a { Attach::Turns(n) => format!("the last {n} turns"), _ => "the last reply".into() },
                              text.ok_or("the conversation has no earlier reply to attach")?));
                }
                Attach::LastPlan => {
                    let sid = parent.ok_or("last_plan needs the asking session, and none was found")?;
                    let plan = remote_last_plan(self.fleet.as_deref(), host, sid)?.ok_or(
                        "this conversation has no plan (none was written in plan mode): put it in the brief, or attach last_reply")?;
                    out.push(("the plan".to_string(), plan));
                }
                // A start option (helper_start), not an attachment.
                Attach::Fork => {}
            }
        }
        Ok(out)
    }
}

/// A session's transcript on its host (2026-12-09: forks and last_plan for
/// remote sessions): the newest `<sid>.jsonl` under the host's
/// ~/.claude/projects, its last 16 MB (enough for the cut and the plan;
/// the fork itself resumes the whole file there).
fn remote_transcript(fleet: Option<&crate::remote::Fleet>, host: &str, sid: &str) -> Result<String, String> {
    if !crate::sessions::valid_uuid(sid) {
        return Err(format!("not a session id: {sid:?}"));
    }
    // The host binary's reader (its own CLAUDE_CONFIG_DIR, the copy every
    // reader takes); without a channel, the file by ssh.
    match fleet.map(|f| f.transcript(host, sid, 16_000_000)) {
        Some(Ok(text)) if !text.trim().is_empty() => Ok(text),
        Some(Ok(_)) => Err(format!("the asking session has no conversation on {host} yet")),
        Some(Err(e)) if e.contains("no conversation") => Err(format!("the asking session has no conversation on {host} yet")),
        _ => remote_transcript_by_shell(host, sid, Some(16_000_000)),
    }
}

/// The plan a remote session last wrote: its plan file on the host (the
/// slug its transcript names, in ~/.claude/plans), else the plan in the
/// conversation itself, as last_plan_of does here.
fn remote_last_plan(fleet: Option<&crate::remote::Fleet>, host: &str, sid: &str) -> Result<Option<String>, String> {
    let text = remote_transcript(fleet, host, sid)?;
    let tail_from = text.len().saturating_sub(512 * 1024);
    let tail_from = (tail_from..text.len()).find(|i| text.is_char_boundary(*i)).unwrap_or(text.len());
    let names = hp::plan_names(&text[tail_from..]);
    if !names.is_empty() {
        // The first of them that is there and not empty, after a line
        // naming it.
        let cmd = format!("for s in {}; do f=\"${{CLAUDE_CONFIG_DIR:-$HOME/.claude}}/plans/$s.md\"; if [ -s \"$f\" ]; then echo \"@@$s\"; cat -- \"$f\"; break; fi; done",
                          names.join(" "));
        let done = crate::remote::run(host, &cmd, None, 30.0)?;
        let out = String::from_utf8_lossy(&done.stdout).into_owned();
        if let Some((_, plan)) = out.split_once('\n').filter(|(head, _)| head.starts_with("@@")) {
            if !plan.trim().is_empty() {
                return Ok(Some(plan.to_string()));
            }
        }
    }
    let chain: Vec<Value> = crate::transcript::objects(&text, crate::transcript::Split::Newline).into_iter().map(Value::Object).collect();
    Ok(hp::last_plan(&chain))
}

/// From a remote conversation's items (the window's shape): the last full
/// reply before the turn in progress, or the last N turns as text.
fn remote_turns_text(items: &[Value], a: &Attach) -> Option<String> {
    // The turn that asks is the newest: it starts at the last item of yours.
    let last_you = items.iter().rposition(crate::conversation::starts_turn)?;
    let before = &items[..last_you];
    match a {
        Attach::Turns(n) => {
            let starts: Vec<usize> = before.iter().enumerate().filter(|(_, i)| crate::conversation::starts_turn(i)).map(|(k, _)| k).collect();
            let from = starts.len().checked_sub(*n).and_then(|k| starts.get(k)).copied().unwrap_or(0);
            let t = crate::mcp::conversation_text(&json!({"items": before[from..].to_vec()}));
            (!t.trim().is_empty()).then_some(t)
        }
        _ => {
            let reply: Vec<String> = before.iter().rev().take_while(|i| !crate::conversation::starts_turn(i))
                .filter(|i| i["speaker"] == "claude")
                .flat_map(|i| i["blocks"].as_array().cloned().unwrap_or_default())
                .filter(|b| b["kind"] == "text").filter_map(|b| b["text"].as_str().map(str::to_string))
                .collect::<Vec<_>>().into_iter().rev().collect();
            (!reply.is_empty()).then(|| reply.join("\n\n"))
        }
    }
}

#[cfg(test)]
mod remote_tests {
    use super::*;

    #[test]
    fn a_remote_run_is_the_same_command_in_the_hosts_checkout() {
        let cmd = hp::print_command("s-1", false, "haiku", Some("$HOME/.claude/imperatorium/profiles/openrouter.settings.json"), "read", None, None);
        let line = remote_run_command("h-0a1b2c", "/home/me/proj it", "$HOME/.local/bin/claude", &cmd);
        assert!(line.starts_with("mkdir -p \"$HOME/.claude/imperatorium/helpers\" && cd '/home/me/proj it' && echo $$ > \"$HOME/.claude/imperatorium/helpers/h-0a1b2c.pid\""), "{line}");
        assert!(line.contains("IMPERATORIUM_HELPER=h-0a1b2c IMPERATORIUM_HELPER_DEPTH=1"), "{line}");
        assert!(line.contains("exec $HOME/.local/bin/claude --settings \"$HOME/.claude/imperatorium/profiles/openrouter.settings.json\" -p --output-format json --session-id s-1 --model haiku"), "{line}");
        assert!(line.contains("'Bash(git diff:*)'"), "words that need it are quoted: {line}");
    }

    #[test]
    fn the_last_reply_and_turns_come_from_the_remote_items() {
        let items = vec![
            json!({"speaker": "you", "blocks": [{"kind": "text", "text": "plan it"}]}),
            json!({"speaker": "claude", "blocks": [{"kind": "text", "text": "Step 1"}, {"kind": "tool", "name": "Read", "summary": "a"}]}),
            json!({"speaker": "claude", "blocks": [{"kind": "text", "text": "Step 2"}]}),
            json!({"speaker": "you", "blocks": [{"kind": "text", "text": "review it with gpt"}]}),
            json!({"speaker": "claude", "blocks": [{"kind": "text", "text": "asking"}]}),
        ];
        assert_eq!(remote_turns_text(&items, &Attach::LastReply).unwrap(), "Step 1\n\nStep 2");
        let t = remote_turns_text(&items, &Attach::Turns(1)).unwrap();
        assert!(t.contains("[you] plan it") && t.contains("[claude] Step 2") && !t.contains("asking"), "{t}");
    }
}
