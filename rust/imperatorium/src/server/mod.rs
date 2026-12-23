//! `imperatorium serve`: the dispatcher's HTTP API, ported endpoint by
//! endpoint (native port phase 3). Until the cutover it runs beside the
//! Python dispatcher as a shadow (port 8811 by default), and
//! `rust/conformance/shadow.py` sends both the same requests and compares
//! the answers. It reads config.json, state.json and the transcripts, and
//! writes nothing.
//!
//! Ported so far: GET /api/health, GET /api/conversation, GET /api/sessions.
//! Anything else is a 404, as the Python dispatcher answers an unknown path.
//!
//! The session rows are the Python dispatcher's `sessions()` less what only
//! it can know, because it is fed by POSTs this shadow never receives: a
//! tool hook's live activity, the statusline's usage, the mod's beats, and
//! the PR badges it polls `gh` for. Those come with step 2.

use crate::locks::{LockExt, RwLockExt};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};

use crate::pyish::{json_dumps_sorted, truthy};
use crate::registry::Row;
use crate::{
    activity, changes, conversation, costs, history, paths, procs, projects, registry, sessions,
    sessionstat, settings, ui,
};

mod admin;
mod alerts;
mod constellation;
mod conv;
mod deck;
mod dispatch;
mod fleet;
mod helpers;
mod hook;
mod later;
mod network;
mod prefs;
mod providers;
mod relay;
mod records;
mod remote_setup;
mod requests;
mod route;
mod snapshot;
mod spawn;
mod spend;
mod stopall;
mod taskmap;
mod views;

pub use self::conv::signature;
use self::conv::Cached;
use self::hook::{decisions, start_tunnels};
use self::prefs::{get, load_config, look};
use self::snapshot::{matrix_active, remote_key, Snap};

/// The dispatcher's state, shared by every request thread. Its methods are
/// spread over the child modules by what they do: `route` (GET and POST
/// dispatch), `hook` (tool hooks, the idle check, the mod's beats, tunnels),
/// `snapshot` (the session list, its cache and the event streams), `conv`
/// (the conversation cache and its views), `views` (read-only per-session
/// and fleet views), `prefs` (the Settings form), `spend` (budget, usage,
/// errors), `dispatch` (sending to sessions and the prompt queue) and
/// `alerts` (push and speech channels).
///
/// Locks. Each is held for a short critical section and none is held across
/// I/O on a request path except `snap_build`. Where two are ever held
/// together, the order is:
///
/// - `snap_build`, then `snap` and `changes`: `snap_of` holds `snap_build`
///   while the snapshot is built (which reads `config_live` and `doing` and
///   calls into `stats` and the other components' own locks), then stores
///   the result in `snap`. `snap` and `changes` are never held together:
///   `invalidate` takes them one after the other, and never `snap_build`,
///   so a build cannot hold up what invalidates it.
/// - `settings_lock`, then `config_live` (write), then, after that guard is
///   dropped, `snap`/`changes` (via `invalidate`) and `restart_needed`.
/// - `tunnels`, then each tunnel's own lock (`hosts_status` reads the
///   status while holding it).
///
/// `convs`, `paths`, `cost_history`, `errors_cache`, `tallies` and `doing`
/// are leaf locks: no other lock of this struct is taken while one is held
/// (`paths` and `convs` are taken one after the other, never nested), and
/// none is held across a call to `conversation()`. `filling` is a leaf too;
/// the per-session lock it hands out is held across one transcript parse
/// and taken before `convs`, never while any other lock is held. `changes` is paired with
/// the condvar `changed`, which waits on that mutex alone.
/// The mods' unsettled prompts, beside the state (`save_mod_outbox`).
const MOD_OUTBOX: &str = "mod-outbox.json";

