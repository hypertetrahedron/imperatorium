//! The Network area on the Task Map (2026-12-12, user request): which hosts
//! each session reaches. Two sources, joined:
//!
//! - What its tool calls name (Layer 1), read in the PreToolUse hook on the
//!   machine the session runs on (`imperatorium hook`, hooks.rs): WebFetch's
//!   host, Web search, a remote MCP server's host, and the hosts in a Bash or
//!   PowerShell command (ssh, scp, rsync, git remotes, curl and URLs, gh,
//!   package managers). Host and port only: never a URL's path or the
//!   command itself. It catches calls too short to be seen on the wire, but
//!   only what a command names.
//! - What its processes connect to (Layer 2): the TCP table (peer.rs on
//!   Windows, /proc on Linux, lsof on macOS), each connection's process
//!   walked up to a session's claude process (procs.rs). It sees what a
//!   script or MCP server reaches, but only while the connection is open,
//!   and as an address.
//!
//! The join: the hosts Layer 1 names are resolved where the session runs,
//! and a connection to one of their addresses is that host's. Claude Code's
//! own traffic (the model API, telemetry, sign-in) folds into one resource;
//! an address nothing names stays an address, with its process and port.
//! Considered and rejected (ROADMAP.md): ETW capture, a proxy per session,
//! bytes per connection - all need more than a user's rights or reach.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde_json::{json, Map, Value};

use crate::pyish::truthy;

/// How long what a session named or reached stays on the map.
pub const KEEP_S: f64 = 3600.0;
/// How long a host's addresses are trusted before resolving it again.
const RESOLVE_EVERY_S: f64 = 600.0;
/// A tool call with no PostToolUse for this long is a lost Post.
const RUNNING_MAX_S: f64 = 600.0;
/// What one session keeps, at most, of each source.
const MAX_PER_KEY: usize = 200;
/// Hosts one tool call may name.
const MAX_NAMED: usize = 16;

/// Names resolved on this machine, as (name, addresses).
pub type Resolved = Vec<(String, Vec<IpAddr>)>;
/// A machine's named hosts, for the join: (resource id, kind, addresses).
type NamedAddrs<'a> = Vec<(String, &'static str, &'a Vec<IpAddr>)>;

/// The kinds of resource, in the order the Network area groups them.
pub const KINDS: &[&str] = &["ssh", "git", "mcp", "web", "pkg", "net", "search", "address", "claude"];

/// The kinds whose host may name another session's connection to its
/// address: an ssh, rsync or nc host is usually a machine of its own. A web,
/// git, package, search or MCP host usually sits behind shared hosting - one
/// CDN anycast address serves thousands of sites - so it names only its own
/// session's connections (2026-12-24: one session's open connection to a
/// Vercel address was drawn as the docs site another session had fetched).
const LENT_KINDS: &[&str] = &["ssh", "net"];

/// Whether a host named in one session may name another session's
/// connection: a lending kind, or a host named by its literal address.
fn lends(rid: &str, kind: &str) -> bool {
    LENT_KINDS.contains(&kind) || rid.trim_start_matches("net:").parse::<IpAddr>().is_ok()
}

/// Hosts Claude Code itself reaches (code.claude.com/docs/en/network-config):
/// a connection to one of them is its own, folded into one resource.
pub const CLAUDE_HOSTS: &[&str] = &[
    "api.anthropic.com",
    "claude.ai",
    "claude.com",
    "platform.claude.com",
    "sso.claude.com",
    "mcp-proxy.anthropic.com",
    "downloads.claude.ai",
    "statsig.anthropic.com",
    "http-intake.logs.us5.datadoghq.com",
    "browser-intake-us5-datadoghq.com",
    "bridge.claudeusercontent.com",
];

// -- Layer 1: the hosts a tool call names ------------------------------------

/// One host (or host-less resource) a tool call names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub kind: &'static str,
    /// Lowercased; empty for what has none (Web search, a claude.ai connector).
    pub host: String,
    pub port: Option<u16>,
    /// What named it: "ssh", "git push", "WebFetch", "MCP github"...
    pub via: String,
    /// The name of a host-less resource.
    pub label: String,
    /// The name to resolve when it is not `host`: an ssh alias's HostName
    /// (`ssh -G`), as the session's machine reads its ssh config.
    pub target: String,
}

fn kind_of(k: &str) -> Option<&'static str> {
    KINDS.iter().copied().find(|x| *x == k)
}

impl Named {
    fn host(kind: &'static str, host: String, port: Option<u16>, via: &str) -> Named {
        Named { kind, host, port, via: via.to_string(), label: String::new(), target: String::new() }
    }

    fn labelled(kind: &'static str, label: &str, via: &str) -> Named {
        Named { kind, host: String::new(), port: None, via: via.to_string(), label: label.to_string(), target: String::new() }
    }

    /// Its resource on the map: a host's is the host, whatever named it.
    pub fn resource_id(&self) -> String {
        if self.host.is_empty() {
            format!("net:{}:{}", self.kind, self.label.to_lowercase())
        } else {
            format!("net:{}", self.host)
        }
    }

    pub fn json(&self) -> Value {
        let mut v = json!({"kind": self.kind, "via": self.via});
        if !self.host.is_empty() {
            v["host"] = json!(self.host);
        }
        if let Some(p) = self.port {
            v["port"] = json!(p);
        }
        if !self.label.is_empty() {
            v["label"] = json!(self.label);
        }
        if !self.target.is_empty() {
            v["target"] = json!(self.target);
        }
        v
    }

    /// The name its addresses are found by.
    pub fn resolve_name(&self) -> &str {
        if self.target.is_empty() { &self.host } else { &self.target }
    }

    /// From a hook's `net` entry - which any local process (or a host's
    /// hooks) could have written: only well-formed, short values pass.
    pub fn from_json(v: &Value) -> Option<Named> {
        let kind = kind_of(v.get("kind")?.as_str()?).filter(|k| !matches!(*k, "address" | "claude"))?;
        let host = v.get("host").and_then(Value::as_str).unwrap_or("");
        let host = if host.is_empty() { String::new() } else { clean_host(host)?.0 };
        let label = v.get("label").and_then(Value::as_str).unwrap_or("");
        if label.chars().count() > 60 || label.chars().any(char::is_control) {
            return None;
        }
        if host.is_empty() && label.is_empty() {
            return None;
        }
        let via = v.get("via").and_then(Value::as_str).unwrap_or("");
        if via.chars().count() > 40 || via.chars().any(char::is_control) {
            return None;
        }
        let port = v.get("port").and_then(Value::as_u64).filter(|p| (1..=65535).contains(p)).map(|p| p as u16);
        let target = match v.get("target").and_then(Value::as_str).filter(|t| !t.is_empty()) {
            Some(t) => clean_host(t)?.0,
            None => String::new(),
        };
        Some(Named { kind, host, port, via: via.to_string(), label: label.to_string(), target })
    }
}

/// What the parser may need to look up where the session runs: a git
/// remote's URL, a remote MCP server's URL. Tests stand in for it.
pub trait Lookup {
    /// The URL of remote `name` in the repository at `cwd`; `name` empty is
    /// the current branch's remote.
    fn git_remote(&self, cwd: &str, name: &str) -> Option<String>;
    /// The URL of MCP server `server` (an http or sse one) for `cwd`.
    fn mcp_url(&self, cwd: &str, server: &str) -> Option<String>;
    /// What ssh connects to for `host`: its config's HostName and Port.
    fn ssh_target(&self, _host: &str) -> Option<(String, Option<u16>)> {
        None
    }
}

/// The real lookups, run in the hook on the session's machine.
pub struct Here;

impl Lookup for Here {
    fn git_remote(&self, cwd: &str, name: &str) -> Option<String> {
        let name = if name.is_empty() {
            crate::git::git(cwd, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"], true)
                .ok()
                .and_then(|u| u.trim().split('/').next().map(str::to_string))
                .filter(|r| !r.is_empty())
                .unwrap_or_else(|| "origin".into())
        } else {
            name.to_string()
        };
        crate::git::git(cwd, &["remote", "get-url", &name], true).ok().map(|u| u.trim().to_string()).filter(|u| !u.is_empty())
    }

    fn mcp_url(&self, cwd: &str, server: &str) -> Option<String> {
        crate::preflight::mcp_server_url(cwd, server)
    }

    /// `ssh -G host`: the configuration ssh would use, read, nothing dialled.
    fn ssh_target(&self, host: &str) -> Option<(String, Option<u16>)> {
        let mut cmd = std::process::Command::new("ssh");
        cmd.args(["-G", "--", host]).stdin(std::process::Stdio::null());
        crate::proc::no_window(&mut cmd);
        let out = crate::proc::run_timeout(&mut cmd, std::time::Duration::from_secs(3)).ok()?;
        parse_ssh_g(&String::from_utf8_lossy(&out.stdout))
    }
}

/// `ssh -G` output: (hostname, port).
pub fn parse_ssh_g(text: &str) -> Option<(String, Option<u16>)> {
    let field = |k: &str| text.lines().find_map(|l| l.strip_prefix(k).map(|v| v.trim().to_string()));
    let (host, _) = clean_host(&field("hostname ")?)?;
    Some((host, field("port ").and_then(|p| p.parse().ok())))
}

/// The hosts a tool call names. `tool` is its name, `input` its input,
/// `cwd` the session's folder.
pub fn intents(tool: &str, input: &Map<String, Value>, cwd: &str, look: &dyn Lookup) -> Vec<Named> {
    let mut out: Vec<Named> = Vec::new();
    match tool {
        "WebFetch" => {
            if let Some((_, host, port)) = input.get("url").and_then(Value::as_str).and_then(url_host) {
                out.push(Named::host("web", host, port, "WebFetch"));
            }
        }
        "WebSearch" => out.push(Named::labelled("search", "Web search", "WebSearch")),
        "Bash" | "Monitor" | "PowerShell" => {
            if let Some(cmd) = input.get("command").and_then(Value::as_str) {
                out = from_command(cmd, tool != "PowerShell", cwd, look);
            }
        }
        _ => {
            if let Some(n) = mcp_named(tool, cwd, look) {
                out.push(n);
            }
        }
    }
    dedupe(out)
}

/// [`intents`] of a PreToolUse payload, with the real lookups.
pub fn intents_of_payload(payload: &Map<String, Value>) -> Vec<Value> {
    let tool = payload.get("tool_name").and_then(Value::as_str).unwrap_or("");
    let empty = Map::new();
    let input = payload.get("tool_input").and_then(Value::as_object).unwrap_or(&empty);
    let cwd = payload.get("cwd").and_then(Value::as_str).unwrap_or("");
    intents(tool, input, cwd, &Here).iter().take(MAX_NAMED).map(Named::json).collect()
}

fn dedupe(v: Vec<Named>) -> Vec<Named> {
    let mut seen = HashSet::new();
    v.into_iter().filter(|n| seen.insert((n.resource_id(), n.kind, n.port))).collect()
}

/// An MCP tool's server, when it is reached over the network: a claude.ai
/// connector (through Anthropic's MCP proxy), or an http/sse server in the
/// session's MCP configuration. A stdio server is a local process: what it
/// reaches shows as its connections.
fn mcp_named(tool: &str, cwd: &str, look: &dyn Lookup) -> Option<Named> {
    let rest = tool.strip_prefix("mcp__")?;
    let server = rest.split("__").next().filter(|s| !s.is_empty())?;
    if server.starts_with("plugin_imperatorium") || server == "imperatorium" {
        return None;
    }
    if let Some(name) = server.strip_prefix("claude_ai_") {
        let label = format!("{} (claude.ai)", name.replace('_', " "));
        return Some(Named::labelled("mcp", &label, &format!("MCP {}", cut(name, 30))));
    }
    let url = look.mcp_url(cwd, server)?;
    let (_, host, port) = url_host(&url)?;
    Some(Named::host("mcp", host, port, &format!("MCP {}", cut(server, 34))))
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Whether `host` is this machine: not the network.
pub fn is_local(host: &str) -> bool {
    let h = host.trim_matches(|c| c == '[' || c == ']');
    if h == "localhost" || h.ends_with(".localhost") || h.is_empty() {
        return true;
    }
    match h.parse::<IpAddr>() {
        Ok(ip) => ip.is_loopback() || ip.is_unspecified(),
        Err(_) => false,
    }
}

/// `[user@]host[:port]` (or `[v6]:port`) as (host lowercased, port), or
/// None for what is no host (a path, a shell variable, this machine).
pub fn clean_host(raw: &str) -> Option<(String, Option<u16>)> {
    let s = raw.trim();
    let s = s.rsplit_once('@').map(|(_, h)| h).unwrap_or(s);
    let (host, port) = if let Some(rest) = s.strip_prefix('[') {
        let (h, after) = rest.split_once(']')?;
        (h.to_string(), after.strip_prefix(':').and_then(|p| p.parse().ok()))
    } else if s.matches(':').count() == 1 {
        let (h, p) = s.split_once(':').unwrap();
        (h.to_string(), Some(p.parse::<u16>().ok()?))
    } else {
        (s.to_string(), None)
    };
    let host = host.trim_end_matches('.').to_lowercase();
    if host.is_empty() || host.len() > 253 || is_local(&host) {
        return None;
    }
    let ok = host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
    if !ok || host.starts_with('-') || host.starts_with('.') {
        return None;
    }
    // IPv6 is the only thing with colons left.
    if host.contains(':') && host.parse::<Ipv6Addr>().is_err() {
        return None;
    }
    Some((host, port.filter(|p| *p > 0)))
}

/// A URL's (scheme, host, port), when it names a host on the network.
pub fn url_host(url: &str) -> Option<(String, String, Option<u16>)> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme = scheme.to_lowercase();
    if scheme.is_empty() || scheme == "file" || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
        return None;
    }
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let (host, port) = clean_host(auth)?;
    Some((scheme, host, port))
}

