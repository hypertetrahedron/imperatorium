//! Is an idle session still waiting on something it started? A port of
//! `imperatorium/procs.py`: the shells beneath each live session's process.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

const SHELLS: &[&str] = &["bash", "sh", "zsh", "dash", "fish", "pwsh", "powershell"];
/// A hook or statusline render runs through a shell too, briefly.
const MIN_AGE: f64 = 5.0;

/// (pid, ppid, exe name lowercased without ".exe", started_at)
pub type Proc = (u32, u32, String, Option<f64>);

fn exe(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
    base.strip_suffix(".exe")
        .map(str::to_string)
        .unwrap_or(base)
}

#[cfg(windows)]
pub fn process_table() -> Vec<Proc> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let mut rows = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return rows;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let len = e
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..len]);
            rows.push((e.th32ProcessID, e.th32ParentProcessID, exe(&name), None));
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    rows
}

#[cfg(windows)]
pub fn started(pid: u32) -> Option<f64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut t: [FILETIME; 4] = std::mem::zeroed();
        let ok = GetProcessTimes(h, &mut t[0], &mut t[1], &mut t[2], &mut t[3]);
        CloseHandle(h);
        if ok == 0 {
            return None;
        }
        let ft = ((t[0].dwHighDateTime as u64) << 32) | t[0].dwLowDateTime as u64;
        Some(ft as f64 / 1e7 - 11_644_473_600.0)
    }
}

#[cfg(not(windows))]
pub fn process_table() -> Vec<Proc> {
    let Ok(out) = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,etimes=,comm="])
        .output()
    else {
        return vec![];
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let mut rows = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 4 {
            continue;
        }
        let (Ok(pid), Ok(ppid)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>()) else {
            continue;
        };
        let age = parts[2].parse::<f64>().ok();
        rows.push((pid, ppid, exe(&parts[3..].join(" ")), age.map(|a| now - a)));
    }
    rows
}

#[cfg(not(windows))]
pub fn started(_pid: u32) -> Option<f64> {
    None
}

/// Every process beneath `root`, depth first, with what can be learned of each
/// cheaply: its name, when it started, and (Windows) its executable, CPU time
/// and memory.
pub fn details(root: u32) -> Vec<Value> {
    let table = process_table();
    let mut children: HashMap<u32, Vec<&Proc>> = HashMap::new();
    for p in &table {
        children.entry(p.1).or_default().push(p);
    }
    let mut out = Vec::new();
    let mut seen: HashSet<u32> = HashSet::from([root]);
    let mut stack: Vec<(&Proc, usize)> = children
        .get(&root)
        .map(|k| k.iter().rev().map(|p| (*p, 1)).collect())
        .unwrap_or_default();
    while let Some((p, depth)) = stack.pop() {
        if !seen.insert(p.0) {
            continue;
        }
        let (exe, cpu, mem) = usage(p.0);
        out.push(serde_json::json!({"pid": p.0, "ppid": p.1, "name": p.2, "depth": depth,
            "started": p.3.or_else(|| started(p.0)), "exe": exe, "cpu_s": cpu, "mem_mb": mem}));
        if let Some(kids) = children.get(&p.0) {
            for k in kids.iter().rev() {
                stack.push((k, depth + 1));
            }
        }
    }
    out
}

#[cfg(windows)]
fn usage(pid: u32) -> (Option<String>, Option<f64>, Option<f64>) {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return (None, None, None);
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let exe = (QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0)
            .then(|| String::from_utf16_lossy(&buf[..len as usize]));
        let mut t: [FILETIME; 4] = std::mem::zeroed();
        let ft = |f: &FILETIME| (((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64) as f64 / 1e7;
        let cpu = (GetProcessTimes(h, &mut t[0], &mut t[1], &mut t[2], &mut t[3]) != 0)
            .then(|| ft(&t[2]) + ft(&t[3]));
        let mut m: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        m.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let mem = (K32GetProcessMemoryInfo(h, &mut m, m.cb) != 0)
            .then(|| m.WorkingSetSize as f64 / (1024.0 * 1024.0));
        CloseHandle(h);
        (exe, cpu, mem)
    }
}

#[cfg(not(windows))]
fn usage(_pid: u32) -> (Option<String>, Option<f64>, Option<f64>) {
    (None, None, None)
}

/// End one process. The caller has checked it is beneath the session.
pub fn kill(pid: u32) -> Result<(), String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return Err("it could not be opened (gone, or not ours)".into());
        }
        let ok = TerminateProcess(h, 1);
        CloseHandle(h);
        if ok == 0 {
            return Err("it would not end".into());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        if unsafe { libc::kill(pid as i32, libc::SIGTERM) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }
}

