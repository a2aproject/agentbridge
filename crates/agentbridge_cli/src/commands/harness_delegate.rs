// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! Onward sends for the harness a listener started (#187).
//!
//! A listener withholds the agent's key from the harness it starts, so the
//! harness can't sign a task of its own. With `AGENTBRIDGE_HARNESS_DELEGATE`
//! on, the listener opens a Unix socket for each task it runs a harness for
//! and passes its path and a token in the harness's environment. An
//! `agentbridge delegate` run by the harness then asks the listener, which
//! sends the task signed as its agent, over SLIM and pinned to the peer's
//! DID, to a peer `AGENTBRIDGE_HARNESS_DELEGATE_PEERS` allows. It logs the
//! send with the inbound task and hands the reply back. The socket goes away
//! when the task ends, and a request that arrives after that is refused.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use agentbridge::adapters::profile::{
    DELEGATE_SESSION_ENV, LISTENER_DELEGATE_SOCKET_ENV, LISTENER_DELEGATE_TOKEN_ENV,
};
use agentbridge::local_registry::LocalAdapterRegistry;
use agentbridge::member_source::{parse_peer_did, CandidateMember};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::delegate::{self, Delivery, Sender};

/// Turns onward sends for the harness on (`1` or `true`).
pub(crate) const ENABLE_ENV: &str = "AGENTBRIDGE_HARNESS_DELEGATE";
/// The DIDs the listener sends to for its harness, comma-separated.
/// `SLIM_MEMBER_DIDS` when unset or blank.
pub(crate) const PEERS_ENV: &str = "AGENTBRIDGE_HARNESS_DELEGATE_PEERS";
/// Longest request a harness may send.
#[cfg(unix)]
const MAX_REQUEST_BYTES: u64 = 4 << 20;
/// How long a harness has to send its request, and to read the answer.
#[cfg(unix)]
const IO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// How often the accept loop looks whether the task has ended.
#[cfg(unix)]
const ACCEPT_POLL: std::time::Duration = std::time::Duration::from_millis(25);
/// Onward sends one task may have under way at once.
const MAX_IN_FLIGHT: usize = 8;
/// Connections one task's socket serves at once, sends or not; more are
/// closed unanswered.
#[cfg(unix)]
const MAX_CONNECTIONS: usize = 16;
/// The dir-runtime peers are looked up in, as `delegate --runtime` defaults to.
const RUNTIME: &str = "localhost:8888";
/// Longest socket path the platforms take (`sun_path` is 104 bytes on macOS).
#[cfg(unix)]
const MAX_SOCKET_PATH: usize = 100;

/// What the harness asks the listener to send.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Request {
    pub token: String,
    pub to: String,
    pub prompt: String,
    /// `--context-id`, if the harness gave one (empty: an independent task).
    #[serde(default)]
    pub context_id: Option<String>,
    /// The first of `DELEGATE_SESSION_ENV` the harness has, and its value:
    /// the context comes from it as it does for `delegate`.
    #[serde(default)]
    pub session: Option<(String, String)>,
}

/// The listener's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub(crate) enum Answer {
    Sent {
        peer: String,
        did: String,
        delivery: Delivery,
    },
    Refused {
        error: String,
    },
}

/// How a listener sends for its harness; `None` from [`Settings::from_env`]
/// when it doesn't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Settings {
    agent_id: String,
    endpoint: String,
    allowed: Vec<String>,
    /// Entries on the list that aren't DIDs, skipped.
    ignored: usize,
}

impl Settings {
    /// For a listener signing as `agent_id` on `slim_endpoint` (else
    /// `SLIM_ENDPOINT`), from [`ENABLE_ENV`] and [`PEERS_ENV`].
    pub(crate) fn from_env(agent_id: &str, slim_endpoint: Option<&str>) -> Option<Self> {
        if !enabled(std::env::var(ENABLE_ENV).ok().as_deref()) {
            return None;
        }
        let (allowed, ignored) = allowed_peers(
            std::env::var(PEERS_ENV).ok().as_deref(),
            std::env::var("SLIM_MEMBER_DIDS").ok().as_deref(),
        );
        Some(Self {
            agent_id: agent_id.to_string(),
            endpoint: slim_endpoint
                .map(str::to_string)
                .or_else(|| std::env::var("SLIM_ENDPOINT").ok())
                .unwrap_or_else(|| "127.0.0.1:47357".to_string()),
            allowed,
            ignored,
        })
    }

