// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

//! Whether this process runs under a sandbox that blocks the network.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream};
use std::sync::Arc;
use std::time::Duration;

pub const ACTIVE_ENV: &str = "AGENTBRIDGE_SANDBOX_ACTIVE";
pub const NET_BLOCKED_ENV: &str = "AGENTBRIDGE_SANDBOX_NET_BLOCKED";
/// TEST-NET-1 (RFC 5737) on the discard port: never a real peer.
const PROBE: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 9));

/// The launcher's flags say the network is blocked and the kernel agrees.
pub fn enforced() -> bool {
    std::env::var(ACTIVE_ENV).as_deref() == Ok("1")
        && std::env::var(NET_BLOCKED_ENV).as_deref() == Ok("1")
        && blocked_by_kernel()
}

pub fn check() -> agentbridge::SandboxCheck {
    Arc::new(enforced)
}

/// A default-deny sandbox fails `connect` with a permission error; a timeout,
/// an unreachable route or a connection all mean the network is open.
fn blocked_by_kernel() -> bool {
    matches!(
        TcpStream::connect_timeout(&PROBE, Duration::from_millis(300)),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_flags_are_not_enforced() {
        let _lock = crate::commands::test_env_lock();
        let prev = [ACTIVE_ENV, NET_BLOCKED_ENV].map(|k| (k, std::env::var_os(k)));
        std::env::remove_var(ACTIVE_ENV);
        std::env::remove_var(NET_BLOCKED_ENV);
        assert!(!enforced());
        for (k, v) in prev {
            if let Some(v) = v {
                std::env::set_var(k, v);
            }
        }
    }
}
