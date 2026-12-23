//! `imperatorium remote add | remove | check [HOST]`: onboarding another
//! machine reached over SSH (setup_machine.py's `remote`), with the binary
//! instead of Python.
//!
//! The dispatcher already pushes the binary to a host (`remote::Deploy`),
//! holds its tunnel and reads its sessions through it, so `add` only has to
//! probe the host, make sure the binary is there, point the host's Claude
//! Code hooks at it, and write the host into config.json. Nothing runs on
//! the host but `sh` and the binary: no python3, no reader venv.

use std::io::{IsTerminal, Write};

use serde_json::{json, Map, Value};

use crate::cli::{parse, Args, Spec};
use crate::pyish::{json_dumps, json_dumps_indent, truthy};
use crate::remote;

const MIN_REMOTE_CLAUDE: (u32, u32, u32) = (2, 1, 224);
const CLAUDE_INSTALL: &str = "curl -fsSL https://claude.ai/install.sh | bash";
const BIN_REL: &str = ".claude/imperatorium/bin/imperatorium";

/// One round trip that answers everything `remote add` needs to know.
/// `claude` is looked for by absolute path because a non-interactive SSH
/// session on Ubuntu never reaches the PATH line in .bashrc.
const PROBE: &str = r#"printf 'home=%s\n' "$HOME"
printf 'user=%s\n' "$(id -un 2>/dev/null || id -u 2>/dev/null)"
for c in "$(command -v claude 2>/dev/null)" "$HOME/.local/bin/claude" "$HOME/.claude/local/claude" /usr/local/bin/claude /opt/homebrew/bin/claude; do
  if [ -n "$c" ] && [ -x "$c" ]; then printf 'claude=%s\n' "$c"; printf 'version=%s\n' "$("$c" --version 2>/dev/null </dev/null | head -n 1)"; break; fi
done
if [ -x "$HOME/.claude/imperatorium/bin/imperatorium" ]; then echo binary=ok; fi
if [ -d "$HOME/.claude/ccontrol" ] && [ ! -e "$HOME/.claude/imperatorium" ]; then echo legacy=ok; fi
if [ -f "$HOME/.claude/settings.json" ] && grep -q 'imperatorium/bin/imperatorium' "$HOME/.claude/settings.json"; then echo hooks=ok; fi
if [ -f "$HOME/.claude/settings.json" ] && grep -q 'imperatorium/cc_hook.py' "$HOME/.claude/settings.json"; then echo pyhooks=ok; fi
true"#;

const SPEC: Spec = Spec {
    valued: &[("", "label"), ("", "container"), ("", "ssh"), ("", "user")],
    flags: &[("", "no-tunnel"), ("", "install-claude"), ("", "no-restart"), ("y", "yes"), ("", "purge"), ("", "json")],
};

type Sink = Box<dyn FnMut(&str)>;

thread_local! {
    /// Where `say` writes on this thread: stdout, or (for an add the
    /// Settings window started) that job's log.
    static SINK: std::cell::RefCell<Option<Sink>> = const { std::cell::RefCell::new(None) };
}

fn say(s: impl AsRef<str>) {
    let s = s.as_ref();
    let captured = SINK.with(|k| match k.borrow_mut().as_mut() {
        Some(f) => {
            f(s);
            true
        }
        None => false,
    });
    if !captured {
        println!("{s}");
        let _ = std::io::stdout().flush();
    }
}

/// Run `f` with every `say` on this thread going to `sink` instead of stdout.
fn captured<T>(sink: Sink, f: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            SINK.with(|k| *k.borrow_mut() = None);
        }
    }
    SINK.with(|k| *k.borrow_mut() = Some(sink));
    let _reset = Reset;
    f()
}

/// A host as the Settings window may name one: an ~/.ssh/config alias or
/// `user@host[:port]`-ish, never something ssh would read as an option.
pub fn check_host_name(host: &str) -> Result<(), String> {
    let host = host.trim();
    if host.is_empty() {
        return Err("name the machine: user@host or an ~/.ssh/config alias".into());
    }
    if host.len() > 253 {
        return Err("that name is too long".into());
    }
    if host.starts_with('-') {
        return Err("a host name cannot start with '-'".into());
    }
    if let Some(c) = host.chars().find(|c| !(c.is_ascii_alphanumeric() || "._-@:[]".contains(*c))) {
        return Err(format!("{c:?} cannot be in a host name: use user@host or an ~/.ssh/config alias"));
    }
    Ok(())
}

fn step(title: &str) {
    say(format!("\n== {title}"));
}

fn ver_text(v: (u32, u32, u32)) -> String {
    format!("{}.{}.{}", v.0, v.1, v.2)
}

// -- what the probe says -----------------------------------------------------------

#[derive(Debug, Default, PartialEq)]
pub struct Facts {
    pub home: String,
    /// Who the commands ran as (`id -un`).
    pub user: String,
    pub claude: Option<String>,
    pub version: Option<(u32, u32, u32)>,
    /// The binary is on the host.
    pub binary: bool,
    /// ~/.claude/ccontrol from before the rename, with no ~/.claude/imperatorium.
    pub legacy: bool,
    /// settings.json runs our binary.
    pub hooks: bool,
    /// settings.json still runs the Python hook script.
    pub pyhooks: bool,
}

use crate::install::parse_version;

pub fn parse_probe(text: &str) -> Facts {
    let mut f = Facts::default();
    let mut seen: Vec<&str> = Vec::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        if seen.contains(&key) {
            continue; // the first answer to a key wins, as setdefault
        }
        let value = value.trim();
        match key {
            "home" => f.home = value.to_string(),
            "user" => f.user = value.to_string(),
            "claude" => f.claude = Some(value.to_string()),
            "version" => f.version = parse_version(value),
            "binary" => f.binary = true,
            "legacy" => f.legacy = true,
            "hooks" => f.hooks = true,
            "pyhooks" => f.pyhooks = true,
            _ => continue,
        }
        seen.push(key);
    }
    f
}

/// One ssh call, or what went wrong in a line.
fn ssh(host: &str, cmd: &str, input: Option<Vec<u8>>, timeout: f64) -> Result<String, String> {
    let done = remote::run(host, cmd, input, timeout)?;
    if done.code != 0 {
        let said = String::from_utf8_lossy(&done.stderr).trim().to_string();
        return Err(if said.is_empty() { format!("ssh exited {}", done.code) } else { said });
    }
    Ok(String::from_utf8_lossy(&done.stdout).into_owned())
}

fn probe(host: &str) -> Result<Facts, String> {
    // The script goes in on stdin (`sh -s`): a multi-line command line is not
    // something every ssh wrapper passes through.
    ssh(host, "sh -s", Some(PROBE.as_bytes().to_vec()), 30.0).map(|out| parse_probe(&out))
}

// -- config.json -----------------------------------------------------------------------

fn host_name(h: &Value) -> Option<String> {
    match h {
        Value::String(s) => Some(s.clone()),
        other => other.get("name").and_then(Value::as_str).map(str::to_string),
    }
}

/// `$HOME/.local/bin/claude` rather than `/home/me/...`, as config.json writes it.
pub fn home_relative(path: &str, home: &str) -> String {
    let h = home.trim_end_matches('/');
    if !home.is_empty() && (path == home || path.starts_with(&format!("{h}/"))) {
        return format!("$HOME{}", &path[h.len()..]);
    }
    path.to_string()
}

/// The config.json entry for a host.
pub fn host_entry(name: &str, claude: Option<&str>, label: Option<&str>, tunnel: bool) -> Value {
    let mut e = Map::new();
    e.insert("name".into(), json!(name));
    e.insert("claude".into(), json!(claude.filter(|c| !c.is_empty()).unwrap_or(remote::DEFAULT_CLAUDE)));
    if let Some(l) = label.filter(|l| !l.is_empty() && *l != name) {
        e.insert("label".into(), json!(l));
    }
    if tunnel {
        e.insert("tunnel".into(), json!(true));
    }
    Value::Object(e)
}

