//! Starting sessions, from the launch half of `imperatorium/history.py`:
//! resume or fork in a new Windows Terminal tab or in the background, and a
//! fresh session in a new tab.

use std::process::{Command, Stdio};

use serde_json::{json, Map, Value};

/// Set by a running Claude Code session for its children. `wt` hands its
/// caller's environment to the new tab, so a `claude` launched with these
/// would take itself for that session's child and never register.
pub const SESSION_ENV: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_PID",
    "AI_AGENT",
];

/// history.launch_env: this process's environment without SESSION_ENV.
/// And, unless the person set them, Claude Code's dialogs that ask in its
/// terminal for nothing the window needs: the session feedback survey and
/// the API-cost warning (a provider profile bills by key). Names checked in
/// claude.exe 2.1.339 (2026-12-08).
pub const QUIET_ENV: &[(&str, &str)] = &[("CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY", "1"), ("DISABLE_COST_WARNINGS", "1")];

pub fn launch_env() -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = std::env::vars()
        .filter(|(k, _)| !SESSION_ENV.iter().any(|s| s.eq_ignore_ascii_case(k)))
        .collect();
    let cache = cache_env_now();
    let quiet = QUIET_ENV.iter().map(|(k, v)| (k.to_string(), v.to_string()));
    for (k, v) in quiet.chain(cache) {
        if !env.iter().any(|(e, _)| e.eq_ignore_ascii_case(&k)) {
            env.push((k, v));
        }
    }
    env
}

// -- the prompt cache's lifetime (2026-12-23) ----------------------------------
// Settings > Providers > "Claude login: conversation / subagent cache": Claude
// Code's two lifetimes (CLAUDE_CODE_PROMPT_CACHE_TTL for the conversation,
// CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL for subagents, compaction and
// background calls; 5m or 1h, read when a session starts - names checked in
// claude.exe 2.1.354). Given to every session this process starts, as
// QUIET_ENV is: a value already in the environment wins. A provider
// profile's settings file sets its own (providers::settings_json), and a
// settings file's env outranks this one.

/// Claude Code's variables for the two lifetimes, in config order.
pub const CACHE_VARS: [(&str, &str); 2] = [
    ("cache.conversation", "CLAUDE_CODE_PROMPT_CACHE_TTL"),
    ("cache.subagents", "CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL"),
];

/// Pure: a lifetime Claude Code takes ("5m" or "1h"), else None.
pub fn cache_ttl(v: Option<&Value>) -> Option<&'static str> {
    match v.and_then(Value::as_str) {
        Some("5m") => Some("5m"),
        Some("1h") => Some("1h"),
        _ => None,
    }
}

/// Pure: the variables config.json's cache settings ask for.
pub fn cache_env(config: &Value) -> Vec<(String, String)> {
    CACHE_VARS
        .iter()
        .filter_map(|(key, var)| cache_ttl(crate::settings::get(config, key)).map(|t| (var.to_string(), t.to_string())))
        .collect()
}

static CACHE_ENV: std::sync::RwLock<Option<Vec<(String, String)>>> = std::sync::RwLock::new(None);

/// What the dispatcher's config says now: set at its start and whenever
/// Settings saves (server::prefs).
pub fn set_cache_env(config: &Value) {
    *CACHE_ENV.write().unwrap_or_else(|e| e.into_inner()) = Some(cache_env(config));
}

/// The lifetimes for a launch: as last set, else (a CLI run) config.json.
fn cache_env_now() -> Vec<(String, String)> {
    if let Some(e) = CACHE_ENV.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return e.clone();
    }
    let path = crate::paths::config_home(None).join("config.json");
    let env = crate::settings::load(&path).map(|c| cache_env(&c)).unwrap_or_default();
    *CACHE_ENV.write().unwrap_or_else(|e| e.into_inner()) = Some(env.clone());
    env
}

