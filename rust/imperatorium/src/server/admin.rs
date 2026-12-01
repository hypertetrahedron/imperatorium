//! What the Settings window can now do that only the command line could
//! (2026-11-30, docs/cli-only-tasks.md): stop, start and restart the service
//! and its parts, check and fetch dictation's worker and models, and remove a
//! remote machine. Each runs `imperatorium ...` as a child that outlives
//! this process when it must; the long ones (a download, a host's cleanup
//! over SSH) write their output to a log in the state folder that the window
//! follows (`GET /api/job?kind=`).

use super::*;

/// The service's parts, as `imperatorium start|stop|restart` names them,
/// with their unit names.
const PARTS: [(&str, &str); 3] = [("dispatcher", "Dispatcher"), ("streamdeck", "StreamDeck"), ("hotkey", "Hotkey")];

/// What the window may run as a job, one of each kind at a time.
pub(super) const JOB_KINDS: [&str; 2] = ["voice-fetch", "remote-remove"];

/// One `imperatorium ...` run for the window.
pub(super) struct CliJob {
    id: u64,
    what: String,
    log: PathBuf,
    child: Option<std::process::Child>,
    code: Option<i32>,
}

/// Pure: `start|stop|restart PART` for the service, or why not. The
/// dispatcher is never only started: it is running, it is what asks.
pub(super) fn service_args(op: &str, part: &str) -> Result<Vec<String>, String> {
    if !["start", "stop", "restart"].contains(&op) {
        return Err(format!("{op:?}: start, stop or restart"));
    }
    if !(part == "all" || PARTS.iter().any(|(p, _)| *p == part)) {
        return Err(format!("{part:?}: all, dispatcher, streamdeck or hotkey"));
    }
    if op == "start" && part == "dispatcher" {
        return Err("the dispatcher is running: it is what answers this window".into());
    }
    Ok(vec![op.into(), part.into()])
}