/// `cfg` with `entry` added, or replacing the host of the same name. Keeps
/// any keys the existing entry had that this one does not set (python,
/// ports, a tunnel's own port numbers...).
pub fn upsert_host(cfg: &Value, entry: &Value) -> (Value, &'static str) {
    // Owned pieces, put back at the end: what is not an object (or an
    // array) is replaced by an empty one, with nothing to unwrap.
    let mut root = cfg.as_object().cloned().unwrap_or_default();
    let mut block = root.get("remote").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut hosts = block.get("hosts").and_then(Value::as_array).cloned().unwrap_or_default();
    block.insert("enabled".into(), json!(true));
    let name = host_name(entry);
    let mut status = "added";
    for slot in hosts.iter_mut() {
        let old = match &*slot {
            Value::String(s) => json!({"name": s}),
            other => other.clone(),
        };
        if host_name(&old) == name {
            let mut merged = old.as_object().cloned().unwrap_or_default();
            for (k, v) in entry.as_object().cloned().unwrap_or_default() {
                // Ports the user wrote down stay when the new entry just says `true`.
                if k == "tunnel" && v == json!(true) && merged.get("tunnel").is_some_and(|t| t.is_object() && truthy(Some(t))) {
                    continue;
                }
                merged.insert(k, v);
            }
            if !truthy(entry.get("tunnel")) {
                merged.shift_remove("tunnel");
            }
            *slot = Value::Object(merged);
            status = "replaced";
            break;
        }
    }
    if status == "added" {
        hosts.push(entry.clone());
    }
    block.insert("hosts".into(), Value::Array(hosts));
    root.insert("remote".into(), Value::Object(block));
    (Value::Object(root), status)
}

pub fn remove_host(cfg: &Value, name: &str) -> (Value, bool) {
    let mut cfg = cfg.clone();
    let mut changed = false;
    if let Some(hosts) = cfg.get_mut("remote").and_then(|r| r.get_mut("hosts")).and_then(Value::as_array_mut) {
        let before = hosts.len();
        hosts.retain(|h| host_name(h).as_deref() != Some(name));
        changed = hosts.len() != before;
    }
    (cfg, changed)
}

fn config_path(home: Option<&str>) -> std::path::PathBuf {
    crate::paths::config_home(home).join("config.json")
}

fn load_config(home: Option<&str>) -> Result<Option<Value>, String> {
    match std::fs::read_to_string(config_path(home)) {
        Ok(t) => serde_json::from_str(&t).map(Some).map_err(|e| format!("{} is not valid JSON ({e})", config_path(home).display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", config_path(home).display())),
    }
}

/// Written atomically, keeping a copy of what it replaced.
fn save_config(home: Option<&str>, cfg: &Value) -> Result<(), String> {
    let path = config_path(home);
    if path.exists() {
        let _ = std::fs::copy(&path, path.with_extension("json.bak"));
    }
    crate::paths::write_atomic(&path, (json_dumps_indent(cfg, 2) + "\n").as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    say("   updated config.json (previous copy: config.json.bak)");
    Ok(())
}

// -- questions ---------------------------------------------------------------------------

/// A yes/no question. `assume_yes` (or no terminal to ask on) takes the default.
fn ask(question: &str, default: bool, assume_yes: bool) -> bool {
    if assume_yes || !std::io::stdin().is_terminal() {
        return default;
    }
    loop {
        print!("   {question} [{}] ", if default { "Y/n" } else { "y/N" });
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).unwrap_or(0) == 0 {
            return default;
        }
        match line.trim().to_lowercase().as_str() {
            "" => return default,
            "y" | "yes" => return true,
            "n" | "no" => return false,
            _ => {}
        }
    }
}

fn public_key() -> Option<std::path::PathBuf> {
    let dir = crate::paths::user_home().join(".ssh");
    ["id_ed25519.pub", "id_ecdsa.pub", "id_rsa.pub"].iter().map(|n| dir.join(n)).find(|p| p.exists())
}

/// Walk through key-based SSH login. True if it may work now.
fn offer_key_login(host: &str, yes: bool) -> bool {
    if yes || !std::io::stdin().is_terminal() {
        say("   set up key login first, then run this again:");
        say("     ssh-keygen -t ed25519         (if you have no key)");
        say(format!("     ssh-copy-id {host}                (or append ~/.ssh/id_ed25519.pub to its"));
        say("                                    ~/.ssh/authorized_keys by hand)");
        return false;
    }
    let mut key = public_key();
    if key.is_none() {
        if !ask("You have no SSH key. Create one now (ssh-keygen -t ed25519)?", true, yes) {
            return false;
        }
        let target = crate::paths::user_home().join(".ssh").join("id_ed25519");
        let _ = std::process::Command::new("ssh-keygen").args(["-t", "ed25519", "-f"]).arg(&target).status();
        key = public_key();
    }
    let Some(key) = key else { return false };
    if !ask(&format!("Copy {} to {host}? You will be asked for its password once", key.display()), true, yes) {
        return false;
    }
    let Ok(pubkey) = std::fs::read_to_string(&key) else { return false };
    let pubkey = pubkey.trim().to_string();
    // ssh-copy-id does not exist on Windows; this is what it does.
    let script = format!(
        "umask 077; mkdir -p ~/.ssh && touch ~/.ssh/authorized_keys && (grep -qxF {q} ~/.ssh/authorized_keys || cat >> ~/.ssh/authorized_keys)",
        q = remote::sh_quote(&pubkey)
    );
    let program = remote::ssh_program();
    let child = std::process::Command::new(program)
        .args(["-o", "StrictHostKeyChecking=accept-new", host, &script])
        .stdin(std::process::Stdio::piped())
        .spawn();
    if let Ok(mut c) = child {
        if let Some(mut sin) = c.stdin.take() {
            let _ = sin.write_all(format!("{pubkey}\n").as_bytes());
        }
        let _ = c.wait();
    }
    true
}

// -- the hooks on the host ---------------------------------------------------------------

/// The same reporting hooks as here, on the host, pointing at the binary the
/// dispatcher keeps there. False (having said why) if it could not.
fn install_remote_hooks(host: &str, home: &str, uninstall: bool) -> bool {
    match remote_hooks(host, home, uninstall) {
        Ok(()) => true,
        Err(e) => {
            say(format!("   {e}"));
            false
        }
    }
}

fn remote_hooks(host: &str, home: &str, uninstall: bool) -> Result<(), String> {
    if !home.starts_with('/') {
        return Err(format!("{host}: could not read $HOME (got {home:?})"));
    }
    let path = format!("{home}/.claude/settings.json");
    let raw = ssh(host, &format!("cat {} 2>/dev/null || true", remote::sh_quote(&path)), None, 60.0).map_err(|e| format!("{host}: {e}"))?;
    let mut settings = if raw.trim().is_empty() {
        Map::new()
    } else {
        match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Object(o)) => o,
            Ok(_) => Map::new(),
            Err(e) => return Err(format!("{host}:{path} is not valid JSON ({e}). Fix it by hand first.")),
        }
    };
    let binary = format!("{home}/{BIN_REL}");
    if !uninstall {
        let there = ssh(host, &format!("[ -x {} ] && echo yes || true", remote::sh_quote(&binary)), None, 60.0).map_err(|e| format!("{host}: {e}"))?;
        if there.trim() != "yes" {
            return Err(format!("{host}: {binary} is not there yet. The dispatcher puts it there on first use; to do it now: imperatorium remote add {host}"));
        }
    }
    let mut changes = crate::claude_settings::apply_remote_hooks(&mut settings, uninstall, &binary);
    if !uninstall && remote::via_of(host).container.is_some() {
        // A container's hooks come back through a one-way relay that answers
        // only /hook: a parked permission request could never reach the
        // window, so its sessions ask in their own terminal.
        crate::claude_settings::drop_permission_hook(&mut settings, &mut changes);
    }
    say(format!("settings : {host}:{path}"));
    say(format!("hooks    : {binary} hook"));
    if changes.is_empty() {
        say("  (nothing to do)");
    }
    for c in &changes {
        say(format!("  {c}"));
    }
    let stamp = crate::claude_settings::stamp();
    let body = (json_dumps_indent(&Value::Object(settings), 2) + "\n").into_bytes();
    let q = remote::sh_quote(&path);
    let write = format!(
        "mkdir -p {d}; [ -f {q} ] && cp {q} {q}.imperatorium-{stamp}.bak; cat > {q}.imperatorium.tmp && mv {q}.imperatorium.tmp {q}",
        d = remote::sh_quote(&format!("{home}/.claude")),
    );
    ssh(host, &write, Some(body), 60.0).map_err(|e| format!("{host}: {e}"))?;
    say(format!("backup   : {path}.imperatorium-{stamp}.bak (if there was a file)"));
    say("written. Restart a session there for the hooks to take effect.");
    Ok(())
}

