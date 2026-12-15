// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! A session outlives its members' DID-JWT credentials (a2aproject/agentbridge#213).
//!
//! A member's MLS credential is the DID-JWT it presented when it joined, and SLIM asks
//! the verifier about it again for every message and every later join. These tests run
//! real MLS sessions over an in-process SLIM node, with credentials that lapse after a
//! few seconds so no test waits out the 330 s the default token lifetime takes. Each
//! lapsing case has a control with a long-lived credential and the same waits.
//!
//! The verifier is the production one, [`did_key_identity_verifier`]. The slow test at
//! the end uses the production provider and its real lifetime.

use std::collections::HashMap;
use std::future::Future;
use std::net::TcpListener;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agentbridge_transport_slim::auth::{
    build_did_auth_for_peer, create_app, did_key_identity_verifier, SlimAuth, SlimMembers,
};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use polis_identity::{AgentIdentity, DID_JWT_AUDIENCE};
use serde_json::json;
use slim_bindings::{
    generate_signature_keys, new_insecure_client_config, new_insecure_server_config, App,
    Direction, IdentityCallbackError, IdentityExport, IdentityProvider,
    MlsSettings, Name, Service, Session, SessionConfig, SessionType, SignatureKeys,
};

const SESSION_TIMEOUT: Duration = Duration::from_secs(10);
const SETTLE: Duration = Duration::from_millis(300);
/// How long a read waits for a message that should not arrive.
const NOTHING_ARRIVES: Duration = Duration::from_secs(6);

/// Real-time validity of a short-lived credential: a token whose `exp` is this far
/// from now, less the verifier's 30 s skew.
const SHORT_LIVED: Duration = Duration::from_secs(8);
/// Long enough after minting for a short-lived credential to have lapsed, whole
/// seconds and the join's own delay included.
const LAPSE: Duration = Duration::from_secs(11);
/// A credential of the default lifetime, well past the waits above.
const LONG_LIVED: Duration = Duration::from_secs(300);

const LISTENER: &str = "agntcy/credential-expiry/listener";
const CALLER: &str = "agntcy/credential-expiry/caller";
const CHANNEL: &str = "agntcy/credential-expiry/channel";
const MODERATOR: &str = "agntcy/credential-expiry/moderator";
const MEMBER_B: &str = "agntcy/credential-expiry/member-b";
const MEMBER_C: &str = "agntcy/credential-expiry/member-c";

static SERVICE_COUNT: AtomicUsize = AtomicUsize::new(0);

fn name(s: &str) -> Arc<Name> {
    Arc::new(Name::from_string(s.to_string()).expect("valid SLIM name"))
}

fn session_config(session_type: SessionType) -> SessionConfig {
    SessionConfig {
        session_type,
        mls_settings: Some(MlsSettings::default()),
        max_retries: Some(2),
        interval: Some(Duration::from_secs(1)),
        metadata: HashMap::new(),
    }
}

fn free_loopback_endpoint() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind an ephemeral port");
    let endpoint = listener.local_addr().expect("local addr").to_string();
    drop(listener);
    endpoint
}

fn spawn_call<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx
}

fn wait_for<T>(rx: &mpsc::Receiver<T>, limit: Duration) -> Option<T> {
    match rx.recv_timeout(limit) {
        Ok(value) => Some(value),
        Err(RecvTimeoutError::Timeout) => None,
        Err(RecvTimeoutError::Disconnected) => panic!("a SLIM call panicked on its worker thread"),
    }
}

struct Node {
    service: Service,
    endpoint: String,
}

impl Node {
    fn start(test: &str) -> Self {
        slim_config::tls::provider::initialize_crypto_provider();
        let endpoint = free_loopback_endpoint();
        let n = SERVICE_COUNT.fetch_add(1, Ordering::Relaxed);
        let service = Service::new(format!("credential-expiry-{test}-node-{}-{n}", std::process::id()));
        service
            .run_server(new_insecure_server_config(endpoint.clone()))
            .expect("start the SLIM node on loopback");
        thread::sleep(SETTLE);
        Self { service, endpoint }
    }