/// shutil.which: the first `name` (with each PATHEXT extension on Windows)
/// on PATH.
pub fn which(name: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|e| !e.is_empty())
            .map(str::to_string)
            .collect()
    } else {
        vec![String::new()]
    };
    let has_ext = cfg!(windows)
        && exts
            .iter()
            .any(|e| name.to_lowercase().ends_with(&e.to_lowercase()));
    for dir in std::env::split_paths(&path) {
        let candidates: Vec<String> = if has_ext || !cfg!(windows) {
            vec![name.to_string()]
        } else {
            exts.iter().map(|e| format!("{name}{e}")).collect()
        };
        for c in candidates {
            let p = dir.join(&c);
            if p.is_file() {
                return Some(p.to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// [`which`], seen through a scoop shim: scoop puts `<name>.exe` on PATH, a
/// program that starts the real one (named in `<name>.shim`) and waits for
/// it - a console program started by a console program, which Windows 11
/// 25H2 leaks a token for (see `git::git_command`). The real program
/// where the shim names one that exists; what `which` found otherwise.
pub fn which_real(name: &str) -> Option<String> {
    let found = which(name)?;
    Some(unshim(std::path::Path::new(&found)).unwrap_or(found))
}

fn unshim(found: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(found.with_extension("shim")).ok()?;
    let target = shim_target(&text)?;
    std::path::Path::new(&target).is_file().then_some(target)
}

/// The `path = "..."` line of a scoop `.shim` file.
fn shim_target(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "path").then(|| value.trim().trim_matches('"').to_string())
    })
}

/// `--settings FILE` right after `claude`: the settings file of a provider
/// profile (providers.rs), which sends the session's model calls to that
/// provider. None or "" leaves the command as it was.
pub fn with_settings(cmd: &mut Vec<String>, settings: Option<&str>) {
    if let Some(s) = settings.filter(|s| !s.is_empty()) {
        let at = cmd.len().min(1);
        cmd.splice(at..at, ["--settings".to_string(), s.to_string()]);
    }
}

/// The profile settings file an options map carries (`settings`), if any.
pub fn settings_of(options: &Map<String, Value>) -> Option<&str> {
    options.get("settings").and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// history.resume_command: what a person would type.
pub fn resume_command(session_id: &str, fork: bool) -> Vec<String> {
    let mut cmd = vec![
        "claude".to_string(),
        "--resume".into(),
        session_id.to_string(),
    ];
    if fork {
        cmd.push("--fork-session".into());
    }
    cmd
}

/// Windows Terminal's `wt.exe`: on PATH, else its App Execution Alias in
/// `%LOCALAPPDATA%\Microsoft\WindowsApps` (a zero-byte stub there). Managed
/// machines often leave that folder off PATH, which made "wt.exe is not on
/// PATH" with Windows Terminal installed (corporate reports, 2026-11-21).
pub fn find_wt() -> Option<String> {
    which("wt").or_else(|| which("wt.exe")).or_else(|| {
        if !cfg!(windows) {
            return None;
        }
        let local = std::env::var_os("LOCALAPPDATA")?;
        let alias = std::path::Path::new(&local).join("Microsoft").join("WindowsApps").join("wt.exe");
        // The alias is a reparse point: it exists, but it is no plain file.
        std::fs::symlink_metadata(&alias).ok().map(|_| alias.to_string_lossy().into_owned())
    })
}

/// Why a session could not be opened without Windows Terminal, said so the
/// person can do something about it.
const NO_WT: &str = "Windows Terminal (wt.exe) was not found - install it, or turn on its alias \
    (Settings > Apps > Advanced app settings > App execution aliases)";

/// Windows Terminal reads an unescaped `;` anywhere on its command line as
/// the separator between subcommands (its command-line docs: write `\;` for
/// a literal one), so a path or argument holding one would be cut in two.
fn wt_arg(a: &str) -> String {
    a.replace(';', "\\;")
}

/// history.terminal_command: a new tab in the most recent window, in `cwd`.
pub fn terminal_command(cwd: &str, cmd: &[String]) -> Result<Vec<String>, String> {
    let wt = find_wt().ok_or(NO_WT)?;
    let mut out = vec![
        wt,
        "-w".into(),
        "0".into(),
        "new-tab".into(),
        "-d".into(),
        wt_arg(cwd),
    ];
    out.extend(cmd.iter().map(|a| wt_arg(a)));
    Ok(out)
}

/// history._popen: start it and let it go.
fn popen(cmd: &[String], cwd: &str) -> Result<(), String> {
    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..])
        .current_dir(cwd)
        .env_clear()
        .envs(launch_env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::proc::no_window(&mut c);
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// `cmd` in a console window of its own (Windows' plain console), for a
/// machine with no Windows Terminal. Started and let go, like a tab.
fn popen_console(cmd: &[String], cwd: &str) -> Result<(), String> {
    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..]).current_dir(cwd).env_clear().envs(launch_env());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0000_0010); // CREATE_NEW_CONSOLE
    }
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Opens `cmd` in `cwd` for the person to see: a Windows Terminal tab, else
/// (Windows only) a console window of its own. Which it was: "tab" or
/// "console". Neither on this machine: the reason.
pub fn open_terminal(cwd: &str, cmd: &[String]) -> Result<&'static str, String> {
    match terminal_command(cwd, cmd) {
        Ok(tab) => popen(&tab, cwd).map(|_| "tab"),
        Err(no_wt) if cfg!(windows) => popen_console(cmd, cwd)
            .map(|_| "console")
            .map_err(|e| format!("{no_wt}; starting {} in a console window failed too: {e}", cmd[0])),
        Err(no_wt) => Err(no_wt),
    }
}