fn restart_dispatcher(yes: bool, no_restart: bool, home: Option<&str>) {
    let svc = crate::service::Service::new("Imperatorium".into(), std::env::current_exe().unwrap_or_default(), crate::paths::config_home(home), vec![]);
    if no_restart || !svc.is_installed("Dispatcher") {
        say("   restart the dispatcher yourself so it picks up the change");
        return;
    }
    if ask("Restart the dispatcher now so it picks this up?", true, yes) {
        crate::cli::restart_dispatcher(home);
    }
}

// -- add, remove, check ---------------------------------------------------------------------

/// What `remote add` is asked to do. The window's add is `yes` (no
/// questions: each takes its default) with `restart: None` (the window
/// offers the restart itself).
pub struct AddOpts {
    pub label: Option<String>,
    pub tunnel: bool,
    pub install_claude: bool,
    pub yes: bool,
    /// Some(false): --no-restart. None: say nothing of a restart.
    pub restart: Option<bool>,
    /// A container to add under the entry's name; None: an SSH machine by
    /// that name, or the entry config.json already has.
    pub route: Option<Route>,
}

impl AddOpts {
    fn of(a: &Args) -> AddOpts {
        AddOpts {
            label: a.opt("label").map(str::to_string),
            tunnel: !a.flag("no-tunnel"),
            install_claude: a.flag("install-claude"),
            yes: a.flag("yes"),
            restart: Some(!a.flag("no-restart")),
            route: a.opt("container").map(|c| Route {
                ssh: a.opt("ssh").map(str::to_string),
                container: c.to_string(),
                user: a.opt("user").map(str::to_string),
            }),
        }
    }
}

/// A container to reach: on this computer (`ssh` None) or on an SSH host,
/// with the user its commands run as (None: the image's default user).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Route {
    pub ssh: Option<String>,
    pub container: String,
    pub user: Option<String>,
}

impl Route {
    /// Empty strings are absent, as the window sends them.
    pub fn new(ssh: Option<&str>, container: &str, user: Option<&str>) -> Route {
        let some = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        Route { ssh: some(ssh), container: container.trim().to_string(), user: some(user) }
    }

    pub fn check(&self) -> Result<(), String> {
        if self.container.is_empty() {
            return Err("name the container".into());
        }
        remote::unsafe_route(self.ssh.as_deref(), Some(&self.container), "docker", self.user.as_deref())
    }

    fn via(&self) -> remote::Via {
        // A container here runs this computer's docker, as parse_entry has it.
        let docker = if self.ssh.is_none() { remote::local_docker() } else { "docker".into() };
        remote::Via { ssh: self.ssh.clone(), container: Some(self.container.clone()), docker, user: self.user.clone() }
    }
}

/// Where an entry's container runs ("this computer" or the SSH host).
fn place_of(via: &remote::Via) -> String {
    via.ssh.clone().unwrap_or_else(|| "this computer".into())
}

fn configured_entry(cfg: &Value, name: &str) -> Option<Value> {
    cfg.get("remote")?
        .get("hosts")?
        .as_array()?
        .iter()
        .map(|h| match h {
            Value::String(s) => json!({"name": s}),
            o => o.clone(),
        })
        .find(|h| host_name(h).as_deref() == Some(name))
}

/// The SSH destination of a config entry, as argv_for reaches it: a
/// container's "ssh" (None: on this computer); a machine's "ssh", else its
/// own name ("ssh": false with no container is the name itself).
fn entry_ssh(e: &Value) -> Option<String> {
    let container = e.get("container").is_some_and(|c| truthy(Some(c)));
    match e.get("ssh") {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        _ if container => None,
        _ => host_name(e),
    }
}

/// The names a Test or an Add is using: routes are looked up by name
/// (remote::via_of), so two at once under one name could reach each
/// other's container. Held from prepare_route to the end of the operation.
fn names_in_use() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static IN_USE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    IN_USE.get_or_init(Default::default)
}

#[derive(Debug)]
pub struct NameInUse(String);

impl Drop for NameInUse {
    fn drop(&mut self) {
        names_in_use().lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

/// How `host` is reached for an add, a test or a remove, set as the route
/// of that name: its config.json entry read exactly as the poller reads it
/// (`remote.enabled` or not; an entry the poller leaves out is refused with
/// why), else `route` for a container not added yet (refused when the name
/// is another entry's), else plain SSH to that name. Also the configured
/// host (its validated claude program), if there is one.
fn prepare_route(host: &str, route: Option<&Route>, home: Option<&str>) -> Result<(NameInUse, Option<remote::Host>), String> {
    let guard = {
        let mut names = names_in_use().lock().unwrap_or_else(|e| e.into_inner());
        if !names.insert(host.to_string()) {
            return Err(format!("{host} is being tested or added already: wait for that to finish"));
        }
        NameInUse(host.to_string())
    };
    let cfg = load_config(home)?.unwrap_or(json!({}));
    let configured = configured_entry(&cfg, host);
    let parsed = match &configured {
        Some(e) => remote::parse_entry(e).map_err(|(n, why)| format!("{n} in config.json cannot be used: {why}"))?,
        None => None,
    };
    match (route, parsed.clone()) {
        (Some(r), parsed) => {
            r.check()?;
            let mut via = r.via();
            if let Some(e) = &configured {
                let same = e.get("container").and_then(Value::as_str) == Some(r.container.as_str()) && entry_ssh(e) == r.ssh;
                if !same {
                    return Err(format!("{host} is already in config.json as another machine or container: give this one another name"));
                }
                // The same container again: its own docker program stays.
                if let Some((_, v)) = parsed {
                    via.docker = v.docker;
                }
            }
            remote::set_via(host, via);
        }
        (None, Some((_, via))) => remote::set_via(host, via),
        (None, None) => remote::set_via(host, remote::Via { ssh: Some(host.to_string()), container: None, docker: "docker".into(), user: None }),
    }
    Ok((guard, parsed.map(|(h, _)| h)))
}

/// The SSH machines config.json has (not its containers): where to look
/// for more containers. (destination, label)
pub fn ssh_places(cfg: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for e in cfg.get("remote").and_then(|r| r.get("hosts")).and_then(Value::as_array).into_iter().flatten() {
        let e = match e {
            Value::String(s) => json!({"name": s}),
            o => o.clone(),
        };
        if e.get("container").is_some_and(|c| truthy(Some(c))) {
            continue;
        }
        if let Some(dest) = entry_ssh(&e).filter(|d| check_host_name(d).is_ok()) {
            if !out.iter().any(|(d, _)| *d == dest) {
                let label = e.get("label").and_then(Value::as_str).filter(|l| !l.is_empty()).map(str::to_string).unwrap_or_else(|| dest.clone());
                out.push((dest, label));
            }
        }
    }
    out
}

/// The config.json entry that already reaches `container` where it runs.
pub fn configured_container(cfg: &Value, ssh: Option<&str>, container: &str) -> Option<String> {
    cfg.get("remote")?.get("hosts")?.as_array()?.iter().find_map(|e| {
        (e.get("container").and_then(Value::as_str) == Some(container) && entry_ssh(e).as_deref() == ssh).then(|| host_name(e)).flatten()
    })
}

/// A name for a container's entry that config.json does not have yet: its
/// dev container folder's name (or its own), then with where it runs.
pub fn suggest_name(cfg: &Value, taken: &[String], found: &remote::Found, ssh: Option<&str>) -> String {
    let clean = |s: &str| -> String {
        let t: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c.to_ascii_lowercase() } else { '-' }).collect();
        t.trim_matches(|c| c == '-' || c == '.').to_string()
    };
    let folder = found.folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("");
    // Bounded, so a suffix still fits check_host_name's limit.
    let cut = |s: String| -> String { s.chars().take(60).collect::<String>().trim_end_matches(['-', '.']).to_string() };
    let base = cut(Some(clean(folder)).filter(|s| !s.is_empty()).unwrap_or_else(|| clean(&found.name)));
    let base = if base.is_empty() { "container".to_string() } else { base };
    let free = |n: &str| configured_entry(cfg, n).is_none() && !taken.iter().any(|t| t == n);
    let mut tries = vec![base.clone()];
    if let Some(s) = ssh {
        tries.push(format!("{base}-{}", cut(clean(s.rsplit('@').next().unwrap_or(s)))));
    }
    if let Some(n) = tries.into_iter().find(|n| free(n)) {
        return n;
    }
    (2..).map(|i| format!("{base}-{i}")).find(|n| free(n)).unwrap_or(base)
}

