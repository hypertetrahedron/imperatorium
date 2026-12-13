use super::*;

// -- tunnels --------------------------------------------------------------

/// remote.Tunnel: keeps `ssh -N -R` open so the host's hooks reach this
/// machine - `127.0.0.1:<remote_port>` there leads to the hook-only
/// listener on `127.0.0.1:<local_port>` here, never the dispatcher's port.
pub struct Tunnel {
    pub host: String,
    pub local_port: u16,
    pub remote_port: u16,
    state: Mutex<Map<String, Value>>,
    /// Which ssh run is current: a check that finishes after its run ended
    /// says nothing about the next one.
    run_no: std::sync::atomic::AtomicU64,
    /// Set when the far end's port was just freed: the next connect is not
    /// a failure, and comes at once.
    retry_now: std::sync::atomic::AtomicBool,
    /// The current run's stdin: dropped, the far end's `cat` ends and with
    /// it the connection (how a check makes the tunnel connect afresh).
    hold: Mutex<Option<ChildStdin>>,
    /// The host's sshd session carrying the current run (its first line
    /// out), never ended as stale.
    far_pid: std::sync::atomic::AtomicU32,
}

impl Tunnel {
    pub fn new(host: &str, local_port: u16, remote_port: u16) -> Arc<Tunnel> {
        Arc::new(Tunnel {
            host: host.into(),
            local_port,
            remote_port,
            state: Mutex::new(
                json!({"up": false, "since": null, "fails": 0, "error": null})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
            run_no: Default::default(),
            retry_now: Default::default(),
            hold: Mutex::new(None),
            far_pid: Default::default(),
        })
    }

    pub fn argv(&self) -> Vec<String> {
        let mut a = ssh_base();
        for x in [
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
            "-R",
        ] {
            a.push(x.into());
        }
        a.push(format!("127.0.0.1:{}:127.0.0.1:{}", self.remote_port, self.local_port));
        a.push(self.host.clone());
        a.push(tunnel_cmd(self.remote_port));
        a
    }

    pub fn status(&self) -> Value {
        let mut out = self.state.lk().clone();
        out.insert("local_port".into(), json!(self.local_port));
        out.insert("remote_port".into(), json!(self.remote_port));
        Value::Object(out)
    }

    pub fn start(self: &Arc<Self>) {
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name(format!("tunnel-{}", self.host))
            .spawn(move || me.run())
            .ok();
    }

    fn set(&self, up: bool, error: Option<String>) {
        let mut st = self.state.lk();
        st.insert("up".into(), json!(up));
        st.insert("error".into(), json!(error));
        st.insert("checked_at".into(), json!(crate::timing::now()));
        st.remove("checking");
    }

    /// Ask the host whether its 127.0.0.1:remote_port reaches this
    /// dispatcher (`reach_cmd`), judged by `judge_reach`.
    fn reach(&self) -> Reach {
        match run(&self.host, &reach_cmd(self.remote_port), None, CALL_TIMEOUT) {
            Ok(done) => judge_reach(&text(&done.stdout), instance_id()),
            Err(e) => Reach::Unknown(e),
        }
    }

    /// End the host's recorded ssh sessions for this port (`free_cmd`):
    /// what it said, or why nothing could be ended.
    fn free_on_host(&self) -> String {
        let mine = self.far_pid.load(std::sync::atomic::Ordering::SeqCst);
        match run(&self.host, &free_cmd(self.remote_port, mine), None, CALL_TIMEOUT) {
            Ok(done) => {
                let ended: Vec<String> = text(&done.stdout).lines().filter_map(|l| l.strip_prefix("ended ")).map(str::to_string).collect();
                if ended.is_empty() {
                    format!("no recorded ssh session on {} holds it (one from before 2026-12-09, or a host without /proc): \
                             end the sshd session holding 127.0.0.1:{} there by hand", self.host, self.remote_port)
                } else {
                    format!("ended the old ssh session{} {} on {}", if ended.len() > 1 { "s" } else { "" }, ended.join(", "), self.host)
                }
            }
            Err(e) => format!("could not end it: {e}"),
        }
    }

    /// What to do about the host's port when it does not reach here (`why`
    /// the check ran). The stale case - an ssh session whose client is gone
    /// still holds it, so nothing answers - is freed; a port held by
    /// something that answers is left alone and said.
    fn act_on(&self, reach: Reach) -> Option<String> {
        let port = self.remote_port;
        match reach {
            Reach::Ours => None,
            Reach::Silent(e) => {
                let did = self.free_on_host();
                // Freed: this run's forward never got the port, so it
                // connects afresh, at once.
                if did.starts_with("ended") {
                    self.retry_now.store(true, std::sync::atomic::Ordering::SeqCst);
                    drop(self.hold.lk().take());
                }
                Some(format!("127.0.0.1:{port} on {} takes connections but never answers ({e}): an old ssh session holds it; {did}", self.host))
            }
            Reach::Refused(e) => Some(format!("nothing listens on 127.0.0.1:{port} on {} ({e}): the forward did not take there", self.host)),
            Reach::Other(what) => Some(format!("127.0.0.1:{port} on {} is held by something else, left alone: it answered {what}", self.host)),
            Reach::Unknown(e) => Some(format!("could not check the tunnel from {}: {e}", self.host)),
        }
    }

    /// A few seconds after ssh connects, the host is asked whether its port
    /// reaches here; only then is the tunnel up. Not yet reaching is asked
    /// again a few times (a slow link), never acted on at once - except the
    /// stale case, which waiting does not cure.
    fn check_later(self: &Arc<Self>, no: u64) {
        let me = Arc::clone(self);
        let _ = std::thread::Builder::new().name(format!("tunnel-check-{}", self.host)).spawn(move || {
            let current = || me.run_no.load(std::sync::atomic::Ordering::SeqCst) == no;
            for attempt in 0..4 {
                std::thread::sleep(Duration::from_secs_f64(crate::timing::secs(if attempt == 0 { 3.0 } else { 10.0 })));
                if !current() {
                    return;
                }
                let reach = me.reach();
                if !current() {
                    return;
                }
                match reach {
                    Reach::Ours => return me.set(true, None),
                    // Could not ask (no way to run the check there): as
                    // before checks, taken as up, and said.
                    Reach::Unknown(e) => {
                        let mut st = me.state.lk();
                        st.insert("up".into(), json!(true));
                        st.insert("unchecked".into(), json!(format!("could not check from the host: {e}")));
                        st.remove("checking");
                        return;
                    }
                    Reach::Silent(_) | Reach::Other(_) => {
                        let said = me.act_on(reach);
                        return me.set(false, said);
                    }
                    Reach::Refused(_) if attempt == 3 => return me.set(false, me.act_on(reach)),
                    Reach::Refused(_) => {}
                }
            }
        });
    }

    pub(super) fn down(&self, reason: &str) -> f64 {
        let mut st = self.state.lk();
        let fails = st.get("fails").and_then(Value::as_u64).unwrap_or(0) + 1;
        let delay = (crate::timing::t().remote_relay_backoff_start * 2f64.powi(fails as i32 - 1)).min(crate::timing::t().remote_backoff_max);
        st.insert("up".into(), json!(false));
        st.insert("since".into(), Value::Null);
        st.insert("fails".into(), json!(fails));
        st.insert("error".into(), json!(reason));
        st.insert("retry_in".into(), json!(delay));
        delay
    }

    /// A container's hooks: `hook-relay` inside it, each line it prints
    /// posted to the hook-only listener as a host's tunnel would deliver it.
    fn run_relay(&self) {
        let url = format!("http://127.0.0.1:{}/hook", self.local_port);
        // The relay is the binary, which a fresh container does not have
        // until something opens a channel; its hooks would be lost before.
        let deploy = Deploy::new(&self.host);
        loop {
            let started = crate::timing::now();
            if let Err(e) = deploy.ensure() {
                let delay = self.down(&format!("the binary: {e}"));
                std::thread::sleep(Duration::from_secs_f64(delay));
                continue;
            }
            deploy.doubt();
            let (program, args) =
                argv_for(&self.host, &format!("{REMOTE_BIN} hook-relay --port {}", self.remote_port));
            // stdin is held open: the relay leaves when it closes, since
            // killing `docker exec` does not end what it started.
            let child = command_of(&program, &args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
            let mut child = match child {
                Ok(c) => c,
                Err(e) => {
                    self.down(&format!("{program} could not run: {e}"));
                    std::thread::sleep(Duration::from_secs_f64(crate::timing::t().remote_backoff_start));
                    continue;
                }
            };
            bind_to_us(&child);
            let _stdin = child.stdin.take();
            let err = child.stderr.take().map(|mut e| {
                std::thread::spawn(move || {
                    let mut buf = Vec::new();
                    let _ = e.read_to_end(&mut buf);
                    buf
                })
            });
            if let Some(out) = child.stdout.take() {
                for line in std::io::BufReader::new(out).lines() {
                    let Ok(line) = line else { break };
                    if line == "ready" {
                        let mut st = self.state.lk();
                        st.insert("up".into(), json!(true));
                        st.insert("since".into(), json!(started));
                        st.insert("error".into(), Value::Null);
                        continue;
                    }
                    if serde_json::from_str::<Value>(&line).is_ok() {
                        let _ = crate::http::post_json(&url, &line, Duration::from_secs(5));
                    }
                }
            }
            let _ = child.kill();
            let code = child.wait().map(|s| s.code().unwrap_or(-1)).unwrap_or(-1);
            let said = err.and_then(|h| h.join().ok()).unwrap_or_default();
            let reason = last_line(&text(&said), format!("hook relay exited {code}"));
            if crate::timing::now() - started > 120.0 {
                self.state.lk().insert("fails".into(), json!(0));
            }
            let delay = self.down(&reason);
            std::thread::sleep(Duration::from_secs_f64(delay));
        }
    }

    fn run(self: &Arc<Self>) {
        if via_of(&self.host).container.is_some() {
            return self.run_relay();
        }
        use std::sync::atomic::Ordering::SeqCst;
        loop {
            let started = crate::timing::now();
            // stdin is held open for the run: the far end's `cat` (tunnel_cmd)
            // reads it, and ends when the connection does.
            let child = command(&self.argv())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
            let mut child = match child {
                Ok(c) => c,
                Err(e) => {
                    self.down(&format!("ssh could not run: {e}"));
                    std::thread::sleep(Duration::from_secs_f64(crate::timing::t().remote_backoff_start));
                    continue;
                }
            };
            bind_to_us(&child);
            *self.hold.lk() = child.stdin.take();
            self.far_pid.store(0, SeqCst);
            if let Some(out) = child.stdout.take() {
                let me = Arc::clone(self);
                std::thread::spawn(move || {
                    let mut lines = std::io::BufReader::new(out).lines();
                    if let Some(Ok(pid)) = lines.next() {
                        me.far_pid.store(pid.trim().parse().unwrap_or(0), SeqCst);
                    }
                    for _ in lines {}
                });
            }
            // Not up until the host says its port reaches here (2026-12-09:
            // an old ssh session kept 127.0.0.1:8792 on a host while this
            // said up, and the host's hooks reached nothing).
            let no = self.run_no.fetch_add(1, SeqCst) + 1;
            {
                let mut st = self.state.lk();
                st.insert("up".into(), json!(false));
                st.insert("since".into(), json!(started));
                st.insert("error".into(), Value::Null);
                st.insert("checking".into(), json!(true));
                st.remove("unchecked");
            }
            self.check_later(no);
            let mut err = Vec::new();
            if let Some(mut e) = child.stderr.take() {
                let _ = e.read_to_end(&mut err);
            }
            let code = child.wait().map(|s| s.code().unwrap_or(-1)).unwrap_or(-1);
            self.run_no.fetch_add(1, SeqCst);
            drop(self.hold.lk().take());
            self.state.lk().remove("checking");
            let mut reason = last_line(&text(&err), format!("ssh exited {code}"));
            // The host refused the forward: something there holds the port.
            // Which, decides whether it is freed.
            if reason.contains("forwarding failed") {
                if let Some(said) = self.act_on(self.reach()) {
                    reason = format!("{reason}; {said}");
                }
            }
            // A tunnel that held a while and dropped is a network blip, not
            // a broken host: no long backoff for it.
            if crate::timing::now() - started > 120.0 || self.retry_now.load(SeqCst) {
                self.state.lk().insert("fails".into(), json!(0));
            }
            let delay = self.down(&reason);
            let delay = if self.retry_now.swap(false, SeqCst) { crate::timing::secs(1.0) } else { delay };
            std::thread::sleep(Duration::from_secs_f64(delay));
        }
    }
}

/// What the host's 127.0.0.1:port did when asked for `/tunnel`.
#[derive(Debug, PartialEq)]
pub enum Reach {
    /// Answered with this dispatcher's id: the tunnel reaches here.
    Ours,
    /// Took the connection and said nothing: an ssh session whose client is
    /// gone (the stale case).
    Silent(String),
    /// Nothing listens there.
    Refused(String),
    /// Something answered, not this dispatcher: what it said.
    Other(String),
    /// The check could not be run.
    Unknown(String),
}

/// This dispatcher's answer at a tunnel's far end (GET /tunnel on the
/// hook-only listener): random per process, so a port that answers with
/// it reaches this dispatcher, not an earlier one or another machine's.
pub fn instance_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let mut b = [0u8; 12];
        let _ = getrandom::getrandom(&mut b);
        b.iter().map(|x| format!("{x:02x}")).collect()
    })
}

