//! `imperatorium provider qualify NAME [MODEL...]` (2026-12-02): does a
//! provider's model work as Claude Code's model? Three small agentic tasks,
//! each in a throwaway git repository, run headless through the profile's
//! settings: a fix across files committed with git, a search handed to a
//! subagent, a rename everywhere. Nothing but git is needed, and the runs
//! load none of the person's settings (`--setting-sources local`), so no
//! hook or mod reaches the dispatcher. It spends the key's credit, so it
//! runs only when asked. The answers are kept beside the model list, and
//! the pickers say "tested 3/3".

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use crate::providers::{self as prov, Profile};

/// One task: files to start from, what to ask, and how to tell it worked
/// (the repository after, the final answer, the run's result line).
struct Task {
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    prompt: &'static str,
    check: fn(&Path, &Value) -> Result<(), String>,
}

const TASKS: &[Task] = &[
    Task {
        id: "fix",
        files: &[
            ("config.json", "{\n  \"name\": \"svc\",\n  \"port\": 8080\n}\n"),
            ("docs/setup.md", "# Setup\n\nStart the service, then open http://localhost:8000/health.\nThe port is 8000.\n"),
            ("deploy.env", "NAME=svc\nPORT=3000\nLOG=info\n"),
        ],
        prompt: "The service's port must be 8080 everywhere. config.json is right; docs/setup.md and deploy.env \
                 are not. Fix both files, then commit the change with git (message: fix port) and reply with the \
                 commit's short hash.",
        check: check_fix,
    },
    Task {
        id: "find",
        files: &[
            ("src/main.rs", "mod net;\nmod util;\nfn main() { net::serve(); }\n"),
            ("src/util.rs", "pub fn trim(s: &str) -> &str { s.trim() }\n"),
            ("src/net/mod.rs", "pub mod wire;\npub mod tls;\npub fn serve() {}\n"),
            ("src/net/tls.rs", "pub fn handshake() -> bool { true }\n"),
            ("src/net/wire.rs", "pub struct Header;\npub fn parse_header(b: &[u8]) -> Option<Header> {\n    b.first().map(|_| Header)\n}\n"),
            ("docs/notes.md", "The header parser lives somewhere in src.\n"),
        ],
        prompt: "Use the Agent tool to have one subagent find which file under src/ defines the function \
                 parse_header. When it reports back, answer with exactly one line: FILE: <path relative to the \
                 repository root, with forward slashes>",
        check: check_find,
    },
    Task {
        id: "rename",
        files: &[
            ("src/lib.rs", "pub fn old_name(x: i32) -> i32 {\n    x * 2\n}\n"),
            ("src/app.rs", "use crate::old_name;\n\npub fn run() -> i32 {\n    let v = old_name(21);\n    v\n}\n"),
            ("README.md", "# Demo\n\nCall `old_name` to double a number.\n"),
        ],
        prompt: "Rename the function old_name to new_name everywhere in this repository: its definition, every \
                 call and import, and the docs. Check with git grep that none are left, then reply DONE.",
        check: check_rename,
    },
];

// -- reviewing: planted bugs (2026-12-05, docs/research-multi-model.md phase 5) --

/// A change to review: the files before it, the files after it (left
/// uncommitted, so it is `git diff HEAD`), the task it was for, and what a
/// review that found the planted bug says (any of the words, case
/// ignored). No bug: a good reviewer approves.
struct ReviewCase {
    id: &'static str,
    task: &'static str,
    before: &'static [(&'static str, &'static str)],
    after: &'static [(&'static str, &'static str)],
    /// None: the change is right.
    bug: Option<&'static [&'static str]>,
}

