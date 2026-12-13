//! Spend: the budget, the cost ledger, usage windows and the error report.

use super::*;

impl Shared {
    /// Control._budget_crossed: a usage threshold was crossed. Notifications
    /// come with the notifier's port; the event is recorded as Python does.
    pub(super) fn budget_crossed(&self, crossing: &Value) {
        let window = crossing["window"].as_str().unwrap_or("");
        // The plan's own windows running low: a provider with a key keeps
        // sessions working (overflow, docs/research-openrouter.md).
        let mut crossing = crossing.clone();
        if ["five_hour", "seven_day"].contains(&window) {
            if let Some(h) = self.overflow_hint() {
                crossing["hint"] = json!(h);
            }
        }
        let crossing = &crossing;
        let channels = self.notify_enabled();
        let text = self.notifier.budget(&channels, crossing);
        let store = &self.store;
        let e = json!({"kind": "budget", "summary": text, "window": window, "used": crossing["used"]});
        store.add_event_json(e);
    }

    /// One look at the account's monthly spend limit (`account_spend`): the
    /// seconds to wait before the next. A reading goes in as the spend_limit
    /// window, a crossing is announced like a statusline's, and a failure
    /// leaves what is there (the last reading is kept in limits.json).
    pub(super) fn poll_account_spend(&self, failures: &mut u32) -> f64 {
        use crate::account_spend as acct;
        let now = Self::now();
        let wait = |n: u32| (acct::every() * 2f64.powi(n.min(8) as i32)).min(acct::BACKOFF_MAX);
        let Some(token) = acct::token(now) else {
            // Not logged in on disk, or the token is waiting to be renewed.
            return acct::every();
        };
        match acct::fetch(&token, std::time::Duration::from_secs(15)) {
            Ok(body) => {
                *failures = 0;
                let limits = acct::account_windows(&body, now);
                if !limits.is_empty() {
                    if let Some(crossing) = self.usage.ingest_account(&limits, now) {
                        self.budget_crossed(&crossing);
                    }
                }
                self.check_unseen(&body, now);
                acct::every()
            }
            Err(acct::Failure::Auth) => acct::every() * 2.0,
            Err(acct::Failure::Other(why)) => {
                *failures += 1;
                if *failures == 1 {
                    eprintln!("imperatorium: account spend: {why}");
                }
                wait(*failures)
            }
        }
    }

    /// One reading of the plan's windows set beside the spending Imperatorium
    /// sees (unseen.rs): this machine's transcripts (Claude models only - a
    /// provider's are not the plan's), and what host sessions and Claude
    /// Helpers on hosts added. A finding is pushed, spoken and logged.
    pub(super) fn check_unseen(&self, body: &Value, now: f64) {
        let windows = crate::unseen::windows_of(body);
        if windows.is_empty() {
            return;
        }
        let mut remote = self.usage.remote_costs();
        remote.extend(self.helper_book().recs.iter().filter_map(|(id, r)| {
            let on_host = r.get("host").and_then(Value::as_str).is_some_and(|h| !h.is_empty());
            let plan = r.get("provider").is_none_or(|p| p.is_null() || p.as_str() == Some(""));
            (on_host && plan).then(|| Some((id.clone(), r.get("cost")?.as_f64()?))).flatten()
        }));
        let said = {
            let mut u = self.unseen.lk();
            u.remote_costs(&remote);
            u.reading(now, windows, &mut |from, to| {
                let got = self.cost_history.lk().totals(from, Some(to), now, 2.0);
                got["models"].as_object().into_iter().flatten()
                    .filter(|(m, _)| m.starts_with("claude"))
                    .filter_map(|(_, v)| v["cost_usd"].as_f64())
                    .sum()
            })
        };
        for f in said {
            let text = f["text"].as_str().unwrap_or("").to_string();
            let channels = self.notify_enabled();
            self.notifier.unseen(&channels, &text);
            let store = &self.store;
            store.add_event_json(json!({"kind": "unseen_usage", "summary": text, "window": f["window"],
                                        "used": f["used"], "risen": f["risen"], "seen_usd": f["seen_usd"]}));
        }
        self.invalidate();
    }

    /// What the window shows of usage from outside Imperatorium's view: each
    /// current finding, with its line.
    pub(super) fn unseen_now(&self) -> Value {
        let u = self.unseen.lk();
        let mut out: Vec<Value> = u.findings().iter().map(|(name, f)| {
            let mut f = f.clone();
            f["window"] = json!(name);
            f["text"] = json!(crate::unseen::Unseen::words(name, &f));
            f
        }).collect();
        out.sort_by(|a, b| a["window"].as_str().cmp(&b["window"].as_str()));
        json!(out)
    }

