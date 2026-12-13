use super::*;

// -- the host's side ------------------------------------------------------

/// `imperatorium remote-channel`: run on a host over SSH. JSON lines in,
/// JSON lines out: {"id", "op": "read", "session", "limit"} answers
/// {"id", "ok", "items", "title"}; {"id", "op": "stats", "sessions"}
/// answers {"id", "ok", "stats": {sid: numbers}}.
pub fn channel_main() -> i32 {
    const KEEP: &[&str] = &[
        "cache",
        "context_tokens",
        "model_id",
        "last_reply_at",
        "tokens",
        "agents",
        "shells",
        "monitors",
        "wakeups",
    ];
    let stats = crate::sessionstat::Reader::new();
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if strip(&line).is_empty() {
            continue;
        }
        let req: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let reply = match req.get("op").and_then(Value::as_str) {
            Some("read") => {
                let sid = req.get("session").map(py_str).unwrap_or_default();
                let limit = req.get("limit").and_then(Value::as_u64).unwrap_or(60) as usize;
                match crate::sessions::chain_json(&sid) {
                    Ok(chain) => {
                        let chain = chain.as_array().cloned().unwrap_or_default();
                        let items = crate::conversation::to_items(
                            &crate::conversation::messages(&chain),
                            limit,
                            true,
                        );
                        let info = crate::sessions::info_json(&sid);
                        let title = info
                            .get("custom_title")
                            .filter(|t| truthy(Some(t)))
                            .or_else(|| info.get("summary").filter(|t| truthy(Some(t))))
                            .map(py_str)
                            .unwrap_or_default();
                        json!({"id": id, "ok": true, "items": items, "title": title})
                    }
                    Err(e) => json!({"id": id, "ok": false, "error": format!("RuntimeError: {e}")}),
                }
            }
            Some("stats") => {
                let t = crate::timing::now();
                let mut got = Map::new();
                for sid in req.get("sessions").and_then(Value::as_array).into_iter().flatten() {
                    let sid = py_str(sid);
                    if let Some(Value::Object(one)) = stats.read(&sid, t) {
                        let kept: Map<String, Value> = KEEP
                            .iter()
                            .filter_map(|k| one.get(*k).map(|v| (k.to_string(), v.clone())))
                            .collect();
                        got.insert(sid, Value::Object(kept));
                    }
                }
                json!({"id": id, "ok": true, "stats": got})
            }
            Some("awaited") => {
                let sid = req.get("session").map(py_str).unwrap_or_default();
                let t = crate::timing::now();
                let stat = stats.read(&sid, t).unwrap_or_else(|| json!({}));
                let ran = stat.get("finished").and_then(Value::as_array).is_some_and(|f| {
                    f.iter().any(|x| x.get("kind").and_then(Value::as_str) == Some("agents"))
                });
                let agents = if truthy(stat.get("agents")) || ran {
                    crate::taskout::subagents_dir(crate::sessionstat::transcript_path(&sid).as_deref())
                } else {
                    None
                };
                let folder = crate::taskout::tasks_dir(&sid);
                let tasks = crate::taskout::awaited(&stat, folder.as_deref(), agents.as_deref());
                json!({"id": id, "ok": true, "tasks": tasks})
            }
            Some("subagent") => {
                let sid = req.get("session").map(py_str).unwrap_or_default();
                let agent = req.get("agent").map(py_str).unwrap_or_default();
                let mut v = crate::taskout::subagent_view(&sid, &agent, crate::timing::now());
                v.as_object_mut().unwrap().insert("id".into(), id.clone());
                v
            }
            Some("timeline") => {
                let sid = req.get("session").map(py_str).unwrap_or_default();
                let known = req.get("sig").map(py_str).unwrap_or_default();
                let mut v = crate::timeline::of_session(&sid, &known);
                v.as_object_mut().unwrap().insert("id".into(), id.clone());
                v
            }
            // A session's cost, priced here from its transcript (the copy every
            // reader takes, under this host's CLAUDE_CONFIG_DIR): the
            // dispatcher gets the total, not the file (2026-12-12, D1/D7).
            Some("cost") => {
                let sid = req.get("session").map(py_str).unwrap_or_default();
                match crate::sessionstat::transcript_path(&sid).and_then(|p| std::fs::read(p).ok()) {
                    Some(bytes) => {
                        let (cost, priced) = crate::costs::transcript_cost(&String::from_utf8_lossy(&bytes));
                        json!({"id": id, "ok": true, "cost": cost, "priced": priced})
                    }
                    None => json!({"id": id, "ok": false, "error": "no conversation"}),
                }
            }
            // The tail of a session's transcript, up to `max` bytes.
            Some("transcript") => {
                let sid = req.get("session").map(py_str).unwrap_or_default();
                let max = req.get("max").and_then(Value::as_u64).unwrap_or(16_000_000) as usize;
                match crate::sessionstat::transcript_path(&sid).and_then(|p| std::fs::read(p).ok()) {
                    Some(bytes) => {
                        let tail = &bytes[bytes.len().saturating_sub(max)..];
                        json!({"id": id, "ok": true, "text": String::from_utf8_lossy(tail)})
                    }
                    None => json!({"id": id, "ok": false, "error": "no conversation"}),
                }
            }
            // The Network area (network.rs): each session's connections,
            // from its claude process down, and the names asked for
            // resolved here, where the sessions resolve them.
            Some("net") => {
                let roots: Vec<(String, u32)> = req.get("sessions").and_then(Value::as_object).into_iter().flatten()
                    .filter_map(|(sid, pid)| Some((sid.clone(), u32::try_from(pid.as_u64()?).ok()?)))
                    .collect();
                let conns: Map<String, Value> = crate::network::connections(&roots).into_iter()
                    .map(|(sid, list)| (sid, Value::Array(list.iter().take(200).map(crate::network::Conn::json).collect())))
                    .collect();
                let names: Vec<String> = req.get("resolve").and_then(Value::as_array).into_iter().flatten()
                    .filter_map(Value::as_str).filter(|n| crate::network::clean_host(n).is_some()).map(str::to_string).collect();
                json!({"id": id, "ok": true, "conns": conns, "resolved": crate::network::resolve_all(&names)})
            }
            _ => json!({"id": id, "ok": false, "error": "ValueError: unknown op"}),
        };
        if writeln!(out, "{reply}").and_then(|_| out.flush()).is_err() {
            break;
        }
    }
    0
}