    fn join(&self, role: &str) -> Host {
        let n = SERVICE_COUNT.fetch_add(1, Ordering::Relaxed);
        let service = Service::new(format!("credential-expiry-{role}-{}-{n}", std::process::id()));
        let conn = service
            .connect(new_insecure_client_config(format!("http://{}", self.endpoint)))
            .expect("connect to the SLIM node");
        Host { service, conn }
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.service.stop_server(self.endpoint.clone());
        let _ = self.service.shutdown();
    }
}

struct Host {
    service: Service,
    conn: u64,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.service.disconnect(self.conn);
        let _ = self.service.shutdown();
    }
}

/// A DID-JWT that stops verifying `valid_for` from now. The verifier tolerates 30 s
/// of skew past `exp`, so `exp` sits that much earlier; `iat` never follows it
/// past `exp`, which the verifier would refuse.
fn did_jwt(subject: &AgentIdentity, pubkey: &[u8], valid_for: Duration) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_secs();
    let exp = now + valid_for.as_secs() - 30;
    let iat = exp.min(now);
    let did = subject.did();
    let header = json!({ "alg": "EdDSA", "typ": "JWT", "kid": did });
    let claims = json!({
        "iss": did,
        "sub": did,
        "aud": DID_JWT_AUDIENCE,
        "iat": iat,
        "nbf": iat,
        "exp": exp,
        "pubkey": STANDARD.encode(pubkey),
    });
    let signing_input = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header.to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string()),
    );
    let signature = subject.sign_bytes(signing_input.as_bytes());
    format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(signature))
}

/// An identity that mints DID-JWTs of a lifetime the test chooses.
struct LapsingProvider {
    identity: AgentIdentity,
    keys: Mutex<SignatureKeys>,
    valid_for: Duration,
}

impl LapsingProvider {
    fn new(valid_for: Duration) -> Arc<Self> {
        Arc::new(Self {
            identity: AgentIdentity::generate().unwrap(),
            keys: Mutex::new(generate_signature_keys().expect("MLS signature keys")),
            valid_for,
        })
    }

    fn keys(&self) -> MutexGuard<'_, SignatureKeys> {
        self.keys.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn failed(message: impl Into<String>) -> IdentityCallbackError {
    IdentityCallbackError::Failed {
        message: message.into(),
    }
}

impl IdentityProvider for LapsingProvider {
    fn initialize<'life0, 'async_trait>(
        &'life0 self,
    ) -> Pin<Box<dyn Future<Output = Result<(), IdentityCallbackError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(std::future::ready(Ok(())))
    }

    fn get_token(&self) -> Result<String, IdentityCallbackError> {
        let public_key = self.keys().public_key.clone();
        Ok(did_jwt(&self.identity, &public_key, self.valid_for))
    }

    fn get_id(&self) -> Result<String, IdentityCallbackError> {
        Ok(self.identity.did())
    }

    fn get_signature_keys(&self) -> Result<SignatureKeys, IdentityCallbackError> {
        Ok(self.keys().clone())
    }

    fn mls_signature_keys_installed(&self) -> Result<bool, IdentityCallbackError> {
        Ok(true)
    }

    fn set_signature_keys(
        &self,
        private_key: Vec<u8>,
        public_key: Vec<u8>,
    ) -> Result<(), IdentityCallbackError> {
        *self.keys() = SignatureKeys {
            secret_key: private_key,
            public_key,
        };
        Ok(())
    }

    fn export_identity(&self) -> Result<Option<IdentityExport>, IdentityCallbackError> {
        Ok(None)
    }

    fn holds_long_term_signing_key(&self) -> Result<bool, IdentityCallbackError> {
        Ok(false)
    }

    fn restore_identity(&self, _identity: IdentityExport) -> Result<(), IdentityCallbackError> {
        Err(failed("no persistence"))
    }
}

/// An app on its own host, named `app_name`, with credentials of lifetime `valid_for`,
/// routed to every name in `routes`.
fn lapsing_app(
    node: &Node,
    app_name: &str,
    valid_for: Duration,
    routes: &[&str],
) -> (Host, Arc<App>) {
    let host = node.join(app_name.rsplit('/').next().unwrap_or(app_name));
    let app = host
        .service
        .create_app_with_custom_identity(
            name(app_name),
            LapsingProvider::new(valid_for),
            did_key_identity_verifier(&SlimMembers::Open).expect("the production verifier"),
            Direction::Bidirectional,
        )
        .expect("create the app");
    app.subscribe(name(app_name), Some(host.conn))
        .expect("subscribe the app");
    for route in routes {
        app.set_route(name(route), host.conn).expect("route to the peer");
    }
    thread::sleep(SETTLE);
    (host, app)
}

