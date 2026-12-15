//! Scheduled: what a session set to run later (2026-12-14, user request: an
//! agent that acts hours or days after the last prompt should not be a
//! mystery). The open session's tile lists them under Scheduled, and the Map
//! draws each as a pill at the end of its session's row.
//!
//! From the transcript (sessionstat's fold): `ScheduleWakeup` (at most an
//! hour ahead) and `CronCreate` (one-shot, or recurring for up to 30 days).
//! Both live only in their session: they end with it. A recurring job's
//! first run time is Claude Code's own (`nextFireAt`, which includes the
//! fixed offset the scheduler adds to each job); later runs are the next
//! cron matches with that same offset. The scheduler may also run a
//! recurring job up to half its period late (at most 30 minutes): shown as
//! `late_up_to`.
//!
//! Not covered: cloud scheduled tasks (`/schedule`, RemoteTrigger) run in
//! Anthropic's cloud, not in a session here, and are not listed
//! (2026-12-14, the user's decision; README "Scheduled").

use serde_json::{json, Map, Value};

use crate::pyish::truthy;

/// A recurring CronCreate job is deleted after its last run, 30 days on.
pub const RECURRING_DAYS: f64 = 30.0;
/// The most a recurring job may run late: half its period, at most this.
const LATE_MAX_S: f64 = 1800.0;

/// One field of a cron expression: the values it allows.
fn field(spec: &str, lo: u32, hi: u32) -> Option<Vec<bool>> {
    let mut ok = vec![false; hi as usize + 1];
    for part in spec.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (r, s.parse::<u32>().ok().filter(|s| *s > 0)?),
            None => (part, 1),
        };
        let (a, b) = if range == "*" {
            (lo, hi)
        } else if let Some((a, b)) = range.split_once('-') {
            (a.parse().ok()?, b.parse().ok()?)
        } else {
            let a: u32 = range.parse().ok()?;
            // "5/15": from 5 to the end, as cron reads it.
            (a, if part.contains('/') { hi } else { a })
        };
        if a < lo || b > hi || a > b {
            return None;
        }
        let mut v = a;
        while v <= b {
            ok[v as usize] = true;
            v += step;
        }
    }
    Some(ok)
}

/// A parsed 5-field cron expression: minute hour day-of-month month
/// day-of-week (0 or 7 Sunday), in local time.
#[derive(Debug)]
pub struct Cron {
    minute: Vec<bool>,
    hour: Vec<bool>,
    dom: Vec<bool>,
    month: Vec<bool>,
    dow: Vec<bool>,
    /// Day-of-month and day-of-week both restricted: either may match.
    either_day: bool,
}

impl Cron {
    pub fn parse(expr: &str) -> Option<Cron> {
        let f: Vec<&str> = expr.split_whitespace().collect();
        let [mi, h, dom, mo, dow] = f.as_slice() else { return None };
        let mut dw = field(dow, 0, 7)?;
        if dw[7] {
            dw[0] = true;
        }
        Some(Cron {
            minute: field(mi, 0, 59)?,
            hour: field(h, 0, 23)?,
            dom: field(dom, 1, 31)?,
            month: field(mo, 1, 12)?,
            dow: dw,
            either_day: *dom != "*" && *dow != "*",
        })
    }

    fn day_ok(&self, y: i64, m: u32, d: u32) -> bool {
        if !self.month[m as usize] {
            return false;
        }
        // 1970-01-01 was a Thursday (4); Sunday is 0.
        let wd = (crate::paths::days_from_civil(y, m, d) + 4).rem_euclid(7) as usize;
        let (a, b) = (self.dom[d as usize], self.dow[wd]);
        if self.either_day { a || b } else { a && b }
    }

    /// The first local time (y, m, d, h, mi) strictly after `from` that
    /// matches, within about five years; None if there is none.
    pub fn next_after(&self, from: (i64, u32, u32, u32, u32)) -> Option<(i64, u32, u32, u32, u32)> {
        let (y, m, d, h, mi) = from;
        let start = crate::paths::days_from_civil(y, m, d);
        for day in start..start + 366 * 5 {
            let (cy, cm, cd) = crate::paths::civil(day);
            if !self.day_ok(cy, cm, cd) {
                continue;
            }
            let first = day == start;
            for hh in 0..24u32 {
                if !self.hour[hh as usize] || (first && hh < h) {
                    continue;
                }
                for mm in 0..60u32 {
                    if !self.minute[mm as usize] || (first && hh == h && mm <= mi) {
                        continue;
                    }
                    return Some((cy, cm, cd, hh, mm));
                }
            }
        }
        None
    }
}

