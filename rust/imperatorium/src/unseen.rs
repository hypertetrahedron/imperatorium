//! Usage from outside Imperatorium's view (2026-12-10).
//!
//! The plan's windows are the login's, wherever it is used: a benchmark in
//! Docker on a host, a script with the login's token, another machine,
//! claude.ai. Imperatorium prices only what it sees (this machine's
//! transcripts, its hosts' sessions and Helpers), so when a window rises much
//! faster than that spending explains, something else is using the login.
//!
//! Every few minutes the account's windows are read from Anthropic (the same
//! `GET /api/oauth/usage` as `account_spend`, which answers whether or not a
//! session is running here) and set beside the dollars seen since the reading
//! before. A window's percent per dollar is learned from quiet stretches
//! (a low quantile of what was seen, so a stretch that had something unseen
//! in it does not teach a rate that hides the next); until there are enough,
//! a generous rate stands in, so only a rise no plan's sessions could explain
//! is named.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

use serde_json::{json, Map, Value};

/// The windows watched, each with the most percent one dollar could plausibly
/// move it before anything is learned (a Pro plan's, the smallest), and the
/// fewest unexplained points that are worth a word.
const WATCHED: &[(&str, f64, f64)] = &[("seven_day", 2.5, 2.0), ("five_hour", 10.0, 8.0)];
/// A rise is judged over the readings of the last SPAN, at least MIN_SPAN long.
pub const SPAN: f64 = 60.0 * 60.0;
pub const MIN_SPAN: f64 = 20.0 * 60.0;
/// A stretch teaches a rate only with this much seen and this much risen.
const LEARN_USD: f64 = 2.0;
const LEARN_PCT: f64 = 0.5;
/// One lesson per window this often, and this many kept.
const LEARN_EVERY: f64 = 30.0 * 60.0;
const LESSONS: usize = 200;
/// The rate used: this quantile of the lessons, once there are MIN_LESSONS.
const QUANTILE: f64 = 0.2;
const MIN_LESSONS: usize = 6;
/// Said again while it lasts, at most this often.
const REPEAT: f64 = 3.0 * 3600.0;

/// One reading of the account's windows: name -> (percent used, resets_at).
pub type Windows = HashMap<String, (f64, Option<f64>)>;

struct Tick {
    at: f64,
    windows: Windows,
    /// Dollars seen on hosts (sessions and Helpers) up to this tick.
    remote: f64,
}

pub struct Unseen {
    ticks: VecDeque<Tick>,
    /// Each host session's and Helper's last cost, and the running sum of
    /// what they added.
    remote_last: HashMap<String, f64>,
    remote_sum: f64,
    primed: bool,
    lessons: HashMap<String, Vec<f64>>,
    learned_at: HashMap<String, f64>,
    findings: HashMap<String, Value>,
    said_at: HashMap<String, f64>,
    path: Option<PathBuf>,
}

/// The windows in an answer from `/api/oauth/usage`: `utilization_precise`
/// where it is given (a tenth of a percent), else `utilization`.
pub fn windows_of(body: &Value) -> Windows {
    let mut out = Windows::new();
    for (name, _, _) in WATCHED {
        let Some(w) = body.get(*name).filter(|w| w.is_object()) else { continue };
        let used = w.get("utilization_precise").and_then(Value::as_f64)
            .or_else(|| w.get("utilization").and_then(Value::as_f64));
        let Some(used) = used.filter(|u| u.is_finite() && *u >= 0.0) else { continue };
        let resets = match w.get("resets_at") {
            Some(Value::String(s)) => crate::sessions::iso_seconds(s),
            Some(v) => v.as_f64(),
            None => None,
        };
        out.insert((*name).to_string(), (used, resets));
    }
    out
}

/// A span in seconds, scaled in a test rig (IMPERATORIUM_TEST_TIME_SCALE).
fn s(x: f64) -> f64 {
    crate::timing::secs(x)
}

fn same_window(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => (x - y).abs() <= 120.0,
        (None, None) => true,
        _ => false,
    }
}