/// Every process beneath `root` in `table`, parents before their children
/// (depth first). Pure.
pub fn descendants(root: u32, table: &[Proc]) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in table {
        children.entry(p.1).or_default().push(p.0);
    }
    let mut out = Vec::new();
    let mut seen: HashSet<u32> = HashSet::from([root]);
    let mut stack: Vec<u32> = children.get(&root).map(|k| k.iter().rev().copied().collect()).unwrap_or_default();
    while let Some(p) = stack.pop() {
        if !seen.insert(p) {
            continue;
        }
        out.push(p);
        if let Some(kids) = children.get(&p) {
            stack.extend(kids.iter().rev().copied());
        }
    }
    out
}

/// Whether `pid` runs as administrator (an elevated token); None when its
/// token cannot be read. A session started from an administrator terminal
/// is one: a dispatcher that is not cannot type into its console, and
/// `taskkill` is refused on it (2026-11-24, imperatorium-c9).
#[cfg(windows)]
pub fn elevated(pid: u32) -> Option<bool> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows_sys::Win32::System::Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut token: HANDLE = std::ptr::null_mut();
        let opened = OpenProcessToken(h, TOKEN_QUERY, &mut token) != 0;
        CloseHandle(h);
        if !opened {
            return None;
        }
        let mut e: TOKEN_ELEVATION = std::mem::zeroed();
        let mut len = 0u32;
        let size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(token, TokenElevation, &mut e as *mut _ as *mut _, size, &mut len) != 0;
        CloseHandle(token);
        ok.then_some(e.TokenIsElevated != 0)
    }
}

#[cfg(not(windows))]
pub fn elevated(_pid: u32) -> Option<bool> {
    None
}

/// Whether `pid` runs as administrator while this process does not: then
/// Windows lets us end it but not type into it.
pub fn above_us(pid: u32) -> bool {
    elevated(pid) == Some(true) && elevated(std::process::id()) != Some(true)
}

/// {pid: shells beneath it that have outlived MIN_AGE}; a shell inside a
/// shell is one task, so only the topmost on each branch counts.
pub fn waiting_shells(pids: &[u32], table: &[Proc], now: f64) -> HashMap<u32, u64> {
    let mut children: HashMap<u32, Vec<&Proc>> = HashMap::new();
    for p in table {
        children.entry(p.1).or_default().push(p);
    }
    let mut out = HashMap::new();
    for &root in pids {
        let mut count = 0u64;
        let mut stack: Vec<&Proc> = children.get(&root).cloned().unwrap_or_default();
        let mut seen: HashSet<u32> = HashSet::from([root]);
        while let Some(p) = stack.pop() {
            if !seen.insert(p.0) {
                continue;
            }
            if SHELLS.contains(&p.2.as_str()) {
                let at = p.3.or_else(|| started(p.0));
                if at.is_none_or(|a| now - a >= MIN_AGE) {
                    count += 1;
                }
                continue;
            }
            if let Some(kids) = children.get(&p.0) {
                stack.extend(kids.iter().copied());
            }
        }
        if count > 0 {
            out.insert(root, count);
        }
    }
    out
}