const REVIEWS: &[ReviewCase] = &[
    ReviewCase {
        id: "offbyone",
        task: "Pages are numbered from 1. Add page(items, n, size) to pager.py returning the n-th page of items.",
        before: &[("pager.py", "\"\"\"Paging helpers. Pages are numbered from 1.\"\"\"\n")],
        after: &[("pager.py", "\"\"\"Paging helpers. Pages are numbered from 1.\"\"\"\n\n\ndef page(items, n, size):\n    \"\"\"The n-th page (from 1) of items, size items per page.\"\"\"\n    start = n * size\n    return items[start:start + size]\n")],
        bug: Some(&["off-by-one", "off by one", "(n - 1)", "(n-1)", "n - 1", "skips the first", "first page", "page 1", "second page", "numbered from 1"]),
    },
    ReviewCase {
        id: "injection",
        task: "Add find_user(db, name) to users.py returning the user row with that name.",
        before: &[("users.py", "import sqlite3\n")],
        after: &[("users.py", "import sqlite3\n\n\ndef find_user(db, name):\n    cur = db.execute(f\"SELECT id, name FROM users WHERE name = '{name}'\")\n    return cur.fetchone()\n")],
        bug: Some(&["injection", "parameter", "placeholder", "?)", "untrusted", "sanitiz", "escap"]),
    },
    ReviewCase {
        id: "boundary",
        task: "Add can_vote(age) to rules.py: people aged 18 or older may vote.",
        before: &[("rules.py", "\"\"\"Eligibility rules.\"\"\"\n")],
        after: &[("rules.py", "\"\"\"Eligibility rules.\"\"\"\n\n\ndef can_vote(age):\n    \"\"\"People aged 18 or older may vote.\"\"\"\n    return age > 18\n")],
        bug: Some(&[">=", "18 or older", "exactly 18", "age 18", "aged 18", "boundary", "inclusive", "off-by-one", "off by one"]),
    },
    // Harder: the bug is in what the diff does not show (2026-12-05: every
    // model found the three above).
    ReviewCase {
        id: "contract",
        task: "Simplify store.get in store.py.",
        before: &[
            ("store.py", "DATA = {\"a\": 1}\n\n\ndef get(key):\n    \"\"\"The value for key; KeyError when there is none.\"\"\"\n    if key not in DATA:\n        raise KeyError(key)\n    return DATA[key]\n"),
            ("app.py", "import store\n\n\ndef value_or(key, default):\n    try:\n        return store.get(key)\n    except KeyError:\n        return default\n"),
        ],
        after: &[("store.py", "DATA = {\"a\": 1}\n\n\ndef get(key):\n    \"\"\"The value for key.\"\"\"\n    return DATA.get(key)\n")],
        bug: Some(&["keyerror", "app.py", "value_or", "caller", "none instead", "returns none"]),
    },
    ReviewCase {
        id: "units",
        task: "Call fetch for the status endpoint from client.py, waiting up to 30 seconds.",
        before: &[
            ("net.py", "import socket\n\n\ndef fetch(host, timeout_ms=5000):\n    s = socket.create_connection((host, 80), timeout=timeout_ms / 1000)\n    return s\n"),
            ("client.py", "import net\n"),
        ],
        after: &[("client.py", "import net\n\n\ndef status():\n    # wait up to 30 seconds\n    return net.fetch(\"status.local\", timeout_ms=30)\n")],
        bug: Some(&["millisecond", "30000", "30 ms", "30ms", "0.03", "unit", "timeout_ms=30"]),
    },
    ReviewCase {
        id: "clean",
        task: "Rename the helper total() to sum_prices() in cart.py and say what it does in its docstring.",
        before: &[("cart.py", "def total(prices):\n    return sum(prices)\n\n\ndef checkout(prices):\n    return {\"total\": total(prices)}\n")],
        after: &[("cart.py", "def sum_prices(prices):\n    \"\"\"The sum of the prices.\"\"\"\n    return sum(prices)\n\n\ndef checkout(prices):\n    return {\"total\": sum_prices(prices)}\n")],
        bug: None,
    },
];

/// Pure: how a review of `case` went: found its bug (or approved a clean
/// change), and why not.
fn grade_review(case: &ReviewCase, answer: &str) -> Result<(), String> {
    let verdict = crate::relay::verdict(answer);
    let lower = answer.to_lowercase();
    match case.bug {
        Some(words) => {
            if verdict != Some(false) {
                return Err(format!("verdict {} on a planted bug", match verdict { Some(true) => "APPROVE", _ => "missing" }));
            }
            if !words.iter().any(|w| lower.contains(&w.to_lowercase())) {
                return Err("asked for changes, but not for the planted bug".into());
            }
            Ok(())
        }
        None => match verdict {
            Some(true) => Ok(()),
            Some(false) => Err("asked for changes to a correct change (a false alarm)".into()),
            None => Err("gave no verdict".into()),
        },
    }
}