/// The local wall-clock minute of Unix time `t`: (y, m, d, h, mi).
fn local_minute(t: f64) -> (i64, u32, u32, u32, u32) {
    let (y, m, d) = crate::paths::local_date(t);
    let midnight = crate::paths::local_to_epoch(y, m, d, 0, 0, 0);
    let mins = (((t - midnight) / 60.0).floor().max(0.0) as u32).min(24 * 60 - 1);
    (y, m, d, mins / 60, mins % 60)
}

/// The Unix time of the first match of `cron` strictly after `t`.
pub fn next_after(cron: &Cron, t: f64) -> Option<f64> {
    let (y, m, d, h, mi) = cron.next_after(local_minute(t))?;
    Some(crate::paths::local_to_epoch(y, m, d, h, mi, 0))
}

/// A recurring job's next run after `now`: the next cron match with the
/// job's own offset (its first run, Claude Code's figure, minus the match it
/// was shifted from), and how late it may still be.
pub fn recurring_next(expr: &str, created: f64, first: Option<f64>, now: f64) -> Option<(f64, f64)> {
    let cron = Cron::parse(expr)?;
    let base = next_after(&cron, created - 60.0)?;
    let offset = first.map(|f| f - base).filter(|o| (0.0..=LATE_MAX_S).contains(o)).unwrap_or(0.0);
    let next = next_after(&cron, now - offset - 1.0)? + offset;
    let after = next_after(&cron, next - offset)?;
    let late = ((after - (next - offset)) * 0.5).min(LATE_MAX_S);
    Some((next, late))
}

/// The scheduled items of one session, from its transcript summary
/// (`wakeups`), soonest first: each {id, source, kind, label, prompt, cron,
/// recurring, created, fires_at, late_up_to, expires_at, tool_id}. Items
/// already past (a one-shot that fired) are not in `wakeups`.
pub fn from_stat(stat: &Value, now: f64) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for w in stat.get("wakeups").and_then(Value::as_array).into_iter().flatten() {
        let Some(o) = w.as_object() else { continue };
        let id = o.get("id").and_then(Value::as_str).unwrap_or("");
        if id.is_empty() {
            continue;
        }
        let s = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let created = o.get("started").and_then(Value::as_f64);
        let mut fires = o.get("fires_at").and_then(Value::as_f64).filter(|f| *f != 0.0);
        let recurring = truthy(o.get("recurring"));
        let cron = s("cron");
        let mut late = 0.0;
        let mut expires = None;
        if recurring {
            if let Some(c) = created {
                let end = c + RECURRING_DAYS * 86400.0;
                if now > end + LATE_MAX_S {
                    continue; // its last run is past; Claude Code deleted it
                }
                expires = Some(end);
                if let Some((n, l)) = recurring_next(&cron, c, fires, now) {
                    fires = Some(n);
                    late = l;
                }
            }
        }
        let kind = if id.starts_with("cron:") { "cron" } else { "wakeup" };
        let mut item = Map::new();
        item.insert("id".into(), json!(id));
        item.insert("source".into(), json!(if kind == "cron" { "CronCreate" } else { "ScheduleWakeup" }));
        item.insert("kind".into(), json!(kind));
        item.insert("label".into(), json!(s("label")));
        item.insert("prompt".into(), json!(s("prompt")));
        item.insert("cron".into(), if cron.is_empty() { Value::Null } else { json!(cron) });
        item.insert("recurring".into(), json!(recurring));
        item.insert("created".into(), created.map(|c| json!(c)).unwrap_or(Value::Null));
        item.insert("fires_at".into(), fires.map(|f| json!(f)).unwrap_or(Value::Null));
        item.insert("late_up_to".into(), json!(late));
        item.insert("expires_at".into(), expires.map(|e| json!(e)).unwrap_or(Value::Null));
        item.insert("tool_id".into(), json!(s("tool_id")));
        out.push(Value::Object(item));
    }
    sort(&mut out);
    out
}

