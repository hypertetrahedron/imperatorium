use super::*;

#[derive(Clone, Debug)]
pub struct Host {
    pub name: String,
    pub claude: String,
    pub label: String,
    /// (local_port, remote_port)
    pub tunnel: Option<(u16, u16)>,
}

impl Host {
    /// As `/api/hosts` lists it. Old configs carry `python` and
    /// `reader_python` per host (the interpreter the Python remote ran on
    /// the host); they are accepted and ignored - the binary runs there.
    pub fn public(&self) -> Map<String, Value> {
        let tunnel = match self.tunnel {
            Some((l, r)) => json!({"local_port": l, "remote_port": r}),
            None => Value::Null,
        };
        json!({"name": self.name, "claude": self.claude, "label": self.label,
               "tunnel": tunnel})
        .as_object()
        .unwrap()
        .clone()
    }
}

/// One config.json host entry (an object) as load_hosts reads it: the host
/// (name, claude program, label; no tunnel yet) and how it is reached.
/// Ok(None) for an entry with no name; Err((name, why)) for one left out.
/// Settings' Test and Add read a configured entry through this too, so they
/// reach it exactly as the poller does, `remote.enabled` or not.
pub fn parse_entry(entry: &Value) -> Result<Option<(Host, Via)>, (String, String)> {
    let Some(name) = entry.get("name").filter(|n| truthy(Some(n))).map(py_str) else {
        return Ok(None);
    };
    let pick = |k: &str, d: &str| entry.get(k).filter(|v| truthy(Some(v))).map(py_str).unwrap_or_else(|| d.to_string());
    let container = entry.get("container").filter(|c| truthy(Some(c))).map(py_str);
    // "ssh": false (or null) for a container on this machine; a name
    // for the SSH host it runs on; absent: the entry's own name, except
    // that a container with no "ssh" is local.
    let ssh = match entry.get("ssh") {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(_) => None,
        None if container.is_some() => None,
        None => Some(name.clone()),
    };
    // A container here runs this computer's docker (IMPERATORIUM_DOCKER in tests).
    let docker = pick("docker", &if ssh.is_none() && container.is_some() { local_docker() } else { "docker".to_string() });
    let user = entry.get("user").filter(|u| truthy(Some(u))).map(py_str);
    let claude = pick("claude", DEFAULT_CLAUDE);
    // The entry's name too: with "ssh": false and no container it is the
    // destination itself (argv_for). And the claude program, which goes
    // into remote shell lines as written (`~` must expand there).
    let checked = crate::remote_cli::check_host_name(&name)
        .and_then(|()| unsafe_route(ssh.as_deref(), container.as_deref(), &docker, user.as_deref()))
        .and_then(|()| plain_program(&claude, "the claude program"));
    if let Err(e) = checked {
        return Err((name, e));
    }
    let host = Host { claude, label: pick("label", &name), tunnel: None, name };
    Ok(Some((host, Via { ssh, container, docker, user })))
}

/// remote.load_hosts: the `remote` block of config.json. `"tunnel": true`
/// takes the next free port from FIRST_TUNNEL_PORT in config order.
pub fn load_hosts(config: &Value) -> Vec<Host> {
    let block = config.get("remote").cloned().unwrap_or(json!({}));
    if block.get("enabled").is_some_and(|e| !truthy(Some(e))) {
        return vec![];
    }
    let mut hosts = Vec::new();
    let mut wanted: Vec<Option<Map<String, Value>>> = Vec::new();
    for entry in block
        .get("hosts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        let entry = match entry {
            Value::String(s) => json!({"name": s}),
            other => other,
        };
        let (host, via) = match parse_entry(&entry) {
            Ok(Some(got)) => got,
            Ok(None) => continue,
            Err((name, e)) => {
                eprintln!("imperatorium: remote host {name:?} left out: {e}");
                continue;
            }
        };
        set_via(&host.name, via);
        hosts.push(host);
        wanted.push(match entry.get("tunnel") {
            Some(t) if truthy(Some(t)) => Some(t.as_object().cloned().unwrap_or_default()),
            _ => None,
        });
    }
    // A port that does not fit is not wrapped into another one.
    let port_of = |v: Option<&Value>| -> Option<u16> {
        v.filter(|x| truthy(Some(x)))
            .and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p > 0)
    };
    let mut used: Vec<u16> = wanted
        .iter()
        .flatten()
        .filter_map(|w| port_of(w.get("local_port")))
        .collect();
    let mut port = FIRST_TUNNEL_PORT;
    for (host, want) in hosts.iter_mut().zip(wanted) {
        let Some(want) = want else { continue };
        let local = match port_of(want.get("local_port")) {
            Some(p) => p,
            None => {
                while used.contains(&port) {
                    port += 1;
                }
                used.push(port);
                port
            }
        };
        let remote = port_of(want.get("remote_port")).unwrap_or(DEFAULT_REMOTE_HOOK_PORT);
        host.tunnel = Some((local, remote));
    }
    hosts
}

