//! Routing: GET dispatch (handle) and POST dispatch (post, post_api).

use super::*;


/// Who may call a POST route.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Gate {
    /// Only the window's own request: its Origin and the page's token.
    Window,
    /// The person: the window, or a process that is not a session, Helper
    /// or remote host (the CLI at a terminal, the Stream Deck).
    Person,
    /// Anyone who reaches the port; the handler decides (sessions included:
    /// Helpers, Relays, requests between sessions, watches and proposals).
    Any,
    /// The Imperatorium mod, by its token.
    Mod,
}

struct Route {
    path: &'static str,
    gate: Gate,
    /// The body must be a JSON object (400 otherwise).
    object: bool,
    /// What a caller the gate turns away is told.
    refused: Option<&'static str>,
}

const fn r(path: &'static str, gate: Gate, object: bool, refused: Option<&'static str>) -> Route {
    Route { path, gate, object, refused }
}

const WINDOW: Option<&str> = Some("only the Imperatorium window");

/// Every POST route (`/api/transcribe`, raw audio, is read before this).
const ROUTES: &[Route] = &[
    // Hooks and the mod.
    r("/hook", Gate::Any, false, None),
    r("/permission/park", Gate::Any, false, None),
    r("/api/mod/beat", Gate::Mod, true, None),
    r("/api/mod/check", Gate::Mod, true, None),
    // The person's.
    r("/api/decide", Gate::Person, false, Some("cannot answer permission requests: the person does, in the window, the terminal or the Stream Deck")),
    r("/api/new", Gate::Person, true, Some("cannot start sessions: the person does, in the window or at a terminal")),
    r("/api/resume", Gate::Person, true, Some("cannot resume or fork sessions: the person does, in the window or at a terminal")),
    // The window's alone.
    r("/api/update/check", Gate::Window, false, WINDOW),
    r("/api/update/apply", Gate::Window, false, Some("only the Imperatorium window installs an update")),
    r("/api/service", Gate::Window, true, WINDOW),
    r("/api/voice/fetch", Gate::Window, true, WINDOW),
    r("/api/remote/remove", Gate::Window, true, WINDOW),
    r("/api/remote/test", Gate::Window, true, WINDOW),
    r("/api/remote/add", Gate::Window, true, WINDOW),
    r("/api/remote/containers", Gate::Window, true, WINDOW),
    r("/api/remote/key", Gate::Window, true, WINDOW),
    r("/api/remote/restart", Gate::Window, true, WINDOW),
    r("/api/kill_process", Gate::Window, false, WINDOW),
    r("/api/task_stop", Gate::Window, true, WINDOW),
    r("/api/stop_all", Gate::Window, true, WINDOW),
    r("/api/stop", Gate::Window, true, WINDOW),
    r("/api/ask", Gate::Window, true, Some("only the Imperatorium window asks")),
    r("/api/open_path", Gate::Window, true, WINDOW),
    r("/api/read_file", Gate::Window, true, WINDOW),
    r("/api/session/op", Gate::Window, true, WINDOW),
    r("/api/typed", Gate::Window, true, Some("Send As Typed is only available from the Imperatorium window")),
    r("/api/providers/key", Gate::Window, true, Some("only the Imperatorium window changes providers")),
    r("/api/providers/save", Gate::Window, true, Some("only the Imperatorium window changes providers")),
    r("/api/providers/refresh", Gate::Window, true, Some("only the Imperatorium window changes providers")),
    r("/api/session/switch", Gate::Window, true, Some("only the Imperatorium window changes providers")),
    r("/api/spawn", Gate::Window, true, Some("only the Imperatorium window starts sessions this way")),
    r("/api/close", Gate::Window, true, Some("only the Imperatorium window closes sessions")),
    r("/api/worktree", Gate::Window, true, Some("only the Imperatorium window merges, pushes or drops a worktree")),
    r("/api/settings", Gate::Window, true, Some("only the Settings window changes settings")),
    // Anyone; each handler decides what a session may do.
    r("/api/dispatch", Gate::Any, true, None),
    r("/api/voice/warm", Gate::Any, false, None),
    r("/api/remote/refresh", Gate::Any, true, None),
    r("/api/fleet/watch", Gate::Any, true, None),
    r("/api/fleet/action", Gate::Any, true, None),
    r("/api/relay", Gate::Any, true, None),
    r("/api/relay/stop", Gate::Any, true, None),
    r("/api/relay/plan", Gate::Any, true, None),
    r("/api/constellation", Gate::Any, true, None),
    r("/api/constellation/stop", Gate::Any, true, None),
    r("/api/constellation/check", Gate::Any, true, None),
    r("/api/constellation/task", Gate::Any, true, None),
    r("/api/constellation/dismiss", Gate::Window, true, Some("only the Imperatorium window closes a constellation's row")),
    r("/api/constellation/new", Gate::Person, true, Some("cannot write constellation templates: the person does, in the window or at a terminal")),
    r("/api/x/send", Gate::Any, true, None),
    r("/api/x/start", Gate::Any, true, None),
    r("/api/x/control", Gate::Any, true, None),
    r("/api/x/wait", Gate::Any, true, None),
    r("/api/x/detach", Gate::Any, true, None),
    r("/api/helper", Gate::Any, true, None),
    r("/api/helper/stop", Gate::Any, true, None),
    r("/api/helper/send", Gate::Any, true, None),
    r("/api/helper/release", Gate::Any, true, None),
    r("/api/focus", Gate::Any, true, None),
    r("/api/prefs", Gate::Any, true, None),
    r("/api/notify", Gate::Any, true, None),
    r("/api/unqueue", Gate::Any, true, None),
    r("/api/queue/move", Gate::Any, true, None),
    r("/api/dismiss", Gate::Any, true, None),
    r("/api/reviewed", Gate::Any, true, None),
    r("/api/unreviewed", Gate::Any, true, None),
    r("/api/queue", Gate::Any, true, None),
];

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
                // `serving` (a session takes requests directly, requests.rs)
                // is trust: only the window grants it, never a session.
                if p.contains_key("serving") && !from_window {
                    return json!({"ok": false, "error": "only the Imperatorium window marks a session as accepting requests"});
                }
                let allowed: Map<String, Value> = ["pinned", "archived", "group", "filter", "serving"]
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
                    .store
                    .parts(&["prefs"])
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
            "/api/dismiss" => self.dismiss_session(store, p.get("session_id"), truthy(p.get("force"))),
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
        let p = object.unwrap_or(&empty);
        let from_window = origin.is_some()
            && window.is_some_and(|w| w.as_bytes() == self.window_token.as_bytes());
        // Every POST route, its gate and whether it needs an object body,
        // in one table: a route missing from it is 404, so a new one cannot
        // be reachable without a gate being chosen for it.
        let Some(route) = ROUTES.iter().find(|r| r.path == path) else {
            return (404, Body::Json(json!({"error": "no such path"})));
        };
        if route.object && object.is_none() {
            return (400, Body::Json(json!({"error": "expected an object"})));
        }
        match route.gate {
            Gate::Window if !from_window => {
                return (403, Body::Json(json!({"ok": false, "error": route.refused.unwrap_or("only the Imperatorium window")})));
            }
            // The person: the window, or a process that is no session,
            // Helper or host (`imperatorium` at a terminal, the Stream
            // Deck) - read off the connection's owning process, the check
            // cross-session requests use, never from the body.
            // The mod, by its token - checked here, so a route added with this
            // gate cannot go without it.
            Gate::Mod if self.modlink.as_ref().is_none_or(|l| !l.authentic(mod_token)) => {
                return (403, Body::Json(json!({"ok": false, "error": "not the Imperatorium mod"})));
            }
            Gate::Person if !from_window => {
                let what = route.refused.unwrap_or("cannot do this: only the person can");
                match self.asked_by_an_agent(p) {
                    Ok(false) => {}
                    Ok(true) => {
                        return (403, Body::Json(json!({"ok": false, "error": format!("a session or Helper {what}")})));
                    }
                    Err(e) => {
                        return (403, Body::Json(json!({"ok": false, "error": format!("{e}, and a session or Helper {what}")})));
                    }
                }
            }
            _ => {}
        }
        // The deck switched off in Imperatorium: what a surface still sends
        // is refused (deck.rs).
        if deck::refused(path, p, from_window, self.deck_enabled()) {
            return (200, Body::Json(json!({"ok": false, "error": "the Stream Deck is switched off in Imperatorium"})));
        }
        if route.gate == Gate::Mod {
            let Some(link) = self.modlink.as_ref() else {
                return (403, Body::Json(json!({"ok": false, "error": "not the Imperatorium mod"})));
            };
            let out = match path {
                "/api/mod/beat" => self.mod_beat(link, p),
                "/api/mod/check" => self.mod_check(p),
                _ => json!({"ok": false, "error": "no such path"}),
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
                // Answering a permission request is the person's (Gate::Person).
                // Only the window's own request is recorded as the window's
                // (it may name a device it answered for, as the deck).
                // Elsewhere only the devices that answer for the person name
                // themselves; anything else is recorded as unknown.
                let who = if from_window {
                    p.get("who").filter(|v| truthy(Some(v))).cloned().unwrap_or(json!("window"))
                } else {
                    p.get("who")
                        .filter(|v| matches!(v.as_str(), Some("cli" | "streamdeck" | "deck")))
                        .cloned()
                        .unwrap_or(json!("unknown"))
                };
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
            "/api/remote/test" | "/api/remote/add" | "/api/remote/key" | "/api/remote/restart" | "/api/remote/containers" => {
                (200, Body::Json(match path {
                    "/api/remote/test" => self.remote_test(p),
                    "/api/remote/containers" => self.remote_containers(),
                    "/api/remote/add" => self.remote_add_start(p),
                    "/api/remote/key" => self.remote_key(p),
                    _ => self.restart_self(),
                }))
            }
            "/api/dispatch" => {
                let store = &self.store;
                (200, Body::Json(self.dispatch(store, p, from_window)))
            }
            "/api/voice/warm" => (200, Body::Json(self.warm_voice())),
            "/api/kill_process" => {
                // Ends one process a session's shell started: only from the
                // window, and only one that is beneath that session.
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
                let store = &self.store;
                (200, Body::Json(self.stop_all(store, p)))
            }
            "/api/stop" => {
                // Esc for the session: only from the window, which a page
                // elsewhere cannot pretend to be.
                let store = &self.store;
                (200, Body::Json(self.stop_turn(store, p.get("session_id"), None)))
            }
            "/api/fleet/watch" => (200, Body::Json(self.post_watch(p, from_window))),
            // Helpers: any session may start one (through `imperatorium mcp`);
            // each is capped, and none can approve anything.
            // Relays: a fixed run of Helpers (relay.rs), started like one.
            "/api/relay" | "/api/relay/stop" | "/api/relay/plan" => {
                let store = &self.store;
                let p = &self.claimed_parent(p, from_window);
                // A check runs as the person, unprompted, in the worktree.
                // The window and the person's CLI name any; a session or
                // Helper only one config already names (relay.checks, a
                // recipe's check) - the person wrote those.
                if path == "/api/relay" && !from_window {
                    if let Some(cmd) = p.get("check").and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty()) {
                        if self.asked_by_an_agent(p) != Ok(false) && !self.relay_check_configured(cmd) {
                            return (200, Body::Json(json!({"ok": false, "error": format!(
                                "the check {cmd:?} would run unprompted, so a session can only name one config.json \
                                 already lists (relay.checks or a recipe's check); leave it out to use the project's own, \
                                 or ask the person to start this Relay")})));
                        }
                    }
                }
                if path == "/api/relay/stop" && !from_window && self.asked_by_an_agent(p) != Ok(false) {
                    let id = p.get("id").and_then(Value::as_str).unwrap_or("");
                    let mine = self.relay_get(id).get("parent").and_then(Value::as_str).is_some_and(|o| Some(o) == p.get("parent").and_then(Value::as_str));
                    if !mine {
                        return (200, Body::Json(json!({"ok": false, "error": "that Relay is another session's"})));
                    }
                }
                (200, Body::Json(match path {
                    "/api/relay" => self.relay_start(store, p),
                    "/api/relay/stop" => self.relay_stop(p),
                    _ => self.relay_plan(p),
                }))
            }
            // Constellations (constellation.rs): agents started together from
            // one file. A session may start a flow (its steps are Helpers, as
            // a Relay's are), never a led one, whose lead is a new session -
            // which only the person starts (as /api/new). A check a file
            // names runs unprompted, so one a session starts must be the
            // project's own or one config.json lists.
            // A flow's next task (or its first, when it opened waiting) comes
            // from the window, a terminal, or the session that started it.
            "/api/constellation" | "/api/constellation/stop" | "/api/constellation/check" | "/api/constellation/new"
            | "/api/constellation/task" | "/api/constellation/dismiss" => {
                let store = &self.store;
                let p = &self.claimed_parent(p, from_window);
                let by_agent = !from_window && self.asked_by_an_agent(p) != Ok(false);
                if (path == "/api/constellation/stop" || path == "/api/constellation/task") && by_agent {
                    let id = p.get("id").and_then(Value::as_str).unwrap_or("");
                    let me = p.get("parent").and_then(Value::as_str);
                    let rec = self.constellation_get(id);
                    let mine = me.is_some_and(|m| [rec.get("parent"), rec.get("lead_session")].iter().flatten().any(|o| o.as_str() == Some(m)));
                    if !mine {
                        return (200, Body::Json(json!({"ok": false, "error": "that constellation is another session's"})));
                    }
                }
                (200, Body::Json(match path {
                    "/api/constellation" => self.constellation_start(store, p, by_agent),
                    "/api/constellation/stop" => self.constellation_stop(p),
                    "/api/constellation/new" => self.constellation_new(p),
                    "/api/constellation/task" => self.constellation_task(p),
                    "/api/constellation/dismiss" => self.constellation_dismiss(p),
                    _ => self.constellation_check(p),
                }))
            }            // Requests between sessions (requests.rs): the caller is read off
            // the connection, and trust decides what runs.
            "/api/x/send" | "/api/x/start" | "/api/x/control" | "/api/x/wait" | "/api/x/detach" => {
                let store = &self.store;
                (200, Body::Json(match path {
                    "/api/x/send" => self.x_send(store, p, from_window),
                    "/api/x/start" => self.x_start(store, p, from_window),
                    "/api/x/control" => self.x_control(store, p, from_window),
                    "/api/x/wait" => self.x_wait(p, from_window),
                    _ => self.x_detach(store, p, from_window),
                }))
            }
            "/api/helper" | "/api/helper/stop" | "/api/helper/send" | "/api/helper/release" => {
                let store = &self.store;
                let p = &self.claimed_parent(p, from_window);
                // Another's Helper is its starter's to stop or send to: a
                // session acts only on its own (the window and the person's
                // CLI on any); cross-session control has its own trust.
                if matches!(path, "/api/helper/stop" | "/api/helper/send") && !from_window && self.asked_by_an_agent(p) != Ok(false) {
                    let id = p.get("id").and_then(Value::as_str).unwrap_or("");
                    if !self.helper_owned_by(id, p.get("parent").and_then(Value::as_str)) {
                        return (200, Body::Json(json!({"ok": false, "error": "that Helper is another session's; ask it, or use control"})));
                    }
                }
                (200, Body::Json(match path {
                    "/api/helper" => self.helper_start(store, p),
                    "/api/helper/stop" => self.helper_stop(p),
                    "/api/helper/release" => self.helper_release(p),
                    _ => self.helper_send(store, p),
                }))
            }
            "/api/fleet/action" => {
                let store = &self.store;
                (200, Body::Json(self.post_action(store, p, from_window)))
            }
            "/api/ask" => {
                // Ask spends the person's usage, and what it proposes lands
                // in the book: only the window asks.
                (200, Body::Json(self.ask(p)))
            }
            "/api/open_path" => {
                // A path the chat names: opened with its program, or shown in
                // its folder. Only from the window (a page elsewhere could
                // otherwise open files here), and only a local session's.
                let reveal = truthy(p.get("reveal"));
                // `editor`: a folder in VS Code (View > Open Folder in Editor).
                let editor = truthy(p.get("editor"));
                (200, Body::Json(match self.chat_path(p).and_then(|path| {
                    let how = if editor { crate::opener::open_in_editor(&path) } else { crate::opener::open(&path, reveal) };
                    how.map(|how| (path, how))
                }) {
                    Ok((path, how)) => json!({"ok": true, "how": how, "path": path.to_string_lossy()}),
                    Err(e) => json!({"ok": false, "error": e}),
                }))
            }
            "/api/read_file" => {
                // The window's file viewer (View in window / View split
                // screen in the Path Menu): the text of a file the chat
                // names, resolved as Open resolves it. Only the window may
                // read files through the dispatcher, and only a local
                // session's; `if_mtime` (the viewer's live reload) gets
                // `same` while the file is unchanged.
                let since = p.get("if_mtime").and_then(Value::as_u64);
                (200, Body::Json(self.chat_path(p).and_then(|path| crate::opener::read_text(&path, since))
                    .unwrap_or_else(|e| json!({"ok": false, "error": e}))))
            }
            "/api/focus" => {
                let store = &self.store;
                (200, Body::Json(self.focus(store, p.get("project"), p.get("session_id"))))
            }
            "/api/session/op" => {
                // A /config change has the authority of the person at the
                // menu: only the window, never a script or another session.
                (200, Body::Json(self.session_op(p)))
            }
            "/api/typed" => {
                let store = &self.store;
                (
                    200,
                    Body::Json(self.send_typed(store, p.get("session_id"), p.get("prompt"))),
                )
            }
            // Provider profiles (providers.rs): keys, the model list, and
            // moving a session to another provider - the window's alone.
            "/api/providers/key" | "/api/providers/save" | "/api/providers/refresh" | "/api/session/switch" => {
                let store = &self.store;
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
                let store = &self.store;
                (200, Body::Json(self.spawn(store, p)))
            }
            "/api/resume" | "/api/new" | "/api/close" => {
                let store = &self.store;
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
                let store = &self.store;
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
            // Every setting is the Settings window's (Gate::Window): Send As
            // Typed, cross-session trust, the Helper caps, where notifications
            // go - none of it is a session's to change.
            "/api/settings" => (200, Body::Json(self.save_settings(p.get("changes")))),
            "/api/prefs" | "/api/notify" | "/api/unqueue" | "/api/queue/move" | "/api/dismiss" | "/api/reviewed" | "/api/unreviewed" | "/api/queue" => {
                (200, Body::Json(self.post_api(&self.store, path, p, from_window)))
            }
            // ROUTES lists a path this match does not answer.
            _ => (500, Body::Json(json!({"error": format!("{path} is in the route table but has no handler")}))),
        }
    }

    /// Where the path a body names (`path`, as the chat wrote it) is on this
    /// machine: relative to its session's (`session_id`) folder. A remote
    /// session's files are not here.
    fn chat_path(&self, p: &Map<String, Value>) -> Result<std::path::PathBuf, String> {
        let raw = p.get("path").and_then(Value::as_str).unwrap_or("");
        let sid = p.get("session_id").and_then(Value::as_str).unwrap_or("");
        let row = if sid.is_empty() { None } else { self.row(sid) };
        if let Some(r) = row.as_ref().filter(|r| truthy(r.get("remote"))) {
            return Err(format!("that file is on {}, not this machine",
                crate::pyish::py_str(r.get("host").unwrap_or(&Value::Null))));
        }
        let cwd = row.as_ref().and_then(|r| r.get("cwd").and_then(Value::as_str)).map(std::path::PathBuf::from);
        crate::opener::resolve(raw, cwd.as_deref(), Some(&crate::paths::user_home()))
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
            // The Map's details panel stops, compacts and ends, as the main
            // window's does: it vouches with the window token.
            ("GET", "/map") => (200, self.page(&ui::MAP, &self.window_token, true)),
            ("GET", "/settings") => (200, self.page(&ui::SETTINGS, &self.window_token, false)),
            ("GET", "/api/history") => (200, Body::Json(self.api_history(&q))),
            ("GET", "/api/claude/catalog") => (200, Body::Json(self.api_catalog())),
            ("GET", "/api/x/sessions") => (200, Body::Json(self.x_sessions(&arg("filter")))),
            ("GET", "/api/x/inspect") => (200, Body::Json(self.x_inspect(&q))),
            ("GET", "/api/x/models") => (200, Body::Json(self.x_models())),
            // What Claude Code will ask in its terminal before a session
            // started here runs (preflight.rs, 2026-12-08).
            ("GET", "/api/preflight") => {
                let mode = arg("mode");
                let hints = crate::preflight::for_start(&arg("cwd"), Some(mode.as_str()).filter(|m| !m.is_empty()));
                (200, Body::Json(json!({"ok": true, "hints": crate::preflight::hints_json(&hints)})))
            }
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
            ("GET", "/api/streamdeck") => (200, Body::Json(self.api_streamdeck(&q))),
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
                let st = self.store.parts(&["events"]);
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
                let st = self.store.parts(&["queue"]);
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
                let st = self.store.parts(&["prefs"]);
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
            ("GET", "/api/map") => (200, Body::Json(self.api_map())),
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
            ("GET", "/api/constellation") => (200, Body::Json(self.constellation_get(&arg("id")))),
            ("GET", "/api/constellations") => (200, Body::Json(self.constellation_list())),
            ("GET", "/api/constellation/files") => (200, Body::Json(self.constellation_files(&arg("cwd")))),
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
                                  "conversation_parses": self.parses.load(std::sync::atomic::Ordering::Relaxed),
                                  "state_write_error": self.store.write_error(),
                                  "fleet_book_error": self.book.lk().problem.clone()}),
                ),
            ),
            ("GET", "/api/conversation") => self.api_conversation(&q),
            ("GET", "/api/sessions") => (200, Body::Raw(self.api_sessions())),
            _ => (404, Body::Json(json!({"error": "no such path"}))),
        }
    }
}

