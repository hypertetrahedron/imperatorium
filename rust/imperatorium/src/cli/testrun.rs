//! `imperatorium test`: run `cargo test` in a checkout.

use super::*;

/// The Cargo workspace the tests live in: `rust/` of a checkout, found from
/// the working directory, then from this exe (a cargo target dir sits inside it).
pub fn find_checkout() -> Option<std::path::PathBuf> {
    let mut starts: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(d) = std::env::current_dir() {
        starts.push(d);
    }
    if let Ok(e) = std::env::current_exe() {
        starts.extend(e.parent().map(|p| p.to_path_buf()));
    }
    for start in starts {
        for dir in start.ancestors() {
            for rel in ["rust", "."] {
                let ws = dir.join(rel);
                if ws.join("imperatorium").join("Cargo.toml").is_file() || is_our_crate(&ws.join("Cargo.toml")) {
                    return Some(ws);
                }
            }
        }
    }
    None
}

fn is_our_crate(manifest: &std::path::Path) -> bool {
    std::fs::read_to_string(manifest).is_ok_and(|t| t.contains("name = \"imperatorium\""))
}

fn cargo_program() -> String {
    if let Some(c) = crate::launch::which("cargo") {
        return c;
    }
    let home = crate::paths::user_home().join(".cargo").join("bin").join(if cfg!(windows) { "cargo.exe" } else { "cargo" });
    if home.is_file() { home.to_string_lossy().into_owned() } else { "cargo".into() }
}

/// The lines of `cargo test` output worth showing: each suite's result and any failures.
pub fn test_summary(output: &str) -> Vec<String> {
    output
        .lines()
        .filter(|l| l.starts_with("test result:") || l.starts_with("failures:") || (l.starts_with("test ") && l.ends_with("FAILED")))
        .map(str::to_string)
        .collect()
}

pub(super) fn cmd_test(a: &Args) -> Res<i32> {
    let Some(ws) = find_checkout() else {
        println!("tests need a checkout: run this from a clone of the repository (the folder holding rust/), or `cargo test` in it");
        return Ok(1);
    };
    // The stand-ins the tests run (fakecli on PATH, the fakessh example),
    // which `cargo test` does not build: a stale one fails them.
    let mut build = std::process::Command::new(cargo_program());
    build.args(["build", "--workspace", "--examples", "--quiet"]).current_dir(&ws);
    crate::proc::no_window(&mut build);
    match build.output() {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            println!("{}", String::from_utf8_lossy(&o.stderr).trim_end());
            println!("failed: cargo build --workspace --examples, in {}", ws.display());
            return Ok(1);
        }
        Err(e) => return fail(format!("could not run cargo: {e}")),
    }
    let mut cmd = std::process::Command::new(cargo_program());
    cmd.args(["test", "--workspace"]).current_dir(&ws);
    if !a.pos.is_empty() {
        cmd.arg("--").args(&a.pos);
    }
    crate::proc::no_window(&mut cmd);
    let got = match cmd.output() {
        Ok(o) => o,
        Err(e) => return fail(format!("could not run cargo: {e}")),
    };
    let text = String::from_utf8_lossy(&got.stdout).into_owned() + &String::from_utf8_lossy(&got.stderr);
    let lines = test_summary(&text);
    for l in &lines {
        println!("{l}");
    }
    if lines.is_empty() {
        println!("{}", text.lines().rev().take(15).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"));
    }
    let code = got.status.code().unwrap_or(1);
    if code != 0 {
        println!("failed (run `cargo test` in {} for the detail)", ws.display());
    }
    Ok(i32::from(code != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_test_output_is_summarised() {
        let out = "running 2 tests\ntest a ... ok\ntest b ... FAILED\n\nfailures:\n\ntest result: FAILED. 1 passed; 1 failed;\n";
        assert_eq!(test_summary(out), ["test b ... FAILED", "failures:", "test result: FAILED. 1 passed; 1 failed;"]);
    }
}
