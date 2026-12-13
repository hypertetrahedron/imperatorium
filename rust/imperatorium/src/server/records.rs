//! The record books kept beside the state: Helpers (`helpers/<id>/helper.json`),
//! requests between sessions (`requests/<id>.json`) and Relays
//! (`relays/<id>/relay.json`). One loader and one writer for the three
//! (2026-12-12 review, D6); what a record means, and what a restart does to
//! one that was still open, stays with each book.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value};

use crate::locks::LockExt;

/// Where one kind of record lives and how it is told apart.
pub(super) struct Folder {
    /// For the log: "Helper", "request", "Relay".
    pub what: &'static str,
    /// The file in each record's own folder, or None for `<id>.json`.
    pub nested: Option<&'static str>,
    pub valid_id: fn(&str) -> bool,
    pub is_final: fn(&str) -> bool,
    /// The field records are ordered by, oldest first.
    pub order: &'static str,
    /// How many of the newest are read at start.
    pub keep: usize,
    /// A final record can be running again (a Helper's next turn): then no
    /// final copy is protected from a later open one.
    pub reopens: bool,
}

fn s<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str).filter(|v| !v.is_empty())
}

impl Folder {
    pub fn file(&self, dir: &Path, id: &str) -> PathBuf {
        match self.nested {
            Some(name) => dir.join(id).join(name),
            None => dir.join(format!("{id}.json")),
        }
    }

    /// The newest `keep` records in `dir`, oldest first; unreadable or
    /// foreign files are passed over.
    pub fn load(&self, dir: &Path) -> Vec<Map<String, Value>> {
        let mut found: Vec<Map<String, Value>> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| match self.nested {
                Some(name) => Some(e.path().join(name)),
                None => Some(e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")),
            })
            .filter_map(|p| std::fs::read(p).ok())
            .filter_map(|t| serde_json::from_slice::<Value>(&t).ok())
            .filter_map(|v| v.as_object().cloned())
            .filter(|m| s(m, "id").is_some_and(self.valid_id))
            .collect();
        found.sort_by(|a, b| {
            let at = |m: &Map<String, Value>| m.get(self.order).and_then(Value::as_f64).unwrap_or(0.0);
            at(a).total_cmp(&at(b))
        });
        let skip = found.len().saturating_sub(self.keep);
        found.split_off(skip)
    }
}

/// What the writer remembers: the records already written as final, and
/// whether writes are failing. One per dispatcher.
#[derive(Default)]
pub(super) struct Written {
    /// Held from the check to the rename: a slower open copy then either
    /// lands before the final one or sees it and stands down.
    commit: Mutex<()>,
    finals: Mutex<HashSet<String>>,
    failing: Mutex<HashSet<&'static str>>,
}

impl Written {
    /// Write `rec` atomically into its folder under `dir`. A copy of a record
    /// that is not final never replaces one already written final: saves run
    /// outside the books' locks, and a slower older save must not bring a
    /// finished request or Helper back as open (it would then be marked
    /// failed or unknown at the next start). A failure is logged once per
    /// kind until a write of that kind works again.
    pub fn write(&self, folder: &Folder, dir: &Path, rec: &Map<String, Value>) {
        let Some(id) = s(rec, "id").filter(|i| (folder.valid_id)(i)) else { return };
        let fin = (folder.is_final)(s(rec, "state").unwrap_or(""));
        let key = format!("{}:{id}", folder.what);
        let _commit = self.commit.lk();
        if !folder.reopens && !fin && self.finals.lk().contains(&key) {
            return;
        }
        let path = folder.file(dir, id);
        let text = match serde_json::to_vec_pretty(&Value::Object(rec.clone())) {
            Ok(t) => t,
            Err(_) => return,
        };
        let got = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| crate::paths::write_atomic(&path, &text));
        // Final only once it is on disk: a failed final write leaves a later
        // open copy free to land (and the final one to be tried again).
        if got.is_ok() && fin && !folder.reopens {
            self.finals.lk().insert(key);
        }
        let mut failing = self.failing.lk();
        match got {
            Ok(()) => {
                failing.remove(folder.what);
            }
            Err(e) => {
                if failing.insert(folder.what) {
                    eprintln!("imperatorium: cannot save {} {id}: {e}", folder.what);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn valid(id: &str) -> bool {
        id.starts_with("x-")
    }
    fn fin(state: &str) -> bool {
        state == "done"
    }
    const FLAT: Folder = Folder { what: "thing", nested: None, valid_id: valid, is_final: fin, order: "at", keep: 2, reopens: false };

    fn dir(label: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("imp-records-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn rec(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn the_newest_are_read_oldest_first_and_strangers_passed_over() {
        let d = dir("load");
        let w = Written::default();
        for (id, at) in [("x-1", 1.0), ("x-3", 3.0), ("x-2", 2.0)] {
            w.write(&FLAT, &d, &rec(json!({"id": id, "at": at, "state": "done"})));
        }
        std::fs::write(d.join("y-9.json"), r#"{"id": "y-9", "at": 9}"#).unwrap();
        std::fs::write(d.join("x-8.json"), "not json").unwrap();
        let ids: Vec<String> = FLAT.load(&d).iter().map(|m| m["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(ids, ["x-2", "x-3"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_older_open_copy_never_replaces_a_final_one() {
        let d = dir("order");
        let w = Written::default();
        w.write(&FLAT, &d, &rec(json!({"id": "x-1", "at": 1.0, "state": "done", "reply": "yes"})));
        // A save of the record as it was before it finished, arriving late.
        w.write(&FLAT, &d, &rec(json!({"id": "x-1", "at": 1.0, "state": "running"})));
        let on_disk: Value = serde_json::from_slice(&std::fs::read(FLAT.file(&d, "x-1")).unwrap()).unwrap();
        assert_eq!(on_disk["state"], "done");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_nested_record_lives_in_its_own_folder() {
        let d = dir("nested");
        let nested = Folder { nested: Some("r.json"), ..FLAT };
        Written::default().write(&nested, &d, &rec(json!({"id": "x-5", "at": 5.0, "state": "running"})));
        assert!(d.join("x-5").join("r.json").is_file());
        assert_eq!(nested.load(&d).len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
