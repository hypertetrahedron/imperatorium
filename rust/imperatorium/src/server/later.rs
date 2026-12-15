//! Scheduled (2026-12-14): the jobs a session's commands left to the
//! machine's own scheduler (scheduled.rs `os_jobs`, kept in the store), as
//! the session's scheduled items beside its wakeups and cron jobs. Windows
//! tasks on this machine are checked with Windows at most once a minute, in
//! the background: their next run, and whether they are still there.

use super::*;

/// How often Windows is asked about the tasks kept.
const CHECK_EVERY_S: f64 = 60.0;

impl Shared {
    /// Session `key`'s jobs left to the machine, as scheduled items.
    pub(super) fn os_scheduled_for(&self, key: &str, now: f64) -> Vec<Value> {
        let all = self.store.os_jobs();
        let Some(jobs) = all.get(key).and_then(Value::as_array) else {
            return vec![];
        };
        self.check_os_jobs(&all, now);
        crate::scheduled::os_items(jobs, now)
    }

    /// Ask Windows about the tasks kept on this machine, on a thread of its
    /// own, unless it was asked within CHECK_EVERY_S (a new job asks again).
    fn check_os_jobs(&self, all: &Map<String, Value>, now: f64) {
        {
            let mut last = self.os_jobs_checked.lk();
            if last.is_some_and(|t| now - t < CHECK_EVERY_S) {
                return;
            }
            *last = Some(now);
        }
        let todo: Vec<(String, String, String)> = all
            .iter()
            .flat_map(|(k, v)| v.as_array().into_iter().flatten().map(move |j| (k, j)))
            .filter(|(_, j)| j["host"].is_null() && matches!(j["scheduler"].as_str(), Some("schtasks" | "Register-ScheduledTask")))
            .filter_map(|(k, j)| Some((k.clone(), j["id"].as_str()?.to_string(), j["name"].as_str()?.to_string())))
            .collect();
        if todo.is_empty() || !cfg!(windows) {
            return;
        }
        let Some(me) = self.me.get().and_then(std::sync::Weak::upgrade) else {
            return;
        };
        let _ = std::thread::Builder::new().name("os-jobs".into()).spawn(move || {
            #[cfg(windows)]
            for (key, id, name) in todo {
                match crate::scheduled::windows_task(&name) {
                    Ok(Some((next, state))) => me.store.set_os_job(&key, &id, next, &state, false, Self::now()),
                    Ok(None) => me.store.set_os_job(&key, &id, None, "", true, Self::now()),
                    Err(e) => eprintln!("scheduled task {name:?}: {e}"),
                }
            }
            #[cfg(not(windows))]
            let _ = (todo, me);
        });
    }
}
