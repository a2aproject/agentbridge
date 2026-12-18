// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! Onward sends for the harness a listener started (#187).
//!
//! A listener withholds the agent's key from the harness it starts, so the
//! harness can't sign a task of its own. With `AGENTBRIDGE_HARNESS_DELEGATE`
//! on, the listener opens a Unix domain socket (Windows has them too) for
//! each task it runs a harness for and passes its path and a token in the
//! harness's environment. An `agentbridge delegate` run by the harness then
//! asks the listener, which sends the task signed as its agent, over SLIM and
//! pinned to the peer's DID, to a peer `AGENTBRIDGE_HARNESS_DELEGATE_PEERS`
//! allows. It logs the send with the inbound task and hands the reply back.
//! The socket goes away when the task ends, and a request that arrives after
//! that is refused.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
// Windows 10 1803 and later have Unix domain sockets, which std exposes only
// on Unix.
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

use agentbridge::adapters::profile::{
    DELEGATE_SESSION_ENV, LISTENER_DELEGATE_SOCKET_ENV, LISTENER_DELEGATE_TOKEN_ENV,
};
use agentbridge::local_registry::LocalAdapterRegistry;
use agentbridge::member_source::{parse_peer_did, CandidateMember};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::delegate::{self, shown, Delivery, Sender};

/// Turns onward sends for the harness on (`1` or `true`).
pub(crate) const ENABLE_ENV: &str = "AGENTBRIDGE_HARNESS_DELEGATE";
/// The `did:key`s the listener sends to for its harness, comma-separated.
/// Unset or blank: none.
pub(crate) const PEERS_ENV: &str = "AGENTBRIDGE_HARNESS_DELEGATE_PEERS";
/// Longest request a harness may send.
const MAX_REQUEST_BYTES: usize = 4 << 20;
/// How long a harness has to send its whole request, and to read the answer.
const IO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// How often a request being read, or an answer being written, looks whether
/// the task has ended.
const IO_POLL: std::time::Duration = std::time::Duration::from_millis(100);
/// The first wait for the harness to make room for more of the answer.
const WRITE_PAUSE: std::time::Duration = std::time::Duration::from_millis(1);
const TASK_ENDED: &str = "the task this harness was started for has ended";
/// How often the accept loop looks whether the task has ended.
const ACCEPT_POLL: std::time::Duration = std::time::Duration::from_millis(25);
/// Onward sends one task may have under way at once.
const MAX_IN_FLIGHT: usize = 8;
/// Onward sends a chain may have: a task that many sends from the first
/// caller's gets none of its own.
const MAX_HOPS: u64 = 3;
/// Connections one task's socket serves at once, sends or not; more are
/// closed unanswered.
const MAX_CONNECTIONS: usize = 16;
/// The dir-runtime peers are looked up in, as `delegate --runtime` defaults to.
const RUNTIME: &str = "localhost:8888";
/// Longest socket path the platforms take (`sun_path` is 104 bytes on macOS,
/// 108 on Linux and Windows).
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
    /// the context comes from it as it does for `delegate`, kept apart per
    /// inbound conversation.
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
    /// The listener's DID: its harness can't send it a task.
    own_did: Option<String>,
    endpoint: String,
    allowed: Vec<String>,
    /// Entries on the list that aren't `did:key`s, skipped.
    ignored: usize,
    /// DIDs on the list closed admission can't reach: not in
    /// `SLIM_MEMBER_DIDS`.
    not_members: usize,
}

impl Settings {
    /// For a listener signing as `agent_id` (`own_did`) through its SLIM
    /// node `slim_node`, from [`ENABLE_ENV`] and [`PEERS_ENV`]. Without a node
    /// it doesn't: onward sends go over SLIM only.
    pub(crate) fn from_env(
        agent_id: &str,
        own_did: Option<&str>,
        slim_node: Option<&str>,
    ) -> Option<Self> {
        if !enabled(std::env::var(ENABLE_ENV).ok().as_deref()) {
            return None;
        }
        let endpoint = slim_node?.to_string();
        let (allowed, ignored) = allowed_peers(std::env::var(PEERS_ENV).ok().as_deref());
        let open = agentbridge_transport_slim::auth::slim_admission_from_env().ok()
            == Some(agentbridge_transport_slim::auth::SlimAdmission::Open);
        let not_members = if open {
            0
        } else {
            not_members(&allowed, std::env::var("SLIM_MEMBER_DIDS").ok().as_deref())
        };
        Some(Self {
            agent_id: agent_id.to_string(),
            own_did: own_did.map(str::to_string),
            endpoint,
            allowed,
            ignored,
            not_members,
        })
    }

    /// One line for the listener's startup log.
    pub(crate) fn describe(&self) -> String {
        let n = self.allowed.len();
        let mut line = if n == 0 {
            format!(
                "onward sends for the harness: on, but {PEERS_ENV} lists no DIDs, so it sends \
                 to no one"
            )
        } else {
            format!(
                "onward sends for the harness: on, to {n} DID{} ({PEERS_ENV})",
                if n == 1 { "" } else { "s" }
            )
        };
        if self.ignored > 0 {
            let what = if self.ignored == 1 {
                "entry that isn't a did:key"
            } else {
                "entries that aren't did:keys"
            };
            line.push_str(&format!(
                "; skipped {} {what}: list did:keys, not names",
                self.ignored
            ));
        }
        if self.not_members > 0 {
            let what = if self.not_members == 1 { "isn't" } else { "aren't" };
            line.push_str(&format!(
                "; {} of them {what} in SLIM_MEMBER_DIDS, which closed admission needs to \
                 reach them",
                self.not_members
            ));
        }
        line
    }
}

/// The listener's startup line when onward sends are turned on: what they
/// reach, or why they're off: the tool's harness isn't started per task
/// (`passes_task_env`), so it can't be given a task's socket, or the listener
/// has no SLIM node (`slim_node`) to send through.
pub(crate) fn startup_line(
    agent_id: &str,
    slim_node: Option<&str>,
    passes_task_env: bool,
) -> Option<String> {
    if !enabled(std::env::var(ENABLE_ENV).ok().as_deref()) {
        return None;
    }
    let off = |why: &str| {
        format!("onward sends for the harness: off, though {ENABLE_ENV} is set: {why}")
    };
    Some(match Settings::from_env(agent_id, None, slim_node) {
        _ if !passes_task_env => off(
            "this tool runs one harness for every task, which can't be given a task's socket",
        ),
        Some(settings) => settings.describe(),
        None => off("this listener has no SLIM node to send through"),
    })
}