// -- polling --------------------------------------------------------------

/// remote.agents: live sessions on `host`, tagged with it.
pub fn agents(host: &Host) -> Result<Vec<Row>, String> {
    let cmd = format!(
        "{} agents --json --all && {{ echo; echo '{FILES_MARK}'; \
         for f in $HOME/.claude/sessions/*.json; do \
         [ -f \"$f\" ] && cat \"$f\" && echo; done; true; }}",
        host.claude
    );
    let done = run(&host.name, &cmd, None, CALL_TIMEOUT)?;
    let stdout = text(&done.stdout);
    if done.code != 0 {
        let said = text(if done.stderr.is_empty() { &done.stdout } else { &done.stderr });
        let said = take(strip(&said), 200);
        return Err(if said.is_empty() {
            format!("ssh exited {}", done.code)
        } else {
            said
        });
    }
    let (head, tail) = match stdout.find(FILES_MARK) {
        Some(i) => (&stdout[..i], &stdout[i + FILES_MARK.len()..]),
        None => (stdout.as_str(), ""),
    };
    let head = strip(head);
    let parsed: Value = serde_json::from_str(if head.is_empty() { "[]" } else { head })
        .map_err(|_| format!("did not return JSON: {}", take(head, 120)))?;
    let Value::Array(rows) = parsed else {
        return Ok(vec![]);
    };
    let rows: Vec<Value> = rows.into_iter().filter(Value::is_object).collect();
    let live: Vec<String> = rows
        .iter()
        .filter_map(|r| r.get("sessionId").map(py_str))
        .collect();
    let mut files: HashMap<String, Row> = HashMap::new();
    for line in tail.split('\n') {
        let line = strip(line);
        if line.is_empty() {
            continue;
        }
        if let Ok(Value::Object(rec)) = serde_json::from_str::<Value>(line) {
            if let Some(sid) = rec.get("sessionId").filter(|v| truthy(Some(v))).map(py_str) {
                if live.contains(&sid) {
                    files.insert(sid, rec);
                }
            }
        }
    }
    let mut out = crate::registry::merge(&rows, &files, &HashMap::new());
    for row in out.iter_mut() {
        row.insert("host".into(), json!(host.name));
        row.insert("label".into(), json!(host.label));
        row.insert("remote".into(), json!(true));
    }
    Ok(out)
}

// -- the fleet ------------------------------------------------------------

pub(super) struct PerHost {
    host: Host,
    deploy: Arc<Deploy>,
    reader: Channel,
    stats: Channel,
    wake: Arc<(Mutex<bool>, Condvar)>,
}

/// remote.Fleet: polls a set of hosts, parking the ones that are failing.
pub struct Fleet {
    pub hosts: Vec<Host>,
    every: f64,
    pub(super) each: Vec<PerHost>,
    pub(super) state: Mutex<HashMap<String, Map<String, Value>>>,
    rows: Mutex<HashMap<String, Vec<Row>>>,
    /// The Network area (network.rs): what each host said at its last poll.
    net: Mutex<HashMap<String, NetSeen>>,
    /// The names each host is to resolve at its next poll.
    net_want: Mutex<HashMap<String, Vec<String>>>,
}

