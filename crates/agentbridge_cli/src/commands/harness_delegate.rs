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
//! sends the task signed as its agent to a peer `AGENTBRIDGE_HARNESS_DELEGATE_PEERS`
//! allows, logs it with the inbound task, and hands the reply back. The
//! socket and the token go away when the task ends.

use std::path::{Path, PathBuf};

use agentbridge::adapters::profile::{
    DELEGATE_SESSION_ENV, LISTENER_DELEGATE_SOCKET_ENV, LISTENER_DELEGATE_TOKEN_ENV,
};
use agentbridge::member_source::CandidateMember;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::delegate::{self, Delivery, Found};

/// Turns onward sends for the harness on (`1` or `true`).
pub(crate) const ENABLE_ENV: &str = "AGENTBRIDGE_HARNESS_DELEGATE";
/// The peers the listener sends to for its harness: DIDs, or names of
/// listeners on this host. `SLIM_MEMBER_DIDS` when unset or blank.
pub(crate) const PEERS_ENV: &str = "AGENTBRIDGE_HARNESS_DELEGATE_PEERS";
/// Longest request a harness may send.
#[cfg(unix)]
const MAX_REQUEST_BYTES: u64 = 4 << 20;
/// How long a harness has to send its request once connected.
#[cfg(unix)]
const REQUEST_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// The dir-runtime names are looked up in, as `delegate --runtime` defaults to.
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
    /// `--context-id`, if the harness gave one.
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
}

impl Settings {
    /// For a listener signing as `agent_id` on `slim_endpoint` (else
    /// `SLIM_ENDPOINT`), from [`ENABLE_ENV`] and [`PEERS_ENV`].
    pub(crate) fn from_env(agent_id: &str, slim_endpoint: Option<&str>) -> Option<Self> {
        enabled(std::env::var(ENABLE_ENV).ok().as_deref()).then(|| Self {
            agent_id: agent_id.to_string(),
            endpoint: slim_endpoint
                .map(str::to_string)
                .or_else(|| std::env::var("SLIM_ENDPOINT").ok())
                .unwrap_or_else(|| "127.0.0.1:47357".to_string()),
            allowed: allowed_peers(
                std::env::var(PEERS_ENV).ok().as_deref(),
                std::env::var("SLIM_MEMBER_DIDS").ok().as_deref(),
            ),
        })
    }

    /// One line for the listener's startup log.
    pub(crate) fn describe(&self) -> String {
        let n = self.allowed.len();
        format!(
            "onward sends for the harness: on, to {n} peer{} ({PEERS_ENV} or SLIM_MEMBER_DIDS)",
            if n == 1 { "" } else { "s" }
        )
    }
}