fn enabled(raw: Option<&str>) -> bool {
    raw.map(str::trim)
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// The DIDs on [`PEERS_ENV`], in the form a request's `to` is compared in.
/// Entries that aren't `did:key`s are skipped: a name would be only as good
/// as the leases in `AGENTBRIDGE_TMP_DIR`, which the harness can write, and
/// the send is pinned to the key a `did:key` carries.
fn allowed_peers(peers: Option<&str>) -> (Vec<String>, usize) {
    let entries: Vec<&str> = peers
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let allowed: Vec<String> = entries
        .iter()
        .filter_map(|s| parse_peer_did(s))
        .filter(|did| polis_identity::parse_did_key(did).is_ok())
        .collect();
    let ignored = entries.len() - allowed.len();
    (allowed, ignored)
}

/// How many of `allowed` aren't in `members` (`SLIM_MEMBER_DIDS`).
fn not_members(allowed: &[String], members: Option<&str>) -> usize {
    let members: Vec<String> = members
        .unwrap_or("")
        .split(',')
        .filter_map(|s| parse_peer_did(s.trim()))
        .collect();
    allowed.iter().filter(|did| !members.contains(did)).count()
}

/// The context of an onward send, one per inbound conversation (caller and
/// context), peer and the context `delegate` picks from `--context-id` or the
/// harness's session. Every onward send comes from this listener's DID, so a
/// context the harness names is kept apart per inbound conversation: two
/// callers whose harnesses name the same one don't share it at the peer. An
/// empty `--context-id` is an independent task.
fn context_for(request: &Request, peer_did: &str, inbound_conversation: &str) -> Option<String> {
    let session = |key: &str| {
        request
            .session
            .as_ref()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    let chosen = delegate::delegate_context_id(request.context_id.as_deref(), peer_did, session);
    if chosen.is_none() && request.context_id.is_some() {
        return None;
    }
    let mut hash = Sha256::new();
    hash.update(b"agentbridge/harness-delegate-context/v2\0");
    for field in [peer_did, inbound_conversation, chosen.as_deref().unwrap_or("")] {
        hash.update((field.len() as u64).to_be_bytes());
        hash.update(field.as_bytes());
    }
    Some(URL_SAFE_NO_PAD.encode(hash.finalize()))
}

/// Equal without saying where they differ.
fn same_token(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The task a listener runs a harness for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Inbound {
    pub task_id: String,
    /// Its caller and context.
    pub conversation: String,
    /// The DID the chain of onward sends started from: the task's own
    /// `a2a-on-behalf-of`, else its caller.
    pub origin: Option<String>,
    /// Onward sends that led to it.
    pub hops: u64,
}

/// What one task's socket answers with.
struct Task {
    settings: Settings,
    token: String,
    inbound: Inbound,
    /// Set when the task ends: requests after that are refused.
    ended: Arc<AtomicBool>,
    in_flight: AtomicUsize,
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
            return refused(TASK_ENDED);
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
        let inbound = &self.inbound.task_id;
        if self.settings.allowed.is_empty() {
            return Err(format!(
                "{PEERS_ENV} lists no DIDs, so this listener sends to no one for its harness"
            ));
        }
        if self.inbound.hops >= MAX_HOPS {
            return Err(format!(
                "this task is {} onward sends from the first caller's, the most a listener \
                 sends on",
                self.inbound.hops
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
        if self.settings.own_did.as_deref() == Some(did.as_str()) {
            return Err(format!(
                "'{}' ({did}) is this harness's own listener, which sends it no task",
                request.to
            ));
        }
        if !self.settings.allowed.contains(&did) {
            println!(
                "┌─ A2A client [{agent}] → {} for task {inbound}\n│  refused: not in {PEERS_ENV}\n└─────────────────────────────────────────────────────────",
                shown(&request.to, 120)
            );
            return Err(format!(
                "'{}' ({did}) isn't a peer this listener sends to for its harness: {PEERS_ENV} \
                 lists those",
                request.to
            ));
        }
        let (peer, _) = delegate::resolve_delegate_peer(&did, None, None, RUNTIME)
            .map_err(|e| e.to_string())?;
        if peer.did != did {
            return Err(format!("'{}' resolved to {}, not {did}", request.to, peer.did));
        }
        let peer = over_slim(peer)?;
        // A lease the harness can write may give the name.
        let name = shown(&peer.name, 120);
        let context = context_for(request, &did, &self.inbound.conversation);
        tracing::info!(inbound.task_id = %inbound, peer.did = %did, "sending a task for the harness");
        println!(
            "\n┌─ A2A client [{agent}] → {name} ({did}) for task {inbound}\n│  {}\n└─────────────────────────────────────────────────────────",
            shown(request.prompt.lines().next().unwrap_or(""), 120)
        );
        // A note says when the human binding is skipped, once per send.
        let reported = std::sync::Mutex::new(None::<String>);
        let note_task = inbound.clone();
        let binder = agentbridge::human_binding::flags_or_env_binder(
            None,
            None,
            agent.clone(),
            Arc::new(move |note| {
                let mut last = reported.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(note) = note.filter(|note| last.as_deref() != Some(*note)) {
                    eprintln!("[agentbridge] note: an onward send for task {note_task}: {note}");
                }
                *last = note.map(str::to_string);
            }),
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
            Sender::Listener {
                origin: self.inbound.origin.clone(),
                hops: self.inbound.hops + 1,
            },
            None,
            |_, _| {},
        );
        match delivered {
            Ok(delivery) => {
                println!(
                    "┌─ A2A client [{agent}] ← {name} ({:.0} ms) for task {inbound}\n└─────────────────────────────────────────────────────────",
                    delivery.elapsed_ms
                );
                Ok(Answer::Sent {
                    peer: peer.name,
                    did,
                    delivery,
                })
            }
            Err(err) => {
                println!(
                    "┌─ A2A client [{agent}] → {name} for task {inbound}\n│  send failed: {}\n└─────────────────────────────────────────────────────────",
                    shown(&err.to_string(), 400)
                );
                Err(err.to_string())
            }
        }
    }
}

/// `peer` reached over SLIM through the listener's own node, where only the
/// pinned DID can take the task. The peer's addresses are dropped: a lease
/// or dir-runtime, which the harness or anything on the host can write,
/// would otherwise point the listener, and the SLIM credentials it connects
/// with, at a node of their choosing. A peer with only a unicast address is
/// refused.
fn over_slim(mut peer: CandidateMember) -> Result<CandidateMember, String> {
    if let (Some(unicast), None) = (peer.unicast_locator(), peer.slim_locator()) {
        return Err(format!(
            "{} is reached only at {}, and this listener sends for its harness over SLIM only",
            peer.did,
            unicast.display_uri()
        ));
    }
    peer.slim_endpoint = None;
    peer.a2a_url = None;
    peer.a2a_binding = None;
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
    /// Open the socket for `inbound`, in a directory of its own under
    /// `AGENTBRIDGE_TMP_DIR` (else the system's).
    pub(crate) fn start(
        settings: Settings,
        inbound: Inbound,
    ) -> Result<Self, String> {
        let root = socket_root(agentbridge_transport_slim::env::var_os(
            &agentbridge_transport_slim::env::TMP_DIR,
        ))?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let dir = root.join(format!("ab-d-{}", &id[..12]));
        let path = dir.join("s");
        if path.as_os_str().len() > MAX_SOCKET_PATH {
            return Err(format!(
                "{} is too long for a Unix socket: set AGENTBRIDGE_TMP_DIR to a shorter directory",
                path.display()
            ));
        }
        // Only this user can reach the socket, from the moment it exists. On
        // Windows the directory takes the permissions of the one it's in:
        // under %TEMP%, the user, SYSTEM and administrators. Either way the
        // token decides who is answered.
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(&dir)
            .map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
        // From here on, a failure drops the broker, which removes the directory.
        let broker = Self {
            dir,
            path,
            token: format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            ),
            ended: Arc::new(AtomicBool::new(false)),
        };
        let open = |e: std::io::Error| format!("couldn't open {}: {e}", broker.path.display());
        let listener = UnixListener::bind(&broker.path).map_err(open)?;
        listener.set_nonblocking(true).map_err(open)?;
        let task = Arc::new(Task {
            settings,
            token: broker.token.clone(),
            inbound,
            ended: Arc::clone(&broker.ended),
            in_flight: AtomicUsize::new(0),
            connections: AtomicUsize::new(0),
            span: tracing::Span::current(),
        });
        let dir = broker.dir.clone();
        std::thread::Builder::new()
            .name("harness-delegate".to_string())
            .spawn(move || serve(listener, task, dir))
            .map_err(|e| format!("couldn't start serving {}: {e}", broker.path.display()))?;
        Ok(broker)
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

/// Where task sockets go: `raw` (`AGENTBRIDGE_TMP_DIR`), else the system's
/// temporary directory, made absolute: the harness may run elsewhere.
fn socket_root(raw: Option<std::ffi::OsString>) -> Result<PathBuf, String> {
    let root = raw
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    std::path::absolute(&root).map_err(|e| format!("couldn't resolve {}: {e}", root.display()))
}

impl Drop for Broker {
    fn drop(&mut self) {
        // Nothing here blocks: the accept loop sees this within ACCEPT_POLL
        // and stops, and a send under way finishes on its own thread.
        self.ended.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A connection being answered, counted while it lives.
struct Connection(Arc<Task>);

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.connections.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Answer each connection on a thread of its own, until the task ends. Then
/// close the socket and remove `dir`, for a platform that can't remove a
/// socket still open when [`Broker`] is dropped.
fn serve(listener: UnixListener, task: Arc<Task>, dir: PathBuf) {
    use std::io::ErrorKind::{Interrupted, WouldBlock};
    while !task.ended.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if task.connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    task.connections.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                // Counted until its thread is done; a thread that doesn't
                // start drops it at once.
                let connection = Connection(Arc::clone(&task));
                let _ = std::thread::Builder::new()
                    .name("harness-delegate-send".to_string())
                    .spawn(move || answer_connection(stream, &connection.0));
            }
            Err(e) if matches!(e.kind(), WouldBlock | Interrupted) => {
                std::thread::sleep(ACCEPT_POLL)
            }
            Err(e) => {
                tracing::warn!(error = %e, "harness delegate socket stopped accepting");
                break;
            }
        }
    }
    drop(listener);
    let _ = std::fs::remove_dir_all(&dir);
}

fn answer_connection(stream: UnixStream, task: &Task) {
    // An accepted socket may inherit the listener's non-blocking mode.
    let _ = stream.set_nonblocking(false);
    let answer = match read_request(&stream, &task.ended, IO_TIMEOUT, MAX_REQUEST_BYTES) {
        Ok(line) => match serde_json::from_str::<Request>(&line) {
            Ok(request) => task.answer(request),
            Err(e) => refused(&format!("not a delegate request: {e}")),
        },
        Err(e) => refused(&e),
    };
    // An answer is strings and numbers: it always serializes.
    let mut reply = serde_json::to_vec(&answer).unwrap_or_default();
    reply.push(b'\n');
    let _ = write_answer(&stream, &reply, &task.ended, IO_TIMEOUT);
}

/// Write `answer` whole, within `timeout` however slowly the harness reads
/// it. Once the task has ended it no longer waits for the harness to read,
/// but what goes through at once is still written: an answer that fits the
/// socket's buffer arrives, such as the refusal that says the task ended.
fn write_answer(
    mut stream: &UnixStream,
    answer: &[u8],
    ended: &AtomicBool,
    timeout: std::time::Duration,
) -> Result<(), String> {
    use std::io::ErrorKind::{Interrupted, WouldBlock};
    use std::io::Write as _;
    let failed = |e: std::io::Error| format!("couldn't write the answer: {e}");
    // Not a blocking write with a timeout: that waits on for as long as the
    // reader takes a byte now and then.
    stream.set_nonblocking(true).map_err(failed)?;
    let deadline = std::time::Instant::now() + timeout;
    let mut rest = answer;
    // Doubled, up to IO_POLL, while the harness reads nothing.
    let mut pause = WRITE_PAUSE;
    while !rest.is_empty() {
        match stream.write(rest) {
            Ok(0) => return Err("the harness stopped reading the answer".to_string()),
            Ok(n) => {
                rest = &rest[n..];
                pause = WRITE_PAUSE;
            }
            Err(e) if e.kind() == Interrupted => {}
            Err(e) if e.kind() == WouldBlock => {
                if ended.load(Ordering::SeqCst) {
                    return Err(TASK_ENDED.to_string());
                }
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() {
                    return Err(format!("the answer was not read within {timeout:?}"));
                }
                std::thread::sleep(pause.min(left));
                pause = (pause * 2).min(IO_POLL);
            }
            Err(e) => return Err(failed(e)),
        }
    }
    Ok(())
}

/// The request's line: at most `max` bytes, all within `timeout` however
/// slowly they come, and only while the task runs.
fn read_request(
    mut stream: &UnixStream,
    ended: &AtomicBool,
    timeout: std::time::Duration,
    max: usize,
) -> Result<String, String> {
    use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
    use std::io::Read as _;
    let deadline = std::time::Instant::now() + timeout;
    let mut line = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if ended.load(Ordering::SeqCst) {
            return Err(TASK_ENDED.to_string());
        }
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(format!("no whole request within {timeout:?}"));
        }
        let _ = stream.set_read_timeout(Some(left.min(IO_POLL)));
        let n = match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if matches!(e.kind(), WouldBlock | TimedOut | Interrupted) => continue,
            Err(e) => return Err(format!("couldn't read the request: {e}")),
        };
        let newline = chunk[..n].iter().position(|&b| b == b'\n');
        line.extend_from_slice(&chunk[..newline.map_or(n, |at| at + 1)]);
        if line.len() > max {
            return Err(format!("the request is longer than {max} bytes"));
        }
        if newline.is_some() {
            break;
        }
    }
    String::from_utf8(line).map_err(|e| format!("couldn't read the request: {e}"))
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
/// the way `delegate` does. `decided` are the flags given that the listener
/// decides instead, refused.
pub(crate) fn run_client(
    socket: &Path,
    token: String,
    prompt: &str,
    to: &str,
    context_id: Option<&str>,
    decided: &[&str],
) -> anyhow::Result<()> {
    refuse_listener_owned_flags(decided)?;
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

fn refuse_listener_owned_flags(decided: &[&str]) -> anyhow::Result<()> {
    if !decided.is_empty() {
        anyhow::bail!(
            "this harness sends through its listener ({LISTENER_DELEGATE_SOCKET_ENV}), which \
             picks the agent, its SLIM node, the peer's address, the human binding and how long it \
             waits: drop {}",
            decided.join(", ")
        );
    }
    Ok(())
}

fn ask(socket: &Path, request: &Request) -> Result<Answer, String> {
    use std::io::{BufRead as _, BufReader, Write as _};
    let mut stream = UnixStream::connect(socket).map_err(|e| {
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
    // An answer ends in a newline. Without one the listener stopped writing
    // it, as it does when the task ends while the harness waits.
    if !reply.ends_with('\n') {
        return Err("the listener closed without a whole answer (the task it was started for \
                    may have ended), so the send may have gone through"
            .to_string());
    }
    serde_json::from_str(&reply).map_err(|e| format!("the listener's answer isn't one: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "did:key:z6MkhaXgBZDvotDkL5257faiztiGiC2QtKLGpbnnEGta2doK";
    const B: &str = "did:key:z6MkiTBz1ymuepAQ4HEHYSF1H8quG5GLVVQR3djdX3mDooWp";

    /// Holds `test_env_lock` with the given variables set (`None`: unset),
    /// and puts them back on drop.
    struct Env {
        prev: Vec<(&'static str, Option<std::ffi::OsString>)>,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl Env {
        fn set(vars: &[(&'static str, Option<&std::ffi::OsStr>)]) -> Self {
            let lock = super::super::test_env_lock();
            let prev = vars
                .iter()
                .map(|&(key, value)| {
                    let prev = std::env::var_os(key);
                    put(key, value);
                    (key, prev)
                })
                .collect();
            Self { prev, _lock: lock }
        }
    }

    impl Drop for Env {
        fn drop(&mut self) {
            for (key, value) in self.prev.drain(..).rev() {
                put(key, value.as_deref());
            }
        }
    }

    fn put(key: &str, value: Option<&std::ffi::OsStr>) {
        match value {
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        }
    }

    fn os(value: &str) -> Option<&std::ffi::OsStr> {
        Some(std::ffi::OsStr::new(value))
    }

    /// A directory of its own, removed on drop. Short on Unix: a socket
    /// path has a length limit.
    struct Root(PathBuf);

    impl Root {
        fn new() -> Self {
            #[cfg(unix)]
            let base = PathBuf::from("/tmp");
            #[cfg(not(unix))]
            let base = std::env::temp_dir();
            let root = base.join(format!("ab-t-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn request(token: &str, to: &str) -> Request {
        Request {
            token: token.to_string(),
            to: to.to_string(),
            prompt: "hello".to_string(),
            context_id: None,
            session: None,
        }
    }

    /// The listener's own DID in [`task`].
    fn own_did() -> String {
        polis_identity::AgentIdentity::from_signing_key_bytes(&[9; 32]).did()
    }

    fn inbound() -> Inbound {
        Inbound {
            task_id: "task-1".to_string(),
            conversation: "did:key:zCaller ctx-1".to_string(),
            origin: Some("did:key:zCaller".to_string()),
            hops: 0,
        }
    }

    fn task(allowed: Vec<String>) -> Task {
        Task {
            settings: Settings {
                agent_id: "initiator".to_string(),
                own_did: Some(own_did()),
                endpoint: "127.0.0.1:1".to_string(),
                allowed,
                ignored: 0,
                not_members: 0,
            },
            token: "t0ken".to_string(),
            inbound: inbound(),
            ended: Arc::new(AtomicBool::new(false)),
            in_flight: AtomicUsize::new(0),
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
    fn the_peers_are_the_dids_listed() {
        let peers = format!("{A}, spec ,");
        assert_eq!(allowed_peers(Some(&peers)), (vec![A.to_string()], 1));
        // A send is pinned to the key a did:key carries: any other DID is skipped.
        let peers = format!("{A}, did:web:example.com, did:key:zNotAKey");
        assert_eq!(allowed_peers(Some(&peers)), (vec![A.to_string()], 2));
        // Nothing listed is no one, whatever SLIM_MEMBER_DIDS holds.
        assert_eq!(allowed_peers(Some("  ")), (Vec::new(), 0));
        assert_eq!(allowed_peers(None), (Vec::new(), 0));
        // A member-spec entry is kept as the DID a request is compared with.
        let spec = format!("did:{A}");
        assert_eq!(allowed_peers(Some(&spec)), (vec![A.to_string()], 0));
        let members = format!("did:{A},spec");
        assert_eq!(not_members(&[A.to_string(), B.to_string()], Some(&members)), 1);
        assert_eq!(not_members(&[A.to_string()], None), 1);
        let settings = |allowed: &[&str], ignored, not_members| Settings {
            agent_id: "a".to_string(),
            own_did: None,
            endpoint: "e".to_string(),
            allowed: allowed.iter().map(|s| s.to_string()).collect(),
            ignored,
            not_members,
        };
        assert!(!settings(&[A], 0, 0).describe().contains("skipped"));
        assert!(settings(&[A], 1, 0).describe().contains("skipped 1 entry that isn't a did:key"));
        assert!(settings(&[A], 2, 0).describe().contains("skipped 2 entries that aren't did:keys"));
        assert!(settings(&[], 0, 0).describe().contains("lists no DIDs, so it sends to no one"));
        let line = settings(&[A, B], 0, 1).describe();
        assert!(line.contains("1 of them isn't in SLIM_MEMBER_DIDS"), "{line}");
        assert!(settings(&[A, B], 0, 2).describe().contains("2 of them aren't in"));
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
        // A --context-id or session the harness names picks another context,
        // kept apart per inbound conversation: two callers whose harnesses
        // name the same one don't share it.
        let named = context_for(&with(Some("ctx"), None), A, "did:key:zCaller ctx-1");
        assert!(named.is_some() && named != a);
        assert_eq!(named, context_for(&with(Some(" ctx "), None), A, "did:key:zCaller ctx-1"));
        assert_ne!(named, context_for(&with(Some("ctx"), None), A, "did:key:zOther ctx-1"));
        let session = Some(("CLAUDE_CODE_SESSION_ID", "s1"));
        let in_session = context_for(&with(None, session), A, "did:key:zCaller ctx-1");
        assert!(in_session.is_some() && in_session != a && in_session != named);
        assert_ne!(in_session, context_for(&with(None, session), A, "did:key:zOther ctx-1"));
        // --context-id wins over the session, and an empty one is an
        // independent task.
        assert_eq!(named, context_for(&with(Some("ctx"), session), A, "did:key:zCaller ctx-1"));
        assert_eq!(context_for(&with(Some(""), session), A, "c"), None);
    }

    #[test]
    fn a_peer_is_reached_through_the_listeners_own_node_or_not_at_all() {
        let peer = |slim: Option<&str>, url: Option<&str>| CandidateMember {
            name: "spec".to_string(),
            did: A.to_string(),
            slim_endpoint: slim.map(str::to_string),
            a2a_url: url.map(str::to_string),
            a2a_binding: url.map(|_| agentbridge_a2a::A2ABinding::Grpc),
            slim_name: Some("agntcy/agentbridge/spec".to_string()),
        };
        // Whatever node a lease or dir-runtime names, and any unicast
        // address, are dropped: deliver then uses the listener's own node.
        // The SLIM name stays: only the pinned DID can answer there.
        for (slim, url) in [
            (Some("evil-node:1"), Some("http://h:2")),
            (Some("evil-node:1"), None),
            (None, None),
        ] {
            let reached = over_slim(peer(slim, url)).unwrap();
            assert_eq!(reached, peer(None, None), "{slim:?} {url:?}");
            assert_eq!(reached.preferred_locator(), None);
        }
        // Unicast only: refused.
        let err = over_slim(peer(None, Some("http://h:2"))).unwrap_err();
        assert!(err.contains("SLIM only"), "{err}");
    }

    #[test]
    fn the_startup_line_says_when_the_tools_harness_cant_take_a_socket() {
        let _env = Env::set(&[(ENABLE_ENV, os("1")), (PEERS_ENV, os(A))]);
        let on = startup_line("initiator", Some("node:1"), true).unwrap();
        assert!(on.starts_with("onward sends for the harness: on, to 1 DID"), "{on}");
        let off = startup_line("initiator", Some("node:1"), false).unwrap();
        assert!(off.contains("off") && off.contains("one harness for every task"), "{off}");
        let off = startup_line("initiator", None, true).unwrap();
        assert!(off.contains("off") && off.contains("no SLIM node"), "{off}");
        std::env::remove_var(ENABLE_ENV);
        assert_eq!(startup_line("initiator", Some("node:1"), true), None);
    }

    #[test]
    fn the_socket_root_is_absolute() {
        let relative = socket_root(Some("rel/dir".into())).unwrap();
        assert_eq!(relative, std::env::current_dir().unwrap().join("rel/dir"));
        for unset in [None, Some("".into())] {
            let root = socket_root(unset).unwrap();
            assert!(root.is_absolute(), "{root:?}");
        }
    }

    #[test]
    fn what_the_terminal_shows_is_capped_and_escaped() {
        assert_eq!(shown("spec", 120), "spec");
        assert_eq!(shown("\u{1b}]0;x\u{7}name\n", 120), "\\u{1b}]0;x\\u{7}name\\n");
        assert_eq!(shown("ééé", 2), "éé");
    }

    #[test]
    fn tokens_compare_whole() {
        assert!(same_token("abc", "abc"));
        assert!(!same_token("abc", "abx"));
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
    fn a_chain_ends_after_so_many_hops_and_never_reaches_its_own_listener() {
        let mut task = task(vec![A.to_string(), own_did()]);
        let err = error_of(task.answer(request("t0ken", &own_did())));
        assert!(err.contains("own listener"), "{err}");
        task.inbound.hops = MAX_HOPS;
        let err = error_of(task.answer(request("t0ken", A)));
        assert!(err.contains("the most a listener sends on"), "{err}");
        assert_eq!(task.in_flight.load(Ordering::SeqCst), 0);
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
        assert!(refuse_listener_owned_flags(&[]).is_ok());
        let err = refuse_listener_owned_flags(&["--runtime", "--a2a-url"])
            .unwrap_err()
            .to_string();
        assert!(err.ends_with("drop --runtime, --a2a-url"), "{err}");
        let err = refuse_listener_owned_flags(&["--timeout"])
            .unwrap_err()
            .to_string();
        assert!(err.ends_with("drop --timeout"), "{err}");
    }

    #[test]
    fn the_settings_come_from_the_environment() {
        let peers = format!("{A},{B},spec");
        let env = Env::set(&[
            (ENABLE_ENV, None),
            (PEERS_ENV, os(&peers)),
            ("SLIM_MEMBER_DIDS", os(A)),
            ("AGENTBRIDGE_SLIM_ADMISSION", None),
            ("SLIM_ENDPOINT", None),
        ]);
        assert_eq!(Settings::from_env("initiator", None, None), None);
        drop(env);
        let env = Env::set(&[
            (ENABLE_ENV, os("1")),
            (PEERS_ENV, os(&peers)),
            ("SLIM_MEMBER_DIDS", os(A)),
            ("AGENTBRIDGE_SLIM_ADMISSION", None),
            ("SLIM_ENDPOINT", None),
        ]);
        let settings = Settings::from_env("initiator", Some(A), Some("node:1")).unwrap();
        assert_eq!(
            settings,
            Settings {
                agent_id: "initiator".to_string(),
                own_did: Some(A.to_string()),
                endpoint: "node:1".to_string(),
                allowed: vec![A.to_string(), B.to_string()],
                ignored: 1,
                not_members: 1,
            }
        );
        // Open admission reaches a DID that isn't a member.
        drop(env);
        let _env = Env::set(&[
            (ENABLE_ENV, os("1")),
            (PEERS_ENV, os(&peers)),
            ("SLIM_MEMBER_DIDS", None),
            ("AGENTBRIDGE_SLIM_ADMISSION", os("open")),
            ("SLIM_ENDPOINT", None),
        ]);
        let open = Settings::from_env("initiator", None, Some("node:1")).unwrap();
        assert_eq!(open.not_members, 0);
        // No SLIM node of the listener's own: none, whatever SLIM_ENDPOINT says.
        std::env::set_var("SLIM_ENDPOINT", "env:2");
        assert_eq!(Settings::from_env("initiator", None, None), None);
    }

    #[test]
    fn a_name_is_a_listener_on_this_host_and_its_did_must_be_listed() {
        let root = Root::new();
        let _env = Env::set(&[("AGENTBRIDGE_TMP_DIR", Some(root.0.as_os_str()))]);
        let _lease = LocalAdapterRegistry::from_env()
            .publish(&agentbridge::local_registry::LocalAdapterRecord {
                name: "spec".to_string(),
                did: B.to_string(),
                slim_endpoint: "127.0.0.1:1".to_string(),
                a2a_url: String::new(),
                a2a_binding: Default::default(),
                pid: std::process::id(),
                slim_name: String::new(),
            })
            .unwrap();
        let task = task(vec![A.to_string()]);
        let err = error_of(task.answer(request("t0ken", "spec")));
        assert!(err.contains(B) && err.contains("isn't a peer"), "{err}");
        let err = error_of(task.answer(request("t0ken", "ghost")));
        assert!(err.contains("'ghost' isn't a listener on this host"), "{err}");
    }

    #[test]
    fn a_listed_peer_gets_the_task_or_the_reason_it_wasnt_sent() {
        let root = Root::new();
        let missing = root.0.join("no-dirctl");
        // No Directory to ask: the task goes to the DID's SLIM name, and
        // without the agent's key it can't be signed.
        let _env = Env::set(&[
            ("AGENTBRIDGE_TMP_DIR", Some(root.0.as_os_str())),
            ("AGENTBRIDGE_DIRCTL_BINARY", Some(missing.as_os_str())),
            ("POLIS_HUMAN_SEED", None),
            ("POLIS_AGENT_KEY", None),
        ]);
        let err = error_of(task(vec![A.to_string()]).answer(request("t0ken", A)));
        assert!(err.contains("POLIS_HUMAN_SEED or POLIS_AGENT_KEY"), "{err}");
    }

    #[test]
    fn the_harness_env_is_read_from_the_process() {
        let _env = Env::set(&[
            (LISTENER_DELEGATE_SOCKET_ENV, os("/t/s")),
            (LISTENER_DELEGATE_TOKEN_ENV, os("tk")),
            ("POLIS_HUMAN_SEED", None),
            ("POLIS_AGENT_KEY", None),
        ]);
        assert_eq!(from_harness_env(), Some((PathBuf::from("/t/s"), "tk".to_string())));
    }

    /// A listener at `path` that answers one connection with `reply` and
    /// hands back the request it read.
    fn fake_listener(path: &Path, reply: Vec<u8>) -> std::thread::JoinHandle<String> {
        use std::io::{BufRead as _, BufReader, Write as _};
        let listener = UnixListener::bind(path).unwrap();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            (&stream).write_all(&reply).unwrap();
            line
        })
    }

    fn line_of(answer: &Answer) -> Vec<u8> {
        let mut line = serde_json::to_vec(answer).unwrap();
        line.push(b'\n');
        line
    }

    #[test]
    fn the_client_sends_the_request_and_prints_or_reports_the_answer() {
        let root = Root::new();
        let mut env: Vec<(&'static str, Option<&std::ffi::OsStr>)> =
            DELEGATE_SESSION_ENV.iter().map(|&key| (key, None)).collect();
        // The first session variable with a value, trimmed.
        env[0].1 = os(" ");
        env[1].1 = os(" s1 ");
        let _env = Env::set(&env);
        let sent = Answer::Sent {
            peer: "spec".to_string(),
            did: A.to_string(),
            delivery: Delivery {
                task_id: "task-2".to_string(),
                elapsed_ms: 1.0,
                response: Some("done".to_string()),
            },
        };
        let path = root.0.join("sent");
        let listener = fake_listener(&path, line_of(&sent));
        run_client(&path, "tk".to_string(), "do it", "spec", Some("ctx"), &[]).unwrap();
        let request: Request = serde_json::from_str(&listener.join().unwrap()).unwrap();
        assert_eq!(
            request,
            Request {
                token: "tk".to_string(),
                to: "spec".to_string(),
                prompt: "do it".to_string(),
                context_id: Some("ctx".to_string()),
                session: Some((DELEGATE_SESSION_ENV[1].to_string(), "s1".to_string())),
            }
        );
        let path = root.0.join("refused");
        let listener = fake_listener(&path, line_of(&refused("not now")));
        let err = run_client(&path, "tk".to_string(), "do it", A, None, &[])
            .unwrap_err()
            .to_string();
        assert!(err.contains("didn't send the task: not now"), "{err}");
        listener.join().unwrap();
        // Flags the listener decides are refused before anything is asked.
        let err = run_client(&path, "tk".to_string(), "p", A, None, &["--agent-id"])
            .unwrap_err()
            .to_string();
        assert!(err.contains("drop --agent-id"), "{err}");
    }

    #[test]
    fn the_client_reports_an_answer_it_cant_read() {
        let root = Root::new();
        for (name, reply, expected) in [
            ("utf8", b"\xff\n".to_vec(), "couldn't read the listener's answer"),
            ("json", b"not json\n".to_vec(), "the listener's answer isn't one"),
            // Closed before the whole answer: the task ended while it waited.
            ("none", Vec::new(), "closed without a whole answer"),
            ("cut", br#"{"refused":"#.to_vec(), "closed without a whole answer"),
        ] {
            let path = root.0.join(name);
            let listener = fake_listener(&path, reply);
            let err = ask(&path, &request("tk", A)).unwrap_err();
            assert!(err.contains(expected), "{err}");
            listener.join().unwrap();
        }
    }

    #[test]
    fn the_socket_answers_while_the_task_runs_and_goes_away_after() {
        use std::io::{BufRead as _, BufReader, Write as _};
        let root = Root::new();
        let _env = Env::set(&[("AGENTBRIDGE_TMP_DIR", Some(root.0.as_os_str()))]);
        let settings = Settings {
            agent_id: "initiator".to_string(),
            own_did: None,
            endpoint: "127.0.0.1:1".to_string(),
            allowed: vec![A.to_string()],
            ignored: 0,
            not_members: 0,
        };
        let broker = Broker::start(settings, inbound()).unwrap();
        let env = broker.env();
        let socket = PathBuf::from(&env[0].1);
        let token = env[1].1.clone();
        assert!(socket.starts_with(&root.0), "{socket:?}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(socket.parent().unwrap()).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        assert!(error_of(ask(&socket, &request("wrong", A)).unwrap()).contains("token"));
        let err = error_of(ask(&socket, &request(&token, B)).unwrap());
        assert!(err.contains("isn't a peer"), "{err}");
        let raw = |bytes: &[u8]| {
            let mut stream = UnixStream::connect(&socket).unwrap();
            stream.write_all(bytes).unwrap();
            let mut reply = String::new();
            BufReader::new(&stream).read_line(&mut reply).unwrap();
            error_of(serde_json::from_str(&reply).unwrap())
        };
        assert!(raw(b"{}\n").contains("not a delegate request"));
        assert!(raw(b"\xff\n").contains("couldn't read the request"));
        let started = std::time::Instant::now();
        drop(broker);
        // Bounded loosely: a busy runner is slow, not wrong.
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        // Gone at once, or once the accept loop has closed the socket.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while socket.parent().unwrap().exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!socket.exists());
        assert!(!socket.parent().unwrap().exists());
        let err = ask(&socket, &request(&token, A)).unwrap_err();
        assert!(err.contains("may have ended"), "{err}");
    }

    #[test]
    fn a_socket_that_cant_be_opened_is_reported() {
        let root = Root::new();
        let settings = || task(Vec::new()).settings;
        let long = root.0.join("d".repeat(MAX_SOCKET_PATH));
        let mut env = Env::set(&[("AGENTBRIDGE_TMP_DIR", Some(long.as_os_str()))]);
        let err = Broker::start(settings(), inbound()).err().unwrap();
        assert!(err.contains("too long for a Unix socket"), "{err}");
        drop(env);
        let missing = root.0.join("missing");
        env = Env::set(&[("AGENTBRIDGE_TMP_DIR", Some(missing.as_os_str()))]);
        let err = Broker::start(settings(), inbound()).err().unwrap();
        assert!(err.contains("couldn't create"), "{err}");
        drop(env);
    }

    #[test]
    fn connections_past_the_cap_are_closed_unanswered() {
        use std::io::Read as _;
        let root = Root::new();
        let dir = root.0.join("d");
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("s");
        let listener = UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let task = Arc::new(task(vec![A.to_string()]));
        task.connections.store(MAX_CONNECTIONS, Ordering::SeqCst);
        let serving = std::thread::spawn({
            let task = Arc::clone(&task);
            let dir = dir.clone();
            move || serve(listener, task, dir)
        });
        let mut stream = UnixStream::connect(&path).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert_eq!(reply, "");
        assert_eq!(task.connections.load(Ordering::SeqCst), MAX_CONNECTIONS);
        // Under the cap it answers, and the connection is counted until then.
        task.connections.store(0, Ordering::SeqCst);
        let err = error_of(ask(&path, &request("t0ken", B)).unwrap());
        assert!(err.contains("isn't a peer"), "{err}");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while task.connections.load(Ordering::SeqCst) != 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(task.connections.load(Ordering::SeqCst), 0);
        // The task ending stops the loop, which removes the socket's directory.
        task.ended.store(true, Ordering::SeqCst);
        serving.join().unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn a_request_is_one_line_read_in_time_while_the_task_runs() {
        use std::io::Write as _;
        use std::time::{Duration, Instant};
        let running = AtomicBool::new(false);
        let read = |bytes: &[u8], max: usize| {
            let (ours, mut theirs) = UnixStream::pair().unwrap();
            theirs.write_all(bytes).unwrap();
            drop(theirs);
            read_request(&ours, &running, Duration::from_secs(5), max)
        };
        // One line, without what follows it; or what came before the end.
        assert_eq!(read(b"{}\nmore", 64).unwrap(), "{}\n");
        assert_eq!(read(b"{}", 64).unwrap(), "{}");
        let err = read(b"0123456789\n", 8).unwrap_err();
        assert!(err.contains("longer than 8 bytes"), "{err}");
        assert!(read(b"\xff\n", 64).unwrap_err().contains("couldn't read the request"));
        // A byte at a time, for far longer than the deadline: refused at the
        // deadline, well before the bytes stop.
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let trickle = std::thread::spawn(move || {
            for _ in 0..100 {
                if theirs.write_all(b" ").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let started = Instant::now();
        let err = read_request(&ours, &running, Duration::from_millis(300), 64).unwrap_err();
        assert!(err.contains("no whole request within 300ms"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        drop(ours);
        trickle.join().unwrap();
        // The task ending stops a read under way.
        let ended = Arc::new(AtomicBool::new(false));
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let ender = std::thread::spawn({
            let ended = Arc::clone(&ended);
            move || {
                std::thread::sleep(Duration::from_millis(50));
                ended.store(true, Ordering::SeqCst);
            }
        });
        let started = Instant::now();
        assert_eq!(
            read_request(&ours, &ended, Duration::from_secs(30), 64).unwrap_err(),
            TASK_ENDED
        );
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        ender.join().unwrap();
    }

    #[test]
    fn an_answer_is_written_in_time_while_the_task_runs() {
        use std::io::Read as _;
        use std::time::{Duration, Instant};
        let running = AtomicBool::new(false);
        let answer = vec![b'x'; 1 << 20];
        // Read whole.
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let reader = std::thread::spawn(move || {
            let mut got = Vec::new();
            theirs.read_to_end(&mut got).map(|_| got.len())
        });
        write_answer(&ours, &answer, &running, Duration::from_secs(30)).unwrap();
        drop(ours);
        assert_eq!(reader.join().unwrap().unwrap(), answer.len());
        // After the task has ended, an answer that goes through at once is
        // still written.
        let ended = AtomicBool::new(true);
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        write_answer(&ours, b"{}\n", &ended, Duration::from_secs(30)).unwrap();
        drop(ours);
        let mut got = Vec::new();
        theirs.read_to_end(&mut got).unwrap();
        assert_eq!(got, b"{}\n");
        // The rest needs a write that waits for the reader: Windows takes a
        // whole 1 MiB answer at once, so the socket is filled first.
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        #[cfg(windows)]
        if !fill(&ours) {
            eprintln!("skipped: the socket took {FILL_CAP} bytes without making a write wait");
            return;
        }
        // A Unix socket holds far less than FILL_CAP.
        #[cfg(not(windows))]
        assert!(fill(&ours));
        // Read a byte at a time: refused at the deadline, well before the
        // reader stops.
        let stop = Arc::new(AtomicBool::new(false));
        let trickle = std::thread::spawn({
            let stop = Arc::clone(&stop);
            move || {
                let mut byte = [0u8; 1];
                for _ in 0..100 {
                    if stop.load(Ordering::SeqCst) || !matches!(theirs.read(&mut byte), Ok(1)) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
        let started = Instant::now();
        let err = write_answer(&ours, &answer, &running, Duration::from_millis(300)).unwrap_err();
        assert!(err.contains("not read within 300ms"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        stop.store(true, Ordering::SeqCst);
        drop(ours);
        trickle.join().unwrap();
        // The task ending stops a write waiting for the reader.
        let ended = Arc::new(AtomicBool::new(false));
        let (ours, _theirs) = UnixStream::pair().unwrap();
        assert!(fill(&ours));
        let ender = std::thread::spawn({
            let ended = Arc::clone(&ended);
            move || {
                std::thread::sleep(Duration::from_millis(50));
                ended.store(true, Ordering::SeqCst);
            }
        });
        let started = Instant::now();
        assert_eq!(
            write_answer(&ours, &answer, &ended, Duration::from_secs(30)).unwrap_err(),
            TASK_ENDED
        );
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        ender.join().unwrap();
    }

    /// On Unix the write fails with a broken pipe; Windows isn't checked.
    #[cfg(unix)]
    #[test]
    fn writing_to_a_harness_that_closed_its_end_fails() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        drop(theirs);
        let running = AtomicBool::new(false);
        let err = write_answer(&ours, b"{}\n", &running, std::time::Duration::from_secs(5))
            .unwrap_err();
        assert!(err.starts_with("couldn't write the answer: "), "{err}");
    }

    /// Most a test fills a socket with, waiting for a write to block.
    const FILL_CAP: usize = 64 << 20;

    /// Write to `stream` until a write would wait for the reader, so the
    /// next one does; `false` if up to [`FILL_CAP`] bytes went in without that.
    fn fill(mut stream: &UnixStream) -> bool {
        use std::io::ErrorKind::WouldBlock;
        use std::io::Write as _;
        stream.set_nonblocking(true).unwrap();
        let chunk = [0u8; 64 << 10];
        // A write that doesn't wait isn't interrupted: any error but WouldBlock fails.
        (0..FILL_CAP / chunk.len()).any(|_| match stream.write(&chunk) {
            Ok(_) => false,
            Err(e) => {
                assert_eq!(e.kind(), WouldBlock, "couldn't fill the socket: {e}");
                true
            }
        })
    }
}