/// An item for the session's row and the Map: its prompt cut short (the
/// tile asks /api/awaited for the whole of it).
pub fn brief(item: &Value) -> Value {
    let mut v = item.clone();
    if let Some(p) = v.get("prompt").and_then(Value::as_str) {
        v["prompt"] = json!(crate::pyish::take(p, BRIEF_PROMPT_CHARS));
    }
    v
}
const BRIEF_PROMPT_CHARS: usize = 300;

/// A scheduled item as a row of the tile's task list (/api/awaited), as
/// taskout draws a wakeup.
pub fn as_task(item: &Value) -> Value {
    let mut t = item.clone();
    t["kind"] = json!("wakeup");
    t["started"] = item["created"].clone();
    t["text"] = item["label"].clone();
    t
}

/// Soonest first; those with no time last.
pub fn sort(items: &mut [Value]) {
    let at = |v: &Value| v.get("fires_at").and_then(Value::as_f64).unwrap_or(f64::INFINITY);
    items.sort_by(|a, b| at(a).partial_cmp(&at(b)).unwrap_or(std::cmp::Ordering::Equal));
}

// -- the machine's own schedulers --------------------------------------------
// A session can also leave work to the OS: a Windows scheduled task, a cron
// line, an `at` job, a systemd timer, a launchd job. These outlive the
// session. The PostToolUse hook reads them from a Bash or PowerShell call
// (`os_jobs`, sent as `os_scheduled`); the dispatcher keeps them, asks
// Windows for a task's next run, and forgets one deleted the same way.

/// Jobs one call may report.
const MAX_OS_JOBS: usize = 8;
/// What is kept of a job's command or timing words.
const OS_TEXT_CHARS: usize = 300;

/// One job a command made or deleted.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct OsJob {
    /// "schtasks", "Register-ScheduledTask", "at", "crontab",
    /// "systemd-run", "systemd timer", "launchd".
    pub scheduler: &'static str,
    /// "create" or "delete".
    pub op: &'static str,
    /// Its name, where the scheduler has one.
    pub name: Option<String>,
    /// When, in the command's own words ("/sc daily /st 09:00", "3 2 * * *").
    pub when: String,
    /// What it runs, as the command said.
    pub command: String,
}

impl OsJob {
    pub fn json(&self) -> Value {
        json!({"scheduler": self.scheduler, "op": self.op, "name": self.name,
               "when": crate::pyish::take(&self.when, OS_TEXT_CHARS),
               "command": crate::pyish::take(&self.command, OS_TEXT_CHARS)})
    }
}

/// The value after flag `flag` (any of `names`, case ignored), as schtasks
/// and PowerShell take them: `/tn X`, `-TaskName X`, `--unit=X`.
fn flag_value(args: &[String], names: &[&str]) -> Option<String> {
    for (i, a) in args.iter().enumerate() {
        let l = a.to_lowercase();
        for n in names {
            if l == *n {
                return args.get(i + 1).cloned();
            }
            if l.starts_with(&format!("{n}=")) {
                return Some(a[n.len() + 1..].to_string());
            }
        }
    }
    None
}

fn has_flag(args: &[String], names: &[&str]) -> bool {
    args.iter().any(|a| {
        let l = a.to_lowercase();
        names.iter().any(|n| l == *n || l.starts_with(&format!("{n}=")))
    })
}

