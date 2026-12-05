//! `imperatorium install | uninstall | status`: setting a machine up from the
//! binary alone (phase 6) - what `setup_machine.py` and `hooks/install.py`
//! do, with no checkout and no Python.
//!
//! * **Settings.** `~/.claude/settings.json` gets the hooks, the mod and
//!   (without the mod) the statusline, exactly as `hooks/install.py
//!   --native` writes them: `apply_hooks`, `apply_statusline` and
//!   `apply_mod` are ports, checked against it byte for byte.
//! * **Config.** `config.json` and `policy.json` in the config home, from
//!   the examples embedded at build time, written only when absent.
//! * **The mod.** Its files, embedded too, written to the state folder.
//! * **Service.** Scheduled tasks on Windows (shaped as `service/tasks.ps1`
//!   shapes them), systemd user units on Linux, launchd agents on macOS.
//!
//! Every step says what it does; `--dry-run` says it and does nothing.
//! `--task-prefix`, `--port`, `--state` and `--settings` exist so a test can
//! install a second, separate copy without touching the real one.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::pyish::{json_dumps_indent, truthy};
use crate::service::Service;

const MARK: &str = "imperatorium";
const LEGACY_MARKS: &[&str] = &["ccontrol"];
const PLUGIN_DIRS: &str = "CLAUDE_CODE_PLUGIN_DIRS";
const MIN_CLAUDE: (u32, u32, u32) = if cfg!(windows) { (2, 1, 234) } else { (2, 1, 224) };
const MIN_CLAUDE_MOD: (u32, u32, u32) = (2, 1, 287);

const CONFIG_EXAMPLE: &str = include_str!("../../../config.example.json");
const POLICY_EXAMPLE: &str = include_str!("../../../policy.example.json");
const MOD_FILES: &[(&str, &str)] = &[
    (".claude-plugin/plugin.json", include_str!("../../../mod/imperatorium/.claude-plugin/plugin.json")),
    ("hooks/hooks.json", include_str!("../../../mod/imperatorium/hooks/hooks.json")),
    ("hooks/register.ts", include_str!("../../../mod/imperatorium/hooks/register.ts")),
    ("tsconfig.json", include_str!("../../../mod/imperatorium/tsconfig.json")),
    // Helpers (2026-12-04): the skill that teaches a session to use them.
    ("skills/helpers/SKILL.md", include_str!("../../../mod/imperatorium/skills/helpers/SKILL.md")),
];

/// The mod's `.mcp.json`: `imperatorium mcp` in every session that loads the
/// mod, so the fleet tools and Helpers are there without `claude mcp add`.
/// Written at install time, since it names the installed binary.
pub fn mod_mcp_json(native: &str) -> String {
    let v = json!({"mcpServers": {"imperatorium": {"command": native, "args": ["mcp"]}}});
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}

/// The reporting hooks and the permission hook: (event, matcher, subcommand, async).
const EVENTS: &[(&str, Option<&str>, &str, bool)] = &[
    ("SessionStart", Some("startup|resume|clear"), "hook", true),
    ("SessionEnd", None, "hook", true),
    (
        "Notification",
        Some("permission_prompt|idle_prompt|agent_needs_input|elicitation_dialog|elicitation_url_dialog"),
        "hook",
        true,
    ),
    ("Stop", None, "hook", true),
    ("StopFailure", None, "hook", true),
    ("PermissionRequest", None, "permission", false),
];
const TOOL_EVENTS: &[(&str, Option<&str>, &str, bool)] = &[
    ("PreToolUse", None, "hook", true),
    ("PostToolUse", None, "hook", true),
    ("PostToolUseFailure", None, "hook", true),
];

// -- settings.json ----------------------------------------------------------

/// install.permission_timeout: outlast a parked decision, with slack.
pub fn permission_timeout(home: &Path) -> i64 {
    let park = std::fs::read_to_string(home.join("policy.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|p| p.get("park").cloned())
        .unwrap_or(json!({}));
    if !truthy(park.get("enabled")) {
        return 8;
    }
    // An unset wait is no limit (the hook holds the request until answered).
    let n = |k: &str| match park.get(k) {
        None | Some(Value::Null) => crate::pending::FOREVER,
        Some(v) => v.as_f64().unwrap_or(0.0),
    };
    let wait = n("wait_seconds");
    let bg = match park.get("background_wait_seconds") {
        None | Some(Value::Null) => wait,
        Some(v) => v.as_f64().unwrap_or(0.0),
    };
    wait.max(bg) as i64 + 20
}

/// The hook timeout of a remote host's park-only permission hook.
pub fn remote_permission_timeout() -> i64 {
    crate::pending::FOREVER as i64 + 20
}

fn entry(matcher: Option<&str>, sub: &str, is_async: bool, native: &str, home: &Path) -> Value {
    let args: Vec<Value> = if sub == "permission" {
        vec![json!("permission"), json!("--home"), json!(home.to_string_lossy())]
    } else {
        vec![json!(sub)]
    };
    let mut hook = Map::new();
    hook.insert("type".into(), json!("command"));
    hook.insert("command".into(), json!(native));
    hook.insert("args".into(), Value::Array(args));
    hook.insert("timeout".into(), json!(if is_async { 5 } else { permission_timeout(home) }));
    if is_async {
        hook.insert("async".into(), json!(true));
    }
    let mut block = Map::new();
    block.insert("hooks".into(), json!([Value::Object(hook)]));
    if let Some(m) = matcher {
        block.insert("matcher".into(), json!(m));
    }
    Value::Object(block)
}

/// install.is_ours: running this binary's `hook` or `permission`, stamped
/// by an older install (its "imperatorium" or "ccontrol" status label), or
/// running one of the Python hook scripts. The hooks carry no status label
/// since 2026-11-24 (the user's call: it showed in the terminal while the
/// hook ran and said nothing the window does not).
fn is_ours(block: &Value) -> bool {
    block
        .get("hooks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|h| {
            let mark = h.get("statusMessage").and_then(Value::as_str);
            if mark.is_some_and(|m| m == MARK || LEGACY_MARKS.contains(&m)) {
                return true;
            }
            if runs_our_binary(h) {
                return true;
            }
            let script = |a: &str| {
                let a = a.to_lowercase();
                a.contains("cc_hook.py") || a.contains("cc_permission.py")
            };
            // In its args, or written into the command line itself.
            h.get("command").and_then(Value::as_str).is_some_and(script)
                || h.get("args").and_then(Value::as_array).into_iter().flatten().any(|a| script(a.as_str().unwrap_or("")))
        })
}

/// `imperatorium hook` or `imperatorium permission ...`: the binary by its
/// file name, wherever it is installed.
fn runs_our_binary(h: &Value) -> bool {
    let command = h.get("command").and_then(Value::as_str).unwrap_or("").trim_matches('"');
    let name = command.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
    let first = h.get("args").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_str);
    (name == MARK || name == format!("{MARK}.exe")) && matches!(first, Some("hook" | "permission"))
}

/// One of ours that still runs a Python hook script (the Python install's).
fn is_python_era(block: &Value) -> bool {
    is_ours(block)
        && block.get("hooks").and_then(Value::as_array).into_iter().flatten().any(|h| {
            let all = format!("{} {}", h.get("command").map(crate::pyish::py_str).unwrap_or_default(),
                h.get("args").map(|a| a.to_string()).unwrap_or_default()).to_lowercase();
            all.contains("cc_hook.py") || all.contains("cc_permission.py")
        })
}