fn dir_ok(cwd: Option<&str>) -> Result<&str, String> {
    match cwd {
        Some(c) if !c.is_empty() && std::path::Path::new(c).is_dir() => Ok(c),
        Some(c) => Err(format!("its directory is gone: {c}")),
        None => Err("its directory is gone: None".into()),
    }
}

/// history.resume: resume (or fork) in a new tab or in the background.
pub fn resume(
    session_id: &str,
    cwd: Option<&str>,
    where_: &str,
    fork: bool,
    prompt: Option<&str>,
    options: &Map<String, Value>,
) -> Result<Value, String> {
    if session_id.is_empty() {
        return Err("session id is required".into());
    }
    let cwd = dir_ok(cwd)?;
    let action = if fork { "fork" } else { "resume" };
    match where_ {
        "window" => {
            let mut cmd = resume_command(session_id, fork);
            with_settings(&mut cmd, settings_of(options));
            // A resume may also move the session to another model (the
            // window's model picker, across providers).
            add_model(&mut cmd, options.get("resume_model").and_then(Value::as_str),
                      options.get("effort").and_then(Value::as_str))?;
            // The mode it ran in, passed: not left to what Claude Code
            // restores or to a settings file's defaultMode (2026-12-03).
            add_mode(&mut cmd, options)?;
            let terminal = open_terminal(cwd, &cmd)?;
            Ok(json!({"ok": true, "action": action, "where": "window", "terminal": terminal,
                      "command": cmd.join(" ")}))
        }
        "background" => {
            let mut extra = vec![json!("--resume"), json!(session_id)];
            if fork {
                extra.push(json!("--fork-session"));
            }
            let mut opts = options.clone();
            opts.insert("name".into(), json!(""));
            if let Some(m) = opts.shift_remove("resume_model").filter(|m| m.is_string()) {
                opts.insert("model".into(), m);
            }
            let mut all = opts
                .get("extra")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            all.extend(extra.iter().cloned());
            opts.insert("extra".into(), Value::Array(all));
            // A resume carries on; a fork with nothing to do yet waits idle
            // (2026-11-23), as a new background session does.
            let text = match prompt.filter(|p| !p.trim().is_empty()) {
                Some(p) => p,
                // A switch to another provider (the window's model picker)
                // waits for the next prompt rather than starting a turn.
                None if fork || options.get("idle") == Some(&json!(true)) => "",
                None => "Continue where you left off.",
            };
            let started = crate::background::start(text, cwd, &opts)?;
            let mut shown = vec!["claude".to_string(), "--bg".into()];
            shown.extend(extra.iter().map(crate::pyish::py_str));
            Ok(
                json!({"ok": true, "action": action, "where": "background", "id": started["id"],
                      "command": shown.join(" ")}),
            )
        }
        _ => Err("where must be window or background".into()),
    }
}

/// The permission modes `claude --permission-mode` takes; the New Session
/// dialog offers these.
pub const PERMISSION_MODES: &[&str] = &["default", "acceptEdits", "plan", "auto", "dontAsk", "bypassPermissions"];

/// The modes in which a session goes on without asking anyone: left
/// unattended in one, a person does not expect it to stop and wait.
pub const UNATTENDED_MODES: &[&str] = &["bypassPermissions", "dontAsk", "auto"];