/// A cron line (five timing fields, then the command) anywhere in `text`.
fn cron_lines(text: &str) -> Vec<(String, String)> {
    static R: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = R.get_or_init(|| {
        regex::Regex::new(r#"(?m)(?:^|["'\n])\s*((?:[0-9*/,-]+\s+){4}[0-9A-Za-z*/,-]+)\s+([^"'\n]+)"#).unwrap()
    });
    re.captures_iter(text)
        .filter(|c| Cron::parse(&c[1]).is_some())
        .map(|c| (c[1].split_whitespace().collect::<Vec<_>>().join(" "), c[2].trim().to_string()))
        .collect()
}

/// The jobs one command line makes or deletes. `posix`: Bash (else
/// PowerShell). Shells run with `-c`/`-Command` are read too.
pub fn os_jobs_in(cmd: &str, posix: bool) -> Vec<OsJob> {
    let mut out = Vec::new();
    jobs_into(cmd, posix, 0, &mut out);
    out.truncate(MAX_OS_JOBS);
    out
}

fn jobs_into(cmd: &str, posix: bool, depth: usize, out: &mut Vec<OsJob>) {
    use crate::network::{program_and_args, shell_line, simple_commands};
    let commands = simple_commands(cmd, posix);
    // PowerShell builds a task's trigger and action in commands of their
    // own before Register-ScheduledTask: read them from the whole call.
    let cmdlet_args = |name: &str| -> Option<Vec<String>> {
        commands.iter().find_map(|w| {
            let i = w.iter().position(|x| x.eq_ignore_ascii_case(name))?;
            Some(w[i + 1..].to_vec())
        })
    };
    for words in &commands {
        // A PowerShell cmdlet may follow an assignment (`$t = ...`).
        let cmdlet = words.iter().position(|w| {
            ["register-scheduledtask", "unregister-scheduledtask"].contains(&w.to_lowercase().as_str())
        });
        if let Some(i) = cmdlet {
            let args = &words[i + 1..];
            let name = flag_value(args, &["-taskname"]).or_else(|| args.first().filter(|a| !a.starts_with('-')).cloned());
            if words[i].to_lowercase().starts_with("unregister") {
                out.push(OsJob { scheduler: "Register-ScheduledTask", op: "delete", name, ..Default::default() });
            } else {
                let when = cmdlet_args("New-ScheduledTaskTrigger").map(|a| a.join(" ")).unwrap_or_default();
                let action = cmdlet_args("New-ScheduledTaskAction")
                    .map(|a| [flag_value(&a, &["-execute"]), flag_value(&a, &["-argument"])].into_iter().flatten().collect::<Vec<_>>().join(" "))
                    .unwrap_or_default();
                out.push(OsJob { scheduler: "Register-ScheduledTask", op: "create", name, when, command: action });
            }
            continue;
        }
        let Some((prog, args)) = program_and_args(words) else { continue };
        if let Some((inner, inner_posix)) = shell_line(&prog, &args) {
            if depth < 3 {
                jobs_into(&inner, inner_posix, depth + 1, out);
            }
            continue;
        }
        let low: Vec<String> = args.iter().map(|a| a.to_lowercase()).collect();
        match prog.as_str() {
            "schtasks" => {
                let name = flag_value(&args, &["/tn", "-tn"]);
                if has_flag(&args, &["/create", "-create", "/change", "-change"]) {
                    let mut when = Vec::new();
                    for f in ["/sc", "/mo", "/d", "/st", "/sd", "/ed", "/et", "/ri", "/du"] {
                        if let Some(v) = flag_value(&args, &[f, &f.replacen('/', "-", 1)]) {
                            when.push(format!("{f} {v}"));
                        }
                    }
                    let command = flag_value(&args, &["/tr", "-tr"]).unwrap_or_default();
                    out.push(OsJob { scheduler: "schtasks", op: "create", name, when: when.join(" "), command });
                } else if has_flag(&args, &["/delete", "-delete"]) {
                    out.push(OsJob { scheduler: "schtasks", op: "delete", name, ..Default::default() });
                }
            }
            "at" if !args.is_empty() && !low.iter().any(|a| ["-l", "-r", "-d", "-c"].contains(&a.as_str())) => {
                out.push(OsJob { scheduler: "at", op: "create", when: args.join(" "), ..Default::default() });
            }
            "crontab" if !low.iter().any(|a| a == "-l" || a == "-e") => {
                if low.iter().any(|a| a == "-r") {
                    out.push(OsJob { scheduler: "crontab", op: "delete", when: "all of this user's cron lines".into(), ..Default::default() });
                    continue;
                }
                // The lines it installs, where the call wrote them out.
                let lines = cron_lines(cmd);
                if lines.is_empty() {
                    out.push(OsJob { scheduler: "crontab", op: "create", when: "a new crontab".into(), ..Default::default() });
                }
                for (when, command) in lines {
                    out.push(OsJob { scheduler: "crontab", op: "create", when, command, ..Default::default() });
                }
            }
            "systemd-run" if has_flag(&args, &["--on-calendar", "--on-active", "--on-boot", "--on-startup", "--on-unit-active", "--on-unit-inactive"]) => {
                let when: Vec<&String> = args.iter().filter(|a| a.starts_with("--on-")).collect();
                let name = flag_value(&args, &["--unit", "-u"]);
                let command = args.iter().skip_while(|a| a.starts_with('-') || a.contains('=')).cloned().collect::<Vec<_>>().join(" ");
                out.push(OsJob { scheduler: "systemd-run", op: "create", name,
                                 when: when.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" "), command });
            }
            "systemctl" => {
                let verb = low.iter().find(|a| !a.starts_with('-')).cloned().unwrap_or_default();
                let op = match verb.as_str() {
                    "enable" | "start" => "create",
                    "disable" | "stop" => "delete",
                    _ => continue,
                };
                for t in args.iter().filter(|a| a.ends_with(".timer")) {
                    out.push(OsJob { scheduler: "systemd timer", op, name: Some(t.clone()), ..Default::default() });
                }
            }
            "launchctl" => {
                let verb = low.first().cloned().unwrap_or_default();
                let op = match verb.as_str() {
                    "load" | "bootstrap" => "create",
                    "unload" | "bootout" | "remove" => "delete",
                    _ => continue,
                };
                for plist in args.iter().filter(|a| a.ends_with(".plist")) {
                    let stem = plist.rsplit(['/', '\\']).next().unwrap_or(plist).trim_end_matches(".plist").to_string();
                    out.push(OsJob { scheduler: "launchd", op, name: Some(stem), ..Default::default() });
                }
            }
            _ => {}
        }
    }
}

