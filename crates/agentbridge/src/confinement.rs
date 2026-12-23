// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! Whether the kernel confines this process's network, asked of the kernel
//! rather than of whoever launched us.
//!
//! A remote-reachable listener executes attacker-influenceable input, so it
//! must refuse to start unconfined. It does not matter *which* sandbox is
//! responsible: `shadictl --net-block`, `docker --network=none`,
//! `unshare -n`, `bwrap --unshare-net`, a systemd unit with `PrivateNetwork=`,
//! gVisor and Firejail all satisfy it, whether they deny the connection or
//! remove the network. Probing beats trusting an environment variable, which
//! any caller can export.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, TcpStream};
use std::time::Duration;

/// Documentation addresses on the discard port: never a real peer, and never
/// on an allow-list. RFC 5737 for IPv4, RFC 3849 for IPv6.
///
/// Several, so a policy that happens to block one range is not mistaken for
/// default-deny — and both families, because a host can have IPv4 removed and
/// IPv6 left open.
const PROBES: [SocketAddr; 4] = [
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 9)),
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(198, 51, 100, 1), 9)),
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(203, 0, 113, 1), 9)),
    SocketAddr::V6(SocketAddrV6::new(
        Ipv6Addr::new(0x2001, 0x0db8, 0, 0, 0, 0, 0, 1),
        9,
        0,
        0,
    )),
];

const PROBE_TIMEOUT: Duration = Duration::from_millis(300);

/// How a probe came back.
#[derive(Clone, Copy, PartialEq)]
enum Probe {
    /// The kernel refused on policy: only a local policy produces this.
    Denied,
    /// Nothing could be routed there. Says nothing about *why*, so it is weak
    /// evidence on its own.
    Unreachable,
    /// Connected, timed out or was refused by a peer — the network is open.
    Open,
}

/// Whether the kernel stops this process reaching an address no policy allows.
///
/// Sandboxes achieve that two ways, and the two are not equally conclusive.
///
/// One *denies*: Seatbelt fails `connect` with `EPERM`, Landlock with
/// `EACCES`, an AppContainer with `WSAEACCES`. Only a local kernel policy
/// produces those, so a denial is proof on its own.
///
/// The other *removes* the network, leaving an empty namespace whose connects
/// fail as unreachable. But any routing table can produce unreachable: a host
/// with no default route but a route to its LAN still reaches peers, and a
/// firewall rejecting with `icmp-admin-prohibited` looks identical. So
/// unreachable counts only when the process also has no route beyond
/// loopback, which is what an empty namespace looks like and an ordinary host
/// never does.
///
/// Where that cannot be established, it fails closed: unreachable alone is not
/// enough.
///
/// An AppContainer is settled by its token instead. Loopback is always closed
/// there, and without capabilities beyond `internetClient` so are the local
/// network and inbound connections. It can't be held to a host or a port, so
/// `shadictl` grants `internetClient` when its allow-list names a remote host,
/// much as Seatbelt and Landlock open an allowed port to every host. A policy
/// that doesn't block the network gets the same token, so `internetClient`
/// counts only next to [`NET_ALLOW_CAPABILITY`].
///
/// Cost is near zero when confined, because each probe fails immediately. Only
/// an unconfined process waits, and only for the first probe, since one open
/// answer settles it.
pub fn network_confined() -> bool {
    closed_to_local_network(appcontainer_network())
        || confined_by(PROBES.into_iter().map(classify), no_route_beyond_loopback)
}

/// The capability `shadictl` adds next to `internetClient` when it blocks the
/// network by default and its allow-list names a remote host. A process can't
/// add capabilities to its own token, but the marker is only as trustworthy
/// as the launcher, and it doesn't narrow what the container can reach.
pub const NET_ALLOW_CAPABILITY: &str = "shadiNetAllow";

/// `internetClient`, as the last sub-authority of its SID (S-1-15-3-1).
const INTERNET_CLIENT: u32 = 1;

/// What an AppContainer's token says about its network.
struct AppContainerNetwork {
    /// Network capabilities, as the last sub-authority of each SID.
    capabilities: Vec<u32>,
    /// Whether the token holds [`NET_ALLOW_CAPABILITY`].
    net_allow: bool,
}

/// Whether the AppContainer reaches neither loopback nor the local network
/// and accepts no connections, with the network blocked by default. `None` is
/// no AppContainer.
fn closed_to_local_network(container: Option<AppContainerNetwork>) -> bool {
    container.is_some_and(|c| {
        c.capabilities.is_empty()
            || (c.net_allow && c.capabilities.iter().all(|&rid| rid == INTERNET_CLIENT))
    })
}

