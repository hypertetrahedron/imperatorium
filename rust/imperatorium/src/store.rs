//! The dispatcher's state file, written: a port of `imperatorium/store.py`.
//!
//! Used only when the binary is given a state path of its own (`--state`),
//! or is the dispatcher (`serve --live`); without either it is the
//! read-only shadow and nothing here runs. Only `--live` may open the live
//! state file: a test dispatcher that wrote it would fight the real one.

use crate::locks::LockExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Map, Value};

const MAX_EVENTS: usize = 400;
/// Sessions whose provider profile is remembered.
const PROFILES_KEPT: usize = 2000;

pub struct Store {
    pub path: PathBuf,
    data: Mutex<Map<String, Value>>,
    /// The file is written outside `data`'s lock (a write can take most of
    /// a second while a reader holds the file and the rename is retried):
    /// each change is serialised under it with the next number, and the
    /// writer skips a copy older than the one already on disk.
    written: Mutex<u64>,
    seq: std::sync::atomic::AtomicU64,
    /// The newest copy whose write failed, and why: kept until a write
    /// lands (`retry_failed`, or the next change's own copy), and shown by
    /// `/api/health`. A leaf lock, taken after `written`.
    failed: Mutex<Option<(u64, Vec<u8>, String)>>,
    /// Each session's attention raises, counted (in memory: the state file's
    /// format stays as it is). A snapshot that read the state before a newer
    /// raise must not clear that raise (`clear_attention_seen`). A leaf lock,
    /// taken inside `data`'s.
    attention_revs: Mutex<std::collections::HashMap<String, u64>>,
}

fn empty() -> Map<String, Value> {
    json!({"tokens": {}, "events": [], "sessions": {}, "queue": {}, "prefs": {}, "dismissed": {}, "reviewed": {}})
        .as_object()
        .unwrap()
        .clone()
}

impl Store {
    /// Open (or start) the state at `path`. Err for the live state file.
    #[allow(dead_code)] // the tests; the server opens through open_as
    pub fn open(path: &Path) -> Result<Store, String> {
        Self::open_as(path, false)
    }

    /// `open`, or with `live` the live state file itself (`serve --live`).
    pub fn open_as(path: &Path, live_ok: bool) -> Result<Store, String> {
        let live = crate::paths::state_dir().join("state.json");
        let same = |a: &Path, b: &Path| {
            crate::paths::abs_normcase(&a.to_string_lossy())
                == crate::paths::abs_normcase(&b.to_string_lossy())
        };
        if !live_ok && same(path, &live) {
            return Err(format!(
                "{} is the live dispatcher's state; give this one its own",
                path.display()
            ));
        }
        // Beside it is no better: the Helpers, requests, Relays and watches
        // are kept in the state file's folder.
        if !live_ok && path.parent().zip(live.parent()).is_some_and(|(a, b)| same(a, b)) {
            return Err(format!(
                "{} is in the live dispatcher's folder, whose records it would share; give this one a folder of its own",
                path.display()
            ));
        }
        let mut data = empty();
        if let Some(loaded) = Self::load(path)? {
            for key in [
                "tokens",
                "events",
                "sessions",
                "queue",
                "prefs",
                "dismissed",
                "reviewed",
                "profiles",
            ] {
                if let Some(v) = loaded.get(key).filter(|v| v.is_object() || v.is_array()) {
                    data.insert(key.into(), v.clone());
                }
            }
        }
        Ok(Store {
            path: path.to_path_buf(),
            data: Mutex::new(data),
            written: Mutex::new(0),
            seq: std::sync::atomic::AtomicU64::new(0),
            failed: Mutex::new(None),
            attention_revs: Mutex::new(Default::default()),
        })
    }

