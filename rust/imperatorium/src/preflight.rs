//! What Claude Code will ask in a session's terminal before it does anything
//! (2026-12-08, user request). The window cannot see or answer these
//! dialogs, so a session started from it sat at one unseen. Read from the
//! same files Claude Code reads (2.1.339; names checked in its binary):
//!
//! - folder trust: `projects[<folder or a parent>].hasTrustDialogAccepted`
//!   in ~/.claude.json (the home folder's is never saved);
//! - new project MCP servers: `.mcp.json` servers neither enabled nor
//!   disabled for the project (`enabledMcpjsonServers`,
//!   `disabledMcpjsonServers`, `enableAllProjectMcpServers`);
//! - CLAUDE.md importing files from outside the project
//!   (`hasClaudeMdExternalIncludesApproved` / `...WarningShown`);
//! - bypass permissions' disclaimer (`skipDangerousModePermissionPrompt`)
//!   and auto mode's opt-in (`skipAutoPermissionPrompt`).
//!
//! Only says what to expect; nothing here answers a dialog or writes
//! Claude Code's files.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

/// One dialog the session will (or may) stop at.
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub kind: &'static str,
    pub text: String,
}

impl Hint {
    pub fn json(&self) -> Value {
        json!({"kind": self.kind, "text": self.text})
    }
}

pub fn hints_json(hints: &[Hint]) -> Value {
    Value::Array(hints.iter().map(Hint::json).collect())
}

/// ~/.claude.json, where Claude Code keeps per-folder answers.
fn global_config_path() -> PathBuf {
    match crate::paths::env_nonempty("CLAUDE_CONFIG_DIR") {
        Some(d) => PathBuf::from(d).join(".claude.json"),
        None => crate::paths::user_home().join(".claude.json"),
    }
}

fn read_json(path: &Path) -> Map<String, Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// A folder as ~/.claude.json keys it on this OS, for comparing: forward
/// slashes, no trailing slash, case folded on Windows.
fn folded(p: &str) -> String {
    let s = p.replace('\\', "/");
    let s = s.trim_end_matches('/');
    let s = if s.is_empty() { "/" } else { s };
    if cfg!(windows) { s.to_lowercase() } else { s.to_string() }
}

/// What the files say, gathered once so `check` is pure.
#[derive(Default)]
pub struct Seen {
    /// ~/.claude.json
    pub global: Map<String, Value>,
    /// ~/.claude/settings.json, then the project's settings and local
    /// settings: a later one's key wins.
    pub settings: Vec<Map<String, Value>>,
    /// The project's `.mcp.json` server names.
    pub mcp_servers: Vec<String>,
    /// CLAUDE.md text found in the folder.
    pub claude_md: Vec<String>,
    /// The user's home, folded.
    pub home: String,
    /// The git repository the folder is in (its root, folded), if any.
    pub repo_root: Option<String>,
}

/// Read what `check` needs for folder `cwd`.
pub fn read(cwd: &str) -> Seen {
    let dir = Path::new(cwd);
    let mut settings = vec![read_json(&crate::paths::claude_home().join("settings.json"))];
    for f in ["settings.json", "settings.local.json"] {
        settings.push(read_json(&dir.join(".claude").join(f)));
    }
    let mcp_servers = read_json(&dir.join(".mcp.json"))
        .get("mcpServers")
        .and_then(Value::as_object)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    let claude_md = ["CLAUDE.md", "CLAUDE.local.md", ".claude/CLAUDE.md"]
        .iter()
        .filter_map(|f| std::fs::read_to_string(dir.join(f)).ok())
        .collect();
    Seen {
        global: read_json(&global_config_path()),
        settings,
        mcp_servers,
        claude_md,
        home: folded(&crate::paths::user_home().to_string_lossy()),
        repo_root: repo_root(dir),
    }
}