/// The verdict on a run of probe answers, consumed lazily so the first open
/// answer ends the run.
fn confined_by(
    answers: impl IntoIterator<Item = Probe>,
    corroborated: impl FnOnce() -> bool,
) -> bool {
    let mut saw_unreachable = false;
    for answer in answers {
        match answer {
            Probe::Open => return false,
            Probe::Unreachable => saw_unreachable = true,
            Probe::Denied => {}
        }
    }
    // Every probe failed. Denials alone are conclusive; any unreachable answer
    // has to be corroborated by the routing table or the process token.
    !saw_unreachable || corroborated()
}

fn classify(probe: SocketAddr) -> Probe {
    match TcpStream::connect_timeout(&probe, PROBE_TIMEOUT) {
        Err(err) => match err.kind() {
            ErrorKind::PermissionDenied => Probe::Denied,
            // AddrNotAvailable is what an empty namespace returns for an IPv6
            // probe, having no address of that family to source from.
            ErrorKind::NetworkUnreachable
            | ErrorKind::HostUnreachable
            | ErrorKind::AddrNotAvailable => Probe::Unreachable,
            _ => Probe::Open,
        },
        Ok(_) => Probe::Open,
    }
}

/// Whether this process has no route to anywhere but loopback.
///
/// Readable on Linux, which is where namespace isolation lives. Everywhere
/// else this fails closed, which costs nothing: the sandboxes on those
/// platforms deny rather than remove, and a denial never reaches here.
#[cfg(target_os = "linux")]
fn no_route_beyond_loopback() -> bool {
    fn only_loopback(table: &str, interface_column: usize) -> Option<bool> {
        let text = std::fs::read_to_string(table).ok()?;
        // A table listing nothing routes nothing, so an empty one passes.
        Some(text.lines().skip(1).all(|line| {
            line.split_whitespace()
                .nth(interface_column)
                .is_none_or(|interface| interface == "lo")
        }))
    }

    // /proc/net/route names the interface first; /proc/net/ipv6_route last.
    let v4 = only_loopback("/proc/net/route", 0);
    let v6 = std::fs::read_to_string("/proc/net/ipv6_route")
        .ok()
        .map(|text| {
            text.lines().all(|line| {
                line.split_whitespace()
                    .last()
                    .is_none_or(|interface| interface == "lo")
            })
        });

    // Unreadable means unknown, and unknown fails closed.
    matches!((v4, v6), (Some(true), Some(true)))
}

#[cfg(not(target_os = "linux"))]
fn no_route_beyond_loopback() -> bool {
    false
}

/// The network capabilities of this process's AppContainer; `None` when it
/// runs in no AppContainer.
///
/// Read from the process token, which the kernel keeps and no caller can set.
/// Anything that can't be read counts as no AppContainer.
#[cfg(windows)]
fn appcontainer_network() -> Option<AppContainerNetwork> {
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
    use windows_sys::Win32::Security::{
        DeriveCapabilitySidsFromName, EqualSid, GetSidIdentifierAuthority, GetSidSubAuthority,
        GetSidSubAuthorityCount, GetTokenInformation, TokenCapabilities, TokenIsAppContainer, PSID,
        SID_AND_ATTRIBUTES, TOKEN_GROUPS, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    // internetClient, internetClientServer and privateNetworkClientServer:
    // S-1-15-3-1 to S-1-15-3-3.
    fn network_capability(sid: PSID) -> Option<u32> {
        unsafe {
            if (*GetSidIdentifierAuthority(sid)).Value != [0, 0, 0, 0, 0, 15]
                || *GetSidSubAuthorityCount(sid) != 2
                || *GetSidSubAuthority(sid, 0) != 3
            {
                return None;
            }
            let rid = *GetSidSubAuthority(sid, 1);
            (1..=3).contains(&rid).then_some(rid)
        }
    }

    /// Runs `check` on the SIDs [`NET_ALLOW_CAPABILITY`] derives to; none
    /// when they can't be derived.
    fn with_net_allow_sids<T>(check: impl FnOnce(&[PSID]) -> T) -> T {
        let name: Vec<u16> = NET_ALLOW_CAPABILITY.encode_utf16().chain(Some(0)).collect();
        let (mut groups, mut group_count) = (std::ptr::null_mut(), 0);
        let (mut sids, mut count) = (std::ptr::null_mut(), 0);
        let derived = unsafe {
            DeriveCapabilitySidsFromName(
                name.as_ptr(),
                &mut groups,
                &mut group_count,
                &mut sids,
                &mut count,
            )
        };
        let result = check(if derived == 0 || sids.is_null() {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(sids, count as usize) }
        });
        for (array, len) in [(groups, group_count), (sids, count)] {
            if !array.is_null() {
                unsafe {
                    for index in 0..len as usize {
                        LocalFree(*array.add(index));
                    }
                    LocalFree(array.cast());
                }
            }
        }
        result
    }

    let mut token: HANDLE = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let capabilities = (|| {
        let mut is_container: u32 = 0;
        let mut len: u32 = 0;
        let read = unsafe {
            GetTokenInformation(
                token,
                TokenIsAppContainer,
                std::ptr::addr_of_mut!(is_container).cast(),
                std::mem::size_of::<u32>() as u32,
                &mut len,
            )
        };
        if read == 0 || is_container == 0 {
            return None;
        }
        unsafe { GetTokenInformation(token, TokenCapabilities, std::ptr::null_mut(), 0, &mut len) };
        if len == 0 {
            return None;
        }
        // u64s, so the TOKEN_GROUPS header is aligned.
        let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
        let read = unsafe {
            GetTokenInformation(
                token,
                TokenCapabilities,
                buffer.as_mut_ptr().cast(),
                len,
                &mut len,
            )
        };
        if read == 0 {
            return None;
        }
        let groups = buffer.as_ptr().cast::<TOKEN_GROUPS>();
        let capabilities = unsafe {
            std::slice::from_raw_parts(
                std::ptr::addr_of!((*groups).Groups).cast::<SID_AND_ATTRIBUTES>(),
                (*groups).GroupCount as usize,
            )
        };
        Some(AppContainerNetwork {
            capabilities: capabilities
                .iter()
                .filter_map(|capability| network_capability(capability.Sid))
                .collect(),
            net_allow: with_net_allow_sids(|markers| {
                capabilities.iter().any(|capability| {
                    markers
                        .iter()
                        .any(|&marker| unsafe { EqualSid(capability.Sid, marker) } != 0)
                })
            }),
        })
    })();
    unsafe { CloseHandle(token) };
    capabilities
}