/// install.apply: the hooks block. Returns the changes, as Python words them.
pub fn apply_hooks(settings: &mut Map<String, Value>, uninstall: bool, tool_hooks: bool, native: &str, home: &Path) -> Vec<String> {
    let mut changes = Vec::new();
    let hooks = settings
        .entry("hooks")
        .or_insert_with(|| json!({}));
    let Some(hooks) = hooks.as_object_mut() else {
        return vec!["SKIP hooks: existing value is not an object".into()];
    };
    // The tool events always: without tool hooks, ours there are taken out
    // and nothing put back. An older install's (the Python one's ran
    // `python3`/its venv's python) were left firing on every tool call once
    // the binary was installed without them (2026-11-21).
    for (event, matcher, sub, is_async) in EVENTS.iter().chain(TOOL_EVENTS.iter()) {
        let only_clean = !uninstall && !tool_hooks && TOOL_EVENTS.iter().any(|t| t.0 == *event);
        let blocks = hooks.get(*event).cloned().unwrap_or(json!([]));
        let Some(blocks) = blocks.as_array() else {
            changes.push(format!("SKIP {event}: existing value is not a list"));
            continue;
        };
        let mut kept: Vec<Value> = blocks.iter().filter(|b| !is_ours(b)).cloned().collect();
        let removed = blocks.len() - kept.len();
        if only_clean && removed == 0 {
            continue;
        }
        if uninstall || only_clean {
            if removed > 0 {
                changes.push(format!("remove {event} ({removed} entry)"));
            }
            if kept.is_empty() {
                hooks.shift_remove(*event);
            } else {
                hooks.insert(event.to_string(), Value::Array(kept));
            }
            continue;
        }
        kept.push(entry(*matcher, sub, *is_async, native, home));
        hooks.insert(event.to_string(), Value::Array(kept));
        changes.push(if removed > 0 { format!("replace {event}") } else { format!("add {event}") });
    }
    if hooks.is_empty() {
        settings.shift_remove("hooks");
    }
    changes
}

fn is_our_statusline(v: Option<&Value>) -> bool {
    let Some(Value::Object(o)) = v else { return false };
    let cmd = o.get("command").map(crate::pyish::py_str).unwrap_or_default();
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r#"(?i)imperatorium(\.exe)?"?\s+statusline\b"#).unwrap());
    cmd.contains("cc_statusline.py") || re.is_match(&cmd)
}

/// install.apply_statusline.
pub fn apply_statusline(settings: &mut Map<String, Value>, uninstall: bool, native: &str) -> Vec<String> {
    let cur = settings.get("statusLine").cloned();
    let ours = is_our_statusline(cur.as_ref());
    if uninstall {
        if ours {
            settings.shift_remove("statusLine");
            return vec!["remove statusLine".into()];
        }
        return vec![];
    }
    if truthy(cur.as_ref()) && !ours {
        let shown = match &cur {
            Some(Value::Object(o)) => o.get("command").map(crate::pyish::py_str).unwrap_or_else(|| "None".into()),
            Some(v) => crate::pyish::py_str(v),
            None => String::new(),
        };
        return vec![format!(
            "SKIP statusLine: one is already configured and it is not ours ({})",
            crate::pyish::take(&shown, 80)
        )];
    }
    settings.insert(
        "statusLine".into(),
        json!({"type": "command", "command": format!("\"{native}\" statusline"), "padding": 0}),
    );
    vec![if truthy(cur.as_ref()) { "replace statusLine".into() } else { "add statusLine".into() }]
}

fn same_dir(a: &str, b: &str) -> bool {
    let norm = |p: &str| {
        let p = if let Some(rest) = p.strip_prefix('~') {
            format!("{}{rest}", home_dir().display())
        } else {
            p.to_string()
        };
        crate::paths::normpath(&p).to_lowercase()
    };
    if cfg!(windows) { norm(a) == norm(b) } else { crate::paths::normpath(a) == crate::paths::normpath(b) }
}

/// A folder holding the Imperatorium mod (its plugin.json says so), wherever
/// it is: a checkout's mod/imperatorium or the one an install wrote.
fn is_imperatorium_mod(dir: &str) -> bool {
    std::fs::read_to_string(Path::new(dir).join(".claude-plugin").join("plugin.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .is_some_and(|p| p.get("name").and_then(Value::as_str) == Some("imperatorium"))
}

/// install.apply_mod: our folder in CLAUDE_CODE_PLUGIN_DIRS, keeping the
/// folders anything else put there. Unlike Python it also drops another
/// copy of the Imperatorium mod (a checkout's), so a session never loads two.
pub fn apply_mod(settings: &mut Map<String, Value>, uninstall: bool, mod_dir: &str) -> Vec<String> {
    let sep = if cfg!(windows) { ';' } else { ':' };
    if settings.get("env").is_some_and(|e| !e.is_object() && !e.is_null()) {
        return vec!["SKIP mod: settings `env` is not an object".into()];
    }
    let mut env = settings.get("env").and_then(Value::as_object).cloned().unwrap_or_default();
    let listed = env.get(PLUGIN_DIRS).map(crate::pyish::py_str).unwrap_or_default();
    let dirs: Vec<String> = listed.split(sep).filter(|d| !d.trim().is_empty()).map(str::to_string).collect();
    let ours = |d: &String| same_dir(d, mod_dir) || (!uninstall && is_imperatorium_mod(d));
    let mine: Vec<&String> = dirs.iter().filter(|d| same_dir(d, mod_dir)).collect();
    let others: Vec<String> = dirs.iter().filter(|d| !ours(d)).cloned().collect();
    if uninstall {
        if mine.is_empty() {
            return vec![];
        }
        if others.is_empty() {
            env.shift_remove(PLUGIN_DIRS);
        } else {
            env.insert(PLUGIN_DIRS.into(), json!(others.join(&sep.to_string())));
        }
        if env.is_empty() {
            settings.shift_remove("env");
        } else {
            settings.insert("env".into(), Value::Object(env));
        }
        return vec![format!("remove the mod from env.{PLUGIN_DIRS}")];
    }
    if !mine.is_empty() && others.len() + 1 == dirs.len() {
        return vec![];
    }
    let mut out = others;
    out.push(mod_dir.to_string());
    env.insert(PLUGIN_DIRS.into(), json!(out.join(&sep.to_string())));
    settings.insert("env".into(), Value::Object(env));
    vec![format!("add the mod to env.{PLUGIN_DIRS}: {mod_dir}")]
}

pub fn home_dir() -> PathBuf {
    crate::paths::user_home()
}

/// install.settings_path: CLAUDE_CONFIG_DIR, else ~/.claude.
pub fn settings_path() -> PathBuf {
    crate::paths::claude_home().join("settings.json")
}

fn load_settings(path: &Path) -> Result<Map<String, Value>, String> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
        Ok(t) => match serde_json::from_str::<Value>(&t) {
            Ok(Value::Object(o)) => Ok(o),
            // Not read as empty: that would write `{}` over whatever it is.
            Ok(_) => Err(format!(
                "{} holds JSON that is not an object. Fix it by hand before installing.",
                path.display()
            )),
            Err(e) => Err(format!(
                "{} is not valid JSON ({e}). Fix it by hand before installing.",
                path.display()
            )),
        },
    }
}

/// Backed up beside itself, then replaced whole, as install.py writes it.
fn write_settings(path: &Path, settings: &Map<String, Value>, say: &mut dyn FnMut(String)) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    if path.exists() {
        let backup = format!("{}.imperatorium-{}.bak", path.display(), stamp());
        std::fs::copy(path, &backup).map_err(|e| e.to_string())?;
        say(format!("backup   : {backup}"));
        prune_backups(path, KEEP_BACKUPS);
    }
    let body = json_dumps_indent(&Value::Object(settings.clone()), 2) + "\n";
    crate::paths::write_atomic(path, body.as_bytes()).map_err(|e| e.to_string())
}

/// How many `settings.json.imperatorium-*.bak` are kept: one is made on
/// every install, and they were never removed.
const KEEP_BACKUPS: usize = 5;

/// Removes all but the `keep` newest backups of `path` (their names sort by
/// time: `<name>.imperatorium-YYYYMMDD-HHMMSS.bak`).
fn prune_backups(path: &Path, keep: usize) {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
        return;
    };
    let prefix = format!("{name}.imperatorium-");
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut found: Vec<String> = rd
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with(&prefix) && n.ends_with(".bak"))
        .collect();
    found.sort();
    let extra = found.len().saturating_sub(keep);
    for old in &found[..extra] {
        let _ = std::fs::remove_file(dir.join(old));
    }
}