/// Pure: a mode as the window names it (app.js MODE_WORD).
pub fn mode_word(mode: &str) -> &str {
    match mode {
        "default" => "default mode",
        "acceptEdits" => "accept edits",
        "plan" => "plan mode",
        "auto" => "auto mode",
        "dontAsk" => "don't ask",
        "bypassPermissions" => "bypass permissions",
        other => other,
    }
}

/// `--permission-mode` for a resume or fork's command line, from `options`
/// (crate::spawn::start_mode chose it). A mode Claude Code has no name for
/// is refused.
pub fn add_mode(cmd: &mut Vec<String>, options: &Map<String, Value>) -> Result<(), String> {
    match options.get("permission_mode").and_then(Value::as_str).filter(|m| !m.is_empty()) {
        None => Ok(()),
        Some(m) if PERMISSION_MODES.contains(&m) => {
            cmd.extend(["--permission-mode".into(), m.to_string()]);
            Ok(())
        }
        Some(m) => Err(format!("unknown permission mode: {m}")),
    }
}

/// Pure: a fresh session's command line, starting in `permission_mode`.
/// None leaves the person's own default (their settings' defaultMode);
/// "default" is passed as it is, so a session started in Default asks
/// before edits and commands even where the settings default is another
/// mode (2026-11-24: "Default" started sessions in bypassPermissions).
/// Anything else is refused.
pub fn new_command(session_id: &str, permission_mode: Option<&str>) -> Result<Vec<String>, String> {
    let mut cmd: Vec<String> = vec!["claude".into(), "--session-id".into(), session_id.into()];
    match permission_mode.filter(|m| !m.is_empty()) {
        None => {}
        Some(m) if PERMISSION_MODES.contains(&m) => cmd.extend(["--permission-mode".into(), m.to_string()]),
        Some(m) => return Err(format!("unknown permission mode: {m}")),
    }
    Ok(cmd)
}

/// How a new session starts: its permission mode, model and effort (none:
/// Claude Code's own default).
#[derive(Default, Clone, Copy)]
pub struct Start<'a> {
    pub permission_mode: Option<&'a str>,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    /// A provider profile by name ("" or "claude": the login); None lets
    /// the model choose (providers.rs).
    pub provider: Option<&'a str>,
}

/// The effort levels `claude --effort` takes.
pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// Pure: `--model` and `--effort` added to a command line. A model is an
/// alias or an id (`opus`, `claude-opus-5-5`, `opus[1m]`): anything else is
/// refused, so nothing but a name reaches the command line.
pub fn add_model(cmd: &mut Vec<String>, model: Option<&str>, effort: Option<&str>) -> Result<(), String> {
    if let Some(m) = model.filter(|m| !m.is_empty() && *m != "default") {
        let ok = m.len() <= 80
            && !m.starts_with('-')
            && m.chars().all(|c| c.is_ascii_alphanumeric() || "-._[]:@/".contains(c));
        if !ok {
            return Err(format!("not a model name: {m}"));
        }
        cmd.extend(["--model".into(), m.to_string()]);
    }
    if let Some(e) = effort.filter(|e| !e.is_empty()) {
        if !EFFORTS.contains(&e) {
            return Err(format!("unknown effort level: {e}"));
        }
        cmd.extend(["--effort".into(), e.to_string()]);
    }
    Ok(())
}

