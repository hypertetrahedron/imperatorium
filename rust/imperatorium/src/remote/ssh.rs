use super::*;

/// shlex.quote.
pub fn sh_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".into();
    }
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c))
    {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

// -- running ssh ----------------------------------------------------------

/// Every ssh this process starts is put in one kill-on-close job, so it
/// dies with the dispatcher: an orphaned tunnel would keep the host's port,
/// and every later tunnel would fail with "remote port forwarding failed".
#[cfg(windows)]
pub(super) fn bind_to_us(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    static JOB: OnceLock<usize> = OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        job as usize
    });
    if job != 0 {
        unsafe {
            AssignProcessToJobObject(job as *mut core::ffi::c_void, child.as_raw_handle() as _);
        }
    }
}

#[cfg(not(windows))]
pub(super) fn bind_to_us(_child: &Child) {}

/// The program run as `ssh`. IMPERATORIUM_SSH replaces it for tests (a fake
/// that runs the remote command in a sandbox).
pub(crate) fn ssh_program() -> String {
    crate::paths::env_nonempty("IMPERATORIUM_SSH").unwrap_or_else(|| "ssh".into())
}

pub fn ssh_base() -> Vec<String> {
    vec![
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        format!("ConnectTimeout={CONNECT_TIMEOUT}"),
        "-o".into(),
        "StrictHostKeyChecking=accept-new".into(),
    ]
}

/// How a host is reached: over SSH, inside a container, or both.
#[derive(Clone, Debug, PartialEq)]
pub struct Via {
    pub ssh: Option<String>,
    pub container: Option<String>,
    pub docker: String,
    /// `docker exec -u USER`: who a container's commands run as. A dev
    /// container's sessions often run as its `remoteUser`, not the image's
    /// default user, and `claude agents` only sees the sessions of its own
    /// home.
    pub user: Option<String>,
}

fn vias() -> &'static Mutex<HashMap<String, Via>> {
    static VIAS: std::sync::OnceLock<Mutex<HashMap<String, Via>>> = std::sync::OnceLock::new();
    VIAS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn set_via(host: &str, via: Via) {
    vias().lk().insert(host.to_string(), via);
}

/// A host load_hosts never saw is an SSH destination by that name.
pub fn via_of(host: &str) -> Via {
    vias().lk().get(host).cloned().unwrap_or(Via {
        ssh: Some(host.to_string()),
        container: None,
        docker: "docker".into(),
        user: None,
    })
}

/// Err when a host entry's route could be read as something else: an ssh
/// destination or container name starting with '-' is an option to ssh or
/// docker (`-oProxyCommand=...` runs a program here), and over ssh the
/// docker program is part of a remote shell line, so it is held to plain
/// words. config.json is written by Settings and by hand; checked where it
/// is read, so every path that reaches ssh is covered.
pub fn unsafe_route(ssh: Option<&str>, container: Option<&str>, docker: &str, user: Option<&str>) -> Result<(), String> {
    if let Some(dest) = ssh {
        crate::remote_cli::check_host_name(dest)?;
    }
    if let Some(c) = container {
        if c.trim_start().starts_with('-') {
            return Err("a container name cannot start with '-'".into());
        }
    }
    let plain = |s: &str| {
        !s.trim_start().starts_with('-')
            && s.chars().all(|c| c.is_ascii_alphanumeric() || " ._/-".contains(c))
    };
    if container.is_some() && ssh.is_some() && !plain(docker) {
        return Err(format!("{docker:?} cannot be the docker program on an ssh host: letters, digits, spaces and ._/- only"));
    }
    if container.is_some() && docker.trim_start().starts_with('-') {
        return Err("the docker program cannot start with '-'".into());
    }
    if let Some(u) = user {
        check_exec_user(u)?;
    }
    Ok(())
}

