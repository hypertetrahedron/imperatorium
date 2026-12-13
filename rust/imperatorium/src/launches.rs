//! Sessions a session's commands started (2026-12-12, user request; seen
//! live: imp-net-probe and imp-net-probe2, started by a session through
//! `ssh developmenthost1 '... claude --bg -n imp-net-probe ...'`, were drawn
//! on the Task Map as if on their own).
//!
//! The PostToolUse hook, on the session's machine, reads from a Bash or
//! PowerShell call the Claude Code sessions it started: each `claude --bg`,
//! `claude -p` or `claude --resume` (the host from an `ssh <host>` around
//! it, and its `-n` name), and from the output the id `claude --bg` prints
//! (`claude stop b27d9c75`). The dispatcher matches them to the sessions it
//! lists: by id exactly, else by name on that host within a few minutes of
//! the call (drawn as "probably started by"). A match is kept in the store
//! (`launched`), so it outlives the hour and a restart.
//!
//! Not from the environment: a `claude --bg` session is the child of Claude
//! Code's own supervisor process, not of the caller, and carries nothing of
//! it (checked 2026-12-12).

use std::collections::HashSet;

use serde_json::{json, Map, Value};

use crate::network::{clean_host, operands, program_and_args, program_name, shell_line, simple_commands};

/// How long an unmatched launch waits for its session to be listed.
const PENDING_S: f64 = 600.0;
/// A name match: the session started this long before or after the call.
const NAME_BEFORE_S: f64 = 30.0;
const NAME_AFTER_S: f64 = 300.0;
/// Launches one call may report.
const MAX_LAUNCHES: usize = 8;

/// One session a command started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    /// The host it was started on, from `ssh <host>`; None: where the
    /// command ran.
    pub host: Option<String>,
    /// Its id (or the start of it), from what `claude --bg` printed.
    pub id: Option<String>,
    /// Its `-n` / `--name`.
    pub name: Option<String>,
    /// bg, print, resume or interactive.
    pub mode: &'static str,
}

const MODES: &[&str] = &["bg", "print", "resume", "interactive"];

impl Launch {
    pub fn json(&self) -> Value {
        let mut v = json!({"mode": self.mode});
        for (k, val) in [("host", &self.host), ("id", &self.id), ("name", &self.name)] {
            if let Some(x) = val {
                v[k] = json!(x);
            }
        }
        v
    }

    /// From a hook's `started` entry: only well-formed, short values pass.
    pub fn from_json(v: &Value) -> Option<Launch> {
        let mode = MODES.iter().copied().find(|m| Some(*m) == v.get("mode").and_then(Value::as_str))?;
        let host = match v.get("host").and_then(Value::as_str).filter(|h| !h.is_empty()) {
            Some(h) => Some(clean_host(h)?.0),
            None => None,
        };
        let id = match v.get("id").and_then(Value::as_str).filter(|i| !i.is_empty()) {
            Some(i) if is_id(i) => Some(i.to_lowercase()),
            Some(_) => return None,
            None => None,
        };
        let name = match v.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
            Some(n) if n.chars().count() <= 80 && !n.chars().any(char::is_control) => Some(n.to_string()),
            Some(_) => return None,
            None => None,
        };
        Some(Launch { host, id, name, mode })
    }
}

/// A session id or the start of one: 8 to 36 hex digits and dashes.
fn is_id(s: &str) -> bool {
    (8..=36).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-') && !s.starts_with('-')
}

/// `claude`'s subcommands that start no session.
const NOT_A_START: &[&str] = &[
    "agents", "stop", "logs", "attach", "mcp", "plugin", "plugins", "update", "doctor", "config", "install", "setup-token",
    "migrate-installer", "auth", "login", "logout", "help", "version",
];

/// The sessions a command line starts, with the host each starts on.
pub fn launches(cmd: &str, posix: bool) -> Vec<Launch> {
    let mut out = Vec::new();
    walk(cmd, posix, None, 0, &mut out);
    out
}

fn walk(cmd: &str, posix: bool, host: Option<&str>, depth: usize, out: &mut Vec<Launch>) {
    for words in simple_commands(cmd, posix) {
        let Some((prog, args)) = program_and_args(&words) else { continue };
        if depth < 3 {
            if let Some((inner, inner_posix)) = shell_line(&prog, &args) {
                walk(&inner, inner_posix, host, depth + 1, out);
                continue;
            }
            // `ssh host 'cd x && claude --bg ...'`: the rest runs there.
            if prog == "ssh" || prog == "autossh" {
                let ops = operands(&args, "BbcDEeFIiJLlmOopQRSWw", |_, _| {});
                if let (Some(dest), true) = (ops.first().and_then(|d| clean_host(d)).map(|(h, _)| h), ops.len() > 1) {
                    walk(&ops[1..].join(" "), true, Some(&dest), depth + 1, out);
                }
                continue;
            }
        }
        if program_name(&prog) == "claude" {
            if let Some(l) = claude_start(&args, host) {
                out.push(l);
            }
        }
    }
}