/// Pure: the lines of a job's log as the window shows them. A download's
/// progress rewrites its line with `\r`: only the last state of each.
pub(super) fn log_lines(text: &str, keep: usize) -> Vec<String> {
    let lines: Vec<String> = text
        .lines()
        .map(|l| l.rsplit('\r').find(|p| !p.trim().is_empty()).unwrap_or("").trim_end().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let skip = lines.len().saturating_sub(keep);
    lines[skip..].to_vec()
}

impl Shared {
    fn exe_command(&self, args: &[String], detached: bool) -> std::process::Command {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap_or_default());
        c.args(args);
        if let Some(h) = &self.home {
            c.args(["--home", h]);
        }
        c.stdin(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP, as the update's,
            // when it must outlive the dispatcher it stops or restarts.
            let flags = if detached { 0x0000_0008 | 0x0000_0200 } else { 0 };
            c.creation_flags(flags | crate::proc::CREATE_NO_WINDOW);
        }
        #[cfg(not(windows))]
        let _ = detached;
        c
    }

    /// GET /api/service: each part's unit and its state, and whether this
    /// dispatcher may control them (only the live one the service runs: a
    /// test's or a foreground copy must not stop the machine's real one).
    pub(super) fn service_status(&self) -> Value {
        let svc = crate::service::Service::new(
            "Imperatorium".into(),
            std::env::current_exe().unwrap_or_default(),
            paths::config_home(self.home.as_deref()),
            vec![],
        );
        // status() answers in service::NAMES order, which PARTS follows.
        let states: Vec<(String, String)> = svc.status();
        let parts: Vec<Value> = PARTS
            .iter()
            .enumerate()
            .map(|(i, (part, unit))| {
                let (id, state) = states.get(i).cloned().unwrap_or_default();
                json!({"part": part, "unit": id, "state": state, "installed": svc.is_installed(unit)})
            })
            .collect();
        json!({"ok": true, "parts": parts, "can_control": self.can_restart()})
    }

    /// POST /api/service {op, part}: `imperatorium OP PART`, detached. A stop
    /// or restart of the dispatcher ends this process; the window says so.
    pub(super) fn service_control(&self, p: &Map<String, Value>) -> Value {
        let op = p.get("op").and_then(Value::as_str).unwrap_or("");
        let part = p.get("part").and_then(Value::as_str).unwrap_or("");
        let args = match service_args(op, part) {
            Ok(a) => a,
            Err(e) => return json!({"ok": false, "error": e}),
        };
        if !self.can_restart() {
            return json!({"ok": false, "error": format!(
                "this dispatcher is not the one the service runs: use `imperatorium {op} {part}` in a terminal")});
        }
        let mut c = self.exe_command(&args, true);
        c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        match c.spawn() {
            Ok(_) => json!({"ok": true, "op": op, "part": part}),
            Err(e) => json!({"ok": false, "error": format!("cannot run it: {e}")}),
        }
    }

    /// GET /api/voice/status: the worker and the models the saved settings
    /// want; `devices=1` also asks the worker what it would run on.
    pub(super) fn voice_status(&self, devices: bool) -> Value {
        crate::models::status(self.home.as_deref(), devices)
    }

    /// POST /api/voice/fetch {cpu}: `imperatorium voice fetch [--cpu]`, as a job.
    pub(super) fn voice_fetch(&self, p: &Map<String, Value>) -> Value {
        let mut args = vec!["voice".to_string(), "fetch".to_string()];
        if truthy(p.get("cpu")) {
            args.push("--cpu".into());
        }
        self.job_start("voice-fetch", "Downloading dictation's worker and models".into(), args)
    }

    /// POST /api/remote/remove {host, purge}: `imperatorium remote remove
    /// HOST -y --no-restart [--purge]`, as a job; only a host config.json
    /// has. The dispatcher still polls it until it restarts, as after an add.
    pub(super) fn remote_remove(&self, p: &Map<String, Value>) -> Value {
        let host = p.get("host").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if let Err(e) = crate::remote_cli::check_host_name(&host) {
            return json!({"ok": false, "error": e});
        }
        if self.configured_host(&host).is_none() {
            return json!({"ok": false, "error": format!("{host} is not one of the remote machines in config.json")});
        }
        let mut args = vec!["remote".into(), "remove".into(), host.clone(), "-y".into(), "--no-restart".into()];
        if truthy(p.get("purge")) {
            args.push("--purge".into());
        }
        let out = self.job_start("remote-remove", format!("Removing {host}"), args);
        if out["ok"] == json!(true) {
            self.restart_needed.lk().insert("dispatcher".into());
        }
        out
    }

    fn job_start(&self, kind: &'static str, what: String, args: Vec<String>) -> Value {
        let mut jobs = self.jobs.lk();
        if let Some(j) = jobs.get_mut(kind) {
            if j.code.is_none() && j.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
                return json!({"ok": false, "error": format!("{} is still under way", j.what)});
            }
        }
        let id = jobs.values().map(|j| j.id).max().unwrap_or(0) + 1;
        let log = self.state_dir().join(format!("job-{kind}.log"));
        let out = match std::fs::File::create(&log) {
            Ok(f) => f,
            Err(e) => return json!({"ok": false, "error": format!("{}: {e}", log.display())}),
        };
        let mut c = self.exe_command(&args, false);
        if let Ok(e) = out.try_clone() {
            c.stderr(e);
        }
        c.stdout(out);
        match c.spawn() {
            Ok(child) => {
                jobs.insert(kind, CliJob { id, what: what.clone(), log, child: Some(child), code: None });
                json!({"ok": true, "job": id, "kind": kind, "what": what})
            }
            Err(e) => json!({"ok": false, "error": format!("cannot start it: {e}")}),
        }
    }

    /// GET /api/job?kind=: the job of that kind under way or last finished,
    /// its output so far, and its exit code once it has one.
    pub(super) fn job_status(&self, kind: &str) -> Value {
        let mut jobs = self.jobs.lk();
        let Some(j) = jobs.get_mut(kind) else {
            return json!({"ok": true, "job": null});
        };
        if j.code.is_none() {
            if let Some(Ok(Some(st))) = j.child.as_mut().map(|c| c.try_wait()) {
                j.code = Some(st.code().unwrap_or(-1));
                j.child = None;
            }
        }
        let text = std::fs::read_to_string(&j.log).unwrap_or_default();
        json!({"ok": true, "job": j.id, "kind": kind, "what": j.what, "running": j.code.is_none(),
               "code": j.code, "log": log_lines(&text, 200)})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_args_name_a_part_and_never_start_the_dispatcher() {
        assert_eq!(service_args("restart", "hotkey").unwrap(), vec!["restart", "hotkey"]);
        assert_eq!(service_args("stop", "all").unwrap(), vec!["stop", "all"]);
        assert!(service_args("start", "dispatcher").is_err());
        assert!(service_args("start", "all").is_ok());
        assert!(service_args("kill", "hotkey").is_err());
        assert!(service_args("stop", "--purge").is_err());
    }

    #[test]
    fn a_download_shows_the_last_state_of_its_progress_line() {
        // As `voice fetch` prints it: the name, then "\r" progress, then the check.
        let text = "worker ok\nggml-small.bin (465 MB) from x\n\r    5%  23 of 465 MB\r  100%  465 of 465 MB\n   SHA-256 checked\n\n";
        assert_eq!(log_lines(text, 10),
                   vec!["worker ok", "ggml-small.bin (465 MB) from x", "  100%  465 of 465 MB", "   SHA-256 checked"]);
        assert_eq!(log_lines("a\nb\nc\n", 2), vec!["b", "c"]);
    }
}