/// Jobs kept per session.
pub const OS_KEPT: usize = 20;
/// A job the machine never confirmed is forgotten after this long.
const OS_UNCONFIRMED_DAYS: f64 = 30.0;

/// Which scheduler a job is in: Windows' one task list, whichever way it
/// was made.
fn os_family(scheduler: &str) -> &str {
    match scheduler {
        "schtasks" | "Register-ScheduledTask" => "windows",
        s => s,
    }
}

/// A job's id in its session's list: its scheduler and name, else what it
/// runs and when.
pub fn os_id(job: &Map<String, Value>) -> String {
    let s = |k: &str| job.get(k).and_then(Value::as_str).unwrap_or("");
    let what = if s("name").is_empty() { format!("{} {}", s("when"), s("command")) } else { s("name").to_lowercase() };
    crate::pyish::take(&format!("{}:{}", os_family(s("scheduler")), what.trim()), 200)
}

/// Whether delete `del` (made on `host`) removes kept job `job`: the same
/// scheduler on the same machine, and the same name (`crontab -r` removes
/// every cron line).
pub fn os_deletes(del: &Map<String, Value>, host: Option<&str>, job: &Value) -> bool {
    let s = |m: &Map<String, Value>, k: &str| m.get(k).and_then(Value::as_str).map(str::to_string);
    let Some(j) = job.as_object() else { return false };
    if j.get("host").and_then(Value::as_str) != host
        || os_family(&s(del, "scheduler").unwrap_or_default()) != os_family(&s(j, "scheduler").unwrap_or_default())
    {
        return false;
    }
    match s(del, "name") {
        Some(n) => s(j, "name").is_some_and(|m| m.eq_ignore_ascii_case(&n)),
        None => s(del, "scheduler").as_deref() == Some("crontab"),
    }
}