/// The URLs inside one word (`--url=https://x`, `"https://a,https://b"`).
fn urls_in(word: &str) -> Vec<(String, String, Option<u16>)> {
    const SCHEMES: &[&str] = &["http", "https", "ws", "wss", "ftp", "ftps"];
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = word[from..].find("://") {
        let at = from + i;
        let start = word[..at].rfind(|c: char| !c.is_ascii_alphanumeric()).map(|p| p + 1).unwrap_or(0);
        let end = word[at + 3..].find(|c: char| c.is_whitespace() || "\"'<>,;|`)".contains(c)).map(|p| at + 3 + p).unwrap_or(word.len());
        let scheme = word[start..at].to_lowercase();
        if SCHEMES.contains(&scheme.as_str()) {
            if let Some(u) = url_host(&word[start..end]) {
                out.push(u);
            }
        }
        from = at + 3;
    }
    out
}

/// A heredoc's or here-string's body is data, not commands: left out.
fn strip_bodies(cmd: &str) -> String {
    let mut out = Vec::new();
    let mut until: Option<String> = None;
    for line in cmd.lines() {
        if let Some(end) = &until {
            if line.trim() == end {
                until = None;
            }
            continue;
        }
        let t = line.trim_end();
        if t.ends_with("@'") || t.ends_with("@\"") {
            until = Some(format!("{}@", &t[t.len() - 1..]));
            out.push(&t[..t.len() - 2]);
            continue;
        }
        if let Some(i) = line.find("<<").filter(|i| !line[*i..].starts_with("<<<")) {
            let rest = line[i + 2..].trim_start().trim_start_matches('-').trim_start();
            let word: String = rest.chars().take_while(|c| !c.is_whitespace() && !";|&)".contains(*c)).collect();
            let word = word.trim_matches(|c| c == '\'' || c == '"').to_string();
            if !word.is_empty() {
                until = Some(word);
                out.push(&line[..i]);
                continue;
            }
        }
        out.push(line);
    }
    out.join("\n")
}

/// A command line as its simple commands, each its words: quotes taken
/// off; split at `; & | ( ) { }`, newlines and (POSIX) backticks outside
/// quotes. `posix`: a backslash escapes (bash); else it is a path's
/// (PowerShell), and a backtick escapes. A `#` word starts a comment.
pub fn simple_commands(cmd: &str, posix: bool) -> Vec<Vec<String>> {
    let text = strip_bodies(cmd);
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut comment = false;
    let mut chars = text.chars().peekable();
    fn end_word(word: &mut String, in_word: &mut bool, cur: &mut Vec<String>) {
        if *in_word {
            cur.push(std::mem::take(word));
            *in_word = false;
        }
    }
    while let Some(c) = chars.next() {
        if comment {
            if c == '\n' {
                comment = false;
                end_word(&mut word, &mut in_word, &mut cur);
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if c == '\\' && q == '"' && posix && chars.peek().is_some_and(|n| "\"\\$`".contains(*n)) {
                word.push(chars.next().unwrap());
            } else {
                word.push(c);
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                in_word = true;
            }
            '\\' if posix => {
                if let Some(n) = chars.next() {
                    if n != '\n' {
                        word.push(n);
                        in_word = true;
                    }
                }
            }
            '`' if !posix => {
                if let Some(n) = chars.next() {
                    if n != '\n' {
                        word.push(n);
                        in_word = true;
                    }
                }
            }
            '#' if !in_word => comment = true,
            c if c.is_whitespace() && c != '\n' => end_word(&mut word, &mut in_word, &mut cur),
            ';' | '&' | '|' | '\n' | '(' | ')' | '{' | '}' | '`' => {
                end_word(&mut word, &mut in_word, &mut cur);
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => {
                word.push(c);
                in_word = true;
            }
        }
    }
    end_word(&mut word, &mut in_word, &mut cur);
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A program's name as typed: its file name, lowercased, without `.exe`.
pub(crate) fn program_name(word: &str) -> String {
    let base = word.rsplit(['/', '\\']).next().unwrap_or(word).to_lowercase();
    for ext in [".exe", ".cmd", ".bat", ".ps1", ".com"] {
        if let Some(b) = base.strip_suffix(ext) {
            return b.to_string();
        }
    }
    base
}

/// Commands that run another: (name, its options that take a value).
const WRAPPERS: &[(&str, &[&str])] = &[
    ("sudo", &["-u", "-g", "-h", "-p", "-C", "-D", "-r", "-t", "-U"]),
    ("doas", &["-u", "-C"]),
    ("env", &["-u", "-C", "-S"]),
    ("time", &[]),
    ("nohup", &[]),
    ("nice", &["-n"]),
    ("ionice", &["-c", "-n", "-p"]),
    ("timeout", &["-s", "-k", "--signal", "--kill-after"]),
    ("stdbuf", &["-i", "-o", "-e"]),
    ("command", &[]),
    ("exec", &["-a"]),
    ("builtin", &[]),
    ("xargs", &["-n", "-I", "-L", "-P", "-d", "-E", "-s", "-a"]),
    ("wsl", &["-d", "-u", "--distribution", "--user", "--cd", "--exec", "-e", "--shell-type"]),
    ("caffeinate", &["-t", "-w"]),
];

/// A simple command's program and its arguments, past variable settings
/// and wrappers (`sudo`, `env`, `timeout 30`, `wsl -d x`...).
pub(crate) fn program_and_args(words: &[String]) -> Option<(String, Vec<String>)> {
    let mut i = 0;
    loop {
        while i < words.len() && is_assignment(&words[i]) {
            i += 1;
        }
        let name = program_name(words.get(i)?);
        let Some((_, takes)) = WRAPPERS.iter().find(|(w, _)| *w == name) else {
            return Some((name, words[i + 1..].to_vec()));
        };
        i += 1;
        while i < words.len() && words[i].starts_with('-') {
            if words[i] == "--" {
                i += 1;
                break;
            }
            if takes.contains(&words[i].as_str()) {
                i += 1;
            }
            i += 1;
        }
        // timeout's duration comes before the command.
        if name == "timeout" && words.get(i).is_some_and(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit())) {
            i += 1;
        }
    }
}

fn is_assignment(w: &str) -> bool {
    match w.split_once('=') {
        Some((k, _)) => !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !k.starts_with(|c: char| c.is_ascii_digit()),
        None => false,
    }
}

/// Programs whose arguments are text, never somewhere to connect: a URL in
/// them (an echo, a grep, a commit message) is not a connection.
const TEXT_ONLY: &[&str] = &[
    "echo", "printf", "cat", "grep", "egrep", "fgrep", "rg", "sed", "awk", "jq", "yq", "write-output", "write-host",
    "select-string", "find", "ls", "dir", "sort", "head", "tail", "tee", "set", "export", "rm", "cp", "mv", "mkdir",
    "touch", "test", "[", "cd", "set-content", "add-content", "out-file", "write-error", "write-warning", "git", "gh",
    "code", "start", "open", "xdg-open", "explorer", "start-process", "claude", "imperatorium",
];

fn from_command(cmd: &str, posix: bool, cwd: &str, look: &dyn Lookup) -> Vec<Named> {
    let mut out = Vec::new();
    walk_command(cmd, posix, cwd, look, 0, &mut out);
    // An ssh host may be an alias of the ssh config (`Host dev` with
    // `HostName 192.168.1.34`): what it resolves to is what ssh dials (live
    // 2026-12-12: developmenthost1 resolves by no DNS). Git over ssh too.
    for n in out.iter_mut().filter(|n| n.kind == "ssh" || (n.kind == "git" && n.port == Some(22))) {
        if let Some((target, port)) = look.ssh_target(&n.host) {
            if n.kind == "ssh" && (n.port.is_none() || n.port == Some(22)) {
                n.port = port.or(n.port);
            }
            if target != n.host {
                n.target = target;
            }
        }
    }
    out
}

fn walk_command(cmd: &str, posix: bool, cwd: &str, look: &dyn Lookup, depth: usize, out: &mut Vec<Named>) {
    for words in simple_commands(cmd, posix) {
        let Some((prog, args)) = program_and_args(&words) else { continue };
        // A shell given a command line: that line's commands too.
        if depth < 3 {
            if let Some((inner, inner_posix)) = shell_line(&prog, &args) {
                walk_command(&inner, inner_posix, cwd, look, depth + 1, out);
                continue;
            }
        }
        let before = out.len();
        out.extend(by_program(&prog, &args, cwd, look));
        if !TEXT_ONLY.contains(&prog.as_str()) {
            let named: HashSet<String> = out[before..].iter().map(|n| n.host.clone()).collect();
            for a in &args {
                for (_, host, port) in urls_in(a) {
                    if !named.contains(&host) {
                        out.push(Named::host("web", host, port, &prog));
                    }
                }
            }
        }
    }
}

/// `bash -c "..."`, `pwsh -Command ...`, `cmd /c ...`: the line it runs.
pub(crate) fn shell_line(prog: &str, args: &[String]) -> Option<(String, bool)> {
    match prog {
        "bash" | "sh" | "zsh" | "dash" | "ksh" => {
            let i = args.iter().position(|a| a.starts_with('-') && !a.starts_with("--") && a.contains('c'))?;
            Some((args.get(i + 1)?.clone(), true))
        }
        "pwsh" | "powershell" => {
            let i = args.iter().position(|a| {
                let l = a.to_lowercase();
                l.len() >= 2 && l.starts_with('-') && "-command".starts_with(&l)
            })?;
            let rest = args.get(i + 1..).filter(|r| !r.is_empty())?;
            Some((rest.join(" "), false))
        }
        "cmd" => {
            let i = args.iter().position(|a| a.eq_ignore_ascii_case("/c") || a.eq_ignore_ascii_case("/k"))?;
            let rest = args.get(i + 1..).filter(|r| !r.is_empty())?;
            Some((rest.join(" "), false))
        }
        _ => None,
    }
}

/// Short options in `takes` take a value: `-p 22`, `-p22`, `-tp 22`.
/// Calls `each(flag, value)` for those, and returns the operands.
pub(crate) fn operands(args: &[String], takes: &str, mut each: impl FnMut(char, &str)) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            out.extend(args[i + 1..].iter().cloned());
            break;
        }
        if a.starts_with("--") {
            i += 1;
            continue;
        }
        if a.len() > 1 && a.starts_with('-') {
            let flags: Vec<char> = a[1..].chars().collect();
            for (k, f) in flags.iter().enumerate() {
                if takes.contains(*f) {
                    let rest: String = flags[k + 1..].iter().collect();
                    let val = if rest.is_empty() {
                        i += 1;
                        args.get(i).cloned().unwrap_or_default()
                    } else {
                        rest
                    };
                    each(*f, &val);
                    break;
                }
            }
            i += 1;
            continue;
        }
        out.push(a.clone());
        i += 1;
    }
    out
}