/// The tunnel's remote command, in place of `-N`: records the sshd session
/// carrying it (its pid, and its start time so a reused pid is never
/// taken for it) in ~/.claude/imperatorium/tunnels/PORT.PID, drops records
/// of sessions that are gone, prints that pid, then waits on stdin, which
/// ends with the connection. Records only where /proc exists.
pub fn tunnel_cmd(port: u16) -> String {
    format!(
        "d=\"$HOME/.claude/imperatorium/tunnels\"; mkdir -p \"$d\" && for f in \"$d\"/{port}.*; do \
         [ -f \"$f\" ] && [ ! -d \"/proc/${{f##*.}}\" ] && rm -f \"$f\"; done; \
         [ -r /proc/$PPID/stat ] && awk '{{print $22}}' /proc/$PPID/stat > \"$d/{port}.$PPID\"; echo $PPID; exec cat >/dev/null"
    )
}

/// Ends each recorded sshd session for `port` that is still the one
/// recorded (an sshd, same start time), printing `ended PID`; drops the
/// records. `mine` (the current run's session) is left.
pub fn free_cmd(port: u16, mine: u32) -> String {
    format!(
        "d=\"$HOME/.claude/imperatorium/tunnels\"; for f in \"$d\"/{port}.*; do [ -f \"$f\" ] || continue; \
         p=\"${{f##*.}}\"; [ \"$p\" = \"{mine}\" ] && continue; s=\"$(cat \"$f\")\"; \
         if grep -q sshd \"/proc/$p/comm\" 2>/dev/null && [ \"$(awk '{{print $22}}' \"/proc/$p/stat\" 2>/dev/null)\" = \"$s\" ]; \
         then kill \"$p\" 2>/dev/null && echo \"ended $p\"; fi; rm -f \"$f\"; done; true"
    )
}