/// One host's sessions' connections and the names it resolved, from a poll.
#[derive(Clone, Debug)]
pub struct NetSeen {
    pub host: String,
    pub at: f64,
    /// {session id: [conn]} (network::Conn::json).
    pub conns: Map<String, Value>,
    /// {name: [address]}.
    pub resolved: Map<String, Value>,
}

impl Fleet {
    pub fn new(hosts: Vec<Host>, every: f64) -> Arc<Fleet> {
        let each = hosts
            .iter()
            .map(|h| {
                let deploy = Arc::new(Deploy::new(&h.name));
                PerHost {
                    host: h.clone(),
                    reader: Channel::new(&h.name, deploy.clone()),
                    stats: Channel::new(&h.name, deploy.clone()),
                    deploy,
                    wake: Arc::new((Mutex::new(false), Condvar::new())),
                }
            })
            .collect();
        Arc::new(Fleet {
            hosts,
            every,
            each,
            state: Mutex::new(HashMap::new()),
            rows: Mutex::new(HashMap::new()),
            net: Mutex::new(HashMap::new()),
            net_want: Mutex::new(HashMap::new()),
        })
    }

    fn per(&self, name: &str) -> Option<&PerHost> {
        self.each.iter().find(|p| p.host.name == name)
    }

    pub fn host(&self, name: &str) -> Option<&Host> {
        self.per(name).map(|p| &p.host)
    }

    pub fn status(&self) -> Map<String, Value> {
        let st = self.state.lk();
        let mut out = Map::new();
        for h in &self.hosts {
            if let Some(rec) = st.get(&h.name) {
                let mut rec = rec.clone();
                if let Some(p) = self.per(&h.name) {
                    if let Value::Object(d) = p.deploy.status() {
                        rec.extend(d);
                    }
                }
                out.insert(h.name.clone(), Value::Object(rec));
            }
        }
        out
    }

    pub(super) fn due(&self, name: &str) -> bool {
        match self.state.lk().get(name) {
            None => true,
            Some(rec) => crate::timing::now() >= rec.get("next_attempt").and_then(Value::as_f64).unwrap_or(0.0),
        }
    }

    pub(super) fn ok(&self, name: &str) {
        let rec = json!({"fails": 0, "next_attempt": 0, "error": null, "polled_at": crate::timing::now()});
        self.state
            .lk()
            .insert(name.into(), rec.as_object().unwrap().clone());
    }

    pub(super) fn failed(&self, name: &str, error: &str) {
        let mut st = self.state.lk();
        let rec = st.get(name).cloned().unwrap_or_default();
        let fails = rec.get("fails").and_then(Value::as_u64).unwrap_or(0) + 1;
        let delay = backoff(fails);
        let out = json!({"fails": fails, "next_attempt": crate::timing::now() + delay,
                         "error": take(error, 200), "parked_for": delay,
                         "polled_at": rec.get("polled_at").cloned().unwrap_or(Value::Null)});
        st.insert(name.into(), out.as_object().unwrap().clone());
    }

    /// Fleet.poll_host: never fails; a failure parks the host. Its sessions
    /// stay on the board, marked unreachable with the error and the next
    /// try, while it answered within KEEP_UNREACHABLE: they used to vanish
    /// with no word why (persona runs, 2026-11-24). A host silent longer
    /// than that leaves the board.
    pub(super) fn poll_host(&self, p: &PerHost) {
        let name = &p.host.name;
        let rows = match agents(&p.host) {
            Ok(mut rows) => {
                self.ok(name);
                Self::attach_stats(p, &mut rows);
                self.poll_net(p, &rows);
                rows
            }
            Err(e) => {
                self.failed(name, &e);
                let rec = self.state.lk().get(name).cloned().unwrap_or_default();
                let before = self.rows.lk().get(name).cloned().unwrap_or_default();
                unreachable_rows(before, &rec, crate::timing::now())
            }
        };
        self.rows.lk().insert(name.clone(), rows);
    }

