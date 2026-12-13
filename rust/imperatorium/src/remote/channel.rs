use super::*;

/// A host's `net` answer: ({session id: [conn]}, {name: [address]}).
pub type NetAnswer = (Map<String, Value>, Map<String, Value>);

// -- channels -------------------------------------------------------------

enum Line {
    Out(String),
    Err(String),
    OutEnd,
    ErrEnd,
}

pub(super) struct Live {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<Line>,
}

pub(super) struct ChannelState {
    pub(super) live: Option<Live>,
    seq: u64,
    failed_at: f64,
    error: Option<String>,
}

/// One long-lived `imperatorium remote-channel` on a host. Requests are
/// serialised; a request that times out kills the channel rather than
/// leaving its reply to be mistaken for the next one's.
pub struct Channel {
    host: String,
    deploy: Arc<Deploy>,
    pub(super) state: Mutex<ChannelState>,
}

impl Channel {
    pub fn new(host: &str, deploy: Arc<Deploy>) -> Self {
        Channel {
            host: host.into(),
            deploy,
            state: Mutex::new(ChannelState {
                live: None,
                seq: 0,
                failed_at: 0.0,
                error: None,
            }),
        }
    }

    fn start(&self) -> Result<Live, String> {
        self.deploy.ensure()?;
        let (program, args) = argv_for(&self.host, &format!("{REMOTE_BIN} remote-channel"));
        let mut child = spawn(&program, &args, true)?;
        let stdin = child.stdin.take().unwrap();
        let (tx, rx) = channel();
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        let t1 = tx.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(out).lines() {
                match line {
                    Ok(l) => {
                        if t1.send(Line::Out(l)).is_err() {
                            return;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = t1.send(Line::OutEnd);
        });
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(err).lines() {
                match line {
                    Ok(l) => {
                        if tx.send(Line::Err(l)).is_err() {
                            return;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = tx.send(Line::ErrEnd);
        });
        Ok(Live {
            child,
            stdin,
            lines: rx,
        })
    }

    fn stop(st: &mut ChannelState, error: Option<String>) {
        if let Some(mut live) = st.live.take() {
            let _ = live.child.kill();
            let _ = live.child.wait();
        }
        st.failed_at = crate::timing::now();
        st.error = error;
    }

    /// What a dying channel wrote to stderr, waiting briefly for it.
    fn last_words(lines: &Receiver<Line>, said: &mut Vec<String>) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match lines.recv_timeout(left) {
                Ok(Line::Err(l)) if !strip(&l).is_empty() => said.push(strip(&l).to_string()),
                Ok(Line::ErrEnd) | Err(_) => break,
                Ok(_) => {}
            }
        }
    }

    /// One request and its reply.
    pub fn call(&self, mut req: Map<String, Value>, timeout: f64) -> Result<Map<String, Value>, String> {
        let mut st = self.state.lk();
        if st.live.is_none() {
            // A host that just failed is not re-dialled on every poll.
            if let Some(e) = &st.error {
                if crate::timing::now() - st.failed_at < crate::timing::t().remote_channel_retry {
                    return Err(e.clone());
                }
            }
            match self.start() {
                Ok(live) => st.live = Some(live),
                Err(e) => {
                    Self::stop(&mut st, Some(e.clone()));
                    return Err(e);
                }
            }
        }
        st.seq += 1;
        let seq = st.seq;
        req.insert("id".into(), json!(seq));
        let line = serde_json::to_string(&Value::Object(req)).unwrap() + "\n";
        let wrote = {
            let live = st.live.as_mut().unwrap();
            live.stdin.write_all(line.as_bytes()).and_then(|_| live.stdin.flush())
        };
        if let Err(e) = wrote {
            let mut said = Vec::new();
            Self::last_words(&st.live.as_ref().unwrap().lines, &mut said);
            let why = said.last().cloned().unwrap_or_else(|| format!("channel closed: {e}"));
            let why = take(&why, 200);
            Self::stop(&mut st, Some(why.clone()));
            self.deploy.doubt();
            return Err(why);
        }
        let deadline = Instant::now() + Duration::from_secs_f64(timeout);
        let mut stderr = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let got = st.live.as_ref().unwrap().lines.recv_timeout(left);
            match got {
                Err(RecvTimeoutError::Timeout) => {
                    let why = format!("no reply in {}s", g(timeout));
                    Self::stop(&mut st, Some(why.clone()));
                    return Err(why);
                }
                Ok(Line::Err(l)) => {
                    if !strip(&l).is_empty() {
                        stderr.push(strip(&l).to_string());
                    }
                }
                Ok(Line::ErrEnd) => {}
                Ok(Line::OutEnd) | Err(RecvTimeoutError::Disconnected) => {
                    Self::last_words(&st.live.as_ref().unwrap().lines, &mut stderr);
                    let why = take(stderr.last().map(String::as_str).unwrap_or("reader exited"), 200);
                    Self::stop(&mut st, Some(why.clone()));
                    // Perhaps the binary went missing: check it again.
                    self.deploy.doubt();
                    return Err(why);
                }
                Ok(Line::Out(l)) => {
                    let Ok(Value::Object(reply)) = serde_json::from_str::<Value>(&l) else {
                        continue; // stray output from the host's shell
                    };
                    if reply.get("id").and_then(Value::as_u64) != Some(seq) {
                        continue; // a reply to a request that already timed out
                    }
                    st.error = None;
                    if !truthy(reply.get("ok")) {
                        return Err(reply
                            .get("error")
                            .filter(|e| truthy(Some(e)))
                            .map(py_str)
                            .unwrap_or_else(|| "read failed".into()));
                    }
                    return Ok(reply);
                }
            }
        }
    }

    /// Reader.read: {items, title} for a session on this host.
    pub fn read(&self, session_id: &str, limit: usize, cwd: Option<&str>) -> Result<(Vec<Value>, String), String> {
        let mut req = json!({"op": "read", "session": session_id, "limit": limit})
            .as_object()
            .unwrap()
            .clone();
        if let Some(c) = cwd.filter(|c| !c.is_empty()) {
            req.insert("cwd".into(), json!(c));
        }
        let reply = self.call(req, READ_TIMEOUT)?;
        let items = reply.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let title = reply
            .get("title")
            .filter(|t| truthy(Some(t)))
            .map(py_str)
            .unwrap_or_default();
        Ok((items, title))
    }

    /// The task list, read on the host (taskout.awaited there).
    pub fn awaited(&self, session_id: &str) -> Result<Vec<Value>, String> {
        let req = json!({"op": "awaited", "session": session_id}).as_object().unwrap().clone();
        let reply = self.call(req, READ_TIMEOUT)?;
        Ok(reply.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default())
    }

    /// A subagent as a chat, read on the host (taskout.subagent_view there).
    pub fn subagent(&self, session_id: &str, agent: &str) -> Result<Value, String> {
        let req = json!({"op": "subagent", "session": session_id, "agent": agent})
            .as_object()
            .unwrap()
            .clone();
        let mut reply = self.call(req, READ_TIMEOUT)?;
        reply.remove("id");
        Ok(Value::Object(reply))
    }

    /// The session timeline, read on the host (timeline.of_session there).
    pub fn timeline(&self, session_id: &str, known: &str) -> Result<Value, String> {
        let req = json!({"op": "timeline", "session": session_id, "sig": known}).as_object().unwrap().clone();
        let mut reply = self.call(req, READ_TIMEOUT)?;
        reply.remove("id");
        Ok(Value::Object(reply))
    }

    /// A session's cost, priced on the host: (dollars, every message priced).
    pub fn cost(&self, session_id: &str) -> Result<(f64, bool), String> {
        let req = json!({"op": "cost", "session": session_id}).as_object().unwrap().clone();
        let reply = self.call(req, READ_TIMEOUT)?;
        Ok((reply.get("cost").and_then(Value::as_f64).unwrap_or(0.0), reply.get("priced") == Some(&json!(true))))
    }

    /// The tail of a session's transcript on the host, up to `max` bytes.
    pub fn transcript(&self, session_id: &str, max: usize) -> Result<String, String> {
        let req = json!({"op": "transcript", "session": session_id, "max": max}).as_object().unwrap().clone();
        let reply = self.call(req, READ_TIMEOUT)?;
        Ok(reply.get("text").and_then(Value::as_str).unwrap_or("").to_string())
    }

    /// The Network area (network.rs): the connections of these sessions'
    /// process trees on the host ({session id: claude pid}) and these names
    /// resolved there, as ({session id: [conn]}, {name: [address]}). A host
    /// binary older than this answers "unknown op": an error, so nothing.
    pub fn net(&self, sessions: &Map<String, Value>, resolve: &[String]) -> Result<NetAnswer, String> {
        let req = json!({"op": "net", "sessions": sessions, "resolve": resolve}).as_object().unwrap().clone();
        let reply = self.call(req, STATS_TIMEOUT)?;
        let obj = |k: &str| reply.get(k).and_then(Value::as_object).cloned().unwrap_or_default();
        Ok((obj("conns"), obj("resolved")))
    }

    /// Stats.read: {session id: numbers} for those it has a transcript of.
    pub fn stats(&self, ids: &[String]) -> Result<Map<String, Value>, String> {
        let req = json!({"op": "stats", "sessions": ids}).as_object().unwrap().clone();
        let reply = self.call(req, STATS_TIMEOUT)?;
        Ok(reply.get("stats").and_then(Value::as_object).cloned().unwrap_or_default())
    }
}