/// Pure: the scheduled items of a session's kept OS jobs (see `from_stat`
/// for the shape), dropping one never confirmed after OS_UNCONFIRMED_DAYS.
pub fn os_items(jobs: &[Value], now: f64) -> Vec<Value> {
    let mut out = Vec::new();
    for j in jobs.iter().filter_map(Value::as_object) {
        let s = |k: &str| j.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let created = j.get("created").and_then(Value::as_f64).unwrap_or(now);
        let confirmed = j.get("checked_at").is_some_and(|c| !c.is_null());
        if !confirmed && now - created > OS_UNCONFIRMED_DAYS * 86400.0 {
            continue;
        }
        let name = s("name");
        let label = if !name.is_empty() { name.clone() } else if !s("command").is_empty() { s("command") } else { s("scheduler") };
        let when = s("when");
        out.push(json!({
            "id": format!("os:{}", s("id")), "source": s("scheduler"), "kind": "os",
            "label": crate::pyish::take(&label, 120), "prompt": s("command"),
            "cron": if when.is_empty() { Value::Null } else { json!(when) },
            // A machine's job usually repeats; only `at` and a one-shot
            // `systemd-run --on-active` run once.
            "recurring": !(s("scheduler") == "at" || when.starts_with("--on-active")),
            "created": created, "fires_at": j.get("next_run").cloned().unwrap_or(Value::Null),
            "late_up_to": 0, "expires_at": Value::Null, "tool_id": j.get("tool_id").cloned().unwrap_or(Value::Null),
            "host": j.get("host").cloned().unwrap_or(Value::Null),
            "confirmed": confirmed, "state": j.get("state").cloned().unwrap_or(Value::Null),
            "outlives_session": true,
        }));
    }
    out
}

/// What Windows says of task `name` (`\Folder\Name` or a bare name): its next
/// run (Unix seconds, None when it has none) and state; Ok(None) when there
/// is no such task. Through PowerShell's ScheduledTasks module, which gives
/// the time whatever the locale.
#[cfg(windows)]
pub fn windows_task(name: &str) -> Result<Option<(Option<f64>, String)>, String> {
    let (path, leaf) = match name.rfind('\\') {
        Some(i) => (&name[..=i], &name[i + 1..]),
        None => ("\\", name),
    };
    let q = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let script = format!(
        "$ErrorActionPreference='Stop'; try {{ $t = Get-ScheduledTask -TaskPath {p} -TaskName {n} }} catch {{ 'GONE'; exit 0 }}; \
         $i = $t | Get-ScheduledTaskInfo; $n = if ($i.NextRunTime) {{ [DateTimeOffset]::new($i.NextRunTime).ToUnixTimeSeconds() }} else {{ 0 }}; \
         \"$n $($t.State)\"",
        p = q(path), n = q(leaf));
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    crate::proc::no_window(&mut cmd);
    let out = crate::proc::run_timeout(&mut cmd, std::time::Duration::from_secs(20)).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text == "GONE" {
        return Ok(None);
    }
    let (n, state) = text.split_once(' ').ok_or_else(|| format!("unexpected answer: {text:?}"))?;
    let n: f64 = n.parse().map_err(|_| format!("unexpected answer: {text:?}"))?;
    Ok(Some(((n > 0.0).then_some(n), state.to_string())))
}

