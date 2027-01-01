// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! The CONCORD broadcast channel over A2A Collaborate on SLIM.
//!
//! Each member runs two halves, as in `agentbridge slim a2a-collaborate`: a
//! listener that receives what the others broadcast, and a group channel that
//! broadcasts its own messages to every peer, one Collaborate call per
//! message. [`CollaborateChannel`] holds both on a thread of its own and gives
//! the node the blocking [`Channel`] it expects.
//!
//! A message names its author in `from=`, which the author writes itself. The
//! listener has the sender the session proves, and a message is taken only
//! when that sender is the member it names (see [`Senders`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use a2a::Message;
use agentbridge::concord::binding;
use agentbridge::concord::channel::Channel;
use agentbridge::concord::ioc_concord::wire::{locate, peek};
use futures::channel::mpsc as async_mpsc;
use futures::StreamExt;
use agentbridge_a2a::{CollaborateGroup, CollaborateGroupConfig};
use agentbridge_transport_slim::auth::SlimAuth;
use slim_bindings::ClientConfig;
use tokio::runtime::Builder as TokioRuntimeBuilder;

use super::egress;

/// How long `connect` waits for the channel to come up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long dropping the channel waits for the messages still queued to be
/// sent, beyond the time limit of one Collaborate call, which the last of
/// them may take in full.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(15);

/// How long `flush` waits once the member is stopping: long enough to tell
/// the group it left, not to wait out a call.
const STOP_FLUSH_TIMEOUT: Duration = Duration::from_secs(5);

/// The most characters of a dropped message's `from=` that reach the log.
const MAX_LOGGED_FROM_CHARS: usize = 64;

/// What a member needs to join the group.
pub struct CollaborateConfig {
    /// How this process reaches the SLIM node, with its transport security.
    pub client: ClientConfig,
    /// How this member proves who it is.
    pub auth: SlimAuth,
    /// This member's agent id.
    pub agent_id: String,
    /// The agent ids of the other members.
    pub peers: Vec<String>,
    /// The time limit of the Collaborate call, or none.
    pub timeout: Option<Duration>,
    /// The DID each peer that has one known ahead is pinned to; see [`Senders`].
    pub peer_dids: HashMap<String, String>,
}

impl CollaborateConfig {
    pub fn new(client: ClientConfig, auth: SlimAuth, agent_id: &str, peers: &[String]) -> Self {
        Self {
            client,
            auth,
            agent_id: agent_id.to_string(),
            peers: peers.to_vec(),
            timeout: None,
            peer_dids: HashMap::new(),
        }
    }
}

/// Who may write as which member.
///
/// A member is known by the DID it is pinned to or, when it has none, by the
/// sender of its first message, and a sender writes as one member only. A
/// pinned member is what the session proves; an unpinned one (its key
/// injected with `POLIS_AGENT_KEY`, or another human's agent) holds from its
/// first message on: no other member can write as it after that.
struct Senders {
    /// Each peer's agent id, and the sender it is known by once known.
    known: HashMap<String, Option<String>>,
}

impl Senders {
    fn new(peers: &[String], pinned: &HashMap<String, String>) -> Self {
        let known = peers
            .iter()
            .map(|peer| (peer.clone(), pinned.get(peer).cloned()))
            .collect();
        Self { known }
    }

    /// Whether `sender` may write as `from`. A member not known yet is known
    /// by `sender` from now on.
    fn admit(&mut self, from: &str, sender: &str) -> bool {
        match self.known.get(from) {
            None => false,
            Some(Some(known)) => known == sender,
            Some(None) => {
                if self.known.values().flatten().any(|known| known == sender) {
                    return false;
                }
                self.known
                    .insert(from.to_string(), Some(sender.to_string()));
                true
            }
        }
    }
}