pub struct Shared {
    /// Pushes and speech: counters, and what is scheduled.
    notifier: Arc<crate::notify::Notifier>,
    /// This Shared, for timers that outlive the request that set them.
    me: std::sync::OnceLock<std::sync::Weak<Shared>>,
    /// The Imperatorium mod in each session: its beats and the prompts
    /// waiting for it. Only with a store of our own: the token lives beside
    /// the state, and the live dispatcher's is not ours to answer for.
    modlink: Option<crate::modlink::ModLink>,
    /// What Claude Code says about its models and commands (claude_catalog).
    catalog: crate::claude_catalog::Catalog,
    /// Permission requests parked by the hook, waiting for the window.
    pending: crate::pending::Pending,
    /// Statusline readings and the account's windows (usage.Usage).
    usage: crate::usage::Usage,
    /// Usage from outside Imperatorium's view (unseen.rs).
    unseen: Mutex<crate::unseen::Unseen>,
    /// The state this dispatcher writes (`--state`, or the live file with
    /// `--live`). The read-only shadow that ran beside the Python dispatcher
    /// is gone: `serve` refuses to start without a state of its own.
    store: crate::store::Store,
    /// Tool events from hooks (activity.Live).
    live: crate::live::Live,
    /// Control.cost_history: the spend ledger, read incrementally.
    cost_history: Mutex<costs::History>,
    /// Control._errors (the whole answer, ERRORS_EVERY) and _tallies
    /// (each session's tally, until its transcript's size moves).
    errors_cache: Mutex<Option<(f64, f64, Value)>>,
    tallies: Mutex<HashMap<String, (Value, Value)>>,
    /// `--home`: where config.json is, read again for the Settings form.
    home: Option<String>,
    /// Each session's pull request, polled off the request path (prs.Tracker).
    prs: Arc<crate::prs::Tracker>,
    /// The dictation child (voice.Worker), when voice is on and the
    /// checkout has its venv. Only for a dispatcher with its own store.
    voice: Option<Arc<crate::voice::Worker>>,
    /// Handed to the pages when they load (ui._with_meta); never written down.
    window_token: String,
    history: history::Index,
    /// config.json as this process applies it: what was there at start, with
    /// the settings a save applies at once (Control._apply_settings).
    /// Shared, not copied, by each reader (`config()`); a save replaces it.
    config_live: std::sync::RwLock<Arc<Value>>,
    /// Processes a saved setting waits on (Control._restart_needed).
    restart_needed: Mutex<std::collections::BTreeSet<String>>,
    /// The Stream Deck surface's last poll (deck.rs).
    deck_beat: Mutex<Option<deck::DeckBeat>>,
    /// When Windows was last asked about the tasks sessions left (later.rs).
    os_jobs_checked: Mutex<Option<f64>>,
    settings_lock: Mutex<()>,
    /// Settings > Remote machines: the add under way or last finished.
    add_job: Mutex<remote_setup::AddJob>,
    /// Settings' `imperatorium ...` jobs (admin.rs), one per kind.
    jobs: Mutex<HashMap<&'static str, admin::CliJob>>,
    /// `serve --live`: the machine's own dispatcher, which may restart itself.
    serves_live: bool,
    boot: String,
    /// The dispatcher's snapshot cache, the rows still holding their tokens
    /// - only `public()` copies leave the process.
    snap: Mutex<Option<Arc<Snap>>>,
    /// The last snapshot built, kept through invalidate(): for readers that
    /// waited on its build (snapshot.rs snap_of).
    snap_last: Mutex<Option<Arc<Snap>>>,
    /// Held while a snapshot is built, so callers that find the cache stale
    /// together wait for one `claude agents` rather than each running one.
    snap_build: Mutex<()>,
    /// Bumped by invalidate(): a snapshot built before the last bump is
    /// stale, and the event streams wait on `changed` for the next one.
    changes: Mutex<u64>,
    changed: std::sync::Condvar,
    stats: sessionstat::Reader,
    /// _doing_line's cache: sid -> (when, line).
    doing: Mutex<HashMap<String, (f64, String)>>,
    /// convcache: the parsed conversations, least recently used first.
    convs: Mutex<indexmap::IndexMap<String, Arc<Cached>>>,
    /// convcache._filling: one lock per session being parsed, so polls that
    /// arrive together wait for one parse and share it.
    filling: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Transcripts parsed into `convs` since start (/api/health).
    parses: std::sync::atomic::AtomicU64,
    /// convcache._paths: each session's transcript, found once.
    paths: Mutex<HashMap<String, PathBuf>>,
    /// Sessions on other machines (remote.Fleet): only for a dispatcher with
    /// a store of its own and hosts in config.json. Polled once serve() has
    /// the port.
    fleet: Option<Arc<crate::remote::Fleet>>,
    /// Host name -> its hook tunnel, started by serve().
    tunnels: Mutex<HashMap<String, Arc<crate::remote::Tunnel>>>,
    /// The newest release, asked every few hours (gap J3).
    updates: Arc<crate::update::Checker>,
    /// Delayed jobs (the idle check after Stop), all on one thread.
    timer: crate::timer::Timer,
    /// Watches and proposed actions (fleet.rs), kept in fleet.json beside
    /// the state; in memory only for a shadow.
    book: Mutex<crate::fleet::Book>,
    /// What the watch loop saw at its last look. A leaf lock, as is `book`;
    /// the two are never held together.
    watch_mem: Mutex<crate::fleet::Memory>,
    /// Each Task Map node's states over the last two hours (taskmap.rs),
    /// sampled with the watches. A leaf lock.
    map_history: Mutex<crate::taskmap::History>,
    /// The Network area (network.rs): what each session's tool calls named
    /// and its processes connected to, the last hour. A leaf lock.
    network: Mutex<crate::network::Book>,
    /// Sessions started by a session's commands, not yet matched to one
    /// listed (launches.rs). A leaf lock.
    launches: Mutex<crate::launches::Book>,
    /// A resolver thread is running for the hosts named here, and what it
    /// found, taken in at the next sample.
    net_resolving: Arc<std::sync::atomic::AtomicBool>,
    net_found: Arc<Mutex<crate::network::Resolved>>,
    /// Provider profiles (providers.rs): each key's credit, and what failed.
    providers_live: Mutex<providers::ProviderLive>,
    /// Helpers: child sessions a session starts on another model
    /// (helpers.rs), and who waits for each.
    helpers: helpers::Helpers,
    /// Requests between sessions (requests.rs).
    requests: requests::Requests,
    /// Constellations (constellation.rs): sets of agents started from one file.
    constellations: constellation::Constellations,
    /// What `mod-outbox.json` last held: written only when it changes.
    outbox_saved: Mutex<String>,
    /// The record books' writer (records.rs).
    written: records::Written,
    /// The matrix as last worked out, and when (snapshot.rs matrix_shared).
    matrix_cache: Mutex<Option<(f64, Value)>>,
    /// policy.json as last read, by its (modified, size) (hook.rs policy).
    #[allow(clippy::type_complexity)]
    policy_cache: Mutex<Option<(Option<(Option<std::time::SystemTime>, u64)>, Value)>>,
    /// Queue drains: the sessions one is delivering to now, and when each
    /// last delivered (dispatch.rs drain_row). A leaf lock.
    draining: Mutex<(std::collections::HashSet<String>, HashMap<String, f64>)>,
}