/// `[user@]host:path` or `scp://host/...`: the host of a remote copy
/// operand, or None for a local path (`C:\x`, `./a:b`).
fn remote_spec(arg: &str) -> Option<(String, Option<u16>)> {
    if arg.contains("://") {
        return url_host(arg).filter(|(s, _, _)| matches!(s.as_str(), "scp" | "sftp" | "ssh" | "rsync")).map(|(_, h, p)| (h, p));
    }
    let before = if arg.starts_with('[') { &arg[..arg.find(']')? + 1] } else { arg.split_once(':')?.0 };
    if before.len() < 2 || before.contains('/') || before.contains('\\') {
        return None;
    }
    clean_host(before).map(|(h, _)| (h, None))
}

/// The hosts one program's arguments name.
fn by_program(prog: &str, args: &[String], cwd: &str, look: &dyn Lookup) -> Vec<Named> {
    let mut out = Vec::new();
    match prog {
        "ssh" | "autossh" | "mosh" => {
            let mut port = None;
            let mut jumps = Vec::new();
            let takes = if prog == "mosh" { "p" } else if prog == "autossh" { "BbcDEeFIiJLlmOopQRSWwM" } else { "BbcDEeFIiJLlmOopQRSWw" };
            let ops = operands(args, takes, |f, v| match f {
                'p' => port = v.parse().ok(),
                'J' => jumps.extend(v.split(',').map(str::to_string)),
                'o' => {
                    if let Some((k, val)) = v.split_once('=') {
                        if k.eq_ignore_ascii_case("port") {
                            port = val.trim().parse().ok();
                        } else if k.eq_ignore_ascii_case("proxyjump") {
                            jumps.extend(val.split(',').map(str::to_string));
                        }
                    }
                }
                _ => {}
            });
            if let Some(dest) = ops.first() {
                let got = if dest.contains("://") { url_host(dest).map(|(_, h, p)| (h, p)) } else { clean_host(dest).map(|(h, _)| (h, None)) };
                if let Some((h, p)) = got {
                    out.push(Named::host("ssh", h, p.or(port).or(Some(22)), prog));
                }
            }
            for j in jumps {
                if let Some((h, p)) = clean_host(&j) {
                    out.push(Named::host("ssh", h, p.or(Some(22)), "ssh jump"));
                }
            }
        }
        "scp" | "sftp" => {
            let mut port = None;
            let takes = if prog == "scp" { "cDFiJloPSX" } else { "BbcDFiJlNoPRSsX" };
            let ops = operands(args, takes, |f, v| {
                if f == 'P' {
                    port = v.parse().ok();
                }
            });
            for (i, a) in ops.iter().enumerate() {
                let got = remote_spec(a).or_else(|| if prog == "sftp" && i == 0 { clean_host(a).map(|(h, _)| (h, None)) } else { None });
                if let Some((h, p)) = got {
                    out.push(Named::host("ssh", h, p.or(port).or(Some(22)), prog));
                }
            }
        }
        "rsync" => {
            for a in operands(args, "efT", |_, _| {}) {
                if let Some((_, h, p)) = url_host(&a).filter(|(s, _, _)| s == "rsync") {
                    out.push(Named::host("net", h, p.or(Some(873)), "rsync"));
                } else if let Some((h, _)) = a.split_once("::").and_then(|(h, _)| clean_host(h)) {
                    out.push(Named::host("net", h, Some(873), "rsync"));
                } else if let Some((h, p)) = remote_spec(&a) {
                    out.push(Named::host("ssh", h, p.or(Some(22)), "rsync"));
                }
            }
        }
        "git" => out.extend(git_named(args, cwd, look)),
        "gh" => {
            let first = args.iter().find(|a| !a.starts_with('-')).map(String::as_str).unwrap_or("");
            let local = matches!(first, "" | "help" | "completion" | "alias" | "config" | "version")
                || args.iter().any(|a| a == "--version" || a == "--help");
            if !local {
                out.push(Named::host("web", "api.github.com".into(), Some(443), "gh"));
            }
        }
        "nc" | "ncat" | "netcat" | "telnet" => {
            let ops = operands(args, "psiwxXqOIe", |_, _| {});
            if let Some((h, _)) = ops.first().and_then(|a| clean_host(a)) {
                out.push(Named::host("net", h, ops.get(1).and_then(|p| p.parse().ok()), prog));
            }
        }
        "ping" | "tracert" | "traceroute" | "ftp" | "test-connection" | "test-netconnection" | "tnc" => {
            let mut target = None;
            let mut port = None;
            let mut i = 0;
            while i < args.len() {
                let a = args[i].to_lowercase();
                if matches!(a.as_str(), "-computername" | "-targetname" | "-cn") {
                    target = args.get(i + 1).cloned();
                    i += 2;
                    continue;
                }
                if a == "-port" {
                    port = args.get(i + 1).and_then(|p| p.parse().ok());
                    i += 2;
                    continue;
                }
                if matches!(a.as_str(), "-n" | "-c" | "-w" | "-i" | "-l" | "-count" | "-s" | "-t" | "-m" | "-h" | "-q" | "-delay" | "-buffersize") {
                    i += 2;
                    continue;
                }
                if !a.starts_with('-') && target.is_none() {
                    target = Some(args[i].clone());
                }
                i += 1;
            }
            if let Some((h, _)) = target.as_deref().and_then(clean_host) {
                out.push(Named::host("net", h, port, prog));
            }
        }
        "python" | "python3" | "py" => {
            if args.first().map(String::as_str) == Some("-m") {
                if let Some(m) = args.get(1) {
                    out.extend(packages(&program_name(m), &args[2..]));
                }
            }
        }
        _ => out.extend(packages(prog, args)),
    }
    out
}

/// Package managers: (program, subcommands that reach the registry - ""
/// is none given, "*" any -, host, label for one with no single host).
const PACKAGES: &[(&str, &[&str], &str, &str)] = &[
    ("npm", &["install", "i", "add", "ci", "update", "up", "upgrade", "publish", "view", "info", "show", "outdated", "audit", "create", "exec", "x", "search"], "registry.npmjs.org", ""),
    ("pnpm", &["install", "i", "add", "update", "up", "upgrade", "dlx", "create", "publish", "outdated", "audit"], "registry.npmjs.org", ""),
    ("yarn", &["", "install", "add", "upgrade", "up", "dlx", "create", "publish", "info", "outdated", "audit"], "registry.npmjs.org", ""),
    ("bun", &["install", "i", "add", "update", "upgrade", "x", "create", "publish", "outdated"], "registry.npmjs.org", ""),
    ("npx", &["*"], "registry.npmjs.org", ""),
    ("pnpx", &["*"], "registry.npmjs.org", ""),
    ("bunx", &["*"], "registry.npmjs.org", ""),
    ("pip", &["install", "download", "index", "search"], "pypi.org", ""),
    ("pip3", &["install", "download", "index", "search"], "pypi.org", ""),
    ("uv", &["add", "sync", "lock", "pip install", "pip compile", "pip sync", "tool install", "tool run", "tool upgrade"], "pypi.org", ""),
    ("uvx", &["*"], "pypi.org", ""),
    ("poetry", &["add", "install", "update", "lock", "publish", "search"], "pypi.org", ""),
    ("cargo", &["install", "add", "update", "fetch", "search", "publish", "generate-lockfile"], "crates.io", ""),
    ("go", &["get", "install", "mod download", "mod tidy"], "proxy.golang.org", ""),
    ("winget", &["install", "add", "upgrade", "update", "search", "find", "show", "view", "source"], "cdn.winget.microsoft.com", ""),
    ("choco", &["install", "upgrade", "search", "find", "info", "outdated"], "community.chocolatey.org", ""),
    ("brew", &["install", "upgrade", "update", "fetch", "search", "info", "reinstall", "tap"], "formulae.brew.sh", ""),
    ("gem", &["install", "update", "fetch", "search", "push"], "rubygems.org", ""),
    ("composer", &["install", "require", "update", "create-project"], "repo.packagist.org", ""),
    ("dotnet", &["restore", "add package", "tool install", "tool update"], "api.nuget.org", ""),
    ("nuget", &["install", "restore", "update"], "api.nuget.org", ""),
    ("apt", &["install", "update", "upgrade", "full-upgrade", "dist-upgrade", "download", "source"], "", "apt repositories"),
    ("apt-get", &["install", "update", "upgrade", "dist-upgrade", "download", "source"], "", "apt repositories"),
    ("dnf", &["install", "update", "upgrade", "makecache", "download"], "", "dnf repositories"),
    ("yum", &["install", "update", "upgrade", "makecache"], "", "yum repositories"),
];

fn packages(prog: &str, args: &[String]) -> Vec<Named> {
    if matches!(prog, "docker" | "podman" | "nerdctl") {
        return images(prog, args);
    }
    let Some((_, subs, host, label)) = PACKAGES.iter().find(|(p, _, _, _)| *p == prog) else {
        return vec![];
    };
    let words: Vec<&str> = args.iter().filter(|a| !a.starts_with('-')).map(String::as_str).collect();
    let one = words.first().copied().unwrap_or("");
    let two = format!("{one} {}", words.get(1).copied().unwrap_or(""));
    let reaches = subs.iter().any(|s| *s == "*" || *s == one || (s.contains(' ') && *s == two.trim_end()));
    if !reaches {
        return vec![];
    }
    let via = if one.is_empty() || subs.contains(&"*") { prog.to_string() } else { format!("{prog} {one}") };
    if host.is_empty() {
        vec![Named::labelled("pkg", label, &via)]
    } else {
        vec![Named::host("pkg", host.to_string(), Some(443), &via)]
    }
}

/// `docker pull|push|login|search`: the registry an image names (Docker
/// Hub when it names none).
fn images(prog: &str, args: &[String]) -> Vec<Named> {
    let words: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
    let Some(sub) = words.first().map(|s| s.as_str()) else { return vec![] };
    if !matches!(sub, "pull" | "push" | "login" | "search") {
        return vec![];
    }
    let via = format!("{prog} {sub}");
    let target = words.get(1).map(|s| s.as_str()).unwrap_or("");
    let first = target.split('/').next().unwrap_or("");
    let names_registry = if sub == "login" { !target.is_empty() } else { target.contains('/') && (first.contains('.') || first.contains(':')) };
    let host = if names_registry { clean_host(first).map(|(h, _)| h) } else { Some("registry-1.docker.io".to_string()) };
    host.map(|h| vec![Named::host("pkg", h, Some(443), &via)]).unwrap_or_default()
}

/// The host of a git remote URL (`https://`, `ssh://`, `git://`, or the
/// scp form `git@host:path`); None for a local path.
fn git_url_host(url: &str) -> Option<(String, Option<u16>)> {
    if url.contains("://") {
        return url_host(url).filter(|(s, _, _)| s != "file").map(|(s, h, p)| (h, p.or(if s == "ssh" { Some(22) } else { None })));
    }
    remote_spec(url).map(|(h, _)| (h, Some(22)))
}