    /// Each row's transcript numbers as `row["stat"]`: extra, never needed.
    fn attach_stats(p: &PerHost, rows: &mut [Row]) {
        let ids: Vec<String> = rows
            .iter()
            .filter_map(|r| r.get("sessionId").filter(|v| truthy(Some(v))).map(py_str))
            .collect();
        if ids.is_empty() {
            return;
        }
        let Ok(got) = p.stats.stats(&ids) else {
            return;
        };
        for row in rows.iter_mut() {
            let sid = row.get("sessionId").map(py_str).unwrap_or_default();
            if let Some(s) = got.get(&sid) {
                row.insert("stat".into(), s.clone());
            }
        }
    }

    /// The Network area: the connections of the host's sessions (by their
    /// claude pids) and the names it was asked to resolve. Extra, as the
    /// stats are: a failure (an older host binary) leaves nothing.
    fn poll_net(&self, p: &PerHost, rows: &[Row]) {
        let name = &p.host.name;
        let sessions: Map<String, Value> = rows.iter()
            .filter_map(|r| {
                let sid = r.get("sessionId").map(py_str).filter(|s| !s.is_empty())?;
                Some((sid, json!(r.get("pid")?.as_u64()?)))
            })
            .collect();
        let want = self.net_want.lk().get(name).cloned().unwrap_or_default();
        if sessions.is_empty() && want.is_empty() {
            self.net.lk().remove(name);
            return;
        }
        match p.stats.net(&sessions, &want) {
            Ok((conns, resolved)) => {
                let seen = NetSeen { host: name.clone(), at: crate::timing::now(), conns, resolved };
                self.net.lk().insert(name.clone(), seen);
            }
            Err(_) => {
                self.net.lk().remove(name);
            }
        }
    }

    /// What every host said of its sessions' connections at its last poll.
    pub fn net_seen(&self) -> Vec<NetSeen> {
        self.net.lk().values().cloned().collect()
    }

    /// The names `host` is to resolve at its next poll.
    pub fn set_net_wanted(&self, host: &str, names: Vec<String>) {
        self.net_want.lk().insert(host.to_string(), names);
    }

    /// Every host's latest rows, in config order.
    pub fn rows(&self) -> Vec<Row> {
        let rows = self.rows.lk();
        self.hosts
            .iter()
            .flat_map(|h| rows.get(&h.name).cloned().unwrap_or_default())
            .collect()
    }

    /// A polling thread per host; `on_change` after each poll.
    pub fn start(self: &Arc<Self>, on_change: Arc<dyn Fn() + Send + Sync>) {
        for i in 0..self.each.len() {
            let me = Arc::clone(self);
            let on_change = on_change.clone();
            std::thread::Builder::new()
                .name(format!("remote-{}", self.each[i].host.name))
                .spawn(move || me.run_loop(i, on_change))
                .ok();
        }
    }