/// The jobs a PostToolUse call made or deleted, for the hook's
/// `os_scheduled` (Bash and PowerShell only). A call that failed is
/// PostToolUseFailure, and is not read.
pub fn os_jobs(tool: &str, input: &Map<String, Value>) -> Vec<Value> {
    if !matches!(tool, "Bash" | "PowerShell") {
        return vec![];
    }
    let Some(cmd) = input.get("command").and_then(Value::as_str) else { return vec![] };
    os_jobs_in(cmd, tool == "Bash").iter().map(OsJob::json).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(expr: &str, from: (i64, u32, u32, u32, u32)) -> Option<(i64, u32, u32, u32, u32)> {
        Cron::parse(expr).unwrap().next_after(from)
    }

    /// Read-only: Windows answers for a task that is not there, and for one
    /// every Windows has (its next run may be none).
    #[cfg(windows)]
    #[test]
    fn windows_says_whether_a_task_is_there_and_when_it_runs() {
        let _held = crate::proc::ERROR_MODE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(windows_task("Imperatorium no such task 7f3a").unwrap(), None);
        let got = windows_task(r"\Microsoft\Windows\Defrag\ScheduledDefrag");
        assert!(matches!(&got, Ok(Some((_, state))) if !state.is_empty()), "{got:?}");
    }

    fn jobs(cmd: &str, posix: bool) -> Vec<(String, String, Option<String>, String, String)> {
        os_jobs_in(cmd, posix).into_iter()
            .map(|j| (j.scheduler.to_string(), j.op.to_string(), j.name, j.when, j.command))
            .collect()
    }

    #[test]
    fn a_windows_task_made_or_deleted_with_schtasks() {
        assert_eq!(jobs(r#"schtasks /Create /TN "Nightly Build" /TR "C:\tools\build.cmd --all" /SC DAILY /ST 02:30 /F"#, false),
                   vec![("schtasks".into(), "create".into(), Some("Nightly Build".into()), "/sc DAILY /st 02:30".into(), r"C:\tools\build.cmd --all".into())]);
        assert_eq!(jobs("schtasks.exe /delete /tn \"Nightly Build\" /f", true),
                   vec![("schtasks".into(), "delete".into(), Some("Nightly Build".into()), String::new(), String::new())]);
        assert!(jobs("schtasks /query /tn x", false).is_empty(), "a query makes nothing");
        assert!(jobs("schtasks /run /tn x", false).is_empty());
    }

    #[test]
    fn a_powershell_task_with_its_trigger_and_action() {
        let cmd = "$a = New-ScheduledTaskAction -Execute 'pwsh.exe' -Argument '-File C:\\x\\report.ps1'\n\
                   $t = New-ScheduledTaskTrigger -Daily -At 9am\n\
                   Register-ScheduledTask -TaskName 'Report' -Action $a -Trigger $t";
        assert_eq!(jobs(cmd, false), vec![("Register-ScheduledTask".into(), "create".into(), Some("Report".into()),
                                           "-Daily -At 9am".into(), "pwsh.exe -File C:\\x\\report.ps1".into())]);
        assert_eq!(jobs("Unregister-ScheduledTask -TaskName Report -Confirm:$false", false)[0].1, "delete");
        // Run through powershell -Command from Bash.
        assert_eq!(jobs("powershell -NoProfile -Command \"Register-ScheduledTask Report -Action $a\"", true)[0].2, Some("Report".into()));
    }

    #[test]
    fn cron_lines_at_jobs_and_timers() {
        let got = jobs(r#"(crontab -l 2>/dev/null; echo "15 3 * * 1 /home/me/backup.sh") | crontab -"#, true);
        assert_eq!(got, vec![("crontab".into(), "create".into(), None, "15 3 * * 1".into(), "/home/me/backup.sh".into())]);
        assert!(jobs("crontab -l", true).is_empty());
        assert_eq!(jobs("crontab -r", true)[0].1, "delete");
        assert_eq!(jobs("echo 'make deploy' | at now + 2 hours", true),
                   vec![("at".into(), "create".into(), None, "now + 2 hours".into(), String::new())]);
        assert!(jobs("at -l", true).is_empty());
        assert_eq!(jobs("systemd-run --user --on-calendar='*-*-* 04:00' --unit=prune /usr/bin/prune -a", true),
                   vec![("systemd-run".into(), "create".into(), Some("prune".into()), "--on-calendar=*-*-* 04:00".into(), "/usr/bin/prune -a".into())]);
        assert!(jobs("systemd-run --user /usr/bin/now", true).is_empty(), "no timer: it runs at once");
        assert_eq!(jobs("systemctl --user enable --now prune.timer", true)[0].2, Some("prune.timer".into()));
        assert_eq!(jobs("systemctl --user disable prune.timer", true)[0].1, "delete");
        assert_eq!(jobs("launchctl load ~/Library/LaunchAgents/com.me.sync.plist", true)[0].2, Some("com.me.sync".into()));
        assert!(jobs("ls; echo hi; cargo test", true).is_empty());
    }

    #[test]
    fn fields_steps_ranges_and_lists() {
        assert_eq!(next("*/5 * * * *", (2026, 12, 14, 10, 7)), Some((2026, 12, 14, 10, 10)));
        assert_eq!(next("7 * * * *", (2026, 12, 14, 10, 7)), Some((2026, 12, 14, 11, 7)), "strictly after");
        assert_eq!(next("57 8 * * *", (2026, 12, 14, 9, 0)), Some((2026, 12, 15, 8, 57)));
        assert_eq!(next("0 9-17/4 * * *", (2026, 12, 14, 9, 30)), Some((2026, 12, 14, 13, 0)));
        assert_eq!(next("15,45 * * * *", (2026, 12, 14, 23, 50)), Some((2026, 12, 15, 0, 15)));
        assert_eq!(next("5/20 * * * *", (2026, 12, 14, 10, 6)), Some((2026, 12, 14, 10, 25)));
    }

    #[test]
    fn days_of_the_week_and_month() {
        // 2026-12-14 is a Monday.
        assert_eq!(next("0 9 * * 1-5", (2026, 12, 18, 10, 0)), Some((2026, 12, 21, 9, 0)), "Friday after 9: Monday");
        assert_eq!(next("0 9 * * 0", (2026, 12, 14, 0, 0)), Some((2026, 12, 20, 9, 0)));
        assert_eq!(next("0 9 * * 7", (2026, 12, 14, 0, 0)), Some((2026, 12, 20, 9, 0)), "7 is Sunday too");
        // A one-shot, pinned: 2:30pm on 28 February.
        assert_eq!(next("30 14 28 2 *", (2026, 12, 14, 0, 0)), Some((2027, 2, 28, 14, 30)));
        // Both restricted: either matches (the 1st, or any Friday).
        assert_eq!(next("0 0 1 * 5", (2026, 12, 14, 0, 0)), Some((2026, 12, 18, 0, 0)));
        // Never: the 31st of February.
        assert_eq!(next("0 0 31 2 *", (2026, 12, 14, 0, 0)), None);
    }

    #[test]
    fn nonsense_is_not_a_schedule() {
        for e in ["", "* * * *", "61 * * * *", "* 24 * * *", "*/0 * * * *", "a b c d e", "5-1 * * * *"] {
            assert!(Cron::parse(e).is_none(), "{e:?}");
        }
    }

    #[test]
    fn a_recurring_job_keeps_its_offset_and_says_how_late_it_may_be() {
        let created = crate::paths::local_to_epoch(2026, 12, 14, 10, 2, 0);
        // Hourly at :07; Claude Code said its first run is 10:07 plus 4 min.
        let first = crate::paths::local_to_epoch(2026, 12, 14, 10, 7, 0) + 240.0;
        let (n, late) = recurring_next("7 * * * *", created, Some(first), created + 60.0).unwrap();
        assert_eq!(n, first);
        assert_eq!(late, 1800.0, "half an hour is the most: {late}");
        // After that run: the next hour's, with the same offset.
        let (n2, _) = recurring_next("7 * * * *", created, Some(first), first + 1.0).unwrap();
        assert_eq!(n2, crate::paths::local_to_epoch(2026, 12, 14, 11, 7, 0) + 240.0);
        // Every 5 minutes: up to 2.5 minutes late.
        let (_, late) = recurring_next("*/5 * * * *", created, None, created).unwrap();
        assert_eq!(late, 150.0);
    }

    #[test]
    fn the_list_from_a_summary() {
        let now = crate::paths::local_to_epoch(2026, 12, 14, 12, 0, 0);
        let created = now - 3600.0;
        let stat = json!({"wakeups": [
            {"id": "cron:c1", "kind": "wakeups", "label": "nightly report", "prompt": "write the nightly report",
             "cron": "3 2 * * *", "recurring": true, "started": created, "fires_at": null, "tool_id": "toolu_1"},
            {"id": "wakeup", "kind": "wakeups", "label": "watching CI", "prompt": "/babysit", "started": now - 60.0,
             "fires_at": now + 600.0, "tool_id": "toolu_2"},
            {"id": "cron:old", "kind": "wakeups", "label": "x", "cron": "* * * * *", "recurring": true,
             "started": now - 31.0 * 86400.0}
        ]});
        let got = from_stat(&stat, now);
        assert_eq!(got.len(), 2, "a recurring job past its 30 days is gone: {got:?}");
        assert_eq!(got[0]["id"], "wakeup", "soonest first");
        assert_eq!(got[0]["source"], "ScheduleWakeup");
        assert_eq!(got[0]["prompt"], "/babysit");
        assert_eq!(got[1]["source"], "CronCreate");
        assert_eq!(got[1]["kind"], "cron");
        assert_eq!(got[1]["fires_at"], json!(crate::paths::local_to_epoch(2026, 12, 15, 2, 3, 0)));
        assert_eq!(got[1]["expires_at"], json!(created + 30.0 * 86400.0));
        assert_eq!(got[1]["late_up_to"], json!(1800.0));
        assert_eq!(got[1]["tool_id"], "toolu_1");
    }
}
