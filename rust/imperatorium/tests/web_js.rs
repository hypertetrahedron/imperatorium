//! The window's JavaScript (imperatorium/web/*.js) has its tests in
//! imperatorium/web/tests/*.test.mjs, run by `node --test`. This runs them
//! under `cargo test`, so one command covers the window too.
//!
//! No node on PATH: the test says so and passes, or fails with
//! IMPERATORIUM_REQUIRE_TOOLS set, as CI does (common::skip_without).

mod common;
use common::{repo, skip_without};
use std::path::PathBuf;
use std::process::Command;

#[test]
fn window_javascript_tests_pass_under_node() {
    let dir = repo().join("imperatorium").join("web").join("tests");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(".test.mjs"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no *.test.mjs in {}", dir.display());

    let out = match Command::new("node")
        .arg("--test")
        .args(&files)
        .current_dir(repo())
        .output()
    {
        Ok(out) => out,
        Err(e) => {
            skip_without("node", &format!("the window's JavaScript tests ({e})"));
            return;
        }
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.status.success(),
        "node --test failed ({}):\n{text}",
        out.status
    );
    eprintln!(
        "{}",
        text.lines().filter(|l| l.starts_with("ℹ")).collect::<Vec<_>>().join("\n")
    );
}