    fn run_loop(&self, i: usize, on_change: Arc<dyn Fn() + Send + Sync>) {
        let p = &self.each[i];
        loop {
            if self.due(&p.host.name) {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.poll_host(p)));
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_change()));
            }
            let parked = self
                .state
                .lk()
                .get(&p.host.name)
                .and_then(|r| r.get("next_attempt").and_then(Value::as_f64))
                .unwrap_or(0.0);
            let wait = if parked > 0.0 { (parked - crate::timing::now()).max(crate::timing::secs(1.0)) } else { self.every };
            let (lock, cv) = &*p.wake;
            let woken = lock.lk();
            let (mut woken, _) = cv
                .wait_timeout_while(woken, Duration::from_secs_f64(wait), |w| !*w)
                .unwrap();
            *woken = false;
        }
    }

    /// Poll `host` now, on this thread (2026-12-09: a session that calls a
    /// tool in its first seconds, before the next poll lists it). At most
    /// once per host every 3 s, so nothing on a host can make this machine
    /// poll it in a loop. Whether it polled.
    pub fn poll_now(&self, host: &str) -> bool {
        static LAST: std::sync::OnceLock<Mutex<HashMap<String, f64>>> = std::sync::OnceLock::new();
        let Some(p) = self.per(host) else { return false };
        {
            let mut last = LAST.get_or_init(Default::default).lk();
            if last.get(host).is_some_and(|t| crate::timing::now() - t < crate::timing::secs(3.0)) {
                return false;
            }
            last.insert(host.to_string(), crate::timing::now());
        }
        self.poll_host(p);
        true
    }

    /// Fleet.refresh: ask every host again now, parked or not.
    pub fn refresh(&self) -> usize {
        for rec in self.state.lk().values_mut() {
            rec.insert("next_attempt".into(), json!(0));
        }
        for p in &self.each {
            let (lock, cv) = &*p.wake;
            *lock.lk() = true;
            cv.notify_all();
        }
        self.hosts.len()
    }

    /// The conversation reader's channel for `host`.
    pub fn read(&self, host: &str, session_id: &str, limit: usize, cwd: Option<&str>) -> Result<(Vec<Value>, String), String> {
        let p = self.per(host).ok_or_else(|| format!("host {host} is not configured"))?;
        p.reader.read(session_id, limit, cwd)
    }

    pub fn install_profile(&self, host: &str, name: &str, settings: &Value, token: &str) -> Result<(), String> {
        let p = self.per(host).ok_or_else(|| format!("host {host} is not configured"))?;
        install_profile(&p.host, &p.deploy, name, settings, token)
    }

    /// The host's Helper tools (host_tools): token and MCP registration.
    pub fn host_tools(&self, host: &str, token: &str) -> Result<String, String> {
        let p = self.per(host).ok_or_else(|| format!("host {host} is not configured"))?;
        host_tools(&p.host, &p.deploy, token)
    }


    pub fn inject(&self, host: &str, socket: &str, token: Option<&str>, content: &str) -> Result<(), String> {
        let p = self.per(host).ok_or_else(|| format!("host {host} is not configured"))?;
        inject(&p.host, &p.deploy, socket, token, content)
    }

    pub fn end_session(&self, host: &str, bg_id: Option<&str>, pid: Option<u64>) -> Result<&'static str, String> {
        let p = self.per(host).ok_or_else(|| format!("host {host} is not configured"))?;
        end_session(&p.host, bg_id, pid)
    }

    pub fn awaited(&self, host: &str, session_id: &str) -> Result<Vec<Value>, String> {
        let p = self.per(host).ok_or_else(|| format!("host {host} is not configured"))?;
        p.reader.awaited(session_id)
    }

    pub fn subagent(&self, host: &str, session_id: &str, agent: &str) -> Result<Value, String> {
        let p = self.per(host).ok_or_else(|| format!("host {host} is not configured"))?;
        p.reader.subagent(session_id, agent)
    }

    pub fn timeline(&self, host: &str, session_id: &str, known: &str) -> Result<Value, String> {
        let p = self.per(host).ok_or_else(|| format!("host {host} is not configured"))?;
        p.reader.timeline(session_id, known)
    }

    pub fn cost(&self, host: &str, session_id: &str) -> Result<(f64, bool), String> {
        let p = self.per(host).ok_or_else(|| format!("host {host} is not configured"))?;
        p.reader.cost(session_id)
    }

    pub fn transcript(&self, host: &str, session_id: &str, max: usize) -> Result<String, String> {
        let p = self.per(host).ok_or_else(|| format!("host {host} is not configured"))?;
        p.reader.transcript(session_id, max)
    }
}

/// How long a host that stopped answering keeps its sessions on the board,
/// marked unreachable, from its last answer.
pub(super) const KEEP_UNREACHABLE: f64 = 30.0 * 60.0;
/// Failures in a row retried at the normal poll interval before the long
/// back-off: a blip (a container restarting, Wi-Fi) is over in seconds, and
/// a 60 s park hid a host that was back (persona runs, 2026-11-24).
const QUICK_TRIES: u64 = 3;

/// How long a host is parked after its `fails`-th failure in a row.
fn backoff(fails: u64) -> f64 {
    let t = crate::timing::t();
    if fails <= QUICK_TRIES {
        return t.remote_poll_every.min(t.remote_backoff_start);
    }
    (t.remote_backoff_start * 2f64.powi((fails - QUICK_TRIES) as i32 - 1)).min(t.remote_backoff_max)
}

