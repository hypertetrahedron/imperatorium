//! `imperatorium constellation`: start a set of agents from one file, check
//! a file, write the templates, read one, list, stop.

use super::*;

fn here(a: &Args) -> String {
    match a.opt("cwd") {
        Some(c) => c.to_string(),
        None => std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
    }
}

/// `imperatorium constellation ...`.
pub(super) fn cmd_constellation(a: &Args, base: &str) -> Res<i32> {
    let Some(action) = a.pos.first().map(String::as_str) else {
        return Err(Fail("\u{1}the following arguments are required: action (start, check, new, files, show, list, stop)".into()));
    };
    let json_mode = a.flag("json");
    let show = |r: &Value| -> i32 {
        record(r, json_mode, |r| {
            let mut out = format!("{}  {}  {} ({})  {}", s_or_empty(r, "id"), s_or_empty(r, "state"), s_or_empty(r, "name"),
                                  s_or_empty(r, "mode"), get(r, "cost").and_then(Value::as_f64).map(crate::helpers::money).unwrap_or_default());
            if let Some(m) = get(r, "members").and_then(Value::as_object) {
                for (name, x) in m {
                    out.push_str(&format!("\n  {name:<14} {:<28} {:<6} {}", s_or_empty(x, "label"), s_or_empty(x, "access"),
                                          get(x, "helper").and_then(Value::as_str).map(|h| format!("{h} {}", s_or_empty(x, "state"))).unwrap_or_else(|| "not started".into())));
                }
            }
            let steps: Vec<String> = get(r, "steps").and_then(Value::as_array).cloned().unwrap_or_default().iter()
                .map(|s| format!("{} {}", s_or_empty(s, "kind"), s_or_empty(s, "member")).trim_end().to_string()
                    + match get(s, "approved").and_then(Value::as_bool) { Some(true) => " (approve)", Some(false) => " (changes)", None => "" })
                .collect();
            if !steps.is_empty() {
                out.push_str(&format!("\n{}", steps.join(" > ")));
            }
            if let Some(l) = get(r, "lead_session").and_then(Value::as_str) {
                out.push_str(&format!("\nlead session {l}"));
            }
            if let Some(b) = get(r, "branch").and_then(Value::as_str) {
                out.push_str(&format!("\nbranch {b}"));
            }
            if let Some(e) = get(r, "error").and_then(Value::as_str).filter(|e| !e.is_empty()) {
                out.push_str(&format!("\n{e}"));
            }
            out
        })
    };
    match action {
        "start" => {
            let name = a.pos.get(1).ok_or_else(|| Fail("\u{1}constellation start needs the constellation's name or file".into()))?;
            let task = a.pos[2..].join(" ");
            let mut inputs = serde_json::Map::new();
            for kv in a.all("input") {
                let (k, v) = kv.split_once('=').ok_or_else(|| Fail(format!("\u{1}argument --input: give NAME=VALUE, not {kv}")))?;
                inputs.insert(k.trim().to_string(), json!(v));
            }
            let body = json!({"file": name, "task": task, "cwd": here(a), "inputs": inputs});
            let out = api(base, "/api/constellation", Some(&body), 60)?;
            Ok(result(&out, json_mode, |o| {
                let members: Vec<String> = get(o, "members").and_then(Value::as_array).cloned().unwrap_or_default().iter()
                    .map(|m| format!("{} ({})", s_or_empty(m, "name"), s_or_empty(m, "label"))).collect();
                let mut t = format!("started {} ({}, {}): {}", s_or_empty(o, "id"), s_or_empty(o, "name"), s_or_empty(o, "mode"), members.join(", "));
                if let Some(w) = get(o, "worktree").and_then(Value::as_str) {
                    t.push_str(&format!("\nworks in {w}"));
                }
                if get(o, "lead_session").is_some() {
                    t.push_str("\nits lead opens in a new terminal tab");
                }
                if get(o, "waiting").and_then(Value::as_bool) == Some(true) {
                    t.push_str(&format!("\nwaiting for its task: imperatorium constellation task {} \"...\" (or type it in its row in the window)",
                                        s_or_empty(o, "id")));
                }
                t
            }))
        }
        "check" => {
            let name = a.pos.get(1).ok_or_else(|| Fail("\u{1}constellation check needs the constellation's name or file".into()))?;
            let out = api(base, "/api/constellation/check", Some(&json!({"file": name, "cwd": here(a)})), 30)?;
            Ok(result(&out, json_mode, |o| {
                let mut t = format!("{} reads: {} ({})", s_or_empty(o, "name"), s_or_empty(o, "description"), s_or_empty(o, "mode"));
                for m in get(o, "resolved").and_then(Value::as_array).cloned().unwrap_or_default() {
                    t.push_str(&format!("\n  {:<14} {:<28} {}", s_or_empty(&m, "name"), s_or_empty(&m, "label"), s_or_empty(&m, "access")));
                }
                t
            }))
        }
        "new" => {
            let mut body = json!({"cwd": here(a), "home": a.flag("home")});
            if let Some(t) = a.pos.get(1) {
                body["template"] = json!(t);
            }
            let out = api(base, "/api/constellation/new", Some(&body), 15)?;
            Ok(result(&out, json_mode, |o| {
                let mut t = String::new();
                for f in get(o, "written").and_then(Value::as_array).cloned().unwrap_or_default() {
                    t.push_str(&format!("wrote {}\n", f.as_str().unwrap_or("")));
                }
                for f in get(o, "kept").and_then(Value::as_array).cloned().unwrap_or_default() {
                    t.push_str(&format!("kept {} (already there)\n", f.as_str().unwrap_or("")));
                }
                t.trim_end().to_string()
            }))
        }
        "files" => {
            let out = api(base, &format!("/api/constellation/files?cwd={}", quote(&here(a))), None, 15)?;
            Ok(result(&out, json_mode, |o| {
                let list = get(o, "constellations").and_then(Value::as_array).cloned().unwrap_or_default();
                if list.is_empty() {
                    return format!("none here; `imperatorium constellation new` writes the templates ({})",
                                   get(o, "templates").and_then(Value::as_array).map(|t| t.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default());
                }
                list.iter().map(|c| match get(c, "error").and_then(Value::as_str) {
                    Some(e) => format!("{:<20} does not read: {e}", s_or_empty(c, "file")),
                    None => format!("{:<20} {:<5} {}{}", s_or_empty(c, "name"), s_or_empty(c, "mode"), s_or_empty(c, "description"),
                                    if get(c, "built_in").and_then(Value::as_bool) == Some(true) { " (built in; constellation new copies it to edit)" } else { "" }),
                }).collect::<Vec<_>>().join("\n")
            }))
        }
        "show" => {
            let id = a.pos.get(1).ok_or_else(|| Fail("\u{1}constellation show needs an id".into()))?;
            Ok(show(&api(base, &format!("/api/constellation?id={}", quote(id)), None, 15)?))
        }
        "list" => {
            let got = api(base, "/api/constellations", None, 15)?;
            if json_mode {
                println!("{}", dumps2(&got));
            } else {
                for r in get(&got, "constellations").and_then(Value::as_array).cloned().unwrap_or_default() {
                    println!("{}  {:<11} {:<20} {:<5} {}", s_or_empty(&r, "id"), s_or_empty(&r, "state"), s_or_empty(&r, "name"),
                             s_or_empty(&r, "mode"), take(&s_or_empty(&r, "task"), 60));
                }
            }
            Ok(0)
        }
        "task" => {
            let id = a.pos.get(1).ok_or_else(|| Fail("\u{1}constellation task needs an id and the task".into()))?;
            let task = a.pos[2..].join(" ");
            let out = api(base, "/api/constellation/task", Some(&json!({"id": id, "task": task})), 30)?;
            Ok(result(&out, json_mode, |o| format!("{} ({}) runs it: run {}", s_or_empty(o, "id"), s_or_empty(o, "name"),
                                                   get(o, "run").and_then(Value::as_u64).unwrap_or(1))))
        }
        "stop" => {
            let id = a.pos.get(1).ok_or_else(|| Fail("\u{1}constellation stop needs an id".into()))?;
            let out = api(base, "/api/constellation/stop", Some(&json!({"id": id})), 15)?;
            Ok(result(&out, json_mode, |_| format!("stopping {id}")))
        }
        other => Err(Fail(format!("\u{1}argument action: invalid choice: {} (choose from 'start', 'task', 'check', 'new', 'files', 'show', 'list', 'stop')",
                                  pystr_repr(other)))),
    }
}