/// The URL of MCP server `server` when it is a remote one (http or sse)
/// for folder `cwd`: the folder's .mcp.json, its entry in ~/.claude.json,
/// then the user's own servers there - Claude Code's order (network.rs).
pub fn mcp_server_url(cwd: &str, server: &str) -> Option<String> {
    let url_of = |servers: Option<&Value>| -> Option<String> {
        let s = servers?.as_object()?.iter().find(|(k, _)| k.as_str() == server || k.replace([' ', '-'], "_") == server)?.1;
        let t = s.get("type").and_then(Value::as_str).unwrap_or("");
        if !matches!(t, "http" | "sse" | "streamable-http" | "") {
            return None;
        }
        s.get("url").and_then(Value::as_str).map(str::to_string)
    };
    let project = read_json(&Path::new(cwd).join(".mcp.json"));
    if let Some(u) = url_of(project.get("mcpServers")) {
        return Some(u);
    }
    let global = read_json(&global_config_path());
    let here = folded(cwd);
    let mine = global.get("projects").and_then(Value::as_object)
        .and_then(|p| p.iter().find(|(k, _)| folded(k) == here).map(|(_, v)| v))
        .and_then(|p| p.get("mcpServers"));
    url_of(mine).or_else(|| url_of(global.get("mcpServers")))
}

/// The nearest folder at or above `dir` with a `.git` (a folder, or a
/// worktree's file).
fn repo_root(dir: &Path) -> Option<String> {
    let mut at = Some(dir);
    while let Some(d) = at {
        if d.join(".git").exists() {
            return Some(folded(&d.to_string_lossy()));
        }
        at = d.parent();
    }
    None
}

/// The model a session started in `cwd` with no model named runs on, when
/// the settings say (`model` in the project's local settings, its settings,
/// then the user's); None leaves it to the account's default.
pub fn settings_model(cwd: &str) -> Option<String> {
    let dir = Path::new(cwd);
    [dir.join(".claude").join("settings.local.json"), dir.join(".claude").join("settings.json"),
     crate::paths::claude_home().join("settings.json")]
        .iter()
        .find_map(|p| read_json(p).get("model").and_then(Value::as_str).filter(|m| !m.is_empty()).map(str::to_string))
}

/// The dialogs a session started in `cwd` in permission mode `mode` will
/// stop at first, from what is on disk now.
pub fn for_start(cwd: &str, mode: Option<&str>) -> Vec<Hint> {
    if cwd.is_empty() {
        return Vec::new();
    }
    check(cwd, mode, &read(cwd))
}

/// [`for_start`], kept ten seconds: the session list asks for each session
/// waiting at its terminal on every refresh, and ~/.claude.json is large.
pub fn for_start_cached(cwd: &str, mode: Option<&str>) -> Vec<Hint> {
    use crate::locks::LockExt;
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    type Cache = Mutex<HashMap<(String, Option<String>), (Instant, Vec<Hint>)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let k = (cwd.to_string(), mode.map(str::to_string));
    if let Some((at, h)) = cache.lk().get(&k) {
        if at.elapsed() < Duration::from_secs(10) {
            return h.clone();
        }
    }
    let got = for_start(cwd, mode);
    let mut all = cache.lk();
    all.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(10));
    all.insert(k, (Instant::now(), got.clone()));
    got
}

/// The project entries of ~/.claude.json for `cwd` and its parents,
/// nearest first.
fn entries<'a>(seen: &'a Seen, cwd: &str) -> Vec<(String, &'a Map<String, Value>)> {
    let Some(projects) = seen.global.get("projects").and_then(Value::as_object) else {
        return Vec::new();
    };
    let by: Vec<(String, &Map<String, Value>)> = projects
        .iter()
        .filter_map(|(k, v)| v.as_object().map(|o| (folded(k), o)))
        .collect();
    let mut out = Vec::new();
    let mut at = folded(cwd);
    loop {
        if let Some((k, o)) = by.iter().find(|(k, _)| *k == at) {
            out.push((k.clone(), *o));
        }
        match at.rfind('/') {
            Some(0) if at.len() > 1 => at = "/".into(),
            Some(i) if i > 0 => at.truncate(i),
            _ => break,
        }
    }
    out
}

fn setting<'a>(seen: &'a Seen, key: &str) -> Option<&'a Value> {
    seen.settings.iter().rev().find_map(|s| s.get(key))
}