impl Shared {
    pub fn new(home: Option<&str>, state: &str, live: bool) -> Self {
        let store = match crate::store::Store::open_as(std::path::Path::new(state), live) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("imperatorium: {e}");
                std::process::exit(2);
            }
        };
        let book_path = store.path.parent().map(crate::fleet::book_path);
        let boot: String = {
            let t = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            format!("{:x}{:x}", t.as_secs(), std::process::id())
        };
        let dir = store.path.parent().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        let catalog = {
            // Only the dispatcher itself runs a real claude; a test copy
            // reads a catalog put in its folder, or asks with the variable.
            let asked = std::env::var("IMPERATORIUM_CLAUDE_PROBE").is_ok_and(|v| !v.is_empty());
            crate::claude_catalog::Catalog::new(&dir, live || asked)
        };
        Shared {
            catalog,
            window_token: token_urlsafe(24),
            pending: Default::default(),
            notifier: Default::default(),
            me: Default::default(),
            modlink: match crate::modlink::load_token(&dir) {
                Ok(t) => Some(crate::modlink::ModLink::new(t)),
                Err(e) => {
                    eprintln!("imperatorium: no mod token: {e}");
                    None
                }
            },
            usage: {
                let cfg = load_config(home);
                let thresholds: Vec<f64> = cfg
                    .get("budget")
                    .and_then(|b| b.get("thresholds"))
                    .and_then(Value::as_array)
                    .filter(|a| !a.is_empty())
                    .map(|a| a.iter().filter_map(Value::as_f64).collect())
                    .unwrap_or_else(|| crate::usage::DEFAULT_THRESHOLDS.to_vec());
                crate::usage::Usage::new(thresholds, Some(dir.join("limits.json")), true, Self::now())
            },
            unseen: Mutex::new(crate::unseen::Unseen::new(Some(dir.join("unseen.json")))),
            store,
            live: crate::live::Live::default(),
            cost_history: Mutex::new(costs::History::new()),
            errors_cache: Mutex::new(None),
            tallies: Mutex::new(HashMap::new()),
            prs: Default::default(),
            updates: Default::default(),
            timer: crate::timer::Timer::new(),
            voice: {
                let cfg = load_config(home);
                match cfg.get("voice").filter(|v| v.is_object()) {
                    Some(block) => {
                        let settings = crate::voice::settings_from(Some(block));
                        let dir = paths::config_home(home);
                        if truthy(settings.get("enabled")) {
                            Some(crate::voice::Worker::new(settings, &dir))
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            },
            home: home.map(str::to_string),
            history: history::Index::new(),
            config_live: std::sync::RwLock::new(Arc::new({
                let c = load_config(home);
                crate::launch::set_cache_env(&c);
                c
            })),
            restart_needed: Default::default(),
            deck_beat: Default::default(),
            os_jobs_checked: Default::default(),
            settings_lock: Default::default(),
            add_job: Default::default(),
            jobs: Default::default(),
            serves_live: live,
            boot,
            snap: Mutex::new(None),
            snap_last: Mutex::new(None),
            snap_build: Mutex::new(()),
            changes: Mutex::new(0),
            changed: std::sync::Condvar::new(),
            stats: sessionstat::Reader::new(),
            doing: Mutex::new(HashMap::new()),
            convs: Mutex::new(indexmap::IndexMap::new()),
            filling: Mutex::new(HashMap::new()),
            parses: std::sync::atomic::AtomicU64::new(0),
            paths: Mutex::new(HashMap::new()),
            fleet: {
                let hosts = crate::remote::load_hosts(&load_config(home));
                (!hosts.is_empty())
                    .then(|| crate::remote::Fleet::new(hosts, crate::remote::poll_every()))
            },
            tunnels: Mutex::new(HashMap::new()),
            book: Mutex::new(crate::fleet::Book::open(book_path)),
            watch_mem: Mutex::new(crate::fleet::Memory::default()),
            map_history: Mutex::new(crate::taskmap::History::new()),
            network: Mutex::new(crate::network::Book::new()),
            launches: Mutex::new(crate::launches::Book::new()),
            net_resolving: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            net_found: Arc::new(Mutex::new(Vec::new())),
            providers_live: Mutex::new(providers::ProviderLive::default()),
            helpers: Default::default(),
            requests: Default::default(),
            constellations: Default::default(),
            outbox_saved: Mutex::new(String::new()),
            written: Default::default(),
            policy_cache: Mutex::new(None),
            matrix_cache: Mutex::new(None),
            draining: Default::default(),
        }
    }

    /// Everything kept for one session, dropped: what its SessionEnd hook
    /// does, and the sweep for one that ended without one.
    pub(super) fn forget_session(&self, key: &str) {
        self.store.forget(key);
        self.live.forget(key);
        self.usage.forget(key);
        if let Some(link) = &self.modlink {
            link.forget(key);
        }
        self.doing.lk().remove(key);
        self.paths.lk().remove(key);
        self.helpers.stopped_tasks.lk().remove(key);
    }

    /// Sessions that ended without a SessionEnd hook (a killed terminal, a
    /// crash) were kept for good, and every state write carried them
    /// (2026-12-12 review, P10): once an hour, one with no process on the
    /// list and no hook for a week is forgotten.
    fn sweep_gone(&self) {
        static LAST: std::sync::Mutex<f64> = std::sync::Mutex::new(0.0);
        {
            // The first an hour after start: a dispatcher just started (a
            // test's included) has not yet seen what is still running.
            let mut last = LAST.lk();
            if *last == 0.0 {
                *last = Self::now();
            }
            if Self::now() - *last < 3600.0 {
                return;
            }
            *last = Self::now();
        }
        let listed: std::collections::HashSet<String> = self.sessions(15.0).iter()
            .filter_map(|r| r.get("key").and_then(Value::as_str).map(str::to_string)).collect();
        let week_ago = Self::now() - 7.0 * 86400.0;
        let st = self.store.parts(&["sessions"]);
        let stale: Vec<String> = st.get("sessions").and_then(Value::as_object).into_iter().flatten()
            .filter(|(k, _)| !listed.contains(*k))
            .filter(|(_, r)| {
                let at = |f: &str| r.get(f).and_then(Value::as_f64).unwrap_or(0.0);
                at("seen_at").max(at("last_event_at")) < week_ago
            })
            .map(|(k, _)| k.clone())
            .collect();
        for k in &stale {
            self.forget_session(k);
        }
        if !stale.is_empty() {
            self.invalidate();
        }
    }

    /// Keep the mods' unsettled prompts beside the state: a prompt drained
    /// from the queue and offered to a session's mod is no longer queued, and
    /// a restart before the mod submits it would lose it (2026-12-12 review).
    pub(super) fn save_mod_outbox(&self) {
        let Some(link) = &self.modlink else { return };
        // The copy is taken under the writer's lock: two saves cannot write
        // an older outbox over a newer one.
        let mut saved = self.outbox_saved.lk();
        let text = link.outbox_json().to_string();
        if *saved == text {
            return;
        }
        match paths::write_atomic(&self.state_dir().join(MOD_OUTBOX), text.as_bytes()) {
            Ok(()) => *saved = text,
            Err(e) => eprintln!("imperatorium: cannot write {MOD_OUTBOX}: {e}"),
        }
    }

    /// What an earlier run had offered and no mod had settled, offered again,
    /// but not a request already declared over at this start, and not twice:
    /// a prompt also still queued (the restart came between the two writes)
    /// leaves the queue, the outbox copy being the one handed on.
    fn restore_mod_outbox(&self) {
        let Some(link) = &self.modlink else { return };
        let Ok(text) = std::fs::read_to_string(self.state_dir().join(MOD_OUTBOX)) else { return };
        let Ok(Value::Object(mut saved)) = serde_json::from_str::<Value>(&text) else { return };
        for (sid, items) in saved.iter_mut() {
            let Some(list) = items.as_array_mut() else { continue };
            list.retain(|i| {
                let over = i.get("request").and_then(Value::as_str).is_some_and(|r| self.request_over(r));
                if let Some(id) = i.get("id") {
                    self.store.unqueue(sid, id);
                }
                !over
            });
        }
        link.restore(&Value::Object(saved), Self::now(), 3600.0);
        self.save_mod_outbox();
    }

    /// Where the state file is, and decisions.jsonl beside it.
    fn state_dir(&self) -> PathBuf {
        self.store.path.parent().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
    }

    fn now() -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    }

}