fn enabled(raw: Option<&str>) -> bool {
    raw.map(str::trim)
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

fn allowed_peers(peers: Option<&str>, members: Option<&str>) -> Vec<String> {
    peers
        .filter(|p| !p.trim().is_empty())
        .or(members)
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// `peer` is one the listener may send to for its harness: its DID is on
/// the list, or the name asked for (or its own) is and it is a listener on
/// this host. A name never vouches for a DID the Directory or dir-runtime
/// reports.
fn is_allowed(allowed: &[String], to: &str, peer: &CandidateMember, found: Found) -> bool {
    allowed.iter().any(|entry| {
        *entry == peer.did || (found == Found::Local && (entry == to || *entry == peer.name))
    })
}

/// The context of an onward send: as `delegate` picks it from `--context-id`
/// or the harness's session, else one per inbound context and peer, so the
/// rounds of one conversation with a peer stay in one context there.
fn context_for(request: &Request, peer_did: &str, inbound_context: &str) -> Option<String> {
    let session = |key: &str| {
        request
            .session
            .as_ref()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    delegate::delegate_context_id(request.context_id.as_deref(), peer_did, session).or_else(|| {
        let mut hash = Sha256::new();
        hash.update(b"agentbridge/harness-delegate-context/v1\0");
        hash.update(peer_did.as_bytes());
        hash.update(b"\0");
        hash.update(inbound_context.as_bytes());
        Some(URL_SAFE_NO_PAD.encode(hash.finalize()))
    })
}

/// Equal without saying where they differ.
fn same_token(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// What one task's socket answers with.
struct Task {
    settings: Settings,
    token: String,
    inbound_task: String,
    inbound_context: String,
}

impl Task {
    fn answer(&self, request: Request) -> Answer {
        if !same_token(&request.token, &self.token) {
            return Answer::Refused {
                error: "the token isn't this task's".to_string(),
            };
        }
        self.send(&request)
            .unwrap_or_else(|error| Answer::Refused { error })
    }

    fn send(&self, request: &Request) -> Result<Answer, String> {
        let agent = &self.settings.agent_id;
        let inbound = &self.inbound_task;
        if self.settings.allowed.is_empty() {
            return Err(format!(
                "{PEERS_ENV} and SLIM_MEMBER_DIDS are empty, so this listener sends to no one \
                 for its harness"
            ));
        }
        let (peer, found) = delegate::resolve_delegate_peer(&request.to, None, None, RUNTIME)
            .map_err(|e| e.to_string())?;
        if !is_allowed(&self.settings.allowed, &request.to, &peer, found) {
            println!(
                "┌─ A2A client [{agent}] → {} for task {inbound}\n│  refused: not in {PEERS_ENV}\n└─────────────────────────────────────────────────────────",
                request.to
            );
            return Err(format!(
                "'{}' ({}) isn't a peer this listener sends to for its harness: {PEERS_ENV} \
                 (or else SLIM_MEMBER_DIDS) lists those",
                request.to, peer.did
            ));
        }
        let context = context_for(request, &peer.did, &self.inbound_context);
        tracing::info!(
            inbound.task_id = %inbound,
            peer.did = %peer.did,
            "sending a task for the harness"
        );
        println!(
            "\n┌─ A2A client [{agent}] → {} ({}) for task {inbound}\n│  {}\n└─────────────────────────────────────────────────────────",
            peer.name,
            peer.did,
            request.prompt.lines().next().unwrap_or("").chars().take(120).collect::<String>()
        );
        let binder = agentbridge::human_binding::flags_or_env_binder(
            None,
            None,
            agent.clone(),
            std::sync::Arc::new(|_| {}),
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
            false,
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
                    did: peer.did,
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

/// One task's socket: open while the harness runs, removed on drop.
pub(crate) struct Broker {
    path: PathBuf,
    token: String,
    #[cfg(unix)]
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(unix)]
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Broker {
    /// Open the socket for the inbound task `inbound_task` in context
    /// `inbound_context`, in `AGENTBRIDGE_TMP_DIR` (else the system's).
    #[cfg(unix)]
    pub(crate) fn start(
        settings: Settings,
        inbound_task: &str,
        inbound_context: &str,
    ) -> Result<Self, String> {
        use std::os::unix::fs::PermissionsExt as _;
        use std::os::unix::net::UnixListener;
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;

        let dir = agentbridge_transport_slim::env::var_os(&agentbridge_transport_slim::env::TMP_DIR)
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let id = uuid::Uuid::new_v4().simple().to_string();
        let path = dir.join(format!("ab-d-{}.sock", &id[..12]));
        if path.as_os_str().len() > MAX_SOCKET_PATH {
            return Err(format!(
                "{} is too long for a Unix socket: set AGENTBRIDGE_TMP_DIR to a shorter directory",
                path.display()
            ));
        }
        let listener = UnixListener::bind(&path)
            .map_err(|e| format!("couldn't open {}: {e}", path.display()))?;
        if let Err(e) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)) {
            let _ = std::fs::remove_file(&path);
            return Err(format!("couldn't restrict {}: {e}", path.display()));
        }
        let token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let task = Arc::new(Task {
            settings,
            token: token.clone(),
            inbound_task: inbound_task.to_string(),
            inbound_context: inbound_context.to_string(),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let serving = {
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("harness-delegate".to_string())
                .spawn(move || serve(listener, task, stop))
        };
        match serving {
            Ok(thread) => Ok(Self {
                path,
                token,
                stop,
                thread: Some(thread),
            }),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(format!("couldn't start serving {}: {e}", path.display()))
            }
        }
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
        #[cfg(unix)]
        {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            // Wake the accept loop so it sees the stop.
            let _ = std::os::unix::net::UnixStream::connect(&self.path);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Answer each connection on a thread of its own, until `stop`. A send
/// already under way when the task ends still finishes.
#[cfg(unix)]
fn serve(
    listener: std::os::unix::net::UnixListener,
    task: std::sync::Arc<Task>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    for conn in listener.incoming() {
        if stop.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        let Ok(stream) = conn else { continue };
        let task = std::sync::Arc::clone(&task);
        let _ = std::thread::Builder::new()
            .name("harness-delegate-send".to_string())
            .spawn(move || answer_connection(stream, &task));
    }
}

#[cfg(unix)]
fn answer_connection(stream: std::os::unix::net::UnixStream, task: &Task) {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    let _ = stream.set_read_timeout(Some(REQUEST_READ_TIMEOUT));
    let mut line = String::new();
    let read = BufReader::new((&stream).take(MAX_REQUEST_BYTES)).read_line(&mut line);
    let answer = match read {
        Ok(_) => match serde_json::from_str::<Request>(&line) {
            Ok(request) => task.answer(request),
            Err(e) => Answer::Refused {
                error: format!("not a delegate request: {e}"),
            },
        },
        Err(e) => Answer::Refused {
            error: format!("couldn't read the request: {e}"),
        },
    };
    let mut out = &stream;
    if serde_json::to_writer(&mut out, &answer).is_ok() {
        let _ = out.write_all(b"\n");
    }
}

/// The listener's socket and token, when this process runs in a harness a
/// listener started with onward sends on, and holds no agent key of its own.
pub(crate) fn from_harness_env() -> Option<(PathBuf, String)> {
    let socket = std::env::var_os(LISTENER_DELEGATE_SOCKET_ENV).filter(|s| !s.is_empty())?;
    let has_key = ["POLIS_HUMAN_SEED", "POLIS_AGENT_KEY"]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty()));
    if has_key {
        return None;
    }
    let token = std::env::var(LISTENER_DELEGATE_TOKEN_ENV).unwrap_or_default();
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
    if a2a_url.is_some() || a2a_binding.is_some() || has_binding_flags {
        anyhow::bail!(
            "this harness sends through its listener ({LISTENER_DELEGATE_SOCKET_ENV}), which \
             picks the peer's address and the human binding: drop --a2a-url, --a2a-binding, \
             --certificate and --human-key"
        );
    }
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

    fn member(name: &str, did: &str) -> CandidateMember {
        CandidateMember {
            name: name.to_string(),
            did: did.to_string(),
            slim_endpoint: None,
            a2a_url: None,
            a2a_binding: None,
            slim_name: None,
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
    fn the_peers_default_to_the_member_list() {
        assert_eq!(
            allowed_peers(Some("did:key:zA, spec ,"), Some("did:key:zB")),
            vec!["did:key:zA", "spec"]
        );
        assert_eq!(allowed_peers(None, Some("did:key:zB,did:key:zC")), vec!["did:key:zB", "did:key:zC"]);
        assert_eq!(allowed_peers(Some("  "), Some("did:key:zB")), vec!["did:key:zB"]);
        assert!(allowed_peers(None, None).is_empty());
    }

    #[test]
    fn a_name_allows_only_a_listener_on_this_host() {
        let allowed = vec!["did:key:zA".to_string(), "spec".to_string()];
        // A listed DID, however it was found.
        for found in [Found::Local, Found::Directory, Found::Runtime, Found::Named] {
            assert!(is_allowed(&allowed, "did:key:zA", &member("did:key:zA", "did:key:zA"), found));
            assert!(is_allowed(&allowed, "alpha", &member("alpha", "did:key:zA"), found));
        }
        // A listed name: its lease, not what the Directory or dir-runtime says.
        assert!(is_allowed(&allowed, "spec", &member("spec", "did:key:zS"), Found::Local));
        assert!(!is_allowed(&allowed, "spec", &member("spec", "did:key:zS"), Found::Directory));
        assert!(!is_allowed(&allowed, "spec", &member("spec", "did:key:zS"), Found::Runtime));
        // Neither.
        assert!(!is_allowed(&allowed, "other", &member("other", "did:key:zO"), Found::Local));
    }

    #[test]
    fn rounds_of_one_conversation_with_a_peer_share_a_context() {
        let request = |context_id: Option<&str>, session: Option<(&str, &str)>| Request {
            token: String::new(),
            to: "spec".to_string(),
            prompt: "round".to_string(),
            context_id: context_id.map(str::to_string),
            session: session.map(|(k, v)| (k.to_string(), v.to_string())),
        };
        let a = context_for(&request(None, None), "did:key:zS", "inbound-1");
        assert_eq!(a, context_for(&request(None, None), "did:key:zS", "inbound-1"));
        assert_ne!(a, context_for(&request(None, None), "did:key:zS", "inbound-2"));
        assert_ne!(a, context_for(&request(None, None), "did:key:zT", "inbound-1"));
        // --context-id wins; then the harness's session, as for delegate.
        assert_eq!(
            context_for(&request(Some("ctx"), None), "did:key:zS", "inbound-1").as_deref(),
            Some("ctx")
        );
        let session = Some(("CLAUDE_CODE_SESSION_ID", "s1"));
        assert_eq!(
            context_for(&request(None, session), "did:key:zS", "inbound-1"),
            delegate::delegate_context_id(None, "did:key:zS", |key| {
                (key == "CLAUDE_CODE_SESSION_ID").then(|| "s1".to_string())
            })
        );
    }

    #[test]
    fn tokens_compare_whole() {
        assert!(same_token("abc", "abc"));
        assert!(!same_token("abc", "abd"));
        assert!(!same_token("abc", "abcd"));
        assert!(!same_token("", "a"));
    }

    #[cfg(unix)]
    #[test]
    fn a_request_with_the_wrong_token_or_to_no_allowed_peer_is_refused_and_the_socket_goes_away() {
        let _lock = super::super::test_env_lock();
        // A short directory: the socket path has a length limit.
        let dir = PathBuf::from("/tmp")
            .join(format!("ab-t-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        std::fs::create_dir_all(&dir).unwrap();
        let prev = std::env::var_os("AGENTBRIDGE_TMP_DIR");
        std::env::set_var("AGENTBRIDGE_TMP_DIR", &dir);
        let settings = Settings {
            agent_id: "initiator".to_string(),
            endpoint: "127.0.0.1:1".to_string(),
            allowed: Vec::new(),
        };
        let broker = Broker::start(settings, "task-1", "ctx-1").unwrap();
        let env = broker.env();
        let socket = PathBuf::from(&env[0].1);
        let token = env[1].1.clone();
        assert!(socket.starts_with(&dir), "{socket:?}");
        let request = |token: &str| Request {
            token: token.to_string(),
            to: "did:key:zS".to_string(),
            prompt: "hello".to_string(),
            context_id: None,
            session: None,
        };
        match ask(&socket, &request("wrong")).unwrap() {
            Answer::Refused { error } => assert!(error.contains("token"), "{error}"),
            other => panic!("{other:?}"),
        }
        match ask(&socket, &request(&token)).unwrap() {
            Answer::Refused { error } => assert!(error.contains("sends to no one"), "{error}"),
            other => panic!("{other:?}"),
        }
        drop(broker);
        assert!(!socket.exists());
        let err = ask(&socket, &request(&token)).unwrap_err();
        assert!(err.contains("may have ended"), "{err}");
        match prev {
            Some(v) => std::env::set_var("AGENTBRIDGE_TMP_DIR", v),
            None => std::env::remove_var("AGENTBRIDGE_TMP_DIR"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