fn names(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

/// `@path` imports in CLAUDE.md text that point outside folder `cwd`.
pub fn external_imports(text: &str, cwd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        for word in line.split_whitespace() {
            let Some(path) = word.strip_prefix('@') else { continue };
            let path = path.trim_end_matches([',', '.', ';', ')', '`']);
            if path.is_empty() || path.contains("://") {
                continue;
            }
            let outside = path.starts_with('~')
                || path.starts_with("../")
                || path.starts_with("..\\")
                || path.starts_with('/')
                || path.as_bytes().get(1) == Some(&b':');
            let inside_abs = (path.starts_with('/') || path.as_bytes().get(1) == Some(&b':'))
                && folded(path).starts_with(&(folded(cwd) + "/"));
            if outside && !inside_abs {
                out.push(path.to_string());
            }
        }
    }
    out
}

/// What a session in `cwd` and `mode` will be asked first, from `seen`.
pub fn check(cwd: &str, mode: Option<&str>, seen: &Seen) -> Vec<Hint> {
    let mut out = Vec::new();
    let found = entries(seen, cwd);
    let own = found.first().filter(|(k, _)| *k == folded(cwd)).map(|(_, o)| *o);
    let flag = |o: Option<&Map<String, Value>>, k: &str| o.and_then(|o| o.get(k)).and_then(Value::as_bool) == Some(true);
    // Trust a parent folder was given carries into a plain folder below it,
    // but not into a git repository: there only the repository's own folders
    // count (seen live 2026-12-08: a new repo under a trusted Desktop asked,
    // a plain folder there did not).
    let within = |k: &str| match &seen.repo_root {
        Some(root) => k == root.as_str() || k.starts_with(&format!("{root}/")),
        None => true,
    };
    let trusted = found.iter().any(|(k, o)| within(k) && flag(Some(o), "hasTrustDialogAccepted"));
    if !trusted {
        let home = folded(cwd) == seen.home;
        out.push(Hint {
            kind: "trust",
            text: if home {
                "Claude Code asks whether you trust your home folder every time a session starts there: answer it in the session's terminal (its default answer, No, ends the session).".into()
            } else {
                "Claude Code has not been told to trust this folder: it asks in the session's terminal before anything else (its default answer, No, ends the session).".into()
            },
        });
    }
    if !seen.mcp_servers.is_empty() && setting(seen, "enableAllProjectMcpServers").and_then(Value::as_bool) != Some(true)
        && !flag(own, "enableAllProjectMcpServers")
    {
        let mut known = names(own.and_then(|o| o.get("enabledMcpjsonServers")));
        known.extend(names(own.and_then(|o| o.get("disabledMcpjsonServers"))));
        known.extend(names(setting(seen, "enabledMcpjsonServers")));
        known.extend(names(setting(seen, "disabledMcpjsonServers")));
        let new: Vec<&String> = seen.mcp_servers.iter().filter(|s| !known.contains(s)).collect();
        if !new.is_empty() {
            let list = new.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ");
            out.push(Hint {
                kind: "mcp",
                text: format!("This project's .mcp.json has MCP servers Claude Code has not been told to use ({list}): it asks about them in the session's terminal."),
            });
        }
    }
    if !flag(own, "hasClaudeMdExternalIncludesApproved") && !flag(own, "hasClaudeMdExternalIncludesWarningShown") {
        let imports: Vec<String> = seen.claude_md.iter().flat_map(|t| external_imports(t, cwd)).collect();
        if let Some(first) = imports.first() {
            out.push(Hint {
                kind: "imports",
                text: format!("CLAUDE.md here imports files from outside the project ({first}{}): Claude Code asks whether to allow that in the session's terminal.",
                              if imports.len() > 1 { format!(" and {} more", imports.len() - 1) } else { String::new() }),
            });
        }
    }
    let user_flag = |k: &str| seen.settings.first().and_then(|s| s.get(k)).and_then(Value::as_bool) == Some(true);
    match mode {
        Some("bypassPermissions") if !user_flag("skipDangerousModePermissionPrompt") => out.push(Hint {
            kind: "bypass",
            text: "Bypass permissions has not been accepted on this machine: Claude Code shows its warning in the session's terminal, to accept once.".into(),
        }),
        Some("auto") if !user_flag("skipAutoPermissionPrompt") => out.push(Hint {
            kind: "auto",
            text: "Auto mode may ask once, in the session's terminal, to confirm you want it.".into(),
        }),
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(global: Value) -> Seen {
        Seen {global: global.as_object().unwrap().clone(), settings: vec![Map::new()], home: folded("C:/Users/me"),
              ..Default::default()}
    }

    #[test]
    fn trust_is_a_folder_or_any_parent_saying_so() {
        let s = seen(json!({"projects": {"C:/w": {"hasTrustDialogAccepted": true},
                                         "D:/x": {"hasTrustDialogAccepted": false}}}));
        assert!(check("C:/w", None, &s).is_empty());
        assert!(check("C:\\w\\proj\\sub", None, &s).is_empty(), "a parent's trust covers a plain folder");
        if cfg!(windows) {
            assert!(check("C:\\W\\proj\\sub", None, &s).is_empty(), "case is folded on Windows");
        }
        // Not a git repository below it: only the repository's own folders count.
        let mut r = seen(json!({"projects": {"C:/w": {"hasTrustDialogAccepted": true}}}));
        r.repo_root = Some(folded("C:/w/repo"));
        assert_eq!(check("C:/w/repo", None, &r)[0].kind, "trust");
        assert_eq!(check("C:/w/repo/src", None, &r)[0].kind, "trust");
        let mut r2 = seen(json!({"projects": {"C:/w/repo": {"hasTrustDialogAccepted": true}}}));
        r2.repo_root = Some(folded("C:/w/repo"));
        assert!(check("C:/w/repo/src", None, &r2).is_empty(), "the repository's own trust covers its folders");
        assert_eq!(check("D:/x", None, &s)[0].kind, "trust");
        assert_eq!(check("E:/new", None, &s)[0].kind, "trust");
        let home = check("C:/Users/me", None, &s);
        assert!(home[0].text.contains("home folder"), "{home:?}");
    }

    #[test]
    fn new_mcp_servers_are_the_ones_not_yet_enabled_or_disabled() {
        let mut s = seen(json!({"projects": {"C:/w": {"hasTrustDialogAccepted": true,
                                                       "enabledMcpjsonServers": ["a"], "disabledMcpjsonServers": ["b"]}}}));
        s.mcp_servers = vec!["a".into(), "b".into()];
        assert!(check("C:/w", None, &s).is_empty());
        s.mcp_servers.push("c".into());
        let h = check("C:/w", None, &s);
        assert_eq!(h.len(), 1);
        assert!(h[0].text.contains("(c)"), "{h:?}");
        // Settings can enable them all.
        s.settings.push(json!({"enableAllProjectMcpServers": true}).as_object().unwrap().clone());
        assert!(check("C:/w", None, &s).is_empty());
    }

    #[test]
    fn claude_md_imports_from_outside_are_asked_about_once() {
        assert_eq!(external_imports("See @~/notes.md and @docs/a.md.\n```\n@/etc/x\n```", "C:/w"), ["~/notes.md"]);
        assert_eq!(external_imports("@../shared/rules.md", "C:/w"), ["../shared/rules.md"]);
        assert!(external_imports("@C:/w/inside.md and mail@example.com", "C:/w").is_empty());
        let mut s = seen(json!({"projects": {"C:/w": {"hasTrustDialogAccepted": true}}}));
        s.claude_md = vec!["@~/rules.md".into()];
        assert_eq!(check("C:/w", None, &s)[0].kind, "imports");
        let mut s = seen(json!({"projects": {"C:/w": {"hasTrustDialogAccepted": true,
                                                       "hasClaudeMdExternalIncludesWarningShown": true}}}));
        s.claude_md = vec!["@~/rules.md".into()];
        assert!(check("C:/w", None, &s).is_empty(), "answered once already");
    }

    #[test]
    fn bypass_and_auto_ask_until_accepted_in_user_settings() {
        let mut s = seen(json!({"projects": {"C:/w": {"hasTrustDialogAccepted": true}}}));
        assert_eq!(check("C:/w", Some("bypassPermissions"), &s)[0].kind, "bypass");
        assert_eq!(check("C:/w", Some("auto"), &s)[0].kind, "auto");
        assert!(check("C:/w", Some("acceptEdits"), &s).is_empty());
        s.settings[0] = json!({"skipDangerousModePermissionPrompt": true, "skipAutoPermissionPrompt": true})
            .as_object().unwrap().clone();
        assert!(check("C:/w", Some("bypassPermissions"), &s).is_empty());
        assert!(check("C:/w", Some("auto"), &s).is_empty());
    }
}