/// The CONCORD messages of `message` that `sender` wrote as the member each
/// one names. The rest are dropped: a member could otherwise open or cancel
/// a run, score, or write into a harness's prompt as another.
fn attributed(message: &Message, sender: Option<&str>, senders: &Mutex<Senders>) -> Vec<String> {
    let mut senders = senders.lock().unwrap_or_else(PoisonError::into_inner);
    binding::texts(message)
        .into_iter()
        .filter(|text| {
            let from = locate(text)
                .ok()
                .and_then(peek)
                .and_then(|info| info.attrs.get("from").cloned());
            let taken = match (from.as_deref(), sender) {
                (Some(from), Some(sender)) => senders.admit(from, sender),
                _ => false,
            };
            if !taken {
                let from: Option<String> =
                    from.map(|from| from.chars().take(MAX_LOGGED_FROM_CHARS).collect());
                tracing::warn!(
                    ?from,
                    ?sender,
                    "concord: dropping a message its sender did not write as the member it names"
                );
            }
            taken
        })
        .collect()
}

/// How long `flush` waits, when one call may take `timeout`.
fn flush_wait(timeout: Option<Duration>) -> Duration {
    timeout.map_or(FLUSH_TIMEOUT, |limit| limit + FLUSH_TIMEOUT)
}

/// The SLIM name a member of a CONCORD group answers to: the listener name
/// `register` already uses for the agent.
pub fn member_name(agent_id: &str) -> String {
    if agent_id.contains('/') {
        agent_id.to_string()
    } else {
        format!("agntcy/agentbridge/{agent_id}-a2a")
    }
}

/// One member's end of a CONCORD group.
pub struct CollaborateChannel {
    inbound: mpsc::Receiver<String>,
    outbound: Option<async_mpsc::UnboundedSender<Message>>,
    /// Told when everything queued has been sent.
    drained: mpsc::Receiver<()>,
    /// The first broadcast that failed and was not reported yet.
    failed: Arc<Mutex<Option<String>>>,
    /// How long `flush` waits for `drained`.
    flush_wait: Duration,
    /// Set when the member is stopping, so `flush` doesn't wait long.
    stopping: Arc<AtomicBool>,
}

impl CollaborateChannel {
    /// Join the group. Returns once the listener is up; the group session to
    /// the peers opens with the first broadcast, and a call made before a peer
    /// has joined is held until it has.
    pub fn connect(config: CollaborateConfig) -> Result<Self, String> {
        let (inbound_tx, inbound) = mpsc::channel();
        let (outbound, outbound_rx) = async_mpsc::unbounded();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (drained_tx, drained) = mpsc::channel();
        let failed = Arc::new(Mutex::new(None));
        let flush_wait = flush_wait(config.timeout);
        let failed_in = Arc::clone(&failed);
        thread::Builder::new()
            .name(format!("concord-{}", config.agent_id))
            .spawn(move || {
                run(
                    config,
                    inbound_tx,
                    outbound_rx,
                    ready_tx,
                    drained_tx,
                    failed_in,
                )
            })
            .map_err(|e| format!("failed to start the group thread: {e}"))?;
        ready_rx
            .recv_timeout(CONNECT_TIMEOUT)
            .map_err(|_| "the group channel did not come up in time".to_string())??;
        Ok(Self {
            inbound,
            outbound: Some(outbound),
            drained,
            failed,
            flush_wait,
            stopping: Arc::default(),
        })
    }