/// Why a container's shell could not be reached, from `docker inspect`
/// where it runs: not running, not there, or no docker.
fn container_trouble(via: &remote::Via) -> Option<String> {
    let c = via.container.as_deref()?;
    let place = place_of(via);
    Some(match remote::inspect(via.ssh.as_deref(), &via.docker, c) {
        Ok(i) if i.state == "running" => return None,
        Ok(i) => format!("{c} on {place} is {}: start it (open its folder in VS Code, or `docker start {c}`)", i.state),
        Err(e) if e.contains("No such") || e.contains("no such") => {
            format!("there is no container {c} on {place}: it was removed, or rebuilt under another name - find it again in Settings > Remotes and Containers")
        }
        Err(e) => e,
    })
}

fn remote_add(host: &str, opts: &AddOpts, home: Option<&str>) -> i32 {
    let yes = opts.yes;
    say(format!("Imperatorium - onboarding {host}"));
    // A host already in config.json may name another ssh destination or a container.
    let _name = match prepare_route(host, opts.route.as_ref(), home) {
        Ok((name, _)) => name,
        Err(e) => {
            say(format!("   {e}"));
            return 1;
        }
    };
    let via = remote::via_of(host);
    let container = via.container.clone();

    let mut facts = if let Some(c) = &container {
        step(&format!("1/5 The container {c} on {}", place_of(&via)));
        match probe(host) {
            Ok(f) => f,
            Err(err) => {
                say(format!("   cannot run a shell in it: {}", container_trouble(&via).unwrap_or(err)));
                return 1;
            }
        }
    } else {
        step("1/5 SSH");
        match probe(host) {
            Ok(f) => f,
            Err(err) => {
                say(format!("   cannot log in without a password: {err}"));
                let again = if offer_key_login(host, yes) { probe(host) } else { Err(err.clone()) };
                match again {
                    Ok(f) => f,
                    Err(err) => {
                        say(format!("   still cannot reach {host}: {err}"));
                        return 1;
                    }
                }
            }
        }
    };
    match &container {
        Some(c) => say(format!("   ok  {c}, as {}, home {}", if facts.user.is_empty() { "?" } else { &facts.user }, facts.home)),
        None => say(format!("   ok  {host}, home {}", facts.home)),
    }
    if facts.legacy {
        // Set up before the rename: the folder moves across.
        match ssh(host, "mv ~/.claude/ccontrol ~/.claude/imperatorium", None, 60.0) {
            Ok(_) => say("   moved ~/.claude/ccontrol to ~/.claude/imperatorium"),
            Err(e) => say(format!("   could not move ~/.claude/ccontrol: {e}")),
        }
        facts = match probe(host) {
            Ok(f) => f,
            Err(e) => {
                say(format!("   cannot reach {host}: {e}"));
                return 1;
            }
        };
    }

    step(&format!("2/5 Claude Code on {host}"));
    let mut ver = facts.version;
    if facts.claude.is_none() || ver.is_none_or(|v| v < MIN_REMOTE_CLAUDE) {
        match ver {
            Some(v) => say(format!("   Claude Code {} is older than {}", ver_text(v), ver_text(MIN_REMOTE_CLAUDE))),
            None => say("   Claude Code is not installed"),
        }
        if opts.install_claude || ask(&format!("Install/update it there with the official installer ({CLAUDE_INSTALL})?"), false, yes) {
            if let Err(e) = ssh(host, CLAUDE_INSTALL, None, 600.0) {
                let tail: String = e.chars().rev().take(400).collect::<Vec<_>>().into_iter().rev().collect();
                say(format!("   the installer failed: {tail}"));
                return 1;
            }
            if let Ok(f) = probe(host) {
                facts = f;
            }
            ver = facts.version;
        }
        match ver {
            Some(v) if v >= MIN_REMOTE_CLAUDE && facts.claude.is_some() => {}
            _ => {
                say(format!("   install it there, then run this again:  ssh {host} '{CLAUDE_INSTALL}'"));
                return 1;
            }
        }
        say(format!("   log in once on {host} if you have not:  ssh -t {host} {}   (then /login)", facts.claude.clone().unwrap_or_default()));
    }
    let claude = facts.claude.clone().unwrap_or_default();
    say(format!("   ok  {} at {claude}", ver.map(ver_text).unwrap_or_default()));

    step(&format!("3/5 The binary on {host}"));
    match remote::Deploy::new(host).ensure() {
        Ok(()) => say(format!("   ok  ~/{BIN_REL} matches this machine's build")),
        Err(e) => {
            say(format!("   {e}"));
            say("   the dispatcher pushes the host's build of imperatorium (a static Linux binary): put one beside this");
            say("   program under targets/<triple>/imperatorium, or point IMPERATORIUM_REMOTE_BUILDS at a folder of them");
            return 1;
        }
    }

    let tunnel = opts.tunnel;
    step(&format!("4/5 Reporting hooks on {host}"));
    if tunnel {
        if !install_remote_hooks(host, &facts.home, false) {
            return 1;
        }
    } else {
        say("   skipped (--no-tunnel): the host is polled, but prompts can only start new sessions");
    }

    step("5/5 config.json");
    let cfg = match load_config(home) {
        Ok(Some(c)) => c,
        Ok(None) => {
            say(format!("   no config.json yet in {} - run `imperatorium install` first", crate::paths::config_home(home).display()));
            return 1;
        }
        Err(e) => {
            say(format!("   {e}"));
            return 1;
        }
    };
    let mut entry = host_entry(host, Some(&home_relative(&claude, &facts.home)), opts.label.as_deref(), tunnel);
    if let (Some(r), Some(o)) = (&opts.route, entry.as_object_mut()) {
        o.insert("ssh".into(), r.ssh.clone().map_or(json!(false), |s| json!(s)));
        o.insert("container".into(), json!(r.container));
        if let Some(u) = &r.user {
            o.insert("user".into(), json!(u));
        }
    }
    let (mut cfg, how) = upsert_host(&cfg, &entry);
    if opts.route.as_ref().is_some_and(|r| r.user.is_none()) {
        // Set up as the image's default user: a user from before goes.
        for h in cfg.pointer_mut("/remote/hosts").and_then(Value::as_array_mut).into_iter().flatten() {
            if host_name(h).as_deref() == Some(host) {
                if let Some(o) = h.as_object_mut() {
                    o.shift_remove("user");
                }
            }
        }
    }
    if let Err(e) = save_config(home, &cfg) {
        say(format!("   {e}"));
        return 1;
    }
    say(format!("   {how} {}", json_dumps(&entry, true)));
    if let Some(restart) = opts.restart {
        restart_dispatcher(yes, !restart, home);
    }

    say(format!("\nDone. {host}'s sessions show in the window within ~20s of the dispatcher starting."));
    if tunnel {
        say("Sessions already running there report in on their next turn; restart them to be sure.");
        if container.is_some() {
            say("Their permission requests are answered in their own terminal: a container's reports come back one way.");
        }
    }
    0
}