/// time.strftime("%Y%m%d-%H%M%S"), local time.
pub(crate) fn stamp() -> String {
    let s = crate::paths::local_stamp(); // "YYYY-MM-DD HH:MM:SS"
    s.replace(['-', ':'], "").replacen(' ', "-", 1)
}

// -- config -----------------------------------------------------------------

/// setup_machine.build_config.
pub fn build_config(roots: &[String], voice: bool, ntfy: Option<&str>) -> Value {
    let mut cfg: Value = serde_json::from_str(CONFIG_EXAMPLE).unwrap_or(json!({}));
    cfg["roots"] = json!(roots);
    if !cfg.get("voice").is_some_and(Value::is_object) {
        cfg["voice"] = json!({});
    }
    cfg["voice"]["enabled"] = json!(voice);
    if let Some(topic) = ntfy {
        if !cfg.get("notify").is_some_and(Value::is_object) {
            cfg["notify"] = json!({});
        }
        if !cfg["notify"].get("ntfy").is_some_and(Value::is_object) {
            cfg["notify"]["ntfy"] = json!({});
        }
        cfg["notify"]["ntfy"]["topic"] = json!(topic);
        cfg["notify"]["ntfy"]["enabled"] = json!(true);
    }
    cfg
}

/// setup_machine.build_policy.
pub fn build_policy(auto_approve: bool) -> Value {
    let mut pol: Value = serde_json::from_str(POLICY_EXAMPLE).unwrap_or(json!({}));
    pol["enabled"] = json!(auto_approve);
    pol
}

/// setup_machine.ntfy_topic: on ntfy.sh the topic name is the only secret.
fn ntfy_topic() -> String {
    format!("imperatorium-{}", crate::server::token_urlsafe(12))
}

/// setup_machine.default_roots: where repositories usually live.
fn default_roots() -> Vec<String> {
    let home = home_dir();
    let places: &[&[&str]] = &[
        &["src"], &["code"], &["projects"], &["repos"], &["dev"], &["github_src"],
        &["Desktop", "github_src"], &["source", "repos"],
    ];
    for parts in places {
        let p = parts.iter().fold(home.clone(), |p, part| p.join(part));
        if p.is_dir() {
            return vec![p.to_string_lossy().into_owned()];
        }
    }
    vec![home.to_string_lossy().into_owned()]
}

// -- versions ---------------------------------------------------------------

fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let re = regex::Regex::new(r"(\d+)\.(\d+)\.(\d+)").ok()?;
    let c = re.captures(text)?;
    Some((c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?))
}

/// `claude`: on PATH, else where Claude Code's own installer puts it
/// (~/.local/bin), which a non-interactive shell's PATH often lacks.
pub fn claude_path() -> Option<PathBuf> {
    let name = if cfg!(windows) { "claude.exe" } else { "claude" };
    crate::launch::which("claude").map(PathBuf::from).or_else(|| {
        let p = home_dir().join(".local").join("bin").join(name);
        p.is_file().then_some(p)
    })
}

/// The PATH a service gets: this one, plus claude's folder when it is not
/// on it (a user service starts with a bare PATH, and the dispatcher calls
/// `claude`, `git` and `gh`).
pub(crate) fn service_path() -> String {
    let sep = if cfg!(windows) { ';' } else { ':' };
    let mut path = std::env::var("PATH").unwrap_or_default();
    if crate::launch::which("claude").is_none() {
        if let Some(dir) = claude_path().and_then(|p| p.parent().map(Path::to_path_buf)) {
            path = format!("{}{sep}{path}", dir.display());
        }
    }
    path
}

fn claude_version() -> Option<(u32, u32, u32)> {
    let mut c = std::process::Command::new(claude_path()?);
    c.arg("--version");
    crate::proc::no_window(&mut c);
    let out = c.output().ok()?;
    parse_version(&String::from_utf8_lossy(&out.stdout))
}

fn v(t: (u32, u32, u32)) -> String {
    format!("{}.{}.{}", t.0, t.1, t.2)
}

// -- where things go --------------------------------------------------------

/// Where the binary is installed: %LOCALAPPDATA%\Programs\imperatorium on
/// Windows, ~/.local/bin elsewhere.
pub fn install_dir() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(crate::paths::env_nonempty("LOCALAPPDATA").unwrap_or_default())
            .join("Programs")
            .join("imperatorium")
    } else {
        home_dir().join(".local").join("bin")
    }
}

pub fn exe_name() -> &'static str {
    if cfg!(windows) { "imperatorium.exe" } else { "imperatorium" }
}

// -- the commands -----------------------------------------------------------

struct Opts {
    yes: bool,
    dry: bool,
    home: PathBuf,
    settings: PathBuf,
    prefix: String,
    port: Option<String>,
    state: Option<String>,
    no_service: bool,
    no_copy: bool,
    roots: Vec<String>,
    flags: Map<String, Value>,
}

fn opts(args: &[String], home: Option<&str>) -> Opts {
    let mut o = Opts {
        yes: false,
        dry: false,
        home: crate::paths::config_home(home),
        settings: settings_path(),
        prefix: "Imperatorium".into(),
        port: None,
        state: None,
        no_service: false,
        no_copy: false,
        roots: vec![],
        flags: Map::new(),
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--yes" | "-y" => o.yes = true,
            "--dry-run" => o.dry = true,
            "--home" => {
                it.next();
            }
            "--settings" => o.settings = it.next().map(PathBuf::from).unwrap_or(o.settings),
            "--task-prefix" => o.prefix = it.next().cloned().unwrap_or(o.prefix),
            "--port" => o.port = it.next().cloned(),
            "--state" => o.state = it.next().cloned(),
            "--no-service" => o.no_service = true,
            "--no-copy" => o.no_copy = true,
            "--root" => o.roots.extend(it.next().cloned()),
            flag if flag.starts_with("--no-") => {
                o.flags.insert(flag[5..].to_string(), json!(false));
            }
            flag if flag.starts_with("--") => {
                o.flags.insert(flag[2..].to_string(), json!(true));
            }
            _ => {}
        }
    }
    o
}

/// A yes/no choice: a flag decides it; else asked at a terminal; else (no
/// terminal, or --yes) the default.
fn choose(o: &Opts, key: &str, question: &str, default: bool) -> bool {
    if let Some(v) = o.flags.get(key) {
        return v.as_bool().unwrap_or(default);
    }
    if o.yes || !std::io::stdin().is_terminal() {
        return default;
    }
    print!("   {question} [{}] ", if default { "Y/n" } else { "y/N" });
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    match line.trim().to_lowercase().as_str() {
        "" => default,
        a => a.starts_with('y'),
    }
}

fn wait_for_dispatcher(port: &str, seconds: u64) -> Option<Value> {
    let url = format!("http://127.0.0.1:{port}/api/health");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
    loop {
        if let Ok(r) = ureq::get(&url).timeout(std::time::Duration::from_secs(2)).call() {
            if let Some(v) = r.into_string().ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
                return Some(v);
            }
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

/// The value after `--home` in a command line, quoted or not.
pub(crate) fn home_arg(cmdline: &str) -> Option<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut any) = (false, false);
    for ch in cmdline.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    words.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(cur);
    }
    let i = words.iter().position(|w| w == "--home")?;
    words.get(i + 1).filter(|w| !w.is_empty()).cloned()
}

fn service_for(o: &Opts, exe: PathBuf) -> Service {
    let mut serve_args = Vec::new();
    if let Some(p) = &o.port {
        serve_args.extend(["--port".to_string(), p.clone()]);
    }
    if let Some(s) = &o.state {
        serve_args.extend(["--state".to_string(), s.clone()]);
    }
    Service::new(o.prefix.clone(), exe, o.home.clone(), serve_args)
}