/// A container's exec user as `docker exec -u` takes it: a name or uid,
/// with an optional `:group`. Letters, digits and `._-` only.
pub fn check_exec_user(user: &str) -> Result<(), String> {
    let word = |w: &str| !w.is_empty() && !w.starts_with('-') && w.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    let ok = match user.split_once(':') {
        Some((u, g)) => word(u) && word(g),
        None => word(user),
    };
    if ok {
        Ok(())
    } else {
        Err(format!("{user:?} cannot be a container user: a name or uid (optionally :group), letters, digits and ._- only"))
    }
}

/// `exec -i [-u USER] NAME sh -c CMD`, the words after the docker program.
fn exec_words(via: &Via, c: &str, cmd: &str) -> Vec<String> {
    let mut a: Vec<String> = vec!["exec".into(), "-i".into()];
    if let Some(u) = &via.user {
        a.extend(["-u".into(), u.clone()]);
    }
    a.extend([c.to_string(), "sh".into(), "-c".into(), cmd.to_string()]);
    a
}

/// Err unless `program` is a plain path a remote shell line can carry
/// unquoted: letters, digits and `._/-~` (no spaces, quotes, `;`...), after
/// an optional leading `$HOME/` (the default), not starting with '-'.
pub fn plain_program(program: &str, what: &str) -> Result<(), String> {
    let rest = program.strip_prefix("$HOME/").or_else(|| program.strip_prefix("${HOME}/")).unwrap_or(program);
    let ok = !rest.is_empty()
        && !rest.starts_with('-')
        && rest.chars().all(|c| c.is_ascii_alphanumeric() || "._/-~".contains(c));
    if ok {
        Ok(())
    } else {
        Err(format!("{program:?} cannot be {what}: letters, digits and ._/-~ only"))
    }
}

/// The program and arguments that run `cmd` (a POSIX shell command line)
/// on `host`.
pub fn argv_for(host: &str, cmd: &str) -> (String, Vec<String>) {
    let via = via_of(host);
    match (&via.ssh, &via.container) {
        (Some(dest), None) => {
            let mut a = ssh_base();
            a.extend([dest.clone(), cmd.to_string()]);
            (ssh_program(), a)
        }
        (Some(dest), Some(c)) => {
            let mut a = ssh_base();
            a.push(dest.clone());
            let words: Vec<String> = exec_words(&via, c, cmd).iter().map(|w| sh_quote(w)).collect();
            a.push(format!("{} {}", via.docker, words.join(" ")));
            (ssh_program(), a)
        }
        (None, Some(c)) => (via.docker.clone(), exec_words(&via, c, cmd)),
        // "ssh": false with no container: there is nothing else to use.
        (None, None) => {
            let mut a = ssh_base();
            a.extend([host.to_string(), cmd.to_string()]);
            (ssh_program(), a)
        }
    }
}

pub(super) fn command(args: &[String]) -> Command {
    command_of(&ssh_program(), args)
}

pub(super) fn command_of(program: &str, args: &[String]) -> Command {
    let mut c = Command::new(program);
    c.args(args);
    crate::proc::no_window(&mut c);
    c
}