    /// The state file's contents for `open_as`. None only when there is no
    /// file yet. A file that cannot be read (a virus scanner or backup
    /// holding it, a permission error) is retried and then refused: starting
    /// empty would overwrite the hook tokens, queue and profiles with the
    /// first change. A file that is not a JSON object is kept beside it as
    /// `state.json.corrupt-<time>` before starting fresh.
    fn load(path: &Path) -> Result<Option<Map<String, Value>>, String> {
        let mut last = None;
        let mut bytes = None;
        for attempt in 0..6u64 {
            match std::fs::read(path) {
                Ok(b) => {
                    bytes = Some(b);
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => last = Some(e),
            }
            std::thread::sleep(std::time::Duration::from_millis(100 * (attempt + 1)));
        }
        let Some(bytes) = bytes else {
            return Err(format!(
                "cannot read {}: {}; not starting with an empty state over it",
                path.display(),
                last.map(|e| e.to_string()).unwrap_or_default()
            ));
        };
        if let Ok(Value::Object(m)) = serde_json::from_slice::<Value>(&bytes) {
            return Ok(Some(m));
        }
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(None);
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let kept = path.with_file_name(format!("{name}.corrupt-{}-{}", crate::timing::now() as u64, std::process::id()));
        // create_new: an earlier kept copy is never overwritten.
        std::fs::OpenOptions::new().write(true).create_new(true).open(&kept)
            .and_then(|mut f| std::io::Write::write_all(&mut f, &bytes)).map_err(|e| {
            format!(
                "{} is not a JSON object and could not be kept as {}: {e}",
                path.display(),
                kept.display()
            )
        })?;
        eprintln!(
            "imperatorium: {} was not a JSON object; kept as {} and started fresh",
            path.display(),
            kept.display()
        );
        Ok(None)
    }

    /// Why the newest change is not on disk, while it is not.
    pub fn write_error(&self) -> Option<String> {
        self.failed.lk().as_ref().map(|(_, _, e)| e.clone())
    }

    /// Writes the copy whose write failed, if no later one has landed since.
    /// True when nothing is left unwritten.
    pub fn retry_failed(&self) -> bool {
        let copy = self.failed.lk().as_ref().map(|(seq, text, _)| (*seq, text.clone()));
        match copy {
            Some((seq, text)) => {
                self.flush(seq, &text);
                self.failed.lk().is_none()
            }
            None => true,
        }
    }

    /// A copy of everything (the tests; the server reads `parts`).
    #[cfg(test)]
    pub fn snapshot(&self) -> Map<String, Value> {
        self.data.lk().clone()
    }

    /// A copy of only these parts ("prefs", "queue", "events"...): a reader
    /// that needs one does not copy the whole state each time.
    pub fn parts(&self, keys: &[&str]) -> Map<String, Value> {
        let data = self.data.lk();
        keys.iter().filter_map(|k| data.get(*k).map(|v| (k.to_string(), v.clone()))).collect()
    }

    /// Store._flush_locked: an atomic replace (`paths::write_atomic`). `text`
    /// is copy number `seq`; nothing is written once a later copy is on disk
    /// (it has this change). A failed write is never patched over in place
    /// (a torn file loses everything at the next start): the copy is kept in
    /// `failed` and written by `retry_failed` or the next change.
    fn flush(&self, seq: u64, text: &[u8]) {
        let mut written = self.written.lk();
        if *written >= seq {
            return;
        }
        let dir = self
            .path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let _ = std::fs::create_dir_all(&dir);
        match crate::paths::write_atomic(&self.path, text) {
            Ok(()) => {
                *written = seq;
                let mut failed = self.failed.lk();
                if failed.as_ref().is_some_and(|(s, _, _)| *s <= seq) {
                    *failed = None;
                }
            }
            Err(e) => {
                let mut failed = self.failed.lk();
                if failed.as_ref().is_none_or(|(s, _, _)| *s < seq) {
                    if failed.is_none() {
                        eprintln!("imperatorium: cannot write {}: {e}", self.path.display());
                    }
                    *failed = Some((seq, text.to_vec(), e.to_string()));
                }
            }
        }
    }

    /// Runs `f` on the state; when it says it changed something, the file
    /// is written before this returns (by this call, or by a later change's
    /// that already holds this one), but outside the state's lock.
    fn with<R>(&self, f: impl FnOnce(&mut Map<String, Value>) -> (R, bool)) -> R {
        let (r, copy) = {
            let mut data = self.data.lk();
            let (r, dirty) = f(&mut data);
            // Compact: the whole state is written on every change, under
            // this lock; indenting it only made that slower and the file larger.
            let copy = dirty
                .then(|| serde_json::to_vec(&*data).ok())
                .flatten()
                .map(|text| (self.seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1, text));
            (r, copy)
        };
        if let Some((seq, text)) = copy {
            self.flush(seq, &text);
        }
        r
    }

    fn table<'a>(data: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
        if !data.get(key).is_some_and(Value::is_object) {
            data.insert(key.into(), json!({}));
        }
        data.get_mut(key).unwrap().as_object_mut().unwrap()
    }