/// Asks 127.0.0.1:port/tunnel on the host: the binary's `tunnel-check`, or
/// curl where the binary is older. One line, `reach answer BODY`, `reach
/// silent WHY`, `reach refused WHY` or `reach unknown WHY`.
pub fn reach_cmd(port: u16) -> String {
    format!(
        "o=$({REMOTE_BIN} tunnel-check --port {port} 2>/dev/null); case \"$o\" in \"reach \"*) echo \"$o\";; \
         *) b=$(curl -s -m 5 http://127.0.0.1:{port}/tunnel 2>/dev/null); c=$?; \
         if [ $c = 0 ] && [ -n \"$b\" ]; then echo \"reach answer $b\"; elif [ $c = 0 ] || [ $c = 52 ] || [ $c = 28 ]; then echo \"reach silent curl $c\"; \
         elif [ $c = 7 ]; then echo \"reach refused curl 7\"; else echo \"reach unknown curl $c\"; fi;; esac"
    )
}

/// `reach_cmd`'s line, against this dispatcher's `id`.
pub fn judge_reach(out: &str, id: &str) -> Reach {
    let line = out.lines().map(str::trim).find(|l| l.starts_with("reach ")).unwrap_or("");
    let (kind, rest) = line.strip_prefix("reach ").unwrap_or("").split_once(' ').unwrap_or((line.strip_prefix("reach ").unwrap_or(""), ""));
    let rest = rest.trim().to_string();
    match kind {
        "answer" => match serde_json::from_str::<Value>(&rest).ok().and_then(|v| v.get("imperatorium").and_then(Value::as_str).map(str::to_string)) {
            Some(theirs) if theirs == id => Reach::Ours,
            Some(_) => Reach::Other("as another Imperatorium dispatcher (an older run still connected, or another machine)".into()),
            None => Reach::Other(take(&rest, 120).to_string()),
        },
        "silent" => Reach::Silent(rest),
        "refused" => Reach::Refused(rest),
        "unknown" => Reach::Unknown(rest),
        _ => Reach::Unknown(format!("the check printed {:?}", take(strip(out), 120))),
    }
}