fn quantile(v: &[f64], q: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    s[((s.len() - 1) as f64 * q).round() as usize]
}

fn label(window: &str) -> &str {
    match window {
        "five_hour" => "5-hour",
        "seven_day" => "weekly",
        other => other,
    }
}

impl Unseen {
    pub fn new(path: Option<PathBuf>) -> Self {
        let mut u = Unseen {
            ticks: VecDeque::new(),
            remote_last: HashMap::new(),
            remote_sum: 0.0,
            primed: false,
            lessons: HashMap::new(),
            learned_at: HashMap::new(),
            findings: HashMap::new(),
            said_at: HashMap::new(),
            path,
        };
        u.load();
        u
    }

    fn load(&mut self) {
        let Some(got) = self.path.as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return };
        for (name, v) in got.get("lessons").and_then(Value::as_object).into_iter().flatten() {
            let l: Vec<f64> = v.as_array().into_iter().flatten().filter_map(Value::as_f64)
                .filter(|r| r.is_finite() && *r > 0.0).collect();
            self.lessons.insert(name.clone(), l);
        }
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let lessons: Map<String, Value> = self.lessons.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        let _ = crate::paths::write_atomic(path, json!({"lessons": lessons}).to_string().as_bytes());
    }

    /// The cost so far of each host session and Claude Helper on a host (a
    /// key and its running total). What each added since the last call is
    /// counted; the first call only sets where each one stands.
    pub fn remote_costs(&mut self, costs: &[(String, f64)]) {
        for (key, cost) in costs {
            let before = self.remote_last.insert(key.clone(), *cost);
            let added = match before {
                Some(b) if *cost >= b => cost - b,
                // A new process starts its own count again.
                Some(_) => *cost,
                None if self.primed => *cost,
                None => 0.0,
            };
            self.remote_sum += added.max(0.0);
        }
        self.primed = true;
    }

    /// The rate a window moves per dollar seen: learned, or the stand-in.
    fn rate(&self, window: &str, most: f64) -> f64 {
        match self.lessons.get(window) {
            Some(l) if l.len() >= MIN_LESSONS => quantile(l, QUANTILE).min(most),
            _ => most,
        }
    }

    /// One reading at `at`. `seen_local(from, to)` prices what this
    /// machine's transcripts used between the two. The findings to announce.
    pub fn reading(&mut self, at: f64, windows: Windows, seen_local: &mut dyn FnMut(f64, f64) -> f64) -> Vec<Value> {
        self.ticks.push_back(Tick {at, windows, remote: self.remote_sum});
        while self.ticks.front().is_some_and(|t| at - t.at > s(SPAN + 600.0)) {
            self.ticks.pop_front();
        }
        let mut say = Vec::new();
        let mut learned = false;
        let now = self.ticks.back().unwrap();
        let mut findings = HashMap::new();
        for (name, most, least) in WATCHED {
            let Some(&(used, resets)) = now.windows.get(*name) else { continue };
            // The oldest reading within the span, of this same window.
            let Some(from) = self.ticks.iter().find(|t| {
                at - t.at <= s(SPAN) && t.windows.get(*name).is_some_and(|w| same_window(w.1, resets))
            }) else { continue };
            if at - from.at < s(MIN_SPAN) {
                continue;
            }
            let risen = used - from.windows[*name].0;
            if risen <= 0.0 {
                continue;
            }
            let seen_usd = seen_local(from.at, at).max(0.0) + (now.remote - from.remote).max(0.0);
            let rate = self.rate(name, *most);
            let explained = rate * seen_usd;
            let unexplained = risen - explained;
            let hours = (at - from.at) / 3600.0;
            if unexplained >= *least && risen >= 2.0 * explained {
                findings.insert((*name).to_string(), json!({
                    "since": from.at, "minutes": (at - from.at) / 60.0, "risen": risen, "seen_usd": seen_usd, "explained": explained,
                    "per_hour": unexplained / hours, "learned": self.lessons.get(*name).is_some_and(|l| l.len() >= MIN_LESSONS),
                }));
            } else if seen_usd >= LEARN_USD && risen >= LEARN_PCT
                && self.learned_at.get(*name).is_none_or(|t| at - t >= s(LEARN_EVERY)) {
                let l = self.lessons.entry((*name).to_string()).or_default();
                l.push(risen / seen_usd);
                if l.len() > LESSONS {
                    let cut = l.len() - LESSONS;
                    l.drain(..cut);
                }
                self.learned_at.insert((*name).to_string(), at);
                learned = true;
            }
        }
        for (name, f) in &findings {
            if self.said_at.get(name).is_none_or(|t| at - t >= s(REPEAT)) {
                self.said_at.insert(name.clone(), at);
                let mut f = f.clone();
                f["window"] = json!(name);
                f["used"] = json!(now.windows[name].0);
                f["text"] = json!(Self::words(name, &f));
                say.push(f);
            }
        }
        self.findings = findings;
        if learned {
            self.save();
        }
        say
    }

    /// The line the window, the phone and the voice give a finding.
    pub fn words(window: &str, f: &Value) -> String {
        format!(
            "{} limit up {:.1}% in {} min; the sessions Imperatorium sees explain about {:.1}% - something else is using this login (a container, another machine, a script, claude.ai)",
            label(window),
            f["risen"].as_f64().unwrap_or(0.0),
            f["minutes"].as_f64().unwrap_or(0.0).round(),
            f["explained"].as_f64().unwrap_or(0.0),
        )
    }

    /// The current finding for each window that has one.
    pub fn findings(&self) -> &HashMap<String, Value> {
        &self.findings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(week: f64) -> Windows {
        let mut m = Windows::new();
        m.insert("seven_day".into(), (week, Some(2_000_000.0)));
        m
    }

    /// Readings every five minutes; `local` dollars seen per reading.
    fn run(u: &mut Unseen, start: f64, weeks: &[f64], local: f64) -> Vec<Value> {
        let mut said = Vec::new();
        for (i, p) in weeks.iter().enumerate() {
            let at = start + i as f64 * 300.0;
            said.extend(u.reading(at, w(*p), &mut |a, b| (b - a) / 300.0 * local));
        }
        said
    }

    #[test]
    fn the_usage_answer_gives_each_window_to_a_tenth() {
        let body = json!({"five_hour": null, "seven_day": {"utilization": 79.0, "utilization_precise": 78.4,
                           "resets_at": "2026-12-16T19:00:00.207174+00:00"}, "seven_day_opus": null});
        let got = windows_of(&body);
        assert_eq!(got.len(), 1);
        let (used, resets) = got["seven_day"];
        assert_eq!(used, 78.4);
        assert!((resets.unwrap() - 1_797_447_600.207).abs() < 0.01, "{resets:?}");
        let plain = windows_of(&json!({"five_hour": {"utilization": 12, "resets_at": null}}));
        assert_eq!(plain["five_hour"], (12.0, None));
        assert!(windows_of(&json!("nonsense")).is_empty());
    }

    #[test]
    fn a_rise_nothing_seen_explains_is_named_once() {
        // Nothing seen here; the week climbs 1% every five minutes.
        let mut u = Unseen::new(None);
        let weeks: Vec<f64> = (0..10).map(|i| 50.0 + i as f64).collect();
        let said = run(&mut u, 1000.0, &weeks, 0.0);
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!(said[0]["window"], "seven_day");
        assert!(said[0]["text"].as_str().unwrap().contains("something else is using this login"), "{}", said[0]["text"]);
        assert!(u.findings().contains_key("seven_day"));
        // Still going: not said again within the repeat time, still shown.
        let more: Vec<f64> = (10..20).map(|i| 50.0 + i as f64).collect();
        assert!(run(&mut u, 1000.0 + 3000.0, &more, 0.0).is_empty());
        assert!(u.findings().contains_key("seven_day"));
        // It stops: the finding goes.
        run(&mut u, 1000.0 + 6000.0, &[69.0; 16], 0.0);
        assert!(u.findings().is_empty());
    }

    #[test]
    fn a_flat_week_names_nothing() {
        let mut u = Unseen::new(None);
        assert!(run(&mut u, 1000.0, &[50.0; 20], 0.0).is_empty());
        assert!(u.findings().is_empty());
    }

    #[test]
    fn what_the_sessions_spend_explains_its_rise() {
        // $2 seen every five minutes, the week 0.4% each time: well within
        // what the stand-in rate allows, and it teaches a rate.
        let mut u = Unseen::new(None);
        let weeks: Vec<f64> = (0..40).map(|i| 10.0 + 0.4 * i as f64).collect();
        assert!(run(&mut u, 0.0, &weeks, 2.0).is_empty());
        assert!(u.findings().is_empty());
        assert!(u.lessons["seven_day"].len() >= 2, "{:?}", u.lessons);
    }

    #[test]
    fn a_learned_rate_catches_what_hides_behind_running_sessions() {
        let mut u = Unseen::new(None);
        // A rate of 0.1% per dollar, learned over quiet stretches.
        u.lessons.insert("seven_day".into(), vec![0.1; 10]);
        // $2 seen every five minutes would move it 0.2%; it moves 1.5%.
        let weeks: Vec<f64> = (0..8).map(|i| 30.0 + 1.5 * i as f64).collect();
        let said = run(&mut u, 0.0, &weeks, 2.0);
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!(said[0]["learned"], true);
        // With only the stand-in rate (2.5%/$) the same rise is explained.
        let mut fresh = Unseen::new(None);
        assert!(run(&mut fresh, 0.0, &weeks, 2.0).is_empty());
    }

    #[test]
    fn the_benchmark_of_2026_12_09_would_have_been_named_before_anything_was_learned() {
        // The week climbed about 46%/h while one session here spent about
        // $5 an hour: 3.8% every five minutes against 42 cents.
        let mut u = Unseen::new(None);
        let weeks: Vec<f64> = (0..6).map(|i| 30.0 + 3.8 * i as f64).collect();
        let said = run(&mut u, 0.0, &weeks, 0.42);
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!(said[0]["learned"], false);
        assert!(said[0]["per_hour"].as_f64().unwrap() > 30.0, "{}", said[0]);
    }

    #[test]
    fn host_spending_counts_and_a_reset_starts_over() {
        let mut u = Unseen::new(None);
        u.lessons.insert("seven_day".into(), vec![0.1; 10]);
        // The first look only sets where each one stands.
        u.remote_costs(&[("devbox/s1".into(), 40.0)]);
        let mut said = Vec::new();
        for i in 0..8 {
            u.remote_costs(&[("devbox/s1".into(), 40.0 + 10.0 * i as f64), ("h-1".into(), 5.0 * i as f64)]);
            said.extend(u.reading(i as f64 * 300.0, w(30.0 + 1.5 * i as f64), &mut |_, _| 0.0));
        }
        // $15 every five minutes on hosts explains 1.5%.
        assert!(said.is_empty(), "{said:?}");
        assert!(u.remote_sum > 100.0);

        // A window that reset in the span is not compared across the reset.
        let mut u = Unseen::new(None);
        for i in 0..8 {
            let mut m = Windows::new();
            let resets = if i < 4 { 1000.0 } else { 900_000.0 };
            m.insert("seven_day".into(), (if i < 4 { 90.0 } else { 10.0 * (i - 3) as f64 }, Some(resets)));
            assert!(u.reading(i as f64 * 300.0, m, &mut |_, _| 0.0).is_empty());
        }
        // The new window is 15 minutes old at the last reading: too short to judge.
        assert!(u.findings().is_empty(), "{:?}", u.findings());
    }

    #[test]
    fn lessons_are_kept_across_a_restart() {
        let dir = std::env::temp_dir().join(format!("imp-unseen-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("unseen.json");
        let mut u = Unseen::new(Some(path.clone()));
        let weeks: Vec<f64> = (0..40).map(|i| 10.0 + 0.4 * i as f64).collect();
        run(&mut u, 0.0, &weeks, 2.0);
        let again = Unseen::new(Some(path));
        assert_eq!(again.lessons.get("seven_day"), u.lessons.get("seven_day"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
