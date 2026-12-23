//! Sessions on other machines, over SSH: `imperatorium/remote.py`, with the
//! host's side done by this same binary instead of python3 (phase 4).
//!
//! * **Polling.** `claude agents --json --all` and the host's
//!   `~/.claude/sessions/*.json` in one SSH call, merged by the same
//!   `registry::merge` as local rows. Shell only: no binary needed.
//! * **The binary.** Pushed to `~/.claude/imperatorium/bin/imperatorium` on
//!   first use, by target triple (`uname -m`), and checked by SHA-256 before
//!   and after; a host whose copy already matches is not sent it again.
//! * **Channels.** One long-lived `imperatorium remote-channel` per host for
//!   conversation reads and one for transcript numbers, JSON lines over the
//!   SSH channel, as Python's Reader and Stats - but the reader is this
//!   binary's own (phase 2), so the host needs no Agent SDK venv.
//! * **Injection.** `imperatorium inbox-send SOCKET` on the host, the frames
//!   (token included) on stdin, never on a command line `ps` would show.
//! * **Hooks.** A `Tunnel` holds `ssh -N -R` open so the host's hooks reach
//!   a hook-only listener here (the server owns the listener).
//!
//! * **Containers.** A host entry with `"container": NAME` is a container:
//!   every command runs as `docker exec -i NAME sh -c ...`, on this machine
//!   (`"ssh": false`) or on the SSH host named by `"ssh"`. A container cannot
//!   reach the dispatcher's loopback port, so its hooks come back through
//!   `imperatorium hook-relay` inside it: a listener on the container's own
//!   127.0.0.1:8792 that prints each hook as a JSON line on the exec's
//!   stdout, which the `Tunnel` hands to the hook-only listener here.
//!
//! A dead host must never stall a poll: every call is bounded, each host is
//! polled on its own thread, and a failing host is parked with a backoff.

use crate::locks::LockExt;
use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use crate::pyish::{py_str, strip, take, truthy};

type Row = Map<String, Value>;

pub const DEFAULT_CLAUDE: &str = "$HOME/.local/bin/claude";
pub const DEFAULT_REMOTE_HOOK_PORT: u16 = 8792;
pub const FIRST_TUNNEL_PORT: u16 = 8793;
const CONNECT_TIMEOUT: u32 = 8;
const CALL_TIMEOUT: f64 = 25.0;
pub const READ_TIMEOUT: f64 = 15.0;
const STATS_TIMEOUT: f64 = 20.0;
// The waits below are timing::t() (scaled by IMPERATORIUM_TEST_TIME_SCALE).
pub fn poll_every() -> f64 {
    crate::timing::t().remote_poll_every
}
const FILES_MARK: &str = "--- imperatorium session files ---";

mod calls;
pub use self::calls::*;
mod channel;
pub use self::channel::*;
mod containers;
pub use self::containers::*;
mod deploy;
pub use self::deploy::*;
mod fleet;
pub use self::fleet::*;
mod hostside;
pub use self::hostside::*;
mod probe;
pub use self::probe::*;
mod ssh;
pub use self::ssh::*;
mod tunnel;
pub use self::tunnel::*;
#[cfg(test)]
mod ssh_tests;


/// Python's "%g" for the timeouts in error text: 25.0 -> "25".
fn g(f: f64) -> String {
    if f.fract() == 0.0 {
        format!("{}", f as i64)
    } else {
        format!("{f}")
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// The last non-blank line of what ssh said, or `fallback`.
fn last_line(said: &str, fallback: String) -> String {
    said.lines()
        .rfind(|l| !strip(l).is_empty())
        .map(|l| take(strip(l), 200))
        .filter(|l| !l.is_empty())
        .unwrap_or(fallback)
}