#[cfg(test)]
mod route_table_tests {
    use super::*;

    /// The body of `post`, where the handlers are.
    fn post_body() -> &'static str {
        let src = include_str!("route.rs");
        let start = src.find("    pub fn post(").expect("post");
        let end = src[start..].find("    fn page(&self").expect("page") + start;
        &src[start..end]
    }

    #[test]
    fn every_route_in_the_table_has_a_handler_and_every_handler_a_route() {
        let body = post_body();
        for r in ROUTES {
            assert!(body.contains(&format!("\"{}\"", r.path)), "{} is in ROUTES but post() has no arm for it", r.path);
        }
        // Each quoted POST path post() answers is in the table (else it is
        // unreachable: the table turns it away first).
        let mut i = 0;
        while let Some(at) = body[i..].find("\"/") {
            let s = i + at + 1;
            let e = s + body[s..].find('"').unwrap();
            let path = &body[s..e];
            // /api/transcribe (raw audio, local speech-to-text) is read
            // before the table, as the only body that is not JSON.
            if (path.starts_with("/api/") || path == "/hook" || path == "/permission/park")
                && path != "/api/transcribe"
                && !path.contains(['{', ' ', ':'])
            {
                assert!(ROUTES.iter().any(|r| r.path == path), "post() answers {path} but ROUTES does not list it");
            }
            i = e + 1;
        }
    }

    #[test]
    fn the_paths_a_session_must_not_reach_are_gated() {
        let gate = |p: &str| ROUTES.iter().find(|r| r.path == p).map(|r| r.gate);
        for p in ["/api/settings", "/api/worktree", "/api/close", "/api/spawn", "/api/stop", "/api/typed", "/api/open_path", "/api/read_file"] {
            assert_eq!(gate(p), Some(Gate::Window), "{p}");
        }
        for p in ["/api/decide", "/api/new", "/api/resume"] {
            assert_eq!(gate(p), Some(Gate::Person), "{p}");
        }
        let mut seen = std::collections::HashSet::new();
        assert!(ROUTES.iter().all(|r| seen.insert(r.path)), "a path is listed twice");
    }
}