    /// Control._global_windows: [(name, since, resets_at)] the global
    /// spend is counted over.
    fn global_windows(&self, limits: &Value, now: f64) -> Vec<(String, f64, Value)> {
        let all = [("five_hour", 5.0 * 3600.0), ("seven_day", 7.0 * 86400.0)];
        let reported = all.iter().any(|(n, _)| truthy(limits.get(*n)));
        if reported || crate::usage::subscription() {
            // Every subscription has the week; the five hours only while a
            // reading has them, or before any has said (a verified Ultra
            // account has none).
            return all
                .iter()
                .filter(|(n, _)| *n == "seven_day" || !reported || truthy(limits.get(*n)))
                .map(|(name, span)| {
                    let w = limits.get(*name).cloned().unwrap_or(json!({}));
                    match w
                        .get("resets_at")
                        .and_then(Value::as_f64)
                        .filter(|r| *r != 0.0)
                    {
                        Some(r) => (name.to_string(), r - span, json!(r)),
                        None if truthy(w.get("waiting")) => (
                            name.to_string(),
                            w["reset_at"].as_f64().unwrap_or(0.0),
                            Value::Null,
                        ),
                        None => (
                            name.to_string(),
                            ((now - span) / 60.0).floor() * 60.0,
                            Value::Null,
                        ),
                    }
                })
                .collect();
        }
        vec![("month".into(), paths::local_month_start(now), Value::Null)]
    }