    fn record<'a>(data: &'a mut Map<String, Value>, sid: &str) -> &'a mut Map<String, Value> {
        let sessions = Self::table(data, "sessions");
        if !sessions.get(sid).is_some_and(Value::is_object) {
            sessions.insert(sid.into(), json!({}));
        }
        sessions.get_mut(sid).unwrap().as_object_mut().unwrap()
    }

    /// Store.register: merge `meta` (None values dropped) and the token.
    pub fn register(&self, sid: &str, token: Option<&Value>, meta: &Map<String, Value>) {
        if sid.is_empty() {
            return;
        }
        self.with(|data| {
            if let Some(t) = token.filter(|t| crate::pyish::truthy(Some(t))) {
                Self::table(data, "tokens").insert(sid.into(), t.clone());
            }
            let rec = Self::record(data, sid);
            for (k, v) in meta {
                if !v.is_null() {
                    rec.insert(k.clone(), v.clone());
                }
            }
            rec.insert("seen_at".into(), json!(crate::timing::now()));
            ((), true)
        })
    }

    /// Store.raise_attention: the clock starts once.
    pub fn raise_attention(&self, sid: &str, reason: &str, kind: &str, meta: &Map<String, Value>) {
        if sid.is_empty() {
            return;
        }
        self.with(|data| {
            let rec = Self::record(data, sid);
            for (k, v) in meta {
                if !v.is_null() {
                    rec.insert(k.clone(), v.clone());
                }
            }
            if !rec.contains_key("attention_since") {
                rec.insert("attention_since".into(), json!(crate::timing::now()));
            }
            rec.insert("attention_reason".into(), json!(reason));
            rec.insert("attention_kind".into(), json!(kind));
            rec.insert("seen_at".into(), json!(crate::timing::now()));
            *self.attention_revs.lk().entry(sid.to_string()).or_default() += 1;
            ((), true)
        })
    }

    /// Every session's attention revision now. Read before the state a
    /// decision is made on: a raise in between then shows as a change.
    pub fn attention_revs(&self) -> std::collections::HashMap<String, u64> {
        self.attention_revs.lk().clone()
    }

    /// `clear_attention`, only if no raise came since revision `seen` was read.
    pub fn clear_attention_seen(&self, sid: &str, seen: u64) {
        self.with(|data| {
            if self.attention_revs.lk().get(sid).copied().unwrap_or(0) != seen {
                return ((), false);
            }
            let Some(Value::Object(rec)) = Self::table(data, "sessions").get_mut(sid) else {
                return ((), false);
            };
            let mut dropped = false;
            for k in ["attention_since", "attention_reason", "attention_kind"] {
                if let Some(v) = rec.shift_remove(k) {
                    dropped |= !v.is_null();
                }
            }
            ((), dropped)
        })
    }

    pub fn clear_attention(&self, sid: &str) {
        self.with(|data| {
            let Some(Value::Object(rec)) = Self::table(data, "sessions").get_mut(sid) else {
                return ((), false);
            };
            let mut dropped = false;
            for k in ["attention_since", "attention_reason", "attention_kind"] {
                if let Some(v) = rec.shift_remove(k) {
                    dropped |= !v.is_null();
                }
            }
            ((), dropped)
        })
    }

    /// Take these fields off a session's record, if it has them.
    pub fn drop_fields(&self, sid: &str, fields: &[&str]) {
        self.with(|data| {
            let Some(Value::Object(rec)) = Self::table(data, "sessions").get_mut(sid) else {
                return ((), false);
            };
            let mut dropped = false;
            for k in fields {
                dropped |= rec.shift_remove(*k).is_some();
            }
            ((), dropped)
        })
    }

    pub fn forget(&self, sid: &str) {
        self.with(|data| {
            Self::table(data, "tokens").shift_remove(sid);
            Self::table(data, "sessions").shift_remove(sid);
            ((), true)
        })
    }

    pub fn session(&self, sid: &str) -> Option<Map<String, Value>> {
        self.data
            .lk()
            .get("sessions")?
            .get(sid)?
            .as_object()
            .cloned()
    }

    /// `add_event` for an event built with `json!({...})`.
    pub fn add_event_json(&self, event: Value) {
        let Value::Object(event) = event else {
            panic!("an event is a JSON object");
        };
        self.add_event(event);
    }

    pub fn add_event(&self, mut event: Map<String, Value>) {
        if !event.contains_key("at") {
            event.insert("at".into(), json!(crate::timing::now()));
        }
        self.with(|data| {
            if !data.get("events").is_some_and(Value::is_array) {
                data.insert("events".into(), json!([]));
            }
            let events = data.get_mut("events").unwrap().as_array_mut().unwrap();
            events.push(Value::Object(event));
            if events.len() > MAX_EVENTS {
                let cut = events.len() - MAX_EVENTS;
                events.drain(..cut);
            }
            ((), true)
        })
    }

    /// Store.dismiss: hide a tile with no process until it starts again;
    /// it leaves the archive too.
    /// Store.mark_reviewed: a waiting session you have looked at, and when.
    pub fn mark_reviewed(&self, sid: &str, at: f64) {
        if sid.is_empty() {
            return;
        }
        const KEEP: usize = 500;
        self.with(|data| {
            let seen = Self::table(data, "reviewed");
            seen.insert(sid.into(), json!(at));
            if seen.len() > KEEP {
                let mut by_age: Vec<(String, f64)> =
                    seen.iter().map(|(k, v)| (k.clone(), v.as_f64().unwrap_or(0.0))).collect();
                by_age.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
                for (k, _) in by_age.into_iter().take(seen.len() - KEEP) {
                    seen.shift_remove(&k);
                }
            }
            ((), true)
        })
    }

    /// Forget that `sid` was reviewed, so its wait shows again; whether it
    /// had been.
    pub fn unmark_reviewed(&self, sid: &str) -> bool {
        self.with(|data| {
            let gone = Self::table(data, "reviewed").shift_remove(sid).is_some();
            (gone, gone)
        })
    }

    /// Which provider profile a session runs on (providers.rs): `None`
    /// records the Claude login. Kept apart from `sessions`, which a
    /// SessionEnd forgets: a resume of an ended session needs it. The
    /// oldest entries go past PROFILES_KEPT.
    pub fn set_profile(&self, sid: &str, profile: Option<&str>) {
        self.put_profile(sid, profile, false)
    }

    /// set_profile, the login recorded even with nothing before it: a
    /// session moved there whose transcript still ends on another
    /// provider's model.
    pub fn set_profile_always(&self, sid: &str, profile: Option<&str>) {
        self.put_profile(sid, profile, true)
    }

    fn put_profile(&self, sid: &str, profile: Option<&str>, always: bool) {
        if sid.is_empty() {
            return;
        }
        self.with(|data| {
            // The login is recorded only over an earlier profile: a machine
            // that never uses one keeps no table at all.
            if !always && profile.is_none() && !data.get("profiles").is_some_and(|t| t.get(sid).is_some()) {
                return ((), false);
            }
            let t = Self::table(data, "profiles");
            let want = json!(profile.unwrap_or(""));
            if t.get(sid) == Some(&want) {
                return ((), false);
            }
            // Re-inserted at the end, so the oldest are dropped first.
            t.shift_remove(sid);
            t.insert(sid.into(), want);
            while t.len() > PROFILES_KEPT {
                let Some(oldest) = t.keys().next().cloned() else { break };
                t.shift_remove(&oldest);
            }
            ((), true)
        })
    }

    /// Session `child` was started by a command of session `parent`
    /// (launches.rs): kept apart from `sessions`, as profiles are, so the
    /// Map still draws it after SessionEnd and a restart. Newest kept.
    pub fn set_launched(&self, child: &str, parent: &str, probable: bool) {
        if child.is_empty() || parent.is_empty() || child == parent {
            return;
        }
        self.with(|data| {
            let t = Self::table(data, "launched");
            let want = json!({"parent": parent, "probable": probable, "at": crate::timing::now()});
            if t.get(child).is_some_and(|v| v["parent"] == want["parent"] && v["probable"] == want["probable"]) {
                return ((), false);
            }
            t.shift_remove(child);
            t.insert(child.into(), want);
            while t.len() > PROFILES_KEPT {
                let Some(oldest) = t.keys().next().cloned() else { break };
                t.shift_remove(&oldest);
            }
            ((), true)
        })
    }

    /// Jobs a session's commands left to the machine's own scheduler
    /// (scheduled.rs `os_jobs`, from the PostToolUse hook): {session key:
    /// [job]}. Kept apart from `sessions`, as `launched` is, so a job
    /// outlives its session and a restart. A job deleted the same way leaves
    /// every session's list on that machine.
    pub fn note_os_jobs(&self, key: &str, host: Option<&str>, jobs: &[Value], tool_id: Option<&Value>, now: f64) {
        if key.is_empty() || jobs.is_empty() {
            return;
        }
        self.with(|data| {
            let t = Self::table(data, "os_scheduled");
            for j in jobs.iter().filter_map(Value::as_object) {
                if j.get("op").and_then(Value::as_str) == Some("delete") {
                    for list in t.values_mut().filter_map(Value::as_array_mut) {
                        list.retain(|x| !crate::scheduled::os_deletes(j, host, x));
                    }
                    continue;
                }
                let mut rec = j.clone();
                let id = crate::scheduled::os_id(j);
                rec.insert("id".into(), json!(id));
                rec.insert("created".into(), json!(now));
                rec.insert("host".into(), json!(host));
                rec.insert("tool_id".into(), tool_id.cloned().unwrap_or(Value::Null));
                if !t.get(key).is_some_and(Value::is_array) {
                    t.insert(key.into(), json!([]));
                }
                let list = t.get_mut(key).and_then(Value::as_array_mut).unwrap();
                list.retain(|x| x["id"] != json!(id));
                list.push(Value::Object(rec));
                let over = list.len().saturating_sub(crate::scheduled::OS_KEPT);
                list.drain(..over);
            }
            t.retain(|_, v| v.as_array().is_some_and(|a| !a.is_empty()));
            ((), true)
        })
    }

    /// What the machine said of a job (its next run, its state), or that it
    /// is gone (`next` None and `gone`): then it leaves the list.
    /// Only Windows tasks are checked (server/later.rs).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn set_os_job(&self, key: &str, id: &str, next: Option<f64>, state: &str, gone: bool, now: f64) {
        self.with(|data| {
            let t = Self::table(data, "os_scheduled");
            let Some(list) = t.get_mut(key).and_then(Value::as_array_mut) else { return ((), false) };
            let before = list.len();
            if gone {
                list.retain(|x| x["id"] != json!(id));
                let changed = list.len() != before;
                t.retain(|_, v| v.as_array().is_some_and(|a| !a.is_empty()));
                return ((), changed);
            }
            let Some(rec) = list.iter_mut().find(|x| x["id"] == json!(id)).and_then(Value::as_object_mut) else {
                return ((), false);
            };
            rec.insert("next_run".into(), next.map(|n| json!(n)).unwrap_or(Value::Null));
            rec.insert("state".into(), json!(state));
            rec.insert("checked_at".into(), json!(now));
            ((), true)
        })
    }

    /// Every job kept: {session key: [job]}.
    pub fn os_jobs(&self) -> Map<String, Value> {
        self.data.lk().get("os_scheduled").and_then(Value::as_object).cloned().unwrap_or_default()
    }

    /// Every recorded start by a command: {child: {parent, probable, at}}.
    pub fn launched(&self) -> Map<String, Value> {
        self.data.lk().get("launched").and_then(Value::as_object).cloned().unwrap_or_default()
    }

    /// The session's recorded profile: Some("") for the login, None when
    /// nothing was ever recorded for it.
    pub fn profile(&self, sid: &str) -> Option<String> {
        self.data.lk().get("profiles")?.get(sid)?.as_str().map(str::to_string)
    }

    pub fn reviewed(&self) -> Map<String, Value> {
        self.with(|data| (Self::table(data, "reviewed").clone(), false))
    }

    pub fn dismiss(&self, key: &str) {
        self.dismiss_running(key, None)
    }

    /// Off the list though its process `pid` still runs (the tile's "Remove
    /// anyway", 2026-12-08): it stays off while that process lives and
    /// comes back only for another one (a resume). With no pid, as dismiss.
    pub fn dismiss_running(&self, key: &str, pid: Option<&Value>) {
        self.with(|data| {
            let mark = match pid.filter(|p| !p.is_null()) {
                Some(p) => json!({"at": crate::timing::now(), "pid": p}),
                None => json!(crate::timing::now()),
            };
            Self::table(data, "dismissed").insert(key.into(), mark);
            let prefs = Self::table(data, "prefs");
            if let Some(Value::Array(archived)) = prefs.get("archived") {
                if archived.iter().any(|k| k.as_str() == Some(key)) {
                    let kept: Vec<Value> = archived
                        .iter()
                        .filter(|k| k.as_str() != Some(key))
                        .cloned()
                        .collect();
                    prefs.insert("archived".into(), Value::Array(kept));
                }
            }
            ((), true)
        })
    }

    /// Store.set_prefs: None removes a key.
    pub fn set_prefs(&self, changes: &Map<String, Value>) -> Value {
        self.with(|data| {
            let prefs = Self::table(data, "prefs");
            for (k, v) in changes {
                if v.is_null() {
                    prefs.shift_remove(k);
                } else {
                    prefs.insert(k.clone(), v.clone());
                }
            }
            (Value::Object(prefs.clone()), true)
        })
    }

    /// Store.enqueue: hold a prompt for a session. The id is random, not the
    /// clock, so two queued in one tick can be cancelled apart.
    pub fn enqueue(&self, sid: &str, prompt: &str, as_user: bool) -> Value {
        let mut raw = [0u8; 6];
        getrandom::getrandom(&mut raw).expect("random bytes");
        let id: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        let mut item = json!({"id": id, "prompt": prompt, "at": crate::timing::now()});
        if as_user {
            item["as_user"] = json!(true);
        }
        self.with(|data| {
            let queue = Self::table(data, "queue");
            match queue.get_mut(sid) {
                Some(Value::Array(q)) => q.push(item.clone()),
                _ => {
                    queue.insert(sid.into(), json!([item.clone()]));
                }
            }
            (item, true)
        })
    }

    /// A request's prompt (requests.rs), queued like any other and tagged so
    /// the queue says which request it delivers.
    pub fn enqueue_request(&self, sid: &str, prompt: &str, request: &str) -> Value {
        let mut raw = [0u8; 6];
        getrandom::getrandom(&mut raw).expect("random bytes");
        let id: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        let item = json!({"id": id, "prompt": prompt, "at": crate::timing::now(), "request": request});
        self.with(|data| {
            let queue = Self::table(data, "queue");
            match queue.get_mut(sid) {
                Some(Value::Array(q)) => q.push(item.clone()),
                _ => {
                    queue.insert(sid.into(), json!([item.clone()]));
                }
            }
            (item, true)
        })
    }

    /// Store.queued(sid): one session's queue.
    pub fn queued(&self, sid: &str) -> Vec<Value> {
        self.data
            .lk()
            .get("queue")
            .and_then(|q| q.get(sid))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    /// Store.queued(): every non-empty queue's key, in order.
    pub fn queued_keys(&self) -> Vec<String> {
        self.data
            .lk()
            .get("queue")
            .and_then(Value::as_object)
            .map(|q| {
                q.iter()
                    .filter(|(_, v)| v.as_array().is_some_and(|a| !a.is_empty()))
                    .map(|(k, _)| k.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Store.take_queued: pop the oldest queued prompt.
    #[cfg(test)]
    pub fn take_queued(&self, sid: &str) -> Option<Value> {
        self.with(|data| {
            let queue = Self::table(data, "queue");
            let Some(Value::Array(q)) = queue.get_mut(sid) else {
                return (None, false);
            };
            if q.is_empty() {
                return (None, false);
            }
            let item = q.remove(0);
            if q.is_empty() {
                queue.shift_remove(sid);
            }
            (Some(item), true)
        })
    }

    /// Store.requeue_front: put back a prompt whose delivery failed, saying why.
    #[cfg(test)]
    pub fn requeue_front(&self, sid: &str, item: &Value, error: Option<&str>) {
        let mut item = item.clone();
        if let Some(e) = error.filter(|e| !e.is_empty()) {
            item["error"] = json!(e);
        }
        self.with(|data| {
            let queue = Self::table(data, "queue");
            match queue.get_mut(sid) {
                Some(Value::Array(q)) => q.insert(0, item),
                _ => {
                    queue.insert(sid.into(), json!([item]));
                }
            }
            ((), true)
        })
    }

    /// Why the queued prompt `item_id` could not be handed on (it stays
    /// where it is, at the head).
    pub fn queue_error(&self, sid: &str, item_id: &Value, error: &str) {
        self.with(|data| {
            let queue = Self::table(data, "queue");
            let Some(Value::Array(q)) = queue.get_mut(sid) else { return ((), false) };
            let Some(item) = q.iter_mut().find(|i| i.get("id") == Some(item_id)) else { return ((), false) };
            item["error"] = json!(error);
            ((), true)
        })
    }

    /// Store.unqueue: drop one queued prompt; whether it was there.
    pub fn unqueue(&self, sid: &str, item_id: &Value) -> bool {
        self.with(|data| {
            let queue = Self::table(data, "queue");
            let q = queue
                .get(sid)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let kept: Vec<Value> = q
                .iter()
                .filter(|i| i.get("id") != Some(item_id))
                .cloned()
                .collect();
            if kept.len() == q.len() {
                return (false, false);
            }
            if kept.is_empty() {
                queue.shift_remove(sid);
            } else {
                queue.insert(sid.into(), Value::Array(kept));
            }
            (true, true)
        })
    }

    /// Moves one queued prompt `by` places (-1 earlier, 1 later), clamped to
    /// the ends; whether it was there. The order is the order they are sent in.
    pub fn move_queued(&self, sid: &str, item_id: &Value, by: i64) -> bool {
        self.with(|data| {
            let queue = Self::table(data, "queue");
            let Some(Value::Array(q)) = queue.get_mut(sid) else {
                return (false, false);
            };
            let Some(at) = q.iter().position(|i| i.get("id") == Some(item_id)) else {
                return (false, false);
            };
            let to = (at as i64 + by).clamp(0, q.len() as i64 - 1) as usize;
            if to == at {
                return (true, false);
            }
            let item = q.remove(at);
            q.insert(to, item);
            (true, true)
        })
    }

    pub fn undismiss(&self, key: &str) {
        self.with(|data| {
            let gone = Self::table(data, "dismissed")
                .shift_remove(key)
                .is_some_and(|v| !v.is_null());
            ((), gone)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_merges_and_attention_starts_once() {
        let dir = std::env::temp_dir().join(format!("imp-store-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Store::open(&dir.join("state.json")).unwrap();
        let meta = |v: Value| v.as_object().unwrap().clone();
        s.register(
            "a",
            Some(&json!("tok")),
            &meta(json!({"cwd": "C:/w", "name": null})),
        );
        assert!(!s.session("a").unwrap().contains_key("name"));
        s.raise_attention("a", "needs permission", "notification", &Map::new());
        let first = s.session("a").unwrap()["attention_since"].clone();
        s.raise_attention("a", "again", "notification", &Map::new());
        assert_eq!(s.session("a").unwrap()["attention_since"], first);
        s.clear_attention("a");
        assert!(!s.session("a").unwrap().contains_key("attention_since"));
        let reread = Store::open(&dir.join("state.json")).unwrap().snapshot();
        assert_eq!(reread["tokens"]["a"], "tok");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_live_state_is_refused() {
        assert!(Store::open(&crate::paths::state_dir().join("state.json")).is_err());
    }
}

/// test_core.py's StoreState, Reviewed.test_store_keeps_when and
/// AttentionBookkeeping.
#[cfg(test)]
mod core_tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(label: &str) -> Dir {
            static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let d = std::env::temp_dir().join(format!("imp-store-core-{label}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn state(&self) -> PathBuf {
            self.0.join("state.json")
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn meta(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn reviewed_keeps_when() {
        let d = Dir::new("reviewed");
        let s = Store::open(&d.state()).unwrap();
        s.mark_reviewed("a", 123.0);
        let again = Store::open(&d.state()).unwrap();
        assert_eq!(again.reviewed()["a"], json!(123.0));
        assert_eq!(again.reviewed().len(), 1);
        assert!(again.unmark_reviewed("a"));
        assert!(!again.unmark_reviewed("a"));
        assert!(Store::open(&d.state()).unwrap().reviewed().is_empty());
    }

    #[test]
    fn a_sessions_profile_outlives_the_session() {
        let d = Dir::new("profiles");
        let s = Store::open(&d.state()).unwrap();
        assert_eq!(s.profile("a"), None, "never recorded");
        s.register("a", None, &meta(json!({"cwd": "C:/x"})));
        s.set_profile("a", Some("openrouter"));
        s.set_profile("b", None);
        assert!(!s.snapshot().contains_key("profiles") || s.profile("b").is_none(), "nothing recorded for the login alone");
        s.set_profile("b", Some("x"));
        s.set_profile("b", None);
        s.forget("a");
        let again = Store::open(&d.state()).unwrap();
        assert_eq!(again.profile("a").as_deref(), Some("openrouter"));
        assert_eq!(again.profile("b").as_deref(), Some(""), "the login, recorded");
        // A session moved to the login is recorded there with nothing before.
        again.set_profile_always("c", None);
        assert_eq!(again.profile("c").as_deref(), Some(""));
        // Only the newest PROFILES_KEPT are kept.
        for i in 0..PROFILES_KEPT {
            again.set_profile(&format!("s{i}"), Some("x"));
        }
        assert_eq!(again.profile("a"), None);
        assert_eq!(again.profile(&format!("s{}", PROFILES_KEPT - 1)).as_deref(), Some("x"));
    }

    #[test]
    fn register_merges_and_ignores_none() {
        let d = Dir::new("register");
        let s = Store::open(&d.state()).unwrap();
        s.register("sid", Some(&json!("t")), &meta(json!({"cwd": "C:/x", "name": "first"})));
        s.register("sid", None, &meta(json!({"cwd": null, "name": "second"})));
        let rec = s.session("sid").unwrap();
        assert_eq!(rec["cwd"], "C:/x");
        assert_eq!(rec["name"], "second");
        assert_eq!(s.snapshot()["tokens"]["sid"], "t");
    }

    #[test]
    fn clear_attention_removes_the_key_and_tolerates_strangers() {
        let d = Dir::new("clear");
        let s = Store::open(&d.state()).unwrap();
        s.register("sid", None, &meta(json!({"attention_since": 123.0})));
        s.clear_attention("sid");
        assert!(!s.session("sid").unwrap().contains_key("attention_since"));
        s.clear_attention("unknown-sid"); // must not panic
        assert!(s.session("unknown-sid").is_none());
    }

    #[test]
    fn forget_drops_token_and_record() {
        let d = Dir::new("forget");
        let s = Store::open(&d.state()).unwrap();
        s.register("sid", Some(&json!("t")), &Map::new());
        s.forget("sid");
        let snap = s.snapshot();
        assert!(snap["tokens"].as_object().unwrap().is_empty());
        assert!(snap["sessions"].as_object().unwrap().is_empty());
        // and the file says so too
        let reread = Store::open(&d.state()).unwrap().snapshot();
        assert!(reread["tokens"].as_object().unwrap().is_empty());
    }

    #[test]
    fn events_are_capped() {
        let d = Dir::new("events");
        let s = Store::open(&d.state()).unwrap();
        for i in 0..520 {
            s.add_event_json(json!({"kind": format!("e{i}")}));
        }
        let events = s.snapshot()["events"].as_array().unwrap().clone();
        assert_eq!(events.len(), 400);
        // Stored oldest first (the API reverses them): the newest is last.
        assert_eq!(events.last().unwrap()["kind"], "e519");
        assert_eq!(events[0]["kind"], "e120");
    }

    #[test]
    fn a_corrupt_state_file_does_not_crash_startup() {
        let d = Dir::new("corrupt");
        std::fs::write(d.state(), "{not json").unwrap();
        let s = Store::open(&d.state()).unwrap();
        assert!(s.snapshot()["tokens"].as_object().unwrap().is_empty());
        // and it is usable afterwards
        s.register("a", Some(&json!("t")), &Map::new());
        assert_eq!(Store::open(&d.state()).unwrap().snapshot()["tokens"]["a"], "t");
    }

    #[test]
    fn a_corrupt_state_file_is_kept_beside_it_before_starting_fresh() {
        let d = Dir::new("kept");
        std::fs::write(d.state(), "{\"tokens\": {\"a\": \"t\"").unwrap();
        let s = Store::open(&d.state()).unwrap();
        assert!(s.snapshot()["tokens"].as_object().unwrap().is_empty());
        let kept: Vec<_> = std::fs::read_dir(&d.0)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("state.json.corrupt-"))
            .collect();
        assert_eq!(kept.len(), 1, "the unreadable state is kept, not overwritten");
        assert_eq!(std::fs::read_to_string(kept[0].path()).unwrap(), "{\"tokens\": {\"a\": \"t\"");
    }

    #[test]
    fn a_state_file_that_cannot_be_read_is_refused_not_replaced() {
        // A folder where the file should be: reading fails with something
        // other than "not found", as a sharing violation would.
        let d = Dir::new("unreadable");
        std::fs::create_dir_all(d.state()).unwrap();
        let err = Store::open(&d.state()).err().expect("refused");
        assert!(err.contains("not starting with an empty state"), "{err}");
    }

    #[test]
    fn a_failed_write_is_kept_and_written_later_not_marked_done() {
        let d = Dir::new("failed");
        let s = Store::open(&d.state()).unwrap();
        // The rename cannot land on a folder: every write fails.
        std::fs::create_dir_all(d.state()).unwrap();
        s.register("a", Some(&json!("t")), &Map::new());
        assert!(s.write_error().is_some(), "the failure is reported");
        assert!(!s.retry_failed(), "still failing");
        std::fs::remove_dir_all(d.state()).unwrap();
        assert!(s.retry_failed(), "written once the path is free");
        assert!(s.write_error().is_none());
        assert_eq!(Store::open(&d.state()).unwrap().snapshot()["tokens"]["a"], "t");
    }

    #[test]
    fn repeated_failures_do_not_restart_the_clock() {
        // Three 529s in four minutes: the age on the tile has to mean
        // "stuck since", not "failed again just now".
        let d = Dir::new("failures");
        let s = Store::open(&d.state()).unwrap();
        s.raise_attention("sid", "API overloaded - wait and retry", "failure", &Map::new());
        let first = s.session("sid").unwrap()["attention_since"].clone();
        std::thread::sleep(std::time::Duration::from_millis(5));
        s.raise_attention("sid", "API unavailable - retry", "failure", &Map::new());
        let rec = s.session("sid").unwrap();
        assert_eq!(rec["attention_since"], first);
        assert_eq!(rec["attention_reason"], "API unavailable - retry");
        assert_eq!(rec["attention_kind"], "failure");
    }

    #[test]
    fn clearing_drops_the_reason_with_the_flag() {
        let d = Dir::new("clearing");
        let s = Store::open(&d.state()).unwrap();
        s.raise_attention("sid", "API overloaded - wait and retry", "failure", &Map::new());
        s.clear_attention("sid");
        let rec = s.session("sid").unwrap();
        for key in ["attention_since", "attention_reason", "attention_kind"] {
            assert!(!rec.contains_key(key), "{key}");
        }
    }

    #[test]
    fn clearing_keeps_everything_else() {
        let d = Dir::new("keeps");
        let s = Store::open(&d.state()).unwrap();
        s.raise_attention("sid", "why", "failure", &meta(json!({"cwd": "Y:/x"})));
        s.clear_attention("sid");
        assert_eq!(s.session("sid").unwrap()["cwd"], "Y:/x");
    }
}

/// Ported from the Python suite (test_features.py `QueueStore`).
#[cfg(test)]
mod features_tests {
    use super::*;

    fn open(label: &str) -> (Store, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("imp-featstore-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (Store::open(&dir.join("state.json")).unwrap(), dir)
    }

    fn prompts(q: &[Value]) -> Vec<String> {
        q.iter().map(|i| i["prompt"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn features_the_queue_is_fifo_and_an_empty_one_leaves_the_map() {
        let (s, dir) = open("fifo");
        assert!(s.take_queued("nobody").is_none());
        s.enqueue("s1", "first", false);
        s.enqueue("s1", "second", false);
        assert_eq!(prompts(&s.queued("s1")), ["first", "second"]);
        assert_eq!(s.take_queued("s1").unwrap()["prompt"], "first");
        assert_eq!(s.queued("s1").len(), 1);
        s.take_queued("s1");
        assert_eq!(s.snapshot()["queue"], json!({}));
        assert!(s.queued_keys().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn features_requeue_front_puts_it_back_first_with_the_error() {
        let (s, dir) = open("requeue");
        s.enqueue("s1", "first", false);
        let item = s.take_queued("s1").unwrap();
        s.enqueue("s1", "second", false);
        s.requeue_front("s1", &item, Some("delivery failed"));
        let got = s.queued("s1");
        assert_eq!(got[0]["prompt"], "first");
        assert_eq!(got[0]["error"], "delivery failed");
        assert_eq!(got[1]["prompt"], "second");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn features_ids_are_unique_so_unqueue_removes_one_item_by_id() {
        let (s, dir) = open("unqueue");
        // Queued back to back, as in one clock tick.
        let a = s.enqueue("s1", "x", false);
        let b = s.enqueue("s1", "y", false);
        assert_ne!(a["id"], b["id"]);
        assert!(s.unqueue("s1", &a["id"]));
        assert_eq!(prompts(&s.queued("s1")), ["y"]);
        assert!(!s.unqueue("s1", &json!("no-such-id")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_queued_prompt_moves_earlier_or_later_and_stops_at_the_ends() {
        let (s, dir) = open("move");
        let a = s.enqueue("s1", "a", false);
        s.enqueue("s1", "b", false);
        let c = s.enqueue("s1", "c", false);
        assert!(s.move_queued("s1", &c["id"], -1));
        assert_eq!(prompts(&s.queued("s1")), ["a", "c", "b"]);
        assert!(s.move_queued("s1", &c["id"], -1));
        assert_eq!(prompts(&s.queued("s1")), ["c", "a", "b"]);
        // Already first: nothing moves, and it is still there.
        assert!(s.move_queued("s1", &c["id"], -1));
        assert_eq!(prompts(&s.queued("s1")), ["c", "a", "b"]);
        assert!(s.move_queued("s1", &a["id"], 5));
        assert_eq!(prompts(&s.queued("s1")), ["c", "b", "a"]);
        assert!(!s.move_queued("s1", &json!("gone"), 1));
        assert!(!s.move_queued("nobody", &a["id"], 1));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn features_the_queue_survives_a_reload_and_prefs_round_trip() {
        let (s, dir) = open("reload");
        s.enqueue("s1", "persisted", false);
        let changes = |v: Value| v.as_object().unwrap().clone();
        s.set_prefs(&changes(json!({"pinned": ["a", "b"], "group": "x"})));
        assert_eq!(s.snapshot()["prefs"], json!({"pinned": ["a", "b"], "group": "x"}));
        s.set_prefs(&changes(json!({"group": null})));
        assert_eq!(s.snapshot()["prefs"], json!({"pinned": ["a", "b"]}));
        let reloaded = Store::open(&dir.join("state.json")).unwrap();
        assert_eq!(reloaded.queued("s1")[0]["prompt"], "persisted");
        let _ = std::fs::remove_dir_all(dir);
    }
}