/// A response body: a value to serialise, or JSON text already assembled.
pub enum Body {
    Json(Value),
    /// JSON text already assembled.
    Raw(String),
    /// Text of another type (a page): revalidated by ETag, never stored
    /// without asking, as its token, boot id and look can change.
    Text(String, &'static str),
    /// A compiled-in text file (a style or script) with its Cache-Control
    /// and version, which is its ETag.
    Static(&'static str, &'static str, &'static str, &'static str),
    /// Bytes served as they are (a font), with their Cache-Control.
    Bytes(&'static [u8], &'static str, &'static str),
}

impl Body {
    /// (bytes, Content-Type, Cache-Control, ETag)
    pub fn into_parts(self) -> (Vec<u8>, &'static str, &'static str, Option<String>) {
        const JSON: &str = "application/json; charset=utf-8";
        match self {
            Body::Json(v) => (
                serde_json::to_vec(&v).unwrap_or_else(|_| b"{}".to_vec()),
                JSON,
                "no-store",
                None,
            ),
            Body::Raw(t) => (t.into_bytes(), JSON, "no-store", None),
            Body::Text(t, ctype) => {
                use sha2::{Digest, Sha256};
                let sum = Sha256::digest(t.as_bytes());
                let tag: String = sum.iter().take(8).map(|b| format!("{b:02x}")).collect();
                (t.into_bytes(), ctype, "no-cache", Some(tag))
            }
            Body::Static(t, ctype, cache, v) => {
                (t.as_bytes().to_vec(), ctype, cache, Some(v.to_string()))
            }
            Body::Bytes(b, ctype, cache) => (b.to_vec(), ctype, cache, None),
        }
    }
}

/// Whether an If-None-Match header names `etag` (or is `*`), weak or not.
fn etag_matches(header: &str, etag: &str) -> bool {
    header
        .split(',')
        .map(|t| t.trim().trim_start_matches("W/").trim_matches('"'))
        .any(|t| t == "*" || t == etag)
}

/// secrets.token_urlsafe(n): n random bytes, base64url without padding.
pub fn token_urlsafe(n: usize) -> String {
    let mut bytes = vec![0u8; n];
    getrandom::getrandom(&mut bytes).expect("the OS random source is unavailable");
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let v = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        let take = chunk.len() + 1;
        for i in 0..take {
            out.push(A[((v >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// parse_qs: the first value of each key, percent- and plus-decoded.
fn parse_query(q: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for pair in q.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        out.entry(decode(k)).or_insert_with(|| decode(v));
    }
    out
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
                {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn serve(host: &str, port: u16, home: Option<&str>, state: &str, live: bool) -> i32 {
    let addr = format!("{host}:{port}");
    let server = match tiny_http::Server::http(&addr) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("imperatorium: cannot listen on {addr}: {e}");
            return 1;
        }
    };
    // `--port 0`: the system picks a free port (the integration tests run
    // many dispatchers side by side). Everything below, the Origin check
    // included, uses the port actually bound, and the "listening" line
    // below names it.
    let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(port);
    let addr = format!("{host}:{port}");
    let shared = Arc::new(Shared::new(home, state, live));
    let _ = shared.me.set(Arc::downgrade(&shared));
    shared.restore_mod_outbox();
    // Where the mod finds us, beside the token it reads (a test copy's in
    // its own folder, as its token is).
    if shared.modlink.is_some() {
        if let Some(dir) = shared.store.path.parent() {
            let url = crate::modlink::endpoint_url(host, port) + "\n";
            let _ = paths::write_atomic(&dir.join(crate::modlink::ENDPOINT_FILE), url.as_bytes());
        }
    }
    {
        // Only once the port is ours, as in Python: a second dispatcher that
        // failed to bind never runs a second set of gh calls or a model.
        shared.prs.start();
        if let Some(v) = &shared.voice {
            if truthy(v.settings.get("preload")) && v.missing().is_none() {
                v.warm();
            }
        }
        let warm = Arc::clone(&shared);
        std::thread::spawn(move || {
            // Control.warm_spend: read the transcripts once at start.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // 120 s at most, a quarter second at a time: the ledger's
                // lock is let go between slices, so the window's spend,
                // usage and matrix are not held up behind the first read.
                let started = std::time::Instant::now();
                while started.elapsed().as_secs_f64() < 120.0 {
                    let now = Shared::now();
                    let limits = warm.usage.summary(now)["limits"].clone();
                    if warm.spend(now, 0.25, &limits)["complete"] == json!(true) {
                        break;
                    }
                    std::thread::yield_now();
                }
            }));
        });
        if crate::account_spend::wanted() {
            // A usage-based Team or Enterprise login has an admin's monthly
            // budget that no statusline carries: ask Anthropic for it. A Pro
            // or Max login is asked for its windows, to catch usage from
            // outside Imperatorium's view (unseen.rs).
            let poller = Arc::clone(&shared);
            std::thread::spawn(move || {
                let mut failures = 0u32;
                loop {
                    let wait = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        poller.poll_account_spend(&mut failures)
                    }))
                    .unwrap_or_else(|_| crate::account_spend::every());
                    std::thread::sleep(std::time::Duration::from_secs_f64(wait));
                }
            });
        }
        // Provider profiles: the cached prices at once, then each key's
        // model list (daily) and credit (every few minutes) - only for a
        // profile with a key, so nothing is asked of a gateway nobody uses.
        shared.publish_cached_prices();
        {
            let poller = Arc::clone(&shared);
            std::thread::spawn(move || loop {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| poller.poll_providers(false)));
                std::thread::sleep(std::time::Duration::from_secs_f64(crate::timing::secs(providers::CREDIT_EVERY)));
            });
        }
        let me = Arc::downgrade(&shared);
        shared.updates.start(move || me.upgrade().map(|s| (*s.config()).clone()));
        let sweeper = Arc::clone(&shared);
        std::thread::spawn(move || {
            // A sweep that panics is tried again next time; each distinct
            // panic is reported once, not every 15 s.
            let mut seen = std::collections::HashSet::new();
            loop {
                std::thread::sleep(std::time::Duration::from_secs_f64(crate::timing::t().queue_sweep));
                let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    sweeper.sweep_queue()
                }));
                if let Err(e) = got {
                    let text = panic_text(&*e);
                    if seen.len() < 64 && seen.insert(text.clone()) {
                        eprintln!("imperatorium: sweep_queue panicked: {text}");
                    }
                }
            }
        });
        let watcher = Arc::clone(&shared);
        std::thread::spawn(move || {
            // The watches (fleet.rs): checked by the dispatcher, no model.
            let mut seen = std::collections::HashSet::new();
            loop {
                std::thread::sleep(std::time::Duration::from_secs_f64(crate::timing::secs(5.0)));
                let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    watcher.store.retry_failed();
                    watcher.sweep_gone();
                    watcher.check_watches();
                    watcher.map_sample()
                }));
                if let Err(e) = got {
                    let text = panic_text(&*e);
                    if seen.len() < 64 && seen.insert(text.clone()) {
                        eprintln!("imperatorium: check_watches panicked: {text}");
                    }
                }
            }
        });
        let netter = Arc::clone(&shared);
        std::thread::Builder::new().name("network".into()).spawn(move || {
            // The Network area's connections (network.rs): every 4 s, each
            // second while a tool call that names a host runs here.
            let mut seen = std::collections::HashSet::new();
            let mut tick: u64 = 0;
            loop {
                std::thread::sleep(std::time::Duration::from_secs_f64(crate::timing::secs(1.0)));
                tick += 1;
                if !tick.is_multiple_of(4) && !netter.network.lk().busy_here() {
                    continue;
                }
                let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| netter.network_sample()));
                if let Err(e) = got {
                    let text = panic_text(&*e);
                    if seen.len() < 64 && seen.insert(text.clone()) {
                        eprintln!("imperatorium: network_sample panicked: {text}");
                    }
                }
            }
        }).expect("network thread");
        if let Some(fleet) = &shared.fleet {
            // Each poll that lands wakes the window's streams.
            let me = Arc::downgrade(&shared);
            fleet.start(Arc::new(move || {
                if let Some(s) = me.upgrade() {
                    s.invalidate();
                }
            }));
            start_tunnels(&shared, fleet);
        }
    }
    {
        // History's first search read every transcript while the person
        // waited (2.6-3.4 s over 500 sessions: persona runs, 2026-11-24).
        // Read them once soon after start instead; a search that matches
        // nothing reads them all, within its own time budget.
        let me = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("history-warm".into())
            .spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs_f64(crate::timing::secs(3.0)));
                let read = |sid: &str| me.search_text(sid);
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    me.history.search_with("zq9xv7-history-warm-matches-nothing", 1, &crate::history::Filter::default(), &read)
                }));
            })
            .ok();
    }
    println!("imperatorium (native) listening on http://{addr}");
    // A fixed pool answers the ordinary requests, fed by a bounded queue:
    // a burst (or a client opening connections in a loop) gets a 503 rather
    // than a thread each. The two kinds that hold a connection open for long
    // - the window's event stream and a parked permission request - get a
    // thread of their own, counted against caps of their own, so they can
    // never starve the pool.
    //
    // tiny_http 0.12 sets no socket timeouts and offers no way to reach the
    // socket it accepted, so a client that stalls mid-body holds its worker
    // until it goes away; the pool bounds how many it can hold, and the
    // body read is capped in size (MAX_BODY) as before.
    let (tx, rx) = std::sync::mpsc::sync_channel::<tiny_http::Request>(QUEUED);
    let rx = Arc::new(Mutex::new(rx));
    for i in 0..WORKERS {
        let (rx, shared) = (Arc::clone(&rx), Arc::clone(&shared));
        std::thread::Builder::new()
            .name(format!("http-{i}"))
            .spawn(move || loop {
                let next = rx.lk().recv();
                match next {
                    Ok(request) => answer(request, &shared, port),
                    Err(_) => return,
                }
            })
            .expect("cannot start an HTTP worker");
    }
    let (streams, parked) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let helper_waits = Arc::new(AtomicUsize::new(0));
    for request in server.incoming_requests() {
        let (method, path) = route_of(&request);
        let long = if method == "GET" && path == "/api/stream" {
            Some((&streams, MAX_STREAMS))
        } else if method == "POST" && path == "/permission/park" {
            Some((&parked, MAX_PARKED))
        } else if (method == "GET" && (path == "/api/helper" || path == "/api/helper/wait")
                   // The query as the handler parses it: `w%61it=` is a wait too.
                   && parse_query(request.url().split_once('?').map(|(_, q)| q).unwrap_or("")).contains_key("wait"))
            || (method == "POST" && matches!(path.as_str(), "/api/x/send" | "/api/x/start" | "/api/x/wait")) {
            // A request's caller may wait for its reply, as for a Helper's.
            // A caller waiting for a Helper's answer, for up to 25 minutes.
            Some((&helper_waits, MAX_HELPER_WAITS))
        } else {
            None
        };
        if let Some((count, cap)) = long {
            let Some(slot) = Slot::take(count, cap) else {
                busy(request);
                continue;
            };
            let shared = Arc::clone(&shared);
            let spawned = std::thread::Builder::new().spawn(move || {
                let _slot = slot;
                answer(request, &shared, port);
            });
            if let Err(e) = spawned {
                eprintln!("imperatorium: cannot start a thread: {e}");
            }
            continue;
        }
        match tx.try_send(request) {
            Ok(()) => {}
            Err(std::sync::mpsc::TrySendError::Full(r))
            | Err(std::sync::mpsc::TrySendError::Disconnected(r)) => busy(r),
        }
    }
    0
}