/// `git clone|fetch|pull|push|ls-remote|remote update|submodule add`: the
/// remote's host - from the URL given, else the remote named (or the
/// branch's), looked up in the repository.
fn git_named(args: &[String], cwd: &str, look: &dyn Lookup) -> Vec<Named> {
    let mut at = cwd.to_string();
    let mut i = 0;
    while i < args.len() && args[i].starts_with('-') {
        match args[i].as_str() {
            "-C" => {
                if let Some(p) = args.get(i + 1) {
                    let pth = std::path::Path::new(p);
                    at = if pth.is_absolute() { p.clone() } else { std::path::Path::new(&at).join(p).to_string_lossy().into_owned() };
                }
                i += 2;
            }
            "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--exec-path" => i += 2,
            _ => i += 1,
        }
    }
    let Some(sub) = args.get(i).map(String::as_str) else { return vec![] };
    let rest = &args[i + 1..];
    let takes_value = |a: &str| {
        matches!(a, "-b" | "--branch" | "-o" | "--origin" | "--depth" | "-c" | "--config" | "--reference" | "--separate-git-dir"
            | "--template" | "-u" | "--upload-pack" | "--receive-pack" | "--exec" | "--filter" | "-j" | "--jobs" | "--push-option"
            | "--shallow-since" | "--shallow-exclude" | "--server-option" | "--recurse-submodules-default" | "--negotiation-tip")
    };
    let positional = |rest: &[String]| -> Vec<String> {
        let mut out = Vec::new();
        let mut k = 0;
        while k < rest.len() {
            let a = &rest[k];
            if a == "--repo" {
                if let Some(v) = rest.get(k + 1) {
                    out.insert(0, v.clone());
                }
                k += 2;
                continue;
            }
            if let Some(v) = a.strip_prefix("--repo=") {
                out.insert(0, v.to_string());
            } else if a.starts_with('-') {
                if takes_value(a) {
                    k += 1;
                }
            } else {
                out.push(a.clone());
            }
            k += 1;
        }
        out
    };
    let via = format!("git {sub}");
    let from_url_or_remote = |target: Option<&String>| -> Option<(String, Option<u16>)> {
        match target {
            Some(t) if t.contains("://") || remote_spec(t).is_some() => git_url_host(t),
            Some(t) => look.git_remote(&at, t).and_then(|u| git_url_host(&u)),
            None => look.git_remote(&at, "").and_then(|u| git_url_host(&u)),
        }
    };
    let got = match sub {
        "clone" => positional(rest).first().and_then(|u| git_url_host(u)),
        "fetch" | "pull" | "push" | "ls-remote" => {
            let ops = positional(rest);
            if rest.iter().any(|a| a == "--all") { from_url_or_remote(None) } else { from_url_or_remote(ops.first()) }
        }
        "remote" => match positional(rest).first().map(String::as_str) {
            Some("update") => from_url_or_remote(None),
            Some("show") => from_url_or_remote(positional(rest).get(1)),
            _ => None,
        },
        "submodule" => {
            let ops = positional(rest);
            if ops.first().map(String::as_str) == Some("add") { ops.get(1).and_then(|u| git_url_host(u)) } else { None }
        }
        _ => None,
    };
    got.map(|(h, p)| vec![Named::host("git", h, p, &via)]).unwrap_or_default()
}

// -- Layer 2: what a session's processes connect to ------------------------

/// One open TCP connection of a session's process tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Conn {
    pub pid: u32,
    /// The process's program name (procs.rs: lowercased, no `.exe`).
    pub exe: String,
    /// The session's claude process itself (its API, WebFetch, remote MCP).
    pub root: bool,
    pub ip: IpAddr,
    pub port: u16,
}

impl Conn {
    pub fn json(&self) -> Value {
        json!({"pid": self.pid, "exe": self.exe, "root": self.root, "ip": self.ip.to_string(), "port": self.port})
    }

    /// From a host's answer (remote-channel `net`).
    pub fn from_json(v: &Value) -> Option<Conn> {
        let exe = v.get("exe").and_then(Value::as_str).unwrap_or("");
        Some(Conn {
            pid: v.get("pid")?.as_u64()? as u32,
            exe: cut(exe, 40).chars().filter(|c| !c.is_control()).collect(),
            root: truthy(v.get("root")),
            ip: v.get("ip")?.as_str()?.parse().ok()?,
            port: v.get("port")?.as_u64().filter(|p| *p <= 65535)? as u16,
        })
    }
}

/// An IPv4 address carried in IPv6 (`::ffff:a.b.c.d`) as IPv4.
pub fn plain(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    }
}

/// Whether a connection to `ip` leaves this machine.
pub fn is_external(ip: IpAddr) -> bool {
    let ip = plain(ip);
    !(ip.is_loopback() || ip.is_unspecified() || ip.is_multicast())
}

/// Anthropic's published address ranges: a connection to one is Claude
/// Code's own, even before its hosts are resolved.
fn anthropic(ip: IpAddr) -> bool {
    match plain(ip) {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 160 && o[1] == 79 && (o[2] & 0xfe) == 104
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            s[0] == 0x2607 && s[1] == 0x6bc0 && s[2] == 0
        }
    }
}

/// Each session's open connections. `roots` are (key, claude pid): every
/// process beneath a root is that session's.
pub fn connections(roots: &[(String, u32)]) -> HashMap<String, Vec<Conn>> {
    let mut out: HashMap<String, Vec<Conn>> = HashMap::new();
    if roots.is_empty() {
        return out;
    }
    let table = crate::procs::process_table();
    let names: HashMap<u32, String> = table.iter().map(|p| (p.0, p.2.clone())).collect();
    let mut owner: HashMap<u32, (String, bool)> = HashMap::new();
    for (key, root) in roots {
        owner.insert(*root, (key.clone(), true));
        for d in crate::procs::descendants(*root, &table) {
            owner.entry(d).or_insert_with(|| (key.clone(), false));
        }
    }
    // A process whose parent has exited is not beneath its session any
    // more: Git Bash runs every program that way on Windows (fork, then an
    // exec whose stub exits), and `ssh -f` or `nohup ... &` do it anywhere.
    // Its environment still names its session's claude process
    // (CLAUDE_PID, which Claude Code gives the Bash tool): it is read for
    // the processes nothing else attributes, once each (live 2026-12-12: an
    // ssh from the Bash tool was named but its connection not seen). A
    // Git Bash (msys) program's own environment holds only a few names -
    // msys passes the rest in its shared memory -, but msys knows its
    // parent: that msys's `ps` says, and the parent is beneath the session.
    let by_root: HashMap<u32, &String> = roots.iter().map(|(k, p)| (*p, k)).collect();
    let owned: HashSet<u32> = owner.keys().copied().collect();
    let mut left = Vec::new();
    for pid in orphan_candidates(&owned, &table) {
        let exe = names.get(&pid).cloned().unwrap_or_default();
        match env_root(pid, &exe, &table).and_then(|r| by_root.get(&r)) {
            Some(key) => adopt(&mut owner, pid, key, &table),
            None => left.push((pid, exe)),
        }
    }
    for (pid, chain) in msys_parents(&left, &table) {
        if let Some(key) = chain.iter().find_map(|a| owner.get(a).map(|(k, _)| k.clone())) {
            adopt(&mut owner, pid, &key, &table);
        }
    }
    let pids: HashSet<u32> = owner.keys().copied().collect();
    let mut seen = HashSet::new();
    for (pid, ip, port) in socket_rows(&pids) {
        let ip = plain(ip);
        if !is_external(ip) || port == 0 || !seen.insert((pid, ip, port)) {
            continue;
        }
        if let Some((key, root)) = owner.get(&pid) {
            // The session's own process is claude, whatever the system
            // calls it (on Linux its name is its version: "2.1.341").
            let exe = if *root { "claude".to_string() } else { names.get(&pid).cloned().unwrap_or_default() };
            out.entry(key.clone()).or_default().push(Conn {
                pid,
                exe,
                root: *root,
                ip,
                port,
            });
        }
    }
    out
}

/// `pid` and what is beneath it are `key`'s.
fn adopt(owner: &mut HashMap<u32, (String, bool)>, pid: u32, key: &str, table: &[crate::procs::Proc]) {
    owner.entry(pid).or_insert_with(|| (key.to_string(), false));
    for d in crate::procs::descendants(pid, table) {
        owner.entry(d).or_insert_with(|| (key.to_string(), false));
    }
}

/// Each msys program's ancestors as msys knows them (Windows pids, nearest
/// first), for `left` - (pid, program) whose parent has gone - run from an
/// msys `usr\bin` (one with msys-2.0.dll and ps.exe). Cached per process:
/// a process's ancestry does not change.
#[cfg(windows)]
fn msys_parents(left: &[(u32, String)], table: &[crate::procs::Proc]) -> Vec<(u32, Vec<u32>)> {
    use crate::locks::LockExt;
    // By start time too: a reused pid is another process.
    type Chains = HashMap<(u32, String, Option<u64>), Vec<u32>>;
    static SEEN: std::sync::OnceLock<std::sync::Mutex<Chains>> = std::sync::OnceLock::new();
    let mut seen = SEEN.get_or_init(Default::default).lk();
    if seen.len() > 4096 {
        let live: HashSet<(u32, &str)> = table.iter().map(|p| (p.0, p.2.as_str())).collect();
        seen.retain(|(p, e, _), _| live.contains(&(*p, e.as_str())));
    }
    let key = |pid: u32, exe: &str| (pid, exe.to_string(), crate::procs::started(pid).map(f64::to_bits));
    let mut by_dir: HashMap<std::path::PathBuf, Vec<(u32, String)>> = HashMap::new();
    for (pid, exe) in left {
        if seen.contains_key(&key(*pid, exe)) {
            continue;
        }
        let dir = image_path(*pid).and_then(|p| p.parent().map(std::path::Path::to_path_buf));
        match dir.filter(|d| d.join("msys-2.0.dll").is_file() && d.join("ps.exe").is_file()) {
            Some(d) => by_dir.entry(d).or_default().push((*pid, exe.clone())),
            None => {
                seen.insert(key(*pid, exe), Vec::new());
            }
        }
    }
    for (dir, pids) in by_dir {
        let mut cmd = std::process::Command::new(dir.join("ps.exe"));
        cmd.arg("-l");
        crate::proc::no_window(&mut cmd);
        let text = crate::proc::run_timeout(&mut cmd, std::time::Duration::from_secs(5))
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let rows = parse_msys_ps(&text);
        for (pid, exe) in pids {
            seen.insert(key(pid, &exe), msys_chain(&rows, pid));
        }
    }
    left.iter().filter_map(|(p, e)| seen.get(&key(*p, e)).filter(|c| !c.is_empty()).map(|c| (*p, c.clone()))).collect()
}

#[cfg(not(windows))]
fn msys_parents(_left: &[(u32, String)], _table: &[crate::procs::Proc]) -> Vec<(u32, Vec<u32>)> {
    vec![]
}

