//! The git process layer: finding the real git past Git for Windows' wrapper,
//! running it bounded in time (and, for big output, in size), and saying
//! why it failed. What the output means is `changes`.

use std::process::Command;
use std::time::Duration;

use crate::activity::splitlines;

const TIMEOUT: f64 = 20.0;

/// What runs as `git`: the program and what to add to its environment.
///
/// Git for Windows puts `cmd\git.exe` on PATH, a wrapper that starts the real
/// `<arch>\bin\git.exe` and waits for it. Windows 11 25H2 (win32kfull
/// 10.0.26100.9974) leaks the token of any process that starts a console
/// program and is still running when it attaches to its console: freed only
/// by a reboot, ~2.5 KB each, ~14 MB/h at the dispatcher's git rate
/// (reported to Microsoft 2026-11-24). So the wrapper is skipped and the
/// real git run with what the wrapper would have given it: its `bin` and
/// `usr\bin` ahead on PATH (for sh, ssh, credential helpers), MSYSTEM and
/// PLINK_PROTOCOL. The same leak is why [`current_branch`] reads HEAD
/// rather than run git on every poll, and why [`prefer_real_git`] is given
/// to programs that run git themselves (gh).
pub(crate) fn git_command() -> Command {
    match found_real_git() {
        Some(real) => {
            let mut c = Command::new(&real.exe);
            real_git_env(&mut c, &real);
            c
        }
        None => Command::new("git"),
    }
}

/// For a program that runs git itself: the real git first on its PATH, with
/// the environment the wrapper would give it, so its git calls skip the
/// wrapper too. Nothing changes where PATH already finds the real git.
pub fn prefer_real_git(c: &mut Command) {
    if let Some(real) = found_real_git() {
        real_git_env(c, &real);
    }
}

fn found_real_git() -> Option<RealGit> {
    let found = crate::launch::which_real("git").map(std::path::PathBuf::from)?;
    real_git(&found)
}

fn real_git_env(c: &mut Command, real: &RealGit) {
    let mut path = std::ffi::OsString::from(real.bin.as_os_str());
    path.push(";");
    path.push(real.usr_bin.as_os_str());
    if let Some(p) = std::env::var_os("PATH") {
        path.push(";");
        path.push(p);
    }
    c.env("PATH", path);
    if std::env::var_os("MSYSTEM").is_none() {
        c.env("MSYSTEM", real.msystem);
    }
    if std::env::var_os("PLINK_PROTOCOL").is_none() {
        c.env("PLINK_PROTOCOL", "ssh");
    }
}

#[derive(Debug, PartialEq)]
struct RealGit {
    exe: std::path::PathBuf,
    bin: std::path::PathBuf,
    usr_bin: std::path::PathBuf,
    msystem: &'static str,
}

/// The git behind Git for Windows' `<top>\cmd\git.exe` wrapper, if `found`
/// is that wrapper and the real one is where an install puts it.
fn real_git(found: &std::path::Path) -> Option<RealGit> {
    if !cfg!(windows) || !found.file_name()?.to_str()?.eq_ignore_ascii_case("git.exe") {
        return None;
    }
    let cmd = found.parent()?;
    if !cmd.file_name()?.to_str()?.eq_ignore_ascii_case("cmd") {
        return None;
    }
    let top = cmd.parent()?;
    for (dir, msystem) in [("mingw64", "MINGW64"), ("clangarm64", "CLANGARM64"), ("mingw32", "MINGW32")] {
        let bin = top.join(dir).join("bin");
        let exe = bin.join("git.exe");
        if exe.is_file() {
            return Some(RealGit { exe, bin, usr_bin: top.join("usr").join("bin"), msystem });
        }
    }
    None
}

/// stdout of `git -C cwd args`; Err(message) as changes.git raises it.
pub fn git(cwd: &str, args: &[&str], check: bool) -> Result<String, String> {
    let mut cmd = git_command();
    // Paths as they are, not octal-quoted ("\303\251.txt"): status and
    // numstat are matched by name.
    cmd.args(["-c", "core.quotepath=false"]).arg("-C").arg(cwd).args(args);
    let o = match crate::proc::run_timeout(&mut cmd, Duration::from_secs_f64(TIMEOUT)) {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err("git is not on PATH".into())
        }
        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
            return Err(format!("git {} took longer than {}s", args[0], TIMEOUT))
        }
        Err(e) => return Err(e.to_string()),
    };
    let status = o.status;
    let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
    if check && !status.success() {
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        return Err(git_failure(crate::pyish::strip(&stderr), args[0]));
    }
    Ok(stdout)
}