fn remote_remove(host: &str, a: &Args, home: Option<&str>) -> i32 {
    let yes = a.flag("yes");
    let _name = match prepare_route(host, None, home) {
        Ok((name, _)) => name,
        Err(e) => {
            say(format!("   {e}"));
            return 1;
        }
    };
    step(&format!("Hooks on {host}"));
    match probe(host) {
        Ok(f) => {
            install_remote_hooks(host, &f.home, true);
        }
        Err(e) => say(format!("   cannot reach {host}: {e}")),
    }
    if a.flag("purge") || ask(&format!("Also delete ~/.claude/imperatorium (the binary) on {host}?"), false, yes) {
        match ssh(host, "rm -rf ~/.claude/imperatorium ~/.claude/ccontrol", None, 60.0) {
            Ok(_) => say("   removed ~/.claude/imperatorium"),
            Err(e) => say(format!("   could not remove it: {e}")),
        }
    }
    step("config.json");
    match load_config(home) {
        Ok(Some(cfg)) => {
            let (cfg, changed) = remove_host(&cfg, host);
            if changed {
                if let Err(e) = save_config(home, &cfg) {
                    say(format!("   {e}"));
                    return 1;
                }
                restart_dispatcher(yes, a.flag("no-restart"), home);
            } else {
                say(format!("   {host} was not in config.json"));
            }
        }
        Ok(None) => {}
        Err(e) => say(format!("   {e}")),
    }
    0
}

/// The rows of `remote check` for one probed host: (mark, what, detail).
pub fn check_rows(facts: &Facts, tunnel: bool) -> Vec<(&'static str, &'static str, String)> {
    let claude_ok = facts.version.is_some_and(|v| v >= MIN_REMOTE_CLAUDE);
    let hooks_ok = facts.hooks || !tunnel;
    vec![
        ("ok ", "ssh", "key login works".to_string()),
        (
            if claude_ok { "ok " } else { "MISSING" },
            "claude",
            facts.version.map(|v| format!("{} at {}", ver_text(v), facts.claude.clone().unwrap_or_default())).unwrap_or_else(|| "not found".into()),
        ),
        (
            if facts.binary { "ok " } else { "-- " },
            "binary",
            if facts.binary { "installed".to_string() } else { "not there yet - the dispatcher puts it there on first use".to_string() },
        ),
        (
            if hooks_ok { "ok " } else { "MISSING" },
            "hooks",
            if facts.hooks && facts.pyhooks {
                // Both: the old ones fail ("python3: command not found")
                // where the host has no python3 (2026-11-21 reports).
                "installed, but the Python hook script is still there too - `remote add` takes it out".to_string()
            } else if facts.hooks {
                "installed".to_string()
            } else if facts.pyhooks {
                "the Python hook script - `remote add` moves them to the binary".to_string()
            } else if tunnel {
                "not installed".to_string()
            } else {
                "not used (no tunnel)".to_string()
            },
        ),
    ]
}

fn remote_check(hosts: &[Value], home: Option<&str>) -> i32 {
    if hosts.is_empty() {
        say("   no hosts in config.json. Add one:  imperatorium remote add HOST");
        return 0;
    }
    let mut bad = 0;
    for entry in hosts {
        let Some(name) = host_name(entry) else { continue };
        step(&name);
        let tunnel = entry.is_object() && truthy(entry.get("tunnel"));
        let got = test_host(&name, tunnel, None, home);
        if let Some(e) = got.get("error").filter(|_| got.get("rows").is_none()).and_then(Value::as_str) {
            say(format!("   MISSING  {e}"));
            bad += 1;
            continue;
        }
        for r in got["rows"].as_array().into_iter().flatten() {
            let mark = r["mark"].as_str().unwrap_or("");
            say(format!("   {mark:<8} {:<12} {}", r["what"].as_str().unwrap_or(""), r["detail"].as_str().unwrap_or("")));
            if mark == "MISSING" {
                bad += 1;
            }
        }
    }
    if bad > 0 {
        say("\nFix a host with:  imperatorium remote add HOST");
    }
    i32::from(bad > 0)
}

// -- for the Settings window -------------------------------------------------------

/// ssh's words for a login that was refused, as opposed to a host that
/// did not answer: a key would fix the first, not the second.
pub fn is_auth_failure(err: &str) -> bool {
    ["Permission denied", "Too many authentication failures", "no matching host key", "Authentication failed"]
        .iter()
        .any(|w| err.contains(w))
}

/// The Settings window's key setup, the part that needs no password: this
/// machine's public key, made first (ed25519, no passphrase) if there is
/// none. Ok((path, made)) or what went wrong. Never overwrites a key.
pub fn ensure_key() -> Result<(std::path::PathBuf, bool), String> {
    if let Some(k) = public_key() {
        return Ok((k, false));
    }
    let dir = crate::paths::user_home().join(".ssh");
    let target = dir.join("id_ed25519");
    if target.exists() {
        return Err(format!("{} is there without its .pub: make the public half with  ssh-keygen -y -f \"{}\" > \"{}.pub\"", target.display(), target.display(), target.display()));
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let out = std::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&target)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("cannot run ssh-keygen: {e}"))?;
    match public_key() {
        Some(k) if out.status.success() => Ok((k, true)),
        _ => Err(format!("ssh-keygen failed: {}", String::from_utf8_lossy(&out.stderr).trim())),
    }
}

/// The one command that puts `key` on `host`, asking its password once: what
/// `remote add` does at a terminal. Windows has no ssh-copy-id; `type` reads
/// the file in both cmd and PowerShell.
pub fn copy_key_command(host: &str, key: &std::path::Path) -> String {
    if cfg!(windows) {
        format!("type \"{}\" | ssh {host} \"umask 077; mkdir -p ~/.ssh && cat >> ~/.ssh/authorized_keys\"", key.display())
    } else {
        format!("ssh-copy-id -i \"{}\" {host}", key.display())
    }
}

/// The Settings window's Test: one probe of `host`, as `remote check` rows.
/// `ok` is false if anything is MISSING (a WARN row says what to look at,
/// and sets `warn`); a host that does not answer is one MISSING ssh row
/// with ssh's own words. A container is first looked at from where it runs
/// (is it running, its dev container user, its network), and every place
/// that answers is asked for its sessions as the dispatcher polls them.
/// `route`: a container not in config.json yet, tested under `host`.
pub fn test_host(host: &str, tunnel: bool, route: Option<&Route>, home: Option<&str>) -> Value {
    let row = |mark: &str, what: &str, detail: &str| json!({"mark": mark.trim(), "what": what, "detail": detail});
    let (_name, configured) = match prepare_route(host, route, home) {
        Ok(got) => got,
        Err(e) => return json!({"ok": false, "error": e}),
    };
    let via = remote::via_of(host);
    let cfg = load_config(home).ok().flatten().unwrap_or(json!({}));
    let mut rows: Vec<Value> = Vec::new();
    let mut inspected = None;
    if let Some(c) = &via.container {
        let place = place_of(&via);
        let shown = json!({"name": c, "on": place, "user": via.user});
        match remote::inspect(via.ssh.as_deref(), &via.docker, c) {
            Err(e) => {
                let auth = is_auth_failure(&e);
                let ssh_down = via.ssh.is_some() && (auth || e.starts_with("cannot reach"));
                let (what, hint) = if ssh_down {
                    ("ssh", if auth {
                        format!("{place} refused the login: Imperatorium logs in with an SSH key, never a password. Set up key login on {place} first.")
                    } else {
                        format!("{place} did not answer: check that it is on and that `ssh {place}` works from a terminal here.")
                    })
                } else {
                    ("container", container_trouble(&via).unwrap_or_else(|| e.clone()))
                };
                return json!({"ok": false, "reachable": false, "auth": false, "host": host, "error": e, "container": shown,
                              "rows": [row("MISSING", what, &e)], "hint": hint});
            }
            Ok(i) if i.state != "running" => {
                let said = format!("{c} is {}", if i.state.is_empty() { "not running" } else { &i.state });
                return json!({"ok": false, "reachable": false, "auth": false, "host": host, "container": shown,
                              "rows": [row("MISSING", "container", &said)], "hint": container_trouble(&via).unwrap_or(said.clone())});
            }
            Ok(i) => {
                rows.push(row("ok", "container", &format!("{c} is running on {place}")));
                inspected = Some(i);
            }
        }
    }
    let probed = probe(host);
    if let (Err(e), true) = (&probed, via.container.is_some()) {
        rows.push(row("MISSING", "shell", &format!("cannot run a shell in it: {e}")));
        return json!({"ok": false, "reachable": false, "auth": false, "host": host, "error": e, "rows": rows,
                      "hint": "Docker reaches the container but `sh` did not run in it as that user: check the user, and that the image has a shell."});
    }
    match probed {
        Err(e) => {
            let auth = is_auth_failure(&e);
            let hint = if auth {
                "The host refused the login: Imperatorium logs in with an SSH key, never a password. Set up key login below.".to_string()
            } else {
                format!("The host did not answer: check that it is on and that `ssh {host}` works from a terminal here.")
            };
            json!({"ok": false, "reachable": false, "auth": auth, "host": host, "error": e,
                   "rows": [row("MISSING", "ssh", &e)], "hint": hint})
        }
        Ok(f) => {
            let mut checks = check_rows(&f, tunnel);
            if via.container.is_some() {
                let who = if f.user.is_empty() { "?" } else { f.user.as_str() };
                checks[0] = ("ok ", "user", format!("commands run as {who}, home {}", f.home));
            }
            rows.extend(checks.iter().map(|(m, w, d)| row(m, w, d)));
            if let Some(i) = &inspected {
                rows.extend(container_warnings(i, &f, &via, &cfg, host, tunnel).iter().map(|(w, d)| row("WARN", w, d)));
            }
            // What the dispatcher will see: its own `claude agents` call,
            // with the claude program as the poller reads config.json (or,
            // for one not added yet, as `remote add` would write it).
            let claude = match &configured {
                Some(h) => Some(Ok(h.claude.clone())),
                None => f.claude.as_ref().map(|c| {
                    let c = home_relative(c, &f.home);
                    remote::plain_program(&c, "the claude program").map(|()| c)
                }),
            };
            if let Some(Err(e)) = &claude {
                rows.push(row("MISSING", "sessions", e));
            }
            if let Some(Ok(claude)) = claude {
                let probe_host = remote::Host { name: host.to_string(), claude, label: host.to_string(), tunnel: None };
                match remote::agents(&probe_host) {
                    Ok(list) => {
                        let n = list.len();
                        let detail = match n {
                            0 if via.container.is_some() => "none running as this user - if sessions are running in it, check the user".to_string(),
                            0 => "none running".to_string(),
                            1 => "1 listed".to_string(),
                            n => format!("{n} listed"),
                        };
                        rows.push(row("ok", "sessions", &detail));
                    }
                    Err(e) => rows.push(row("MISSING", "sessions", &format!("`claude agents` failed: {e}"))),
                }
            }
            let ok = rows.iter().all(|r| r["mark"] != "MISSING");
            let warn = rows.iter().any(|r| r["mark"] == "WARN");
            json!({"ok": ok, "warn": warn, "reachable": true, "host": host, "home": f.home, "user": f.user, "rows": rows})
        }
    }
}