/// A step that failed and has said why; `install_main` ends with 1.
struct Failed;

type Say<'a> = &'a mut dyn FnMut(String);

/// The answers of step 2.
struct Choices {
    roots: Vec<String>,
    voice: bool,
    deck: bool,
    auto: bool,
    use_mod: bool,
    statusline: bool,
    tool_hooks: bool,
    push: bool,
    hotkey: bool,
    service: bool,
}

fn heading(s: &str) {
    println!("\n== {s}");
}

/// Step 1: Claude Code is there and new enough; git and gh are noted.
fn check_prerequisites(say: Say) -> Result<Option<(u32, u32, u32)>, Failed> {
    let ver = claude_version();
    match ver {
        Some(v_) if v_ >= MIN_CLAUDE => say(format!("   ok       Claude Code {}", v(v_))),
        Some(v_) => {
            say(format!("   MISSING  Claude Code {}+ (this machine has {})", v(MIN_CLAUDE), v(v_)));
            return Err(Failed);
        }
        None => {
            say("   MISSING  Claude Code (`claude` is not on PATH) - https://claude.com/claude-code".into());
            return Err(Failed);
        }
    }
    for (tool, why) in [("git", "worktree actions and PR badges"), ("gh", "PR badges and 'open PR'")] {
        let found = crate::launch::which(tool);
        say(format!("   {:<8} {tool:<12} {}", if found.is_some() { "ok" } else { "--" },
                    found.unwrap_or_else(|| format!("optional - {why}"))));
    }
    Ok(ver)
}

/// Step 2: what to set up (flags, then questions, then defaults).
fn make_choices(o: &Opts, ver: Option<(u32, u32, u32)>, say: Say) -> Choices {
    let roots = if o.roots.is_empty() { default_roots() } else { o.roots.clone() };
    say(format!("   projects under: {}", roots.join(", ")));
    let mod_ok = ver.is_some_and(|x| x >= MIN_CLAUDE_MOD);
    let voice = choose(o, "voice", "Local dictation (F9)? Fetches a ~1.6 GB model; a GPU helps", false);
    let deck = choose(o, "streamdeck", "Elgato Stream Deck surface?", false);
    let auto = choose(o, "auto-approve", "Auto-approve cheap permission prompts (reads, git status, tests)?", false);
    let use_mod = mod_ok && choose(o, "mod", "The Imperatorium mod (prompts arrive as your own words; live status)?", true);
    let statusline = choose(o, "statusline", "Statusline (usage meter)?", !use_mod);
    let tool_hooks = choose(o, "tool-hooks", "Tool hooks (live, timed activity)?", true);
    let push = choose(o, "ntfy", "Phone push when a session has waited on you (ntfy.sh)?", false);
    let hotkey = cfg!(windows) && choose(o, "hotkey", "Global hotkey to bring the window up?", true);
    let service = !o.no_service && choose(o, "service", "Start Imperatorium at logon and keep it running?", true);
    Choices { roots, voice, deck, auto, use_mod, statusline, tool_hooks, push, hotkey, service }
}

/// Step 3: the binary the hooks and services will run (copied into place
/// unless it is there already or --no-copy).
fn install_binary(o: &Opts, say: Say) -> Result<PathBuf, Failed> {
    let here = std::env::current_exe().unwrap_or_default();
    let target = install_dir().join(exe_name());
    if o.no_copy || same_dir(&here.to_string_lossy(), &target.to_string_lossy()) {
        say(format!("   {}", here.display()));
        host_builds(o, &here, &here, say);
        return Ok(here);
    }
    say(format!("   copy {} -> {}", here.display(), target.display()));
    if !o.dry {
        if let Err(e) = place_binary(&here, &target) {
            say(format!("   could not: {e}"));
            return Err(Failed);
        }
        // The voice worker travels with it when it sits beside us.
        let vname = if cfg!(windows) { "imperatorium-voice.exe" } else { "imperatorium-voice" };
        let vsrc = here.with_file_name(vname);
        if vsrc.is_file() {
            let _ = place_binary(&vsrc, &target.with_file_name(vname));
        }
    }
    host_builds(o, &here, &target, say);
    Ok(target)
}

/// The Linux builds remote hosts run (remote::HOST_TRIPLES) go beside the
/// installed binary, in `targets/<triple>/`, where the dispatcher looks for
/// them (2026-11-30): a remote machine can then be added at any time. Each
/// is taken from wherever this binary finds it (the release folder's
/// `targets`, a checkout's cross builds); one it cannot find is named, with
/// how to get it.
fn host_builds(o: &Opts, here: &Path, installed: &Path, say: Say) {
    let dir = installed.parent().map(|d| d.join("targets")).unwrap_or_default();
    let mut missing = Vec::new();
    for t in crate::remote::HOST_TRIPLES {
        let to = dir.join(t).join("imperatorium");
        match crate::remote::local_build(t) {
            // This binary is that build itself (a static Linux one).
            Some(from) if from == here => {}
            Some(from) if from == to => say(format!("   remote hosts ({t}): {}", to.display())),
            Some(from) => {
                say(format!("   remote hosts ({t}): copy {} -> {}", from.display(), to.display()));
                if !o.dry {
                    if let Err(e) = place_binary(&from, &to) {
                        say(format!("   could not: {e}"));
                    }
                }
            }
            None => missing.push(t),
        }
    }
    if !missing.is_empty() {
        say(format!(
            "   no build for remote Linux hosts ({}) here: `imperatorium update` fetches them \
             (from a checkout, rust/build.ps1 or rust/build.sh builds them)",
            missing.join(", ")
        ));
    }
}

/// Step 4: config.json and policy.json, each only when absent.
fn write_config(o: &Opts, c: &Choices, say: Say) -> Result<(), Failed> {
    say(format!("   config home: {}", o.home.display()));
    let topic = c.push.then(ntfy_topic);
    for (name, body) in [
        ("config.json", build_config(&c.roots, c.voice, topic.as_deref())),
        ("policy.json", build_policy(c.auto)),
    ] {
        let path = o.home.join(name);
        if path.exists() {
            say(format!("   {name} exists - left as it is"));
            continue;
        }
        say(format!("   write {}", path.display()));
        if !o.dry {
            let _ = std::fs::create_dir_all(&o.home);
            if let Err(e) = std::fs::write(&path, json_dumps_indent(&body, 2) + "\n") {
                say(format!("   could not: {e}"));
                return Err(Failed);
            }
        }
    }
    if let Some(t) = &topic {
        say(format!("   phone push: subscribe to {t} in the ntfy app (treat the name like a password)"));
    }
    Ok(())
}

/// Step 5: the mod's files, then settings.json's hooks, statusline and mod.
fn install_claude_hooks(o: &Opts, c: &Choices, native: &str, say: Say) -> Result<(), Failed> {
    let mod_dir = crate::paths::state_dir().join("mod").join("imperatorium");
    if c.use_mod {
        say(format!("   the mod: {}", mod_dir.display()));
        if !o.dry {
            let mcp = mod_mcp_json(native);
            for (rel, body) in MOD_FILES.iter().copied().chain(std::iter::once((".mcp.json", mcp.as_str()))) {
                let p = mod_dir.join(rel);
                let _ = std::fs::create_dir_all(p.parent().unwrap());
                if let Err(e) = std::fs::write(&p, body) {
                    say(format!("   could not write {}: {e}", p.display()));
                    return Err(Failed);
                }
            }
        }
    }
    let mut settings = match load_settings(&o.settings) {
        Ok(s) => s,
        Err(e) => {
            say(format!("   {e}"));
            return Err(Failed);
        }
    };
    let mut changes = apply_hooks(&mut settings, false, c.tool_hooks, native, &o.home);
    if c.statusline {
        changes.extend(apply_statusline(&mut settings, false, native));
    }
    if c.use_mod {
        changes.extend(apply_mod(&mut settings, false, &mod_dir.to_string_lossy()));
    }
    say(format!("   settings: {}", o.settings.display()));
    for ch in &changes {
        say(format!("     {ch}"));
    }
    if !o.dry {
        if let Err(e) = write_settings(&o.settings, &settings, say) {
            say(format!("   could not write settings: {e}"));
            return Err(Failed);
        }
    }
    Ok(())
}