fn open_pair(listener: &Arc<App>, caller: &Arc<App>) -> (Arc<Session>, Arc<Session>) {
    let accepted = spawn_call({
        let listener = listener.clone();
        move || listener.listen_for_session(Some(SESSION_TIMEOUT))
    });
    let created = spawn_call({
        let caller = caller.clone();
        move || caller.create_session_and_wait(session_config(SessionType::PointToPoint), name(LISTENER))
    });
    let caller_session = wait_for(&created, SESSION_TIMEOUT)
        .expect("the caller's session finishes within the deadline")
        .expect("the caller completes a session with the listener");
    let listener_session = wait_for(&accepted, SESSION_TIMEOUT)
        .expect("the listener's accept finishes within the deadline")
        .expect("the listener accepts the session");
    (caller_session, listener_session)
}

/// `payload` from `from`, read by `to`. `Err` names what failed.
fn send(from: &Arc<Session>, to: &Arc<Session>, payload: &[u8]) -> Result<(), String> {
    let read = spawn_call({
        let to = to.clone();
        move || to.get_message(Some(NOTHING_ARRIVES))
    });
    let sent = spawn_call({
        let from = from.clone();
        let payload = payload.to_vec();
        move || from.publish_and_wait(payload, None, None)
    });
    let sent = wait_for(&sent, 2 * SESSION_TIMEOUT)
        .unwrap_or_else(|| panic!("the sender hung: no delivery and no error"));
    let read = wait_for(&read, 2 * SESSION_TIMEOUT)
        .unwrap_or_else(|| panic!("the reader hung: no message and no error"));
    match (sent, read) {
        (Ok(()), Ok(got)) if got.payload == payload => Ok(()),
        (Ok(()), Ok(got)) => Err(format!("read: got {:?}", got.payload)),
        (Err(s), Err(r)) => Err(format!("send: {s}; read: {r}")),
        (Err(s), Ok(_)) => Err(format!("send: {s}")),
        (Ok(()), Err(r)) => Err(format!("read: {r}")),
    }
}

/// A pair of members whose credentials last `valid_for`, a session between them, and
/// a message each way while the credentials are good. Returns what the test needs to
/// keep alive and the two sessions.
struct Pair {
    _node: Node,
    _hosts: (Host, Host),
    _apps: (Arc<App>, Arc<App>),
    caller_session: Arc<Session>,
    listener_session: Arc<Session>,
}

fn established_pair(test: &str, valid_for: Duration) -> Pair {
    let node = Node::start(test);
    let (listener_host, listener) = lapsing_app(&node, LISTENER, valid_for, &[]);
    let (caller_host, caller) = lapsing_app(&node, CALLER, valid_for, &[LISTENER]);
    let (caller_session, listener_session) = open_pair(&listener, &caller);
    send(&caller_session, &listener_session, b"ping")
        .expect("a request reaches the listener while the credentials are good");
    send(&listener_session, &caller_session, b"pong")
        .expect("a reply reaches the caller while the credentials are good");
    Pair {
        _node: node,
        _hosts: (listener_host, caller_host),
        _apps: (listener, caller),
        caller_session,
        listener_session,
    }
}

// Past the credential's lifetime, the listener's answer still reaches the caller, and
// so does the caller's next message.
#[test]
fn a_reply_after_the_credential_lapsed_is_delivered() {
    let pair = established_pair("lapsed", SHORT_LIVED);
    thread::sleep(LAPSE);

    send(&pair.listener_session, &pair.caller_session, b"late reply")
        .expect("a reply reaches the caller after its credential lapsed");
    send(&pair.caller_session, &pair.listener_session, b"follow-up")
        .expect("a follow-up reaches the listener after its credential lapsed");
}

// The control: the same waits with credentials that outlive them.
#[test]
fn a_reply_after_the_same_wait_is_delivered_when_the_credential_has_not_lapsed() {
    let pair = established_pair("control", LONG_LIVED);
    thread::sleep(LAPSE);

    send(&pair.listener_session, &pair.caller_session, b"late reply")
        .expect("a reply reaches the caller while the credentials are good");
}

