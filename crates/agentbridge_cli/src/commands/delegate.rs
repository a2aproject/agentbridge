// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

use agentbridge::adapters::profile::DELEGATE_SESSION_ENV;
use agentbridge::local_registry::LocalAdapterRegistry;
use agentbridge::member_source::{
    find_running_peer_at, has_locator, parse_peer_did, runtime_not_running, resolve_adapter_peer,
    CandidateMember, DirLookupOptions, PeerLookupError,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use sha2::{Digest, Sha256};
use std::time::Duration;
use agentbridge_a2a::{A2ABinding, A2ALocator};
use agentbridge_mas::{
    experiments::LiveA2ATaskAdapterConfig, Epoch, PatternKind, TaskAdapter, TaskEnvelope,
};

/// What selects the agent `delegate` sends as, for a skipped certificate's note.
const AGENT_HINT: &str = " (the agent comes from --agent-id, with POLIS_HUMAN_SEED or POLIS_AGENT_KEY)";

/// Delegate a single task to a remote agentbridge adapter over A2A.
///
/// `--to` is the portable name: a DID (`did:key:…`), a local tool alias,
/// or the SLIM channel (`agntcy/agentbridge/<name>-a2a`). The locator is looked
/// up from the current lease (or DIR): a SLIM node (`slim://host:port`)
/// and/or a unicast URL. `--a2a-url` overrides the locator only.
///
/// `--a2a-url` may be `slim://host:port`, `jsonrpc://host:port`, or a bare
/// `http://` URL plus `--a2a-binding`. A bare `http://` without a binding
/// still means gRPC. Two agents can share one locator.
///
/// Remote `TASK_STATE_AUTH_REQUIRED` is handled by `LiveA2ATaskAdapter`:
/// re-prove the agent DID, optionally escalate (`AGENTBRIDGE_AUTH_REQUIRED_POLICY=ask`),
/// then deny with a reason on timeout or repeat bound.
///
/// Coding-agent adapters authenticate via DID/keys only (`POLIS_AUTH=did`,
/// `POLIS_HUMAN_SEED`, `SLIM_MEMBER_DIDS`) — shared secrets are not supported.
#[allow(clippy::too_many_arguments)]
pub fn run(
    prompt: &str,
    to_agent_id: &str,
    local_agent_id: &str,
    endpoint: &str,
    a2a_url: Option<&str>,
    a2a_binding: Option<A2ABinding>,
    runtime: &str,
    context_id: Option<&str>,
    certificate: Option<std::path::PathBuf>,
    human_key: Option<std::path::PathBuf>,
    timeout: Option<Duration>,
    // Of `--agent-id`, `--endpoint`, `--runtime` and `--timeout`, those given on the
    // command line rather than by the environment or a default.
    given: &[&'static str],
) -> anyhow::Result<()> {
    use agentbridge::human_binding::{self as hb, Choice};
    // In a harness a listener started with onward sends on: the listener
    // sends, as its agent (#187), and decides these flags.
    if let Some((socket, token)) = super::harness_delegate::from_harness_env() {
        let decided: Vec<&str> = given
            .iter()
            .copied()
            .chain(a2a_url.map(|_| "--a2a-url"))
            .chain(a2a_binding.map(|_| "--a2a-binding"))
            .chain(certificate.map(|_| "--binding"))
            .chain(human_key.map(|_| "--human-key"))
            .collect();
        return super::harness_delegate::run_client(
            &socket,
            token,
            prompt,
            to_agent_id,
            context_id,
            &decided,
        );
    }
    // Flags beat the environment. A `--binding` naming another agent is an
    // error; one from the environment is skipped for the key, or for no
    // binding at all (unless AGENTBRIDGE_HUMAN_BINDING_STRICT is on), and
    // that is said here.
    // Checked up front, so a bad key or certificate fails before any lookup.
    // A certificate is read for the agent's DID, so these fail for want of a
    // key too.
    let choice = Choice::from_flags_or_env(certificate.as_deref(), human_key.clone(), local_agent_id)
        .map_err(anyhow::Error::msg)
        .map_err(no_key_hint)?;
    // The note first: it says why a key that fails the check is used at all.
    if let Some(note) = choice.note() {
        eprintln!("[agentbridge] note: {note}{AGENT_HINT}");
    }
    choice
        .check(local_agent_id)
        .map_err(anyhow::Error::msg)
        .map_err(no_key_hint)?;
    let (peer, found) = resolve_delegate_peer(to_agent_id, a2a_url, a2a_binding, runtime)?;
    match found {
        Found::Runtime => eprintln!(
            "[agentbridge] '{}' ({}) was found through dir-runtime {runtime}: its DID and \
             address are what it announced about itself, and nothing checks that the DID \
             answers there yet (agntcy/shadi#504)",
            peer.name, peer.did
        ),
        Found::Directory => eprintln!(
            "[agentbridge] '{}' ({}) was found in the Agent Directory: its DID and address \
             are what the published record claims, its signature isn't checked, and nothing \
             checks that the DID answers there yet (agntcy/shadi#504)",
            peer.name, peer.did
        ),
        Found::Local | Found::Named => {}
    }
    let context_id = delegate_context_id(context_id, &peer.did, |key| std::env::var(key).ok());
    // Chosen again for every attempt, from the flags or else the environment,
    // so a certificate replaced during the lookup above is followed. A choice
    // that differs from the one reported above is reported too.
    let reported = std::sync::Mutex::new(choice.note());
    let binder = hb::flags_or_env_binder(
        certificate,
        human_key,
        local_agent_id.to_string(),
        std::sync::Arc::new(move |note| {
            let mut last = reported.lock().unwrap_or_else(|e| e.into_inner());
            if last.as_deref() == note {
                return;
            }
            match note {
                Some(note) => eprintln!("[agentbridge] note: {note}{AGENT_HINT}"),
                // The flags and the environment don't change while this
                // runs, so the certificate was reissued for this agent.
                None => eprintln!(
                    "[agentbridge] note: the binding certificate now names this agent, so it is attached"
                ),
            }
            *last = note.map(str::to_string);
        }),
    );
    let delivery = deliver(
        &peer,
        prompt,
        local_agent_id,
        endpoint,
        context_id,
        // Nothing vouches for where the named DID listens: only it may answer.
        found.pins_peer_did(),
        binder,
        Sender::Cli,
        timeout,
        |task_id, via| {
            println!(
                "Delegating task {task_id} to '{}' (did={}) via {via}...",
                peer.name, peer.did
            );
        },
    )
    .map_err(no_key_hint)?;
    print_delivery(&peer.name, &delivery);
    Ok(())
}

/// A SLIM send pins the answering peer to its key, which only a `did:key`
/// carries.
fn ensure_pinnable(did: &str) -> anyhow::Result<()> {
    polis_identity::parse_did_key(did).map(|_| ()).map_err(|_| {
        anyhow::anyhow!("{did} isn't a valid did:key, and a SLIM send needs the peer's did:key")
    })
}

/// Under open admission every SLIM send pins the peer, whatever `pin` says.
fn slim_admission_is_open() -> bool {
    agentbridge_transport_slim::auth::slim_admission_from_env().ok()
        == Some(agentbridge_transport_slim::auth::SlimAdmission::Open)
}

/// A send that failed for want of an agent key says how a harness gets one
/// sent: a listener withholds the key from the harness it starts.
fn no_key_hint(err: anyhow::Error) -> anyhow::Error {
    let text = err.to_string();
    if text.contains("POLIS_HUMAN_SEED or POLIS_AGENT_KEY") {
        anyhow::anyhow!(
            "{text}. In a harness an agentbridge listener started, the listener holds the \
             key: it sends for the harness when started with {}=1",
            super::harness_delegate::ENABLE_ENV
        )
    } else {
        err
    }
}

/// Print a reply the way `delegate` always has.
pub(crate) fn print_delivery(peer_name: &str, delivery: &Delivery) {
    match &delivery.response {
        Some(response) => {
            println!("Response from '{peer_name}' ({:.0}ms):", delivery.elapsed_ms);
            println!("{response}");
        }
        None => println!("Task dispatched successfully."),
    }
}

/// A task sent to a peer, and its answer.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Delivery {
    pub task_id: String,
    pub elapsed_ms: f64,
    /// `None`: the peer took the task and sent no reply.
    pub response: Option<String>,
}

/// Who sends a task through [`deliver`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sender {
    /// The `delegate` command: it joins the harness trace it runs in and
    /// records the SLIM node in its own environment.
    Cli,
    /// A listener sending for its harness: its trace and environment are
    /// its own, and the task says it is an onward send, `hops` of them from
    /// `origin`'s task.
    Listener { origin: Option<String>, hops: u64 },
}

