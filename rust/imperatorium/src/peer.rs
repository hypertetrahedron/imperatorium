//! Who is on the other end of a local HTTP connection (2026-12-08): the
//! process that owns it, read from the operating system's TCP table rather
//! than from anything the caller says. Cross-session requests
//! (server/requests.rs) take the caller's identity from this: a session's
//! MCP server, a Bash command it ran, or a Helper's run all have the
//! session's (or the Helper's) claude process among their ancestors.
//!
//! Windows only for now (GetExtendedTcpTable); elsewhere the owner is
//! unknown and the caller's own claim is used, marked unverified.

use std::net::SocketAddr;

std::thread_local! {
    /// The client address of the HTTP request this thread is answering.
    /// And the port it came in on.
    static PEER: std::cell::Cell<Option<(SocketAddr, u16)>> = const { std::cell::Cell::new(None) };
}

std::thread_local! {
    /// The remote host a request came from, when it came through that
    /// host's tunnel (server/hook.rs): its caller is one of the host's
    /// sessions, never one of this machine's.
    static TUNNEL: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

pub fn set_tunnel(host: Option<&str>) {
    TUNNEL.with(|t| *t.borrow_mut() = host.map(str::to_string));
}

pub fn tunnel() -> Option<String> {
    TUNNEL.with(|t| t.borrow().clone())
}

pub fn set_current(addr: Option<(SocketAddr, u16)>) {
    PEER.with(|p| p.set(addr));
}

pub fn current() -> Option<(SocketAddr, u16)> {
    PEER.with(|p| p.get())
}

/// One row of the operating system's TCP table (read on Windows only).
#[derive(Clone, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct TcpRow {
    pub local: SocketAddr,
    pub remote: SocketAddr,
    /// MIB_TCP_STATE: [`TCP_ESTABLISHED`], [`TCP_SYN_SENT`]...
    pub state: u32,
    pub pid: u32,
}

#[allow(dead_code)]
pub const TCP_SYN_SENT: u32 = 3;
#[allow(dead_code)]
pub const TCP_ESTABLISHED: u32 = 5;

/// Every TCP connection on this machine with the process that owns it,
/// IPv4 and IPv6 (GetExtendedTcpTable; no administrator rights needed).
/// The one reader of the table: the caller of a request ([`owner`]) and
/// the Network area's connections (network.rs) both come from it.
#[cfg(windows)]
pub fn tcp_table() -> Vec<TcpRow> {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    let port_of = |raw: u32| u16::from_be((raw & 0xffff) as u16);
    let mut out = Vec::new();
    for family in [AF_INET, AF_INET6] {
        let mut size: u32 = 0;
        // SAFETY: a size query (null buffer), then a buffer of that size,
        // rows read within the count the call wrote.
        unsafe {
            GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, family as u32, TCP_TABLE_OWNER_PID_ALL, 0);
            if size == 0 {
                continue;
            }
            // Rows grow between the two calls: room for a few more.
            let mut buf = vec![0u8; size as usize + 4096];
            let mut size = buf.len() as u32;
            if GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, family as u32, TCP_TABLE_OWNER_PID_ALL, 0) != 0 {
                continue;
            }
            let count = std::ptr::read_unaligned(buf.as_ptr().cast::<u32>()) as usize;
            if family == AF_INET {
                let base = buf.as_ptr().add(std::mem::size_of::<u32>()).cast::<MIB_TCPROW_OWNER_PID>();
                for i in 0..count {
                    let row = std::ptr::read_unaligned(base.add(i));
                    let ip = |raw: u32| IpAddr::V4(Ipv4Addr::from(raw.to_ne_bytes()));
                    out.push(TcpRow {
                        local: SocketAddr::new(ip(row.dwLocalAddr), port_of(row.dwLocalPort)),
                        remote: SocketAddr::new(ip(row.dwRemoteAddr), port_of(row.dwRemotePort)),
                        state: row.dwState,
                        pid: row.dwOwningPid,
                    });
                }
            } else {
                let base = buf.as_ptr().add(std::mem::size_of::<u32>()).cast::<MIB_TCP6ROW_OWNER_PID>();
                for i in 0..count {
                    let row = std::ptr::read_unaligned(base.add(i));
                    out.push(TcpRow {
                        local: SocketAddr::new(IpAddr::V6(Ipv6Addr::from(row.ucLocalAddr)), port_of(row.dwLocalPort)),
                        remote: SocketAddr::new(IpAddr::V6(Ipv6Addr::from(row.ucRemoteAddr)), port_of(row.dwRemotePort)),
                        state: row.dwState,
                        pid: row.dwOwningPid,
                    });
                }
            }
        }
    }
    out
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub fn tcp_table() -> Vec<TcpRow> {
    Vec::new()
}

/// The process that owns the client end of a loopback connection from
/// `peer` to our `port`.
#[cfg(windows)]
pub fn owner(peer: SocketAddr, port: u16) -> Option<u32> {
    tcp_table()
        .into_iter()
        .find(|r| r.local.is_ipv4() == peer.is_ipv4() && r.local.port() == peer.port() && r.remote.port() == port)
        .map(|r| r.pid)
}

#[cfg(not(windows))]
pub fn owner(_peer: SocketAddr, _port: u16) -> Option<u32> {
    None
}

/// `pid` and its ancestors, nearest first (at most `depth`).
pub fn lineage(pid: u32, depth: usize) -> Vec<u32> {
    let table = crate::procs::process_table();
    let parent: std::collections::HashMap<u32, u32> = table.iter().map(|p| (p.0, p.1)).collect();
    let mut out = vec![pid];
    let mut at = pid;
    while let Some(&up) = parent.get(&at) {
        if up == 0 || out.contains(&up) || out.len() > depth {
            break;
        }
        out.push(up);
        at = up;
    }
    out
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_loopback_connection_is_owned_by_this_process() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (_server_side, peer) = listener.accept().unwrap();
        assert_eq!(peer, client.local_addr().unwrap());
        assert_eq!(owner(peer, port), Some(std::process::id()));
        let line = lineage(std::process::id(), 6);
        assert_eq!(line[0], std::process::id());
        assert!(line.len() >= 2, "this process has a parent: {line:?}");
    }
}