/// `imperatorium hook-relay [--port N]`, inside a container: the hooks'
/// endpoint (127.0.0.1:N/hook, the hooks' default 8792), each body printed
/// as one JSON line for the dispatcher reading this process's stdout. It
/// prints `ready` once listening and leaves when its stdin closes.
pub fn hook_relay_main(args: &[String]) -> i32 {
    let port = args
        .iter()
        .position(|a| a == "--port")
        .and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(DEFAULT_REMOTE_HOOK_PORT);
    let server = match tiny_http::Server::http(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("hook-relay: cannot listen on 127.0.0.1:{port}: {e}");
            return 1;
        }
    };
    std::thread::spawn(|| {
        let mut sink = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut sink);
        std::process::exit(0);
    });
    let out = Arc::new(Mutex::new(std::io::stdout()));
    {
        let mut o = out.lk();
        if writeln!(o, "ready").and_then(|_| o.flush()).is_err() {
            return 1;
        }
    }
    let reply = |request: tiny_http::Request, code: u16, body: Value| {
        let header = tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap();
        let _ = request.respond(
            tiny_http::Response::from_string(body.to_string()).with_status_code(code).with_header(header),
        );
    };
    for mut request in server.incoming_requests() {
        let path = request.url().split('?').next().unwrap_or("").trim_end_matches('/').to_string();
        if request.method() != &tiny_http::Method::Post || path != "/hook" {
            reply(request, 404, json!({"error": "no such path"}));
            continue;
        }
        let mut raw = Vec::new();
        let _ = Read::take(request.as_reader(), 4 * 1024 * 1024 + 1).read_to_end(&mut raw);
        let Ok(v) = serde_json::from_slice::<Value>(&raw) else {
            reply(request, 400, json!({"error": "body is not JSON"}));
            continue;
        };
        if raw.len() > 4 * 1024 * 1024 || !v.is_object() {
            reply(request, 413, json!({"error": "body must be a JSON object under 4 MiB"}));
            continue;
        }
        {
            let mut o = out.lk();
            if writeln!(o, "{v}").and_then(|_| o.flush()).is_err() {
                return 0;
            }
        }
        reply(request, 200, json!({"ok": true}));
    }
    0
}

