//! `imperatorium relay`: start a Relay, read one, list, stop, or plan.

use super::*;

/// `imperatorium relay ...`: start a Relay, read one, list, stop, or see
/// what a sentence would start.
pub(super) fn cmd_relay(a: &Args, base: &str) -> Res<i32> {
    let Some(action) = a.pos.first().map(String::as_str) else {
        return Err(Fail("\u{1}the following arguments are required: action (start, plan, show, list, stop)".into()));
    };
    let json_mode = a.flag("json");
    let show = |r: &Value| -> i32 {
        record(r, json_mode, |r| {
            let steps: Vec<String> = get(r, "steps").and_then(Value::as_array).cloned().unwrap_or_default().iter()
                .map(|s| format!("{}{}", s_or_empty(s, "kind"),
                    match get(s, "approved").and_then(Value::as_bool) { Some(true) => " (approve)", Some(false) => " (changes)", None => "" }))
                .collect();
            let mut out = format!("{}  {}  round {}/{}  {} builds, {} reviews  {}\n{}", s_or_empty(r, "id"), s_or_empty(r, "state"),
                get(r, "round").and_then(Value::as_u64).unwrap_or(0), get(r, "rounds").and_then(Value::as_u64).unwrap_or(0),
                s_or_empty(r, "implement_label"), s_or_empty(r, "review_label"),
                get(r, "cost").and_then(Value::as_f64).map(crate::helpers::money).unwrap_or_default(), steps.join(" > "));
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
            let task = a.pos[1..].join(" ");
            if a.opt("review").is_none() && a.opt("recipe").is_none() {
                return fail("relay start needs --review MODEL (or --recipe NAME)");
            }
            if task.trim().is_empty() {
                return fail("relay start needs the task");
            }
            let cwd = match a.opt("cwd") {
                Some(c) => c.to_string(),
                None => std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
            };
            let mut body = json!({"task": task, "cwd": cwd});
            if let Some(r) = a.opt("review") {
                body["review"] = json!(r.split(',').map(str::trim).filter(|x| !x.is_empty()).collect::<Vec<_>>());
            }
            for k in ["implement", "check", "recipe", "plan"] {
                if let Some(v) = a.opt(k) {
                    body[k] = json!(v);
                }
            }
            if let Some(n) = a.opt("rounds") {
                body["rounds"] = json!(n.parse::<u64>().map_err(|_| Fail(format!("\u{1}argument --rounds: not a number: {n}")))?);
            }
            let out = api(base, "/api/relay", Some(&body), 30)?;
            Ok(result(&out, json_mode, |o| format!("started {}: {} builds, {} reviews, up to {} rounds",
                s_or_empty(o, "id"), s_or_empty(o, "implement"), s_or_empty(o, "review"), get(o, "rounds").and_then(Value::as_u64).unwrap_or(0))))
        }
        "plan" => {
            let out = api(base, "/api/relay/plan", Some(&json!({"text": a.pos[1..].join(" ")})), 15)?;
            println!("{}", dumps2(&out));
            Ok(i32::from(get(&out, "ok") != Some(&json!(true))))
        }
        "show" => {
            let id = a.pos.get(1).ok_or_else(|| Fail("\u{1}relay show needs an id".into()))?;
            Ok(show(&api(base, &format!("/api/relay?id={}", quote(id)), None, 15)?))
        }
        "list" => {
            let got = api(base, "/api/relays", None, 15)?;
            if json_mode {
                println!("{}", dumps2(&got));
            } else {
                for r in get(&got, "relays").and_then(Value::as_array).cloned().unwrap_or_default() {
                    println!("{}  {:<10} {:>3}/{:<3} {}", s_or_empty(&r, "id"), s_or_empty(&r, "state"),
                             get(&r, "round").and_then(Value::as_u64).unwrap_or(0), get(&r, "rounds").and_then(Value::as_u64).unwrap_or(0),
                             take(&s_or_empty(&r, "task"), 70));
                }
            }
            Ok(0)
        }
        "stop" => {
            let id = a.pos.get(1).ok_or_else(|| Fail("\u{1}relay stop needs an id".into()))?;
            let out = api(base, "/api/relay/stop", Some(&json!({"id": id})), 15)?;
            Ok(result(&out, json_mode, |_| format!("stopping {id}")))
        }
        other => Err(Fail(format!("\u{1}argument action: invalid choice: {} (choose from 'start', 'plan', 'show', 'list', 'stop')",
                                  pystr_repr(other)))),
    }
}
