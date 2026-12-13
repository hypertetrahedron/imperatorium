//! Claude Code's `settings.json`: finding it, reading and writing it (with a
//! backup), and the edits that put the hooks, the statusline and the mod in
//! it - ports of `hooks/install.py --native`, checked against it byte for
//! byte - or take them out again.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::install::home_dir;
use crate::pyish::{json_dumps_indent, truthy};

const MARK: &str = "imperatorium";
const LEGACY_MARKS: &[&str] = &["ccontrol"];
pub(crate) const PLUGIN_DIRS: &str = "CLAUDE_CODE_PLUGIN_DIRS";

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
pub(crate) fn is_ours(block: &Value) -> bool {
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
pub(crate) fn is_python_era(block: &Value) -> bool {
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

pub(crate) fn is_our_statusline(v: Option<&Value>) -> bool {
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

pub(crate) fn same_dir(a: &str, b: &str) -> bool {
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
pub(crate) fn is_imperatorium_mod(dir: &str) -> bool {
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

/// install.settings_path: CLAUDE_CONFIG_DIR, else ~/.claude.
pub fn settings_path() -> PathBuf {
    crate::paths::claude_home().join("settings.json")
}

pub(crate) fn load_settings(path: &Path) -> Result<Map<String, Value>, String> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
        // A BOM (Notepad and PowerShell's Out-File add one) is not JSON.
        Ok(t) => match serde_json::from_str::<Value>(t.strip_prefix('\u{feff}').unwrap_or(&t)) {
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
pub(crate) fn write_settings(path: &Path, settings: &Map<String, Value>, say: &mut dyn FnMut(String)) -> Result<(), String> {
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

/// The hooks a remote host or container gets: the reporting ones and the
/// tool hooks (2026-12-12, the Network area: a host's tool calls name the
/// hosts they reach, read there; and its live tool activity, as here). Its
/// permission prompts stay there, answered by the policy on this machine.
pub fn apply_remote_hooks(settings: &mut Map<String, Value>, uninstall: bool, native: &str) -> Vec<String> {
    let changes = apply_hooks(settings, uninstall, true, native, Path::new("."));
    if !uninstall {
        park_only_permission_hook(settings);
    }
    changes
}

/// Whether settings.json runs any of our hooks.
pub(crate) fn has_our_hooks(settings: &Map<String, Value>) -> bool {
    settings.get("hooks").and_then(Value::as_object).into_iter().flat_map(|h| h.values())
        .filter_map(Value::as_array).flatten().any(is_ours)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_settings_file_with_a_bom_loads() {
        let dir = std::env::temp_dir().join(format!("imp-bom-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("settings.json");
        std::fs::write(&f, "\u{feff}{\"a\": 1}").unwrap();
        assert_eq!(load_settings(&f).unwrap().get("a"), Some(&serde_json::json!(1)));
        let _ = std::fs::remove_dir_all(&dir);
    }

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
