//! The Network area on the dispatcher (crate::network): each session's
//! connections listed every few seconds, the hosts its tool calls named
//! resolved where it runs, and the area for GET /api/map.

use super::*;
use std::sync::atomic::Ordering;

impl Shared {
    /// List the connections of every live session here (its claude process
    /// and everything beneath it) and of every running Helper here, take in
    /// what the hosts said at their last poll, and resolve the names that
    /// need it - here on a thread of its own, on a host at its next poll.
    pub(super) fn network_sample(&self) {
        let now = Self::now();
        let rows = self.sessions(60.0);
        let mut roots: Vec<(String, u32)> = Vec::new();
        for r in rows.iter().filter(|r| !truthy(r.get("remote"))) {
            let key = crate::fleet::key_of(r);
            if let Some(pid) = r.get("pid").and_then(Value::as_u64).and_then(|p| u32::try_from(p).ok()) {
                if !key.is_empty() {
                    roots.push((key, pid));
                }
            }
        }
        for h in self.helper_book().recs.values() {
            let state = h.get("state").and_then(Value::as_str).unwrap_or("");
            if crate::helpers::is_final(state) || truthy(h.get("host")) {
                continue;
            }
            let Some(pid) = h.get("pid").and_then(Value::as_u64).and_then(|p| u32::try_from(p).ok()) else { continue };
            // Its hooks say its session id; before they do, its own id.
            let key = h.get("session_id").and_then(Value::as_str).filter(|s| !s.is_empty())
                .or_else(|| h.get("id").and_then(Value::as_str))
                .unwrap_or("");
            if !key.is_empty() && !roots.iter().any(|(_, p)| *p == pid) {
                roots.push((key.to_string(), pid));
            }
        }
        let conns = crate::network::connections(&roots);
        let remote = self.fleet.as_ref().map(|f| f.net_seen()).unwrap_or_default();
        let found: crate::network::Resolved = std::mem::take(&mut *self.net_found.lk());
        let (here, hosts) = {
            let mut book = self.network.lk();
            for (key, _) in &roots {
                book.note_conns(key, None, conns.get(key).map(Vec::as_slice).unwrap_or(&[]), now);
            }
            for (name, ips) in found {
                book.note_resolved(None, &name, ips, now);
            }
            for seen in &remote {
                for (sid, list) in &seen.conns {
                    let cs: Vec<crate::network::Conn> = list.as_array().into_iter().flatten().take(200)
                        .filter_map(crate::network::Conn::from_json).collect();
                    book.note_conns(&remote_key(&seen.host, sid), Some(&seen.host), &cs, seen.at);
                }
                for (name, ips) in &seen.resolved {
                    if crate::network::clean_host(name).is_none() {
                        continue;
                    }
                    let ips: Vec<std::net::IpAddr> = ips.as_array().into_iter().flatten().take(32)
                        .filter_map(|v| v.as_str()?.parse().ok()).collect();
                    book.note_resolved(Some(&seen.host), name, ips, seen.at);
                }
            }
            book.prune(now);
            let hosts: Vec<(String, Vec<String>)> = self.fleet.iter().flat_map(|f| f.hosts.iter())
                .map(|h| (h.name.clone(), book.wanted(Some(&h.name), now)))
                .collect();
            (book.wanted(None, now), hosts)
        };
        if let Some(f) = &self.fleet {
            for (h, names) in hosts {
                f.set_net_wanted(&h, names);
            }
        }
        if !here.is_empty() && !self.net_resolving.swap(true, Ordering::SeqCst) {
            let (busy, out) = (Arc::clone(&self.net_resolving), Arc::clone(&self.net_found));
            let spawned = std::thread::Builder::new().name("network-resolve".into()).spawn(move || {
                for name in here {
                    let ips = crate::network::resolve(&name);
                    out.lk().push((name, ips));
                }
                busy.store(false, Ordering::SeqCst);
            });
            if spawned.is_err() {
                self.net_resolving.store(false, Ordering::SeqCst);
            }
        }
    }

    /// The Network area for the map's `nodes`: each session key is drawn
    /// from its node - a session's own, a Helper's (by its session id, or
    /// its own id before it has one), a Relay's (its implementer's).
    pub(super) fn network_json(&self, nodes: &Value) -> Value {
        let mut idx: HashMap<String, String> = HashMap::new();
        for n in nodes.as_array().into_iter().flatten() {
            let Some(id) = n["id"].as_str() else { continue };
            if n["kind"].as_str() == Some("session") {
                idx.insert(id.to_string(), id.to_string());
                continue;
            }
            idx.entry(id.to_string()).or_insert_with(|| id.to_string());
            if let Some(sid) = n["session"].as_str().filter(|s| !s.is_empty()) {
                let key = match n["host"].as_str().filter(|h| !h.is_empty()) {
                    Some(h) => remote_key(h, sid),
                    None => sid.to_string(),
                };
                idx.entry(key).or_insert_with(|| id.to_string());
            }
        }
        self.network.lk().json(Self::now(), &|k| idx.get(k).cloned())
    }
}
