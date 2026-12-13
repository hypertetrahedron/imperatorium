use super::*;

/// Where the binary lives on a host. Written in double quotes so the
/// host's shell expands $HOME.
pub const REMOTE_BIN: &str = "\"$HOME/.claude/imperatorium/bin/imperatorium\"";

// -- the binary on the host -----------------------------------------------

/// The target triple a host's `uname -m` needs.
pub fn triple_for(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" | "amd64" => Some("x86_64-unknown-linux-musl"),
        "aarch64" | "arm64" => Some("aarch64-unknown-linux-musl"),
        _ => None,
    }
}

/// The Linux builds a remote host runs, one per `uname -m` (triple_for).
/// Every install carries both, whatever it runs on itself (2026-11-30): most
/// work reaches a Linux machine sooner or later.
pub const HOST_TRIPLES: [&str; 2] = ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl"];

/// Where this machine keeps the build for `triple`: beside the installed
/// exe (`targets/<triple>/imperatorium`), or, run from a cargo target dir,
/// that dir's own cross build; a static Linux build is itself the build for
/// a host like it. IMPERATORIUM_REMOTE_BUILDS overrides them all.
pub fn local_build(triple: &str) -> Option<PathBuf> {
    if let Some(dir) = crate::paths::env_nonempty("IMPERATORIUM_REMOTE_BUILDS") {
        // Only there: a test that empties it must not find a checkout's
        // own cross build instead.
        let p = Path::new(&dir).join(triple).join("imperatorium");
        return p.is_file().then_some(p);
    }
    let exe = std::env::current_exe().ok()?;
    // musl only: a glibc build says the same triple but is not static, and
    // would not run on a host with another glibc.
    let own = cfg!(target_env = "musl") && triple == crate::update::this_triple();
    build_places(&exe, triple, own).into_iter().find(|p| p.is_file())
}

/// Pure: where local_build looks for `triple`'s build, in order, for the
/// binary at `exe` (`own`: it is that build itself).
fn build_places(exe: &Path, triple: &str, own: bool) -> Vec<PathBuf> {
    let mut places = Vec::new();
    if own {
        places.push(exe.to_path_buf());
    }
    if let Some(dir) = exe.parent() {
        places.push(dir.join("targets").join(triple).join("imperatorium"));
        if let Some(target) = dir.parent() {
            places.push(target.join(triple).join("release").join("imperatorium"));
        }
    }
    places
}

pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn hash_word(line: &str) -> Option<String> {
    let w = line.split_whitespace().next()?;
    (w.len() == 64 && w.chars().all(|c| c.is_ascii_hexdigit())).then(|| w.to_ascii_lowercase())
}

/// The sha256 of a local build, by its path, size and modified time.
fn local_hash(path: &Path) -> Result<String, String> {
    type Seen = HashMap<PathBuf, (u64, Option<std::time::SystemTime>, String)>;
    static SEEN: std::sync::OnceLock<Mutex<Seen>> = std::sync::OnceLock::new();
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let stamp = (meta.len(), meta.modified().ok());
    let seen = SEEN.get_or_init(Default::default);
    if let Some((len, at, h)) = seen.lk().get(path) {
        if (*len, *at) == stamp {
            return Ok(h.clone());
        }
    }
    let data = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let h = sha256_hex(&data);
    seen.lk().insert(path.to_path_buf(), (stamp.0, stamp.1, h.clone()));
    Ok(h)
}

/// Puts this binary on one host, once: the host's copy is used while its
/// hash matches the local build, and is replaced when it does not.
pub struct Deploy {
    host: String,
    /// The host's binary hash once checked. Held through a check and a push
    /// (up to minutes): only `ensure` waits on it.
    ready: Mutex<Option<String>>,
    /// Set by `doubt`, taken by the next `ensure`: a failed channel never
    /// waits for a push in progress to say so.
    doubted: std::sync::atomic::AtomicBool,
}