/// A group of one moderator and `b`, then `c` invited after `pause`. `Err` is the
/// invite's own error.
fn invite_c_after(test: &str, valid_for: Duration, pause: Duration) -> Result<(), String> {
    let node = Node::start(test);
    let (_ha, a) = lapsing_app(&node, MODERATOR, valid_for, &[MEMBER_B, MEMBER_C]);
    let (_hb, b) = lapsing_app(&node, MEMBER_B, valid_for, &[]);
    let (_hc, c) = lapsing_app(&node, MEMBER_C, LONG_LIVED, &[]);

    let group = a
        .create_session_and_wait(session_config(SessionType::Group), name(CHANNEL))
        .expect("the moderator creates the group");

    let b_joined = spawn_call({
        let b = b.clone();
        move || b.listen_for_session(Some(SESSION_TIMEOUT))
    });
    group
        .invite_and_wait(name(MEMBER_B))
        .expect("the first member joins while the credentials are good");
    wait_for(&b_joined, SESSION_TIMEOUT)
        .expect("the first member's accept finishes within the deadline")
        .expect("the first member accepts the group");

    thread::sleep(pause);

    let c_joined = spawn_call({
        let c = c.clone();
        move || c.listen_for_session(Some(SESSION_TIMEOUT))
    });
    let invited = spawn_call({
        let group = group.clone();
        move || group.invite_and_wait(name(MEMBER_C))
    });
    let invited = wait_for(&invited, 2 * SESSION_TIMEOUT)
        .unwrap_or_else(|| panic!("the invite hung: no join and no error"));
    let joined = wait_for(&c_joined, 2 * SESSION_TIMEOUT)
        .unwrap_or_else(|| panic!("the new member's accept hung"));
    invited.map_err(|e| e.to_string())?;
    joined.map(|_| ()).map_err(|e| e.to_string())
}

// A member can join a group older than its members' credentials.
#[test]
fn a_member_can_join_a_group_whose_credentials_have_lapsed() {
    invite_c_after("late-join", SHORT_LIVED, LAPSE)
        .expect("a late member joins the group");
}

#[test]
fn a_member_can_join_the_same_group_before_its_credentials_lapse() {
    invite_c_after("early-join", SHORT_LIVED, Duration::ZERO)
        .expect("a member joins while the credentials are good");
}

// The production provider, with its real lifetime: the shape of the issue's
// reproduction. Slow, so it runs only when asked for:
//   cargo test -p agntcy-agentbridge-transport-slim --test credential_expiry -- --ignored --nocapture
#[test]
#[ignore = "waits out the 330 s the default credential lifetime takes"]
fn production_credentials_keep_delivering_replies_after_330_seconds() {
    let node = Node::start("production");
    let listener_id = AgentIdentity::generate().unwrap();
    let listener_host = node.join("listener");
    let auth = SlimAuth::did_open(&listener_id).expect("open admission");
    let listener = create_app(&listener_host.service, name(LISTENER), &auth).expect("the listener");
    listener
        .subscribe(name(LISTENER), Some(listener_host.conn))
        .expect("subscribe the listener");

    let seed = AgentIdentity::generate().unwrap().signing_key_bytes();
    let caller_auth = build_did_auth_for_peer(&seed, "caller", &listener_id.did()).expect("caller auth");
    let caller_host = node.join("caller");
    let caller = create_app(&caller_host.service, name(CALLER), &caller_auth).expect("the caller");
    caller
        .subscribe(name(CALLER), Some(caller_host.conn))
        .expect("subscribe the caller");
    caller
        .set_route(name(LISTENER), caller_host.conn)
        .expect("route to the listener");
    thread::sleep(SETTLE);

    let (caller_session, listener_session) = open_pair(&listener, &caller);
    send(&caller_session, &listener_session, b"ping").expect("the request arrives at the start");

    thread::sleep(Duration::from_secs(60));
    send(&listener_session, &caller_session, b"after 60 s")
        .expect("a reply a minute in reaches the caller");

    thread::sleep(Duration::from_secs(275));
    send(&listener_session, &caller_session, b"after 335 s")
        .expect("a reply 335 s in reaches the caller");
}