    /// Set this when the member is stopping: dropping the channel then waits
    /// at most a few seconds for what is still queued.
    pub fn stopping(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stopping)
    }

    fn take_failure(&self) -> Option<String> {
        self.failed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

impl CollaborateChannel {
    /// Close the channel for sending and wait for the messages still queued to
    /// be sent. An error when they were not all sent in time, or one failed.
    pub fn flush(&mut self) -> Result<(), String> {
        // closing the queue lets the thread send what is left and say so
        self.outbound = None;
        let wait = if self.stopping.load(Ordering::SeqCst) {
            self.flush_wait.min(STOP_FLUSH_TIMEOUT)
        } else {
            self.flush_wait
        };
        if self.drained.recv_timeout(wait).is_err() {
            return Err("the last messages were not all sent in time".to_string());
        }
        self.take_failure().map_or(Ok(()), Err)
    }
}

impl Drop for CollaborateChannel {
    /// Send what is still queued before the member goes: a node that ends the
    /// run right after broadcasting its last message (the result, for the
    /// agent that reports it) would otherwise take the message down with its
    /// process, and the others would wait for it forever.
    fn drop(&mut self) {
        if self.outbound.is_none() {
            return;
        }
        if let Err(error) = self.flush() {
            tracing::warn!(%error, "concord: the last messages may not have been sent");
        }
    }
}

impl Channel for CollaborateChannel {
    fn broadcast(&mut self, text: &str) -> Result<(), String> {
        self.outbound
            .as_ref()
            .ok_or_else(|| "the group channel is closed".to_string())?
            .unbounded_send(binding::message(text))
            .map_err(|_| "the group channel is closed".to_string())
    }

    /// A broadcast that failed since the last call is its error: the node
    /// learns of it here, as sending only queues a message. What has arrived
    /// comes first, so a result already received is not lost to it.
    fn recv(&mut self, wait: Duration) -> Result<Option<String>, String> {
        if let Ok(text) = self.inbound.try_recv() {
            return Ok(Some(text));
        }
        if let Some(error) = self.take_failure() {
            return Err(format!("a message was not sent to the group: {error}"));
        }
        match self.inbound.recv_timeout(wait) {
            Ok(text) => Ok(Some(text)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err("the group channel is closed".to_string()),
        }
    }
}

/// Keep the failure of a broadcast for the node to hear of, unless one it
/// has not heard of yet is kept already.
fn record_failure(failed: &Mutex<Option<String>>, error: String) {
    tracing::warn!(%error, "concord: a message was not broadcast");
    failed
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert(error);
}

/// The thread of a member: connect, listen, and broadcast until the channel
/// is dropped or the group call ends.
fn run(
    config: CollaborateConfig,
    inbound: mpsc::Sender<String>,
    outbound: async_mpsc::UnboundedReceiver<Message>,
    ready: mpsc::Sender<Result<(), String>>,
    drained: mpsc::Sender<()>,
    failed: Arc<Mutex<Option<String>>>,
) {
    let ready_in = ready.clone();
    let result = (|| -> Result<(), String> {
        let CollaborateConfig {
            client,
            auth,
            agent_id,
            peers,
            timeout,
            peer_dids,
        } = config;
        let senders = Mutex::new(Senders::new(&peers, &peer_dids));
        let runtime = TokioRuntimeBuilder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("failed to create a tokio runtime: {e}"))?;
        let group = CollaborateGroup::join(
            runtime.handle(),
            CollaborateGroupConfig {
                client,
                auth,
                service_name: format!("agentbridge-concord-{agent_id}-{}", std::process::id()),
                local_name: member_name(&agent_id),
                peers: peers.iter().map(|p| member_name(p)).collect(),
                session_id: "concord-collaborate".to_string(),
                agent_id,
                verifier: egress::policy(),
            },
            move |message, sender| {
                for text in attributed(&message, sender, &senders) {
                    // the node is gone: nobody to tell
                    let _ = inbound.send(text);
                }
            },
        )?;
        let server = group.server();

        runtime.block_on(async {
            let serving = {
                let server = server.clone();
                tokio::spawn(async move { server.serve().await })
            };
            let _ = ready_in.send(Ok(()));
            // One call per broadcast, so the end of the call tells `flush` the
            // message reached the peers. A single call would also deliver
            // every message, but its replies end early and would not say when
            // each was sent.
            let mut outbound = outbound;
            while let Some(message) = outbound.next().await {
                let call = group
                    .channel()
                    .collaborate(futures::stream::once(async move { message }), timeout)
                    .map_err(|e| format!("failed to open the group: {e}"));
                let replies = match call {
                    Ok(replies) => replies,
                    Err(error) => {
                        record_failure(&failed, error);
                        continue;
                    }
                };
                futures::pin_mut!(replies);
                while let Some(reply) = replies.next().await {
                    // one peer's error: the others have the message, and the
                    // run's timers deal with a peer that is gone
                    if let Err(error) = reply {
                        tracing::warn!(%error, "concord: the group call reported an error");
                    }
                }
            }
            // every queued message has been sent; what follows is teardown
            let _ = drained.send(());
            server.shutdown().await;
            let _ = serving.await;
            Ok::<(), String>(())
        })?;
        group.leave();
        Ok(())
    })();
    if let Err(error) = result {
        // before `ready` was sent this is the reason `connect` fails; after,
        // the node finds the channel closed
        let _ = ready.send(Err(error.clone()));
        tracing::warn!(%error, "concord: the group thread ended");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use slim_bindings::Service;
    use std::sync::Arc;
    use std::time::Instant;

    const SECRET: &str = "concord-collaborate-test-secret-0123456789";

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    /// A SLIM node in this process, and the config a member uses to reach it.
    pub(crate) fn node() -> (Service, String) {
        slim_config::tls::provider::initialize_crypto_provider();
        let addr = format!("127.0.0.1:{}", free_port());
        let service = Service::new("concord-test-node".to_string());
        service
            .run_server(slim_bindings::new_insecure_server_config(addr.clone()))
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        (service, format!("http://{addr}"))
    }

    pub(crate) fn member(
        url: &str,
        id: &str,
        all: &[&str],
        timeout: Option<Duration>,
    ) -> CollaborateChannel {
        let peers: Vec<String> = all
            .iter()
            .filter(|p| **p != id)
            .map(ToString::to_string)
            .collect();
        let mut config = CollaborateConfig::new(
            slim_bindings::new_insecure_client_config(url.to_string()),
            SlimAuth::SharedSecret(SECRET.to_string()),
            id,
            &peers,
        );
        config.timeout = timeout;
        CollaborateChannel::connect(config).unwrap()
    }

    /// A CONCORD message written by `from`.
    fn by(from: &str, body: &str) -> String {
        format!("<concord-score from=\"{from}\">{body}</concord-score>")
    }

    pub(crate) fn recv_within(channel: &mut CollaborateChannel, limit: Duration) -> Option<String> {
        let start = Instant::now();
        while start.elapsed() < limit {
            if let Some(text) = channel.recv(Duration::from_millis(100)).unwrap() {
                return Some(text);
            }
        }
        None
    }

    #[test]
    fn member_names_follow_the_listener_convention() {
        assert_eq!(member_name("claude-code"), "agntcy/agentbridge/claude-code-a2a");
        assert_eq!(member_name("org/ns/app"), "org/ns/app");
    }

    /// A channel that is not connected to anything: `inbound` and `drained`
    /// are the ends the group thread would hold.
    fn unconnected() -> (
        CollaborateChannel,
        mpsc::Sender<String>,
        mpsc::Sender<()>,
        async_mpsc::UnboundedReceiver<Message>,
    ) {
        let (inbound_tx, inbound) = mpsc::channel();
        let (outbound, outbound_rx) = async_mpsc::unbounded();
        let (drained_tx, drained) = mpsc::channel();
        let channel = CollaborateChannel {
            inbound,
            outbound: Some(outbound),
            drained,
            failed: Arc::default(),
            flush_wait: FLUSH_TIMEOUT,
            stopping: Arc::default(),
        };
        (channel, inbound_tx, drained_tx, outbound_rx)
    }

    fn senders(peers: &[&str], pinned: &[(&str, &str)]) -> Mutex<Senders> {
        let peers: Vec<String> = peers.iter().map(ToString::to_string).collect();
        let pinned = pinned
            .iter()
            .map(|(id, did)| (id.to_string(), did.to_string()))
            .collect();
        Mutex::new(Senders::new(&peers, &pinned))
    }

    fn taken(senders: &Mutex<Senders>, text: &str, sender: Option<&str>) -> bool {
        attributed(&binding::message(text), sender, senders) == [text.to_string()]
    }

    #[test]
    fn a_message_from_a_pinned_member_is_taken_only_from_its_did() {
        let senders = senders(&["coordinator", "b"], &[("coordinator", "did:key:zC")]);
        assert!(taken(
            &senders,
            &by("coordinator", "open"),
            Some("did:key:zC")
        ));
        // b, allow-listed and in the group, writing as the coordinator
        assert!(!taken(
            &senders,
            &by("coordinator", "cancel"),
            Some("did:key:zB")
        ));
        // and a message whose sender the session did not prove
        assert!(!taken(&senders, &by("coordinator", "open"), None));
    }

    #[test]
    fn a_member_without_a_pin_is_known_by_its_first_message() {
        let senders = senders(&["a", "b"], &[]);
        assert!(taken(&senders, &by("a", "first"), Some("did:key:zA")));
        assert!(taken(&senders, &by("a", "again"), Some("did:key:zA")));
        // another sender cannot write as a once a has written
        assert!(!taken(&senders, &by("a", "forged"), Some("did:key:zB")));
        // and a sender writes as one member only
        assert!(!taken(&senders, &by("b", "as b"), Some("did:key:zA")));
        assert!(taken(&senders, &by("b", "as b"), Some("did:key:zB")));
    }

    #[test]
    fn a_pinned_did_cannot_be_learned_for_another_member() {
        let senders = senders(&["a", "b"], &[("a", "did:key:zA")]);
        assert!(!taken(&senders, &by("b", "as b"), Some("did:key:zA")));
    }

    #[test]
    fn a_message_that_names_no_member_of_the_group_is_dropped() {
        let senders = senders(&["a"], &[]);
        assert!(!taken(&senders, &by("stranger", "hi"), Some("did:key:zS")));
        assert!(!taken(
            &senders,
            "<concord-score>no author</concord-score>",
            Some("did:key:zS")
        ));
        assert!(!taken(&senders, "not concord at all", Some("did:key:zS")));
        // what was dropped taught the group nothing: zS can still be a
        assert!(taken(&senders, &by("a", "hi"), Some("did:key:zS")));
    }

    #[test]
    fn of_a_message_of_several_parts_only_those_its_sender_wrote_are_taken() {
        let senders = senders(&["a", "b"], &[("a", "did:key:zA"), ("b", "did:key:zB")]);
        let message = Message::new(
            a2a::Role::Agent,
            vec![
                binding::part(&by("a", "mine")),
                binding::part(&by("b", "not mine")),
            ],
        );
        assert_eq!(
            attributed(&message, Some("did:key:zA"), &senders),
            [by("a", "mine")]
        );
    }

    #[test]
    fn a_broadcast_that_failed_is_an_error_of_the_next_recv_and_of_the_flush() {
        let (mut channel, _inbound, drained, _queue) = unconnected();
        record_failure(&channel.failed, "the peer did not answer".to_string());
        record_failure(&channel.failed, "a later failure".to_string());
        let error = channel.recv(Duration::from_millis(1)).unwrap_err();
        assert!(error.contains("the peer did not answer"), "{error}");
        // reported once
        assert_eq!(channel.recv(Duration::from_millis(1)).unwrap(), None);

        record_failure(&channel.failed, "the result was lost".to_string());
        drained.send(()).unwrap();
        assert_eq!(channel.flush().unwrap_err(), "the result was lost");
    }

    #[test]
    fn what_has_arrived_is_read_before_a_failed_broadcast_is_reported() {
        let (mut channel, inbound, _drained, _queue) = unconnected();
        inbound.send(by("a", "the result")).unwrap();
        record_failure(&channel.failed, "a peer left".to_string());
        assert_eq!(
            channel.recv(Duration::from_millis(1)).unwrap(),
            Some(by("a", "the result"))
        );
        let error = channel.recv(Duration::from_millis(1)).unwrap_err();
        assert!(error.contains("a peer left"), "{error}");
    }

    #[test]
    fn a_flush_waits_at_least_the_time_limit_of_one_call() {
        assert_eq!(
            flush_wait(Some(Duration::from_secs(30))),
            Duration::from_secs(30) + FLUSH_TIMEOUT
        );
        assert_eq!(flush_wait(None), FLUSH_TIMEOUT);
    }

    #[test]
    fn a_member_that_is_stopping_does_not_wait_out_a_call() {
        let (mut channel, _inbound, _drained, _queue) = unconnected();
        channel.flush_wait = Duration::from_secs(600);
        channel.stopping().store(true, Ordering::SeqCst);
        let started = Instant::now();
        assert!(channel.flush().is_err());
        assert!(started.elapsed() < Duration::from_secs(60));
    }

    #[test]
    fn a_group_without_peers_does_not_come_up() {
        let config = CollaborateConfig::new(
            ClientConfig::default(),
            SlimAuth::SharedSecret(SECRET.to_string()),
            "alone",
            &[],
        );
        assert_eq!(config.timeout, None);
        assert!(config.peer_dids.is_empty());
        let error = CollaborateChannel::connect(config).err().expect("no group");
        assert!(error.contains("at least one peer"), "{error}");
    }

    #[test]
    fn a_broadcast_is_queued_as_a_concord_message_until_the_channel_closes() {
        let (mut channel, _inbound, drained, mut queued) = unconnected();
        channel.broadcast("<concord-score/>").unwrap();
        let message = queued.try_recv().expect("a message is queued");
        assert_eq!(binding::texts(&message), ["<concord-score/>".to_string()]);
        // flush closes the queue and waits for the thread to say it is empty
        drained.send(()).unwrap();
        channel.flush().unwrap();
        let error = channel.broadcast("<concord-score/>").unwrap_err();
        assert_eq!(error, "the group channel is closed");
    }

    #[test]
    fn a_broadcast_to_a_thread_that_is_gone_is_an_error() {
        let (mut channel, _inbound, _drained, queue) = unconnected();
        drop(queue);
        assert_eq!(
            channel.broadcast("<concord-score/>").unwrap_err(),
            "the group channel is closed"
        );
    }

    #[test]
    fn a_member_reads_what_arrives_and_learns_when_the_group_is_gone() {
        let (mut channel, inbound, _drained, _queue) = unconnected();
        assert_eq!(channel.recv(Duration::from_millis(1)).unwrap(), None);
        inbound.send("<concord-init/>".to_string()).unwrap();
        assert_eq!(
            channel.recv(Duration::from_secs(1)).unwrap().as_deref(),
            Some("<concord-init/>")
        );
        drop(inbound);
        assert_eq!(
            channel.recv(Duration::from_secs(1)).unwrap_err(),
            "the group channel is closed"
        );
    }

    #[test]
    fn a_flush_that_nobody_answers_says_so() {
        let (mut channel, _inbound, drained, _queue) = unconnected();
        // the thread is gone without having said the queue is empty
        drop(drained);
        let error = channel.flush().unwrap_err();
        assert!(error.contains("not all sent in time"), "{error}");
        // dropping a channel that was not flushed does not panic either
        let (channel, _inbound, drained, _queue) = unconnected();
        drop(drained);
        drop(channel);
    }

    // Starting a SLIM service installs a process-wide tracing subscriber, and
    // the span tests of `register` in this binary install theirs once too, so
    // the two cannot share a process: each of these runs in a child of its own.
    const CHILD: &str = "AGENTBRIDGE_CONCORD_CHANNEL_CHILD";

    /// Returns `true` in the child, where the body runs; in the parent it runs
    /// the test again as the child and returns `false`.
    #[cfg(not(windows))]
    fn in_child_process(test: &str) -> bool {
        if std::env::var_os(CHILD).is_some() {
            return true;
        }
        let (_, module) = module_path!().split_once("::").unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("{module}::{test}"),
                "--nocapture",
                "--include-ignored",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "the child run failed: {}\n--- child stdout ---\n{}\n--- child stderr ---\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        false
    }

    #[cfg(not(windows))]
    #[test]
    fn a_broadcast_reaches_every_other_member_and_not_the_sender() {
        if !in_child_process("a_broadcast_reaches_every_other_member_and_not_the_sender") {
            return;
        }
        let (_node, url) = node();
        let ids = ["a", "b", "c"];
        let mut a = member(&url, "a", &ids, None);
        let mut b = member(&url, "b", &ids, None);
        let mut c = member(&url, "c", &ids, None);
        std::thread::sleep(Duration::from_secs(2));
        let hello = by("a", "hello");
        a.broadcast(&hello).unwrap();
        let limit = Duration::from_secs(10);
        assert_eq!(recv_within(&mut b, limit), Some(hello.clone()));
        assert_eq!(recv_within(&mut c, limit), Some(hello));
        // b writing as a: c knows a by the sender of its first message
        b.broadcast(&by("a", "forged")).unwrap();
        assert_eq!(recv_within(&mut c, Duration::from_secs(3)), None);
        assert_eq!(
            recv_within(&mut a, Duration::from_secs(1)),
            None,
            "a must not hear itself"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn what_is_queued_when_a_member_closes_is_sent_first() {
        if !in_child_process("what_is_queued_when_a_member_closes_is_sent_first") {
            return;
        }
        let (_node, url) = node();
        let ids = ["a", "b"];
        let mut a = member(&url, "a", &ids, None);
        let mut b = member(&url, "b", &ids, None);
        std::thread::sleep(Duration::from_secs(2));
        // the last messages of a node, as it ends: the process goes right after
        for n in 1..=3 {
            a.broadcast(&by("a", &n.to_string())).unwrap();
        }
        a.flush().expect("the queued messages were all sent");
        assert!(
            a.broadcast("late").is_err(),
            "a closed channel takes nothing"
        );
        for n in 1..=3 {
            assert_eq!(
                recv_within(&mut b, Duration::from_secs(5)),
                Some(by("a", &n.to_string()))
            );
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn messages_arrive_in_the_order_they_were_sent() {
        if !in_child_process("messages_arrive_in_the_order_they_were_sent") {
            return;
        }
        let (_node, url) = node();
        let ids = ["a", "b"];
        let mut a = member(&url, "a", &ids, Some(Duration::from_secs(10)));
        let mut b = member(&url, "b", &ids, Some(Duration::from_secs(10)));
        std::thread::sleep(Duration::from_secs(2));
        let sent: Vec<String> = (1..=5).map(|n| by("a", &format!("m{n}"))).collect();
        for text in &sent {
            a.broadcast(text).unwrap();
        }
        let got: Vec<_> = (0..5)
            .filter_map(|_| recv_within(&mut b, Duration::from_secs(20)))
            .collect();
        assert_eq!(got, sent);
    }

    #[cfg(not(windows))]
    #[test]
    #[ignore = "waits out a 12 s idle pause; run with --ignored"]
    fn a_member_can_keep_sending_after_a_long_pause() {
        if !in_child_process("a_member_can_keep_sending_after_a_long_pause") {
            return;
        }
        let (_node, url) = node();
        let ids = ["a", "b"];
        let mut a = member(&url, "a", &ids, Some(Duration::from_secs(10)));
        let mut b = member(&url, "b", &ids, Some(Duration::from_secs(10)));
        std::thread::sleep(Duration::from_secs(2));
        a.broadcast(&by("a", "early")).unwrap();
        assert_eq!(
            recv_within(&mut b, Duration::from_secs(10)),
            Some(by("a", "early"))
        );
        std::thread::sleep(Duration::from_secs(12));
        a.broadcast(&by("a", "late")).unwrap();
        assert_eq!(
            recv_within(&mut b, Duration::from_secs(10)),
            Some(by("a", "late"))
        );
        b.broadcast(&by("b", "reply")).unwrap();
        assert_eq!(
            recv_within(&mut a, Duration::from_secs(10)),
            Some(by("b", "reply"))
        );
    }

    /// What a member of a group received, and from whom.
    type Got = Arc<std::sync::Mutex<Vec<(String, Option<String>)>>>;

    /// A member of a group, driven by the caller: what it receives lands in `got`.
    fn group(
        rt: &tokio::runtime::Runtime,
        url: &str,
        id: &str,
        peer: &str,
        got: Got,
    ) -> CollaborateGroup {
        let group = CollaborateGroup::join(
            rt.handle(),
            CollaborateGroupConfig {
                client: slim_bindings::new_insecure_client_config(url.to_string()),
                auth: SlimAuth::SharedSecret(SECRET.to_string()),
                service_name: format!("concord-test-{id}"),
                agent_id: id.to_string(),
                session_id: "concord-test".to_string(),
                local_name: member_name(id),
                peers: vec![member_name(peer)],
                verifier: egress::policy(),
            },
            move |message, sender| {
                let sender = sender.map(str::to_string);
                let texts = binding::texts(&message).into_iter();
                got.lock()
                    .unwrap()
                    .extend(texts.map(|text| (text, sender.clone())));
            },
        )
        .unwrap();
        let server = group.server();
        rt.spawn(async move {
            let _ = server.serve().await;
        });
        group
    }

    /// Wait for `done`, at most `limit`; the test asserts what it needs after.
    fn wait_until(limit: Duration, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() && start.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The group's calls need a runtime that runs while the test sleeps.
    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
    }

    // What the channel relies on in the group call, measured:
    //
    // - a call made before a peer has joined is held until it has, and then
    //   delivers (so no settling time is needed before the first message);
    // - the replies of a call end as soon as the peers have answered, which
    //   does not stop what the call is still sending: a stream that outlives
    //   one message still delivers every message.

    #[cfg(not(windows))]
    #[test]
    fn a_call_made_before_a_peer_joined_is_held_and_then_delivers() {
        if !in_child_process("a_call_made_before_a_peer_joined_is_held_and_then_delivers") {
            return;
        }
        let (_node, url) = node();
        let rt = runtime();
        let got = Arc::new(std::sync::Mutex::new(Vec::new()));
        let a = group(&rt, &url, "a", "b", Arc::default());
        let call = a
            .channel()
            .collaborate(
                futures::stream::once(async { binding::message("early") }),
                Some(Duration::from_secs(15)),
            )
            .unwrap();
        let done = rt.spawn(async move { call.collect::<Vec<_>>().await });
        // nobody is there to answer yet; a call that gave up at once would end
        // well within this time
        std::thread::sleep(Duration::from_secs(1));
        assert!(!done.is_finished(), "the call must wait for the peer");
        let _b = group(&rt, &url, "b", "a", got.clone());
        rt.block_on(done).unwrap();
        wait_until(Duration::from_secs(10), || got.lock().unwrap().len() == 1);
        let got = got.lock().unwrap();
        assert_eq!(got[0].0, "early");
        assert!(got[0].1.is_some(), "the session proves who sent it");
    }

    #[cfg(not(windows))]
    #[test]
    fn one_call_delivers_messages_sent_long_after_its_replies_ended() {
        if !in_child_process("one_call_delivers_messages_sent_long_after_its_replies_ended") {
            return;
        }
        let (_node, url) = node();
        let rt = runtime();
        let got = Arc::new(std::sync::Mutex::new(Vec::new()));
        let _b = group(&rt, &url, "b", "a", got.clone());
        let a = group(&rt, &url, "a", "b", Arc::default());
        let slow = futures::stream::unfold(1u32, |n| async move {
            if n > 4 {
                return None;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            Some((binding::message(&format!("m{n}")), n + 1))
        });
        let replies = rt.block_on(async {
            let replies = a
                .channel()
                .collaborate(slow, Some(Duration::from_secs(15)))
                .unwrap();
            replies.collect::<Vec<_>>().await
        });
        // the replies are over after one answer round, long before m4 was sent
        assert!(replies.len() <= 1);
        wait_until(Duration::from_secs(20), || got.lock().unwrap().len() == 4);
        let got = got.lock().unwrap();
        let texts: Vec<&str> = got.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(texts, ["m1", "m2", "m3", "m4"]);
        // only the first message of a call has a sender the session proves
        assert!(got[0].1.is_some());
        assert!(
            got[1..].iter().all(|(_, sender)| sender.is_none()),
            "{got:?}"
        );
    }
}