/// Workers answering ordinary requests, and how many may wait for one.
const WORKERS: usize = 32;
const QUEUED: usize = 256;
/// Open `/api/stream` feeds (a window holds one each) and parked
/// permission requests (one per session asking) allowed at once.
const MAX_STREAMS: usize = 32;
const MAX_PARKED: usize = 64;
const MAX_HELPER_WAITS: usize = 32;
/// In-flight `/hook` requests on one host's tunnel listener.
const MAX_TUNNEL_HOOKS: usize = 16;
/// Permission requests one host may have waiting in the window at once.
const MAX_TUNNEL_PARKS: usize = 32;
/// Tool calls through a host's tunnel (requests.rs), which may wait long.
const MAX_TUNNEL_TOOLS: usize = 16;

/// A place in one of the capped counts, given back when dropped.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(count: &Arc<AtomicUsize>, cap: usize) -> Option<Slot> {
        let mut n = count.load(Ordering::Acquire);
        loop {
            if n >= cap {
                return None;
            }
            match count.compare_exchange_weak(n, n + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(Slot(Arc::clone(count))),
                Err(now) => n = now,
            }
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// (method, path without query or trailing slash)
fn route_of(request: &tiny_http::Request) -> (String, String) {
    let path = request
        .url()
        .split('?')
        .next()
        .unwrap_or("")
        .trim_end_matches('/')
        .to_string();
    (request.method().as_str().to_string(), path)
}

fn json_header() -> tiny_http::Header {
    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
        .expect("a static header")
}

/// Over a cap: 503, and the connection is not held.
fn busy(request: tiny_http::Request) {
    let body = json!({"error": "the dispatcher is busy, try again"}).to_string();
    let resp = tiny_http::Response::from_string(body)
        .with_status_code(503)
        .with_header(json_header());
    let _ = request.respond(resp);
}

/// What a caught panic said.
fn panic_text(e: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = e.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = e.downcast_ref::<String>() {
        s.clone()
    } else {
        "a panic without a message".to_string()
    }
}

/// One request on the main listener, start to end. A panic in a handler
/// answers 500 rather than dropping the connection, and is logged.
fn answer(mut request: tiny_http::Request, shared: &Arc<Shared>, port: u16) {
    let (method, path) = route_of(&request);
    if method == "GET" && path == "/api/stream" {
        let matrix = request
            .url()
            .split_once('?')
            .is_some_and(|(_, q)| q.split('&').any(|kv| kv == "matrix=1"));
        let mut writer = request.into_writer();
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            shared.stream(&mut *writer, matrix)
        }));
        if let Err(e) = got {
            eprintln!("imperatorium: GET /api/stream panicked: {}", panic_text(&*e));
        }
        return;
    }
    // Who is on the other end, for the requests that act for a caller
    // (requests.rs reads the connection's owning process from it).
    crate::peer::set_current(request.remote_addr().map(|a| (*a, port)));
    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if method == "POST" {
            let header = |name: &str| {
                request
                    .headers()
                    .iter()
                    .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
                    .map(|h| h.value.as_str().to_string())
            };
            let (origin, ctype) = (header("Origin"), header("Content-Type"));
            let window = header("X-Imperatorium-Window");
            let mod_token = header("X-Imperatorium-Mod");
            // No more than the route takes, plus a byte to tell it was over:
            // 32 MiB of audio for dictation, 4 MiB of JSON for anything else
            // (32 workers reading 32 MiB each was a gigabyte).
            let limit: u64 = if path.trim_end_matches('/') == "/api/transcribe" { 32 << 20 } else { 4 << 20 };
            let mut body = Vec::new();
            let _ = std::io::Read::read_to_end(&mut std::io::Read::take(request.as_reader(), limit + 1), &mut body);
            let p = if path.is_empty() {
                "/".to_string()
            } else {
                path.clone()
            };
            shared.post(
                &p,
                origin.as_deref(),
                ctype.as_deref(),
                &body,
                port,
                window.as_deref(),
                mod_token.as_deref(),
            )
        } else {
            shared.handle(&method, request.url())
        }
    }));
    let (code, body) = got.unwrap_or_else(|e| {
        eprintln!("imperatorium: {method} {path} panicked: {}", panic_text(&*e));
        (500, Body::Json(json!({"error": "internal error"})))
    });
    let (bytes, ctype, cache, etag) = body.into_parts();
    let unchanged = code == 200
        && method == "GET"
        && etag.as_deref().is_some_and(|tag| {
            request
                .headers()
                .iter()
                .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("If-None-Match"))
                .is_some_and(|h| etag_matches(h.value.as_str(), tag))
        });
    let (code, bytes) = if unchanged { (304, Vec::new()) } else { (code, bytes) };
    // Content-Length, as the Python dispatcher sends: tiny_http goes
    // chunked above 32 KiB by default, and a conversation is often
    // several hundred.
    let mut resp = tiny_http::Response::from_data(bytes)
        .with_chunked_threshold(usize::MAX)
        .with_status_code(code)
        .with_header(
            tiny_http::Header::from_bytes(&b"Content-Type"[..], ctype.as_bytes())
                .expect("a static header"),
        )
        .with_header(
            tiny_http::Header::from_bytes(&b"Cache-Control"[..], cache.as_bytes())
                .expect("a static header"),
        );
    if let Some(tag) = etag {
        if let Ok(h) = tiny_http::Header::from_bytes(&b"ETag"[..], format!("\"{tag}\"").as_bytes()) {
            resp.add_header(h);
        }
    }
    let _ = request.respond(resp);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_capped_and_given_back() {
        let count = Arc::new(AtomicUsize::new(0));
        let a = Slot::take(&count, 2).unwrap();
        let _b = Slot::take(&count, 2).unwrap();
        assert!(Slot::take(&count, 2).is_none());
        drop(a);
        assert!(Slot::take(&count, 2).is_some());
        assert_eq!(count.load(Ordering::Acquire), 1);
    }

    #[test]
    fn etags_match_as_browsers_send_them() {
        assert!(etag_matches("\"abc\"", "abc"));
        assert!(etag_matches("W/\"abc\", \"def\"", "def"));
        assert!(etag_matches("*", "abc"));
        assert!(!etag_matches("\"abd\"", "abc"));
    }

    #[test]
    fn query_strings() {
        let q = parse_query("session=a%2Db&known=x+y&blocks=400&session=ignored");
        assert_eq!(q["session"], "a-b");
        assert_eq!(q["known"], "x y");
        assert_eq!(q["blocks"], "400");
    }

}