/// What may go wrong with a running container that the probe cannot see.
fn container_warnings(i: &remote::Inspected, f: &Facts, via: &remote::Via, cfg: &Value, host: &str, tunnel: bool) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(ru) = i.remote_user.as_deref().filter(|ru| !f.user.is_empty() && *ru != f.user) {
        out.push(("user", format!(
            "VS Code's terminals and sessions in it run as {ru}, but these commands ran as {}: set the user to {ru}, or its sessions will not be listed", f.user)));
    }
    if i.network == "host" && tunnel {
        // Its hooks post to 127.0.0.1:8792, which on host networking is the
        // host's: a tunnel landing there (or a dispatcher, on this computer)
        // holds it. Only with its own reports on (the relay listens there).
        let place = place_of(via);
        let lands_on_8792 = |t: &Value| match t.get("remote_port") {
            Some(p) if truthy(Some(p)) => p.as_u64().or_else(|| p.as_str().and_then(|s| s.parse().ok())) == Some(u64::from(remote::DEFAULT_REMOTE_HOOK_PORT)),
            _ => true,
        };
        let tunnel_there = cfg
            .get("remote")
            .and_then(|r| r.get("hosts"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|e| {
                e.is_object() && host_name(e).as_deref() != Some(host) && e.get("tunnel").is_some_and(|t| truthy(Some(t)) && lands_on_8792(t))
                    && !e.get("container").is_some_and(|c| truthy(Some(c))) && entry_ssh(e) == via.ssh && via.ssh.is_some()
            });
        if tunnel_there || (via.ssh.is_none() && cfg!(target_os = "linux")) {
            out.push(("network", format!(
                "it uses host networking, so its hooks' port 127.0.0.1:8792 is {place}'s, where {} already listens: its sessions' reports would not arrive as this container's. Run it on a bridge network (VS Code's default)",
                if via.ssh.is_some() { "the tunnel" } else { "the dispatcher" })));
        }
    }
    out
}

/// The Settings window's Add: `remote add` with no questions (each takes
/// its default; Claude Code is installed only with `install_claude`, as
/// --install-claude; nothing restarts), every line it would print going to
/// `line`. True if the host was written to config.json.
pub fn add_for_window(host: &str, label: Option<&str>, tunnel: bool, install_claude: bool, route: Option<Route>, home: Option<&str>, line: impl FnMut(&str) + 'static) -> bool {
    let opts = AddOpts {
        label: label.map(str::trim).filter(|l| !l.is_empty()).map(str::to_string),
        tunnel,
        install_claude,
        yes: true,
        restart: None,
        route,
    };
    captured(Box::new(line), || remote_add(host.trim(), &opts, home)) == 0
}