/// Step 6: register and start the service, or say how to start by hand.
fn install_service(o: &Opts, c: &Choices, exe: &Path, say: Say) -> Result<(), Failed> {
    if c.service {
        let svc = service_for(o, exe.to_path_buf());
        if let Err(e) = svc.install(c.deck, c.hotkey, o.dry, say) {
            say(format!("   {e}"));
            return Err(Failed);
        }
    } else {
        say(format!(
            "   skipped - start it with:  \"{}\" serve --live --home \"{}\"",
            exe.display(),
            o.home.display()
        ));
    }
    Ok(())
}

/// Step 7: wait for the dispatcher and say what is left to do.
fn final_check(o: &Opts, c: &Choices, say: Say) {
    let port = o.port.clone().unwrap_or_else(|| "8792".into());
    if o.dry {
        say("   dry run: nothing was changed".into());
        return;
    }
    match wait_for_dispatcher(&port, if c.service { 30 } else { 2 }) {
        Some(h) => {
            say(format!("   dispatcher is up (pid {})", h.get("pid").cloned().unwrap_or(Value::Null)));
            say(format!("\nDone. Open the window: http://127.0.0.1:{port}/"));
        }
        None => say(format!("   dispatcher is not answering yet on 127.0.0.1:{port}")),
    }
    if c.voice {
        say("Dictation: `imperatorium voice fetch` downloads the worker and the model (~1.6 GB), SHA-256 checked.".into());
    }
    say("Restart running Claude Code sessions so they pick up the hooks.".into());
}

/// `imperatorium install`.
pub fn install_main(args: &[String], home: Option<&str>) -> i32 {
    let o = opts(args, home);
    match install_steps(&o) {
        Ok(()) => 0,
        Err(Failed) => 1,
    }
}

fn install_steps(o: &Opts) -> Result<(), Failed> {
    let mut say = |s: String| println!("{s}");
    println!("Imperatorium {} setup{}", crate::update::version(), if o.dry { " (dry run: nothing is changed)" } else { "" });

    heading("1/7 Prerequisites");
    let ver = check_prerequisites(&mut say)?;
    heading("2/7 Choices");
    let choices = make_choices(o, ver, &mut say);
    heading("3/7 The binary");
    let exe = install_binary(o, &mut say)?;
    let native = exe.to_string_lossy().into_owned();
    heading("4/7 Settings");
    write_config(o, &choices, &mut say)?;
    heading("5/7 Claude Code hooks");
    install_claude_hooks(o, &choices, &native, &mut say)?;
    heading("6/7 Keep it running");
    install_service(o, &choices, &exe, &mut say)?;
    heading("7/7 Check");
    final_check(o, &choices, &mut say);
    Ok(())
}