/// [`git`] for a command whose output may be huge: at most `cap` bytes of
/// stdout are kept; past that git is ended (and what was read is returned).
pub(crate) fn git_capped(cwd: &str, args: &[&str], cap: usize) -> Result<String, String> {
    use std::io::Read;
    use std::process::Stdio;
    let mut cmd = git_command();
    cmd.args(["-c", "core.quotepath=false"]).arg("-C").arg(cwd).args(args);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let (mut child, job) = match crate::proc::Job::spawn(&mut cmd) {
        Ok(x) => x,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err("git is not on PATH".into()),
        Err(e) => return Err(e.to_string()),
    };
    let stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(r) = stdout {
            let _ = r.take(cap as u64 + 1).read_to_end(&mut b);
        }
        b
    });
    let stderr = child.stderr.take();
    let errs = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(mut r) = stderr {
            let _ = r.read_to_end(&mut b);
        }
        b
    });
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if reader.is_finished() => {
                // The reader stops at the cap: it has had all it keeps.
                break None;
            }
            Ok(None) if started.elapsed() < Duration::from_secs_f64(TIMEOUT) => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Ok(None) => {
                job.kill(&mut child);
                return Err(format!("git {} took longer than {}s", args[0], TIMEOUT));
            }
            Err(e) => {
                job.kill(&mut child);
                return Err(e.to_string());
            }
        }
    };
    job.kill(&mut child);
    let mut out = reader.join().unwrap_or_default();
    out.truncate(cap);
    if status.is_some_and(|s| !s.success()) {
        let stderr = String::from_utf8_lossy(&errs.join().unwrap_or_default()).into_owned();
        return Err(git_failure(crate::pyish::strip(&stderr), args[0]));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// Pure: what to say when git fails, from its stderr. git's refusal of a
/// repository it takes to be another account's ends on its own advice (the
/// `git config --global --add safe.directory` line), which alone read as
/// nonsense, so the whole of it is said.
pub(crate) fn git_failure(stderr: &str, what: &str) -> String {
    let lines: Vec<&str> = splitlines(stderr).into_iter().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.iter().any(|l| l.contains("detected dubious ownership")) {
        let at = lines
            .iter()
            .find_map(|l| l.split_once("repository at '").and_then(|(_, r)| r.strip_suffix('\'')))
            .unwrap_or("this folder");
        let fix = lines.iter().find(|l| l.starts_with("git config ") && l.contains("safe.directory"));
        return format!(
            "git refuses {at}: it belongs to another account, and git works only in repositories it trusts{}",
            fix.map(|f| format!(" - if you trust it, run: {f}")).unwrap_or_default()
        );
    }
    match lines.last() {
        Some(last) => last.to_string(),
        None => format!("git {what} failed"),
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("imp-head-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(windows)]
    #[test]
    fn the_wrapper_is_passed_over_for_the_git_it_starts() {
        let top = scratch("gfw");
        for p in ["cmd", "mingw64/bin", "usr/bin"] {
            std::fs::create_dir_all(top.join(p)).unwrap();
        }
        std::fs::write(top.join("cmd/git.exe"), "").unwrap();
        assert_eq!(real_git(&top.join("cmd/git.exe")), None, "no real git beside it yet");
        std::fs::write(top.join("mingw64/bin/git.exe"), "").unwrap();
        let real = real_git(&top.join("cmd").join("GIT.EXE")).unwrap();
        assert_eq!(real.exe, top.join("mingw64").join("bin").join("git.exe"));
        assert_eq!(real.usr_bin, top.join("usr").join("bin"));
        assert_eq!(real.msystem, "MINGW64");
        // The real one found first on PATH, or any other git, is run as found.
        assert_eq!(real_git(&top.join("mingw64/bin/git.exe")), None);
        assert_eq!(real_git(&top.join("cmd/gitk.exe")), None);
        let _ = std::fs::remove_dir_all(&top);
    }

    /// Through the real install: git run this way still finds sh (an alias
    /// with `!` needs it), as it does through the wrapper.
    #[cfg(windows)]
    #[test]
    fn the_real_git_keeps_what_the_wrapper_gave_it() {
        let Some(found) = crate::launch::which("git") else { return };
        if real_git(std::path::Path::new(&found)).is_none() {
            return; // PATH finds the real git already (a Git Bash shell)
        }
        let out = git(".", &["-c", "alias.e=!echo $MSYSTEM", "e"], true).unwrap();
        assert!(out.trim().starts_with("MINGW") || out.trim().starts_with("CLANG"), "{out:?}");
    }
}