pub fn main(args: &[String], home: Option<&str>) -> i32 {
    let a = match parse(args, &SPEC) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("usage: imperatorium remote add|remove|check [HOST] [options]\nimperatorium remote: error: {e}");
            return 2;
        }
    };
    let home = a.opt("home").or(home);
    let action = a.pos.first().map(String::as_str).unwrap_or("check");
    let host = a.pos.get(1).map(String::as_str);
    if let Some(Err(e)) = host.filter(|_| action != "remove").map(check_host_name) {
        say(format!("imperatorium remote: {e}"));
        return 2;
    }
    match action {
        "check" => {
            let cfg = load_config(home).ok().flatten().unwrap_or(json!({}));
            remote::load_hosts(&cfg);
            let mut hosts = cfg.get("remote").and_then(|r| r.get("hosts")).and_then(Value::as_array).cloned().unwrap_or_default();
            if let Some(h) = host {
                hosts.retain(|x| host_name(x).as_deref() == Some(h));
                if hosts.is_empty() {
                    hosts = vec![json!(h)];
                }
            }
            remote_check(&hosts, home)
        }
        "add" | "remove" => match host {
            Some(h) if action == "add" => remote_add(h, &AddOpts::of(&a), home),
            Some(h) => remote_remove(h, &a, home),
            None => {
                say(format!("usage: imperatorium remote {action} HOST   (user@host or an ~/.ssh/config alias)"));
                2
            }
        },
        _ => {
            say("usage: imperatorium remote add|remove|check [HOST]");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_probe_is_read() {
        let f = parse_probe("home=/home/me\nclaude=/home/me/.local/bin/claude\nversion=2.1.300 (Claude Code)\nbinary=ok\nhooks=ok\nhome=/other\nnoise\n");
        assert_eq!(f.home, "/home/me");
        assert_eq!(f.claude.as_deref(), Some("/home/me/.local/bin/claude"));
        assert_eq!(f.version, Some((2, 1, 300)));
        assert!(f.binary && f.hooks && !f.legacy && !f.pyhooks);
        assert_eq!(parse_probe("home=/h\nversion=\n").version, None);
        assert_eq!(parse_probe(""), Facts::default());
    }

    #[test]
    fn claude_is_written_home_relative() {
        assert_eq!(home_relative("/home/me/.local/bin/claude", "/home/me"), "$HOME/.local/bin/claude");
        assert_eq!(home_relative("/usr/local/bin/claude", "/home/me"), "/usr/local/bin/claude");
        assert_eq!(home_relative("/home/me2/claude", "/home/me"), "/home/me2/claude");
        assert_eq!(home_relative("/x", ""), "/x");
    }

    #[test]
    fn entries_follow_the_python_shape() {
        assert_eq!(json_dumps(&host_entry("h", Some("$HOME/.local/bin/claude"), None, true), true), r#"{"name": "h", "claude": "$HOME/.local/bin/claude", "tunnel": true}"#);
        assert_eq!(json_dumps(&host_entry("h", None, Some("Box"), false), true), r#"{"name": "h", "claude": "$HOME/.local/bin/claude", "label": "Box"}"#);
        // A label equal to the name is no label.
        assert_eq!(host_entry("h", Some("c"), Some("h"), false).get("label"), None);
    }

    #[test]
    fn a_host_is_added_replaced_and_removed() {
        let cfg = json!({"roots": ["/p"]});
        let (cfg, how) = upsert_host(&cfg, &host_entry("a", Some("c"), None, true));
        assert_eq!(how, "added");
        assert_eq!(cfg["remote"]["enabled"], json!(true));
        assert_eq!(cfg["roots"], json!(["/p"]));
        let (cfg, _) = upsert_host(&cfg, &host_entry("b", Some("c"), None, false));
        assert_eq!(cfg["remote"]["hosts"].as_array().unwrap().len(), 2);
        // Replacing keeps what the entry does not set, and a tunnel's own ports.
        let mut cfg = cfg;
        cfg["remote"]["hosts"][0] = json!({"name": "a", "claude": "old", "python": "python3.11", "tunnel": {"local_port": 9001}});
        let (cfg, how) = upsert_host(&cfg, &host_entry("a", Some("new"), Some("A"), true));
        assert_eq!(how, "replaced");
        assert_eq!(cfg["remote"]["hosts"][0], json!({"name": "a", "claude": "new", "python": "python3.11", "tunnel": {"local_port": 9001}, "label": "A"}));
        // --no-tunnel on an existing host turns its tunnel off.
        let (cfg, _) = upsert_host(&cfg, &host_entry("a", Some("new"), None, false));
        assert!(cfg["remote"]["hosts"][0].get("tunnel").is_none());
        // A host written as a bare string is replaced, too.
        let (cfg, how) = upsert_host(&json!({"remote": {"hosts": ["s"]}}), &host_entry("s", Some("c"), None, true));
        assert_eq!((how, cfg["remote"]["hosts"].as_array().unwrap().len()), ("replaced", 1));
        let (cfg, changed) = remove_host(&cfg, "s");
        assert!(changed && cfg["remote"]["hosts"].as_array().unwrap().is_empty());
        assert!(!remove_host(&cfg, "s").1);
        assert!(!remove_host(&json!({}), "s").1);
    }

    #[test]
    fn where_each_entry_is_reached_and_searched() {
        let cfg = json!({"remote": {"hosts": [
            "plain", {"name": "alias", "ssh": "me@box"}, {"name": "self", "ssh": false},
            {"name": "ctr", "ssh": "me@box", "container": "c1"}, {"name": "local", "container": "c2"},
            {"name": "bad", "ssh": "-oProxyCommand=x"}]}});
        assert_eq!(entry_ssh(&json!({"name": "self", "ssh": false})).as_deref(), Some("self"), "a machine with ssh false is its name");
        assert_eq!(entry_ssh(&json!({"name": "local", "ssh": false, "container": "c"})), None);
        let places: Vec<String> = ssh_places(&cfg).into_iter().map(|(d, _)| d).collect();
        assert_eq!(places, ["plain", "me@box", "self"], "containers are not places, and a bad destination is left out");
        assert_eq!(configured_container(&cfg, Some("me@box"), "c1").as_deref(), Some("ctr"));
        assert_eq!(configured_container(&cfg, None, "c2").as_deref(), Some("local"));
        assert_eq!(configured_container(&cfg, None, "c1"), None, "c1 runs on me@box, not here");
    }

    #[test]
    fn suggested_names_are_free_and_fit() {
        let cfg = json!({"remote": {"hosts": [{"name": "app"}]}});
        let found = |name: &str, folder: &str| remote::Found { name: name.into(), folder: folder.into(), ..Default::default() };
        assert_eq!(suggest_name(&cfg, &[], &found("focused_hopper", "C:\\src\\My App\\"), None), "my-app");
        assert_eq!(suggest_name(&cfg, &[], &found("x", "/src/app"), Some("me@devbox")), "app-devbox");
        assert_eq!(suggest_name(&cfg, &["app-devbox".into()], &found("x", "/src/app"), Some("me@devbox")), "app-2");
        assert_eq!(suggest_name(&cfg, &[], &found("Redis_1", ""), None), "redis_1");
        let long = suggest_name(&cfg, &[], &found("x", &"a".repeat(400)), Some(&"h".repeat(300)));
        assert!(check_host_name(&long).is_ok() && long.len() <= 60, "{long}");
        let long = suggest_name(&json!({"remote": {"hosts": [{"name": "a".repeat(60)}]}}), &[], &found("x", &"a".repeat(400)), Some(&"h".repeat(300)));
        assert!(check_host_name(&long).is_ok(), "{long}");
    }

    #[test]
    fn a_name_is_tested_or_added_once_at_a_time_and_read_as_the_poller_reads_it() {
        let home = std::env::temp_dir().join(format!("imp-route-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("config.json"), json!({"remote": {"enabled": false, "hosts": [
            {"name": "rt-app", "ssh": "devbox", "container": "c1", "user": "vscode", "docker": "podman"},
            {"name": "rt-broken", "claude": "rm -rf /"}]}}).to_string()).unwrap();
        let h = home.to_str();
        // Polling switched off: still the container, not ssh to its name.
        let (held, configured) = prepare_route("rt-app", None, h).unwrap();
        assert_eq!(remote::via_of("rt-app"), remote::Via { ssh: Some("devbox".into()), container: Some("c1".into()), docker: "podman".into(), user: Some("vscode".into()) });
        assert_eq!(configured.unwrap().claude, remote::DEFAULT_CLAUDE);
        assert!(prepare_route("rt-app", None, h).unwrap_err().contains("being tested or added"));
        drop(held);
        // The same container again keeps its docker program; another under its name is refused.
        let same = Route::new(Some("devbox"), "c1", None);
        let (held, _) = prepare_route("rt-app", Some(&same), h).unwrap();
        assert_eq!(remote::via_of("rt-app").docker, "podman");
        drop(held);
        let other = Route::new(Some("devbox"), "c9", None);
        assert!(prepare_route("rt-app", Some(&other), h).unwrap_err().contains("already in config.json"));
        // An entry the poller leaves out is refused with why, not reached some other way.
        assert!(prepare_route("rt-broken", None, h).unwrap_err().contains("claude program"));
        // A name config.json does not have is plain SSH, whatever a test set before.
        let (held, _) = prepare_route("rt-new", Some(&Route::new(None, "c3", None)), h).unwrap();
        drop(held);
        let _ = prepare_route("rt-new", None, h).unwrap();
        assert_eq!(remote::via_of("rt-new").container, None);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn host_networking_warns_only_where_the_port_is_taken() {
        let i = remote::Inspected { state: "running".into(), network: "host".into(), user: String::new(), remote_user: None };
        let f = Facts { user: "vscode".into(), ..Default::default() };
        let via = remote::Via { ssh: Some("devbox".into()), container: Some("c".into()), docker: "docker".into(), user: None };
        let with = |tunnel: Value| json!({"remote": {"hosts": [{"name": "devbox", "tunnel": tunnel}, {"name": "app", "ssh": "devbox", "container": "c"}]}});
        let warns = |cfg: &Value, tunnel: bool| container_warnings(&i, &f, &via, cfg, "app", tunnel).iter().map(|w| w.0).collect::<Vec<_>>();
        assert_eq!(warns(&with(json!(true)), true), ["network"]);
        assert_eq!(warns(&with(json!({"remote_port": 8792})), true), ["network"]);
        assert!(warns(&with(json!({"remote_port": 9000})), true).is_empty(), "a tunnel on another port does not collide");
        assert!(warns(&with(json!(false)), true).is_empty());
        assert!(warns(&with(json!(true)), false).is_empty(), "without its own reports nothing listens there");
        let i2 = remote::Inspected { network: "bridge".into(), remote_user: Some("node".into()), ..i.clone() };
        let got = container_warnings(&i2, &f, &via, &with(json!(true)), "app", true);
        assert_eq!(got.len(), 1);
        assert!(got[0].1.contains("set the user to node"), "{got:?}");
    }

    #[test]
    fn the_hooks_on_a_host_report_and_only_ask() {
        let bin = "/home/me/.claude/imperatorium/bin/imperatorium";
        let mut s: Map<String, Value> = serde_json::from_value(json!({"theme": "dark", "hooks": {
            "Stop": [{"hooks": [{"type": "command", "command": "python3", "args": ["/home/me/.claude/imperatorium/cc_hook.py"]}]},
                     {"hooks": [{"type": "command", "command": "someone-else"}]}]}})).unwrap();
        let changes = crate::claude_settings::apply_remote_hooks(&mut s, false, bin);
        assert!(changes.contains(&"replace Stop".to_string()) && changes.contains(&"add SessionStart".to_string()), "{changes:?}");
        let hooks = s["hooks"].as_object().unwrap();
        // The tool hooks too (2026-12-12): the hosts its calls reach.
        for ev in ["PreToolUse", "PostToolUse", "PostToolUseFailure"] {
            assert_eq!(hooks[ev][0]["hooks"][0]["args"], json!(["hook"]), "{ev}");
        }
        // Its permission requests come to the window here, through the
        // tunnel: no policy there, held until answered.
        let perm = &hooks["PermissionRequest"][0]["hooks"][0];
        assert_eq!(perm["command"], json!(bin));
        assert_eq!(perm["args"], json!(["permission", "--park-only"]));
        assert!(perm["timeout"].as_i64().unwrap() > 86400, "{perm}");
        let stop = hooks["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2, "the stranger's hook stays");
        assert_eq!(stop[1]["hooks"][0]["command"], json!(bin));
        assert_eq!(stop[1]["hooks"][0]["args"], json!(["hook"]));
        assert_eq!(s["theme"], json!("dark"));
        // Taking them away leaves the stranger's.
        crate::claude_settings::apply_remote_hooks(&mut s, true, bin);
        assert_eq!(s["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(s["hooks"].as_object().unwrap().len(), 1, "{:?}", s["hooks"]);
    }

    #[test]
    fn host_names_from_the_window_are_ssh_destinations_not_options() {
        for ok in ["devbox", "me@pi.local", "me@10.0.0.5", "box_2", "me@[fe80::1]"] {
            assert!(check_host_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", "  ", "-oProxyCommand=calc", "a b", "a;b", "a$(x)", "a\nb", "a'b"] {
            assert!(check_host_name(bad).is_err(), "{bad:?}");
        }
        assert!(check_host_name(&"a".repeat(300)).is_err());
    }

    #[test]
    fn a_refused_login_is_told_from_a_host_that_does_not_answer() {
        assert!(is_auth_failure("me@pi: Permission denied (publickey,password)."));
        assert!(is_auth_failure("Received disconnect: Too many authentication failures"));
        assert!(!is_auth_failure("ssh: connect to host pi port 22: Connection timed out"));
        assert!(!is_auth_failure("ssh: Could not resolve hostname pi: No such host is known."));
    }

    #[test]
    fn the_copy_command_names_the_key_and_the_host() {
        let c = copy_key_command("me@pi", std::path::Path::new("/k/id_ed25519.pub"));
        assert!(c.contains("me@pi") && c.contains("id_ed25519.pub"), "{c}");
        if cfg!(windows) {
            assert!(c.starts_with("type ") && c.contains("authorized_keys"), "{c}");
        } else {
            assert!(c.starts_with("ssh-copy-id"), "{c}");
        }
    }

    #[test]
    fn say_goes_to_the_sink_while_captured_and_to_stdout_after() {
        let got = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let g = std::rc::Rc::clone(&got);
        let n = captured(Box::new(move |s: &str| g.borrow_mut().push(s.to_string())), || {
            say("one");
            step("two");
            7
        });
        assert_eq!(n, 7);
        assert_eq!(*got.borrow(), ["one", "\n== two"]);
        say("not captured");
        assert_eq!(got.borrow().len(), 2);
    }

    #[test]
    fn check_rows_say_what_is_missing() {
        let mut f = Facts { home: "/h".into(), claude: Some("/h/c".into()), version: Some((2, 1, 300)), binary: true, hooks: true, ..Facts::default() };
        let marks = |f: &Facts, t| check_rows(f, t).iter().map(|r| r.0).collect::<Vec<_>>();
        assert_eq!(marks(&f, true), ["ok ", "ok ", "ok ", "ok "]);
        f.binary = false;
        f.hooks = false;
        assert_eq!(marks(&f, true), ["ok ", "ok ", "-- ", "MISSING"]);
        assert_eq!(marks(&f, false), ["ok ", "ok ", "-- ", "ok "]);
        assert_eq!(check_rows(&f, false)[3].2, "not used (no tunnel)");
        f.pyhooks = true;
        assert!(check_rows(&f, true)[3].2.contains("Python hook script"));
        f.hooks = true;
        assert!(check_rows(&f, true)[3].2.starts_with("installed, but the Python hook script"), "{:?}", check_rows(&f, true)[3]);
        f.hooks = false;
        f.version = Some((2, 1, 100));
        assert_eq!(marks(&f, true)[1], "MISSING");
        f.version = None;
        assert_eq!(check_rows(&f, true)[1].2, "not found");
    }
}

/// test_rename.py: a host from before the rename is noticed.
#[cfg(test)]
mod core_tests {
    use super::*;

    #[test]
    fn a_host_from_before_the_rename_is_noticed() {
        let f = parse_probe("home=/home/les\nlegacy=ok\n");
        assert!(f.legacy);
        assert_eq!(f.home, "/home/les");
        assert!(!parse_probe("home=/home/les\n").legacy);
    }
}

/// What test_setup.py pinned down for `remote add` that remote_cli's own
/// tests leave open.
#[cfg(test)]
mod setup_cov {
    use super::*;

    #[test]
    fn the_probe_is_one_posix_script_that_does_not_depend_on_path() {
        // A non-interactive ssh session on Ubuntu never reaches the PATH line in .bashrc.
        assert!(PROBE.contains("$HOME/.local/bin/claude"));
        assert!(PROBE.contains("$HOME/.claude/imperatorium/bin/imperatorium"));
        assert!(!PROBE.contains("claude_agent_sdk"), "the Agent SDK is not needed on a host any more");
    }

    #[test]
    fn re_adding_a_host_replaces_it_keeps_its_own_keys_and_does_not_alias() {
        let base = json!({"remote": {"enabled": true, "hosts": [
            "plain",
            {"name": "pi", "claude": "/old", "label": "raspberry", "reader_python": "/x/python", "tunnel": {"local_port": 8801}}]}});
        let (cfg, how) = upsert_host(&base, &host_entry("pi", Some("$HOME/.local/bin/claude"), None, true));
        assert_eq!(how, "replaced");
        let pi = &cfg["remote"]["hosts"][1];
        assert_eq!(pi["claude"], json!("$HOME/.local/bin/claude"));
        assert_eq!(pi["label"], json!("raspberry"));
        assert_eq!(pi["reader_python"], json!("/x/python"));
        assert_eq!(pi["tunnel"], json!({"local_port": 8801}));
        assert_eq!(cfg["remote"]["hosts"][0], json!("plain"));
        assert_eq!(base["remote"]["hosts"][1]["claude"], json!("/old"));
    }

    #[test]
    fn removing_a_host_keeps_the_others_in_order() {
        let base = json!({"remote": {"hosts": ["a", {"name": "b"}, {"name": "c"}]}});
        let (cfg, changed) = remove_host(&base, "b");
        assert!(changed);
        assert_eq!(cfg["remote"]["hosts"], json!(["a", {"name": "c"}]));
        assert!(!remove_host(&cfg, "zzz").1);
        assert!(remove_host(&cfg, "a").1);
    }

    #[test]
    fn a_config_written_by_onboarding_is_read_by_the_dispatcher() {
        let example: Value = serde_json::from_str(include_str!("../../../config.example.json")).unwrap();
        let (cfg, _) = upsert_host(&example, &host_entry("pi.local", Some("$HOME/.local/bin/claude"), Some("pi"), true));
        let hosts = remote::load_hosts(&cfg);
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].label, "pi");
        assert_eq!(hosts[0].name, "pi.local");
        assert_eq!(hosts[0].tunnel.map(|t| t.0), Some(remote::FIRST_TUNNEL_PORT));
    }
}