/// A process's program file, when this user may ask.
#[cfg(windows)]
fn image_path(pid: u32) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: a buffer of the length given, read within what the call wrote.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        (ok != 0).then(|| std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

/// msys `ps -l`: (msys pid, msys parent, Windows pid) per process. A line
/// may start with a state letter.
pub fn parse_msys_ps(text: &str) -> Vec<(u32, u32, u32)> {
    text.lines()
        .filter_map(|l| {
            let mut f: Vec<&str> = l.split_whitespace().collect();
            if f.first().is_some_and(|x| x.parse::<u32>().is_err()) {
                f.remove(0);
            }
            Some((f.first()?.parse().ok()?, f.get(1)?.parse().ok()?, f.get(3)?.parse().ok()?))
        })
        .collect()
}

/// The Windows pids of `winpid`'s msys ancestors, nearest first.
pub fn msys_chain(rows: &[(u32, u32, u32)], winpid: u32) -> Vec<u32> {
    let by_pid: HashMap<u32, (u32, u32)> = rows.iter().map(|(p, pp, w)| (*p, (*pp, *w))).collect();
    let mut at = rows.iter().find(|r| r.2 == winpid).map(|r| r.0);
    let mut out = Vec::new();
    while let Some(p) = at {
        let Some((pp, _)) = by_pid.get(&p) else { break };
        let Some((_, w)) = by_pid.get(pp) else { break };
        if out.contains(w) || out.len() > 16 {
            break;
        }
        out.push(*w);
        at = Some(*pp);
    }
    out
}

/// The processes to look for a session in by their environment: on
/// Windows those with a connection out that no session's tree holds (the
/// table is at hand); on Linux every process not held (each is read once).
#[cfg(windows)]
fn orphan_candidates(owned: &HashSet<u32>, _table: &[crate::procs::Proc]) -> Vec<u32> {
    let mut out: Vec<u32> = crate::peer::tcp_table()
        .into_iter()
        .filter(|r| matches!(r.state, crate::peer::TCP_ESTABLISHED | crate::peer::TCP_SYN_SENT))
        .filter(|r| r.pid > 4 && !owned.contains(&r.pid) && is_external(r.remote.ip()))
        .map(|r| r.pid)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

#[cfg(target_os = "linux")]
fn orphan_candidates(owned: &HashSet<u32>, table: &[crate::procs::Proc]) -> Vec<u32> {
    let me = std::process::id();
    table.iter().map(|p| p.0).filter(|p| *p > 1 && *p != me && !owned.contains(p)).collect()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn orphan_candidates(_owned: &HashSet<u32>, _table: &[crate::procs::Proc]) -> Vec<u32> {
    vec![]
}

/// What a process descends from (`ancestry`).
#[derive(Debug, Default)]
pub struct Ancestry {
    /// The process and its ancestors, nearest first, as the operating
    /// system (and msys) record them: what an identity may be read from.
    pub line: Vec<u32>,
    /// The claude process an environment on the line named (CLAUDE_PID):
    /// grounds to refuse a person's action, never an identity (the name is
    /// inherited, and may outlive the process it named).
    pub named: Option<u32>,
    /// The process's own environment could not be read.
    pub unread: bool,
}

/// `pid` and every process it descends from, nearest first: up the process
/// table, and where a parent has exited - Git Bash's has, after every
/// program it runs (fork, then an exec whose stub exits), and `nohup`,
/// `start` or `Start-Process` leave the same - on through msys's own record
/// of that parent. Each process's environment is read too: one that names a
/// claude process (CLAUDE_PID, which Claude Code gives what its Bash tool
/// runs, and every child inherits) was started from a session, however its
/// parents ended.
///
/// No depth limit: the line ends where it ends, or at a pid already on it.
/// A parent younger than its child is not its parent (its pid was reused
/// after the parent exited): the line goes on through msys there, as for a
/// parent that has gone.
pub fn ancestry(pid: u32, table: &[crate::procs::Proc]) -> Ancestry {
    let parent: HashMap<u32, u32> = table.iter().map(|p| (p.0, p.1)).collect();
    let exe = |p: u32| table.iter().find(|t| t.0 == p).map(|t| t.2.clone()).unwrap_or_default();
    // Unknown start times (a process this user may not open) are not held
    // against a parent.
    let older = |up: u32, at: u32| match (crate::procs::started(up), crate::procs::started(at)) {
        (Some(u), Some(a)) => u <= a,
        _ => true,
    };
    let mut out = Ancestry { unread: environment(pid).is_none(), ..Ancestry::default() };
    let mut next = Some(pid);
    while let Some(at) = next.take() {
        if out.line.contains(&at) {
            break;
        }
        out.line.push(at);
        if out.named.is_none() {
            out.named = env_root(at, &exe(at), table);
        }
        next = match parent.get(&at) {
            Some(&up) if up != 0 && parent.contains_key(&up) && older(up, at) => Some(up),
            // Its parent has gone, or its pid is another's now (or it is the
            // root): msys may know it.
            _ => msys_parents(&[(at, exe(at))], table)
                .into_iter()
                .next()
                .and_then(|(_, chain)| chain.into_iter().find(|p| parent.contains_key(p))),
        };
    }
    out
}

/// What each process's environment said of its session, by (pid, program,
/// start time - a reused pid is another process): read once per process,
/// forgotten when it has gone.
type EnvSeen = HashMap<(u32, String, Option<u64>), Option<u32>>;
static ENV_SEEN: std::sync::OnceLock<std::sync::Mutex<EnvSeen>> = std::sync::OnceLock::new();

/// The claude process `pid`'s environment names (CLAUDE_PID), cached.
fn env_root(pid: u32, exe: &str, table: &[crate::procs::Proc]) -> Option<u32> {
    use crate::locks::LockExt;
    let mut seen = ENV_SEEN.get_or_init(Default::default).lk();
    if seen.len() > 4096 {
        let live: HashSet<(u32, &str)> = table.iter().map(|p| (p.0, p.2.as_str())).collect();
        seen.retain(|(p, e, _), _| live.contains(&(*p, e.as_str())));
    }
    let born = crate::procs::started(pid).map(f64::to_bits);
    *seen.entry((pid, exe.to_string(), born)).or_insert_with(|| claude_pid_in(&environment(pid)?))
}

/// CLAUDE_PID in an environment block (NUL-separated `NAME=value`).
pub fn claude_pid_in(block: &str) -> Option<u32> {
    block.split('\0').find_map(|kv| kv.strip_prefix("CLAUDE_PID=")).and_then(|v| v.trim().parse().ok())
}

/// A process's environment block, when this user may read it.
#[cfg(target_os = "linux")]
fn environment(pid: u32) -> Option<String> {
    std::fs::read(format!("/proc/{pid}/environ")).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// A process's environment block, read from its memory (its PEB's process
/// parameters), when this user may open it: no administrator rights needed
/// for one's own processes. 64-bit Windows only.
#[cfg(all(windows, target_pointer_width = "64"))]
fn environment(pid: u32) -> Option<String> {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
    #[repr(C)]
    struct BasicInfo {
        exit_status: i32,
        peb: usize,
        affinity: usize,
        base_priority: i32,
        unique_pid: usize,
        parent_pid: usize,
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(h: HANDLE, class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
    }
    // SAFETY: reads of another process's memory into buffers of the sizes
    // asked for; every read is checked, and the handle closed on all paths.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid);
        if h.is_null() {
            return None;
        }
        let read = |at: usize, buf: &mut [u8]| -> bool {
            let mut got = 0usize;
            ReadProcessMemory(h, at as *const c_void, buf.as_mut_ptr().cast(), buf.len(), &mut got) != 0 && got == buf.len()
        };
        let word = |at: usize| -> Option<usize> {
            let mut b = [0u8; 8];
            read(at, &mut b).then(|| usize::from_ne_bytes(b))
        };
        let out = (|| {
            let mut info: BasicInfo = std::mem::zeroed();
            let size = std::mem::size_of::<BasicInfo>() as u32;
            if NtQueryInformationProcess(h, 0, (&mut info as *mut BasicInfo).cast(), size, std::ptr::null_mut()) != 0 || info.peb == 0 {
                return None;
            }
            // PEB.ProcessParameters; its Environment and EnvironmentSize.
            let params = word(info.peb + 0x20).filter(|p| *p != 0)?;
            let env = word(params + 0x80).filter(|p| *p != 0)?;
            let len = word(params + 0x3f0).unwrap_or(0).clamp(2, 256 * 1024) & !1;
            let mut buf = vec![0u8; len];
            if !read(env, &mut buf) {
                buf.truncate(32 * 1024);
                if !read(env, &mut buf) {
                    return None;
                }
            }
            let wide: Vec<u16> = buf.as_chunks::<2>().0.iter().map(|c| u16::from_ne_bytes(*c)).collect();
            Some(String::from_utf16_lossy(&wide))
        })();
        CloseHandle(h);
        out
    }
}

#[cfg(not(any(target_os = "linux", all(windows, target_pointer_width = "64"))))]
fn environment(_pid: u32) -> Option<String> {
    None
}

/// (pid, remote address, remote port) of the established (or opening)
/// TCP connections of the processes in `pids`.
#[cfg(windows)]
fn socket_rows(pids: &HashSet<u32>) -> Vec<(u32, IpAddr, u16)> {
    crate::peer::tcp_table()
        .into_iter()
        .filter(|r| matches!(r.state, crate::peer::TCP_ESTABLISHED | crate::peer::TCP_SYN_SENT) && pids.contains(&r.pid))
        .map(|r| (r.pid, r.remote.ip(), r.remote.port()))
        .collect()
}

#[cfg(target_os = "linux")]
fn socket_rows(pids: &HashSet<u32>) -> Vec<(u32, IpAddr, u16)> {
    let mut by_inode: HashMap<u64, (IpAddr, u16)> = HashMap::new();
    for (file, v6) in [("/proc/net/tcp", false), ("/proc/net/tcp6", true)] {
        if let Ok(text) = std::fs::read_to_string(file) {
            for (inode, ip, port, state) in parse_proc_net(&text, v6) {
                if state == 1 || state == 2 {
                    by_inode.insert(inode, (ip, port));
                }
            }
        }
    }
    let mut out = Vec::new();
    for pid in pids {
        let Ok(dir) = std::fs::read_dir(format!("/proc/{pid}/fd")) else { continue };
        for fd in dir.flatten() {
            let Ok(link) = std::fs::read_link(fd.path()) else { continue };
            let link = link.to_string_lossy();
            if let Some(n) = link.strip_prefix("socket:[").and_then(|s| s.strip_suffix(']')).and_then(|s| s.parse::<u64>().ok()) {
                if let Some((ip, port)) = by_inode.get(&n) {
                    out.push((*pid, *ip, *port));
                }
            }
        }
    }
    out
}

#[cfg(target_os = "macos")]
fn socket_rows(pids: &HashSet<u32>) -> Vec<(u32, IpAddr, u16)> {
    if pids.is_empty() {
        return vec![];
    }
    let list: Vec<String> = pids.iter().map(u32::to_string).collect();
    let mut cmd = std::process::Command::new("lsof");
    cmd.args(["-nP", "-a", "-iTCP", "-sTCP:ESTABLISHED,SYN_SENT", "-F", "pn", "-p", &list.join(",")]);
    match crate::proc::run_timeout(&mut cmd, std::time::Duration::from_secs(5)) {
        Ok(o) => parse_lsof(&String::from_utf8_lossy(&o.stdout)),
        Err(_) => vec![],
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn socket_rows(_pids: &HashSet<u32>) -> Vec<(u32, IpAddr, u16)> {
    vec![]
}

/// /proc/net/tcp (or tcp6): (inode, remote address, remote port, state).
#[allow(dead_code)]
pub fn parse_proc_net(text: &str, v6: bool) -> Vec<(u64, IpAddr, u16, u8)> {
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 10 {
            continue;
        }
        let Some((addr, port)) = f[2].split_once(':') else { continue };
        let (Ok(port), Ok(state), Ok(inode)) = (u16::from_str_radix(port, 16), u8::from_str_radix(f[3], 16), f[9].parse::<u64>()) else {
            continue;
        };
        let ip = if v6 {
            if addr.len() != 32 {
                continue;
            }
            let mut b = [0u8; 16];
            let mut ok = true;
            for w in 0..4 {
                match u32::from_str_radix(&addr[w * 8..w * 8 + 8], 16) {
                    Ok(x) => b[w * 4..w * 4 + 4].copy_from_slice(&x.to_le_bytes()),
                    Err(_) => ok = false,
                }
            }
            if !ok {
                continue;
            }
            IpAddr::V6(Ipv6Addr::from(b))
        } else {
            match u32::from_str_radix(addr, 16) {
                Ok(x) => IpAddr::V4(Ipv4Addr::from(x.to_le_bytes())),
                Err(_) => continue,
            }
        };
        out.push((inode, ip, port, state));
    }
    out
}

/// `lsof -F pn` lines: (pid, remote address, remote port).
#[allow(dead_code)]
pub fn parse_lsof(text: &str) -> Vec<(u32, IpAddr, u16)> {
    let mut out = Vec::new();
    let mut pid = None;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix('p') {
            pid = p.trim().parse::<u32>().ok();
        } else if let (Some(n), Some(pid)) = (line.strip_prefix('n'), pid) {
            let Some((_, remote)) = n.split_once("->") else { continue };
            let Some((host, port)) = remote.rsplit_once(':') else { continue };
            let host = host.trim_matches(|c| c == '[' || c == ']');
            if let (Ok(ip), Ok(port)) = (host.parse::<IpAddr>(), port.trim().parse::<u16>()) {
                out.push((pid, ip, port));
            }
        }
    }
    out
}

/// A host's addresses, as this machine resolves it (an address is itself).
pub fn resolve(name: &str) -> Vec<IpAddr> {
    use std::net::ToSocketAddrs;
    if let Ok(ip) = name.parse::<IpAddr>() {
        return vec![ip];
    }
    let mut out: Vec<IpAddr> = (name, 443).to_socket_addrs().map(|a| a.map(|s| plain(s.ip())).collect()).unwrap_or_default();
    out.sort();
    out.dedup();
    out
}

/// Several hosts resolved, as `{name: [address...]}` (the remote channel's
/// `net` answer).
pub fn resolve_all(names: &[String]) -> Map<String, Value> {
    names.iter().take(64).map(|n| (n.clone(), json!(resolve(n).iter().map(IpAddr::to_string).collect::<Vec<_>>()))).collect()
}

// -- the book: what each session named and reached --------------------------

#[derive(Clone, Debug)]
struct Seen {
    named: Named,
    first: f64,
    last: f64,
}

#[derive(Clone, Debug)]
struct Saw {
    conn: Conn,
    first: f64,
    last: f64,
}

/// What each session (by key) named and reached in the last hour, and the
/// addresses of the hosts named, by the machine that resolved them (None:
/// this one).
#[derive(Default)]
pub struct Book {
    named: HashMap<String, Vec<Seen>>,
    /// Tool calls running now: key -> tool_use_id -> (what it named, since).
    running: HashMap<String, HashMap<String, (Vec<Named>, f64)>>,
    saw: HashMap<String, Vec<Saw>>,
    /// When each key's connections were last listed.
    sampled: HashMap<String, f64>,
    /// The machine each key runs on.
    place: HashMap<String, Option<String>>,
    resolved: HashMap<(Option<String>, String), (Vec<IpAddr>, f64)>,
}

impl Book {
    pub fn new() -> Self {
        Self::default()
    }

    /// One tool hook of session `key` on `host` (None: this machine): a
    /// PreToolUse's `net` (what hooks.rs read from the call) is recorded and
    /// the call is running; its PostToolUse ends it. Subagents' calls count:
    /// they are the session's.
    pub fn note_tool(&mut self, key: &str, host: Option<&str>, payload: &Map<String, Value>, now: f64) {
        let event = payload.get("hook_event_name").and_then(Value::as_str).unwrap_or("");
        let tid = payload.get("tool_use_id").map(crate::pyish::py_str).unwrap_or_default();
        match event {
            "PreToolUse" => {
                let names: Vec<Named> = payload.get("net").and_then(Value::as_array).into_iter().flatten()
                    .take(MAX_NAMED).filter_map(Named::from_json).collect();
                if names.is_empty() {
                    return;
                }
                self.place.insert(key.to_string(), host.map(str::to_string));
                let list = self.named.entry(key.to_string()).or_default();
                for n in &names {
                    match list.iter_mut().find(|s| s.named == *n) {
                        Some(s) => s.last = now,
                        None => list.push(Seen { named: n.clone(), first: now, last: now }),
                    }
                }
                if list.len() > MAX_PER_KEY {
                    list.sort_by(|a, b| b.last.total_cmp(&a.last));
                    list.truncate(MAX_PER_KEY);
                }
                if !tid.is_empty() {
                    self.running.entry(key.to_string()).or_default().insert(tid, (names, now));
                }
            }
            "PostToolUse" | "PostToolUseFailure" => {
                let Some((names, _)) = self.running.get_mut(key).and_then(|r| r.remove(&tid)) else { return };
                if let Some(list) = self.named.get_mut(key) {
                    for s in list.iter_mut().filter(|s| names.contains(&s.named)) {
                        s.last = now;
                    }
                }
            }
            _ => {}
        }
    }

    /// Whether a tool call that names a host is running in a session on
    /// this machine: then connections are listed more often.
    pub fn busy_here(&self) -> bool {
        self.running.iter().any(|(k, r)| !r.is_empty() && self.place.get(k).is_none_or(Option::is_none))
    }

    /// Session `key`'s connections, listed at `at`.
    pub fn note_conns(&mut self, key: &str, host: Option<&str>, conns: &[Conn], at: f64) {
        self.sampled.insert(key.to_string(), at);
        if conns.is_empty() && !self.saw.contains_key(key) {
            return;
        }
        self.place.insert(key.to_string(), host.map(str::to_string));
        let list = self.saw.entry(key.to_string()).or_default();
        for c in conns {
            match list.iter_mut().find(|s| s.conn.exe == c.exe && s.conn.ip == c.ip && s.conn.port == c.port && s.conn.root == c.root) {
                Some(s) => {
                    s.last = at;
                    s.conn.pid = c.pid;
                }
                None => list.push(Saw { conn: c.clone(), first: at, last: at }),
            }
        }
        if list.len() > MAX_PER_KEY {
            list.sort_by(|a, b| b.last.total_cmp(&a.last));
            list.truncate(MAX_PER_KEY);
        }
    }

    /// `name` resolved on `host` (None: here) to `ips`.
    pub fn note_resolved(&mut self, host: Option<&str>, name: &str, ips: Vec<IpAddr>, at: f64) {
        self.resolved.insert((host.map(str::to_string), name.to_string()), (ips, at));
    }

    /// The hosts to resolve on `host` (None: here): named there in the last
    /// hour, or Claude Code's own, and not resolved in the last ten minutes.
    pub fn wanted(&self, host: Option<&str>, now: f64) -> Vec<String> {
        let place = host.map(str::to_string);
        let mut out: BTreeSet<String> = BTreeSet::new();
        let fresh = |n: &str| self.resolved.get(&(place.clone(), n.to_string())).is_some_and(|(_, t)| now - t < RESOLVE_EVERY_S);
        let here: bool = self.place.values().any(|p| *p == place);
        if here || host.is_none() {
            for n in CLAUDE_HOSTS {
                if !fresh(n) {
                    out.insert(n.to_string());
                }
            }
        }
        for (k, list) in &self.named {
            if self.place.get(k).cloned().flatten() != place {
                continue;
            }
            for s in list.iter().filter(|s| now - s.last <= KEEP_S && !s.named.host.is_empty()) {
                let name = s.named.resolve_name();
                if name.parse::<IpAddr>().is_err() && !fresh(name) {
                    out.insert(name.to_string());
                }
            }
        }
        out.into_iter().take(64).collect()
    }

    /// Forget what is older than the hour.
    pub fn prune(&mut self, now: f64) {
        for list in self.named.values_mut() {
            list.retain(|s| now - s.last <= KEEP_S);
        }
        self.named.retain(|_, l| !l.is_empty());
        for list in self.saw.values_mut() {
            list.retain(|s| now - s.last <= KEEP_S);
        }
        self.saw.retain(|_, l| !l.is_empty());
        for r in self.running.values_mut() {
            r.retain(|_, (_, since)| now - *since <= RUNNING_MAX_S);
        }
        self.running.retain(|_, r| !r.is_empty());
        self.sampled.retain(|k, t| now - *t <= KEEP_S || self.saw.contains_key(k));
        let keys: HashSet<String> = self.named.keys().chain(self.saw.keys()).chain(self.sampled.keys()).cloned().collect();
        self.place.retain(|k, _| keys.contains(k));
        self.resolved.retain(|_, (_, t)| now - *t <= KEEP_S);
    }

    /// The Network area: `{resources, links}`. `node_of` gives the map node
    /// a session key belongs to (a session's own, or the Helper or Relay it
    /// runs for); a key with no node is left out.
    pub fn json(&self, now: f64, node_of: &dyn Fn(&str) -> Option<String>) -> Value {
        #[derive(Default)]
        struct Res {
            name: String,
            kinds: BTreeSet<usize>,
            ports: BTreeSet<u16>,
            addrs: BTreeSet<String>,
            live: bool,
            last: f64,
            nodes: BTreeSet<String>,
            exe: BTreeSet<String>,
        }
        #[derive(Default)]
        struct Link {
            live: bool,
            first: f64,
            last: f64,
            via: BTreeSet<String>,
            confirmed: bool,
            ports: BTreeSet<u16>,
        }
        let rank = |k: &str| KINDS.iter().position(|x| *x == k).unwrap_or(KINDS.len());
        let mut res: HashMap<String, Res> = HashMap::new();
        let mut links: HashMap<(String, String), Link> = HashMap::new();
        // Each machine's named hosts with their addresses, for the join.
        let mut by_place: HashMap<Option<String>, NamedAddrs> = HashMap::new();
        let addr_of = |place: &Option<String>, host: &str| -> Option<Vec<IpAddr>> {
            if let Ok(ip) = host.parse::<IpAddr>() {
                return Some(vec![ip]);
            }
            self.resolved.get(&(place.clone(), host.to_string())).map(|(ips, _)| ips.clone())
        };
        let mut owned: Vec<(Option<String>, String, &'static str, Vec<IpAddr>)> = Vec::new();
        for (k, list) in &self.named {
            let place = self.place.get(k).cloned().flatten();
            for s in list.iter().filter(|s| now - s.last <= KEEP_S && !s.named.host.is_empty()) {
                if let Some(ips) = addr_of(&place, s.named.resolve_name()) {
                    owned.push((place.clone(), s.named.resource_id(), s.named.kind, ips));
                }
            }
        }
        for (place, rid, kind, ips) in &owned {
            by_place.entry(place.clone()).or_default().push((rid.clone(), kind, ips));
        }
        let claude_ips: HashMap<Option<String>, HashSet<IpAddr>> = {
            let mut m: HashMap<Option<String>, HashSet<IpAddr>> = HashMap::new();
            for ((place, name), (ips, _)) in &self.resolved {
                if CLAUDE_HOSTS.contains(&name.as_str()) {
                    m.entry(place.clone()).or_default().extend(ips.iter().copied());
                }
            }
            m
        };
        let mut add = |node: &str, rid: &str, name: &str, kind: &str, live: bool, (first, last): (f64, f64), via: String,
                       port: Option<u16>, conn: Option<&Conn>| {
            let r = res.entry(rid.to_string()).or_default();
            if r.name.is_empty() {
                r.name = name.to_string();
            }
            r.kinds.insert(rank(kind));
            r.ports.extend(port);
            r.live |= live;
            r.last = r.last.max(last);
            r.nodes.insert(node.to_string());
            if let Some(c) = conn {
                if r.addrs.len() < 6 {
                    r.addrs.insert(c.ip.to_string());
                }
                if !c.exe.is_empty() {
                    r.exe.insert(c.exe.clone());
                }
            }
            let l = links.entry((node.to_string(), rid.to_string())).or_default();
            l.first = if l.first == 0.0 { first } else { l.first.min(first) };
            l.live |= live;
            l.last = l.last.max(last);
            l.via.insert(via);
            l.confirmed |= conn.is_some();
            l.ports.extend(port);
        };
        let keys: BTreeSet<&String> = self.named.keys().chain(self.saw.keys()).collect();
        for key in keys {
            let Some(node) = node_of(key) else { continue };
            let place = self.place.get(key).cloned().flatten();
            let running: Vec<&Named> = self.running.get(key).into_iter().flat_map(|r| r.values()).flat_map(|(n, _)| n).collect();
            let mine: Vec<&Seen> = self.named.get(key).into_iter().flatten().filter(|s| now - s.last <= KEEP_S).collect();
            for s in &mine {
                let n = &s.named;
                let name = if n.host.is_empty() { n.label.clone() } else { n.host.clone() };
                let live = running.contains(&n);
                add(&node, &n.resource_id(), &name, n.kind, live, (s.first, s.last), n.via.clone(), n.port, None);
            }
            let sampled = self.sampled.get(key).copied().unwrap_or(0.0);
            let here = by_place.get(&place);
            for s in self.saw.get(key).into_iter().flatten().filter(|s| now - s.last <= KEEP_S) {
                let c = &s.conn;
                let live = s.last >= sampled - 0.001;
                let via = format!("{} connection", if c.exe.is_empty() { "a" } else { &c.exe });
                // Its own session's named hosts first, then one another session
                // on the machine named, if that kind lends its name (`lends`).
                let named = mine.iter()
                    .filter(|m| !m.named.host.is_empty())
                    .find(|m| addr_of(&place, m.named.resolve_name()).is_some_and(|ips| ips.contains(&c.ip)))
                    .map(|m| (m.named.resource_id(), m.named.host.clone(), m.named.kind))
                    .or_else(|| here.and_then(|v| v.iter().find(|(rid, kind, ips)| ips.contains(&c.ip) && lends(rid, kind)))
                        .map(|(rid, kind, _)| (rid.clone(), rid.trim_start_matches("net:").to_string(), *kind)));
                let (rid, name, kind) = match named {
                    Some(x) => x,
                    None if anthropic(c.ip) || c.root || claude_ips.get(&place).is_some_and(|s| s.contains(&c.ip)) => {
                        ("net:claude".to_string(), "Claude Code".to_string(), "claude")
                    }
                    None => (format!("net:ip:{}", c.ip), c.ip.to_string(), "address"),
                };
                add(&node, &rid, &name, kind, live, (s.first, s.last), via, Some(c.port), Some(c));
            }
        }
        let mut out_res: Vec<(usize, String, Value)> = res.into_iter().map(|(id, r)| {
            let group = r.kinds.iter().next().map(|i| KINDS.get(*i).copied().unwrap_or("address")).unwrap_or("address");
            let gi = KINDS.iter().position(|k| *k == group).unwrap_or(KINDS.len());
            let v = json!({"id": id, "kind": "resource", "group": group, "name": r.name.clone(), "ports": r.ports, "addrs": r.addrs,
                           "live": r.live, "last": r.last, "nodes": r.nodes.len(), "exe": r.exe});
            (gi, r.name, v)
        }).collect();
        out_res.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let mut out_links: Vec<Value> = links.into_iter().map(|((from, to), l)| {
            json!({"from": from, "to": to, "live": l.live, "first": l.first, "last": l.last, "via": l.via, "confirmed": l.confirmed, "ports": l.ports})
        }).collect();
        out_links.sort_by(|a, b| (a["from"].as_str(), a["to"].as_str()).cmp(&(b["from"].as_str(), b["to"].as_str())));
        json!({"resources": out_res.into_iter().map(|(_, _, v)| v).collect::<Vec<_>>(), "links": out_links})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;
    impl Lookup for Fake {
        fn git_remote(&self, cwd: &str, name: &str) -> Option<String> {
            match (cwd, name) {
                (_, "") | (_, "origin") => Some("git@github.com:me/repo.git".into()),
                (_, "lab") => Some("ssh://git@gitlab.lab.example:2222/x.git".into()),
                _ => None,
            }
        }
        fn mcp_url(&self, _cwd: &str, server: &str) -> Option<String> {
            (server == "linear").then(|| "https://mcp.linear.app/sse".to_string())
        }
        fn ssh_target(&self, host: &str) -> Option<(String, Option<u16>)> {
            match host {
                "devbox" => Some(("192.168.1.34".into(), Some(2201))),
                "github.com" => Some(("github.com".into(), Some(22))),
                _ => None,
            }
        }
    }

    fn cmd(c: &str) -> Vec<(String, String, Option<u16>, String)> {
        from_command(c, true, "/w", &Fake).into_iter().map(|n| (n.kind.to_string(), if n.host.is_empty() { n.label } else { n.host }, n.port, n.via)).collect()
    }
    fn hosts(c: &str) -> Vec<String> {
        cmd(c).into_iter().map(|x| x.1).collect()
    }
    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn words_split_at_operators_and_lose_their_quotes() {
        assert_eq!(simple_commands("cd x && ssh -p 2 'a b'; echo \"hi there\" | grep h", true),
                   vec![vec!["cd", "x"], vec!["ssh", "-p", "2", "a b"], vec!["echo", "hi there"], vec!["grep", "h"]]);
        assert_eq!(simple_commands("ssh host # ssh other", true), vec![vec!["ssh", "host"]]);
        assert_eq!(simple_commands(r"& 'C:\Program Files\ssh.exe' h1", false), vec![vec![r"C:\Program Files\ssh.exe", "h1"]]);
    }

    #[test]
    fn heredoc_and_here_string_bodies_are_not_commands() {
        let c = "cat > f.md <<'EOF'\nssh secret-host\ncurl https://in-a-doc.example\nEOF\nssh real-host";
        assert_eq!(hosts(c), ["real-host"]);
        let p = "$t = @'\nssh nope\n'@\nssh yes";
        assert_eq!(from_command(p, false, "", &Fake).iter().map(|n| n.host.as_str()).collect::<Vec<_>>(), ["yes"]);
    }

    #[test]
    fn ssh_family_names_its_destination_and_port() {
        assert_eq!(cmd("ssh -i key -p 2222 les@build01 uptime"), [("ssh".into(), "build01".into(), Some(2222), "ssh".into())]);
        assert_eq!(hosts("ssh -J jump.example dev.example ls"), ["dev.example", "jump.example"]);
        assert_eq!(cmd("ssh -o Port=2200 Host.Example")[0].2, Some(2200));
        assert_eq!(hosts("ssh -NfL 8080:localhost:80 gw.example"), ["gw.example"]);
        assert_eq!(cmd("scp -P 2022 a.txt pi@raspberrypi.local:/tmp/")[0], ("ssh".into(), "raspberrypi.local".into(), Some(2022), "scp".into()));
        assert!(hosts(r"scp C:\x\a.txt ./b:c").is_empty(), "local paths, not hosts");
        assert_eq!(hosts("rsync -av -e ssh src/ deploy@web1.example:/srv/"), ["web1.example"]);
        assert_eq!(cmd("rsync rsync://mirror.example/pub/ .")[0].0, "net");
        assert_eq!(hosts("sftp files.example"), ["files.example"]);
        assert!(hosts("ssh localhost").is_empty() && hosts("ssh 127.0.0.1").is_empty(), "this machine is not the network");
    }

    #[test]
    fn an_ssh_alias_resolves_by_its_config() {
        let got = from_command("ssh devbox uptime", true, "", &Fake);
        assert_eq!((got[0].host.as_str(), got[0].target.as_str(), got[0].port), ("devbox", "192.168.1.34", Some(2201)));
        assert_eq!(got[0].json()["target"], "192.168.1.34");
        assert_eq!(Named::from_json(&got[0].json()).unwrap(), got[0], "it survives the hook's trip");
        assert_eq!(from_command("ssh -p 2222 devbox", true, "", &Fake)[0].port, Some(2222), "a port given wins over the config");
        assert!(from_command("git push", true, "", &Fake)[0].target.is_empty(), "no alias: nothing to add");
        assert_eq!(parse_ssh_g("user les\nhostname 192.168.1.34\nport 22\n"), Some(("192.168.1.34".into(), Some(22))));
        // The join goes by the alias's address.
        let mut b = Book::new();
        b.note_tool("S1", None, &pre("t", json!([got[0].json()])), 1.0);
        assert!(!b.wanted(None, 1.0).contains(&"192.168.1.34".to_string()), "an address needs no resolving");
        b.note_conns("S1", None, &[conn("ssh", false, "192.168.1.34", 2201)], 2.0);
        let v = b.json(3.0, &node);
        let l = v["links"].as_array().unwrap().iter().find(|l| l["to"] == "net:devbox").cloned().unwrap();
        assert_eq!(l["confirmed"], true, "{v}");
    }

    #[test]
    fn git_names_the_remote_given_or_the_branch_remote() {
        assert_eq!(cmd("git clone https://github.com/a/b.git")[0], ("git".into(), "github.com".into(), None, "git clone".into()));
        assert_eq!(cmd("git push")[0], ("git".into(), "github.com".into(), Some(22), "git push".into()));
        assert_eq!(cmd("git -C sub fetch lab")[0].1, "gitlab.lab.example");
        assert_eq!(cmd("git fetch lab")[0].2, Some(2222));
        assert_eq!(hosts("git pull --rebase origin main"), ["github.com"]);
        assert_eq!(hosts("git push git@bitbucket.org:t/r.git HEAD"), ["bitbucket.org"]);
        assert!(hosts("git commit -m 'see https://example.com/issue'").is_empty(), "a message is not a connection");
        assert!(hosts("git status && git log").is_empty());
        assert!(hosts("git fetch nosuch").is_empty(), "an unknown remote names nothing");
    }

    #[test]
    fn urls_tools_and_package_managers() {
        assert_eq!(cmd("curl -sS https://api.example.com:8443/v1?x=1")[0], ("web".into(), "api.example.com".into(), Some(8443), "curl".into()));
        assert_eq!(hosts("python fetch.py --url=https://data.example.org/x"), ["data.example.org"]);
        assert!(hosts("echo https://x.example").is_empty() && hosts("curl http://localhost:3000").is_empty());
        assert_eq!(cmd("gh pr list")[0].1, "api.github.com");
        assert!(hosts("gh --version").is_empty());
        assert_eq!(cmd("npm install left-pad")[0], ("pkg".into(), "registry.npmjs.org".into(), Some(443), "npm install".into()));
        assert!(hosts("npm test").is_empty() && hosts("cargo build").is_empty());
        assert_eq!(hosts("python -m pip install requests"), ["pypi.org"]);
        assert_eq!(hosts("uv pip install x"), ["pypi.org"]);
        assert!(hosts("uv pip list").is_empty());
        assert_eq!(hosts("sudo apt-get update"), ["apt repositories"]);
        assert_eq!(hosts("docker pull ghcr.io/o/i:1"), ["ghcr.io"]);
        assert_eq!(hosts("docker pull ubuntu"), ["registry-1.docker.io"]);
        assert_eq!(hosts("timeout 30 nc -z db.internal 5432"), ["db.internal"]);
        assert_eq!(cmd("nc db.internal 5432")[0].2, Some(5432));
        assert_eq!(hosts("ping -n 2 8.8.8.8"), ["8.8.8.8"]);
        assert_eq!(hosts("FOO=1 env BAR=2 curl https://a.example"), ["a.example"]);
        assert_eq!(hosts(r#"bash -c "ssh inner.example ls""#), ["inner.example"]);
        assert_eq!(from_command("Test-NetConnection -ComputerName srv.example -Port 443", false, "", &Fake)[0].port, Some(443));
        assert_eq!(from_command("Invoke-WebRequest -Uri https://ps.example/a -OutFile x", false, "", &Fake)[0].host, "ps.example");
    }

    #[test]
    fn tools_name_their_hosts() {
        let i = obj(json!({"url": "https://Docs.Example.com/page?q=secret"}));
        let got = intents("WebFetch", &i, "", &Fake);
        assert_eq!(got[0].host, "docs.example.com", "host only: no path, no query");
        assert_eq!(got[0].json(), json!({"kind": "web", "host": "docs.example.com", "via": "WebFetch"}));
        assert_eq!(intents("WebSearch", &obj(json!({"query": "x"})), "", &Fake)[0].resource_id(), "net:search:web search");
        assert_eq!(intents("mcp__linear__list_issues", &Map::new(), "", &Fake)[0].host, "mcp.linear.app");
        assert_eq!(intents("mcp__claude_ai_Google_Drive__search", &Map::new(), "", &Fake)[0].label, "Google Drive (claude.ai)");
        assert!(intents("mcp__plugin_imperatorium_imperatorium__sessions", &Map::new(), "", &Fake).is_empty());
        assert!(intents("mcp__localfiles__read", &Map::new(), "", &Fake).is_empty(), "a stdio server is a local process");
        assert!(intents("Read", &obj(json!({"file_path": "https://x.example"})), "", &Fake).is_empty());
    }

    #[test]
    fn hook_entries_are_checked() {
        assert!(Named::from_json(&json!({"kind": "web", "host": "a.example", "via": "curl"})).is_some());
        assert!(Named::from_json(&json!({"kind": "claude", "host": "a.example"})).is_none(), "only the dispatcher makes these");
        assert!(Named::from_json(&json!({"kind": "web", "host": "a b"})).is_none());
        assert!(Named::from_json(&json!({"kind": "web", "host": "localhost"})).is_none());
        assert!(Named::from_json(&json!({"kind": "web", "host": "x.example", "via": "v".repeat(50)})).is_none());
        assert!(Named::from_json(&json!({"kind": "evil", "host": "x.example"})).is_none());
        assert_eq!(clean_host("[2001:db8::1]:22"), Some(("2001:db8::1".into(), Some(22))));
        assert_eq!(clean_host("$HOST"), None);
    }

    #[test]
    fn proc_net_and_lsof_parse() {
        let v4 = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 0A01A8C0:0016 01 00000000:00000000 00:00000000 00000000  1000        0 12345 1 0000000000000000 100 0 0 10 0\n";
        assert_eq!(parse_proc_net(v4, false), vec![(12345, "192.168.1.10".parse().unwrap(), 22, 1)]);
        let v6 = "header\n   0: 00000000000000000000000001000000:1F90 B80D0120000000000000000001000000:01BB 01 0:0 0:0 0 1000 0 777 1\n";
        assert_eq!(parse_proc_net(v6, true), vec![(777, "2001:db8::1".parse().unwrap(), 443, 1)]);
        let l = "p42\nn10.0.0.2:51000->93.184.216.34:443\np43\nn[::1]:5->[2001:db8::2]:22\n";
        assert_eq!(parse_lsof(l), vec![(42, "93.184.216.34".parse().unwrap(), 443), (43, "2001:db8::2".parse().unwrap(), 22)]);
    }

    fn pre(tid: &str, net: Value) -> Map<String, Value> {
        obj(json!({"hook_event_name": "PreToolUse", "tool_use_id": tid, "net": net}))
    }
    fn post(tid: &str) -> Map<String, Value> {
        obj(json!({"hook_event_name": "PostToolUse", "tool_use_id": tid}))
    }
    fn conn(exe: &str, root: bool, ip: &str, port: u16) -> Conn {
        Conn { pid: 7, exe: exe.into(), root, ip: ip.parse().unwrap(), port }
    }
    fn node(k: &str) -> Option<String> {
        match k {
            "S1" => Some("S1".into()),
            "HS" => Some("h-1".into()),
            "dev/R1" => Some("dev/R1".into()),
            _ => None,
        }
    }

    #[test]
    fn named_hosts_join_the_connections_to_their_addresses() {
        let mut b = Book::new();
        b.note_tool("S1", None, &pre("t1", json!([{"kind": "ssh", "host": "build01", "port": 22, "via": "ssh"}])), 100.0);
        b.note_resolved(None, "build01", vec!["10.0.0.5".parse().unwrap()], 100.0);
        b.note_resolved(None, "api.anthropic.com", vec!["160.79.104.10".parse().unwrap()], 100.0);
        b.note_conns("S1", None, &[conn("ssh", false, "10.0.0.5", 22), conn("claude", true, "160.79.104.10", 443),
                                   conn("python", false, "93.184.216.34", 443), conn("claude", true, "34.149.66.165", 443)], 101.0);
        let v = b.json(102.0, &node);
        let res: Vec<(&str, &str)> = v["resources"].as_array().unwrap().iter().map(|r| (r["id"].as_str().unwrap(), r["group"].as_str().unwrap())).collect();
        assert_eq!(res, [("net:build01", "ssh"), ("net:ip:93.184.216.34", "address"), ("net:claude", "claude")]);
        let ssh = v["links"].as_array().unwrap().iter().find(|l| l["to"] == "net:build01").unwrap();
        assert_eq!((ssh["live"].as_bool(), ssh["confirmed"].as_bool()), (Some(true), Some(true)), "the ssh call runs and its connection is open");
        assert_eq!(ssh["via"], json!(["ssh", "ssh connection"]));
        let claude = v["resources"].as_array().unwrap().iter().find(|r| r["id"] == "net:claude").unwrap();
        assert_eq!(claude["addrs"], json!(["160.79.104.10", "34.149.66.165"]), "claude's own unknown connections fold in too");
        // The call ends and the connection closes: still listed, not live.
        b.note_tool("S1", None, &post("t1"), 103.0);
        b.note_conns("S1", None, &[], 104.0);
        let v = b.json(105.0, &node);
        assert!(v["links"].as_array().unwrap().iter().all(|l| l["live"] == false), "{v}");
        assert!(!b.busy_here());
        // An hour later it is gone.
        b.prune(104.0 + KEEP_S + 1.0);
        assert_eq!(b.json(104.0 + KEEP_S + 1.0, &node)["resources"], json!([]));
    }

    /// 2026-12-24: one session WebFetched a docs site on a CDN address, and
    /// another session's idle connection to the same address took its name.
    #[test]
    fn only_ssh_hosts_and_literal_addresses_name_another_sessions_connections() {
        let mut b = Book::new();
        b.note_tool("S1", None, &pre("t1", json!([
            {"kind": "web", "host": "docs.example", "via": "WebFetch"},
            {"kind": "ssh", "host": "build01", "port": 22, "via": "ssh"},
            {"kind": "web", "host": "93.184.216.34", "via": "curl"}])), 100.0);
        b.note_resolved(None, "docs.example", vec!["216.150.1.1".parse().unwrap()], 100.0);
        b.note_resolved(None, "build01", vec!["10.0.0.5".parse().unwrap()], 100.0);
        b.note_conns("S1", None, &[conn("claude", true, "216.150.1.1", 443)], 101.0);
        b.note_conns("HS", None, &[conn("claude", true, "216.150.1.1", 443), conn("python", false, "216.150.1.1", 443),
                                   conn("ssh", false, "10.0.0.5", 22), conn("python", false, "93.184.216.34", 443)], 101.0);
        let v = b.json(102.0, &node);
        let to = |from: &str| -> BTreeSet<String> {
            v["links"].as_array().unwrap().iter().filter(|l| l["from"] == from).map(|l| l["to"].as_str().unwrap().to_string()).collect()
        };
        assert!(to("S1").contains("net:docs.example"), "its own fetch names its own connection: {v}");
        assert_eq!(to("h-1"), BTreeSet::from(["net:claude", "net:ip:216.150.1.1", "net:build01", "net:93.184.216.34"].map(String::from)),
                   "the shared web address stays Claude Code's or an address; the ssh host and the literal address lend their names");
    }

    #[test]
    fn keys_map_to_their_nodes_and_hosts_resolve_where_they_run() {
        let mut b = Book::new();
        b.note_tool("HS", None, &pre("t", json!([{"kind": "web", "host": "docs.example", "via": "WebFetch"}])), 10.0);
        assert!(b.busy_here(), "a call naming a host runs here");
        b.note_tool("dev/R1", Some("dev"), &pre("u", json!([{"kind": "ssh", "host": "db1", "via": "ssh"}])), 10.0);
        b.note_tool("nobody", None, &pre("w", json!([{"kind": "web", "host": "x.example", "via": "curl"}])), 10.0);
        let v = b.json(11.0, &node);
        let froms: BTreeSet<&str> = v["links"].as_array().unwrap().iter().map(|l| l["from"].as_str().unwrap()).collect();
        assert_eq!(froms, BTreeSet::from(["h-1", "dev/R1"]), "a Helper's session is the Helper; a key with no node is left out");
        assert!(b.wanted(Some("dev"), 11.0).contains(&"db1".to_string()));
        assert!(!b.wanted(None, 11.0).contains(&"db1".to_string()), "a host's names resolve on the host");
        assert!(b.wanted(None, 11.0).contains(&"docs.example".to_string()));
        b.note_resolved(None, "docs.example", vec![], 11.0);
        assert!(!b.wanted(None, 12.0).contains(&"docs.example".to_string()));
        // A tool call with nothing named records nothing; a bad entry is dropped.
        b.note_tool("S1", None, &pre("z", json!([{"kind": "web", "host": "bad host"}])), 12.0);
        assert!(!b.json(12.0, &node)["links"].as_array().unwrap().iter().any(|l| l["from"] == "S1"));
    }

    #[test]
    fn a_v4_mapped_address_is_v4_and_loopback_is_not_external() {
        assert_eq!(plain("::ffff:10.0.0.1".parse().unwrap()), "10.0.0.1".parse::<IpAddr>().unwrap());
        assert!(!is_external("127.0.0.1".parse().unwrap()) && !is_external("::ffff:127.0.0.1".parse().unwrap()));
        assert!(is_external("192.168.1.2".parse().unwrap()), "a LAN host is a place sessions reach");
        assert!(anthropic("160.79.105.1".parse().unwrap()) && !anthropic("160.79.106.1".parse().unwrap()));
    }

    #[test]
    fn msys_knows_a_programs_parent_when_windows_does_not() {
        let ps = "      PID    PPID    PGID     WINPID   TTY         UID    STIME COMMAND\n      546       1     546      56864  ?         197609 21:13:34 /usr/bin/bash\nS     548     546     546      62020  ?         197609 21:13:36 /usr/bin/ssh\n";
        let rows = parse_msys_ps(ps);
        assert_eq!(rows, vec![(546, 1, 56864), (548, 546, 62020)]);
        assert_eq!(msys_chain(&rows, 62020), vec![56864], "ssh's parent is the bash beneath the session");
        assert!(msys_chain(&rows, 56864).is_empty(), "msys pid 1 is no process");
        assert!(msys_chain(&rows, 999).is_empty());
    }

    #[test]
    fn the_session_is_read_from_an_environment_block() {
        assert_eq!(claude_pid_in("PATH=/bin\0CLAUDE_PID=3952\0X=1\0\0"), Some(3952));
        assert_eq!(claude_pid_in("PATH=/bin\0NOT_CLAUDE_PID=1\0"), None);
    }

    /// A child given CLAUDE_PID, as the Bash tool's programs are: its
    /// environment is read back (the orphan case: its parent gone).
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_process_environment_names_its_session() {
        // ping itself, not through cmd: a killed cmd would leave its ping.
        let mut cmd = if cfg!(windows) { std::process::Command::new("ping") } else { std::process::Command::new("sleep") };
        if cfg!(windows) {
            cmd.args(["-n", "4", "127.0.0.1"]);
        } else {
            cmd.arg("3");
        }
        let mut child = cmd.env("CLAUDE_PID", "4242").stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let got = environment(child.id()).as_deref().and_then(claude_pid_in);
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(got, Some(4242));
    }

    /// Made-up processes (pids no process has): (pid, parent, program).
    fn made_up(rows: &[(u32, u32, &str)]) -> Vec<crate::procs::Proc> {
        rows.iter().map(|(p, pp, e)| (*p, *pp, e.to_string(), None)).collect()
    }

    #[test]
    fn the_whole_line_is_walked_however_deep() {
        // Forty levels between the caller and claude: more than either of
        // the limits the walks had (10 and 16).
        let mut rows: Vec<(u32, u32, &str)> = (0..40).map(|i| (900_000 + i, 900_001 + i, "sh")).collect();
        rows.push((900_040, 900_041, "claude"));
        rows.push((900_041, 0, "explorer"));
        let got = ancestry(900_000, &made_up(&rows));
        assert_eq!(got.line.len(), 42, "{:?}", got.line);
        assert!(got.unread, "no process 900000 to read");
        assert_eq!(got.line[40], 900_040);
        assert_eq!(got.named, None);
    }

    #[test]
    fn a_reused_pid_that_loops_back_ends_the_walk() {
        let rows = [(900_100, 900_101, "a"), (900_101, 900_102, "b"), (900_102, 900_100, "c")];
        assert_eq!(ancestry(900_100, &made_up(&rows)).line, [900_100, 900_101, 900_102]);
    }

    /// A process whose parent has exited, as one a session ran through Git
    /// Bash or `sh -c` is: its environment names the session's claude.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn an_orphan_is_traced_to_the_claude_its_environment_names() {
        let mut cmd = if cfg!(windows) { std::process::Command::new("ping") } else { std::process::Command::new("sleep") };
        if cfg!(windows) {
            cmd.args(["-n", "4", "127.0.0.1"]);
        } else {
            cmd.arg("3");
        }
        let mut child = cmd.env("CLAUDE_PID", "4242").stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        // Its parent (this test) gone, as far as the table says.
        let got = ancestry(child.id(), &made_up(&[(child.id(), 900_200, "ping")]));
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(got.named, Some(4242));
        // The name refuses; it is not an identity.
        assert_eq!(got.line, [child.id()]);
        assert!(!got.unread);
    }

    #[cfg(windows)]
    #[test]
    fn this_process_connections_are_listed_by_session() {
        // A real outbound connection is not available in tests; a listener
        // on a LAN-looking address is not either. What is checked: the
        // loopback connection is in the table (peer.rs) and filtered out.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let _c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let _s = listener.accept().unwrap();
        let rows = socket_rows(&HashSet::from([std::process::id()]));
        assert!(rows.iter().any(|(pid, _, p)| *pid == std::process::id() && *p == port), "{rows:?}");
        let got = connections(&[("me".into(), std::process::id())]);
        assert!(got.get("me").is_none_or(|v| v.iter().all(|c| is_external(c.ip))), "loopback is not the network");
    }
}