/// `imperatorium inbox-send SOCKET`: the frames on stdin, written to a
/// session's inbox socket on this host.
pub fn inbox_send_main(args: &[String]) -> i32 {
    let Some(socket) = args.first() else {
        eprintln!("usage: imperatorium inbox-send SOCKET < frames");
        return 2;
    };
    let mut data = Vec::new();
    if std::io::stdin().read_to_end(&mut data).is_err() || data.is_empty() {
        eprintln!("nothing to send");
        return 2;
    }
    match crate::inbox::write_raw(socket, &data) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// `imperatorium host-tools`, on a host, over SSH (2026-12-08): what lets
/// that host's sessions use the Helper and request tools. Reads `{token,
/// port, claude}` on stdin; keeps the token (the one `/provider/key` takes,
/// now also the tunnel's tool paths), installs the mod (install_host_mod,
/// 2026-12-09), and registers `imperatorium mcp` with Claude Code at user
/// scope, pointed at the tunnel's port - unless the registration there
/// already is that. Prints `{ok, mcp: "added" | "unchanged", mod, error?}`.
pub fn host_tools_main() -> i32 {
    let mut raw = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut raw);
    let say = |v: Value| {
        println!("{v}");
        if v["ok"] == json!(true) { 0 } else { 1 }
    };
    let Ok(p) = serde_json::from_str::<Value>(&raw) else {
        return say(json!({"ok": false, "error": "expected {token, port, claude} on stdin"}));
    };
    let (Some(token), Some(port)) = (p["token"].as_str().filter(|t| t.len() >= 16), p["port"].as_u64()) else {
        return say(json!({"ok": false, "error": "a token and a port are needed"}));
    };
    if let Err(e) = crate::providers::write_host_token(token) {
        return say(json!({"ok": false, "error": format!("keeping the token: {e}")}));
    }
    let claude = p["claude"].as_str().filter(|c| !c.is_empty()).unwrap_or("claude");
    let claude = claude.replace("$HOME", &std::env::var("HOME").unwrap_or_default());
    // The mod (2026-12-09): a failure there is said, and the MCP
    // registration still made.
    let module = match crate::install::install_host_mod(token, port as u16, &claude) {
        Ok(m) => m,
        Err(e) => format!("failed: {e}"),
    };
    let hooks = refresh_host_hooks();
    match register_host_mcp(&claude, port) {
        Ok(m) => say(json!({"ok": true, "mcp": m, "mod": module, "hooks": hooks})),
        Err(e) => say(json!({"ok": false, "error": e, "mod": module, "hooks": hooks})),
    }
}

/// The host's hooks kept as this build installs them (2026-12-12: the tool
/// hooks joined, for the Network area) - only where `remote add` put ours,
/// never on a host where they were taken out. Backed up before a change.
fn refresh_host_hooks() -> String {
    let Ok(home) = std::env::var("HOME") else { return "no HOME".into() };
    let path = std::path::PathBuf::from(&home).join(".claude").join("settings.json");
    let mut settings = match crate::claude_settings::load_settings(&path) {
        Ok(s) => s,
        Err(e) => return format!("failed: {e}"),
    };
    if !crate::claude_settings::has_our_hooks(&settings) {
        return "not installed".into();
    }
    let before = crate::pyish::json_dumps_indent(&Value::Object(settings.clone()), 2) + "\n";
    let binary = format!("{home}/.claude/imperatorium/bin/imperatorium");
    let changes = crate::claude_settings::apply_remote_hooks(&mut settings, false, &binary);
    let after = crate::pyish::json_dumps_indent(&Value::Object(settings), 2) + "\n";
    if after == before {
        return "unchanged".into();
    }
    let backup = path.with_file_name(format!("settings.json.imperatorium-{}.bak", crate::claude_settings::stamp()));
    if let Err(e) = std::fs::copy(&path, &backup) {
        return format!("failed: backing up: {e}");
    }
    match crate::paths::write_atomic(&path, after.as_bytes()) {
        Ok(()) => format!("updated ({})", changes.join(", ")),
        Err(e) => format!("failed: {e}"),
    }
}

/// `imperatorium mcp` registered with the host's Claude Code at user scope,
/// pointed at the tunnel's port: "added" or "unchanged".
fn register_host_mcp(claude: &str, port: u64) -> Result<&'static str, String> {
    let exe = std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let env_arg = format!("IMPERATORIUM_TUNNEL_PORT={port}");
    let got = std::process::Command::new(claude).args(["mcp", "get", "imperatorium"]).output();
    if let Ok(o) = &got {
        let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        if o.status.success() && said.contains(&exe) && said.contains(&env_arg) {
            return Ok("unchanged");
        }
    }
    let _ = std::process::Command::new(claude).args(["mcp", "remove", "--scope", "user", "imperatorium"]).output();
    let added = std::process::Command::new(claude)
        .args(["mcp", "add", "imperatorium", "--scope", "user", "-e", &env_arg, "--", &exe, "mcp"])
        .output();
    match added {
        Ok(o) if o.status.success() => Ok("added"),
        Ok(o) => Err(format!("claude mcp add: {}", crate::pyish::take(String::from_utf8_lossy(&o.stderr).trim(), 300))),
        Err(e) => Err(format!("running {claude}: {e}")),
    }
}
