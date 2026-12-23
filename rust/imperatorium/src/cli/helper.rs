//! `imperatorium helper`: start a Helper, read one, list, follow up, stop.

use super::*;

/// `imperatorium helper ...`: start a Helper, read one, list, follow up, stop.
pub(super) fn cmd_helper(a: &Args, base: &str) -> Res<i32> {
    let Some(action) = a.pos.first().map(String::as_str) else {
        return Err(Fail("\u{1}the following arguments are required: action (start, show, list, send, stop)".into()));
    };
    let json_mode = a.flag("json");
    let wait: f64 = match a.opt("wait") {
        None => 0.0,
        Some(w) => w.parse::<f64>().ok().filter(|w| w.is_finite() && *w >= 0.0)
            .ok_or_else(|| Fail(format!("\u{1}argument --wait: not a number of seconds: {w}")))?
            .min(crate::helpers::MAX_WAIT_S),
    };
    let show = |rec: &Value| -> i32 {
        record(rec, json_mode, |r| {
            let mut out = format!("{}  {}  {}  {}", s_or_empty(r, "id"), s_or_empty(r, "state"), s_or_empty(r, "label"),
                                  get(r, "cost").and_then(Value::as_f64).map(crate::helpers::money).unwrap_or_default());
            if let Some(e) = get(r, "error").and_then(Value::as_str).filter(|e| !e.is_empty()) {
                out.push_str(&format!("\n{e}"));
            }
            if let Some(ans) = get(r, "answer").and_then(Value::as_str) {
                out.push_str(&format!("\n\n{ans}"));
            }
            out
        })
    };
    let one = |id: &str| -> Res<Value> {
        if wait > 0.0 {
            api(base, &format!("/api/helper?id={}&wait={wait}", quote(id)), None, wait.ceil() as u64 + 60)
        } else {
            api(base, &format!("/api/helper?id={}", quote(id)), None, 15)
        }
    };
    match action {
        "start" => {
            let brief = a.pos[1..].join(" ");
            if brief.trim().is_empty() {
                return fail("helper start needs the brief");
            }
            let cwd = match a.opt("cwd") {
                Some(c) => c.to_string(),
                None => std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
            };
            let mut body = json!({"model": a.opt("model").unwrap_or(""), "brief": brief, "cwd": cwd});
            for k in ["access", "provider", "title", "attach"] {
                if let Some(v) = a.opt(k) {
                    body[k] = json!(v);
                }
            }
            if let Some(b) = a.opt("budget") {
                body["budget"] = json!(b.parse::<f64>().map_err(|_| Fail(format!("\u{1}argument --budget: not a number: {b}")))?);
            }
            if let Some(s) = a.opt("session") {
                body["parent"] = json!(sid(&find_session(base, s)?));
            }
            let started = api(base, "/api/helper", Some(&body), 30)?;
            if get(&started, "ok") != Some(&json!(true)) || wait <= 0.0 {
                return Ok(result(&started, json_mode, |o| format!("started {} on {}", s_or_empty(o, "id"), s_or_empty(o, "label"))));
            }
            Ok(show(&one(&s_or_empty(&started, "id"))?))
        }
        "show" => {
            let id = a.pos.get(1).ok_or_else(|| Fail("\u{1}helper show needs an id".into()))?;
            Ok(show(&one(id)?))
        }
        "list" => {
            let path = match a.opt("session") {
                Some(s) => format!("/api/helpers?parent={}", quote(&sid(&find_session(base, s)?))),
                None => "/api/helpers".into(),
            };
            let got = api(base, &path, None, 15)?;
            if json_mode {
                println!("{}", dumps2(&got));
            } else {
                for h in get(&got, "helpers").and_then(Value::as_array).cloned().unwrap_or_default() {
                    println!("{}  {:<11} {:<40} {:>7}  {}", s_or_empty(&h, "id"), s_or_empty(&h, "state"),
                             take(&s_or_empty(&h, "label"), 40),
                             get(&h, "cost").and_then(Value::as_f64).map(crate::helpers::money).unwrap_or_default(),
                             take(&s_or_empty(&h, "title"), 60));
                }
            }
            Ok(0)
        }
        "send" => {
            let id = a.pos.get(1).ok_or_else(|| Fail("\u{1}helper send needs an id".into()))?;
            let text = a.pos.get(2..).unwrap_or(&[]).join(" ");
            let sent = api(base, "/api/helper/send", Some(&json!({"id": id, "text": text})), 30)?;
            if get(&sent, "ok") != Some(&json!(true)) || wait <= 0.0 {
                return Ok(result(&sent, json_mode, |_| format!("sent to {id}")));
            }
            Ok(show(&one(id)?))
        }
        "stop" => {
            let id = a.pos.get(1).ok_or_else(|| Fail("\u{1}helper stop needs an id".into()))?;
            let out = api(base, "/api/helper/stop", Some(&json!({"id": id})), 15)?;
            Ok(result(&out, json_mode, |_| format!("stopping {id}")))
        }
        other => Err(Fail(format!("\u{1}argument action: invalid choice: {} (choose from 'start', 'show', 'list', 'send', 'stop')",
                                  pystr_repr(other)))),
    }
}