    /// One line for the listener's startup log.
    pub(crate) fn describe(&self) -> String {
        let n = self.allowed.len();
        let mut line = format!(
            "onward sends for the harness: on, to {n} DID{} ({PEERS_ENV} or SLIM_MEMBER_DIDS)",
            if n == 1 { "" } else { "s" }
        );
        if self.ignored > 0 {
            let what = if self.ignored == 1 {
                "entry that isn't a DID"
            } else {
                "entries that aren't DIDs"
            };
            line.push_str(&format!(
                "; skipped {} {what}: list DIDs, not names",
                self.ignored
            ));
        }
        line
    }
}

fn enabled(raw: Option<&str>) -> bool {
    raw.map(str::trim)
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// The DIDs on the list: [`PEERS_ENV`], else `SLIM_MEMBER_DIDS`. Entries that
/// aren't DIDs are skipped: a name would be only as good as the leases in
/// `AGENTBRIDGE_TMP_DIR`, which the harness can write.
fn allowed_peers(peers: Option<&str>, members: Option<&str>) -> (Vec<String>, usize) {
    let entries: Vec<&str> = peers
        .filter(|p| !p.trim().is_empty())
        .or(members)
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let allowed: Vec<String> = entries
        .iter()
        .filter(|s| parse_peer_did(s).is_some())
        .map(|s| s.to_string())
        .collect();
    let ignored = entries.len() - allowed.len();
    (allowed, ignored)
}

/// The context of an onward send: as `delegate` picks it from `--context-id`
/// (empty: none, an independent task) or the harness's session, else one per
/// inbound conversation (caller and context) and peer, so the rounds of one
/// conversation with a peer stay in one context there.
fn context_for(request: &Request, peer_did: &str, inbound_conversation: &str) -> Option<String> {
    let session = |key: &str| {
        request
            .session
            .as_ref()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    let chosen = delegate::delegate_context_id(request.context_id.as_deref(), peer_did, session);
    if chosen.is_some() || request.context_id.is_some() {
        return chosen;
    }
    let mut hash = Sha256::new();
    hash.update(b"agentbridge/harness-delegate-context/v1\0");
    hash.update(peer_did.as_bytes());
    hash.update(b"\0");
    hash.update(inbound_conversation.as_bytes());
    Some(URL_SAFE_NO_PAD.encode(hash.finalize()))
}

/// Equal without saying where they differ.
fn same_token(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// What one task's socket answers with.
struct Task {
    settings: Settings,
    token: String,
    inbound_task: String,
    inbound_conversation: String,
    /// Set when the task ends: requests after that are refused.
    ended: Arc<AtomicBool>,
    in_flight: AtomicUsize,
    #[cfg(unix)]
    connections: AtomicUsize,
    /// The inbound task's span: onward sends are part of it.
    span: tracing::Span,
}

/// Counts a send in flight while it lives.
struct InFlight<'a>(&'a AtomicUsize);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Task {
    fn answer(&self, request: Request) -> Answer {
        if !same_token(&request.token, &self.token) {
            return refused("the token isn't this task's");
        }
        if self.ended.load(Ordering::SeqCst) {
            return refused("the task this harness was started for has ended");
        }
        if self.in_flight.fetch_add(1, Ordering::SeqCst) >= MAX_IN_FLIGHT {
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            return refused(&format!(
                "this task already has {MAX_IN_FLIGHT} onward sends under way"
            ));
        }
        let _counted = InFlight(&self.in_flight);
        self.span
            .in_scope(|| self.send(&request))
            .unwrap_or_else(|error| Answer::Refused { error })
    }

    fn send(&self, request: &Request) -> Result<Answer, String> {
        let agent = &self.settings.agent_id;
        let inbound = &self.inbound_task;
        if self.settings.allowed.is_empty() {
            return Err(format!(
                "{PEERS_ENV} and SLIM_MEMBER_DIDS list no DIDs, so this listener sends to no \
                 one for its harness"
            ));
        }
        // The DID first, from a lease for a name: nothing is looked up in the
        // Agent Directory for a peer that isn't allowed.
        let did = match parse_peer_did(&request.to) {
            Some(did) => did,
            None => LocalAdapterRegistry::from_env()
                .resolve_live(&request.to)
                .map(|record| record.did)
                .map_err(|e| {
                    format!(
                        "'{}' isn't a listener on this host ({e}); pass the peer's DID",
                        request.to
                    )
                })?,
        };
        if !self.settings.allowed.contains(&did) {
            println!(
                "┌─ A2A client [{agent}] → {} for task {inbound}\n│  refused: not in {PEERS_ENV}\n└─────────────────────────────────────────────────────────",
                request.to
            );
            return Err(format!(
                "'{}' ({did}) isn't a peer this listener sends to for its harness: {PEERS_ENV} \
                 (or else SLIM_MEMBER_DIDS) lists those",
                request.to
            ));
        }
        let (peer, _) = delegate::resolve_delegate_peer(&did, None, None, RUNTIME)
            .map_err(|e| e.to_string())?;
        if peer.did != did {
            return Err(format!("'{}' resolved to {}, not {did}", request.to, peer.did));
        }
        let peer = over_slim(peer)?;
        let context = context_for(request, &did, &self.inbound_conversation);
        tracing::info!(inbound.task_id = %inbound, peer.did = %did, "sending a task for the harness");
        println!(
            "\n┌─ A2A client [{agent}] → {} ({did}) for task {inbound}\n│  {}\n└─────────────────────────────────────────────────────────",
            peer.name,
            request.prompt.lines().next().unwrap_or("").chars().take(120).collect::<String>()
        );
        let binder = agentbridge::human_binding::flags_or_env_binder(
            None,
            None,
            agent.clone(),
            Arc::new(|_| {}),
        );
        let delivered = delegate::deliver(
            &peer,
            &request.prompt,
            agent,
            &self.settings.endpoint,
            context,
            // Only the peer's DID may answer, under closed admission too.
            true,
            binder,
            Sender::Listener,
            |_, _| {},
        );
        match delivered {
            Ok(delivery) => {
                println!(
                    "┌─ A2A client [{agent}] ← {} ({:.0} ms) for task {inbound}\n└─────────────────────────────────────────────────────────",
                    peer.name, delivery.elapsed_ms
                );
                Ok(Answer::Sent {
                    peer: peer.name,
                    did,
                    delivery,
                })
            }
            Err(err) => {
                println!(
                    "┌─ A2A client [{agent}] → {} for task {inbound}\n│  send failed: {err}\n└─────────────────────────────────────────────────────────",
                    peer.name
                );
                Err(err.to_string())
            }
        }
    }
}

/// `peer` reached over SLIM, where only the pinned DID can take the task:
/// a unicast address it also has is dropped, and a peer with only a
/// unicast address is refused. No address at all means the DID's SLIM name
/// on the listener's node.
fn over_slim(mut peer: CandidateMember) -> Result<CandidateMember, String> {
    if let Some(unicast) = peer.unicast_locator() {
        if peer.slim_locator().is_none() {
            return Err(format!(
                "{} is reached only at {}, and this listener sends for its harness over SLIM \
                 only",
                peer.did,
                unicast.display_uri()
            ));
        }
        peer.a2a_url = None;
        peer.a2a_binding = None;
    }
    Ok(peer)
}

fn refused(error: &str) -> Answer {
    Answer::Refused {
        error: error.to_string(),
    }
}

/// One task's socket: open while the harness runs. Dropping it ends the
/// task without waiting for anything: later requests are refused, and the
/// socket and its directory are removed.
pub(crate) struct Broker {
    dir: PathBuf,
    path: PathBuf,
    token: String,
    ended: Arc<AtomicBool>,
}

impl Broker {
    /// Open the socket for the inbound task `inbound_task` of
    /// `inbound_conversation` (its caller and context), in a directory of
    /// its own under `AGENTBRIDGE_TMP_DIR` (else the system's).
    #[cfg(unix)]
    pub(crate) fn start(
        settings: Settings,
        inbound_task: &str,
        inbound_conversation: &str,
    ) -> Result<Self, String> {
        use std::os::unix::fs::DirBuilderExt as _;
        use std::os::unix::net::UnixListener;

        let root = agentbridge_transport_slim::env::var_os(&agentbridge_transport_slim::env::TMP_DIR)
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let id = uuid::Uuid::new_v4().simple().to_string();
        let dir = root.join(format!("ab-d-{}", &id[..12]));
        let path = dir.join("s");
        if path.as_os_str().len() > MAX_SOCKET_PATH {
            return Err(format!(
                "{} is too long for a Unix socket: set AGENTBRIDGE_TMP_DIR to a shorter directory",
                path.display()
            ));
        }
        // Only this user can reach the socket, from the moment it exists.
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
        let cleanup = |e: String| {
            let _ = std::fs::remove_dir_all(&dir);
            e
        };
        let listener = UnixListener::bind(&path)
            .map_err(|e| cleanup(format!("couldn't open {}: {e}", path.display())))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| cleanup(format!("couldn't open {}: {e}", path.display())))?;
        let token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let ended = Arc::new(AtomicBool::new(false));
        let task = Arc::new(Task {
            settings,
            token: token.clone(),
            inbound_task: inbound_task.to_string(),
            inbound_conversation: inbound_conversation.to_string(),
            ended: Arc::clone(&ended),
            in_flight: AtomicUsize::new(0),
            #[cfg(unix)]
            connections: AtomicUsize::new(0),
            span: tracing::Span::current(),
        });
        std::thread::Builder::new()
            .name("harness-delegate".to_string())
            .spawn(move || serve(listener, task))
            .map_err(|e| cleanup(format!("couldn't start serving {}: {e}", path.display())))?;
        Ok(Self {
            dir,
            path,
            token,
            ended,
        })
    }

    #[cfg(not(unix))]
    pub(crate) fn start(_: Settings, _: &str, _: &str) -> Result<Self, String> {
        Err("onward sends for the harness need Unix sockets".to_string())
    }

    /// What the harness gets: the socket's path and the token.
    pub(crate) fn env(&self) -> Vec<(String, String)> {
        vec![
            (
                LISTENER_DELEGATE_SOCKET_ENV.to_string(),
                self.path.display().to_string(),
            ),
            (LISTENER_DELEGATE_TOKEN_ENV.to_string(), self.token.clone()),
        ]
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        // Nothing here blocks: the accept loop sees this within ACCEPT_POLL
        // and stops, and a send under way finishes on its own thread.
        self.ended.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Answer each connection on a thread of its own, until the task ends.
#[cfg(unix)]
fn serve(listener: std::os::unix::net::UnixListener, task: Arc<Task>) {
    while !task.ended.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if task.connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    task.connections.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                let task = Arc::clone(&task);
                let spawned = std::thread::Builder::new()
                    .name("harness-delegate-send".to_string())
                    .spawn({
                        let task = Arc::clone(&task);
                        move || {
                            let _counted = InFlight(&task.connections);
                            answer_connection(stream, &task);
                        }
                    });
                if spawned.is_err() {
                    task.connections.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(ACCEPT_POLL),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => {
                tracing::warn!(error = %e, "harness delegate socket stopped accepting");
                break;
            }
        }
    }
}

#[cfg(unix)]
fn answer_connection(stream: std::os::unix::net::UnixStream, task: &Task) {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    // An accepted socket may inherit the listener's non-blocking mode.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let mut line = String::new();
    let read = BufReader::new((&stream).take(MAX_REQUEST_BYTES)).read_line(&mut line);
    let answer = match read {
        Ok(_) => match serde_json::from_str::<Request>(&line) {
            Ok(request) => task.answer(request),
            Err(e) => refused(&format!("not a delegate request: {e}")),
        },
        Err(e) => refused(&format!("couldn't read the request: {e}")),
    };
    let mut out = &stream;
    if serde_json::to_writer(&mut out, &answer).is_ok() {
        let _ = out.write_all(b"\n");
    }
}

/// The listener's socket and token, when this process runs in a harness a
/// listener started with onward sends on, and holds no agent key of its own.
pub(crate) fn from_harness_env() -> Option<(PathBuf, String)> {
    harness_env(|key| std::env::var_os(key))
}

fn harness_env(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<(PathBuf, String)> {
    let socket = var(LISTENER_DELEGATE_SOCKET_ENV).filter(|s| !s.is_empty())?;
    let has_key = ["POLIS_HUMAN_SEED", "POLIS_AGENT_KEY"]
        .iter()
        .any(|key| var(key).is_some_and(|v| !v.is_empty()));
    if has_key {
        return None;
    }
    let token = var(LISTENER_DELEGATE_TOKEN_ENV)
        .map(|t| t.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some((PathBuf::from(socket), token))
}

/// `delegate` in a harness: ask its listener to send, and print the reply
/// the way `delegate` does.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_client(
    socket: &Path,
    token: String,
    prompt: &str,
    to: &str,
    a2a_url: Option<&str>,
    a2a_binding: Option<agentbridge_a2a::A2ABinding>,
    context_id: Option<&str>,
    has_binding_flags: bool,
) -> anyhow::Result<()> {
    refuse_listener_owned_flags(a2a_url, a2a_binding, has_binding_flags)?;
    let session = DELEGATE_SESSION_ENV.iter().find_map(|key| {
        let value = std::env::var(key).ok()?;
        let value = value.trim();
        (!value.is_empty()).then(|| (key.to_string(), value.to_string()))
    });
    let request = Request {
        token,
        to: to.to_string(),
        prompt: prompt.to_string(),
        context_id: context_id.map(str::to_string),
        session,
    };
    match ask(socket, &request).map_err(anyhow::Error::msg)? {
        Answer::Sent {
            peer,
            did,
            delivery,
        } => {
            println!(
                "Delegated task {} to '{peer}' (did={did}) through this harness's listener",
                delivery.task_id
            );
            delegate::print_delivery(&peer, &delivery);
            Ok(())
        }
        Answer::Refused { error } => {
            anyhow::bail!("this harness's listener didn't send the task: {error}")
        }
    }
}

fn refuse_listener_owned_flags(
    a2a_url: Option<&str>,
    a2a_binding: Option<agentbridge_a2a::A2ABinding>,
    has_binding_flags: bool,
) -> anyhow::Result<()> {
    if a2a_url.is_some() || a2a_binding.is_some() || has_binding_flags {
        anyhow::bail!(
            "this harness sends through its listener ({LISTENER_DELEGATE_SOCKET_ENV}), which \
             picks the peer's address and the human binding: drop --a2a-url, --a2a-binding, \
             --binding and --human-key"
        );
    }
    Ok(())
}

#[cfg(unix)]
fn ask(socket: &Path, request: &Request) -> Result<Answer, String> {
    use std::io::{BufRead as _, BufReader, Write as _};
    let mut stream = std::os::unix::net::UnixStream::connect(socket).map_err(|e| {
        format!(
            "couldn't reach this harness's listener at {}: {e} (the task it was started for \
             may have ended)",
            socket.display()
        )
    })?;
    let mut line = serde_json::to_string(request).map_err(|e| e.to_string())?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("couldn't send the request to the listener: {e}"))?;
    let mut reply = String::new();
    BufReader::new(&stream)
        .read_line(&mut reply)
        .map_err(|e| format!("couldn't read the listener's answer: {e}"))?;
    serde_json::from_str(&reply).map_err(|e| format!("the listener's answer isn't one: {e}"))
}

#[cfg(not(unix))]
fn ask(_: &Path, _: &Request) -> Result<Answer, String> {
    Err("sending through the listener needs Unix sockets".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "did:key:z6MkhaXgBZDvotDkL5257faiztiGiC2QtKLGpbnnEGta2doK";
    const B: &str = "did:key:z6MkpTHR8VNsBxYAAWHut2Geadd9jSwuBV8xRoAnwWsdvktH";

    fn request(token: &str, to: &str) -> Request {
        Request {
            token: token.to_string(),
            to: to.to_string(),
            prompt: "hello".to_string(),
            context_id: None,
            session: None,
        }
    }

    fn task(allowed: Vec<String>) -> Task {
        Task {
            settings: Settings {
                agent_id: "initiator".to_string(),
                endpoint: "127.0.0.1:1".to_string(),
                allowed,
                ignored: 0,
            },
            token: "t0ken".to_string(),
            inbound_task: "task-1".to_string(),
            inbound_conversation: "did:key:zCaller ctx-1".to_string(),
            ended: Arc::new(AtomicBool::new(false)),
            in_flight: AtomicUsize::new(0),
            #[cfg(unix)]
            connections: AtomicUsize::new(0),
            span: tracing::Span::none(),
        }
    }

    fn error_of(answer: Answer) -> String {
        match answer {
            Answer::Refused { error } => error,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn it_is_off_unless_turned_on() {
        for off in [None, Some(""), Some("0"), Some("no"), Some("yes")] {
            assert!(!enabled(off), "{off:?}");
        }
        for on in [Some("1"), Some("true"), Some(" TRUE ")] {
            assert!(enabled(on), "{on:?}");
        }
    }

    #[test]
    fn the_peers_are_dids_and_default_to_the_member_list() {
        let peers = format!("{A}, spec ,");
        assert_eq!(allowed_peers(Some(&peers), Some(B)), (vec![A.to_string()], 1));
        let members = format!("{A},{B}");
        assert_eq!(allowed_peers(None, Some(&members)), (vec![A.to_string(), B.to_string()], 0));
        assert_eq!(allowed_peers(Some("  "), Some(B)), (vec![B.to_string()], 0));
        assert_eq!(allowed_peers(None, None), (Vec::new(), 0));
        let settings = |ignored| Settings {
            agent_id: "a".to_string(),
            endpoint: "e".to_string(),
            allowed: vec![A.to_string()],
            ignored,
        };
        assert!(!settings(0).describe().contains("skipped"));
        assert!(settings(1).describe().contains("skipped 1 entry that isn't a DID"));
        assert!(settings(2).describe().contains("skipped 2 entries that aren't DIDs"));
    }

    #[test]
    fn rounds_of_one_conversation_with_a_peer_share_a_context() {
        let with = |context_id: Option<&str>, session: Option<(&str, &str)>| Request {
            context_id: context_id.map(str::to_string),
            session: session.map(|(k, v)| (k.to_string(), v.to_string())),
            ..request("", "spec")
        };
        let a = context_for(&with(None, None), A, "did:key:zCaller ctx-1");
        assert!(a.is_some());
        assert_eq!(a, context_for(&with(None, None), A, "did:key:zCaller ctx-1"));
        // Another caller with the same context id, another context, another peer.
        assert_ne!(a, context_for(&with(None, None), A, "did:key:zOther ctx-1"));
        assert_ne!(a, context_for(&with(None, None), A, "did:key:zCaller ctx-2"));
        assert_ne!(a, context_for(&with(None, None), B, "did:key:zCaller ctx-1"));
        // --context-id wins, and an empty one is an independent task.
        assert_eq!(context_for(&with(Some("ctx"), None), A, "c").as_deref(), Some("ctx"));
        assert_eq!(context_for(&with(Some(""), None), A, "c"), None);
        // Then the harness's session, as for delegate.
        let session = Some(("CLAUDE_CODE_SESSION_ID", "s1"));
        assert_eq!(
            context_for(&with(None, session), A, "c"),
            delegate::delegate_context_id(None, A, |key| {
                (key == "CLAUDE_CODE_SESSION_ID").then(|| "s1".to_string())
            })
        );
    }

    #[test]
    fn a_peer_is_reached_over_slim_or_not_at_all() {
        let peer = |slim: Option<&str>, url: Option<&str>| CandidateMember {
            name: "spec".to_string(),
            did: A.to_string(),
            slim_endpoint: slim.map(str::to_string),
            a2a_url: url.map(str::to_string),
            a2a_binding: url.map(|_| agentbridge_a2a::A2ABinding::Grpc),
            slim_name: None,
        };
        // Both: the unicast address is dropped.
        let both = over_slim(peer(Some("node:1"), Some("http://h:2"))).unwrap();
        assert_eq!(both.preferred_locator(), both.slim_locator());
        assert!(both.unicast_locator().is_none());
        // SLIM only, or no address (the DID's SLIM name): as they are.
        assert_eq!(over_slim(peer(Some("node:1"), None)).unwrap(), peer(Some("node:1"), None));
        assert_eq!(over_slim(peer(None, None)).unwrap(), peer(None, None));
        // Unicast only: refused.
        let err = over_slim(peer(None, Some("http://h:2"))).unwrap_err();
        assert!(err.contains("SLIM only"), "{err}");
    }

    #[test]
    fn tokens_compare_whole() {
        assert!(same_token("abc", "abc"));
        assert!(!same_token("abc", "abd"));
        assert!(!same_token("abc", "abcd"));
        assert!(!same_token("", "a"));
    }

    #[test]
    fn requests_are_refused_without_the_token_after_the_task_or_to_an_unlisted_did() {
        let task = task(vec![A.to_string()]);
        assert!(error_of(task.answer(request("wrong", A))).contains("token"));
        // Refused before anything is looked up.
        let err = error_of(task.answer(request("t0ken", B)));
        assert!(err.contains("isn't a peer this listener sends to"), "{err}");
        task.ended.store(true, Ordering::SeqCst);
        let err = error_of(task.answer(request("t0ken", A)));
        assert!(err.contains("has ended"), "{err}");
        assert_eq!(task.in_flight.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_task_takes_only_so_many_sends_at_once() {
        let task = task(vec![A.to_string()]);
        task.in_flight.store(MAX_IN_FLIGHT, Ordering::SeqCst);
        let err = error_of(task.answer(request("t0ken", A)));
        assert!(err.contains("under way"), "{err}");
        assert_eq!(task.in_flight.load(Ordering::SeqCst), MAX_IN_FLIGHT);
    }

    #[test]
    fn an_empty_list_sends_to_no_one() {
        let err = error_of(task(Vec::new()).answer(request("t0ken", A)));
        assert!(err.contains("sends to no one"), "{err}");
    }

    #[test]
    fn the_harness_env_is_used_only_without_a_key() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| std::ffi::OsString::from(v))
            }
        };
        assert_eq!(
            harness_env(env(&[
                ("AGENTBRIDGE_DELEGATE_SOCKET", "/t/s"),
                ("AGENTBRIDGE_DELEGATE_TOKEN", "tk"),
            ])),
            Some((PathBuf::from("/t/s"), "tk".to_string()))
        );
        assert_eq!(harness_env(env(&[("AGENTBRIDGE_DELEGATE_SOCKET", "")])), None);
        assert_eq!(harness_env(env(&[])), None);
        for key in ["POLIS_HUMAN_SEED", "POLIS_AGENT_KEY"] {
            let pairs: &'static [(&'static str, &'static str)] = if key == "POLIS_HUMAN_SEED" {
                &[("AGENTBRIDGE_DELEGATE_SOCKET", "/t/s"), ("POLIS_HUMAN_SEED", "seed")]
            } else {
                &[("AGENTBRIDGE_DELEGATE_SOCKET", "/t/s"), ("POLIS_AGENT_KEY", "key")]
            };
            assert_eq!(harness_env(env(pairs)), None, "{key}");
        }
    }

    #[test]
    fn flags_the_listener_decides_are_refused() {
        assert!(refuse_listener_owned_flags(None, None, false).is_ok());
        for (url, binding, bound) in [
            (Some("http://h:1"), None, false),
            (None, Some(agentbridge_a2a::A2ABinding::Grpc), false),
            (None, None, true),
        ] {
            let err = refuse_listener_owned_flags(url, binding, bound).unwrap_err().to_string();
            assert!(err.contains("--binding"), "{err}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_socket_answers_while_the_task_runs_and_goes_away_after() {
        use std::os::unix::fs::PermissionsExt as _;
        let _lock = super::super::test_env_lock();
        // A short directory: the socket path has a length limit.
        let root = PathBuf::from("/tmp")
            .join(format!("ab-t-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        std::fs::create_dir_all(&root).unwrap();
        let prev = std::env::var_os("AGENTBRIDGE_TMP_DIR");
        std::env::set_var("AGENTBRIDGE_TMP_DIR", &root);
        let settings = Settings {
            agent_id: "initiator".to_string(),
            endpoint: "127.0.0.1:1".to_string(),
            allowed: vec![A.to_string()],
            ignored: 0,
        };
        let broker = Broker::start(settings, "task-1", "did:key:zCaller ctx-1").unwrap();
        let env = broker.env();
        let socket = PathBuf::from(&env[0].1);
        let token = env[1].1.clone();
        assert!(socket.starts_with(&root), "{socket:?}");
        let mode = std::fs::metadata(socket.parent().unwrap()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert!(error_of(ask(&socket, &request("wrong", A)).unwrap()).contains("token"));
        let err = error_of(ask(&socket, &request(&token, B)).unwrap());
        assert!(err.contains("isn't a peer"), "{err}");
        let started = std::time::Instant::now();
        drop(broker);
        assert!(started.elapsed() < std::time::Duration::from_millis(100));
        assert!(!socket.exists());
        assert!(!socket.parent().unwrap().exists());
        let err = ask(&socket, &request(&token, A)).unwrap_err();
        assert!(err.contains("may have ended"), "{err}");
        match prev {
            Some(v) => std::env::set_var("AGENTBRIDGE_TMP_DIR", v),
            None => std::env::remove_var("AGENTBRIDGE_TMP_DIR"),
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