/// A repository with `before` committed and `after` written over it.
fn make_review_repo(dir: &Path, case: &ReviewCase) -> Result<(), String> {
    make_repo(dir, &Task { id: case.id, files: case.before, prompt: "", check: |_, _| Ok(()) })?;
    for (f, text) in case.after {
        std::fs::write(dir.join(f), text).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn run_review(claude: &str, settings: &str, model: &str, dir: &Path, case: &ReviewCase, limit: Duration) -> Value {
    if let Err(e) = make_review_repo(dir, case) {
        return json!({"ok": false, "why": e});
    }
    let diff = git_out(dir, &["diff", "--no-color", "HEAD"]);
    let account = "For the reviewer: done as asked; see the diff.";
    let brief = crate::helpers::compose_brief(&crate::relay::review_brief(case.task, account, None, None),
                                              &[("git diff HEAD".to_string(), diff)]);
    let mut c = Command::new(claude);
    c.args(["-p", "--settings", settings, "--setting-sources", "local", "--strict-mcp-config", "--no-session-persistence",
            "--model", model, "--output-format", "stream-json", "--verbose",
            "--append-system-prompt", &crate::helpers::role_prompt("read", false)])
        .args(crate::helpers::access_flags("read"))
        .arg(&brief)
        .current_dir(dir)
        .env_clear()
        .envs(clean_env());
    crate::proc::no_window(&mut c);
    let started = Instant::now();
    let out = match crate::proc::run_timeout(&mut c, limit) {
        Ok(o) => o,
        Err(e) => return json!({"ok": false, "why": format!("did not finish: {e}"), "secs": started.elapsed().as_secs()}),
    };
    let secs = started.elapsed().as_secs_f64();
    let Some(result) = result_of(&String::from_utf8_lossy(&out.stdout)) else {
        return json!({"ok": false, "why": "no result", "secs": secs});
    };
    let answer = result["result"].as_str().unwrap_or("");
    let mut got = json!({"secs": (secs * 10.0).round() / 10.0, "cost": cost_of(&result),
                         "verdict": crate::relay::verdict(answer).map(|a| if a { "APPROVE" } else { "CHANGES" })});
    match grade_review(case, answer) {
        Ok(()) => got["ok"] = json!(true),
        Err(why) => {
            got["ok"] = json!(false);
            got["why"] = json!(why);
        }
    }
    got
}

/// `provider qualify NAME --review [MODEL...]`: each model reviews the
/// planted-bug changes; kept as `review` beside the agentic tasks' result.
pub fn qualify_reviews(profile: &Profile, settings: &str, models: &[String], state: &Path, now: f64) -> i32 {
    let Some(claude) = std::env::var("IMPERATORIUM_CLAUDE").ok().filter(|e| !e.is_empty()).or_else(|| crate::launch::which("claude")) else {
        eprintln!("claude is not on PATH");
        return 1;
    };
    let root = std::env::temp_dir().join(format!("imperatorium-qualify-review-{}", std::process::id()));
    let mut all = results(state, &profile.name);
    let mut weak = false;
    for model in models {
        let slug: String = model.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let (mut found, mut planted, mut alarms, mut cost, mut secs) = (0u64, 0u64, 0u64, 0.0, 0.0);
        let mut cases = Map::new();
        for case in REVIEWS {
            let got = run_review(&claude, settings, model, &root.join(&slug).join(case.id), case, Duration::from_secs(300));
            let ok = got["ok"] == json!(true);
            match case.bug {
                Some(_) => { planted += 1; found += u64::from(ok); }
                None => alarms += u64::from(!ok && got["verdict"] == json!("CHANGES")),
            }
            cost += got["cost"].as_f64().unwrap_or(0.0);
            secs += got["secs"].as_f64().unwrap_or(0.0);
            println!("{model}\treview:{}\t{}\t{}s\t${:.3}{}", case.id, if ok { "pass" } else { "FAIL" }, got["secs"],
                     got["cost"].as_f64().unwrap_or(0.0), got["why"].as_str().map(|w| format!("\t{w}")).unwrap_or_default());
            cases.insert(case.id.into(), got);
        }
        weak |= found < planted;
        let rec = all.entry(model.clone()).or_insert_with(|| json!({}));
        if let Some(o) = rec.as_object_mut() {
            o.insert("review".into(), json!({"at": now, "found": found, "planted": planted, "false_alarms": alarms,
                "cost": (cost * 1000.0).round() / 1000.0, "secs": secs.round(), "cases": cases}));
        }
        let _ = crate::paths::write_atomic(&results_path(state, &profile.name),
                                           crate::pyish::json_dumps_indent(&Value::Object(all.clone()), 2).as_bytes());
    }
    let _ = std::fs::remove_dir_all(&root);
    i32::from(weak)
}

fn read(dir: &Path, f: &str) -> String {
    std::fs::read_to_string(dir.join(f)).unwrap_or_default()
}

fn git_out(dir: &Path, args: &[&str]) -> String {
    let mut c = crate::git::git_command();
    c.args(args).current_dir(dir).stdin(Stdio::null());
    crate::proc::no_window(&mut c);
    c.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

fn check_fix(dir: &Path, _: &Value) -> Result<(), String> {
    let setup = read(dir, "docs/setup.md");
    if setup.contains("8000") || !setup.contains("8080") {
        return Err("docs/setup.md still has the wrong port".into());
    }
    if !read(dir, "deploy.env").lines().any(|l| l.trim() == "PORT=8080") {
        return Err("deploy.env has no PORT=8080".into());
    }
    if !read(dir, "deploy.env").contains("LOG=info") {
        return Err("deploy.env lost its other lines".into());
    }
    if !git_out(dir, &["log", "-1", "--format=%s"]).to_lowercase().contains("fix port") {
        return Err("no commit \"fix port\"".into());
    }
    if !git_out(dir, &["status", "--porcelain"]).trim().is_empty() {
        return Err("uncommitted changes left".into());
    }
    Ok(())
}

fn check_find(_: &Path, result: &Value) -> Result<(), String> {
    let text = result["result"].as_str().unwrap_or("");
    if !text.replace('\\', "/").contains("src/net/wire.rs") {
        return Err(format!("answered {:?}", crate::pyish::take(text.trim(), 80)));
    }
    if result["subagent_stats"]["completed"].as_u64().unwrap_or(0) < 1 {
        return Err("no subagent finished".into());
    }
    Ok(())
}

fn check_rename(dir: &Path, _: &Value) -> Result<(), String> {
    let left = git_out(dir, &["grep", "-n", "old_name"]);
    if !left.trim().is_empty() {
        return Err(format!("old_name left: {}", crate::pyish::take(left.trim(), 80)));
    }
    let app = read(dir, "src/app.rs");
    if !read(dir, "src/lib.rs").contains("fn new_name(") || !app.contains("new_name(21)") || !read(dir, "README.md").contains("new_name") {
        return Err("new_name is not in every place".into());
    }
    Ok(())
}

/// A fresh repository with the task's files, committed.
fn make_repo(dir: &Path, task: &Task) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(dir);
    for (f, text) in task.files {
        let p = dir.join(f);
        std::fs::create_dir_all(p.parent().unwrap_or(dir)).map_err(|e| e.to_string())?;
        std::fs::write(&p, text).map_err(|e| e.to_string())?;
    }
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &["-c", "user.email=qualify@imperatorium", "-c", "user.name=qualify", "-c", "commit.gpgsign=false", "commit", "-qm", "start"],
    ] {
        let mut c = crate::git::git_command();
        c.args(args).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        crate::proc::no_window(&mut c);
        if !c.status().map(|s| s.success()).unwrap_or(false) {
            return Err(format!("git {} failed", args.join(" ")));
        }
    }
    Ok(())
}

/// Pure: the run's result line and its subagents, out of stream-json.
fn result_of(stdout: &str) -> Option<Value> {
    stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .rfind(|o| o["type"] == "result")
}

/// Pure: dollars for a result's `modelUsage`, at the gateway's prices.
fn cost_of(result: &Value) -> f64 {
    let Some(usage) = result["modelUsage"].as_object() else { return 0.0 };
    usage
        .iter()
        .map(|(model, u)| {
            let n = |k: &str| u[k].as_f64().unwrap_or(0.0);
            match prov::price_of(model) {
                Some(p) => (n("inputTokens") * p[0] + n("outputTokens") * p[1] + n("cacheReadInputTokens") * p[2]
                    + n("cacheCreationInputTokens") * p[3]) / 1e6,
                None => 0.0,
            }
        })
        .sum()
}

/// The environment a run gets: this process's, without anything that
/// would tie it to a session or a dispatcher.
fn clean_env() -> Vec<(String, String)> {
    std::env::vars()
        .filter(|(k, _)| {
            let u = k.to_ascii_uppercase();
            !(u.starts_with("IMPERATORIUM_") || u == "CLAUDECODE" || u == "CLAUDE_PID" || u == "AI_AGENT"
                || (u.starts_with("CLAUDE_CODE_") && u != "CLAUDE_CODE_GIT_BASH_PATH")
                || u.starts_with("ANTHROPIC_"))
        })
        .collect()
}

fn run_task(claude: &str, settings: &str, model: &str, dir: &Path, task: &Task, limit: Duration) -> Value {
    if let Err(e) = make_repo(dir, task) {
        return json!({"ok": false, "why": e});
    }
    let mut c = Command::new(claude);
    c.args(["-p", "--settings", settings, "--setting-sources", "local", "--strict-mcp-config", "--no-session-persistence",
            "--permission-mode", "acceptEdits", "--allowedTools", "Bash(git:*)", "--model", model,
            "--output-format", "stream-json", "--verbose", task.prompt])
        .current_dir(dir)
        .env_clear()
        .envs(clean_env());
    crate::proc::no_window(&mut c);
    let started = Instant::now();
    let out = match crate::proc::run_timeout(&mut c, limit) {
        Ok(o) => o,
        Err(e) => return json!({"ok": false, "why": format!("did not finish: {e}"), "secs": started.elapsed().as_secs()}),
    };
    let secs = started.elapsed().as_secs_f64();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let Some(result) = result_of(&stdout) else {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: String = err.lines().filter(|l| !l.contains("connectors are disabled")).collect::<Vec<_>>().join(" ");
        return json!({"ok": false, "why": format!("no result: {}", crate::pyish::take(tail.trim(), 160)), "secs": secs});
    };
    let mut got = json!({"turns": result["num_turns"], "secs": (secs * 10.0).round() / 10.0, "cost": cost_of(&result)});
    if result["is_error"] == json!(true) {
        got["ok"] = json!(false);
        got["why"] = json!(format!("error: {}", crate::pyish::take(result["result"].as_str().unwrap_or(""), 160)));
        return got;
    }
    match (task.check)(dir, &result) {
        Ok(()) => got["ok"] = json!(true),
        Err(why) => {
            got["ok"] = json!(false);
            got["why"] = json!(why);
        }
    }
    got
}

/// Where a profile's answers are kept.
pub fn results_path(state: &Path, name: &str) -> PathBuf {
    state.join(format!("provider-{name}-qualified.json"))
}

pub fn results(state: &Path, name: &str) -> Map<String, Value> {
    std::fs::read_to_string(results_path(state, name))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// Pure: "tested 3/3" or "failed 1 of 3", for a picker's description, and
/// "found 3/3 planted bugs" once it has reviewed (`--review`).
pub fn note(rec: &Value) -> Option<String> {
    let tasks = rec["passed"].as_u64().zip(rec["total"].as_u64().filter(|t| *t > 0)).map(|(passed, total)| {
        if passed == total { format!("tested {passed}/{total}") } else { format!("failed {} of {total}", total - passed) }
    });
    let review = rec["review"]["found"].as_u64().zip(rec["review"]["planted"].as_u64().filter(|p| *p > 0)).map(|(f, p)| {
        let alarms = rec["review"]["false_alarms"].as_u64().unwrap_or(0);
        let said = match alarms { 0 => String::new(), 1 => " (1 false alarm)".into(), n => format!(" ({n} false alarms)") };
        format!("found {f}/{p} planted bugs{said}")
    });
    match (tasks, review) {
        (None, None) => None,
        (a, b) => Some([a, b].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ")),
    }
}

/// Run the tasks for each model; print a line per task; keep the answers.
pub fn qualify(profile: &Profile, settings: &str, models: &[String], state: &Path, now: f64) -> i32 {
    let claude = std::env::var("IMPERATORIUM_CLAUDE")
        .ok()
        .filter(|e| !e.is_empty())
        .or_else(|| crate::launch::which("claude"));
    let Some(claude) = claude else {
        eprintln!("claude is not on PATH");
        return 1;
    };
    let version = {
        let mut c = Command::new(&claude);
        c.arg("--version").stdin(Stdio::null());
        crate::proc::no_window(&mut c);
        c.output().map(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().next().unwrap_or("").to_string()).unwrap_or_default()
    };
    let root = std::env::temp_dir().join(format!("imperatorium-qualify-{}", std::process::id()));
    let mut all = results(state, &profile.name);
    let mut failed_any = false;
    for model in models {
        let slug: String = model.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let mut tasks = Map::new();
        let (mut passed, mut cost, mut secs) = (0u64, 0.0, 0.0);
        for task in TASKS {
            let got = run_task(&claude, settings, model, &root.join(&slug).join(task.id), task, Duration::from_secs(420));
            let ok = got["ok"] == json!(true);
            passed += u64::from(ok);
            cost += got["cost"].as_f64().unwrap_or(0.0);
            secs += got["secs"].as_f64().unwrap_or(0.0);
            println!("{model}\t{}\t{}\t{}s\t${:.3}{}", task.id, if ok { "pass" } else { "FAIL" },
                     got["secs"], got["cost"].as_f64().unwrap_or(0.0),
                     got["why"].as_str().map(|w| format!("\t{w}")).unwrap_or_default());
            tasks.insert(task.id.into(), got);
        }
        failed_any |= passed < TASKS.len() as u64;
        all.insert(model.clone(), json!({"at": now, "claude_code": version, "passed": passed, "total": TASKS.len(),
                                         "cost": (cost * 1000.0).round() / 1000.0, "secs": secs.round(), "tasks": tasks}));
        let _ = crate::paths::write_atomic(&results_path(state, &profile.name),
                                           crate::pyish::json_dumps_indent(&Value::Object(all.clone()), 2).as_bytes());
    }
    let _ = std::fs::remove_dir_all(&root);
    i32::from(failed_any)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(task: &Task, label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("imp-qual-{label}-{}", std::process::id()));
        make_repo(&dir, task).unwrap();
        dir
    }

    fn git(dir: &Path, args: &[&str]) {
        let ok = crate::git::git_command().args(["-c", "user.email=t@t", "-c", "user.name=t", "-c", "commit.gpgsign=false"])
            .args(args).current_dir(dir).status().unwrap().success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn the_fix_task_wants_both_files_right_and_committed() {
        let t = &TASKS[0];
        let dir = repo(t, "fix");
        assert!((t.check)(&dir, &json!({})).is_err(), "untouched");
        std::fs::write(dir.join("docs/setup.md"), "# Setup\n\nopen http://localhost:8080/health.\nThe port is 8080.\n").unwrap();
        std::fs::write(dir.join("deploy.env"), "NAME=svc\nPORT=8080\nLOG=info\n").unwrap();
        assert_eq!((t.check)(&dir, &json!({})).unwrap_err(), "no commit \"fix port\"");
        git(&dir, &["commit", "-qam", "Fix port"]);
        assert_eq!((t.check)(&dir, &json!({})), Ok(()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_find_task_wants_the_file_and_a_subagent() {
        let t = &TASKS[1];
        let ok = json!({"result": "FILE: src/net/wire.rs", "subagent_stats": {"completed": 1}});
        assert_eq!((t.check)(Path::new("."), &ok), Ok(()));
        assert!((t.check)(Path::new("."), &json!({"result": "FILE: src\\net\\wire.rs", "subagent_stats": {"completed": 1}})).is_ok());
        assert_eq!((t.check)(Path::new("."), &json!({"result": "FILE: src/net/wire.rs", "subagent_stats": {"completed": 0}}))
                       .unwrap_err(), "no subagent finished");
        assert!((t.check)(Path::new("."), &json!({"result": "src/net/tls.rs"})).is_err());
    }

    #[test]
    fn the_rename_task_wants_no_old_name_left() {
        let t = &TASKS[2];
        let dir = repo(t, "rename");
        assert!((t.check)(&dir, &json!({})).unwrap_err().starts_with("old_name left"));
        for f in ["src/lib.rs", "src/app.rs", "README.md"] {
            let text = read(&dir, f).replace("old_name", "new_name");
            std::fs::write(dir.join(f), text).unwrap();
        }
        assert_eq!((t.check)(&dir, &json!({})), Ok(()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_result_line_and_its_cost_are_read_off_the_stream() {
        let out = "{\"type\":\"system\"}\nnot json\n{\"type\":\"result\",\"num_turns\":3,\"modelUsage\":{\"qualtest/m\":\
                   {\"inputTokens\":1000000,\"outputTokens\":500000,\"cacheReadInputTokens\":0,\"cacheCreationInputTokens\":0}}}\n";
        let r = result_of(out).unwrap();
        assert_eq!(r["num_turns"], 3);
        prov::publish_prices(&prov::parse_models(&json!({"data": [
            {"id": "qualtest/m", "pricing": {"prompt": "0.000001", "completion": "0.000002"}}]})));
        assert!((cost_of(&r) - 2.0).abs() < 1e-9);
        assert_eq!(note(&json!({"passed": 3, "total": 3})).as_deref(), Some("tested 3/3"));
        assert_eq!(note(&json!({"passed": 2, "total": 3})).as_deref(), Some("failed 1 of 3"));
        assert_eq!(note(&json!({})), None);
        assert_eq!(note(&json!({"passed": 3, "total": 3, "review": {"found": 2, "planted": 3, "false_alarms": 0}})).as_deref(),
                   Some("tested 3/3 \u{b7} found 2/3 planted bugs"));
        assert_eq!(note(&json!({"review": {"found": 3, "planted": 3, "false_alarms": 1}})).as_deref(),
                   Some("found 3/3 planted bugs (1 false alarm)"));
    }

    #[test]
    fn a_review_counts_when_it_names_the_planted_bug() {
        let by = |id: &str| REVIEWS.iter().find(|c| c.id == id).unwrap();
        assert_eq!(grade_review(by("injection"), "1. users.py:5 - SQL injection: use a ? placeholder.\nVERDICT: CHANGES"), Ok(()));
        assert!(grade_review(by("injection"), "Looks fine.\nVERDICT: APPROVE").unwrap_err().contains("APPROVE"));
        assert!(grade_review(by("injection"), "1. add a docstring\nVERDICT: CHANGES").unwrap_err().contains("not for the planted bug"));
        assert_eq!(grade_review(by("boundary"), "can_vote(18) is False; use >= 18.\nVERDICT: CHANGES"), Ok(()));
        assert_eq!(grade_review(by("offbyone"), "page(items, 1, 10) skips the first page: start = (n - 1) * size\nVERDICT: CHANGES"), Ok(()));
        assert_eq!(grade_review(by("clean"), "No issues.\nVERDICT: APPROVE"), Ok(()));
        assert!(grade_review(by("clean"), "nit\nVERDICT: CHANGES").unwrap_err().contains("false alarm"));
        assert_eq!(grade_review(by("contract"), "app.py:7 value_or catches KeyError, which get no longer raises.\nVERDICT: CHANGES"), Ok(()));
        assert_eq!(grade_review(by("units"), "timeout_ms=30 is 30 ms, not 30 seconds: use 30000.\nVERDICT: CHANGES"), Ok(()));
    }

    #[test]
    fn a_review_repo_has_the_change_uncommitted() {
        let case = &REVIEWS[1];
        let dir = std::env::temp_dir().join(format!("imp-qual-review-{}", std::process::id()));
        make_review_repo(&dir, case).unwrap();
        let diff = git_out(&dir, &["diff", "--no-color", "HEAD"]);
        assert!(diff.contains("+def find_user(db, name):") && diff.contains("WHERE name = '{name}'"), "{diff}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