pub(super) fn spawn(program: &str, args: &[String], stdin: bool) -> Result<Child, String> {
    let child = command_of(program, args)
        .stdin(if stdin { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{program} could not run: {e}"))?;
    bind_to_us(&child);
    Ok(child)
}

pub struct Done {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// One ssh call to `host` running `remote_cmd`, `input` on its stdin,
/// bounded by `timeout` seconds.
pub fn run(host: &str, remote_cmd: &str, input: Option<Vec<u8>>, timeout: f64) -> Result<Done, String> {
    let (program, args) = argv_for(host, remote_cmd);
    run_argv(&program, &args, input, timeout)
}

/// One bounded run of `program args`, as `run` makes one of an ssh call.
pub fn run_argv(program: &str, args: &[String], input: Option<Vec<u8>>, timeout: f64) -> Result<Done, String> {
    let mut child = spawn(program, args, input.is_some())?;
    if let (Some(data), Some(mut sin)) = (input, child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = sin.write_all(&data);
        });
    }
    // Each pipe read on a thread of its own, its bytes sent back when it
    // closes. Once ssh has exited, what is still open is held by something
    // it left behind (a `docker exec`, a ControlMaster): waited for until the
    // timeout and a moment more, then left, so a run never outlives its
    // timeout by more than that.
    let drain = |s: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut s) = s {
                let _ = s.read_to_end(&mut buf);
            }
            let _ = tx.send(buf);
        });
        rx
    };
    let out = drain(child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let err = drain(child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let started = Instant::now();
    let left = |started: Instant| {
        Duration::from_secs_f64((timeout - started.elapsed().as_secs_f64()).max(0.0)) + Duration::from_secs(2)
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = out.recv_timeout(left(started)).unwrap_or_default();
                let stderr = err.recv_timeout(left(started)).unwrap_or_default();
                return Ok(Done { code: status.code().unwrap_or(-1), stdout, stderr });
            }
            Ok(None) if started.elapsed().as_secs_f64() < timeout => {
                std::thread::sleep(Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("timed out after {}s", g(timeout)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn containers_run_through_docker_exec() {
        // ssh_program() is read twice below; the ssh tests set it meanwhile.
        let _turn = super::ssh_tests::TURN.lock().unwrap_or_else(|e| e.into_inner());
        let hosts = load_hosts(&json!({"remote": {"hosts": [
            "plainhost",
            {"name": "box-local", "container": "box1", "ssh": false},
            {"name": "box-remote", "container": "box 2", "ssh": "devhost", "docker": "podman"},
            {"name": "box-default", "container": "box3"},
            {"name": "box-user", "container": "box4", "user": "vscode"},
            {"name": "box-user-remote", "container": "box5", "ssh": "devhost", "user": "1000:1000"},
            {"name": "box-bad-user", "container": "box6", "user": "-x"},
            {"name": "box-bad-user2", "container": "box6", "user": "me;calc"}
        ]}}));
        assert_eq!(hosts.len(), 6, "a container user that is not a plain word leaves the entry out");
        let (p, a) = argv_for("plainhost", "uname -m");
        assert_eq!(p, ssh_program());
        assert_eq!(&a[a.len() - 2..], ["plainhost", "uname -m"]);
        assert_eq!(
            argv_for("box-local", "echo $HOME"),
            ("docker".into(), ["exec", "-i", "box1", "sh", "-c", "echo $HOME"].map(String::from).to_vec())
        );
        let (p, a) = argv_for("box-remote", "echo $HOME");
        assert_eq!(p, ssh_program());
        assert_eq!(&a[a.len() - 2..], ["devhost", "podman exec -i 'box 2' sh -c 'echo $HOME'"]);
        assert_eq!(argv_for("box-default", "x").0, "docker");
        assert_eq!(
            argv_for("box-user", "id"),
            ("docker".into(), ["exec", "-i", "-u", "vscode", "box4", "sh", "-c", "id"].map(String::from).to_vec())
        );
        let (_, a) = argv_for("box-user-remote", "echo $HOME");
        assert_eq!(&a[a.len() - 2..], ["devhost", "docker exec -i -u 1000:1000 box5 sh -c 'echo $HOME'"]);
        // Never configured: an SSH destination, as before.
        assert_eq!(argv_for("elsewhere", "x").1.last().unwrap(), "x");
    }

    #[test]
    fn quotes_like_shlex() {
        assert_eq!(sh_quote(""), "''");
        assert_eq!(sh_quote("/tmp/a.sock"), "/tmp/a.sock");
        assert_eq!(sh_quote("it's here"), "'it'\"'\"'s here'");
        assert_eq!(sh_quote("$HOME"), "'$HOME'");
    }
}