/// Send `prompt` to `peer` as `local_agent_id`, in `context_id`, attaching
/// what `binder` gives. `pin` trusts only the peer's DID, under closed
/// admission too (`pin_peer_did`). `announce` gets the task id and the
/// address just before the send. The peer has `timeout` to answer, else the
/// adapter's own wait.
#[allow(clippy::too_many_arguments)]
pub(crate) fn deliver(
    peer: &CandidateMember,
    prompt: &str,
    local_agent_id: &str,
    endpoint: &str,
    context_id: Option<String>,
    pin: bool,
    binder: agentbridge_mas::experiments::Binder,
    sender: Sender,
    timeout: Option<Duration>,
    announce: impl FnOnce(&str, &str),
) -> anyhow::Result<Delivery> {
    let locator = peer.preferred_locator();
    let (slim_node, unicast) = match locator.as_ref() {
        // The endpoint as the peer gave it: its scheme says whether to use TLS.
        Some(loc) if loc.binding == A2ABinding::Slim => (
            peer.slim_endpoint.clone().unwrap_or_else(|| loc.slim_node()),
            None,
        ),
        Some(loc) => (endpoint.to_string(), Some(loc.clone())),
        None => (endpoint.to_string(), None),
    };
    if (pin || slim_admission_is_open()) && unicast.is_none() {
        ensure_pinnable(&peer.did)?;
    }
    if sender == Sender::Cli && unicast.is_none() {
        std::env::set_var("SLIM_ENDPOINT", &slim_node);
    }

    let config = adapter_config(peer, local_agent_id, &slim_node, unicast.as_ref(), pin);
    let adapter = match sender {
        Sender::Cli => super::egress::caller_adapter(config),
        Sender::Listener { origin, hops } => {
            super::egress::live_adapter(config).with_onward(origin, hops)
        }
    };
    let adapter = adapter.with_context_id(context_id).with_binder(binder);
    let adapter = match timeout {
        Some(timeout) => adapter.with_timeout(timeout),
        None => adapter,
    };

    let task_id = uuid::Uuid::new_v4().to_string();
    let via = match locator.as_ref() {
        Some(loc) => loc.display_uri(),
        None => format!("slim://{slim_node}"),
    };
    announce(&task_id, &via);

    let task = TaskEnvelope {
        task_id: task_id.clone(),
        pattern: PatternKind::Development,
        epoch: Epoch(0),
        correlation_id: Some(format!("agentbridge-delegate-{task_id}")),
        body: prompt.as_bytes().to_vec(),
    };
    adapter.dispatch(task).map_err(|e| anyhow::anyhow!("{e}"))?;

    let dispatches = adapter
        .dispatches()
        .map_err(|e| anyhow::anyhow!("failed to read dispatches: {e}"))?;
    let record = dispatches.first();
    Ok(Delivery {
        task_id,
        elapsed_ms: record.map_or(0.0, |r| r.elapsed_ms),
        response: record.map(|r| r.response.clone()),
    })
}

fn adapter_config(
    peer: &CandidateMember,
    local_agent_id: &str,
    slim_node: &str,
    unicast: Option<&A2ALocator>,
    pin: bool,
) -> LiveA2ATaskAdapterConfig {
    LiveA2ATaskAdapterConfig {
        endpoint: slim_node.to_string(),
        agent_id: local_agent_id.to_string(),
        local_name: None,
        peer_agent_id: peer.name.clone(),
        destination: Some(agentbridge::member_source::slim_destination(peer)),
        a2a_url: unicast.map(|l| l.url.clone()),
        a2a_binding: unicast.map(|l| l.binding),
        peer_did: Some(peer.did.clone()),
        pin_peer_did: pin,
    }
}

pub(crate) fn delegate_context_id(
    flag: Option<&str>,
    peer_did: &str,
    env: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    if let Some(flag) = flag {
        let flag = flag.trim();
        return (!flag.is_empty()).then(|| flag.to_string());
    }
    DELEGATE_SESSION_ENV.iter().find_map(|key| {
        let value = env(key)?;
        let value = value.trim();
        (!value.is_empty()).then(|| {
            let mut hash = Sha256::new();
            hash.update(b"agentbridge/delegate-context/v1\0");
            hash.update(peer_did.as_bytes());
            hash.update(b"\0");
            hash.update(key.as_bytes());
            hash.update(b"\0");
            hash.update(value.as_bytes());
            URL_SAFE_NO_PAD.encode(hash.finalize())
        })
    })
}

/// Where a delegate peer was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// A listener on this host, through its lease.
    Local,
    /// A record published in DIR: only someone with DIR access could publish
    /// it, but its signature and DID aren't checked (#504).
    Directory,
    /// A workload dir-runtime reports, as the agent announced itself:
    /// unverified.
    Runtime,
    /// Nothing knows the DID the caller named: the address is the DID's own
    /// SLIM name on the configured node, or the `--a2a-url` given. The send
    /// trusts only that DID (`pin_peer_did`), under closed admission too.
    Named,
}

impl Found {
    fn pins_peer_did(self) -> bool {
        matches!(self, Found::Named)
    }
}