#[cfg(not(windows))]
fn appcontainer_network() -> Option<AppContainerNetwork> {
    None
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
            match probe {
                SocketAddr::V4(v4) => {
                    let [a, b, c, _] = v4.ip().octets();
                    assert!(
                        matches!((a, b, c), (192, 0, 2) | (198, 51, 100) | (203, 0, 113)),
                        "{probe} is not an RFC 5737 address"
                    );
                }
                SocketAddr::V6(v6) => {
                    let segments = v6.ip().segments();
                    assert_eq!(
                        (segments[0], segments[1]),
                        (0x2001, 0x0db8),
                        "{probe} is not an RFC 3849 address"
                    );
                }
            }
        }
    }

    #[test]
    fn both_families_are_probed() {
        assert!(PROBES.iter().any(|p| p.is_ipv4()), "no IPv4 probe");
        assert!(
            PROBES.iter().any(|p| p.is_ipv6()),
            "an IPv4-only gate passes a host whose IPv6 is open"
        );
    }

    #[test]
    fn any_open_answer_is_not_confined() {
        let answers = [Probe::Denied, Probe::Open, Probe::Unreachable];
        assert!(!confined_by(answers, || true));
    }

    #[test]
    fn denials_alone_confine() {
        assert!(confined_by([Probe::Denied; 4], || false));
    }

    #[test]
    fn unreachable_confines_only_when_corroborated() {
        let answers = [Probe::Denied, Probe::Unreachable];
        assert!(confined_by(answers, || true));
        assert!(!confined_by(answers, || false));
    }

    #[test]
    fn a_process_outside_an_appcontainer_is_not_one() {
        assert!(appcontainer_network().is_none());
    }

    #[test]
    fn internet_client_counts_only_next_to_the_net_allow_marker() {
        let closed = |capabilities: Vec<u32>, net_allow| {
            closed_to_local_network(Some(AppContainerNetwork {
                capabilities,
                net_allow,
            }))
        };
        assert!(closed(vec![], false));
        assert!(closed(vec![INTERNET_CLIENT], true));
        assert!(!closed(vec![INTERNET_CLIENT], false));
        assert!(!closed(vec![INTERNET_CLIENT, 2], true));
        assert!(!closed(vec![3], true));
        assert!(!closed_to_local_network(None));
    }

    #[test]
    fn unreachable_alone_does_not_confine_off_linux() {
        // On every platform but Linux the routing table is not read, so an
        // unreachable answer can never be corroborated and must fail closed.
        #[cfg(not(target_os = "linux"))]
        assert!(!no_route_beyond_loopback());
    }
}