/// `claude [flags] [prompt]` as a start, or None for a subcommand.
fn claude_start(args: &[String], host: Option<&str>) -> Option<Launch> {
    let has = |names: &[&str]| args.iter().any(|a| names.contains(&a.as_str()));
    if has(&["--version", "-v", "--help", "-h"]) {
        return None;
    }
    if args.first().is_some_and(|a| NOT_A_START.contains(&a.as_str())) {
        return None;
    }
    let mut name = None;
    for (i, a) in args.iter().enumerate() {
        if a == "-n" || a == "--name" {
            name = args.get(i + 1).cloned();
        } else if let Some(v) = a.strip_prefix("--name=") {
            name = Some(v.to_string());
        }
    }
    let mode = if has(&["--bg", "--background"]) {
        "bg"
    } else if has(&["-p", "--print"]) {
        "print"
    } else if has(&["--resume", "-r", "--continue", "-c"]) {
        "resume"
    } else {
        "interactive"
    };
    Some(Launch { host: host.map(str::to_string), id: None, name: name.filter(|n| !n.is_empty()), mode })
}

/// The session ids `claude --bg` printed: `claude stop|attach|logs <id>`,
/// first seen first.
pub fn ids_in(output: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for marker in ["claude stop ", "claude attach ", "claude logs "] {
        let mut from = 0;
        while let Some(i) = output[from..].find(marker) {
            let at = from + i + marker.len();
            let id: String = output[at..].chars().take_while(|c| c.is_ascii_hexdigit() || *c == '-').collect();
            if is_id(&id) {
                let id = id.to_lowercase();
                let short: String = id.chars().take(8).collect();
                if !out.iter().any(|o| o.starts_with(&short)) {
                    out.push(id);
                }
            }
            from = at;
        }
    }
    out
}

/// The sessions a PostToolUse call started, for the hook's `started`.
/// `response` is the call's `tool_response` (Bash's {stdout, stderr}).
pub fn from_call(tool: &str, input: &Map<String, Value>, response: Option<&Value>) -> Vec<Value> {
    if !matches!(tool, "Bash" | "PowerShell") {
        return vec![];
    }
    let Some(cmd) = input.get("command").and_then(Value::as_str) else { return vec![] };
    let mut found = launches(cmd, tool == "Bash");
    if found.is_empty() {
        return vec![];
    }
    let text = match response {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(o)) => ["stdout", "stderr", "output"].iter()
            .filter_map(|k| o.get(*k).and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    };
    // Each id printed goes to the background starts, in order.
    let mut ids = ids_in(&text).into_iter();
    for l in found.iter_mut().filter(|l| l.mode == "bg") {
        l.id = ids.next();
    }
    found.iter().take(MAX_LAUNCHES).map(Launch::json).collect()
}

/// A session as the matching sees it.
pub struct Listed<'a> {
    pub key: &'a str,
    pub host: Option<&'a str>,
    pub sid: &'a str,
    pub name: Option<&'a str>,
    /// When it started (seconds).
    pub started: Option<f64>,
}

struct Pending {
    parent: String,
    launch: Launch,
    at: f64,
}

/// Launches not yet matched to a session.
#[derive(Default)]
pub struct Book {
    pending: Vec<Pending>,
}

/// A match: (child key, parent key, matched by name only).
pub type Matched = (String, String, bool);

impl Book {
    pub fn new() -> Self {
        Self::default()
    }