/// Copy beside, then rename into place: a running copy (a hook holds it)
/// is renamed out of the way first, which Windows allows.
pub fn place_binary(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(dir) = dst.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = dst.with_extension("new");
    std::fs::copy(src, &tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    if dst.exists() {
        let old = dst.with_extension(format!("old-{}", stamp()));
        std::fs::rename(dst, &old).map_err(|e| format!("{}: {e}", dst.display()))?;
    }
    std::fs::rename(&tmp, dst).map_err(|e| format!("{}: {e}", dst.display()))
}

/// `imperatorium uninstall`: hooks, mod, statusline and service; config,
/// policy and state are left.
pub fn uninstall_main(args: &[String], home: Option<&str>) -> i32 {
    let o = opts(args, home);
    // As setup_machine.py did: ask first (and with no terminal, only on --yes).
    if !o.dry && !crate::cli::confirmed("Remove Imperatorium's hooks, mod and service from this machine", o.yes) {
        return 1;
    }
    let mut say = |s: String| println!("{s}");
    println!("== Claude Code hooks");
    let mut settings = match load_settings(&o.settings) {
        Ok(s) => s,
        Err(e) => {
            println!("   {e}");
            return 1;
        }
    };
    let exe = std::env::current_exe().unwrap_or_default();
    let mod_dir = crate::paths::state_dir().join("mod").join("imperatorium");
    let mut changes = apply_hooks(&mut settings, true, true, "", &o.home);
    changes.extend(apply_statusline(&mut settings, true, ""));
    changes.extend(apply_mod(&mut settings, true, &mod_dir.to_string_lossy()));
    for c in changes.iter().chain(changes.is_empty().then(|| "(nothing to do)".to_string()).iter()) {
        say(format!("   {c}"));
    }
    if !o.dry && !changes.is_empty() {
        if let Err(e) = write_settings(&o.settings, &settings, &mut say) {
            say(format!("   could not write settings: {e}"));
            return 1;
        }
    }
    println!("== Service");
    let bin_dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    service_for(&o, exe).uninstall(o.dry, &mut say);
    if o.flags.get("purge") == Some(&json!(true)) {
        println!("== Config and state (--purge)");
        let failed = purge(&o.home, &crate::paths::state_dir(), o.dry, &mut say);
        println!(
            "\nRemoved{}. The binary itself stays in {}: delete that folder to finish.",
            if failed { ", except as above" } else { "" },
            bin_dir.display()
        );
        return i32::from(failed);
    }
    println!(
        "\nRemoved. config.json and policy.json ({}) and your state ({}) were left in place \
         (`imperatorium uninstall --purge` removes them too).",
        o.home.display(),
        crate::paths::state_dir().display()
    );
    0
}

/// `uninstall --purge`: config.json, policy.json (and their backups) from
/// the config folder, which goes too once nothing else is in it - it may be
/// a folder the person chose, so nothing else in it is touched - and the
/// whole state folder, which is only ever ours. True when something could
/// not be removed.
fn purge(home: &Path, state: &Path, dry: bool, say: &mut dyn FnMut(String)) -> bool {
    let mut failed = false;
    fn gone(p: &Path, r: std::io::Result<()>, say: &mut dyn FnMut(String)) -> bool {
        match r {
            Ok(()) => {
                say(format!("   removed {}", p.display()));
                false
            }
            Err(e) => {
                say(format!("   could not remove {}: {e}", p.display()));
                true
            }
        }
    }
    let names = ["config.json", "config.json.bak", "policy.json", "policy.json.bak"];
    for n in names {
        let p = home.join(n);
        if p.is_file() {
            if dry {
                say(format!("   would remove {}", p.display()));
            } else {
                failed |= gone(&p, std::fs::remove_file(&p), say);
            }
        }
    }
    if !dry && home.is_dir() && std::fs::read_dir(home).map(|mut d| d.next().is_none()).unwrap_or(false) {
        failed |= gone(home, std::fs::remove_dir(home), say);
    }
    // The state folder is <platform folder>/imperatorium; refuse anything
    // else (or anything that looks like a checkout) rather than delete it.
    let ours = state.file_name().is_some_and(|n| n.eq_ignore_ascii_case("imperatorium")) && !state.join(".git").exists();
    if !state.is_dir() {
        return failed;
    }
    if !ours {
        say(format!("   {} does not look like Imperatorium's state folder - left alone", state.display()));
        return true;
    }
    if dry {
        say(format!("   would remove {} and everything in it", state.display()));
    } else {
        failed |= gone(state, std::fs::remove_dir_all(state), say);
    }
    failed
}

/// The hooks a remote host or container gets: the reporting ones only. Its
/// permission prompts stay there, answered by the policy on this machine.
pub fn apply_remote_hooks(settings: &mut Map<String, Value>, uninstall: bool, native: &str) -> Vec<String> {
    let changes = apply_hooks(settings, uninstall, false, native, Path::new("."));
    if !uninstall {
        park_only_permission_hook(settings);
    }
    changes
}

/// Take our PermissionRequest entry out again (other people's stay): a
/// container's hooks come back through a one-way relay, which cannot carry
/// an answer back.
pub fn drop_permission_hook(s: &mut Map<String, Value>, changes: &mut Vec<String>) {
    if let Some(hooks) = s.get_mut("hooks").and_then(Value::as_object_mut) {
        let kept: Vec<Value> = hooks
            .get("PermissionRequest")
            .and_then(Value::as_array)
            .map(|b| b.iter().filter(|x| !is_ours(x)).cloned().collect())
            .unwrap_or_default();
        if kept.is_empty() {
            hooks.shift_remove("PermissionRequest");
        } else {
            hooks.insert("PermissionRequest".into(), Value::Array(kept));
        }
        changes.retain(|c| !c.ends_with(" PermissionRequest"));
    }
}

/// A remote host's permission hook only offers the request to the window
/// on this machine (through the tunnel): no policy file there, so
/// `permission --park-only`, held until answered.
fn park_only_permission_hook(s: &mut Map<String, Value>) {
    let Some(blocks) = s
        .get_mut("hooks")
        .and_then(Value::as_object_mut)
        .and_then(|h| h.get_mut("PermissionRequest"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for block in blocks.iter_mut().filter(|b| is_ours(b)) {
        for hook in block.get_mut("hooks").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(h) = hook.as_object_mut() {
                h.insert("args".into(), json!(["permission", "--park-only"]));
                h.insert("timeout".into(), json!(remote_permission_timeout()));
            }
        }
    }
}

/// `imperatorium install-hooks --settings F --native BIN [--home H]
/// [--tool-hooks] [--statusline] [--mod DIR] [--uninstall]`: only the
/// settings.json edit, with `hooks/install.py`'s flags, so conformance can
/// compare the two files byte for byte. No backup is made.
pub fn install_hooks_main(args: &[String]) -> i32 {
    let mut settings_file = settings_path();
    let (mut native, mut home) = (String::new(), PathBuf::from("."));
    let (mut tool, mut line, mut uninstall, mut mod_dir) = (false, false, false, None);
    let mut reporting_only = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--settings" => settings_file = it.next().map(PathBuf::from).unwrap_or(settings_file),
            "--native" => native = it.next().cloned().unwrap_or_default(),
            "--home" => home = it.next().map(PathBuf::from).unwrap_or(home),
            "--tool-hooks" => tool = true,
            "--statusline" => line = true,
            "--uninstall" => uninstall = true,
            // A remote host or container: its permission prompts stay there.
            "--reporting-only" => reporting_only = true,
            "--mod" => mod_dir = it.next().cloned(),
            _ => {}
        }
    }
    let mut s = match load_settings(&settings_file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let mut changes = apply_hooks(&mut s, uninstall, tool, &native, &home);
    if reporting_only && !uninstall {
        drop_permission_hook(&mut s, &mut changes);
    }
    if line || uninstall {
        changes.extend(apply_statusline(&mut s, uninstall, &native));
    }
    if let Some(m) = mod_dir {
        changes.extend(apply_mod(&mut s, uninstall, &m));
    }
    for c in &changes {
        println!("  {c}");
    }
    let body = json_dumps_indent(&Value::Object(s), 2) + "\n";
    // Replaced whole, never left half-written (this runs on remote hosts
    // and in containers, where nobody would notice a broken settings.json),
    // and not at all when nothing changed.
    if std::fs::read_to_string(&settings_file).is_ok_and(|was| was == body) {
        return 0;
    }
    if let Some(dir) = settings_file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match crate::paths::write_atomic(&settings_file, body.as_bytes()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// `imperatorium status`.
pub fn status_main(args: &[String], home: Option<&str>) -> i32 {
    let mut o = opts(args, home);
    println!("imperatorium {}  {}", crate::update::version(), std::env::current_exe().unwrap_or_default().display());
    // Without --home (or IMPERATORIUM_HOME), the home that matters is the
    // one the installed dispatcher was given, not the platform default.
    let chosen = home.is_some_and(|h| !h.is_empty()) || crate::paths::env_nonempty("IMPERATORIUM_HOME").is_some();
    let installed = if chosen {
        None
    } else {
        service_for(&o, std::env::current_exe().unwrap_or_default()).installed_home()
    };
    match installed {
        Some(h) => {
            o.home = h;
            println!("config home   {}  (the installed dispatcher's)", o.home.display());
        }
        None => println!("config home   {}", o.home.display()),
    }
    println!("state         {}", crate::paths::state_dir().display());
    let settings = load_settings(&o.settings).unwrap_or_default();
    let hooks = settings.get("hooks").and_then(Value::as_object).map(|h| {
        h.values().flat_map(|b| b.as_array().cloned().unwrap_or_default()).filter(is_ours).count()
    });
    println!("hooks         {} of ours in {}", hooks.unwrap_or(0), o.settings.display());
    let dirs = settings
        .get("env")
        .and_then(|e| e.get(PLUGIN_DIRS))
        .map(crate::pyish::py_str)
        .unwrap_or_default();
    let sep = if cfg!(windows) { ';' } else { ':' };
    let mods: Vec<&str> = dirs.split(sep).filter(|d| is_imperatorium_mod(d)).collect();
    println!("mod           {}", if mods.is_empty() { "not loaded".to_string() } else { mods.join(", ") });
    for (name, state) in service_for(&o, std::env::current_exe().unwrap_or_default()).status() {
        println!("{name:<26} {state}");
    }
    let port = o.port.clone().unwrap_or_else(|| "8792".into());
    match wait_for_dispatcher(&port, 2) {
        Some(h) => {
            println!("dispatcher    responding on 127.0.0.1:{port}, pid {}", h.get("pid").cloned().unwrap_or(Value::Null));
            0
        }
        // As impctl's status: a dispatcher that does not answer is exit 1.
        None => {
            println!("dispatcher    NOT responding on 127.0.0.1:{port}");
            1
        }
    }
}

/// One line of `check`: `ok`, `MISSING` (required) or `--` (optional).
fn check_row(good: bool, required: bool, name: &str, detail: &str) -> bool {
    let mark = if good { "ok " } else if required { "MISSING" } else { "-- " };
    println!("   {mark:<8} {name:<28} {detail}");
    good || !required
}

/// setup_machine.edge_path.
fn edge_path() -> Option<String> {
    if cfg!(windows) {
        for var in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(base) = crate::paths::env_nonempty(var) {
                let p = Path::new(&base).join("Microsoft").join("Edge").join("Application").join("msedge.exe");
                if p.exists() {
                    return Some(p.to_string_lossy().into_owned());
                }
            }
        }
        crate::launch::which("msedge")
    } else {
        crate::launch::which("microsoft-edge").or_else(|| crate::launch::which("msedge"))
    }
}

/// `imperatorium check` (setup_machine.py check): what is present and
/// missing on this machine. Changes nothing; exit 1 when a required piece
/// (Claude Code, git, the hooks) is missing.
pub fn check_main(args: &[String], home: Option<&str>) -> i32 {
    let o = opts(args, home);
    let exe = std::env::current_exe().unwrap_or_default();
    heading("Prerequisites");
    let mut ok = true;
    let ver = claude_version();
    let path = claude_path();
    ok &= check_row(
        ver.is_some_and(|x| x >= MIN_CLAUDE),
        true,
        &format!("Claude Code {}+", v(MIN_CLAUDE)),
        &match (ver, &path) {
            (Some(x), p) => format!("{} at {}", v(x), p.as_ref().map(|p| p.display().to_string()).unwrap_or_default()),
            (None, None) => "not on PATH - install it from https://claude.com/claude-code".into(),
            (None, Some(_)) => "could not read its version".into(),
        },
    );
    let found = |tool: &str| crate::launch::which(tool);
    let git = found("git");
    ok &= check_row(git.is_some(), true, "git", &git.unwrap_or_else(|| "not on PATH".into()));
    let gh = found("gh");
    check_row(gh.is_some(), false, "gh (GitHub CLI)", &gh.unwrap_or_else(|| "optional - PR badges and 'open PR' need it".into()));
    if cfg!(windows) {
        let wt = crate::launch::find_wt();
        check_row(wt.is_some(), false, "Windows Terminal (wt)", &wt.unwrap_or_else(|| {
            "optional - not found (not installed, or its App execution alias is off): \
             new, resumed and forked sessions open in a plain console window instead".into()
        }));
    }
    let edge = edge_path();
    check_row(edge.is_some(), false, "Microsoft Edge", &edge.unwrap_or_else(|| "optional - opens the window without browser chrome".into()));

    heading("This installation");
    let mark = |good: bool| if good { "ok " } else { "-- " };
    println!("   {:<8} {}", mark(exe.exists()), exe.display());
    for name in ["config.json", "policy.json"] {
        let p = o.home.join(name);
        println!("   {:<8} {}", mark(p.exists()), p.display());
    }

    heading("Claude Code hooks");
    let settings = load_settings(&o.settings).unwrap_or_default();
    let events: Vec<String> = settings
        .get("hooks")
        .and_then(Value::as_object)
        .map(|h| {
            h.iter()
                .filter(|(_, b)| b.as_array().is_some_and(|b| b.iter().any(is_ours)))
                .map(|(e, _)| e.clone())
                .collect()
        })
        .unwrap_or_default();
    println!("   {:<8} {}", if events.is_empty() { "MISSING" } else { "ok " }, o.settings.display());
    println!(
        "   {:<8} reporting and permission hooks: {}",
        if events.iter().any(|e| e == "SessionStart") { "ok " } else { "MISSING" },
        if events.is_empty() { "none".to_string() } else { events.join(", ") }
    );
    // Hooks of the Python install that ran a script, not this binary: they
    // fail ("python3: command not found") once that Python is gone.
    let old: Vec<String> = settings
        .get("hooks")
        .and_then(Value::as_object)
        .map(|h| h.iter().filter(|(_, b)| b.as_array().is_some_and(|b| b.iter().any(is_python_era))).map(|(e, _)| e.clone()).collect())
        .unwrap_or_default();
    if !old.is_empty() {
        println!("   {:<8} old Python hooks on {} - run `imperatorium install` to replace them", "OLD", old.join(", "));
    }
    println!("   {:<8} statusline (usage meter)", mark(is_our_statusline(settings.get("statusLine"))));
    let dirs = settings.get("env").and_then(|e| e.get(PLUGIN_DIRS)).map(crate::pyish::py_str).unwrap_or_default();
    let sep = if cfg!(windows) { ';' } else { ':' };
    println!(
        "   {:<8} the Imperatorium mod (Claude Code {}+)",
        mark(dirs.split(sep).any(is_imperatorium_mod)),
        v(MIN_CLAUDE_MOD)
    );
    ok &= !events.is_empty();

    heading("Service");
    let svc = service_for(&o, exe);
    println!(
        "   {:<8} {}",
        mark(svc.is_installed("Dispatcher")),
        if cfg!(windows) { "scheduled tasks" } else if cfg!(target_os = "macos") { "launchd agent" } else { "systemd user unit" }
    );
    let port = o.port.clone().unwrap_or_else(|| "8792".into());
    let health = wait_for_dispatcher(&port, 3);
    println!(
        "   {:<8} dispatcher on 127.0.0.1:{port}{}",
        mark(health.is_some()),
        health.map(|h| format!(" (pid {})", h.get("pid").map(crate::pyish::py_str).unwrap_or_default())).unwrap_or_default()
    );
    let hosts = std::fs::read_to_string(o.home.join("config.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|c| c.get("remote").and_then(|r| r.get("hosts")).and_then(Value::as_array).map(Vec::len))
        .unwrap_or(0);
    if hosts > 0 {
        heading("Other machines");
        println!("   {hosts} configured; check them with:  imperatorium remote check");
    }
    if events.is_empty() {
        println!("
Run `imperatorium install` to install what is missing.");
    }
    i32::from(!ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_backups_keep_the_newest_and_odd_json_is_refused() {
        let dir = std::env::temp_dir().join(format!("imp-bak-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        for i in 0..8 {
            std::fs::write(dir.join(format!("settings.json.imperatorium-20261125-00000{i}.bak")), "{}").unwrap();
        }
        std::fs::write(dir.join("other.bak"), "").unwrap();
        prune_backups(&path, 5);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten()
            .map(|e| e.file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left.len(), 6, "{left:?}");
        assert!(left.contains(&"other.bak".to_string()));
        assert!(left.contains(&"settings.json.imperatorium-20261125-000007.bak".to_string()));
        assert!(!left.contains(&"settings.json.imperatorium-20261125-000002.bak".to_string()));
        for odd in ["[]", "null", "3"] {
            std::fs::write(&path, odd).unwrap();
            assert!(load_settings(&path).is_err(), "{odd}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_permission_hook_outlasts_a_request_held_until_answered() {
        let dir = std::env::temp_dir().join(format!("imp-ptimeout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let with = |park: Value| {
            std::fs::write(dir.join("policy.json"), json!({"park": park}).to_string()).unwrap();
            permission_timeout(&dir)
        };
        let forever = crate::pending::FOREVER as i64 + 20;
        assert_eq!(with(json!({"enabled": true})), forever);
        assert_eq!(with(json!({"enabled": true, "wait_seconds": 20})), 40);
        assert_eq!(with(json!({"enabled": true, "wait_seconds": 20, "background_wait_seconds": 300})), 320);
        assert_eq!(with(json!({"enabled": true, "background_wait_seconds": 300})), forever);
        assert_eq!(with(json!({"enabled": false})), 8);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn home_from_a_command_line() {
        assert_eq!(
            home_arg(r#"--headless "C:\P\imperatorium.exe" serve --live --home "C:\Users\A B\imp""#).as_deref(),
            Some(r"C:\Users\A B\imp")
        );
        assert_eq!(home_arg(r#""/u/bin/imperatorium" "serve" "--live" "--home" "/home/a/imp""#).as_deref(), Some("/home/a/imp"));
        assert_eq!(home_arg("imperatorium serve --home /x/y --port 1").as_deref(), Some("/x/y"));
        assert_eq!(home_arg("imperatorium serve --live"), None);
        assert_eq!(home_arg("imperatorium serve --home"), None);
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("2.1.323 (Claude Code)"), Some((2, 1, 323)));
        assert!(Some((2, 1, 300)) >= Some(MIN_CLAUDE_MOD));
        assert_eq!(parse_version("nope"), None);
    }

    #[test]
    fn hooks_replace_ours_and_keep_others() {
        let mut s: Map<String, Value> = serde_json::from_value(json!({"hooks": {"Stop": [
            {"hooks": [{"type": "command", "command": "python", "args": ["x/cc_hook.py"]}]},
            {"hooks": [{"type": "command", "command": "someone-else"}]}
        ]}})).unwrap();
        let ch = apply_hooks(&mut s, false, false, "C:/bin/imperatorium.exe", Path::new("C:/h"));
        assert!(ch.contains(&"replace Stop".to_string()));
        let stop = s["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2);
        assert_eq!(stop[0]["hooks"][0]["command"], "someone-else");
        assert_eq!(stop[1]["hooks"][0]["args"], json!(["hook"]));
        assert_eq!(s["hooks"]["PermissionRequest"][0]["hooks"][0]["args"], json!(["permission", "--home", "C:/h"]));
        let ch = apply_hooks(&mut s, true, false, "", Path::new("C:/h"));
        assert!(ch.iter().any(|c| c == "remove Stop (1 entry)"));
        assert_eq!(s["hooks"]["Stop"].as_array().unwrap().len(), 1);
    }

    /// 2026-11-21 (reports of "python3 command not found"): an older install's
    /// tool hooks are taken out even when tool hooks are not put back, and a
    /// stranger's tool hook is left alone.
    #[test]
    fn old_tool_hooks_go_even_without_tool_hooks() {
        let mut s: Map<String, Value> = serde_json::from_value(json!({"hooks": {
            "PreToolUse": [{"hooks": [{"type": "command", "command": "python3", "args": ["/h/.claude/imperatorium/cc_hook.py"]}]},
                           {"hooks": [{"type": "command", "command": "lint"}]}],
            "PostToolUse": [{"hooks": [{"type": "command", "command": "python3 /h/imp/cc_hook.py"}]}],
            "PostToolUseFailure": [{"hooks": [{"type": "command", "command": "imp", "statusMessage": "ccontrol"}]}]
        }})).unwrap();
        let ch = apply_hooks(&mut s, false, false, "C:/bin/imperatorium.exe", Path::new("C:/h"));
        assert!(ch.contains(&"remove PreToolUse (1 entry)".to_string()), "{ch:?}");
        assert!(ch.contains(&"remove PostToolUse (1 entry)".to_string()), "{ch:?}");
        assert_eq!(s["hooks"]["PreToolUse"], json!([{"hooks": [{"type": "command", "command": "lint"}]}]));
        assert!(s["hooks"].get("PostToolUse").is_none() && s["hooks"].get("PostToolUseFailure").is_none(), "{s:?}");
        // With none of ours there, nothing is said about them.
        let ch = apply_hooks(&mut s, false, false, "C:/bin/imperatorium.exe", Path::new("C:/h"));
        assert!(!ch.iter().any(|c| c.contains("ToolUse")), "{ch:?}");
    }

    #[test]
    fn statusline_refuses_a_stranger() {
        let mut s: Map<String, Value> = serde_json::from_value(json!({"statusLine": {"command": "my-line"}})).unwrap();
        assert!(apply_statusline(&mut s, false, "x")[0].starts_with("SKIP"));
        let mut s = Map::new();
        apply_statusline(&mut s, false, "C:/b/imperatorium.exe");
        assert!(is_our_statusline(s.get("statusLine")));
    }

    #[test]
    fn the_mod_runs_the_mcp_server_from_the_installed_binary() {
        let v: Value = serde_json::from_str(&mod_mcp_json(r"C:\Users\x\imperatorium.exe")).unwrap();
        assert_eq!(v["mcpServers"]["imperatorium"]["command"], r"C:\Users\x\imperatorium.exe");
        assert_eq!(v["mcpServers"]["imperatorium"]["args"], json!(["mcp"]));
        assert!(MOD_FILES.iter().any(|(rel, body)| *rel == "skills/helpers/SKILL.md" && body.contains("name: helpers")));
    }

    #[test]
    fn mod_dirs_are_kept() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let mut s: Map<String, Value> =
            serde_json::from_value(json!({"env": {PLUGIN_DIRS: format!("/a{sep}/b"), "X": "1"}})).unwrap();
        apply_mod(&mut s, false, "/m");
        assert_eq!(s["env"][PLUGIN_DIRS], format!("/a{sep}/b{sep}/m"));
        assert!(apply_mod(&mut s, false, "/m").is_empty());
        apply_mod(&mut s, true, "/m");
        assert_eq!(s["env"][PLUGIN_DIRS], format!("/a{sep}/b"));
    }
}

/// What test_setup.py pinned down for setup_machine.py's pure pieces.
#[cfg(test)]
mod setup_cov {
    use super::*;

    #[test]
    fn version_text_that_holds_no_version_is_none_and_compares_numerically() {
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("command not found"), None);
        // 2.1.1000 is newer than 2.1.234, which a string compare gets wrong.
        assert!(parse_version("2.1.1000") >= Some((2, 1, 234)));
        assert!(parse_version("2.1.99") < Some((2, 1, 234)));
    }

    #[test]
    fn config_takes_the_chosen_roots_and_voice() {
        let cfg = build_config(&["D:/code".to_string()], true, None);
        assert_eq!(cfg["roots"], json!(["D:/code"]));
        assert_eq!(cfg["voice"]["enabled"], json!(true));
        let off = build_config(&[], false, None);
        assert_eq!(off["voice"]["enabled"], json!(false));
        // Building one never alters the next (and not the embedded example).
        assert_eq!(serde_json::from_str::<Value>(CONFIG_EXAMPLE).unwrap()["roots"], json!([]));
    }

    #[test]
    fn the_examples_carry_nothing_from_the_authors_machine() {
        let text = serde_json::to_string(&serde_json::from_str::<Value>(CONFIG_EXAMPLE).unwrap()).unwrap();
        for personal in ["projects-software", "developmenthost", "raspberrypi", "Les"] {
            assert!(!text.contains(personal), "{personal}");
        }
        assert_eq!(serde_json::from_str::<Value>(POLICY_EXAMPLE).unwrap()["projects"], json!({}));
    }

    #[test]
    fn auto_approval_is_opt_in() {
        assert_eq!(serde_json::from_str::<Value>(POLICY_EXAMPLE).unwrap()["enabled"], json!(false));
        assert_eq!(build_policy(false)["enabled"], json!(false));
        assert_eq!(build_policy(true)["enabled"], json!(true));
    }

    #[test]
    fn answers_from_the_window_work_without_auto_approval() {
        // The reply format and parking are independent of `enabled`: with
        // auto-approval off every request is `ask`, which is what parks.
        let pol = build_policy(false);
        assert_eq!(pol["decision_format"], json!("object"));
        assert_eq!(pol["park"]["enabled"], json!(true));
    }

    #[test]
    fn choosing_push_switches_it_on_with_the_topic_and_it_is_off_by_default() {
        let cfg = build_config(&["X:/".to_string()], false, Some("t-123"));
        assert_eq!(cfg["notify"]["ntfy"]["topic"], json!("t-123"));
        assert_eq!(cfg["notify"]["ntfy"]["enabled"], json!(true));
        let cfg = build_config(&["X:/".to_string()], false, None);
        assert_eq!(cfg["notify"]["ntfy"]["enabled"], json!(false));
    }

    #[test]
    fn ntfy_topics_are_unguessable_and_distinct() {
        let (a, b) = (ntfy_topic(), ntfy_topic());
        assert_ne!(a, b);
        assert!(a.starts_with("imperatorium-") && a.len() >= "imperatorium-".len() + 16, "{a}");
    }

    #[test]
    fn yes_takes_every_default_without_reading_input() {
        let o = opts(&["--yes".to_string()], None);
        assert!(choose(&o, "voice", "q", true));
        assert!(!choose(&o, "voice", "q", false));
        // A flag still beats the default.
        let o = opts(&["--yes".to_string(), "--no-mod".to_string(), "--voice".to_string()], None);
        assert!(!choose(&o, "mod", "q", true));
        assert!(choose(&o, "voice", "q", false));
    }

    /// default_roots reads the home from the environment, which a test must
    /// not change under its neighbours: the test runs itself again as a child
    /// process with HOME and USERPROFILE pointed at a scratch folder.
    #[test]
    fn a_home_with_a_code_folder_prefers_it_and_otherwise_is_the_root() {
        const MARK: &str = "IMPERATORIUM_COV_CHILD_HOME";
        if let Ok(home) = std::env::var(MARK) {
            let home = PathBuf::from(home);
            assert_eq!(default_roots(), vec![home.to_string_lossy().into_owned()]);
            std::fs::create_dir_all(home.join("src")).unwrap();
            assert_eq!(default_roots(), vec![home.join("src").to_string_lossy().into_owned()]);
            return;
        }
        let home = std::env::temp_dir().join(format!("imp-cov-roots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "install::setup_cov::a_home_with_a_code_folder_prefers_it_and_otherwise_is_the_root", "--nocapture"])
            .env(MARK, &home)
            .env("USERPROFILE", &home)
            .env("HOME", &home)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&home);
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"), "the child ran no test");
    }
}
