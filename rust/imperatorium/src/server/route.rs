//! Routing: GET dispatch (handle) and POST dispatch (post, post_api).

use super::*;

impl Shared {
    /// Handler._post_api, for the routes that change only the dispatcher's
    /// own state. The rest (resume, new, close, worktree, settings, remote)
    /// act on sessions, terminals or files and come later in step 2.
    fn post_api(
        &self,
        store: &crate::store::Store,
        path: &str,
        p: &Map<String, Value>,
        from_window: bool,
    ) -> Value {
        match path {
            "/api/prefs" => {
                let allowed: Map<String, Value> = ["pinned", "archived", "group", "filter"]
                    .iter()
                    .filter_map(|k| p.get(*k).map(|v| (k.to_string(), v.clone())))
                    .collect();
                json!({"ok": true, "prefs": store.set_prefs(&allowed)})
            }
            "/api/notify" => {
                let channel = p.get("channel").cloned().unwrap_or(Value::Null);
                let name = channel.as_str().unwrap_or("");
                if name != "ntfy" && name != "speak" {
                    return json!({"ok": false, "error": format!("no such channel: {}",
                        if channel.is_null() { "None".to_string() } else { crate::pyish::py_str(&channel) })});
                }
                let mut saved = self
                    .state()
                    .get("prefs")
                    .and_then(|x| x.get("notify"))
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                saved.insert(name.into(), json!(truthy(p.get("enabled"))));
                let mut change = Map::new();
                change.insert("notify".into(), Value::Object(saved));
                store.set_prefs(&change);
                let mut out = self.api_notify();
                out["ok"] = json!(true);
                out
            }
            "/api/unqueue" => {
                let sid = p
                    .get("session")
                    .map(crate::pyish::py_str)
                    .unwrap_or_default();
                let ok = store.unqueue(&sid, p.get("id").unwrap_or(&Value::Null));
                self.invalidate();
                // As the Python twin answered: the window says why (gone).
                json!({"ok": ok})
            }
            "/api/queue/move" => {
                let sid = p
                    .get("session")
                    .map(crate::pyish::py_str)
                    .unwrap_or_default();
                let by = p.get("by").and_then(Value::as_i64).unwrap_or(0);
                if by == 0 {
                    return json!({"ok": false, "error": "by is -1 (earlier) or 1 (later)"});
                }
                let ok = store.move_queued(&sid, p.get("id").unwrap_or(&Value::Null), by);
                self.invalidate();
                if ok {
                    json!({"ok": true, "queue": store.queued(&sid)})
                } else {
                    json!({"ok": false, "error": "that prompt is no longer queued - it was sent or cancelled"})
                }
            }
            "/api/dismiss" => self.dismiss_session(store, p.get("session_id")),
            "/api/reviewed" => {
                // Control.mark_reviewed.
                let sid = p.get("session_id").and_then(Value::as_str).unwrap_or("");
                let Some(row) = self.row(sid).filter(|_| !sid.is_empty()) else {
                    return json!({"ok": false, "error": "no such session"});
                };
                if !truthy(row.get("attention")) {
                    return json!({"ok": true, "reviewed": truthy(row.get("reviewed"))});
                }
                if registry::in_progress(&row) {
                    // Work still going cannot have been reviewed; the window
                    // checks too, but its copy of the row can be a second old.
                    return json!({"ok": true, "reviewed": false, "in_progress": true});
                }
                store.mark_reviewed(sid, Self::now());
                self.invalidate();
                json!({"ok": true, "reviewed": true})
            }
            "/api/unreviewed" => {
                // Undoes /api/reviewed: the session shows as it did before
                // you looked (waiting, complete...) until it is reviewed again.
                let sid = p.get("session_id").and_then(Value::as_str).unwrap_or("");
                if sid.is_empty() || self.row(sid).is_none() {
                    return json!({"ok": false, "error": "no such session"});
                }
                let was = store.unmark_reviewed(sid);
                self.invalidate();
                json!({"ok": true, "unreviewed": was})
            }
            "/api/queue" => {
                let prompt = p.get("prompt").and_then(Value::as_str).unwrap_or("");
                if crate::pyish::strip(prompt).is_empty() {
                    return json!({"ok": false, "error": "no prompt"});
                }
                let sid = p.get("session_id").and_then(Value::as_str).unwrap_or("");
                if self.row(sid).is_none() {
                    return json!({"ok": false, "error": "no such session"});
                }
                self.enqueue(store, sid, prompt, from_window)
            }
            _ => json!({"ok": false, "error": "no such path"}),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn post(
        &self,
        path: &str,
        origin: Option<&str>,
        ctype: Option<&str>,
        body: &[u8],
        port: u16,
        window: Option<&str>,
        mod_token: Option<&str>,
    ) -> (u16, Body) {
        const MAX_BODY: usize = 4 * 1024 * 1024;
        if let Some(o) = origin {
            if o != format!("http://127.0.0.1:{port}") && o != format!("http://localhost:{port}") {
                return (
                    403,
                    Body::Json(json!({"error": "cross-origin requests are refused"})),
                );
            }
        }
        if path == "/api/transcribe" {
            // Raw audio, not JSON (Handler._read_binary).
            if body.is_empty() || body.len() > MAX_BODY * 8 {
                return (413, Body::Json(json!({"error": "body out of range"})));
            }
            return (200, Body::Json(self.transcribe(body)));
        }
        let ctype = ctype.unwrap_or("").split(';').next().unwrap_or("").trim();
        if ctype != "application/json" {
            return (
                415,
                Body::Json(json!({"error": "expected application/json"})),
            );
        }
        if body.is_empty() || body.len() > MAX_BODY {
            return (
                413,
                Body::Json(json!({"error": format!("body must be 1..{MAX_BODY} bytes")})),
            );
        }
        let Ok(payload) = std::str::from_utf8(body)
            .map_err(|_| ())
            .and_then(|t| serde_json::from_str::<Value>(t).map_err(|_| ()))
        else {
            return (400, Body::Json(json!({"error": "body is not JSON"})));
        };
        let empty = Map::new();
        let object = payload.as_object();
        const API: &[&str] = &[
            "/api/queue",
            "/api/queue/move",
            "/api/unqueue",
            "/api/worktree",
            "/api/resume",
            "/api/spawn",
            "/api/new",
            "/api/close",
            "/api/dismiss",
            "/api/reviewed",
            "/api/unreviewed",
            "/api/prefs",
            "/api/notify",
            "/api/settings",
            "/api/remote/refresh",
            "/api/remote/test",
            "/api/remote/add",
            "/api/remote/restart",
            "/api/remote/remove",
            "/api/service",
            "/api/voice/fetch",
            "/api/remote/key",
            "/api/open_path",
            "/api/stop",
            "/api/stop_all",
            "/api/task_stop",
            "/api/fleet/watch",
            "/api/fleet/action",
            "/api/ask",
            "/api/providers/key",
            "/api/providers/save",
            "/api/providers/refresh",
            "/api/session/switch",
            "/api/helper",
            "/api/helper/stop",
            "/api/helper/send",
            "/api/helper/release",
            "/api/relay",
            "/api/relay/stop",
            "/api/relay/plan",
        ];
        if API.contains(&path) && object.is_none() {
            return (400, Body::Json(json!({"error": "expected an object"})));
        }
        let p = object.unwrap_or(&empty);
        let from_window = origin.is_some()
            && window.is_some_and(|w| w.as_bytes() == self.window_token.as_bytes());
        if path == "/api/mod/beat" || path == "/api/mod/check" {
            if object.is_none() {
                return (400, Body::Json(json!({"error": "expected an object"})));
            }
            let Some(link) = self.modlink.as_ref().filter(|l| l.authentic(mod_token)) else {
                return (
                    403,
                    Body::Json(json!({"ok": false, "error": "not the Imperatorium mod"})),
                );
            };
            let out = if path == "/api/mod/beat" {
                self.mod_beat(link, p)
            } else {
                self.mod_check(p)
            };
            return (200, Body::Json(out));
        }
        match path {
            "/permission/park" => {
                // This machine's hook: only a tunnel's listener names a host.
                let mut p = p.clone();
                p.remove("_host");
                return (200, Body::Json(self.park_request(&p)));
            }
            "/api/decide" => {
                let who = p
                    .get("who")
                    .filter(|v| truthy(Some(v)))
                    .cloned()
                    .unwrap_or(json!("window"));
                let ok = self.pending.decide(
                    p.get("id").unwrap_or(&Value::Null),
                    p.get("verdict").unwrap_or(&Value::Null),
                    who,
                    p.get("answers"),
                );
                if ok {
                    self.invalidate(); // other windows drop it from their bar now
                }
                return (if ok { 200 } else { 409 }, Body::Json(json!({"ok": ok})));
            }
            _ => {}
        }
        match path {
            "/hook" => (200, Body::Json(self.on_hook(p, None))),
            // {"preview": true} looks for a preview instead of a release: only
            // ever asked for by hand (Settings > Updates), never by the daily check.
            "/api/update/check" => {
                let cfg = self.config();
                let d = if truthy(p.get("preview")) { self.updates.check_preview(&cfg) } else { self.updates.check(&cfg) };
                (200, Body::Json(d))
            }
            "/api/update/apply" => {
                if !from_window {
                    return (403, Body::Json(json!({"ok": false, "error": "only the Imperatorium window installs an update"})));
                }
                if self.store.is_none() {
                    return (200, Body::Json(json!({"ok": false, "error": "a read-only shadow changes nothing"})));
                }
                let log = self.state_dir().join("update.log");
                // {preview}, {version: "0.4.0"} or {rollback: true}; none, the release.
                let what = if truthy(p.get("rollback")) {
                    crate::update::Install::Rollback
                } else if let Some(v) = p.get("version").and_then(Value::as_str) {
                    crate::update::Install::Version(v.to_string())
                } else if truthy(p.get("preview")) {
                    crate::update::Install::Preview
                } else {
                    crate::update::Install::Release
                };
                (200, Body::Json(self.updates.apply(&log, what)))
            }
            // Settings' service controls, dictation download and host
            // removal (admin.rs): each runs `imperatorium ...`, the window's alone.
            "/api/service" | "/api/voice/fetch" | "/api/remote/remove" => {
                if !from_window {
                    return (403, Body::Json(json!({"ok": false, "error": "only the Imperatorium window"})));
                }
                if self.store.is_none() {
                    return (200, Body::Json(json!({"ok": false, "error": "a read-only shadow changes nothing"})));
                }
                (200, Body::Json(match path {
                    "/api/service" => self.service_control(p),
                    "/api/voice/fetch" => self.voice_fetch(p),
                    _ => self.remote_remove(p),
                }))
            }
            "/api/remote/refresh" => {
                let n = self.fleet.as_ref().map(|f| f.refresh()).unwrap_or(0);
                (200, Body::Json(json!({"ok": true, "hosts": n})))
            }
            // Each runs ssh to a host the caller names, writes to that host
            // and config.json, or restarts this process: the Settings window's alone.
            "/api/remote/test" | "/api/remote/add" | "/api/remote/key" | "/api/remote/restart" => {
                if !from_window {
                    return (403, Body::Json(json!({"ok": false, "error": "only the Imperatorium window"})));
                }
                if self.store.is_none() {
                    return (200, Body::Json(json!({"ok": false, "error": "a read-only shadow changes nothing"})));
                }
                (200, Body::Json(match path {
                    "/api/remote/test" => self.remote_test(p),
                    "/api/remote/add" => self.remote_add_start(p),
                    "/api/remote/key" => self.remote_key(p),
                    _ => self.restart_self(),
                }))
            }
            "/api/dispatch" => {
                let Some(store) = &self.store else {
                    return (
                        200,
                        Body::Json(
                            json!({"ok": false, "error": "a read-only shadow changes nothing"}),
                        ),
                    );
                };
                if object.is_none() {
                    return (400, Body::Json(json!({"error": "expected an object"})));
                }
                (200, Body::Json(self.dispatch(store, p, from_window)))
            }
            "/api/voice/warm" => (200, Body::Json(self.warm_voice())),
            "/api/kill_process" => {
                // Ends one process a session's shell started: only from the
                // window, and only one that is beneath that session.
                if !from_window {
                    return (403, Body::Json(json!({"ok": false, "error": "only the Imperatorium window"})));
                }
                let sid = p.get("session_id").and_then(Value::as_str).unwrap_or("");
                let want = p.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32;
                let Some(root) = self.row(sid).filter(|r| !truthy(r.get("remote")))
                    .and_then(|r| r.get("pid").and_then(Value::as_u64)) else {
                    return (200, Body::Json(json!({"ok": false, "error": "no such local session"})));
                };
                let under = crate::procs::details(root as u32)
                    .iter()
                    .any(|d| d.get("pid").and_then(Value::as_u64) == Some(want as u64));
                if want == 0 || !under {
                    return (200, Body::Json(json!({"ok": false, "error": "that process is not one this session started"})));
                }
                (200, Body::Json(match crate::procs::kill(want) {
                    Ok(()) => json!({"ok": true}),
                    Err(e) => json!({"ok": false, "error": e}),
                }))
            }
            "/api/task_stop" => {
                // One background task, through the session's mod (stopall.rs).
                if !from_window {
                    return (403, Body::Json(json!({"ok": false, "error": "only the Imperatorium window"})));
                }
                let sid = p.get("session_id").and_then(Value::as_str).unwrap_or("");
                let tid = p.get("task_id").and_then(Value::as_str).unwrap_or("");
                let Some(row) = self.row(sid) else {
                    return (200, Body::Json(json!({"ok": false, "error": "no such session"})));
                };
                if tid.is_empty() {
                    return (200, Body::Json(json!({"ok": false, "error": "which task? (task_id)"})));
                }
                let got = self.stop_task(&row, tid);
                self.invalidate();
                (200, Body::Json(match got {
                    Ok(()) => json!({"ok": true, "stopped": tid}),
                    Err(e) => json!({"ok": false, "error": e}),
                }))
            }
            "/api/stop_all" => {
                // Stop all (stopall.rs): only from the window, as Stop.
                if !from_window {
                    return (403, Body::Json(json!({"ok": false, "error": "only the Imperatorium window"})));
                }
                let Some(store) = &self.store else {
                    return (200, Body::Json(json!({"ok": false, "error": "a read-only shadow changes nothing"})));
                };
                (200, Body::Json(self.stop_all(store, p)))
            }
            "/api/stop" => {
                // Esc for the session: only from the window, which a page
                // elsewhere cannot pretend to be.
                if !from_window {
                    return (403, Body::Json(json!({"ok": false, "error": "only the Imperatorium window"})));
                }
                let Some(store) = &self.store else {
                    return (200, Body::Json(json!({"ok": false, "error": "a read-only shadow changes nothing"})));
                };
                (200, Body::Json(self.stop_turn(store, p.get("session_id"))))
            }
            "/api/fleet/watch" => (200, Body::Json(self.post_watch(p, from_window))),
            // Helpers: any session may start one (through `imperatorium mcp`);
            // each is capped, and none can approve anything.
            // Relays: a fixed run of Helpers (relay.rs), started like one.
            "/api/relay" | "/api/relay/stop" | "/api/relay/plan" => {
                let Some(store) = &self.store else {
                    return (200, Body::Json(json!({"ok": false, "error": "a read-only shadow changes nothing"})));
                };
                (200, Body::Json(match path {
                    "/api/relay" => self.relay_start(store, p),
                    "/api/relay/stop" => self.relay_stop(p),
                    _ => self.relay_plan(p),
                }))
            }
            "/api/helper" | "/api/helper/stop" | "/api/helper/send" | "/api/helper/release" => {
                let Some(store) = &self.store else {
                    return (200, Body::Json(json!({"ok": false, "error": "a read-only shadow changes nothing"})));
                };
                (200, Body::Json(match path {
                    "/api/helper" => self.helper_start(store, p),
                    "/api/helper/stop" => self.helper_stop(p),
                    "/api/helper/release" => self.helper_release(p),
                    _ => self.helper_send(store, p),
                }))
            }
            "/api/fleet/action" => {
                let Some(store) = &self.store else {
                    return (200, Body::Json(json!({"ok": false, "error": "a read-only shadow changes nothing"})));
                };
                (200, Body::Json(self.post_action(store, p, from_window)))
            }
            "/api/ask" => {
                // Ask spends the person's usage, and what it proposes lands
                // in the book: only the window asks.
                if !from_window {
                    return (403, Body::Json(json!({"ok": false, "error": "only the Imperatorium window asks"})));
                }
                if self.store.is_none() {
                    return (200, Body::Json(json!({"ok": false, "error": "a read-only shadow changes nothing"})));
                }
                (200, Body::Json(self.ask(p)))
            }
            "/api/open_path" => {
                // A path the chat names: opened with its program, or shown in
                // its folder. Only from the window (a page elsewhere could
                // otherwise open files here), and only a local session's.
                if !from_window {
                    return (403, Body::Json(json!({"ok": false, "error": "only the Imperatorium window"})));
                }
                let raw = p.get("path").and_then(Value::as_str).unwrap_or("");
                let sid = p.get("session_id").and_then(Value::as_str).unwrap_or("");
                let row = if sid.is_empty() { None } else { self.row(sid) };
                if let Some(r) = row.as_ref().filter(|r| truthy(r.get("remote"))) {
                    return (200, Body::Json(json!({"ok": false, "error": format!("that file is on {}, not this machine",
                        crate::pyish::py_str(r.get("host").unwrap_or(&Value::Null)))})));
                }
                let cwd = row.as_ref().and_then(|r| r.get("cwd").and_then(Value::as_str)).map(std::path::PathBuf::from);
                let home = crate::paths::user_home();
                let reveal = truthy(p.get("reveal"));
                // `editor`: a folder in VS Code (View > Open Folder in Editor).
                let editor = truthy(p.get("editor"));
                (200, Body::Json(match crate::opener::resolve(raw, cwd.as_deref(), Some(&home)).and_then(|path| {
                    let how = if editor { crate::opener::open_in_editor(&path) } else { crate::opener::open(&path, reveal) };
                    how.map(|how| (path, how))
                }) {
                    Ok((path, how)) => json!({"ok": true, "how": how, "path": path.to_string_lossy()}),
                    Err(e) => json!({"ok": false, "error": e}),
                }))
            }
            "/api/focus" => {
                if object.is_none() {
                    return (400, Body::Json(json!({"error": "expected an object"})));
                }
                let Some(store) = &self.store else {
                    return (200, Body::Json(json!({"ok": false, "error": "a read-only shadow changes nothing"})));
                };
                (200, Body::Json(self.focus(store, p.get("project"), p.get("session_id"))))
            }
            "/api/session/op" => {
                if object.is_none() {
                    return (400, Body::Json(json!({"error": "expected an object"})));
                }
                // A /config change has the authority of the person at the
                // menu: only the window, never a script or another session.
                if !from_window {
                    return (403, Body::Json(json!({"ok": false, "error": "only the Imperatorium window"})));
                }
                (200, Body::Json(self.session_op(p)))
            }
            "/api/typed" => {
                if object.is_none() {
                    return (400, Body::Json(json!({"error": "expected an object"})));
                }
                if !from_window {
                    return (
                        403,
                        Body::Json(json!({"ok": false,
                        "error": "Send As Typed is only available from the Imperatorium window"})),
                    );
                }
                let Some(store) = &self.store else {
                    return (
                        200,
                        Body::Json(
                            json!({"ok": false, "error": "a read-only shadow changes nothing"}),
                        ),
                    );
                };
                (
                    200,
                    Body::Json(self.send_typed(store, p.get("session_id"), p.get("prompt"))),
                )
            }
            // Provider profiles (providers.rs): keys, the model list, and
            // moving a session to another provider - the window's alone.
            "/api/providers/key" | "/api/providers/save" | "/api/providers/refresh" | "/api/session/switch" => {
                if !from_window {
                    return (403, Body::Json(json!({"ok": false, "error": "only the Imperatorium window changes providers"})));
                }
                let Some(store) = &self.store else {
                    return (200, Body::Json(json!({"ok": false, "error": "a read-only shadow changes nothing"})));
                };
                let got = match path {
                    "/api/providers/key" => self.post_provider_key(p),
                    "/api/providers/save" => self.post_provider_save(p),
                    "/api/providers/refresh" => self.post_provider_refresh(),
                    _ => self.switch_session(store, p),
                };
                (200, Body::Json(got))
            }
            "/api/spawn" => {
                // Starts processes and makes worktrees: only the window.
                if !from_window {
                    return (403, Body::Json(json!({"ok": false, "error": "only the Imperatorium window starts sessions this way"})));
                }
                let Some(store) = &self.store else {
                    return (200, Body::Json(json!({"ok": false, "error": "a read-only shadow changes nothing"})));
                };
                (200, Body::Json(self.spawn(store, p)))
            }
            "/api/resume" | "/api/new" | "/api/close" => {
                let Some(store) = &self.store else {
                    return (
                        200,
                        Body::Json(
                            json!({"ok": false, "error": "a read-only shadow changes nothing"}),
                        ),
                    );
                };
                let text = |k: &str| {
                    p.get(k)
                        .filter(|v| truthy(Some(v)))
                        .map(crate::pyish::py_str)
                };
                let sid = text("session_id");
                let got = match path {
                    "/api/resume" => self.resume(
                        store,
                        sid.as_deref().unwrap_or(""),
                        text("where").as_deref().unwrap_or("window"),
                        truthy(p.get("fork")),
                        text("prompt").as_deref(),
                        text("cwd"),
                    ),
                    "/api/new" => {
                        self.new_session(store, sid.as_deref(), text("cwd"), truthy(p.get("close")),
                                         crate::launch::Start {
                                             permission_mode: text("permission_mode").as_deref(),
                                             model: text("model").as_deref(),
                                             effort: text("effort").as_deref(),
                                             provider: p.get("provider").and_then(Value::as_str),
                                         })
                    }
                    _ => self.close_session(store, sid.as_deref()),
                };
                (200, Body::Json(got))
            }
            "/api/worktree" => {
                let Some(store) = &self.store else {
                    return (
                        200,
                        Body::Json(
                            json!({"ok": false, "error": "a read-only shadow changes nothing"}),
                        ),
                    );
                };
                let project = p
                    .get("project")
                    .filter(|v| !v.is_null())
                    .map(crate::pyish::py_str);
                // Only a directory the catalogue or a live session vouches
                // for, never a path taken on trust from the request.
                let Some(project) = project.filter(|pr| self.known_project(pr)) else {
                    let shown = p
                        .get("project")
                        .map(crate::pyish::py_str)
                        .unwrap_or_else(|| "None".into());
                    return (
                        200,
                        Body::Json(
                            json!({"ok": false, "error": format!("not a known project: {shown}")}),
                        ),
                    );
                };
                let path = p.get("path").map(crate::pyish::py_str).unwrap_or_default();
                let action = p
                    .get("action")
                    .map(crate::pyish::py_str)
                    .unwrap_or_else(|| "None".into());
                let got = crate::changes::finish(&project, &path, &action, truthy(p.get("force")));
                if got["ok"] == json!(true) {
                    let summary = format!("{} {}", action, crate::pyish::py_str(&got["branch"]));
                    let e = json!({"kind": format!("worktree_{action}"), "cwd": project, "summary": summary});
                    store.add_event_json(e);
                }
                (200, Body::Json(got))
            }
            "/api/settings" => {
                if self.store.is_none() {
                    return (
                        200,
                        Body::Json(
                            json!({"ok": false, "error": "a read-only shadow changes nothing"}),
                        ),
                    );
                }
                // Turning Send As Typed on lets a message speak as you, so
                // only the Settings window may do it.
                let ch = p.get("changes");
                if ch
                    .and_then(|c| c.get("chat.send_as_typed"))
                    .is_some_and(|v| truthy(Some(v)))
                    && !from_window
                {
                    return (
                        200,
                        Body::Json(json!({"ok": false,
                        "errors": {"chat.send_as_typed": "can only be turned on from the Settings window"},
                        "error": "some values were not accepted"})),
                    );
                }
                (200, Body::Json(self.save_settings(ch)))
            }
            "/api/prefs" | "/api/notify" | "/api/unqueue" | "/api/queue/move" | "/api/dismiss" | "/api/reviewed" | "/api/unreviewed" | "/api/queue" => {
                let Some(store) = &self.store else {
                    return (
                        200,
                        Body::Json(
                            json!({"ok": false, "error": "a read-only shadow changes nothing"}),
                        ),
                    );
                };
                (200, Body::Json(self.post_api(store, path, p, from_window)))
            }
            _ => (404, Body::Json(json!({"error": "no such path"}))),
        }
    }

    fn page(&self, page: &ui::Page, token: &str, with_look: bool) -> Body {
        let drawn = if with_look {
            Some(look(&self.config()))
        } else {
            None
        };
        Body::Text(
            ui::with_meta(token, &page.linked(), &self.boot, drawn.as_ref()),
            "text/html; charset=utf-8",
        )
    }

    pub fn handle(&self, method: &str, url: &str) -> (u16, Body) {
        let (raw_path, query) = url.split_once('?').unwrap_or((url, ""));
        // As the Python handler does: a trailing slash is the same path.
        let trimmed = raw_path.trim_end_matches('/');
        let path = if trimmed.is_empty() { "/" } else { trimmed };
        let q = parse_query(query);
        // Handler._arg: the first value of a query parameter, else "".
        let arg = |name: &str| q.get(name).cloned().unwrap_or_default();
        if method == "GET" {
            if let Some(name) = path.strip_prefix("/ui/") {
                // The window's styles and scripts. A request carrying the
                // current ?v= can be kept for good; any other still
                // revalidates by ETag.
                return match (ui::asset(name), ui::version(name)) {
                    (Some((ctype, body)), Some(v)) => {
                        let cache = if arg("v") == v {
                            "public, max-age=31536000, immutable"
                        } else {
                            "no-cache"
                        };
                        (200, Body::Static(body, ctype, cache, v))
                    }
                    _ => (404, Body::Json(json!({"error": "no such file"}))),
                };
            }
            if let Some(name) = path.strip_prefix("/fonts/") {
                return match ui::font(name) {
                    Some(bytes) => (200, Body::Bytes(bytes, "font/woff2", "max-age=86400")),
                    None => (404, Body::Json(json!({"error": "no such font"}))),
                };
            }
        }
        match (method, path) {
            ("GET", "/") => (200, self.page(&ui::SHELL, &self.window_token, true)),
            ("GET", "/matrix") => (200, self.page(&ui::MATRIX, "", true)),
            ("GET", "/settings") => (200, self.page(&ui::SETTINGS, &self.window_token, false)),
            ("GET", "/api/history") => (200, Body::Json(self.api_history(&q))),
            ("GET", "/api/claude/catalog") => (200, Body::Json(self.api_catalog())),
            ("GET", "/api/providers") => (200, Body::Json(self.api_providers())),
            ("GET", "/api/providers/catalog") => {
                (200, Body::Json(self.api_provider_catalog(&arg("name"), &arg("q"))))
            }
            ("GET", "/api/session/op") => {
                let got = self.modlink.as_ref().and_then(|l| l.result(&arg("id")));
                (200, Body::Json(json!({"ok": true, "done": got.is_some(), "result": got})))
            }
            ("GET", "/api/slash/commands") => (200, Body::Json(self.api_slash_commands(&arg("session")))),
            // Remote hosts are phase 4: until then this dispatcher polls none.
            ("GET", "/api/hosts") => (200, Body::Json(self.hosts_status())),
            ("GET", "/api/remote/job") => (200, Body::Json(self.remote_add_status())),
            ("GET", "/api/service") => (200, Body::Json(self.service_status())),
            ("GET", "/api/voice/status") => (200, Body::Json(self.voice_status(arg("devices") == "1"))),
            ("GET", "/api/job") => {
                let kind = arg("kind");
                match admin::JOB_KINDS.iter().find(|k| **k == kind) {
                    Some(k) => (200, Body::Json(self.job_status(k))),
                    None => (200, Body::Json(json!({"ok": false, "error": "no such kind of job"}))),
                }
            }
            ("GET", "/api/update") => (200, Body::Json(self.updates.status(&self.config()))),
            ("GET", "/api/events") => {
                // store.events(100): the newest hundred, newest first.
                let st = self.state();
                let all = st
                    .get("events")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let recent: Vec<Value> = all.iter().rev().take(100).cloned().collect();
                (200, Body::Json(json!({"events": recent})))
            }
            ("GET", "/api/queue") => {
                // store.queued(): every session that has something queued.
                let st = self.state();
                let q: Map<String, Value> = st
                    .get("queue")
                    .and_then(Value::as_object)
                    .map(|q| {
                        q.iter()
                            .filter(|(_, v)| truthy(Some(v)))
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                (200, Body::Json(json!({"queue": q})))
            }
            ("GET", "/api/prefs") => {
                let st = self.state();
                let prefs = st
                    .get("prefs")
                    .filter(|p| p.is_object() || p.is_array())
                    .cloned()
                    .unwrap_or(json!({}));
                (200, Body::Json(json!({"prefs": prefs})))
            }
            ("GET", "/api/usage") => (200, Body::Json(self.api_usage())),
            ("GET", "/api/pending") => {
                (200, Body::Json(json!({"pending": self.pending.waiting()})))
            }
            ("GET", "/api/matrix") => (200, Body::Json(self.api_matrix())),
            ("GET", "/api/fleet") => (200, Body::Json(self.api_fleet())),
            ("GET", "/api/fleet/book") => (200, Body::Json(self.api_book())),
            ("GET", "/api/helper") => {
                let wait = arg("wait").parse::<f64>().ok().filter(|w| w.is_finite()).unwrap_or(0.0);
                (200, Body::Json(self.helper_get(&arg("id"), wait)))
            }
            ("GET", "/api/helpers") => (200, Body::Json(self.helper_list(&arg("parent")))),
            ("GET", "/api/helper/wait") => {
                let ids: Vec<String> = arg("ids").split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                let wait = arg("wait").parse::<f64>().ok().filter(|w| w.is_finite()).unwrap_or(0.0);
                (200, Body::Json(self.helper_wait_many(&ids, wait, arg("all") == "1")))
            }
            ("GET", "/api/relay") => (200, Body::Json(self.relay_get(&arg("id")))),
            ("GET", "/api/relays") => (200, Body::Json(self.relay_list())),
            ("GET", "/api/decisions") => (
                200,
                Body::Json(json!({"decisions": decisions(&self.state_dir(), 60)})),
            ),
            ("GET", "/api/settings") => (200, Body::Json(self.api_settings())),
            ("GET", "/api/projects") => (200, Body::Json(json!({"projects": self.catalogue(), "roots": self.roots()}))),
            ("GET", "/api/changes") => (200, Body::Json(self.api_changes(&arg("session")))),
            ("GET", "/api/activity") => (200, Body::Json(self.api_activity(&arg("session")))),
            ("GET", "/api/costs") => {
                let raw = arg("days");
                let raw = if raw.is_empty() {
                    "30".to_string()
                } else {
                    raw
                };
                // int(): digits with an optional sign and surrounding space.
                let days = crate::pyish::strip(&raw)
                    .parse::<i64>()
                    .map(|d| d.clamp(1, 90))
                    .unwrap_or(30);
                // In slices of the 8 s budget, the ledger let go between
                // them: /api/usage, the matrix and the tile spend read it too.
                let started = std::time::Instant::now();
                let got = loop {
                    let got = self.cost_history.lk().summary(days, Self::now(), 0.25);
                    if got["complete"] == json!(true) || started.elapsed().as_secs_f64() >= 8.0 {
                        break got;
                    }
                    std::thread::yield_now();
                };
                (200, Body::Json(got))
            }
            ("GET", "/api/session_status") => {
                (200, Body::Json(self.api_session_status(&arg("session"))))
            }
            ("GET", "/api/awaited") => (200, Body::Json(self.api_awaited(&arg("session")))),
            ("GET", "/api/timeline") => (200, self.api_timeline(&arg("session"), &arg("sig"))),
            ("GET", "/api/subagent") => (200, Body::Json(self.api_subagent(&arg("session"), &arg("agent")))),
            ("GET", "/api/stop") => (200, Body::Json(self.stop_result(&arg("session")))),
            ("GET", "/api/processes") => (200, Body::Json(self.api_processes(&arg("session")))),
            ("GET", "/api/errors") => {
                let raw = arg("days");
                let raw = if raw.is_empty() { "7".to_string() } else { raw };
                let days = crate::pyish::py_float(&json!(raw))
                    .map(|d| d.clamp(0.1, 90.0))
                    .unwrap_or(7.0);
                (200, Body::Json(self.api_errors(days)))
            }
            ("GET", "/api/worktrees") => {
                let project = arg("project");
                let body = if self.known_project(&project) {
                    changes::worktrees(&project)
                } else {
                    json!({"ok": false, "error": format!("not a known project: {project}")})
                };
                (200, Body::Json(body))
            }
            ("GET", "/api/project_changes") => {
                let project = arg("project");
                let body = if self.known_project(&project) {
                    crate::overview::project_changes(&project)
                } else {
                    json!({"ok": false, "error": format!("not a known project: {project}")})
                };
                (200, Body::Json(body))
            }
            ("GET", "/api/project_file_diff") => {
                let project = arg("project");
                let body = if self.known_project(&project) {
                    crate::overview::file_diff(&project, &arg("kind"), &arg("at"), &arg("file"))
                } else {
                    json!({"ok": false, "error": format!("not a known project: {project}")})
                };
                (200, Body::Json(body))
            }
            ("GET", "/api/worktree_diff") => {
                let project = arg("project");
                let body = if self.known_project(&project) {
                    changes::worktree_diff(&project, &arg("path"))
                } else {
                    json!({"ok": false, "error": format!("not a known project: {project}")})
                };
                (200, Body::Json(body))
            }
            ("GET", "/api/notify") => (200, Body::Json(self.api_notify())),
            ("GET", "/api/quick") => (
                200,
                Body::Json(json!({"key": settings::value(&self.config(), "quick.key"),
                                  "phrases": settings::value(&self.config(), "quick.phrases"), "ok": true})),
            ),
            ("GET", "/api/health") => (
                200,
                Body::Json(
                    json!({"ok": true, "pid": std::process::id(), "boot": self.boot,
                                  "look": look(&self.config()),
                                  "conversation_parses": self.parses.load(std::sync::atomic::Ordering::Relaxed)}),
                ),
            ),
            ("GET", "/api/conversation") => self.api_conversation(&q),
            ("GET", "/api/sessions") => (200, Body::Raw(self.api_sessions())),
            _ => (404, Body::Json(json!({"error": "no such path"}))),
        }
    }
}