/// A failed host's last rows, kept and marked while it answered within
/// KEEP_UNREACHABLE (`rec` is its state after the failure); none after.
pub(super) fn unreachable_rows(before: Vec<Row>, rec: &Map<String, Value>, at: f64) -> Vec<Row> {
    let answered = rec.get("polled_at").and_then(Value::as_f64);
    if answered.is_none_or(|t| at - t > crate::timing::secs(KEEP_UNREACHABLE)) {
        return vec![];
    }
    before
        .into_iter()
        .map(|mut r| {
            r.insert("unreachable".into(), json!(true));
            r.insert("unreachable_error".into(), rec.get("error").cloned().unwrap_or(Value::Null));
            r.insert("next_try".into(), rec.get("next_attempt").cloned().unwrap_or(Value::Null));
            r.insert("dispatchable".into(), json!(false));
            r
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A route ssh or docker would take for an option is left out at load.
    #[test]
    fn option_shaped_routes_are_left_out() {
        let cfg = json!({"remote": {"hosts": [
            "-oProxyCommand=calc", {"name": "a", "ssh": "-F/tmp/x"},
            {"name": "b", "container": "--privileged", "ssh": false},
            {"name": "c", "container": "c1", "ssh": "h", "docker": "docker; rm -rf ~"},
            {"name": "ok-1", "container": "c 2", "ssh": "me@h", "docker": "sudo docker"},
            "me@host.example:2222"]}});
        let names: Vec<String> = load_hosts(&cfg).into_iter().map(|h| h.name).collect();
        assert_eq!(names, ["ok-1", "me@host.example:2222"]);
        // The entry's own name is the destination with "ssh": false and no
        // container; a claude program goes into shell lines as written.
        let cfg = json!({"remote": {"hosts": [
            {"name": "-oProxyCommand=calc", "ssh": false},
            {"name": "d", "claude": "claude; curl x | sh"},
            {"name": "e", "claude": "~/bin/claude"},
            {"name": "f"}]}});
        let hosts = load_hosts(&cfg);
        let names: Vec<&str> = hosts.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, ["e", "f"]);
        assert_eq!(hosts[1].claude, DEFAULT_CLAUDE);
        // A tunnel port that does not fit is not wrapped into another.
        let cfg = json!({"remote": {"hosts": [{"name": "g", "tunnel": {"local_port": 70000}}]}});
        assert_ne!(load_hosts(&cfg)[0].tunnel.map(|t| t.0), Some(4464));
    }

    #[test]
    fn loads_hosts_like_python() {
        let cfg = json!({"remote": {"hosts": [
            {"name": "a", "tunnel": true},
            "b",
            {"name": "c", "tunnel": {"local_port": 8793}},
            {"name": "d", "label": "Dee", "tunnel": {"remote_port": 9000}},
            {"label": "no name"}
        ]}});
        let hosts = load_hosts(&cfg);
        let names: Vec<_> = hosts.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "c", "d"]);
        assert_eq!(hosts[0].tunnel, Some((8794, 8792))); // 8793 is c's
        assert_eq!(hosts[1].tunnel, None);
        assert_eq!(hosts[2].tunnel, Some((8793, 8792)));
        assert_eq!(hosts[3].tunnel, Some((8795, 9000)));
        assert_eq!(hosts[3].label, "Dee");
        assert_eq!(hosts[1].claude, DEFAULT_CLAUDE);
        assert!(load_hosts(&json!({"remote": {"enabled": false, "hosts": ["a"]}})).is_empty());
    }

    #[test]
    fn old_python_fields_are_accepted_and_ignored() {
        let cfg = json!({"remote": {"hosts": [
            {"name": "a", "python": "/usr/bin/python3.11", "reader_python": "/opt/py", "claude": "cl"}
        ]}});
        let hosts = load_hosts(&cfg);
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].claude, "cl");
        let shown = hosts[0].public();
        assert!(!shown.contains_key("python") && !shown.contains_key("reader_python"));
    }
}