/// Find `to`: a listener on this host (its lease); for a DID, else its
/// published record in DIR, else what dir-runtime reports; for a name, else dir-runtime,
/// else DIR.
pub(crate) fn resolve_delegate_peer(
    to: &str,
    a2a_url_override: Option<&str>,
    a2a_binding: Option<A2ABinding>,
    runtime: &str,
) -> anyhow::Result<(CandidateMember, Found)> {
    let registry = LocalAdapterRegistry::from_env();
    let dir = DirLookupOptions {
        server_addr: std::env::var("DIRECTORY_SERVER")
            .unwrap_or_else(|_| "prod.gateway.ads.outshift.io:443".to_string()),
        gh_token: std::env::var("DIRECTORY_CLIENT_GITHUB_TOKEN").ok(),
        limit: 5,
    };

    let runtime_opts = DirLookupOptions {
        server_addr: runtime.to_string(),
        gh_token: None,
        limit: 0,
    };
    resolve_peer_found(
        to,
        registry.resolve_live(to).map(|r| r.did),
        || {
            // `--a2a-url` picks among several running instances; a bad one
            // is reported when the override is applied.
            let at = a2a_url_override
                .and_then(|raw| A2ALocator::parse_with_hint(raw, a2a_binding).ok());
            find_running_peer_at(to, &runtime_opts, at.as_ref())
        },
        || resolve_adapter_peer(to, &registry, Some(&dir)),
        a2a_url_override,
        a2a_binding,
        runtime,
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

/// [`resolve_peer_found`] without saying where the peer was found.
#[cfg(test)]
fn resolve_peer_with(
    to: &str,
    leased: Result<String, String>,
    running: impl FnOnce() -> Result<Option<CandidateMember>, String>,
    fallback: impl FnOnce() -> Result<CandidateMember, PeerLookupError>,
    a2a_url_override: Option<&str>,
    a2a_binding: Option<A2ABinding>,
    runtime: &str,
) -> Result<CandidateMember, String> {
    resolve_peer_found(
        to,
        leased,
        running,
        fallback,
        a2a_url_override,
        a2a_binding,
        runtime,
    )
    .map(|(peer, _)| peer)
}

/// Pick the peer and say where it was found: a local lease (`leased`: its
/// DID, if one matches); then, for a DID, `fallback` (the lease again, or the
/// published DIR record) before `running` (dir-runtime), and for a name,
/// `running` before `fallback`. Then apply `--a2a-url` / `--a2a-binding`.
/// Several matching instances are an error unless `to` is a DID and
/// `--a2a-url` picks the instance; so is a name that a lease and a running
/// agent with another DID share.
fn resolve_peer_found(
    to: &str,
    leased: Result<String, String>,
    running: impl FnOnce() -> Result<Option<CandidateMember>, String>,
    fallback: impl FnOnce() -> Result<CandidateMember, PeerLookupError>,
    a2a_url_override: Option<&str>,
    a2a_binding: Option<A2ABinding>,
    runtime: &str,
) -> Result<(CandidateMember, Found), String> {
    let is_did = parse_peer_did(to).is_some();
    // dir-runtime's answer, or why there is none to use.
    let ask_runtime = |running: Box<dyn FnOnce() -> Result<Option<CandidateMember>, String> + '_>| {
        match running() {
            Ok(found) => Ok(found),
            Err(e) if agentbridge::local_registry::is_ambiguous(&e) => {
                Err(PeerLookupError::Ambiguous(e))
            }
            // No dir-runtime running is normal (it's optional); report
            // anything else.
            Err(e) if runtime_not_running(&e) => Ok(None),
            Err(e) => {
                eprintln!("[agentbridge] couldn't ask dir-runtime {runtime}: {e}");
                Ok(None)
            }
        }
    };

    let resolved = match leased {
        Err(err) if agentbridge::local_registry::is_ambiguous(&err) => {
            Err(PeerLookupError::Ambiguous(err))
        }
        // A DID: its published record, which took DIR access to publish,
        // before what dir-runtime reports, which anything on the host can.
        // dir-runtime only when DIR answered that it has no such record, never
        // after a failed lookup (gateway down, auth, no dirctl): for a
        // did:key, apply_locator_override then sends to the DID's SLIM name.
        Err(_) if is_did => match fallback() {
            Ok(peer) => Ok((peer, Found::Directory)),
            Err(not_in_dir @ PeerLookupError::NotInDirectory(_)) => {
                match ask_runtime(Box::new(running)) {
                    Ok(Some(peer)) => Ok((peer, Found::Runtime)),
                    Ok(None) => Err(not_in_dir),
                    Err(e) => Err(e),
                }
            }
            Err(e) => Err(e),
        },
        Err(_) => match ask_runtime(Box::new(running)) {
            Ok(Some(peer)) => Ok((peer, Found::Runtime)),
            Ok(None) => fallback().map(|peer| (peer, Found::Directory)),
            Err(e) => Err(e),
        },
        Ok(lease_did) if !is_did => match running() {
            Ok(Some(other)) if other.did != lease_did => Err(PeerLookupError::Ambiguous(format!(
                "ambiguous: '{to}' is a local listener ({lease_did}) and a running agent at \
                 dir-runtime {runtime} ({}). Pass --to <did> to pick one",
                other.did
            ))),
            Err(e) if agentbridge::local_registry::is_ambiguous(&e) => {
                Err(PeerLookupError::Ambiguous(e))
            }
            // One agent, leased here and announced there. The lease wins,
            // unless --a2a-url names the announced listener alone: taking
            // the lease would drop the binding it announced.
            Ok(Some(other)) => fallback().map(|lease| {
                if names_only(&other, &lease, a2a_url_override, a2a_binding) {
                    (other, Found::Runtime)
                } else {
                    (lease, Found::Local)
                }
            }),
            _ => fallback().map(|peer| (peer, Found::Local)),
        },
        Ok(_) => fallback().map(|peer| (peer, Found::Local)),
    };
    // Nothing found, yet a peer: the DID the caller named, at its SLIM name or
    // the --a2a-url given.
    let found = resolved.as_ref().map_or(Found::Named, |(_, found)| *found);
    apply_locator_override(
        to,
        resolved.map(|(peer, _)| peer),
        a2a_url_override,
        a2a_binding,
    )
    .map(|peer| (peer, found))
}

/// `--a2a-url` is `announced`'s locator and not `lease`'s.
///
/// A malformed override is nobody's: `apply_locator_override` reports it.
fn names_only(
    announced: &CandidateMember,
    lease: &CandidateMember,
    a2a_url_override: Option<&str>,
    a2a_binding: Option<A2ABinding>,
) -> bool {
    let Some(Ok(locator)) =
        a2a_url_override.map(|raw| A2ALocator::parse_with_hint(raw, a2a_binding))
    else {
        return false;
    };
    has_locator(announced, &locator) && !has_locator(lease, &locator)
}

fn apply_parsed_locator(peer: &mut CandidateMember, locator: A2ALocator) {
    if locator.binding == A2ABinding::Slim {
        peer.slim_endpoint = Some(locator.slim_node());
        peer.a2a_url = None;
        peer.a2a_binding = None;
    } else {
        peer.a2a_url = Some(locator.url);
        peer.a2a_binding = Some(locator.binding);
    }
}

fn apply_locator_override(
    to: &str,
    resolved: Result<CandidateMember, PeerLookupError>,
    a2a_url_override: Option<&str>,
    a2a_binding: Option<A2ABinding>,
) -> Result<CandidateMember, String> {
    let parsed = a2a_url_override
        .map(|raw| A2ALocator::parse_with_hint(raw, a2a_binding))
        .transpose()?;
    match resolved {
        Ok(mut peer) => {
            if let Some(mut locator) = parsed {
                if has_locator(&peer, &locator) && locator.binding == A2ABinding::Slim {
                    // The peer's own node: keep its endpoint as announced
                    // (scheme included), and go over SLIM.
                    peer.a2a_url = None;
                    peer.a2a_binding = None;
                } else {
                    // A bare http(s) URL defaults to gRPC; when it is the
                    // peer's own URL, keep the binding the peer advertised.
                    // A scheme that names one (`jsonrpc://`) is kept.
                    let bare = a2a_url_override.is_some_and(|raw| {
                        let raw = raw.trim().to_ascii_lowercase();
                        raw.starts_with("http://") || raw.starts_with("https://")
                    });
                    if bare && a2a_binding.is_none() && has_locator(&peer, &locator) {
                        if let Some(binding) = peer.a2a_binding {
                            locator.binding = binding;
                        }
                    }
                    apply_parsed_locator(&mut peer, locator);
                }
            } else if let Some(binding) = a2a_binding {
                if binding.is_unicast() {
                    peer.a2a_binding = Some(binding);
                }
            }
            Ok(peer)
        }
        Err(err) => {
            if let (Some(did), Some(locator)) = (parse_peer_did(to), parsed) {
                let mut peer = CandidateMember {
                    name: did.clone(),
                    did,
                    slim_endpoint: None,
                    a2a_url: None,
                    a2a_binding: None,
                    slim_name: None,
                };
                apply_parsed_locator(&mut peer, locator);
                Ok(peer)
            } else if a2a_url_override.is_some() {
                Err(format!(
                    "{err}. --a2a-url is a locator, not a name. Pass --to did:key:… \
                     (the DID stays valid when the URL changes)"
                ))
            } else if let Some(did) = parse_peer_did(to).filter(|did| {
                polis_identity::parse_did_key(did).is_ok() && err.allows_slim_name_fallback()
            }) {
                // Nothing here knows the DID and the Directory has no record
                // or couldn't be asked, but the listener's SLIM name comes from
                // the DID (agntcy/shadi#563): try the configured node. The send
                // trusts only the DID (Found::Named), so if the Directory would
                // have named another address, it fails rather than reach
                // someone else.
                eprintln!("[agentbridge] {}", slim_name_fallback_note(&did, &err));
                Ok(CandidateMember {
                    name: did.clone(),
                    did,
                    slim_endpoint: None,
                    a2a_url: None,
                    a2a_binding: None,
                    slim_name: None,
                })
            } else {
                Err(err.to_string())
            }
        }
    }
}

/// At most `max` characters of `text` for a terminal, control characters
/// escaped: a lease, a Directory or the harness may have written it.
pub(crate) fn shown(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in text.chars().take(max) {
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

fn slim_name_fallback_note(did: &str, err: &PeerLookupError) -> String {
    let why = match err {
        PeerLookupError::NotInDirectory(_) => {
            return format!(
                "{did} isn't known here or in the Agent Directory; sending to its SLIM name \
                 on the configured endpoint"
            )
        }
        other => match shown(other.message().trim(), 300).as_str() {
            "" => String::new(),
            reason => format!(" ({reason})"),
        },
    };
    format!(
        "couldn't ask the Agent Directory about {did}{why}; sending to its SLIM name on the \
         configured endpoint"
    )
}

#[cfg(test)]
mod tests {
    use super::super::AdmissionEnv;
    use super::*;

    fn not_in_directory(did: &str) -> PeerLookupError {
        PeerLookupError::NotInDirectory(format!(
            "DID {did} was not found locally or in the Agent Directory"
        ))
    }

    #[test]
    fn explicit_context_including_empty_overrides_session_env() {
        let env = |_: &str| Some("inherited".to_string());
        assert_eq!(
            delegate_context_id(Some("flag"), "did:key:peer", env).as_deref(),
            Some("flag")
        );
        assert_eq!(delegate_context_id(Some(" "), "did:key:peer", env), None);
        assert_eq!(delegate_context_id(None, "did:key:peer", |_| None), None);
    }

    #[test]
    fn default_context_is_peer_specific_and_prefers_the_codex_thread_to_its_session() {
        let env = |vars: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                vars.iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, value)| value.to_string())
            }
        };
        let thread = env(&[("CODEX_THREAD_ID", "thread")]);
        let context = delegate_context_id(None, "did:key:peer", thread).unwrap();
        let both = env(&[
            ("IOC_SESSION_ID", " "),
            ("CODEX_THREAD_ID", "thread"),
            ("CODEX_SESSION_ID", "root"),
        ]);
        assert_eq!(
            delegate_context_id(None, "did:key:peer", both).as_deref(),
            Some(context.as_str())
        );
        assert_ne!(context, "thread");
        assert_ne!(
            delegate_context_id(None, "did:key:other", thread).as_deref(),
            Some(context.as_str())
        );
        for key in ["IOC_SESSION_ID", "CLAUDE_CODE_SESSION_ID", "CODEX_SESSION_ID"] {
            assert!(delegate_context_id(None, "did:key:peer", |k| {
                (k == key).then(|| "id".to_string())
            })
            .is_some());
        }
    }

    fn instance(port: u16) -> CandidateMember {
        CandidateMember {
            name: "copilot".to_string(),
            did: "did:key:zTwice".to_string(),
            slim_endpoint: None,
            a2a_url: Some(format!("http://127.0.0.1:{port}")),
            a2a_binding: Some(A2ABinding::HttpJson),
            slim_name: None,
        }
    }

    #[test]
    fn a_locator_picks_one_of_several_local_instances_of_a_did() {
        let ambiguous = || Err("ambiguous: 2 live adapters match".to_string());
        let resolve = |to: &str, url: Option<&str>| {
            resolve_peer_with(
                to,
                ambiguous(),
                || panic!("a local match doesn't ask dir-runtime"),
                || panic!("nor fall back"),
                url,
                Some(A2ABinding::HttpJson),
                "localhost:8888",
            )
        };

        let picked = resolve("did:key:zTwice", Some("http://127.0.0.1:2")).unwrap();
        assert_eq!(picked.did, "did:key:zTwice");
        assert_eq!(picked.a2a_url.as_deref(), Some("http://127.0.0.1:2"));
        assert!(resolve("did:key:zTwice", None)
            .unwrap_err()
            .contains("ambiguous"));
        assert!(resolve("copilot", Some("http://127.0.0.1:2"))
            .unwrap_err()
            .contains("ambiguous"));
    }

    #[test]
    fn a_name_shared_by_a_lease_and_another_running_agent_is_ambiguous() {
        let resolve = |running_did: &'static str| {
            resolve_peer_with(
                "copilot",
                Ok("did:key:zLease".to_string()),
                move || {
                    Ok(Some(CandidateMember {
                        did: running_did.to_string(),
                        ..instance(1)
                    }))
                },
                || Ok(instance(2)),
                None,
                None,
                "localhost:8888",
            )
        };

        let err = resolve("did:key:zOther").unwrap_err();
        assert!(err.contains("ambiguous"), "{err}");
        assert!(err.contains("did:key:zLease") && err.contains("did:key:zOther"), "{err}");
        assert!(resolve("did:key:zLease").is_ok(), "the same agent, announced");
    }

    /// The bug this guards: the lease won even when `--a2a-url` named the
    /// announced listener, and `A2ABinding`'s `#[default]` is `Grpc`, so the
    /// dropped binding failed silently rather than loudly.
    #[test]
    fn an_a2a_url_naming_only_the_announced_instance_keeps_its_binding() {
        let resolve = |at: Option<&str>| {
            resolve_peer_found(
                "copilot",
                Ok("did:key:zTwice".to_string()),
                || Ok(Some(instance(3))),
                || Ok(instance(2)),
                at,
                None,
                "localhost:8888",
            )
            .unwrap()
        };

        let (peer, found) = resolve(Some("http://127.0.0.1:3"));
        assert_eq!(found, Found::Runtime);
        assert_eq!(peer.a2a_url.as_deref(), Some("http://127.0.0.1:3"));
        assert_eq!(peer.a2a_binding, Some(A2ABinding::HttpJson));

        // Without the override the lease still wins.
        let (peer, found) = resolve(None);
        assert_eq!(found, Found::Local);
        assert_eq!(peer.a2a_url.as_deref(), Some("http://127.0.0.1:2"));
    }

    #[test]
    fn a_name_containing_ambiguous_is_still_asked_of_dir_runtime() {
        let (peer, found) = resolve_peer_found(
            "ambiguous-reviewer",
            Err("no live adapter matching 'ambiguous-reviewer'".to_string()),
            || Ok(Some(instance(3))),
            || panic!("dir-runtime knows the name, so DIR isn't asked"),
            None,
            None,
            "localhost:8888",
        )
        .unwrap();
        assert_eq!(found, Found::Runtime);
        assert_eq!(peer.a2a_url.as_deref(), Some("http://127.0.0.1:3"));
    }

    #[test]
    fn a_did_is_taken_from_its_published_record_before_dir_runtime() {
        let (peer, found) = resolve_peer_found(
            "did:key:zTwice",
            Err("no live adapter".to_string()),
            || panic!("DIR knows the DID, so dir-runtime isn't asked"),
            || Ok(instance(7)),
            None,
            None,
            "localhost:8888",
        )
        .unwrap();
        assert_eq!(found, Found::Directory);
        assert_eq!(peer.a2a_url.as_deref(), Some("http://127.0.0.1:7"));

        let (_, found) = resolve_peer_found(
            "did:key:zTwice",
            Err("no live adapter".to_string()),
            || Ok(Some(instance(1))),
            || Err(not_in_directory("did:key:zTwice")),
            None,
            None,
            "localhost:8888",
        )
        .unwrap();
        assert_eq!(found, Found::Runtime, "only dir-runtime has it: unverified");
    }

    #[test]
    fn a_name_found_through_dir_runtime_is_marked_unverified() {
        let (_, found) = resolve_peer_found(
            "copilot",
            Err("no live adapter".to_string()),
            || Ok(Some(instance(1))),
            || panic!("found in dir-runtime"),
            None,
            None,
            "localhost:8888",
        )
        .unwrap();
        assert_eq!(found, Found::Runtime);
    }

    #[test]
    fn a_locator_picks_one_of_several_running_instances_of_a_did() {
        let resolve = |to: &str, url: Option<&str>| {
            resolve_peer_with(
                to,
                Err("no live adapter".to_string()),
                || Err("ambiguous: 2 running agents match".to_string()),
                || Err(not_in_directory("did:key:zTwice")),
                url,
                Some(A2ABinding::HttpJson),
                "localhost:8888",
            )
        };

        let picked = resolve("did:key:zTwice", Some("http://127.0.0.1:2")).unwrap();
        assert_eq!(picked.a2a_url.as_deref(), Some("http://127.0.0.1:2"));
        assert!(resolve("did:key:zTwice", None)
            .unwrap_err()
            .contains("ambiguous"));
    }

    #[test]
    fn a_running_instance_picked_by_its_locator_keeps_its_name_and_binding() {
        let slim = CandidateMember {
            name: "codex".to_string(),
            did: "did:key:zTwice".to_string(),
            slim_endpoint: Some("https://node-b:47357".to_string()),
            a2a_url: None,
            a2a_binding: None,
            slim_name: None,
        };
        let (peer, found) = resolve_peer_found(
            "did:key:zTwice",
            Err("no live adapter".to_string()),
            || Ok(Some(slim.clone())),
            || Err(not_in_directory("did:key:zTwice")),
            Some("slim://node-b:47357"),
            None,
            "localhost:8888",
        )
        .unwrap();
        assert_eq!(peer.name, "codex");
        assert_eq!(peer.slim_endpoint.as_deref(), Some("https://node-b:47357"));
        assert_eq!(found, Found::Runtime);

        // A bare URL keeps the binding the instance advertised.
        let peer = resolve_peer_with(
            "did:key:zTwice",
            Err("no live adapter".to_string()),
            || Ok(Some(instance(2))),
            || Err(not_in_directory("did:key:zTwice")),
            Some("http://127.0.0.1:2"),
            None,
            "localhost:8888",
        )
        .unwrap();
        assert_eq!(peer.name, "copilot");
        assert_eq!(peer.a2a_binding, Some(A2ABinding::HttpJson));
    }

    #[test]
    fn a_did_nothing_knows_goes_to_its_slim_name_on_the_configured_endpoint() {
        let did = peer_did();
        let peer = resolve_peer_with(
            &did,
            Err("no live adapter".to_string()),
            || Ok(None),
            || Err(not_in_directory(&did)),
            None,
            None,
            "localhost:8888",
        )
        .unwrap();
        assert_eq!(peer.did, did);
        assert_eq!(peer.preferred_locator(), None);
        assert_eq!(
            agentbridge::member_source::slim_destination(&peer),
            format!("agntcy/agentbridge/{}-a2a", did.trim_start_matches("did:key:"))
        );

        // A did:key that doesn't parse has no SLIM name worth trying: it fails
        // with the lookup's own message, and nothing says it is being sent to.
        let err = resolve_peer_with(
            "did:key:zTypo",
            Err("no live adapter".to_string()),
            || Ok(None),
            || Err(not_in_directory("did:key:zTypo")),
            None,
            None,
            "localhost:8888",
        )
        .unwrap_err();
        assert!(err.contains("was not found"), "{err}");

        // Only a did:key has a SLIM name to try.
        let err = resolve_peer_with(
            "did:web:example.com",
            Err("no live adapter".to_string()),
            || Ok(None),
            || Err(not_in_directory("did:web:example.com")),
            None,
            None,
            "localhost:8888",
        )
        .unwrap_err();
        assert!(err.contains("not found"), "{err}");
    }

    #[test]
    fn a_failed_directory_lookup_goes_to_the_slim_name_not_dir_runtime() {
        for failure in [
            "dirctl not found in PATH\n",
            "Error: failed to search CIDs: failed to create search CIDs stream: rpc error: \
             code = Unavailable desc = name resolver error: produced zero addresses",
        ] {
            let did = peer_did();
            let (peer, found) = resolve_peer_found(
                &did,
                Err("no live adapter".to_string()),
                || panic!("dir-runtime must not be asked after a failed Directory lookup"),
                || Err(PeerLookupError::CouldNotAsk(failure.to_string())),
                None,
                None,
                "localhost:8888",
            )
            .unwrap();
            assert_eq!(found, Found::Named, "{failure}");
            assert_eq!(peer.did, did);
            assert_eq!(peer.preferred_locator(), None, "{failure}");
            assert_eq!(
                agentbridge::member_source::slim_destination(&peer),
                format!("agntcy/agentbridge/{}-a2a", did.trim_start_matches("did:key:"))
            );
        }
    }

    #[test]
    fn a_send_without_a_key_says_how_a_harness_gets_one_sent() {
        let err = no_key_hint(anyhow::anyhow!(
            "auth configuration error: POLIS_AUTH=did requires POLIS_HUMAN_SEED or POLIS_AGENT_KEY"
        ))
        .to_string();
        assert!(err.starts_with("auth configuration error"), "{err}");
        assert!(err.contains("AGENTBRIDGE_HARNESS_DELEGATE=1"), "{err}");
        let other = no_key_hint(anyhow::anyhow!("connection refused")).to_string();
        assert_eq!(other, "connection refused");
    }

    /// A binding certificate is read for the sending agent's DID before
    /// anything is sent, so a harness without the key is told there too how
    /// its listener sends for it.
    #[test]
    fn a_binding_read_without_a_key_says_how_a_harness_gets_one_sent() {
        let _lock = super::super::test_env_lock();
        let dir = tempfile::tempdir().unwrap();
        let human = polis_identity::AgentIdentity::from_signing_key_bytes(&[7; 32]);
        let agent = polis_identity::AgentIdentity::from_signing_key_bytes(&[8; 32]);
        let cert =
            polis_identity::issue_binding(&human, &agent.did(), "claude-code", u64::MAX).unwrap();
        let path = dir.path().join("binding");
        std::fs::write(&path, cert).unwrap();
        let vars: [(&str, Option<&std::ffi::OsStr>); 6] = [
            ("AGENTBRIDGE_DELEGATE_SOCKET", None),
            ("POLIS_HUMAN_SEED", None),
            ("POLIS_AGENT_KEY", None),
            ("AGENTBRIDGE_HUMAN_KEY", None),
            ("AGENTBRIDGE_HUMAN_BINDING_STRICT", None),
            ("AGENTBRIDGE_HUMAN_BINDING", Some(path.as_os_str())),
        ];
        let prev: Vec<_> = vars.iter().map(|(key, _)| (*key, std::env::var_os(key))).collect();
        let put = |key: &str, value: Option<&std::ffi::OsStr>| match value {
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        };
        for (key, value) in vars {
            put(key, value);
        }
        let peer = peer_did();
        let result = run(
            "hello",
            &peer,
            "claude-code",
            "127.0.0.1:1",
            None,
            None,
            "localhost:8888",
            None,
            None,
            None,
            Some(Duration::from_secs(60)),
            &[],
        );
        for (key, value) in prev {
            put(key, value.as_deref());
        }
        let err = result.unwrap_err().to_string();
        assert!(err.contains("POLIS_HUMAN_SEED or POLIS_AGENT_KEY"), "{err}");
        assert!(err.contains("AGENTBRIDGE_HARNESS_DELEGATE=1"), "{err}");
    }

    #[test]
    fn a_did_without_a_slim_name_stays_an_error_after_a_failed_lookup() {
        let err = resolve_peer_with(
            "did:web:example.com",
            Err("no live adapter".to_string()),
            || panic!("dir-runtime must not be asked after a failed Directory lookup"),
            || Err(PeerLookupError::CouldNotAsk("dirctl not found in PATH".to_string())),
            None,
            None,
            "localhost:8888",
        )
        .unwrap_err();
        assert!(err.contains("dirctl not found"), "{err}");
    }

    #[test]
    fn unreadable_directory_records_stay_an_error() {
        let err = resolve_peer_with(
            "did:key:zTwice",
            Err("no live adapter".to_string()),
            || panic!("dir-runtime must not be asked about an unreadable Directory record"),
            || {
                Err(PeerLookupError::Unreadable(
                    "1 Agent Directory record(s) by DID did:key:zTwice could not be read as an \
                     A2A agent (see above)"
                        .to_string(),
                ))
            },
            None,
            None,
            "localhost:8888",
        )
        .unwrap_err();
        assert!(err.contains("could not be read"), "{err}");
    }

    #[test]
    fn a_scheme_naming_a_binding_is_kept_for_a_peers_own_url() {
        let peer = resolve_peer_with(
            "did:key:zTwice",
            Err("no live adapter".to_string()),
            || Ok(Some(instance(2))),
            || Err(not_in_directory("did:key:zTwice")),
            Some("jsonrpc://127.0.0.1:2"),
            None,
            "localhost:8888",
        )
        .unwrap();
        assert_eq!(peer.a2a_binding, Some(A2ABinding::Jsonrpc));
    }

    #[test]
    fn a_running_agent_is_used_when_no_lease_matches() {
        let peer = resolve_peer_with(
            "copilot",
            Err("no live adapter".to_string()),
            || Ok(Some(instance(1))),
            || panic!("found in dir-runtime"),
            None,
            None,
            "localhost:8888",
        )
        .unwrap();
        assert_eq!(peer.a2a_url.as_deref(), Some("http://127.0.0.1:1"));
    }

    #[test]
    fn locator_override_keeps_did_as_the_name() {
        let peer = apply_locator_override(
            "did:key:zMoved",
            Err(PeerLookupError::Other("not on this host".to_string())),
            Some("http://127.0.0.1:50052"),
            None,
        )
        .expect("DID plus locator override");
        assert_eq!(peer.did, "did:key:zMoved");
        assert_eq!(peer.a2a_url.as_deref(), Some("http://127.0.0.1:50052"));
        assert_eq!(peer.a2a_binding, Some(A2ABinding::Grpc));
    }

    #[test]
    fn url_override_without_did_is_rejected() {
        let err = apply_locator_override(
            "copilot",
            Err(PeerLookupError::Other("no live adapter named 'copilot'".to_string())),
            Some("http://127.0.0.1:9"),
            None,
        )
        .expect_err("name plus URL is not an identity");
        assert!(err.contains("locator"), "{err}");
        assert!(err.contains("did:key"), "{err}");
    }

    #[test]
    fn locator_override_refreshes_url_on_resolved_did() {
        let peer = apply_locator_override(
            "did:key:zSame",
            Ok(CandidateMember {
                name: "copilot".to_string(),
                did: "did:key:zSame".to_string(),
                slim_endpoint: None,
                a2a_url: Some("http://127.0.0.1:50051".to_string()),
                a2a_binding: Some(A2ABinding::Grpc),
                slim_name: None,
            }),
            Some("http://10.0.0.8:50051"),
            None,
        )
        .expect("refresh locator");
        assert_eq!(peer.did, "did:key:zSame");
        assert_eq!(peer.name, "copilot");
        assert_eq!(peer.a2a_url.as_deref(), Some("http://10.0.0.8:50051"));
        assert_eq!(peer.a2a_binding, Some(A2ABinding::Grpc));
    }

    #[test]
    fn locator_override_none_keeps_resolved_url() {
        let peer = apply_locator_override(
            "did:key:zSame",
            Ok(CandidateMember {
                name: "copilot".to_string(),
                did: "did:key:zSame".to_string(),
                slim_endpoint: None,
                a2a_url: Some("http://127.0.0.1:50051".to_string()),
                a2a_binding: Some(A2ABinding::Grpc),
                slim_name: None,
            }),
            None,
            None,
        )
        .expect("keep locator");
        assert_eq!(peer.a2a_url.as_deref(), Some("http://127.0.0.1:50051"));
        assert_eq!(peer.did, "did:key:zSame");
    }

    #[test]
    fn locator_override_parses_jsonrpc_uri() {
        let peer = apply_locator_override(
            "did:key:zJson",
            Err(PeerLookupError::Other("not on this host".to_string())),
            Some("jsonrpc://127.0.0.1:8080"),
            None,
        )
        .expect("jsonrpc locator");
        assert_eq!(peer.did, "did:key:zJson");
        assert_eq!(peer.a2a_url.as_deref(), Some("http://127.0.0.1:8080"));
        assert_eq!(peer.a2a_binding, Some(A2ABinding::Jsonrpc));
        assert_eq!(
            peer.unicast_locator().unwrap().display_uri(),
            "jsonrpc://127.0.0.1:8080"
        );
    }

    #[test]
    fn locator_override_hint_binds_bare_http() {
        let peer = apply_locator_override(
            "did:key:zRest",
            Ok(CandidateMember {
                name: "codex".to_string(),
                did: "did:key:zRest".to_string(),
                slim_endpoint: None,
                a2a_url: Some("http://127.0.0.1:50051".to_string()),
                a2a_binding: Some(A2ABinding::Grpc),
                slim_name: None,
            }),
            Some("http://127.0.0.1:8080"),
            Some(A2ABinding::HttpJson),
        )
        .expect("hint");
        assert_eq!(peer.a2a_binding, Some(A2ABinding::HttpJson));
        assert_eq!(peer.a2a_url.as_deref(), Some("http://127.0.0.1:8080"));
    }

    #[test]
    fn locator_override_parses_slim_node() {
        let peer = apply_locator_override(
            "did:key:zSlim",
            Err(PeerLookupError::Other("not on this host".to_string())),
            Some("slim://127.0.0.1:47357/agntcy/agentbridge/copilot-a2a"),
            None,
        )
        .expect("slim locator");
        assert_eq!(peer.did, "did:key:zSlim");
        assert_eq!(peer.slim_endpoint.as_deref(), Some("127.0.0.1:47357"));
        assert_eq!(peer.a2a_url, None);
        assert_eq!(
            peer.preferred_locator().unwrap().display_uri(),
            "slim://127.0.0.1:47357"
        );
    }

    #[test]
    fn a_lookup_failure_that_is_not_a_failed_ask_is_not_hidden_by_the_slim_name() {
        let err = resolve_peer_with(
            "did:key:zTwice",
            Err("no live adapter".to_string()),
            || panic!("dir-runtime must not be asked after a failed Directory lookup"),
            || {
                Err(PeerLookupError::Other(
                    "the record's signature check failed".to_string(),
                ))
            },
            None,
            None,
            "localhost:8888",
        )
        .unwrap_err();
        assert_eq!(err, "the record's signature check failed");
    }

    #[test]
    fn a_failed_ask_is_reported_with_its_reason_only_when_it_has_one() {
        let did = "did:key:zTwice";
        let asked = |reason: &str| {
            slim_name_fallback_note(did, &PeerLookupError::CouldNotAsk(reason.to_string()))
        };
        assert_eq!(
            asked("dirctl not found in PATH\n"),
            "couldn't ask the Agent Directory about did:key:zTwice (dirctl not found in PATH); \
             sending to its SLIM name on the configured endpoint"
        );
        for silent in ["", " \n"] {
            let note = asked(silent);
            assert!(!note.contains("()"), "{note}");
            assert_eq!(
                note,
                "couldn't ask the Agent Directory about did:key:zTwice; sending to its SLIM \
                 name on the configured endpoint"
            );
        }
        let missing = slim_name_fallback_note(did, &not_in_directory(did));
        assert!(missing.contains("isn't known here or in the Agent Directory"), "{missing}");
    }

    /// dirctl's stderr is the Directory's to write: its control characters are
    /// escaped and a long one is cut.
    #[test]
    fn the_reason_a_directory_gave_is_escaped_and_capped() {
        let did = "did:key:zTwice";
        let note = slim_name_fallback_note(
            did,
            &PeerLookupError::CouldNotAsk("down\n\u{1b}]0;x\u{7}".to_string()),
        );
        assert!(note.contains("(down\\n\\u{1b}]0;x\\u{7})"), "{note}");
        assert!(!note.contains('\u{1b}') && !note.contains('\n'), "{note:?}");
        let long = slim_name_fallback_note(did, &PeerLookupError::CouldNotAsk("x".repeat(5000)));
        assert!(long.len() < 500, "{}", long.len());
    }

    #[test]
    fn only_a_peer_nothing_vouches_for_is_pinned() {
        let found = |to: &str,
                     leased: Result<String, String>,
                     running: Option<CandidateMember>,
                     fallback: Result<CandidateMember, PeerLookupError>,
                     url: Option<&str>| {
            resolve_peer_found(
                to,
                leased,
                move || Ok(running),
                move || fallback,
                url,
                None,
                "localhost:8888",
            )
            .unwrap()
            .1
        };
        let slim_url = Some("slim://127.0.0.1:47357/agntcy/agentbridge/copilot-a2a");
        let nothing = |did: &str| not_in_directory(did);

        let lease = found(
            "did:key:zTwice",
            Ok("did:key:zTwice".to_string()),
            None,
            Ok(instance(1)),
            None,
        );
        let directory = found(
            "did:key:zTwice",
            Err("no live adapter".to_string()),
            None,
            Ok(instance(1)),
            None,
        );
        let runtime = found(
            "did:key:zTwice",
            Err("no live adapter".to_string()),
            Some(instance(1)),
            Err(nothing("did:key:zTwice")),
            None,
        );
        let did = peer_did();
        let named = found(
            &did,
            Err("no live adapter".to_string()),
            None,
            Err(nothing(&did)),
            None,
        );
        let named_with_url = found(
            "did:key:zTwice",
            Err("no live adapter".to_string()),
            None,
            Err(nothing("did:key:zTwice")),
            slim_url,
        );
        let named_without_slim_name = found(
            "did:web:example.com",
            Err("no live adapter".to_string()),
            None,
            Err(nothing("did:web:example.com")),
            slim_url,
        );
        assert_eq!(
            [lease, directory, runtime, named, named_with_url, named_without_slim_name],
            [
                Found::Local,
                Found::Directory,
                Found::Runtime,
                Found::Named,
                Found::Named,
                Found::Named
            ]
        );
        assert_eq!(
            [lease, directory, runtime, named, named_with_url, named_without_slim_name]
                .map(Found::pins_peer_did),
            [false, false, false, true, true, true]
        );
    }

    fn peer_did() -> String {
        polis_identity::AgentIdentity::derive(b"human", "peer")
            .unwrap()
            .did()
    }

    fn peer_at(did: &str, slim: Option<&str>, url: Option<&str>) -> CandidateMember {
        CandidateMember {
            name: did.to_string(),
            did: did.to_string(),
            slim_endpoint: slim.map(str::to_string),
            a2a_url: url.map(str::to_string),
            a2a_binding: url.map(|_| A2ABinding::Jsonrpc),
            slim_name: None,
        }
    }

    /// Sets variables for a test and puts them back, whatever the test does.
    struct ScopedVars(Vec<(&'static str, Option<std::ffi::OsString>)>);

    impl ScopedVars {
        fn set(vars: &[(&'static str, Option<&str>)]) -> Self {
            let prev = vars.iter().map(|(k, _)| (*k, std::env::var_os(k))).collect();
            for (key, value) in vars {
                match value {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
            Self(prev)
        }
    }

    impl Drop for ScopedVars {
        fn drop(&mut self) {
            for (key, value) in self.0.drain(..) {
                match value {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
    }

    /// No agent key and no Directory, so a send that passes the checks before
    /// it fails at once, on the key.
    fn no_key_no_directory() -> ScopedVars {
        ScopedVars::set(&[
            ("POLIS_HUMAN_SEED", None),
            ("POLIS_AGENT_KEY", None),
            ("AGENTBRIDGE_DELEGATE_SOCKET", None),
            ("AGENTBRIDGE_HUMAN_KEY", None),
            ("AGENTBRIDGE_HUMAN_BINDING", None),
            ("AGENTBRIDGE_HUMAN_BINDING_STRICT", None),
            ("AGENTBRIDGE_DIRCTL_BINARY", Some("/nonexistent/agentbridge_test_dirctl")),
        ])
    }

    /// What `deliver` says to `peer`, and whether it got as far as announcing
    /// the send.
    fn sent_to(peer: &CandidateMember, pin: bool) -> (String, bool) {
        let binder = agentbridge::human_binding::flags_or_env_binder(
            None,
            None,
            "claude-code".to_string(),
            std::sync::Arc::new(|_| {}),
        );
        let announced = std::cell::Cell::new(false);
        let err = deliver(
            peer,
            "hello",
            "claude-code",
            "127.0.0.1:1",
            None,
            pin,
            binder,
            Sender::Listener {
                origin: None,
                hops: 0,
            },
            Some(Duration::from_secs(1)),
            |_, _| announced.set(true),
        )
        .unwrap_err()
        .to_string();
        (err, announced.get())
    }

    const NOT_A_KEY: &str = "isn't a valid did:key";

    /// Only a `did:key` has a key a SLIM send can pin the peer to.
    #[test]
    fn a_slim_send_to_a_did_that_is_not_a_did_key_is_refused_before_anything_is_sent() {
        let _admission = AdmissionEnv::closed("");
        let _env = no_key_no_directory();
        assert!(ensure_pinnable(&peer_did()).is_ok());
        let err = ensure_pinnable("did:web:example.com").unwrap_err().to_string();
        assert_eq!(
            err,
            "did:web:example.com isn't a valid did:key, and a SLIM send needs the peer's did:key"
        );

        let web = peer_at("did:web:example.com", Some("127.0.0.1:1"), None);
        let (err, announced) = sent_to(&web, true);
        assert!(err.contains(NOT_A_KEY), "{err}");
        assert!(!announced, "nothing is announced for a send that is refused");
        let malformed = peer_at("did:key:zNotAKey", Some("127.0.0.1:1"), None);
        let (err, announced) = sent_to(&malformed, true);
        assert!(err.contains(NOT_A_KEY) && !announced, "{err}");

        // A valid did:key, and a peer not pinned under closed admission,
        // get as far as the key.
        let (err, announced) = sent_to(&peer_at(&peer_did(), Some("127.0.0.1:1"), None), true);
        assert!(!err.contains(NOT_A_KEY) && announced, "{err}");
        let (err, announced) = sent_to(&web, false);
        assert!(!err.contains(NOT_A_KEY) && announced, "{err}");
    }

    /// Open admission pins every SLIM send to the peer's key, so a `did:web`
    /// that a lease or a Directory record names (not pinned by `run`) is refused
    /// before the connection too, not after it.
    #[test]
    fn under_open_admission_every_slim_send_needs_a_did_key() {
        let _admission = AdmissionEnv::open();
        let _env = no_key_no_directory();
        let web = peer_at("did:web:example.com", Some("127.0.0.1:1"), None);
        let (err, announced) = sent_to(&web, false);
        assert!(err.contains(NOT_A_KEY) && !announced, "{err}");
        let (err, announced) = sent_to(&peer_at(&peer_did(), Some("127.0.0.1:1"), None), false);
        assert!(!err.contains(NOT_A_KEY) && announced, "{err}");
    }

    /// A unicast peer isn't sent over SLIM, so its DID needs no key to pin to.
    #[test]
    fn a_did_web_peer_at_a_unicast_address_is_sent_to() {
        let _admission = AdmissionEnv::closed("");
        let _env = no_key_no_directory();
        let web = peer_at("did:web:example.com", None, Some("http://127.0.0.1:1"));
        for pin in [true, false] {
            let (err, announced) = sent_to(&web, pin);
            assert!(!err.contains(NOT_A_KEY) && announced, "pin={pin}: {err}");
        }
    }

    #[test]
    fn the_pin_reaches_the_adapter() {
        let peer = peer_at(&peer_did(), Some("127.0.0.1:1"), None);
        assert!(adapter_config(&peer, "claude-code", "127.0.0.1:1", None, true).pin_peer_did);
        assert!(!adapter_config(&peer, "claude-code", "127.0.0.1:1", None, false).pin_peer_did);
        let url = A2ALocator::new(A2ABinding::Jsonrpc, "http://127.0.0.1:2");
        let config = adapter_config(&peer, "claude-code", "127.0.0.1:1", Some(&url), true);
        assert_eq!(config.a2a_url.as_deref(), Some("http://127.0.0.1:2"));
        assert_eq!(config.a2a_binding, Some(A2ABinding::Jsonrpc));
    }

    /// `run` pins the DID a caller names with nothing to vouch for its address
    /// ([`Found::Named`]): a `did:web` at a SLIM address is refused as such.
    #[test]
    fn run_pins_a_named_did_and_nothing_else() {
        let _admission = AdmissionEnv::closed("");
        let _env = no_key_no_directory();
        let err = run(
            "hello",
            "did:web:example.com",
            "claude-code",
            "127.0.0.1:1",
            Some("slim://127.0.0.1:1"),
            None,
            "localhost:8888",
            None,
            None,
            None,
            Some(Duration::from_secs(60)),
            &[],
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains(NOT_A_KEY), "{err}");
    }
}
