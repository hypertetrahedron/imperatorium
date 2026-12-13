//! `start | stop | restart | run | service`: the service manager, per component.

use super::*;

const COMPONENTS: [(&str, &str); 3] = [("dispatcher", "Dispatcher"), ("streamdeck", "StreamDeck"), ("hotkey", "Hotkey")];

/// The components a command names, in start order.
fn pick_components(a: &Args) -> Result<Vec<(&'static str, &'static str)>, String> {
    match a.pos.first().map(String::as_str) {
        None | Some("all") => Ok(COMPONENTS.to_vec()),
        Some(c) => COMPONENTS
            .iter()
            .find(|(k, _)| *k == c)
            .map(|x| vec![*x])
            .ok_or_else(|| format!("argument component: invalid choice: {} (choose from 'all', 'dispatcher', 'streamdeck', 'hotkey')", pystr_repr(c))),
    }
}

fn service_for(a: &Args, home: Option<&str>) -> Service {
    let prefix = a.opt("task-prefix").unwrap_or("Imperatorium").to_string();
    // --port and --state only for a second, separate copy (a test's): without
    // them the dispatcher unit runs `serve --live`.
    let mut serve_args = Vec::new();
    for key in ["port", "state"] {
        if let Some(v) = a.opt(key) {
            serve_args.extend([format!("--{key}"), v.to_string()]);
        }
    }
    Service::new(prefix, std::env::current_exe().unwrap_or_default(), crate::paths::config_home(home), serve_args)
}

/// `--task-prefix P` as the install commands take it.
pub(super) fn prefix_args(a: &Args) -> Vec<String> {
    a.opt("task-prefix").map(|p| vec!["--task-prefix".to_string(), p.to_string()]).unwrap_or_default()
}

fn svc_stop(svc: &Service, names: &[(&str, &str)], only: Option<&str>) {
    for (c, unit) in names.iter().rev() {
        if svc.control(unit, Op::Stop, only) == Outcome::Done {
            println!("stopped {c}");
        }
    }
}

fn svc_start(svc: &Service, names: &[(&str, &str)], only: Option<&str>) {
    for (i, (c, unit)) in names.iter().enumerate() {
        match svc.control(unit, Op::Start, only) {
            Outcome::Skipped => continue,
            Outcome::Missing => {
                let what = if cfg!(windows) { "no task registered" } else { "not installed" };
                println!("{c}: {what} - run `{PROG} service install`");
                continue;
            }
            Outcome::Done => {}
        }
        if cfg!(windows) && *c == "dispatcher" && i + 1 < names.len() {
            std::thread::sleep(Duration::from_secs(2)); // let it bind the port before the others look for it
        }
        println!("started {c}");
    }
}

pub(super) fn cmd_start(a: &Args, home: Option<&str>) -> Res<i32> {
    let names = pick_components(a).map_err(|e| Fail(format!("\u{1}{e}")))?;
    svc_start(&service_for(a, home), &names, a.opt("task-prefix"));
    Ok(0)
}

pub(super) fn cmd_stop(a: &Args, home: Option<&str>) -> Res<i32> {
    let names = pick_components(a).map_err(|e| Fail(format!("\u{1}{e}")))?;
    svc_stop(&service_for(a, home), &names, a.opt("task-prefix"));
    Ok(0)
}

pub(super) fn cmd_restart(a: &Args, base: &str, home: Option<&str>) -> Res<i32> {
    let names = pick_components(a).map_err(|e| Fail(format!("\u{1}{e}")))?;
    let (svc, only) = (service_for(a, home), a.opt("task-prefix"));
    svc_stop(&svc, &names, only);
    std::thread::sleep(Duration::from_secs(1));
    svc_start(&svc, &names, only);
    if names.iter().any(|(c, _)| *c == "dispatcher") {
        for _ in 0..10 {
            std::thread::sleep(Duration::from_secs(1));
            if let Ok(h) = api(base, "/api/health", None, 2) {
                println!("dispatcher back, pid {}", py_str(get(&h, "pid").unwrap_or(&Value::Null)));
                return Ok(0);
            }
        }
        println!("dispatcher has not answered yet - check `{PROG} status`");
        return Ok(1);
    }
    Ok(0)
}

/// Restart the dispatcher's unit (what `remote add` offers after a config change).
pub fn restart_dispatcher(home: Option<&str>) -> i32 {
    let a = Args { pos: vec!["dispatcher".into()], ..Default::default() };
    match cmd_restart(&a, &base(), home) {
        Ok(code) => code,
        Err(Fail(m)) => {
            eprintln!("{PROG}: {}", m.trim_start_matches('\u{1}'));
            1
        }
    }
}

/// Run the dispatcher in this terminal, for debugging.
pub(super) fn cmd_run(a: &Args, home: Option<&str>) -> Res<i32> {
    let host = a.opt("host").unwrap_or("127.0.0.1").to_string();
    let port: u16 = match a.opt("port") {
        None => 8792,
        Some(p) => p.parse().map_err(|_| Fail(format!("\u{1}argument --port: invalid int value: {}", pystr_repr(p))))?,
    };
    if !a.all("root").is_empty() {
        eprintln!("{PROG}: --root is ignored; the folders of projects come from `roots` in config.json");
    }
    println!(
        "dispatcher in the foreground on {host}:{port} - ctrl+c stops it. Stop the service first (`{PROG} stop dispatcher`) or the port is taken."
    );
    let state = crate::paths::state_dir().join("state.json").to_string_lossy().into_owned();
    Ok(crate::server::serve(&host, port, home, &state, true))
}

/// `service install|uninstall|restart|status`: the start-at-logon units.
pub(super) fn cmd_service(a: &Args, base: &str, home: Option<&str>) -> Res<i32> {
    let Some(action) = a.pos.first().map(String::as_str) else {
        return Err(Fail("\u{1}the following arguments are required: action".into()));
    };
    let svc = service_for(a, home);
    let mut say = |s: String| println!("{s}");
    match action {
        "install" => {
            let deck = a.flag("streamdeck") && !a.flag("no-streamdeck");
            let hotkey = cfg!(windows) && !a.flag("no-hotkey");
            match svc.install(deck, hotkey, a.flag("dry-run"), &mut say) {
                Ok(()) => Ok(0),
                Err(e) => fail(e),
            }
        }
        "uninstall" => {
            if !a.flag("dry-run") && !confirmed("Remove the start-at-logon service", a.flag("yes")) {
                return Ok(1);
            }
            svc.uninstall(a.flag("dry-run"), &mut say);
            Ok(0)
        }
        "restart" => cmd_restart(&Args { pos: vec![], ..a.clone() }, base, home),
        "status" => Ok(crate::install::status_main(&prefix_args(a), home)),
        other => Err(Fail(format!("\u{1}argument action: invalid choice: {} (choose from 'install', 'uninstall', 'restart', 'status')", pystr_repr(other)))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{parse, spec_of};

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn components_default_to_all_in_start_order() {
        let names = |args: &[&str]| pick_components(&parse(&v(args), &spec_of("start")).unwrap()).map(|c| c.iter().map(|x| x.0).collect::<Vec<_>>());
        assert_eq!(names(&[]).unwrap(), ["dispatcher", "streamdeck", "hotkey"]);
        assert_eq!(names(&["all"]).unwrap(), ["dispatcher", "streamdeck", "hotkey"]);
        assert_eq!(names(&["hotkey"]).unwrap(), ["hotkey"]);
        assert!(names(&["nope"]).unwrap_err().contains("invalid choice: 'nope'"));
    }
}