impl Deploy {
    pub fn new(host: &str) -> Self {
        Deploy {
            host: host.into(),
            ready: Mutex::new(None),
            doubted: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Forget the check, so the next use looks again (a channel died).
    pub fn doubt(&self) {
        self.doubted.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// What is known, without waiting: a check or push in progress holds
    /// `ready`, and the fleet's status (taken under its own lock, for every
    /// host) must not stall behind one host's 180 s push.
    pub fn status(&self) -> Value {
        match self.ready.try_lock() {
            Ok(r) if !self.doubted.load(std::sync::atomic::Ordering::SeqCst) => match r.as_ref() {
                Some(h) => json!({"binary": "ok", "sha256": h}),
                None => json!({"binary": null}),
            },
            Ok(_) => json!({"binary": null}),
            Err(std::sync::TryLockError::WouldBlock) => json!({"binary": "checking"}),
            Err(std::sync::TryLockError::Poisoned(e)) => match e.into_inner().as_ref() {
                Some(h) => json!({"binary": "ok", "sha256": h}),
                None => json!({"binary": null}),
            },
        }
    }

    /// Ok once the host has the same binary as this machine's build for it.
    pub fn ensure(&self) -> Result<(), String> {
        let mut ready = self.ready.lk();
        if self.doubted.swap(false, std::sync::atomic::Ordering::SeqCst) {
            *ready = None;
        }
        if ready.is_some() {
            return Ok(());
        }
        let probe = format!(
            "uname -m; sha256sum {REMOTE_BIN} 2>/dev/null || shasum -a 256 {REMOTE_BIN} 2>/dev/null; true"
        );
        let done = run(&self.host, &probe, None, CALL_TIMEOUT)?;
        if done.code != 0 {
            return Err(last_line(&text(&done.stderr), format!("ssh exited {}", done.code)));
        }
        let said = text(&done.stdout);
        let mut lines = said.lines();
        let arch = strip(lines.next().unwrap_or("")).to_string();
        let theirs = lines.find_map(hash_word);
        let triple = triple_for(&arch).ok_or_else(|| format!("no imperatorium build for {arch:?}"))?;
        let path = local_build(triple).ok_or_else(|| {
            format!(
                "no {triple} build of imperatorium on this machine - `imperatorium update` fetches it \
                 (from a checkout, rust/build.ps1 or rust/build.sh builds it)"
            )
        })?;
        // The local build's hash, worked out again only when the file
        // changes: a doubt after every failed channel re-read 10+ MB.
        let ours = local_hash(&path)?;
        if theirs.as_deref() == Some(ours.as_str()) {
            *ready = Some(ours);
            return Ok(());
        }
        let data = std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        // Written beside, then renamed over, so a channel still running
        // the old copy keeps its file and a cut-off push leaves no half
        // binary behind.
        let push = "set -e; d=\"$HOME/.claude/imperatorium/bin\"; mkdir -p \"$d\"; \
                    cat > \"$d/.imperatorium.new\"; chmod 755 \"$d/.imperatorium.new\"; \
                    mv -f \"$d/.imperatorium.new\" \"$d/imperatorium\"; \
                    sha256sum \"$d/imperatorium\" 2>/dev/null || shasum -a 256 \"$d/imperatorium\"";
        let done = run(&self.host, push, Some(data), 180.0)?;
        if done.code != 0 {
            return Err(format!(
                "pushing the binary: {}",
                last_line(&text(&done.stderr), format!("ssh exited {}", done.code))
            ));
        }
        let got = text(&done.stdout).lines().find_map(hash_word);
        if got.as_deref() != Some(ours.as_str()) {
            return Err(format!(
                "pushed the binary, but the host's copy hashes to {}",
                got.unwrap_or_else(|| "nothing".into())
            ));
        }
        eprintln!("remote {}: imperatorium {triple} installed ({})", self.host, &ours[..12]);
        *ready = Some(ours);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_are_looked_for_beside_the_exe_then_in_the_target_dir() {
        let t = "aarch64-unknown-linux-musl";
        let exe = Path::new("/opt/imp/release/imperatorium");
        assert_eq!(
            build_places(exe, t, false),
            vec![
                Path::new("/opt/imp/release/targets").join(t).join("imperatorium"),
                Path::new("/opt/imp").join(t).join("release").join("imperatorium"),
            ]
        );
        // A static Linux build serves a host like it first.
        assert_eq!(build_places(exe, t, true)[0], exe);
        assert_eq!(build_places(exe, t, true).len(), 3);
        for t in HOST_TRIPLES {
            assert!(["x86_64", "aarch64"].iter().any(|a| triple_for(a) == Some(t)));
        }
    }

    #[test]
    fn triples() {
        assert_eq!(triple_for("x86_64"), Some("x86_64-unknown-linux-musl"));
        assert_eq!(triple_for("aarch64"), Some("aarch64-unknown-linux-musl"));
        assert_eq!(triple_for("armv7l"), None);
        assert_eq!(hash_word(&format!("{} /x", "A".repeat(64))), Some("a".repeat(64)));
        assert_eq!(hash_word("nope /x"), None);
    }
}