    /// Control.spend: tokens and estimated cost, global and current.
    pub(super) fn spend(&self, now: f64, budget: f64, limits: &Value) -> Value {
        let mut complete = true;
        let mut windows = Vec::new();
        for (name, since, resets) in self.global_windows(limits, now) {
            let mut got = self
                .cost_history
                .lk()
                .totals(since, None, now, budget);
            complete = complete && got["complete"].as_bool().unwrap_or(true);
            got.as_object_mut().unwrap().shift_remove("complete");
            got["name"] = json!(name);
            got["since"] = json!(since);
            got["resets_at"] = resets;
            windows.push(got);
        }
        let rows: Vec<Row> = self
            .sessions(2.0)
            .iter()
            .filter(|r| matrix_active(r))
            .cloned()
            .collect();
        let local: Vec<String> = rows
            .iter()
            .filter(|r| !truthy(r.get("remote")))
            .filter_map(|r| {
                r.get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect();
        let (per, ok) = self.cost_history.lk().sessions(&local, budget);
        complete = complete && ok;
        let mut tokens: indexmap::IndexMap<String, i64> = indexmap::IndexMap::new();
        let mut models: indexmap::IndexMap<String, (i64, i64, f64)> = indexmap::IndexMap::new();
        let (mut cost, mut each) = (0.0f64, Vec::new());
        for row in &rows {
            let sid = row.get("sessionId").and_then(Value::as_str).unwrap_or("");
            let got = if truthy(row.get("remote")) {
                None
            } else {
                per.get(sid)
            };
            // Usage is kept under the row's key (host/id for a host's
            // session): a bare id could be another host's, or miss.
            let key = row.get("key").and_then(Value::as_str).unwrap_or(sid);
            let usd = match got {
                Some(g) => g["cost_usd"].clone(),
                None => self
                    .usage
                    .session(key)
                    .and_then(|u| u.get("cost_usd").cloned())
                    .unwrap_or(Value::Null),
            };
            let tk = got.map(|g| g["tokens"].clone()).unwrap_or(Value::Null);
            for (k, v) in tk.as_object().into_iter().flatten() {
                *tokens.entry(k.clone()).or_insert(0) += v.as_i64().unwrap_or(0);
            }
            for (name, m) in got
                .and_then(|g| g["models"].as_object())
                .into_iter()
                .flatten()
            {
                let into = models.entry(name.clone()).or_insert((0, 0, 0.0));
                into.0 += m["output"].as_i64().unwrap_or(0);
                into.1 += m["total_tokens"].as_i64().unwrap_or(0);
                into.2 += m["cost_usd"].as_f64().unwrap_or(0.0);
            }
            if let Some(u) = usd.as_f64() {
                cost += u;
            }
            each.push(json!({"key": row.get("key").cloned().unwrap_or(Value::Null), "sessionId": sid,
                             "name": row.get("name").cloned().unwrap_or(Value::Null), "tokens": tk,
                             "total_tokens": got.map(|g| g["total_tokens"].clone()).unwrap_or(json!(0)),
                             "cost_usd": usd}));
        }
        each.sort_by(|a, b| {
            let c = |e: &Value| -(e["cost_usd"].as_f64().filter(|c| *c != 0.0).unwrap_or(0.0));
            c(a).partial_cmp(&c(b)).unwrap_or(std::cmp::Ordering::Equal)
        });
        let total_tokens: i64 = tokens.values().sum();
        let tokens: Map<String, Value> = tokens.into_iter().map(|(k, v)| (k, json!(v))).collect();
        json!({
            "global": {"windows": windows},
            "current": {"sessions": rows.len(), "tokens": tokens, "total_tokens": total_tokens,
                        "cost_usd": cost,
                        "models": models.into_iter().map(|(k, (o, t, c))| (k, json!({"output": o, "total_tokens": t, "cost_usd": c}))).collect::<Map<String, Value>>(),
                        "each": each},
            "estimated": true, "complete": complete, "now": now,
        })
    }

    /// GET /api/usage: Control.usage_summary - the meters and the spend.
    pub(super) fn api_usage(&self) -> Value {
        let now = Self::now();
        let mut out = self.usage.summary(now);
        let limits = out["limits"].clone();
        out["spend"] = self.spend(now, 1.0, &limits);
        out["unseen"] = self.unseen_now();
        // Each provider key's usage beside Claude's windows, so the meters
        // show where there is room left (2026-12-03).
        out["providers"] = self.provider_meters();
        out
    }

    /// Control.errors: tool failures across recent sessions.
    pub(super) fn api_errors(&self, days: f64) -> Value {
        let now = Self::now();
        if let Some((at, d, result)) = self.errors_cache.lk().as_ref() {
            if *d == days && now - at < 300.0 {
                return result.clone();
            }
        }
        let rows: Vec<Map<String, Value>> = self
            .history
            .list()
            .iter()
            .filter(|r| {
                now - r.get("modified").and_then(Value::as_f64).unwrap_or(0.0) <= days * 86400.0
            })
            .take(120)
            .cloned()
            .collect();
        let mut per_project: indexmap::IndexMap<String, (i64, i64, i64)> =
            indexmap::IndexMap::new();
        let mut tallies = Vec::new();
        for r in &rows {
            let sid = r
                .get("session_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let size = r.get("size").cloned().unwrap_or(Value::Null);
            let cached = self
                .tallies
                .lk()
                .get(&sid)
                .filter(|c| c.0 == size)
                .map(|c| c.1.clone());
            let t = match cached {
                Some(t) => t,
                None => {
                    // Not through the conversation cache: up to 120 sessions
                    // read here would push out the ones the window shows.
                    let Ok(merged) = self.merged_uncached(&sid) else {
                        continue;
                    };
                    let t = activity::tally(&activity::timeline(&merged));
                    let mut kept = self.tallies.lk();
                    // Bounded: History lists whichever sessions are recent,
                    // and the map only ever grew.
                    if kept.len() >= 1000 {
                        kept.clear();
                    }
                    kept.insert(sid.clone(), (size, t.clone()));
                    t
                }
            };
            let cwd = r
                .get("cwd")
                .filter(|v| truthy(Some(v)))
                .map(crate::pyish::py_str)
                .unwrap_or_else(|| "?".into());
            let name = crate::registry::project_name(&cwd).unwrap_or_else(|| "?".to_string());
            let p = per_project.entry(name).or_insert((0, 0, 0));
            p.0 += t["calls"].as_i64().unwrap_or(0);
            p.1 += t["errors"].as_i64().unwrap_or(0);
            p.2 += 1;
            tallies.push(t);
        }
        let mut out = activity::merge_tallies(&tallies);
        out.insert("ok".into(), json!(true));
        out.insert("days".into(), json!(days));
        out.insert("sessions".into(), json!(tallies.len()));
        out.insert(
            "by_project".into(),
            Value::Object(
                per_project
                    .into_iter()
                    .map(|(k, (c, e, s))| (k, json!({"calls": c, "errors": e, "sessions": s})))
                    .collect(),
            ),
        );
        out.insert("at".into(), json!(now));
        let result = Value::Object(out);
        *self.errors_cache.lk() = Some((now, days, result.clone()));
        result
    }
}
