use super::*;

// -- injection and background ---------------------------------------------

/// remote.inject: `content` into a session's inbox on `host`.
pub fn inject(host: &Host, deploy: &Deploy, socket: &str, token: Option<&str>, content: &str) -> Result<(), String> {
    if strip(content).is_empty() {
        return Err("prompt is empty".into());
    }
    let n = content.chars().count();
    if n > crate::inbox::MAX_CONTENT {
        return Err(format!("prompt is {n} chars; the cap is {}", crate::inbox::MAX_CONTENT));
    }
    if !socket.starts_with('/') {
        return Err(format!(
            "not a Unix socket path: {}",
            crate::pyish::py_repr(&Value::from(socket))
        ));
    }
    let Some(token) = token.filter(|t| !t.is_empty()) else {
        return Err("no token for that session".into());
    };
    deploy.ensure()?;
    let cmd = format!("{REMOTE_BIN} inbox-send {}", sh_quote(socket));
    let done = run(&host.name, &cmd, Some(crate::inbox::frames(Some(token), content)), 30.0)?;
    if done.code != 0 {
        return Err(last_line(&text(&done.stderr), format!("ssh exited {}", done.code)));
    }
    Ok(())
}

/// A provider profile on `host` (providers.rs): its settings and the
/// host's token, on stdin to the host's own binary, which writes them under
/// `~/.claude/imperatorium` for its user alone. The key is not sent: the
/// host asks the dispatcher for it, through the tunnel, each time.
pub fn install_profile(host: &Host, deploy: &Deploy, name: &str, settings: &Value, token: &str) -> Result<(), String> {
    if !crate::providers::valid_name(name) {
        return Err(format!("not a provider name: {name}"));
    }
    let Some((_, port)) = host.tunnel else {
        return Err(format!("{} has no tunnel back here, which a provider's key needs", host.name));
    };
    deploy.ensure()?;
    let body = json!({"settings": settings, "token": token, "port": port}).to_string();
    let done = run(&host.name, &format!("{REMOTE_BIN} provider install {name}"), Some(body.into_bytes()), CALL_TIMEOUT)?;
    if done.code != 0 {
        return Err(format!("installing {name} there: {}", last_line(&text(&done.stderr), format!("ssh exited {}", done.code))));
    }
    Ok(())
}

/// Pure: the `--settings` argument for a profile installed on a host,
/// double-quoted so the host expands $HOME (the name is a plain word).
pub fn host_settings_arg(name: &str) -> String {
    format!("--settings \"$HOME/.claude/imperatorium/profiles/{name}.settings.json\"")
}

/// remote.start_background: `claude --bg` in `cwd` on `host`; on a provider
/// profile installed there when `options` names one (`remote_profile`).
pub fn start_background(host: &Host, cwd: &str, prompt: &str, options: &Map<String, Value>) -> Result<Value, String> {
    if strip(prompt).is_empty() {
        return Err("prompt is empty".into());
    }
    let argv = crate::background::build_command(prompt, options);
    let profile = options
        .get("remote_profile")
        .and_then(Value::as_str)
        .filter(|n| crate::providers::valid_name(n))
        .map(|n| format!("{} ", host_settings_arg(n)))
        .unwrap_or_default();
    // The claude path is deliberately not quoted: it comes from config,
    // written with $HOME, and quoting would stop the host expanding it.
    let cmd = format!(
        "cd {} && {} {profile}{}",
        sh_quote(cwd),
        host.claude,
        argv[1..].iter().map(|a| sh_quote(a)).collect::<Vec<_>>().join(" ")
    );
    let done = run(&host.name, &cmd, None, 120.0)?;
    let stdout = text(&done.stdout);
    let output = strip(&(stdout.clone() + &text(&done.stderr))).to_string();
    if done.code != 0 {
        return Err(if output.is_empty() {
            format!("ssh exited {}", done.code)
        } else {
            take(&output, 300)
        });
    }
    let Some(id) = crate::background::parse_id(&stdout) else {
        return Err(format!("started, but no session id was printed: {}", take(&output, 200)));
    };
    Ok(json!({"id": id, "host": host.name, "output": take(&output, 400)}))
}

/// remote.end_session: end a session running on `host`. A `claude --bg` one
/// (`bg_id`) through `claude stop`, which its supervisor honours - killed,
/// it is started again; any other by SIGTERM to its pid, and only while that
/// pid is still a claude (it may have ended and the number been reused since
/// the last poll). How it went: "stopped", "ended", or "gone" (nothing ran).
pub fn end_session(host: &Host, bg_id: Option<&str>, pid: Option<u64>) -> Result<&'static str, String> {
    let cmd = match (bg_id, pid) {
        (Some(id), _) => {
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return Err(format!("not a background session id: {id}"));
            }
            format!("{} stop {}", host.claude, sh_quote(id))
        }
        (None, Some(pid)) => format!(
            "if ps -o args= -p {pid} 2>/dev/null | grep -q claude; then kill -TERM {pid} && echo ended; else echo gone; fi"
        ),
        (None, None) => return Ok("gone"),
    };
    let done = run(&host.name, &cmd, None, CALL_TIMEOUT)?;
    if done.code != 0 {
        let said = strip(&(text(&done.stdout) + &text(&done.stderr))).to_string();
        return Err(if said.is_empty() { format!("ssh exited {}", done.code) } else { take(&said, 300) });
    }
    Ok(match bg_id {
        Some(_) => "stopped",
        None if strip(&text(&done.stdout)).ends_with("gone") => "gone",
        None => "ended",
    })
}

/// Set up a host's tools (host_tools_main) from here: its binary first.
pub fn host_tools(host: &Host, deploy: &Deploy, token: &str) -> Result<String, String> {
    let Some((_, port)) = host.tunnel else {
        return Err(format!("{} has no tunnel back here", host.name));
    };
    deploy.ensure()?;
    let body = json!({"token": token, "port": port, "claude": host.claude}).to_string();
    let done = run(&host.name, &format!("{REMOTE_BIN} host-tools"), Some(body.into_bytes()), CALL_TIMEOUT)?;
    let said: Value = serde_json::from_str(text(&done.stdout).trim()).unwrap_or(Value::Null);
    if done.code != 0 || said["ok"] != json!(true) {
        return Err(said["error"].as_str().map(str::to_string)
            .unwrap_or_else(|| last_line(&text(&done.stderr), format!("ssh exited {}", done.code))));
    }
    Ok(format!("mcp {}, mod {}", said["mcp"].as_str().unwrap_or(""), said["mod"].as_str().unwrap_or("not reported (an older binary there)")))
}