    /// A hook's `started` from session `parent` on `caller_host` (None:
    /// this machine): a launch with no host of its own started where its
    /// command ran.
    pub fn note(&mut self, parent: &str, caller_host: Option<&str>, started: &[Value], now: f64) {
        for l in started.iter().take(MAX_LAUNCHES).filter_map(Launch::from_json) {
            if l.id.is_none() && l.name.is_none() {
                continue;
            }
            let mut launch = l;
            if launch.host.is_none() {
                launch.host = caller_host.map(str::to_string);
            }
            self.pending.push(Pending { parent: parent.to_string(), launch, at: now });
        }
        if self.pending.len() > 200 {
            self.pending.drain(..self.pending.len() - 200);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Match what waits to the sessions listed; `known` are the keys that
    /// already have a parent. Matched launches are done with; unmatched
    /// ones wait ten minutes.
    pub fn take_matches(&mut self, rows: &[Listed], known: &HashSet<String>, now: f64) -> Vec<Matched> {
        let mut out: Vec<Matched> = Vec::new();
        let mut taken: HashSet<String> = known.clone();
        let same_host = |a: Option<&str>, b: Option<&str>| a.map(str::to_lowercase) == b.map(str::to_lowercase);
        self.pending.retain(|p| {
            let l = &p.launch;
            let hit = match &l.id {
                Some(id) => rows.iter().find(|r| {
                    same_host(r.host, l.host.as_deref()) && r.sid.to_lowercase().starts_with(id.as_str()) && r.key != p.parent
                }).map(|r| (r.key, false)),
                None => rows.iter()
                    .filter(|r| same_host(r.host, l.host.as_deref()) && r.key != p.parent && !taken.contains(r.key))
                    .filter(|r| r.name.is_some() && r.name == l.name.as_deref())
                    .filter_map(|r| r.started.filter(|t| *t >= p.at - NAME_BEFORE_S && *t <= p.at + NAME_AFTER_S).map(|t| (r, (t - p.at).abs())))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(r, _)| (r.key, true)),
            };
            match hit {
                Some((key, probable)) => {
                    taken.insert(key.to_string());
                    out.push((key.to_string(), p.parent.clone(), probable));
                    false
                }
                None => now - p.at <= PENDING_S,
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn a_command_names_the_sessions_it_starts_and_where() {
        let l = launches("ssh -o BatchMode=yes developmenthost1 'cd /home/les/x && ~/.local/bin/claude --bg --model haiku -n imp-net-probe \"do it\"'", true);
        assert_eq!(l, vec![Launch { host: Some("developmenthost1".into()), id: None, name: Some("imp-net-probe".into()), mode: "bg" }]);
        assert_eq!(launches("claude -p 'hi' --name=quick", true)[0], Launch { host: None, id: None, name: Some("quick".into()), mode: "print" });
        assert_eq!(launches("claude --resume abc", true)[0].mode, "resume");
        assert!(launches("claude agents --json --all; claude stop b27d9c75; claude --version", true).is_empty(), "no session started");
        assert!(launches("echo claude --bg", true).is_empty());
        assert_eq!(launches(r#"bash -c "claude --bg -n inner x""#, true)[0].name.as_deref(), Some("inner"));
    }

    #[test]
    fn the_id_comes_from_what_claude_bg_printed() {
        let out = "Started a background session\n  claude attach b27d9c75    open in this terminal\n  claude logs b27d9c75      show recent output\n  claude stop b27d9c75      stop this session\n";
        assert_eq!(ids_in(out), vec!["b27d9c75"]);
        let input = obj(json!({"command": "ssh devhost 'claude --bg -n p1 x'"}));
        let got = from_call("Bash", &input, Some(&json!({"stdout": out, "stderr": ""})));
        assert_eq!(got, vec![json!({"mode": "bg", "host": "devhost", "id": "b27d9c75", "name": "p1"})]);
        assert!(from_call("Read", &input, None).is_empty());
        assert!(from_call("Bash", &obj(json!({"command": "ls"})), Some(&json!({"stdout": out}))).is_empty(), "an id with no start in the command is nothing");
    }

    #[test]
    fn hook_entries_are_checked() {
        assert!(Launch::from_json(&json!({"mode": "bg", "id": "b27d9c75"})).is_some());
        assert!(Launch::from_json(&json!({"mode": "evil", "id": "b27d9c75"})).is_none());
        assert!(Launch::from_json(&json!({"mode": "bg", "id": "not-hex!"})).is_none());
        assert!(Launch::from_json(&json!({"mode": "bg", "host": "a b"})).is_none());
        assert!(Launch::from_json(&json!({"mode": "bg", "name": "x".repeat(81)})).is_none());
    }

    #[test]
    fn launches_match_by_id_else_by_name_and_time() {
        let mut b = Book::new();
        b.note("P", None, &[json!({"mode": "bg", "host": "dev", "id": "b27d9c75", "name": "p1"}), json!({"mode": "bg", "host": "dev", "name": "p2"})], 1000.0);
        b.note("H", Some("dev"), &[json!({"mode": "print", "name": "local-to-dev"})], 1000.0);
        let rows = [
            Listed { key: "dev/b27d9c75-aaaa", host: Some("dev"), sid: "b27d9c75-aaaa", name: Some("p1"), started: Some(1001.0) },
            Listed { key: "dev/2222", host: Some("dev"), sid: "2222", name: Some("p2"), started: Some(990.0) },
            Listed { key: "dev/old", host: Some("dev"), sid: "old", name: Some("p2"), started: Some(100.0) },
            Listed { key: "here", host: None, sid: "here", name: Some("p2"), started: Some(1000.0) },
            Listed { key: "dev/3333", host: Some("dev"), sid: "3333", name: Some("local-to-dev"), started: Some(1002.0) },
        ];
        let mut got = b.take_matches(&rows, &HashSet::new(), 1005.0);
        got.sort();
        assert_eq!(got, vec![("dev/2222".to_string(), "P".to_string(), true), ("dev/3333".into(), "H".into(), true), ("dev/b27d9c75-aaaa".into(), "P".into(), false)],
                   "by id exactly; by name only on that host and near the call; a host session's own start stays on its host");
        assert!(b.is_empty());
        // Not listed yet: it waits, then gives up.
        b.note("P", None, &[json!({"mode": "bg", "host": "dev", "id": "ffffffff"})], 2000.0);
        assert!(b.take_matches(&rows, &HashSet::new(), 2001.0).is_empty());
        assert!(!b.is_empty());
        b.take_matches(&rows, &HashSet::new(), 2000.0 + PENDING_S + 1.0);
        assert!(b.is_empty());
    }
}