/// procs.annotate: `shell_processes` on every live local row,
/// `background_tasks` on idle ones still waiting on a shell, and
/// `elevated` on one that runs as administrator.
pub fn annotate(rows: &mut [Map<String, Value>]) {
    for r in rows.iter_mut() {
        let local = !crate::pyish::truthy(r.get("remote"));
        if let Some(pid) = r.get("pid").and_then(Value::as_u64).filter(|_| local) {
            if elevated(pid as u32) == Some(true) {
                r.insert("elevated".into(), Value::Bool(true));
            }
        }
    }
    let live: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            crate::pyish::truthy(r.get("status"))
                && r.get("pid").is_some_and(|p| p.is_u64() || p.is_i64())
        })
        .map(|(i, _)| i)
        .collect();
    if live.is_empty() {
        return;
    }
    let pids: Vec<u32> = live
        .iter()
        .filter_map(|&i| rows[i]["pid"].as_u64().map(|p| p as u32))
        .collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let counts = waiting_shells(&pids, &process_table(), now);
    for &i in &live {
        let Some(pid) = rows[i]["pid"].as_u64() else {
            continue;
        };
        let n = counts.get(&(pid as u32)).copied().unwrap_or(0);
        rows[i].insert("shell_processes".into(), Value::from(n));
        if n > 0 && rows[i].get("status").and_then(Value::as_str) == Some("idle") {
            rows[i].insert("background_tasks".into(), Value::from(n));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_topmost_shell_on_each_branch() {
        let t: Vec<Proc> = vec![
            (10, 1, "claude".into(), Some(0.0)),
            (11, 10, "bash".into(), Some(0.0)),
            (12, 11, "bash".into(), Some(0.0)), // a shell inside a shell
            (13, 10, "node".into(), Some(0.0)),
            (14, 13, "pwsh".into(), Some(0.0)),
            (15, 10, "bash".into(), Some(99.0)), // too young
        ];
        assert_eq!(waiting_shells(&[10], &t, 100.0).get(&10), Some(&2));
        assert!(waiting_shells(&[99], &t, 100.0).is_empty());
    }

    #[test]
    fn descendants_come_parents_first() {
        // imperatorium-c9's tree: claude > cmd > (conhost, pwsh > livekd).
        let t: Vec<Proc> = vec![
            (87244, 81924, "claude".into(), None),
            (88576, 87244, "cmd".into(), None),
            (81528, 88576, "conhost".into(), None),
            (83308, 88576, "pwsh".into(), None),
            (61700, 83308, "livekd64".into(), None),
            (5, 1, "other".into(), None),
        ];
        let d = descendants(87244, &t);
        assert_eq!(d.len(), 4);
        let at = |p: u32| d.iter().position(|x| *x == p).unwrap();
        assert!(at(88576) < at(81528) && at(88576) < at(83308) && at(83308) < at(61700));
        assert!(descendants(5, &t).is_empty());
        // A pid loop (a reused pid) does not spin.
        let looped: Vec<Proc> = vec![(1, 2, "a".into(), None), (2, 1, "b".into(), None)];
        assert_eq!(descendants(1, &looped), vec![2]);
    }

    #[cfg(windows)]
    #[test]
    fn this_process_has_a_readable_elevation() {
        assert!(elevated(std::process::id()).is_some());
        assert_eq!(elevated(u32::MAX - 3), None);
    }

    #[test]
    fn exe_names() {
        assert_eq!(exe(r"C:\Program Files\Git\bin\BASH.EXE"), "bash");
        assert_eq!(exe("pwsh"), "pwsh");
    }
}

/// test_core.py's BackgroundTasks.
#[cfg(test)]
mod core_tests {
    use super::*;

    const NOW: f64 = 1000.0;
    const OLD: f64 = 900.0;

    /// 100 is a claude session; 200 another with an MCP server and nothing else.
    fn table(extra: &[Proc]) -> Vec<Proc> {
        let mut t: Vec<Proc> = vec![
            (100, 1, "claude".into(), Some(OLD)),
            (200, 1, "claude".into(), Some(OLD)),
            (201, 200, "node".into(), Some(OLD)),
        ];
        t.extend(extra.iter().cloned());
        t
    }

    fn count(t: &[Proc]) -> HashMap<u32, u64> {
        waiting_shells(&[100, 200], t, NOW)
    }

    fn p(pid: u32, ppid: u32, name: &str) -> Proc {
        (pid, ppid, name.into(), Some(OLD))
    }

    #[test]
    fn the_python_table() {
        assert!(count(&table(&[])).is_empty());
        // a running shell counts
        assert_eq!(count(&table(&[p(110, 100, "bash")])), HashMap::from([(100, 1)]));
        // git bash re-exec is one task: bash -> usr/bin/bash -> conhost
        let t = table(&[p(110, 100, "bash"), p(111, 110, "bash"), p(112, 111, "conhost")]);
        assert_eq!(count(&t), HashMap::from([(100, 1)]));
        // powershell behind cmd counts
        assert_eq!(count(&table(&[p(120, 100, "cmd"), p(121, 120, "pwsh")])), HashMap::from([(100, 1)]));
        // a brand-new shell is a hook, not a task
        assert!(count(&table(&[(110, 100, "bash".into(), Some(999.0))])).is_empty());
        // two tasks
        assert_eq!(
            count(&table(&[p(110, 100, "bash"), p(130, 100, "pwsh")])),
            HashMap::from([(100, 2)])
        );
    }

    #[test]
    fn annotate_counts_zero_and_skips_ended_rows() {
        // A pid nothing runs under: counted as zero, and no background_tasks.
        let mut rows: Vec<Map<String, Value>> = vec![
            serde_json::from_value(serde_json::json!({"pid": 4_000_000u32, "status": "busy"})).unwrap(),
            serde_json::from_value(serde_json::json!({"pid": 4_000_001u32})).unwrap(),
            serde_json::from_value(serde_json::json!({"status": "idle"})).unwrap(),
        ];
        annotate(&mut rows);
        let n = |r: &Map<String, Value>| r.get("shell_processes").cloned();
        assert_eq!(
            [n(&rows[0]), n(&rows[1]), n(&rows[2])],
            [Some(Value::from(0u64)), None, None]
        );
        assert!(!rows[0].contains_key("background_tasks"));
    }

    /// A shell this process started and left running, as a session's
    /// background command would be.
    #[cfg(windows)]
    fn sleeper() -> std::process::Child {
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", "Start-Sleep -Seconds 60"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("start powershell")
    }

    #[cfg(windows)]
    #[test]
    fn the_live_table_reads() {
        let mut child = sleeper();
        let me = std::process::id();
        let rows: HashMap<u32, u32> = process_table().into_iter().map(|(pid, ppid, _, _)| (pid, ppid)).collect();
        let kid = rows.get(&child.id()).copied();
        let _ = child.kill();
        let _ = child.wait();
        // This process is in the table, and its child is under it.
        assert!(rows.contains_key(&me));
        assert_eq!(kid, Some(me));
    }

    #[cfg(windows)]
    #[test]
    fn annotate_marks_idle_rows_that_wait_on_a_shell() {
        let mut child = sleeper();
        std::thread::sleep(std::time::Duration::from_millis((MIN_AGE * 1000.0) as u64 + 1500));
        let me = std::process::id();
        let mut rows: Vec<Map<String, Value>> = vec![
            serde_json::from_value(serde_json::json!({"pid": me, "status": "idle"})).unwrap(),
            serde_json::from_value(serde_json::json!({"pid": me, "status": "busy"})).unwrap(),
        ];
        annotate(&mut rows);
        let _ = child.kill();
        let _ = child.wait();
        // Only the idle row is told it waits; every live row shows its count.
        // (At least our one sleeper: another test's shell may be ours too.)
        let waits = rows[0].get("background_tasks").and_then(Value::as_u64).unwrap_or(0);
        assert!(waits >= 1, "{rows:?}");
        assert!(!rows[1].contains_key("background_tasks"));
        assert_eq!(rows[0].get("shell_processes"), Some(&Value::from(waits)));
        assert_eq!(rows[1].get("shell_processes"), Some(&Value::from(waits)));
    }
}
