// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

//! Whether the kernel confines this process's network, asked of the kernel
//! rather than of whoever launched us.
//!
//! A remote-reachable listener executes attacker-influenceable input, so it
//! must refuse to start unconfined. It does not matter *which* sandbox is
//! responsible: SHADI's `shadictl --net-block`, `docker --network=none`, a
//! systemd unit with `PrivateNetwork=`, gVisor and Firejail all satisfy it,
//! whether they deny the connection or remove the network. Probing beats
//! trusting an environment variable, which any caller can export.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream};
use std::time::Duration;

/// RFC 5737 documentation addresses on the discard port: never a real peer,
/// and never on an allow-list. Three of them, so a policy that happens to
/// block one range is not mistaken for default-deny.
const PROBES: [SocketAddr; 3] = [
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 9)),
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(198, 51, 100, 1), 9)),
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(203, 0, 113, 1), 9)),
];

const PROBE_TIMEOUT: Duration = Duration::from_millis(300);

/// Whether the kernel stops this process reaching an address no policy allows.
///
/// Two shapes of confinement count, because sandboxes achieve it two ways.
/// One *denies*: Seatbelt fails `connect` with `EPERM`, Landlock with
/// `EACCES`, an AppContainer with `WSAEACCES`. The other *removes* the network
/// outright, leaving an empty namespace with no route, which fails with
/// `ENETUNREACH` or `EHOSTUNREACH` — that is how `docker --network=none`,
/// systemd's `PrivateNetwork=` and `firejail --net=none` work.
///
/// A timeout or a completed connection both mean the network is open. Every
/// probe must fail, and fail in one of those ways.
///
/// Accepting unreachable is a deliberate widening of SHADI's original rule,
/// which counted only denial. It costs a little precision: a host that simply
/// has no route at this moment — VPN down, airplane mode — reads as confined
/// although nothing is enforcing it, and could regain network later in the
/// session. Namespace isolation is the common case and could not otherwise be
/// used at all, which is the trade taken here.
///
/// Cost is near zero when confined, because each probe fails immediately. Only
/// an unconfined process waits, and only for the first probe, since one that is
/// not denied settles the answer.
pub fn network_confined() -> bool {
    PROBES.iter().all(|probe| {
        matches!(
            TcpStream::connect_timeout(probe, PROBE_TIMEOUT),
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::PermissionDenied
                        | ErrorKind::NetworkUnreachable
                        | ErrorKind::HostUnreachable
                )
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unconfined_process_is_not_confined() {
        // Asserts a property of the machine running the suite, not of the code:
        // it fails if the tests themselves run under a sandbox that blocks
        // network by default, which is the one case where `true` is correct.
        assert!(
            !network_confined(),
            "the probe reported confinement; run the suite outside a \
             network-blocking sandbox"
        );
    }

    #[test]
    fn every_probe_is_a_documentation_address() {
        for probe in PROBES {
            let SocketAddr::V4(v4) = probe else {
                panic!("probe must be IPv4");
            };
            let [a, b, c, _] = v4.ip().octets();
            assert!(
                matches!((a, b, c), (192, 0, 2) | (198, 51, 100) | (203, 0, 113)),
                "{probe} is not an RFC 5737 address"
            );
        }
    }
}