/// `imperatorium tunnel-check [--port N]`, on a host: GET 127.0.0.1:N/tunnel
/// and print one `reach ...` line (reach_cmd). Always exits 0.
pub fn tunnel_check_main(args: &[String]) -> i32 {
    let port = args.iter().position(|a| a == "--port").and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse::<u16>().ok()).unwrap_or(DEFAULT_REMOTE_HOOK_PORT);
    println!("{}", tunnel_check(port, Duration::from_secs(5)));
    0
}

pub(super) fn tunnel_check(port: u16, wait: Duration) -> String {
    use std::net::{SocketAddr, TcpStream};
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    // Not connected at all is "refused" (Windows times a closed loopback
    // port out rather than refusing it): the stale case takes the
    // connection - sshd accepts it - and then says nothing.
    let mut s = match TcpStream::connect_timeout(&addr, wait) {
        Ok(s) => s,
        Err(e) => return format!("reach refused {e}"),
    };
    let _ = s.set_read_timeout(Some(wait));
    let _ = s.set_write_timeout(Some(wait));
    if let Err(e) = s.write_all(b"GET /tunnel HTTP/1.0\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n") {
        return format!("reach silent {e}");
    }
    let mut got = Vec::new();
    let err = s.read_to_end(&mut got).err();
    let reply = String::from_utf8_lossy(&got);
    match reply.split_once("\r\n\r\n") {
        Some((_, body)) => format!("reach answer {}", body.replace(['\r', '\n'], " ").trim()),
        None if reply.trim().is_empty() => format!("reach silent {}", err.map(|e| e.to_string()).unwrap_or_else(|| "closed with no answer".into())),
        None => format!("reach answer {}", take(reply.trim(), 120)),
    }
}
