use super::*;

// -- probing from the command line ----------------------------------------

/// `imperatorium remote-probe [--home DIR] [--read SESSION] [HOST...]`: one
/// poll of each host (deploying the binary on the way, for the stats), as
/// Python's `python -m imperatorium.remote`.
pub fn probe_main(args: &[String], home: Option<&str>) -> i32 {
    let mut names = Vec::new();
    let mut read = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--home" => {
                it.next();
            }
            "--read" => read = it.next().cloned(),
            x if x.starts_with("--") => {}
            x => names.push(x.to_string()),
        }
    }
    let hosts = if names.is_empty() {
        let path = crate::paths::config_home(home).join("config.json");
        let cfg = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(json!({}));
        load_hosts(&cfg)
    } else {
        load_hosts(&json!({"remote": {"hosts": names}}))
    };
    if hosts.is_empty() {
        eprintln!("no hosts configured (see the `remote` block of config.json)");
        return 1;
    }
    let fleet = Fleet::new(hosts, poll_every());
    let mut total = 0;
    for p in &fleet.each {
        fleet.poll_host(p);
    }
    let rows = fleet.rows();
    println!("{} session(s) across {} host(s)", rows.len(), fleet.hosts.len());
    for row in &rows {
        total += 1;
        let s = |k: &str| row.get(k).filter(|v| truthy(Some(v))).map(py_str).unwrap_or_default();
        let name = if s("name").is_empty() { s("sessionId") } else { s("name") };
        let state = if s("state").is_empty() { s("status") } else { s("state") };
        println!(
            "  {:<16} {:<26} {:<11} {:<8} {} {}",
            s("host"),
            take(&name, 26),
            s("kind"),
            state,
            if s("socket").is_empty() { "no inbox" } else { "inbox" },
            if row.contains_key("stat") { "stat" } else { "no stat" }
        );
    }
    for (name, rec) in fleet.status() {
        println!("  {name:<16} {}", Value::Object(rec.as_object().cloned().unwrap_or_default()));
    }
    if let Some(sid) = read {
        let host = rows
            .iter()
            .find(|r| r.get("sessionId").map(py_str).as_deref() == Some(sid.as_str()))
            .and_then(|r| r.get("host").map(py_str))
            .unwrap_or_else(|| fleet.hosts[0].name.clone());
        match fleet.read(&host, &sid, 0, None) {
            Ok((items, title)) => println!("read {sid} on {host}: {} items, title {title:?}", items.len()),
            Err(e) => println!("read {sid} on {host}: error {e}"),
        }
    }
    let _ = total;
    0
}