/// history.new_session: a fresh `claude` in a new tab, given its id up front
/// so the window can select it as soon as it appears; on `model` at
/// `effort` when given.
pub fn new_session(
    cwd: Option<&str>,
    session_id: &str,
    permission_mode: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    settings: Option<&str>,
) -> Result<Value, String> {
    let cwd = dir_ok(cwd)?;
    let mut cmd = new_command(session_id, permission_mode)?;
    add_model(&mut cmd, model, effort)?;
    with_settings(&mut cmd, settings);
    let terminal = open_terminal(cwd, &cmd)?;
    Ok(
        json!({"ok": true, "action": "new", "where": "window", "terminal": terminal,
              "command": cmd.join(" "), "session_id": session_id}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_semicolon_is_escaped_for_windows_terminal() {
        assert_eq!(wt_arg("C:\\a;b"), "C:\\a\\;b");
        assert_eq!(wt_arg("plain"), "plain");
    }

    #[test]
    fn a_launched_session_has_the_survey_and_cost_warning_off() {
        let env = launch_env();
        for (k, _) in QUIET_ENV {
            assert_eq!(env.iter().filter(|(e, _)| e.eq_ignore_ascii_case(k)).count(), 1, "{k}");
        }
        assert!(!env.iter().any(|(k, _)| SESSION_ENV.iter().any(|s| s.eq_ignore_ascii_case(k))));
    }

    #[test]
    fn the_cache_settings_become_claude_codes_variables() {
        assert_eq!(cache_env(&json!({})), Vec::<(String, String)>::new());
        assert_eq!(cache_env(&json!({"cache": {"conversation": "1h", "subagents": "5m"}})),
                   [("CLAUDE_CODE_PROMPT_CACHE_TTL".to_string(), "1h".to_string()),
                    ("CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL".to_string(), "5m".to_string())]);
        // Blank or anything Claude Code would ignore: nothing set.
        assert_eq!(cache_env(&json!({"cache": {"conversation": "", "subagents": "2h"}})), Vec::<(String, String)>::new());
        assert_eq!(cache_ttl(Some(&json!("1h"))), Some("1h"));
        assert_eq!(cache_ttl(Some(&json!(60))), None);
    }

    #[test]
    fn a_new_session_starts_in_the_mode_asked_for() {
        assert_eq!(new_command("s1", None).unwrap(), ["claude", "--session-id", "s1"]);
        assert_eq!(new_command("s1", Some("default")).unwrap(),
                   ["claude", "--session-id", "s1", "--permission-mode", "default"]);
        assert_eq!(new_command("s1", Some("plan")).unwrap(),
                   ["claude", "--session-id", "s1", "--permission-mode", "plan"]);
        assert_eq!(new_command("s1", Some("bypassPermissions")).unwrap()[4], "bypassPermissions");
        // Never an argument of its own choosing on claude's command line.
        assert!(new_command("s1", Some("--dangerously-skip-permissions")).is_err());
        assert!(new_command("s1", Some("plan --x")).is_err());
    }

    #[test]
    fn a_new_session_starts_on_the_model_and_effort_asked_for() {
        let mut c = new_command("s1", None).unwrap();
        add_model(&mut c, Some("opus[1m]"), Some("high")).unwrap();
        assert_eq!(c, ["claude", "--session-id", "s1", "--model", "opus[1m]", "--effort", "high"]);
        let mut c = new_command("s1", None).unwrap();
        add_model(&mut c, Some("default"), Some("")).unwrap();
        assert_eq!(c, ["claude", "--session-id", "s1"]);
        for bad in ["--dangerously-skip-permissions", "opus --x", "a;b"] {
            assert!(add_model(&mut vec![], Some(bad), None).is_err(), "{bad}");
        }
        assert!(add_model(&mut vec![], None, Some("ultra")).is_err());
    }

    #[test]
    fn a_profile_settings_file_goes_right_after_claude() {
        let mut c = new_command("s1", Some("plan")).unwrap();
        with_settings(&mut c, Some("C:/state/profiles/openrouter.settings.json"));
        assert_eq!(c, ["claude", "--settings", "C:/state/profiles/openrouter.settings.json", "--session-id", "s1",
                       "--permission-mode", "plan"]);
        let mut c = resume_command("s1", false);
        with_settings(&mut c, Some(""));
        with_settings(&mut c, None);
        assert_eq!(c, ["claude", "--resume", "s1"]);
        let o = json!({"settings": "f.json"});
        assert_eq!(settings_of(o.as_object().unwrap()), Some("f.json"));
    }

    #[test]
    fn a_scoop_shim_names_its_program() {
        let shim = "path = \"C:\\Users\\x\\scoop\\apps\\gh\\current\\bin\\gh.exe\"\r\nargs = --x\r\n";
        assert_eq!(
            shim_target(shim).as_deref(),
            Some("C:\\Users\\x\\scoop\\apps\\gh\\current\\bin\\gh.exe")
        );
        assert_eq!(shim_target("args = x\n"), None);
        // A program that is no shim is itself.
        let me = std::env::current_exe().unwrap();
        assert_eq!(unshim(&me), None);
    }
}
