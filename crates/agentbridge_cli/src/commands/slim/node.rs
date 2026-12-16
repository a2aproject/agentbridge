// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use agentbridge_transport_slim::client_access::{
    slim_tls_dir, spire_config, ClientAccess, SlimTlsMode, SLIM_TLS_VAR,
};
use slim_bindings::{
    App, CaSource, ClientConfig, MlsSettings, Name, ServerConfig, Service, Session, SessionConfig,
    SessionType, TlsServerConfig, TlsSource,
};

const DEFAULT_SLIM_ENDPOINT: &str = "127.0.0.1:47357";
const DEFAULT_LOCAL_ORG: &str = "agntcy";
const DEFAULT_LOCAL_NAMESPACE: &str = "agentbridge";
const DEFAULT_LOCAL_APP: &str = "agent";
const DEFAULT_SHARED_SECRET_KEY: &str = "secops/slim_shared_secret";

/// Membership role in the active SLIM group session.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SlimRole {
    /// Created the channel and invites members (bound to a human identity under DID auth).
    Moderator,
    /// Joined a channel created by a moderator.
    Participant,
}

impl SlimRole {
    fn as_str(self) -> &'static str {
        match self {
            SlimRole::Moderator => "moderator",
            SlimRole::Participant => "participant",
        }
    }
}

pub(crate) struct SlimShellState {
    node_service: Option<Service>,
    client_service: Option<Service>,
    connection_id: Option<u64>,
    app: Option<Arc<App>>,
    local_name: Option<Arc<Name>>,
    shared_secret: Option<String>,
    active_session: Option<Arc<Session>>,
    active_channel: Option<String>,
    subscribed_channel: Option<String>,
    node_started: bool,
    role: Option<SlimRole>,
}

#[allow(dead_code)] // moderator side only; join/status await a participant command
pub(crate) struct SlimStatus {
    pub(crate) local_name: String,
    pub(crate) endpoint: String,
    pub(crate) node_started: bool,
    pub(crate) connection_id: Option<u64>,
    pub(crate) active_channel: Option<String>,
    pub(crate) active_session_id: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TlsMaterial {
    pub(crate) crt: PathBuf,
    pub(crate) key: PathBuf,
    pub(crate) ca: PathBuf,
}

/// Where the node's certificate and its client CA come from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ServerTls {
    Files(TlsMaterial),
    /// The node's X.509 SVID, and the trust bundle that admits client SVIDs.
    Spire,
}

impl SlimShellState {
    pub(crate) fn new() -> Self {
        Self {
            node_service: None,
            client_service: None,
            connection_id: None,
            app: None,
            local_name: None,
            shared_secret: None,
            active_session: None,
            active_channel: None,
            subscribed_channel: None,
            node_started: false,
            role: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn set_test_runtime_state(
        &mut self,
        connection_id: Option<u64>,
        active_channel: Option<String>,
        node_started: bool,
    ) {
        self.connection_id = connection_id;
        self.active_channel = active_channel;
        self.node_started = node_started;
    }

    #[allow(dead_code)] // moderator side only; join/status await a participant command
    pub(crate) fn status(&self) -> Result<SlimStatus, String> {
        let active_session_id = self
            .active_session
            .as_ref()
            .map(|session| session.session_id().map_err(format_slim_error))
            .transpose()?;

        Ok(SlimStatus {
            local_name: resolve_local_name()?,
            endpoint: resolve_endpoint(),
            node_started: self.node_started,
            connection_id: self.connection_id,
            active_channel: self.active_channel.clone(),
            active_session_id,
        })
    }

    #[allow(dead_code)] // moderator side only; join/status await a participant command
    pub(crate) fn start_node(&mut self) -> Result<String, String> {
        if self.node_started {
            return Ok(format!(
                "SLIM node already running in this shell on {}",
                resolve_endpoint()
            ));
        }

        let server_config = build_server_config()?;
        self.node_service_mut()
            .run_server(server_config)
            .map_err(format_slim_error)?;
        self.node_started = true;

        Ok(format!("started SLIM node on {}", resolve_endpoint()))
    }

    pub(crate) fn create_group_session(&mut self, channel: &str) -> Result<String, String> {
        let channel_name = Arc::new(parse_name(channel)?);
        let app = self.ensure_app()?;
        let session = app
            .create_session_and_wait(default_group_session_config(), channel_name.clone())
            .map_err(format_slim_error)?;

        self.replace_active_session(app, session, channel_name.to_string())?;
        self.role = Some(SlimRole::Moderator);

        let local = self.local_name_string()?;
        let agent_id = self.agent_id()?;
        Ok(format_create_channel_message(
            &channel_name.to_string(),
            &local,
            did_identity_for_display(&agent_id),
        ))
    }

    pub(crate) fn invite_participant(&mut self, participant: &str) -> Result<String, String> {
        let participant_name = Arc::new(parse_name(participant)?);
        let connection_id = self.ensure_connection()?;
        let app = self.ensure_app()?;
        let session = self.active_session.clone().ok_or_else(|| {
            "no active SLIM session; create or join a channel first".to_string()
        })?;

        app.set_route(participant_name.clone(), connection_id)
            .map_err(format_slim_error)?;
        session
            .invite_and_wait(participant_name.clone())
            .map_err(format_slim_error)?;

        let channel = self
            .active_channel
            .clone()
            .unwrap_or_else(|| "<unknown>".to_string());
        let agent_id = self.agent_id()?;
        // The invite shows only the moderator DID, so the human is not read.
        Ok(format_invite_message(
            &participant_name.to_string(),
            &channel,
            polis_identity::agent_identity_from_env(&agent_id)
                .ok()
                .map(|agent| (agent.did(), None)),
        ))
    }
    pub(crate) fn join_group_session(
        &mut self,
        channel: &str,
        timeout: Option<Duration>,
    ) -> Result<String, String> {
        let expected = parse_name(channel)?;
        self.ensure_channel_subscription(channel)?;
        let connection_id = self.ensure_connection()?;
        let app = self.ensure_app()?;
        // Subscribing only enables *receiving*. To broadcast to the group, a member
        // also needs a route to the channel — otherwise its `/slim send` never
        // reaches the other members.
        app.set_route(Arc::new(parse_name(channel)?), connection_id)
            .map_err(format_slim_error)?;
        let session = app
            .listen_for_session(timeout)
            .map_err(format_slim_error)?;
        let actual = session.destination().map_err(format_slim_error)?;
        let actual_name = actual.to_string();

        if actual_name != expected.to_string() {
            let _ = app.delete_session_and_wait(session);
            return Err(format!(
                "received session for {} while waiting for {}",
                actual_name, expected
            ));
        }

        self.replace_active_session(app, session, actual_name.clone())?;
        self.role = Some(SlimRole::Participant);

        Ok(format!(
            "joined group session for channel {} as {}",
            actual_name,
            self.local_name_string()?
        ))
    }

    #[allow(dead_code)] // moderator side only; join/status await a participant command
    pub(crate) fn shutdown(&mut self) {
        if let Some(app) = self.app.clone() {
            if let Some(session) = self.active_session.take() {
                let _ = app.delete_session_and_wait(session);
            }

            if let (Some(connection_id), Some(channel)) =
                (self.connection_id, self.subscribed_channel.take())
            {
                if let Ok(channel_name) = parse_name(&channel) {
                    let _ = app.unsubscribe(Arc::new(channel_name), Some(connection_id));
                }
            }
        }

        if let (Some(service), Some(connection_id)) =
            (self.client_service.as_ref(), self.connection_id)
        {
            let _ = service.disconnect(connection_id);
        }

        if let Some(service) = self.client_service.take() {
            let _ = service.shutdown();
        }

        if let Some(service) = self.node_service.take() {
            let _ = service.shutdown();
        }

        self.connection_id = None;
        self.app = None;
        self.local_name = None;
        self.shared_secret = None;
        self.active_channel = None;
        self.subscribed_channel = None;
        self.node_started = false;
    }

    fn replace_active_session(
        &mut self,
        app: Arc<App>,
        session: Arc<Session>,
        channel: String,
    ) -> Result<(), String> {
        if let Some(existing) = self.active_session.take() {
            app.delete_session_and_wait(existing)
                .map_err(format_slim_error)?;
        }

        self.active_channel = Some(channel);
        self.active_session = Some(session);
        Ok(())
    }

    fn ensure_app(&mut self) -> Result<Arc<App>, String> {
        if let Some(app) = &self.app {
            return Ok(app.clone());
        }

        let connection_id = self.ensure_connection()?;
        let local_name = self.local_name()?;
        // DID derivation uses the app (last) component of the local name as the agent id.
        let agent_id = local_name.components().last().cloned().unwrap_or_default();
        let auth = match agentbridge_transport_slim::auth::did_auth_from_env(&agent_id) {
            Some(result) => result.map_err(|e| e.to_string())?,
            None => agentbridge_transport_slim::auth::SlimAuth::SharedSecret(self.shared_secret()?),
        };
        let app = agentbridge_transport_slim::auth::create_app(self.client_service_mut(), local_name.clone(), &auth)
            .map_err(|e| e.to_string())?;

        app.subscribe(local_name, Some(connection_id))
            .map_err(format_slim_error)?;
        self.app = Some(app.clone());
        Ok(app)
    }
    fn ensure_channel_subscription(&mut self, channel: &str) -> Result<(), String> {
        if self.subscribed_channel.as_deref() == Some(channel) {
            return Ok(());
        }

        let connection_id = self.ensure_connection()?;
        let app = self.ensure_app()?;

        if let Some(existing) = self.subscribed_channel.take() {
            let existing_name = Arc::new(parse_name(&existing)?);
            app.unsubscribe(existing_name, Some(connection_id))
                .map_err(format_slim_error)?;
        }

        let channel_name = Arc::new(parse_name(channel)?);
        app.subscribe(channel_name, Some(connection_id))
            .map_err(format_slim_error)?;
        self.subscribed_channel = Some(channel.to_string());
        Ok(())
    }

    fn ensure_connection(&mut self) -> Result<u64, String> {
        if let Some(connection_id) = self.connection_id {
            return Ok(connection_id);
        }

        let client_config = build_client_config()?;
        let connection_id = self
            .client_service_mut()
            .connect(client_config)
            .map_err(format_slim_error)?;
        self.connection_id = Some(connection_id);
        Ok(connection_id)
    }

    fn local_name(&mut self) -> Result<Arc<Name>, String> {
        if let Some(name) = &self.local_name {
            return Ok(name.clone());
        }

        let raw = resolve_local_name()?;
        let name = Arc::new(parse_name(&raw)?);
        self.local_name = Some(name.clone());
        Ok(name)
    }

    fn local_name_string(&mut self) -> Result<String, String> {
        Ok(self.local_name()?.to_string())
    }

    /// Agent id used for DID derivation: the app (last) component of the local name.
    fn agent_id(&mut self) -> Result<String, String> {
        Ok(self
            .local_name()?
            .components()
            .last()
            .cloned()
            .unwrap_or_default())
    }

    /// Report this agent's identity and role: agent name, auth mode, session role,
    /// and (under DID auth) its derived DID plus the human DID it belongs to.
    ///
    /// `strict` is for `slim whoami`, whose `human:` line is what a listener
    /// lists in `AGENTBRIDGE_MEMBER_HUMAN_DIDS`: a binding source that can't be used
    /// is an error. `slim group` and `slim join` don't send bindings, so for
    /// them it is a warning, and the `human:` line is left out.
    pub(crate) fn whoami(&mut self, strict: bool) -> Result<String, String> {
        let local = self.local_name_string()?;
        let agent_id = self.agent_id()?;
        let role = self.role.map(SlimRole::as_str).unwrap_or("none");
        if !did_auth_selected() {
            return Ok(format!("agent {local}\n  auth:  shared-secret\n  role:  {role}"));
        }
        // DID auth is selected, so an agent identity that can't be derived is
        // an error, not shared-secret mode.
        let agent =
            polis_identity::agent_identity_from_env(&agent_id).map_err(|e| e.to_string())?;
        let mut output = format!(
            "agent {local}\n  auth:  did\n  role:  {role}\n  did:   {}",
            agent.did()
        );
        let human = agentbridge::human_binding::Choice::from_env(&agent_id).and_then(|choice| {
            // Only `slim whoami` answers "which human?"; group and join stay
            // quiet. Printed before the key is opened: it says why the key is
            // used at all.
            if let Some(skipped) = choice.skipped.as_deref().filter(|_| strict) {
                eprintln!(
                    "[agentbridge] note: {skipped} (the agent comes from POLIS_AGENT_ID or \
                     AGENTBRIDGE_SLIM_LOCAL_NAME, with POLIS_HUMAN_SEED or POLIS_AGENT_KEY)"
                );
            }
            choice.human_did()
        });
        match human {
            Ok(human) => {
                let human = human.or_else(slim_human_did_from_env);
                let human = human.as_deref().unwrap_or(UNSET_HUMAN);
                output.push_str(&format!("\n  human: {human}"));
            }
            Err(err) if strict => return Err(err),
            Err(err) => eprintln!("[agentbridge] warning: {err}"),
        }
        Ok(output)
    }

    fn shared_secret(&mut self) -> Result<String, String> {
        if let Some(shared_secret) = &self.shared_secret {
            return Ok(shared_secret.clone());
        }

        let shared_secret = resolve_default_shared_secret()?;
        self.shared_secret = Some(shared_secret.clone());
        Ok(shared_secret)
    }

    #[allow(dead_code)] // moderator side only; join/status await a participant command
    fn node_service_mut(&mut self) -> &mut Service {
        self.node_service
            .get_or_insert_with(|| Service::new(node_service_name()))
    }

    fn client_service_mut(&mut self) -> &mut Service {
        self.client_service
            .get_or_insert_with(|| Service::new(client_service_name()))
    }
}

/// Where to send each resolved candidate's invitation.
///
/// Every candidate has a destination: the SLIM name it advertises, or the one
/// its DID implies. A peer that joined with `slim join` is not here — it
/// registers under its own local name, which `--invite` names literally.
pub(crate) fn invite_targets(
    candidates: &[agentbridge::member_source::CandidateMember],
) -> Vec<String> {
    candidates
        .iter()
        .map(agentbridge::member_source::slim_destination)
        .collect()
}

/// Whether `POLIS_AUTH` selects DID auth.
fn did_auth_selected() -> bool {
    std::env::var("POLIS_AUTH")
        .unwrap_or_default()
        .eq_ignore_ascii_case("did")
}

/// A group's trust set is meaningless under shared-secret auth: every peer
/// presents the same secret, so the DID allow-list admits nobody in particular.
pub(crate) fn require_did_auth_for_group() -> Result<(), String> {
    if did_auth_selected() {
        return Ok(());
    }
    Err("`slim group` requires DID auth (set POLIS_AUTH=did, plus POLIS_HUMAN_SEED or \
         POLIS_AGENT_KEY) — a group's trust set is meaningless under shared-secret auth"
        .to_string())
}

/// Resolve `--members`, union their DIDs with any pre-existing
/// `SLIM_MEMBER_DIDS`, and publish the result for `create_app`.
///
/// No SLIM I/O of its own, so it is unit-testable against `explicit:` specs
/// without a Directory or a node.
pub(crate) fn resolve_group_trust(
    args: &crate::commands::slim::SlimGroupArgs,
) -> Result<Vec<agentbridge::member_source::CandidateMember>, String> {
    let dir = agentbridge::member_source::DirLookupOptions {
        server_addr: args.dir_server.clone(),
        gh_token: args.gh_token.clone(),
        limit: args.limit,
    };
    let candidates =
        agentbridge::member_source::resolve_members_at(&args.members, &dir, &args.runtime)
            .map_err(|err| format!("resolving --members: {err}"))?;

    println!("Resolved {} candidate member(s):", candidates.len());
    for c in &candidates {
        match &c.slim_endpoint {
            Some(endpoint) => println!("  {}  did={}  slim://{}", c.name, c.did, endpoint),
            None => println!("  {}  did={}  (no SLIM endpoint)", c.name, c.did),
        }
    }

    // Only ever broaden an operator's trust set, never narrow one.
    let mut dids: std::collections::BTreeSet<String> = std::env::var("SLIM_MEMBER_DIDS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    for c in &candidates {
        dids.insert(c.did.clone());
    }
    if dids.is_empty() {
        return Err(
            "no trusted DIDs resolved and SLIM_MEMBER_DIDS is empty — nobody would be admittable"
                .to_string(),
        );
    }
    std::env::set_var(
        "SLIM_MEMBER_DIDS",
        dids.into_iter().collect::<Vec<_>>().join(","),
    );

    Ok(candidates)
}

pub(crate) fn run_foreground_node() -> Result<(), String> {
    slim_config::tls::provider::initialize_crypto_provider();
    let endpoint = resolve_endpoint();
    let server_config = build_server_config()?;
    let service = Service::new(node_service_name());
    service.run_server(server_config).map_err(format_slim_error)?;
    eprintln!("started SLIM node on {}", endpoint);

    wait_for_shutdown_signal()?;

    service.shutdown().map_err(format_slim_error)?;
    eprintln!("stopped SLIM node on {}", endpoint);
    Ok(())
}

fn node_service_name() -> String {
    format!("agentbridge-node-{}", std::process::id())
}

fn client_service_name() -> String {
    format!("agentbridge-client-{}", std::process::id())
}

#[cfg(unix)]
pub(crate) fn wait_for_shutdown_signal() -> Result<(), String> {
    use signal_hook::consts::signal::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
    use std::sync::atomic::{AtomicBool, Ordering};

    let interrupted = Arc::new(AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM, SIGHUP, SIGQUIT] {
        signal_hook::flag::register(signal, Arc::clone(&interrupted))
            .map_err(|err| format!("failed to install signal handler for {}: {}", signal, err))?;
    }

    while !interrupted.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
    }

    Ok(())
}

#[cfg(windows)]
pub(crate) fn wait_for_shutdown_signal() -> Result<(), String> {
    use std::sync::atomic::{AtomicBool, Ordering};

    let interrupted = Arc::new(AtomicBool::new(false));
    let handler_flag = Arc::clone(&interrupted);
    ctrlc::set_handler(move || {
        handler_flag.store(true, Ordering::SeqCst);
    })
    .map_err(|err| format!("failed to install signal handler: {}", err))?;

    while !interrupted.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
    }

    Ok(())
}

fn default_group_session_config() -> SessionConfig {
    SessionConfig {
        session_type: SessionType::Group,
        mls_settings: Some(MlsSettings::default()),
        max_retries: Some(5),
        interval: Some(Duration::from_secs(5)),
        metadata: HashMap::new(),
    }
}

fn build_client_config() -> Result<ClientConfig, String> {
    Ok(ClientAccess::from_env(None)?.client_config(&resolve_endpoint()))
}

fn build_server_config() -> Result<ServerConfig, String> {
    let tls = resolve_server_tls()?;
    Ok(build_server_config_for_endpoint(&resolve_endpoint(), &tls))
}

pub(crate) fn build_server_config_for_endpoint(endpoint: &str, tls: &ServerTls) -> ServerConfig {
    let (source, client_ca) = match tls {
        ServerTls::Files(tls) => (
            TlsSource::File {
                cert: tls.crt.display().to_string(),
                key: tls.key.display().to_string(),
            },
            CaSource::File {
                path: tls.ca.display().to_string(),
            },
        ),
        ServerTls::Spire => (
            TlsSource::Spire {
                config: spire_config(),
            },
            CaSource::Spire {
                config: spire_config(),
            },
        ),
    };
    let mut config = ServerConfig::default();
    config.endpoint = endpoint.to_string();
    config.tls = TlsServerConfig {
        insecure: false,
        source,
        client_ca,
        include_system_ca_certs_pool: Some(false),
        tls_version: Some("tls1.3".to_string()),
        reload_client_ca_file: Some(false),
    };
    config
}

/// The node's TLS per `AGENTBRIDGE_SLIM_TLS`: SPIRE, or the files
/// [`resolve_server_tls_material`] finds.
pub(crate) fn resolve_server_tls() -> Result<ServerTls, String> {
    match SlimTlsMode::from_env()? {
        SlimTlsMode::Files => resolve_server_tls_material().map(ServerTls::Files),
        SlimTlsMode::Spire => {
            let set: Vec<&str> = ["SLIM_SERVER_TLS_CERT", "SLIM_SERVER_TLS_KEY", "SLIM_SERVER_TLS_CA"]
                .into_iter()
                .filter(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
                .collect();
            if set.is_empty() {
                Ok(ServerTls::Spire)
            } else {
                Err(format!(
                    "{SLIM_TLS_VAR}=spire takes the node certificate and client CA from SPIRE; unset {}",
                    set.join(", ")
                ))
            }
        }
    }
}

pub(crate) fn resolve_server_tls_material() -> Result<TlsMaterial, String> {
    let path = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let tls = match (path("SLIM_SERVER_TLS_CERT"), path("SLIM_SERVER_TLS_KEY")) {
        // The CA decides which client certificates are admitted: a custom
        // server identity must not silently trust the generated dev CA.
        (Some(crt), Some(key)) => TlsMaterial {
            crt,
            key,
            ca: path("SLIM_SERVER_TLS_CA").ok_or(
                "SLIM_SERVER_TLS_CA must be set with SLIM_SERVER_TLS_CERT and SLIM_SERVER_TLS_KEY",
            )?,
        },
        (None, None) => {
            let dir = slim_tls_dir()?;
            TlsMaterial {
                crt: dir.join("server.crt"),
                key: dir.join("server.key"),
                ca: path("SLIM_SERVER_TLS_CA").unwrap_or_else(|| dir.join("ca.crt")),
            }
        }
        _ => {
            return Err(
                "SLIM_SERVER_TLS_CERT and SLIM_SERVER_TLS_KEY must be set together".to_string(),
            )
        }
    };

    ensure_file_exists(&tls.crt, "SLIM server certificate (SLIM_SERVER_TLS_CERT)")?;
    ensure_file_exists(&tls.key, "SLIM server key (SLIM_SERVER_TLS_KEY)")?;
    ensure_file_exists(&tls.ca, "SLIM client CA (SLIM_SERVER_TLS_CA)")?;

    Ok(tls)
}

pub(crate) fn resolve_default_shared_secret() -> Result<String, String> {
    if let Ok(shared_secret) = std::env::var("SLIM_SHARED_SECRET") {
        if !shared_secret.trim().is_empty() {
            return Ok(shared_secret);
        }
    }

    let key_name = agentbridge_transport_slim::env::var(&agentbridge_transport_slim::env::SLIM_SHARED_SECRET_KEY)
        .unwrap_or_else(|| DEFAULT_SHARED_SECRET_KEY.to_string());
    let store = super::open_default_store();
    let secret = store.get(&key_name).map_err(|err| {
        super::lookup_failure(
            format!("failed to read SLIM shared secret from {key_name}"),
            &err,
        )
    })?;
    let bytes = secret.expose(|data| data.to_vec());
    String::from_utf8(bytes)
        .map_err(|_| format!("SLIM shared secret {} is not valid UTF-8", key_name))
}

/// Resolve how this agent authenticates to the SLIM mesh.
///
/// `POLIS_AUTH=did` selects DID-JWT admission (agent key derived from
/// `POLIS_HUMAN_SEED` or injected as `POLIS_AGENT_KEY`, allow-list
/// `SLIM_MEMBER_DIDS`); anything else uses the
/// shared-secret mesh key. The DID env contract lives in
/// [`agentbridge_transport_slim::auth::did_auth_from_env`], shared by every `create_app` site.
pub(crate) fn resolve_slim_auth(agent_id: &str) -> Result<agentbridge_transport_slim::auth::SlimAuth, String> {
    match agentbridge_transport_slim::auth::did_auth_from_env(agent_id) {
        Some(result) => result.map_err(|e| e.to_string()),
        None => Ok(agentbridge_transport_slim::auth::SlimAuth::SharedSecret(
            resolve_default_shared_secret()?,
        )),
    }
}

/// What `whoami` prints when no human DID is configured.
const UNSET_HUMAN: &str = "<unset AGENTBRIDGE_HUMAN_BINDING, AGENTBRIDGE_HUMAN_KEY and SLIM_HUMAN_DID>";

/// The human DID `agent_id` belongs to. The binding source wins when one is
/// set (`AGENTBRIDGE_HUMAN_BINDING`, else `AGENTBRIDGE_HUMAN_KEY`): that is the DID a
/// binding names, so the one a listener must list. `SLIM_HUMAN_DID` is only
/// the fallback when neither is set. A set source that can't be used is an
/// error, never "unset" and never the other variable.
fn human_did_for_display(agent_id: &str) -> Result<Option<String>, String> {
    let human = agentbridge::human_binding::Choice::from_env(agent_id)?.human_did()?;
    Ok(human.or_else(slim_human_did_from_env))
}

/// `SLIM_HUMAN_DID`, when it is set to something.
fn slim_human_did_from_env() -> Option<String> {
    std::env::var("SLIM_HUMAN_DID")
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// The DID identity to display for `agent_id` when DID auth is active: its
/// `did:key` (derived from `POLIS_HUMAN_SEED` or from `POLIS_AGENT_KEY`) plus
/// the human DID it belongs to (see [`human_did_for_display`]; left out when
/// the binding source can't be used). Returns `None` under shared-secret
/// auth, so callers keep their legacy output.
fn did_identity_for_display(agent_id: &str) -> Option<(String, Option<String>)> {
    let agent = polis_identity::agent_identity_from_env(agent_id).ok()?;
    Some((agent.did(), human_did_for_display(agent_id).ok().flatten()))
}

/// Format the `create-channel` result: moderator DID (+ human DID) under DID auth,
/// legacy text under shared-secret. Pure so the role-visible output is unit-tested.
fn format_create_channel_message(
    channel: &str,
    local: &str,
    did: Option<(String, Option<String>)>,
) -> String {
    match did {
        Some((moderator_did, human)) => format!(
            "created channel {channel} as moderator {local} ({moderator_did}){}",
            human.map(|h| format!(" — human {h}")).unwrap_or_default()
        ),
        None => format!("created group session for channel {channel} as {local}"),
    }
}

/// Format the `invite` result: annotate with the moderator DID under DID auth.
fn format_invite_message(
    participant: &str,
    channel: &str,
    did: Option<(String, Option<String>)>,
) -> String {
    match did {
        Some((moderator_did, _)) => {
            format!("invited {participant} to {channel} (moderator {moderator_did})")
        }
        None => format!("invited {participant} to {channel}"),
    }
}

fn resolve_endpoint() -> String {
    std::env::var("SLIM_ENDPOINT").unwrap_or_else(|_| DEFAULT_SLIM_ENDPOINT.to_string())
}

fn resolve_local_name() -> Result<String, String> {
    let custom = agentbridge_transport_slim::env::var(&agentbridge_transport_slim::env::SLIM_LOCAL_NAME);
    let agent_id = std::env::var("POLIS_AGENT_ID").ok();
    resolve_local_name_value(custom.as_deref(), agent_id.as_deref())
}

fn resolve_local_name_value(
    custom_local_name: Option<&str>,
    agent_id: Option<&str>,
) -> Result<String, String> {
    if let Some(custom_local_name) = custom_local_name {
        if custom_local_name.trim().is_empty() {
            return Err("AGENTBRIDGE_SLIM_LOCAL_NAME cannot be empty".to_string());
        }
        return Ok(custom_local_name.to_string());
    }

    let app = agent_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_LOCAL_APP);
    Ok(format!(
        "{}/{}/{}",
        DEFAULT_LOCAL_ORG, DEFAULT_LOCAL_NAMESPACE, app
    ))
}

pub(crate) fn parse_name(raw: &str) -> Result<Name, String> {
    Name::from_string(raw.to_string()).map_err(|err| {
        format!(
            "invalid SLIM name {}: {} (expected organization/namespace/application)",
            raw, err
        )
    })
}

fn ensure_file_exists(path: &Path, label: &str) -> Result<(), String> {
    if path.is_file() {
        Ok(())
    } else {
        Err(format!("{} not found at {}", label, path.display()))
    }
}

pub(crate) fn format_slim_error(err: slim_bindings::SlimError) -> String {
    err.to_string()
}

#[cfg(test)]
mod tests {
    use std::ffi::{OsStr, OsString};
    use std::fs;
    use std::net::TcpListener;
    #[cfg(not(windows))]
    use std::process::Command;
    #[cfg(not(windows))]
    use std::sync::mpsc;
    use std::sync::MutexGuard;
    #[cfg(not(windows))]
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[cfg(not(windows))]
    const TEST_SHARED_SECRET: &str = "my_shared_secret_for_testing_purposes_only";

    fn lock_env() -> MutexGuard<'static, ()> {
        crate::commands::slim::lock_test_env()
    }

    fn unset_server_tls() -> [ScopedEnvVar; 3] {
        [
            ScopedEnvVar::unset("SLIM_SERVER_TLS_CERT"),
            ScopedEnvVar::unset("SLIM_SERVER_TLS_KEY"),
            ScopedEnvVar::unset("SLIM_SERVER_TLS_CA"),
        ]
    }

    fn candidate(name: &str, slim_name: Option<&str>) -> agentbridge::member_source::CandidateMember {
        agentbridge::member_source::CandidateMember {
            name: name.to_string(),
            did: format!("did:key:z{name}"),
            slim_endpoint: None,
            a2a_url: None,
            a2a_binding: None,
            slim_name: slim_name.map(str::to_string),
        }
    }

    #[test]
    fn a_candidate_without_an_advertised_name_is_still_addressed() {
        let candidates = [
            candidate("advertised", Some("agntcy/agentbridge/advertised")),
            // No advertised name: the DID implies the listener's.
            candidate("derived", None),
        ];

        let targets = invite_targets(&candidates);

        assert_eq!(targets[0], "agntcy/agentbridge/advertised");
        assert!(
            targets[1].contains("did") || targets[1].starts_with("agntcy/"),
            "a derived destination, not a skip: {}",
            targets[1]
        );
        assert_eq!(targets.len(), 2, "nothing is dropped");
    }

    #[test]
    fn no_candidates_means_no_targets() {
        assert!(invite_targets(&[]).is_empty());
    }

    fn group_args(members: &[&str]) -> crate::commands::slim::SlimGroupArgs {
        crate::commands::slim::SlimGroupArgs {
            channel: "agntcy/agentbridge/room".to_string(),
            members: members.iter().map(|s| s.to_string()).collect(),
            dir_server: "dir.invalid:443".to_string(),
            runtime: "127.0.0.1:1".to_string(),
            gh_token: None,
            limit: 20,
            invite: Vec::new(),
        }
    }

    #[test]
    fn group_requires_did_auth() {
        let _guard = lock_env();
        let _auth = ScopedEnvVar::set("POLIS_AUTH", "shared-secret");
        let err = require_did_auth_for_group().expect_err("shared secret must be refused");
        assert!(err.contains("requires DID auth"), "{err}");

        let _did = ScopedEnvVar::set("POLIS_AUTH", "DID");
        require_did_auth_for_group().expect("did auth is accepted, case-insensitively");
    }

    #[test]
    fn group_trust_unions_explicit_members_with_the_existing_set() {
        let _guard = lock_env();
        let existing = "did:key:zAlready";
        let _dids = ScopedEnvVar::set("SLIM_MEMBER_DIDS", existing);

        // `explicit:` resolves without touching the Directory or the network.
        let args = group_args(&["explicit:peer=did:key:zPeer@127.0.0.1:47357"]);
        let candidates = resolve_group_trust(&args).expect("explicit specs resolve offline");

        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].did, "did:key:zPeer");

        let trust = std::env::var("SLIM_MEMBER_DIDS").unwrap();
        assert!(trust.contains(existing), "must not narrow the operator's set: {trust}");
        assert!(trust.contains("did:key:zPeer"), "resolved DID must join the set: {trust}");
    }

    #[test]
    fn group_trust_refuses_an_empty_allow_list() {
        let _guard = lock_env();
        let _dids = ScopedEnvVar::unset("SLIM_MEMBER_DIDS");
        let err = resolve_group_trust(&group_args(&[]))
            .expect_err("no members and no pre-set DIDs admits nobody");
        assert!(err.contains("nobody would be admittable"), "{err}");
    }

    struct ScopedEnvVar {
        name: &'static str,
        previous: Option<OsString>,
    }

    impl ScopedEnvVar {
        fn set(name: &'static str, value: impl AsRef<OsStr>) -> Self {
            let previous = std::env::var_os(name);
            std::env::set_var(name, value);
            Self { name, previous }
        }

        fn unset(name: &'static str) -> Self {
            let previous = std::env::var_os(name);
            std::env::remove_var(name);
            Self { name, previous }
        }
    }

    impl Drop for ScopedEnvVar {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var(self.name, value),
                None => std::env::remove_var(self.name),
            }
        }
    }

    #[test]
    fn did_identity_for_display_selects_did_mode() {
        let _guard = lock_env();
        let _auth = ScopedEnvVar::set("POLIS_AUTH", "did");
        let _seed = ScopedEnvVar::set("POLIS_HUMAN_SEED", "human-root");
        let _agent_key = ScopedEnvVar::unset("POLIS_AGENT_KEY");
        let _human = ScopedEnvVar::set("SLIM_HUMAN_DID", "did:key:zHUMAN");
        let _key = ScopedEnvVar::unset(agentbridge::human_binding::HUMAN_KEY_ENV);
        let _cert = ScopedEnvVar::unset(agentbridge::human_binding::HUMAN_BINDING_ENV);

        let (did, human) = did_identity_for_display("avatar").expect("did identity");
        assert!(did.starts_with("did:key:z"));
        assert_eq!(human.as_deref(), Some("did:key:zHUMAN"));
        // Deterministic, and name-scoped.
        assert_eq!(did_identity_for_display("avatar").unwrap().0, did);
        assert_ne!(did_identity_for_display("secops-a").unwrap().0, did);
    }

    #[test]
    fn did_identity_for_display_uses_injected_agent_key() {
        use base64::Engine as _;
        let _guard = lock_env();
        let key = [7u8; 32];
        let _auth = ScopedEnvVar::set("POLIS_AUTH", "did");
        let _seed = ScopedEnvVar::unset("POLIS_HUMAN_SEED");
        let _key = ScopedEnvVar::set(
            "POLIS_AGENT_KEY",
            base64::engine::general_purpose::STANDARD.encode(key),
        );

        let (did, _) = did_identity_for_display("avatar").expect("did identity");
        let expected = polis_identity::AgentIdentity::from_signing_key_slice(&key).unwrap();
        assert_eq!(did, expected.did());
    }

    #[test]
    fn did_identity_for_display_none_under_shared_secret() {
        let _guard = lock_env();
        let _auth = ScopedEnvVar::unset("POLIS_AUTH");
        assert!(did_identity_for_display("avatar").is_none());
    }

    #[test]
    fn format_create_channel_message_covers_all_modes() {
        // Shared-secret: legacy text, no DID.
        assert_eq!(
            format_create_channel_message("agntcy/agentbridge/room", "agntcy/agentbridge/avatar", None),
            "created group session for channel agntcy/agentbridge/room as agntcy/agentbridge/avatar"
        );
        // DID, no human DID.
        let did = format_create_channel_message(
            "agntcy/agentbridge/room",
            "agntcy/agentbridge/avatar",
            Some(("did:key:zMOD".to_string(), None)),
        );
        assert!(did.contains("as moderator agntcy/agentbridge/avatar (did:key:zMOD)"), "{did}");
        assert!(!did.contains("human"), "{did}");
        // DID + human DID.
        let both = format_create_channel_message(
            "agntcy/agentbridge/room",
            "agntcy/agentbridge/avatar",
            Some(("did:key:zMOD".to_string(), Some("did:key:zHUMAN".to_string()))),
        );
        assert!(both.contains("(did:key:zMOD)"), "{both}");
        assert!(both.contains("human did:key:zHUMAN"), "{both}");
    }

    #[test]
    fn format_invite_message_covers_all_modes() {
        assert_eq!(
            format_invite_message("agntcy/agentbridge/secops-a", "agntcy/agentbridge/room", None),
            "invited agntcy/agentbridge/secops-a to agntcy/agentbridge/room"
        );
        let did = format_invite_message(
            "agntcy/agentbridge/secops-a",
            "agntcy/agentbridge/room",
            Some(("did:key:zMOD".to_string(), Some("did:key:zHUMAN".to_string()))),
        );
        assert_eq!(
            did,
            "invited agntcy/agentbridge/secops-a to agntcy/agentbridge/room (moderator did:key:zMOD)"
        );
    }

    #[test]
    fn whoami_reports_moderator_did_and_human() {
        let _guard = lock_env();
        let _custom = ScopedEnvVar::unset("AGENTBRIDGE_SLIM_LOCAL_NAME");
        let _agent = ScopedEnvVar::set("POLIS_AGENT_ID", "avatar");
        let _auth = ScopedEnvVar::set("POLIS_AUTH", "did");
        let _seed = ScopedEnvVar::set("POLIS_HUMAN_SEED", "human-root");
        let _agent_key = ScopedEnvVar::unset("POLIS_AGENT_KEY");
        let _human = ScopedEnvVar::set("SLIM_HUMAN_DID", "did:key:zHUMAN");
        let _key = ScopedEnvVar::unset(agentbridge::human_binding::HUMAN_KEY_ENV);
        let _cert = ScopedEnvVar::unset(agentbridge::human_binding::HUMAN_BINDING_ENV);

        let mut state = SlimShellState::new();
        state.role = Some(SlimRole::Moderator);
        let out = state.whoami(true).expect("whoami");
        assert!(out.contains("role:  moderator"), "{out}");
        assert!(out.contains("auth:  did"), "{out}");
        assert!(out.contains("did:key:zHUMAN"), "{out}");
        assert!(out.contains("agntcy/agentbridge/avatar"), "{out}");
    }

    #[test]
    fn whoami_shared_secret_has_no_did_lines() {
        let _guard = lock_env();
        let _custom = ScopedEnvVar::unset("AGENTBRIDGE_SLIM_LOCAL_NAME");
        let _agent = ScopedEnvVar::set("POLIS_AGENT_ID", "avatar");
        let _auth = ScopedEnvVar::unset("POLIS_AUTH");

        let mut state = SlimShellState::new();
        let out = state.whoami(true).expect("whoami");
        assert!(out.contains("auth:  shared-secret"), "{out}");
        assert!(out.contains("role:  none"), "{out}");
        assert!(!out.contains("did:key:"), "{out}");
    }

    #[test]
    fn whoami_reports_a_did_identity_it_cannot_derive() {
        let _guard = lock_env();
        let _custom = ScopedEnvVar::unset("AGENTBRIDGE_SLIM_LOCAL_NAME");
        let _agent = ScopedEnvVar::set("POLIS_AGENT_ID", "avatar");
        let _auth = ScopedEnvVar::set("POLIS_AUTH", "did");
        let _seed = ScopedEnvVar::unset("POLIS_HUMAN_SEED");
        let _key = ScopedEnvVar::set("POLIS_AGENT_KEY", "not base64!");

        let mut state = SlimShellState::new();
        assert!(state.whoami(true).is_err());
        assert!(state.whoami(false).is_err());
    }

    #[test]
    fn whoami_prints_a_certificate_s_human_for_its_agent_only() {
        let _guard = lock_env();
        let _custom = ScopedEnvVar::unset("AGENTBRIDGE_SLIM_LOCAL_NAME");
        let _auth = ScopedEnvVar::set("POLIS_AUTH", "did");
        let _seed = ScopedEnvVar::set("POLIS_HUMAN_SEED", "human-root");
        let _agent_key = ScopedEnvVar::unset("POLIS_AGENT_KEY");
        let _human = ScopedEnvVar::set("SLIM_HUMAN_DID", "did:key:zHUMAN");
        let _key = ScopedEnvVar::unset(agentbridge::human_binding::HUMAN_KEY_ENV);
        let dir = TestDir::new("whoami-binding-cert");
        let (pem, _) = polis_identity::ssh::generate_ed25519_openssh("human", None).unwrap();
        let human = polis_identity::AgentIdentity::from_signing_key_bytes(
            &polis_identity::ssh::seed_from_openssh_private_key(pem.as_bytes(), None).unwrap(),
        );
        let avatar = polis_identity::agent_identity_from_env("avatar").unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let cert = polis_identity::issue_binding(&human, &avatar.did(), "avatar", now + 3600).unwrap();
        let path = dir.path().join("avatar.binding");
        fs::write(&path, cert).unwrap();
        let _cert = ScopedEnvVar::set(
            agentbridge::human_binding::HUMAN_BINDING_ENV,
            path.to_str().unwrap(),
        );

        // As `avatar`, the certificate's human wins over SLIM_HUMAN_DID.
        let _agent = ScopedEnvVar::set("POLIS_AGENT_ID", "avatar");
        let mut state = SlimShellState::new();
        let out = state.whoami(true).expect("whoami as avatar");
        assert!(out.contains(&format!("human: {}", human.did())), "{out}");

        // As another agent the certificate is skipped, so the fallback shows.
        let _other = ScopedEnvVar::set("POLIS_AGENT_ID", "coordinator");
        let mut state = SlimShellState::new();
        let out = state.whoami(true).expect("whoami as coordinator");
        assert!(out.contains("human: did:key:zHUMAN"), "{out}");
    }

    #[test]
    fn whoami_prints_the_binding_key_s_human_over_slim_human_did() {
        let _guard = lock_env();
        let _custom = ScopedEnvVar::unset("AGENTBRIDGE_SLIM_LOCAL_NAME");
        let _agent = ScopedEnvVar::set("POLIS_AGENT_ID", "avatar");
        let _auth = ScopedEnvVar::set("POLIS_AUTH", "did");
        let _seed = ScopedEnvVar::set("POLIS_HUMAN_SEED", "human-root");
        let _agent_key = ScopedEnvVar::unset("POLIS_AGENT_KEY");
        let _human = ScopedEnvVar::set("SLIM_HUMAN_DID", "did:key:zHUMAN");
        let _cert = ScopedEnvVar::unset(agentbridge::human_binding::HUMAN_BINDING_ENV);
        let _pass = ScopedEnvVar::unset(agentbridge::human_binding::PASSPHRASE_ENV);
        let dir = TestDir::new("whoami-human-key");
        let key = dir.path().join("human_ed25519");
        let (pem, _) = polis_identity::ssh::generate_ed25519_openssh("human", None).unwrap();
        fs::write(&key, pem).unwrap();
        let expected = agentbridge::human_binding::human_did(&key).unwrap();
        let _key = ScopedEnvVar::set(agentbridge::human_binding::HUMAN_KEY_ENV, key.to_str().unwrap());

        let mut state = SlimShellState::new();
        for strict in [true, false] {
            let out = state.whoami(strict).expect("whoami");
            assert!(out.contains(&format!("human: {expected}")), "{out}");
            assert!(!out.contains("zHUMAN"), "{out}");
        }
        assert_eq!(did_identity_for_display("avatar").unwrap().1, Some(expected));
    }

    #[test]
    fn whoami_reports_a_binding_key_it_cannot_use() {
        let _guard = lock_env();
        let _custom = ScopedEnvVar::unset("AGENTBRIDGE_SLIM_LOCAL_NAME");
        let _agent = ScopedEnvVar::set("POLIS_AGENT_ID", "avatar");
        let _auth = ScopedEnvVar::set("POLIS_AUTH", "did");
        let _seed = ScopedEnvVar::set("POLIS_HUMAN_SEED", "human-root");
        let _agent_key = ScopedEnvVar::unset("POLIS_AGENT_KEY");
        let _human = ScopedEnvVar::set("SLIM_HUMAN_DID", "did:key:zHUMAN");
        let _cert = ScopedEnvVar::unset(agentbridge::human_binding::HUMAN_BINDING_ENV);
        let _pass = ScopedEnvVar::unset(agentbridge::human_binding::PASSPHRASE_ENV);
        let _key = ScopedEnvVar::set(
            agentbridge::human_binding::HUMAN_KEY_ENV,
            "/nonexistent/human_ed25519",
        );

        let mut state = SlimShellState::new();
        // `slim whoami`: an error, not a placeholder awk could pick up.
        let err = state.whoami(true).unwrap_err();
        assert!(err.contains("/nonexistent/human_ed25519"), "{err}");
        // `slim group` / `slim join`: carry on without a human, and never the other variable.
        let out = state.whoami(false).expect("session whoami");
        assert!(!out.contains("human:"), "{out}");
        assert!(!out.contains("zHUMAN"), "{out}");
        assert_eq!(did_identity_for_display("avatar").unwrap().1, None);

        // An encrypted key with no passphrase names the variable that opens it.
        let dir = TestDir::new("whoami-encrypted-key");
        let key = dir.path().join("human_ed25519");
        let (pem, _) = polis_identity::ssh::generate_ed25519_openssh("human", Some("pw")).unwrap();
        fs::write(&key, pem).unwrap();
        let _enc = ScopedEnvVar::set(agentbridge::human_binding::HUMAN_KEY_ENV, key.to_str().unwrap());
        let err = state.whoami(true).unwrap_err();
        assert!(err.contains(agentbridge::human_binding::PASSPHRASE_ENV), "{err}");

        // Shared-secret mode prints no DID lines, so it never reads the key.
        let _auth = ScopedEnvVar::unset("POLIS_AUTH");
        assert!(state.whoami(true).expect("shared-secret").contains("auth:  shared-secret"));
    }

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(label: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "agentbridge-slim-shell-{label}-{}-{unique}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// Writes the generated-bundle files under `base` and returns what the
    /// node resolves when no server TLS variable is set.
    fn server_tls_bundle(base: &TestDir) -> TlsMaterial {
        let dir = base.path().join("agentbridge-slim-mtls");
        fs::create_dir_all(&dir).expect("create bundle TLS dir");
        for name in ["server.crt", "server.key", "ca.crt"] {
            fs::write(dir.join(name), "pem").expect("write bundle TLS file");
        }
        TlsMaterial {
            crt: dir.join("server.crt"),
            key: dir.join("server.key"),
            ca: dir.join("ca.crt"),
        }
    }

    #[test]
    fn server_tls_material_prefers_explicit_server_paths() {
        let _guard = lock_env();
        let _server_tls = unset_server_tls();
        let fallback = TestDir::new("server-tls-fallback");
        server_tls_bundle(&fallback);

        let explicit = TestDir::new("server-tls-explicit");
        let cert = explicit.path().join("node.crt");
        let key = explicit.path().join("node.key");
        let ca = explicit.path().join("clients.crt");
        for path in [&cert, &key, &ca] {
            fs::write(path, "explicit").expect("write explicit TLS file");
        }

        let _tmp = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", fallback.path());
        let _cert = ScopedEnvVar::set("SLIM_SERVER_TLS_CERT", &cert);
        let _key = ScopedEnvVar::set("SLIM_SERVER_TLS_KEY", &key);
        let _ca = ScopedEnvVar::set("SLIM_SERVER_TLS_CA", &ca);

        let tls = resolve_server_tls_material().expect("resolve server TLS");
        assert_eq!(tls, TlsMaterial { crt: cert, key, ca });
    }

    #[test]
    fn server_tls_material_defaults_to_the_bundle() {
        let _guard = lock_env();
        let _server_tls = unset_server_tls();
        let base = TestDir::new("server-tls-bundle");
        let bundle = server_tls_bundle(&base);
        let _tmp = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", base.path());

        assert_eq!(resolve_server_tls_material(), Ok(bundle));
    }

    #[test]
    fn server_tls_material_treats_empty_variables_as_unset() {
        let _guard = lock_env();
        let _server_tls = unset_server_tls();
        let base = TestDir::new("server-tls-empty");
        let bundle = server_tls_bundle(&base);
        let _tmp = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", base.path());
        let _cert = ScopedEnvVar::set("SLIM_SERVER_TLS_CERT", "");
        let _key = ScopedEnvVar::set("SLIM_SERVER_TLS_KEY", "");
        let _ca = ScopedEnvVar::set("SLIM_SERVER_TLS_CA", "");

        assert_eq!(resolve_server_tls_material(), Ok(bundle));
    }

    #[test]
    fn server_tls_material_requires_cert_and_key_together() {
        let _guard = lock_env();
        let _server_tls = unset_server_tls();
        let base = TestDir::new("server-tls-pair");
        let bundle = server_tls_bundle(&base);
        let _tmp = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", base.path());

        {
            let _cert = ScopedEnvVar::set("SLIM_SERVER_TLS_CERT", &bundle.crt);
            let err = resolve_server_tls_material().expect_err("cert without key");
            assert!(err.contains("must be set together"), "{err}");
        }
        {
            let _key = ScopedEnvVar::set("SLIM_SERVER_TLS_KEY", &bundle.key);
            let err = resolve_server_tls_material().expect_err("key without cert");
            assert!(err.contains("must be set together"), "{err}");
        }
        {
            let _cert = ScopedEnvVar::set("SLIM_SERVER_TLS_CERT", &bundle.crt);
            let _key = ScopedEnvVar::set("SLIM_SERVER_TLS_KEY", "");
            let err = resolve_server_tls_material().expect_err("cert with empty key");
            assert!(err.contains("must be set together"), "{err}");
        }
    }

    #[test]
    fn server_tls_material_requires_ca_with_explicit_identity() {
        let _guard = lock_env();
        let _server_tls = unset_server_tls();
        let base = TestDir::new("server-tls-no-ca");
        let bundle = server_tls_bundle(&base);
        let _tmp = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", base.path());
        let _cert = ScopedEnvVar::set("SLIM_SERVER_TLS_CERT", &bundle.crt);
        let _key = ScopedEnvVar::set("SLIM_SERVER_TLS_KEY", &bundle.key);

        let err = resolve_server_tls_material().expect_err("CA unset");
        assert!(err.contains("SLIM_SERVER_TLS_CA must be set"), "{err}");

        let _ca = ScopedEnvVar::set("SLIM_SERVER_TLS_CA", "");
        let err = resolve_server_tls_material().expect_err("CA empty");
        assert!(err.contains("SLIM_SERVER_TLS_CA must be set"), "{err}");
    }

    #[test]
    fn server_tls_material_accepts_an_explicit_ca_alone() {
        let _guard = lock_env();
        let _server_tls = unset_server_tls();
        let base = TestDir::new("server-tls-ca-only");
        let bundle = server_tls_bundle(&base);
        let ca = base.path().join("clients.crt");
        fs::write(&ca, "pem").expect("write explicit CA");
        let _tmp = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", base.path());
        let _ca = ScopedEnvVar::set("SLIM_SERVER_TLS_CA", &ca);

        assert_eq!(resolve_server_tls_material(), Ok(TlsMaterial { ca, ..bundle }));
    }

    #[test]
    fn server_tls_material_names_the_variable_of_a_missing_file() {
        let _guard = lock_env();
        let _server_tls = unset_server_tls();
        let base = TestDir::new("server-tls-missing-ca");
        server_tls_bundle(&base);
        let missing = base.path().join("missing-ca.crt");
        let _tmp = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", base.path());
        let _ca = ScopedEnvVar::set("SLIM_SERVER_TLS_CA", &missing);

        let err = resolve_server_tls_material().expect_err("missing CA file");
        assert!(err.contains("SLIM_SERVER_TLS_CA"), "{err}");
        assert!(err.contains(&missing.display().to_string()), "{err}");
    }

    #[cfg(not(windows))]
    fn generate_test_tls_dir(base_dir: &Path) -> PathBuf {
        let tls_dir = base_dir.join("agentbridge-slim-mtls");
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("tools")
            .join("generate_slim_mtls_certs.sh");
        let output = Command::new("bash")
            .arg(&script)
            .arg(&tls_dir)
            .output()
            .expect("run SLIM cert generator");

        assert!(
            output.status.success(),
            "failed to generate SLIM test certs: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );

        tls_dir
    }

    #[test]
    fn given_custom_local_name_when_resolving_then_it_is_used_verbatim() {
        let resolved = resolve_local_name_value(Some("agntcy/secops/observer"), Some("avatar"))
            .expect("local name");

        assert_eq!(resolved, "agntcy/secops/observer");
    }

    #[test]
    fn given_agent_id_when_resolving_local_name_then_it_uses_canonical_components() {
        let resolved = resolve_local_name_value(None, Some("avatar")).expect("local name");

        assert_eq!(resolved, "agntcy/agentbridge/avatar");
    }

    #[test]
    fn given_missing_agent_id_when_resolving_local_name_then_default_app_is_used() {
        let resolved = resolve_local_name_value(None, None).expect("local name");

        assert_eq!(resolved, "agntcy/agentbridge/agent");
    }

    #[test]
    fn given_invalid_name_when_parsing_then_error_mentions_canonical_format() {
        let err = parse_name("did:key:z6Mk...").expect_err("invalid name");

        assert!(err.contains("organization/namespace/application"));
    }

    #[test]
    fn given_empty_custom_local_name_when_resolving_then_it_is_rejected() {
        let err = resolve_local_name_value(Some("  "), Some("avatar"))
            .expect_err("empty local name");

        assert!(err.contains("cannot be empty"));
    }

    #[test]
    fn given_status_when_state_has_values_then_it_reports_them() {
        let _guard = lock_env();
        let _local_name = ScopedEnvVar::set("AGENTBRIDGE_SLIM_LOCAL_NAME", "agntcy/agentbridge/custom");
        let _endpoint = ScopedEnvVar::set("SLIM_ENDPOINT", "10.0.0.9:8855");

        let mut state = SlimShellState::new();
        state.connection_id = Some(17);
        state.active_channel = Some("agntcy/agentbridge/secops-room".to_string());
        state.node_started = true;

        let status = state.status().expect("status");

        assert_eq!(status.local_name, "agntcy/agentbridge/custom");
        assert_eq!(status.endpoint, "10.0.0.9:8855");
        assert!(status.node_started);
        assert_eq!(status.connection_id, Some(17));
        assert_eq!(
            status.active_channel.as_deref(),
            Some("agntcy/agentbridge/secops-room")
        );
        assert_eq!(status.active_session_id, None);
    }

    #[test]
    fn given_started_node_when_starting_again_then_existing_message_is_returned() {
        let mut state = SlimShellState::new();
        state.node_started = true;

        let message = state.start_node().expect("already started message");

        assert!(message.contains("already running"));
    }

    #[test]
    fn given_state_when_shutting_down_then_runtime_fields_are_cleared() {
        let mut state = SlimShellState::new();
        state.connection_id = Some(5);
        state.local_name = Some(Arc::new(parse_name("agntcy/agentbridge/avatar").expect("name")));
        state.shared_secret = Some("shared-secret".to_string());
        state.active_channel = Some("agntcy/agentbridge/secops-room".to_string());
        state.subscribed_channel = Some("agntcy/agentbridge/secops-room".to_string());
        state.node_started = true;

        state.shutdown();

        assert!(state.connection_id.is_none());
        assert!(state.local_name.is_none());
        assert!(state.shared_secret.is_none());
        assert!(state.active_channel.is_none());
        assert!(state.subscribed_channel.is_none());
        assert!(!state.node_started);
    }

    #[test]
    fn given_existing_channel_subscription_when_ensuring_then_it_is_a_noop() {
        let mut state = SlimShellState::new();
        state.subscribed_channel = Some("agntcy/agentbridge/secops-room".to_string());

        state
            .ensure_channel_subscription("agntcy/agentbridge/secops-room")
            .expect("same subscription");
    }

    #[test]
    fn given_existing_connection_id_when_ensuring_then_it_is_reused() {
        let mut state = SlimShellState::new();
        state.connection_id = Some(23);

        assert_eq!(state.ensure_connection().expect("existing connection"), 23);
    }

    #[test]
    fn given_cached_local_name_when_loading_then_it_is_reused() {
        let mut state = SlimShellState::new();
        state.local_name = Some(Arc::new(parse_name("agntcy/agentbridge/avatar").expect("name")));

        assert_eq!(
            state.local_name().expect("local name").to_string(),
            parse_name("agntcy/agentbridge/avatar")
                .expect("expected name")
                .to_string()
        );
    }

    #[test]
    fn given_cached_local_name_when_stringifying_then_it_is_returned() {
        let mut state = SlimShellState::new();
        state.local_name = Some(Arc::new(parse_name("agntcy/agentbridge/avatar").expect("name")));

        assert_eq!(
            state.local_name_string().expect("local name string"),
            parse_name("agntcy/agentbridge/avatar")
                .expect("expected name")
                .to_string()
        );
    }

    #[test]
    fn given_cached_shared_secret_when_loading_then_it_is_reused() {
        let mut state = SlimShellState::new();
        state.shared_secret = Some("cached-secret".to_string());

        assert_eq!(state.shared_secret().expect("shared secret"), "cached-secret");
    }

    #[test]
    fn given_default_group_session_config_when_built_then_defaults_are_expected() {
        let config = default_group_session_config();

        assert_eq!(config.session_type, SessionType::Group);
        assert!(config.mls_settings.is_some());
        assert_eq!(config.max_retries, Some(5));
        assert_eq!(config.interval, Some(Duration::from_secs(5)));
        assert!(config.metadata.is_empty());
    }

    #[test]
    fn given_node_and_client_service_names_when_generated_then_prefixes_match() {
        assert!(node_service_name().starts_with("agentbridge-node-"));
        assert!(client_service_name().starts_with("agentbridge-client-"));
    }

    #[test]
    fn given_endpoint_and_tls_when_building_server_config_then_paths_are_embedded() {
        let tls = TlsMaterial {
            crt: PathBuf::from("/tmp/server.crt"),
            key: PathBuf::from("/tmp/server.key"),
            ca: PathBuf::from("/tmp/ca.crt"),
        };

        let config = build_server_config_for_endpoint("127.0.0.1:47357", &ServerTls::Files(tls));

        assert_eq!(config.endpoint, "127.0.0.1:47357");
        match config.tls.source {
            TlsSource::File { cert, key } => {
                assert_eq!(cert, "/tmp/server.crt");
                assert_eq!(key, "/tmp/server.key");
            }
            other => panic!("unexpected TLS source: {:?}", other),
        }
        match config.tls.client_ca {
            CaSource::File { path } => assert_eq!(path, "/tmp/ca.crt"),
            other => panic!("unexpected client CA source: {:?}", other),
        }
        assert_eq!(config.tls.include_system_ca_certs_pool, Some(false));
        assert_eq!(config.tls.tls_version.as_deref(), Some("tls1.3"));
        assert_eq!(config.tls.reload_client_ca_file, Some(false));
    }

    #[test]
    fn spire_server_config_takes_certificate_and_client_ca_from_spire() {
        let config = build_server_config_for_endpoint("localhost:47357", &ServerTls::Spire);

        match (config.tls.source, config.tls.client_ca) {
            (TlsSource::Spire { config: source }, CaSource::Spire { config: ca }) => {
                assert_eq!(source.socket_path, None);
                assert_eq!(ca.socket_path, None);
            }
            other => panic!("expected SPIRE sources, got {other:?}"),
        }
        assert_eq!(config.tls.include_system_ca_certs_pool, Some(false));
        assert_eq!(config.tls.tls_version.as_deref(), Some("tls1.3"));
    }

    #[cfg(not(windows))]
    #[test]
    fn spire_mode_resolves_to_spire_and_reads_no_files() {
        let _guard = lock_env();
        let _mode = ScopedEnvVar::set(SLIM_TLS_VAR, "spire");
        let _socket = ScopedEnvVar::set("SPIFFE_ENDPOINT_SOCKET", "unix:///tmp/spire-agent/public/api.sock");
        let _server_tls = unset_server_tls();
        let _tmp = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", "/nonexistent/agentbridge-spire-test");

        assert_eq!(resolve_server_tls(), Ok(ServerTls::Spire));
    }

    #[cfg(not(windows))]
    #[test]
    fn spire_mode_refuses_server_certificate_files() {
        let _guard = lock_env();
        let _mode = ScopedEnvVar::set(SLIM_TLS_VAR, "spire");
        let _socket = ScopedEnvVar::set("SPIFFE_ENDPOINT_SOCKET", "unix:///tmp/spire-agent/public/api.sock");
        for var in ["SLIM_SERVER_TLS_CERT", "SLIM_SERVER_TLS_KEY", "SLIM_SERVER_TLS_CA"] {
            let _server_tls = unset_server_tls();
            let _file = ScopedEnvVar::set(var, "/tmp/node.pem");
            let err = resolve_server_tls().expect_err("conflict");
            assert!(err.contains(&format!("unset {var}")), "{err}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn spire_mode_without_a_socket_is_refused() {
        let _guard = lock_env();
        let _mode = ScopedEnvVar::set(SLIM_TLS_VAR, "spire");
        let _socket = ScopedEnvVar::unset("SPIFFE_ENDPOINT_SOCKET");

        let err = resolve_server_tls().expect_err("no socket");
        assert!(err.contains("SPIFFE_ENDPOINT_SOCKET"), "{err}");
    }

    #[test]
    fn given_shared_secret_env_when_loading_then_override_is_used() {
        let _guard = lock_env();
        let _secret = ScopedEnvVar::set("SLIM_SHARED_SECRET", "shared-secret");

        assert_eq!(SlimShellState::new().shared_secret().expect("shared secret"), "shared-secret");
    }

    #[test]
    fn given_store_key_override_when_loading_shared_secret_then_store_value_is_used() {
        let _guard = lock_env();
        let key_name = format!("secops/test-shared-secret-{}", std::process::id());
        crate::commands::slim::test_store_put(&key_name, b"stored-shared-secret");

        let _secret = ScopedEnvVar::unset("SLIM_SHARED_SECRET");
        let _key_name = ScopedEnvVar::set("AGENTBRIDGE_SLIM_SHARED_SECRET_KEY", &key_name);

        assert_eq!(
            resolve_default_shared_secret().expect("shared secret from store"),
            "stored-shared-secret"
        );
    }

    #[test]
    fn given_non_utf8_store_secret_when_loading_shared_secret_then_error_is_returned() {
        let _guard = lock_env();
        let key_name = format!("secops/test-shared-secret-nonutf8-{}", std::process::id());
        crate::commands::slim::test_store_put(&key_name, &[0xff, 0xfe]);

        let _secret = ScopedEnvVar::unset("SLIM_SHARED_SECRET");
        let _key_name = ScopedEnvVar::set("AGENTBRIDGE_SLIM_SHARED_SECRET_KEY", &key_name);

        let err = resolve_default_shared_secret().expect_err("non-utf8 secret should fail");
        assert!(err.contains("not valid UTF-8"));
    }

    #[test]
    fn given_missing_keyring_when_loading_shared_secret_then_error_names_the_store() {
        let _guard = lock_env();
        let key_name = format!("secops/test-shared-secret-no-keyring-{}", std::process::id());
        crate::commands::slim::test_store_fail_get(&key_name, || polis_secrets::SecretError::StoreNotFound);

        let _secret = ScopedEnvVar::unset("SLIM_SHARED_SECRET");
        let _key_name = ScopedEnvVar::set("AGENTBRIDGE_SLIM_SHARED_SECRET_KEY", &key_name);

        let err = resolve_default_shared_secret().expect_err("missing keyring should fail");
        assert_eq!(
            err,
            format!("failed to read SLIM shared secret from {key_name}: secret store not found")
        );
    }

    #[test]
    #[cfg(not(windows))]
    fn given_generated_assets_when_inviting_without_active_session_then_error_is_returned() {
        let _guard = lock_env();
        let dir = TestDir::new("shell-invite-without-session");
        let endpoint = reserve_test_endpoint();

        generate_test_tls_dir(dir.path());

        let _tmp_dir = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", dir.path().as_os_str());
        let _endpoint = ScopedEnvVar::set("SLIM_ENDPOINT", &endpoint);
        let _secret = ScopedEnvVar::set("SLIM_SHARED_SECRET", TEST_SHARED_SECRET);
        let _agent_id = ScopedEnvVar::set("POLIS_AGENT_ID", "avatar");
        let _local_name = ScopedEnvVar::unset("AGENTBRIDGE_SLIM_LOCAL_NAME");
        let _cert = ScopedEnvVar::unset("SLIM_TLS_CERT");
        let _key = ScopedEnvVar::unset("SLIM_TLS_KEY");
        let _ca = ScopedEnvVar::unset("SLIM_TLS_CA");
        let _server_tls = unset_server_tls();

        let mut state = SlimShellState::new();
        let start_message = state.start_node().expect("start node");
        assert!(start_message.contains("started SLIM node on"));
        thread::sleep(Duration::from_millis(250));

        let err = state
            .invite_participant("agntcy/agentbridge/secops-a")
            .expect_err("invite without active session");

        assert!(err.contains("no active SLIM session"));
        state.shutdown();
    }

    #[test]
    #[cfg(not(windows))]
    fn the_a2a_commands_talk_through_a_local_node() {
        use crate::commands::slim::{a2a, SlimA2ACollaborateArgs, SlimA2AEchoPeerArgs, SlimA2ASendArgs};

        let _guard = lock_env();
        let dir = TestDir::new("a2a-commands");
        generate_test_tls_dir(dir.path());
        let endpoint = reserve_test_endpoint();
        let ready = dir.path().join("peer-ready");

        let _tmp_dir = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", dir.path().as_os_str());
        let _endpoint_env = ScopedEnvVar::set("SLIM_ENDPOINT", &endpoint);
        let _secret = ScopedEnvVar::set("SLIM_SHARED_SECRET", TEST_SHARED_SECRET);
        let _auth = ScopedEnvVar::unset("POLIS_AUTH");
        let _local_name = ScopedEnvVar::unset("AGENTBRIDGE_SLIM_LOCAL_NAME");
        let _cert = ScopedEnvVar::unset("SLIM_TLS_CERT");
        let _key = ScopedEnvVar::unset("SLIM_TLS_KEY");
        let _ca = ScopedEnvVar::unset("SLIM_TLS_CA");
        let _server_tls = unset_server_tls();

        let peer_args = SlimA2AEchoPeerArgs {
            endpoint: Some(endpoint.clone()),
            agent_id: "secops-a".to_string(),
            listen_timeout_seconds: 30,
            ready_file: Some(ready.clone()),
            start_local_node: true,
        };
        let peer = thread::spawn(move || a2a::run_a2a_echo_peer(peer_args));
        for _ in 0..200 {
            if ready.exists() || peer.is_finished() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert!(ready.exists(), "the echo peer never became ready");

        // Nobody else is in the group, so it broadcasts and hears nothing back.
        a2a::run_a2a_collaborate(SlimA2ACollaborateArgs {
            endpoint: Some(endpoint.clone()),
            agent_id: "avatar".to_string(),
            peer_agent_ids: "nobody".to_string(),
            message: "hi".to_string(),
            timeout_seconds: 2,
        })
        .expect("collaborate runs without a reply");

        a2a::run_a2a_send(SlimA2ASendArgs {
            endpoint: Some(endpoint),
            agent_id: "avatar".to_string(),
            peer_agent_id: "secops-a".to_string(),
            destination: None,
            message: "ping".to_string(),
            stream: false,
            timeout_seconds: 10,
            session_id: "agentbridge-a2a-session".to_string(),
        })
        .expect("send reaches the echo peer");
        peer.join().expect("peer thread").expect("the peer served the request");
    }

    #[test]
    #[cfg(not(windows))]
    fn the_echo_peer_ignores_server_tls_when_it_starts_no_node() {
        use crate::commands::slim::{a2a, SlimA2AEchoPeerArgs, SlimA2ASendArgs};

        let _guard = lock_env();
        let dir = TestDir::new("a2a-peer-no-node");
        let tls_dir = generate_test_tls_dir(dir.path());
        let endpoint = reserve_test_endpoint();
        let ready = dir.path().join("peer-ready");

        let _tmp_dir = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", dir.path().as_os_str());
        let _endpoint_env = ScopedEnvVar::set("SLIM_ENDPOINT", &endpoint);
        let _secret = ScopedEnvVar::set("SLIM_SHARED_SECRET", TEST_SHARED_SECRET);
        let _auth = ScopedEnvVar::unset("POLIS_AUTH");
        let _local_name = ScopedEnvVar::unset("AGENTBRIDGE_SLIM_LOCAL_NAME");
        let _cert = ScopedEnvVar::unset("SLIM_TLS_CERT");
        let _key = ScopedEnvVar::unset("SLIM_TLS_KEY");
        let _ca = ScopedEnvVar::unset("SLIM_TLS_CA");
        let _server_tls = unset_server_tls();

        let mut state = SlimShellState::new();
        state.start_node().expect("start node");

        // The node is up; from here on the server TLS settings are unusable.
        let _half_pair = ScopedEnvVar::set("SLIM_SERVER_TLS_CERT", tls_dir.join("server.crt"));
        assert!(resolve_server_tls_material().is_err());

        let peer_args = SlimA2AEchoPeerArgs {
            endpoint: Some(endpoint.clone()),
            agent_id: "secops-a".to_string(),
            listen_timeout_seconds: 30,
            ready_file: Some(ready.clone()),
            start_local_node: false,
        };
        let peer = thread::spawn(move || a2a::run_a2a_echo_peer(peer_args));
        for _ in 0..200 {
            if ready.exists() || peer.is_finished() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert!(ready.exists(), "the echo peer never became ready");

        a2a::run_a2a_send(SlimA2ASendArgs {
            endpoint: Some(endpoint),
            agent_id: "avatar".to_string(),
            peer_agent_id: "secops-a".to_string(),
            destination: None,
            message: "ping".to_string(),
            stream: false,
            timeout_seconds: 10,
            session_id: "agentbridge-a2a-session".to_string(),
        })
        .expect("send reaches the echo peer");
        peer.join().expect("peer thread").expect("the peer served the request");
        state.shutdown();
    }

    #[test]
    #[cfg(not(windows))]
    fn given_generated_assets_when_joining_group_session_then_state_is_updated() {
        let _guard = lock_env();
        let dir = TestDir::new("shell-join-group-flow");
        let tls_dir = generate_test_tls_dir(dir.path());
        let endpoint = reserve_test_endpoint();
        let moderator_tls = test_client_tls_material(&tls_dir, "avatar");
        let participant_name =
            Arc::new(parse_name("agntcy/agentbridge/secops-a").expect("participant name"));
        let channel_name =
            Arc::new(parse_name("agntcy/agentbridge/secops-room").expect("channel name"));

        let _tmp_dir = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", dir.path().as_os_str());
        let _endpoint = ScopedEnvVar::set("SLIM_ENDPOINT", &endpoint);
        let _secret = ScopedEnvVar::set("SLIM_SHARED_SECRET", TEST_SHARED_SECRET);
        let _agent_id = ScopedEnvVar::set("POLIS_AGENT_ID", "secops-a");
        let _local_name = ScopedEnvVar::unset("AGENTBRIDGE_SLIM_LOCAL_NAME");
        let _cert = ScopedEnvVar::unset("SLIM_TLS_CERT");
        let _key = ScopedEnvVar::unset("SLIM_TLS_KEY");
        let _ca = ScopedEnvVar::unset("SLIM_TLS_CA");
        let _server_tls = unset_server_tls();

        let mut state = SlimShellState::new();
        let start_message = state.start_node().expect("start node");
        assert!(start_message.contains("started SLIM node on"));
        thread::sleep(Duration::from_millis(250));

        let (start_tx, start_rx) = mpsc::channel();
        let endpoint_for_moderator = endpoint.clone();
        let participant_name_for_thread = participant_name.clone();
        let channel_name_for_thread = channel_name.clone();
        let moderator_handle = thread::spawn(move || -> Result<(u32, String), String> {
            let moderator_service =
                Service::new(format!("agentbridge-test-moderator-{}", std::process::id()));
            let moderator_name = Arc::new(parse_name("agntcy/agentbridge/avatar").expect("moderator name"));
            let connection_id = moderator_service
                .connect(moderator_tls.client_config(&endpoint_for_moderator))
                .map_err(format_slim_error)?;
            let moderator_app = moderator_service
                .create_app_with_secret(moderator_name.clone(), TEST_SHARED_SECRET.to_string())
                .map_err(format_slim_error)?;

            moderator_app
                .subscribe(moderator_name, Some(connection_id))
                .map_err(format_slim_error)?;
            start_rx.recv().map_err(|err| err.to_string())?;
            thread::sleep(Duration::from_millis(300));

            let session = moderator_app
                .create_session_and_wait(default_group_session_config(), channel_name_for_thread)
                .map_err(format_slim_error)?;
            let session_id = session.session_id().map_err(format_slim_error)?;
            moderator_app
                .set_route(participant_name_for_thread.clone(), connection_id)
                .map_err(format_slim_error)?;
            session
                .invite_and_wait(participant_name_for_thread)
                .map_err(format_slim_error)?;

            // Regression check for the participant->channel route fix in
            // join_group_session: without it, a participant's broadcast never
            // reaches the moderator (it has nowhere to route to but back to the
            // moderator's own session).
            let received = session
                .get_message(Some(Duration::from_secs(15)))
                .map_err(format_slim_error)?;
            let payload = String::from_utf8_lossy(&received.payload).to_string();

            let _ = moderator_app.delete_session_and_wait(session);
            moderator_service
                .disconnect(connection_id)
                .map_err(format_slim_error)?;
            moderator_service.shutdown().map_err(format_slim_error)?;
            Ok((session_id, payload))
        });

        start_tx.send(()).expect("start moderator flow");

        let join_message = state
            .join_group_session("agntcy/agentbridge/secops-room", Some(Duration::from_secs(20)))
            .expect("join group session");
        assert!(join_message.contains("joined group session"));

        // Regression check for the participant->channel route fix in
        // join_group_session: without it, a participant's own publish routes
        // back to the moderator's own session instead of fanning out, so this
        // would never reach the moderator below.
        state
            .active_session
            .as_ref()
            .expect("active session after join")
            .publish(
                b"hello from participant".to_vec(),
                None,
                Some(HashMap::new()),
            )
            .expect("participant broadcast to the group");

        let status = state.status().expect("status after join");
        let joined_session_id = status.active_session_id.expect("joined session id");
        let (moderator_session_id, moderator_received) = moderator_handle
            .join()
            .expect("moderator thread panicked")
            .expect("moderator session id and received payload");

        assert_eq!(joined_session_id, moderator_session_id);
        assert_eq!(moderator_received, "hello from participant");
        state.shutdown();
    }

    #[test]
    #[cfg(not(windows))]
    fn given_generated_assets_when_group_session_is_created_then_state_methods_succeed() {
        let _guard = lock_env();
        let dir = TestDir::new("shell-generated-group-flow");
        let tls_dir = generate_test_tls_dir(dir.path());
        let participant_tls = test_client_tls_material(&tls_dir, "secops-a");
        let endpoint = reserve_test_endpoint();
        let participant_name =
            Arc::new(parse_name("agntcy/agentbridge/secops-a").expect("participant name"));
        let channel_name =
            Arc::new(parse_name("agntcy/agentbridge/secops-room").expect("channel name"));

        let _tmp_dir = ScopedEnvVar::set("AGENTBRIDGE_TMP_DIR", dir.path().as_os_str());
        let _endpoint = ScopedEnvVar::set("SLIM_ENDPOINT", &endpoint);
        let _secret = ScopedEnvVar::set("SLIM_SHARED_SECRET", TEST_SHARED_SECRET);
        let _agent_id = ScopedEnvVar::set("POLIS_AGENT_ID", "avatar");
        let _local_name = ScopedEnvVar::unset("AGENTBRIDGE_SLIM_LOCAL_NAME");
        let _cert = ScopedEnvVar::unset("SLIM_TLS_CERT");
        let _key = ScopedEnvVar::unset("SLIM_TLS_KEY");
        let _ca = ScopedEnvVar::unset("SLIM_TLS_CA");
        let _server_tls = unset_server_tls();

        let (ready_tx, ready_rx) = mpsc::channel();
        let endpoint_for_participant = endpoint.clone();
        let participant_name_for_thread = participant_name.clone();
        let channel_name_for_thread = channel_name.clone();
        let participant_handle = thread::spawn(move || -> Result<u32, String> {
            let participant_service =
                Service::new(format!("agentbridge-test-participant-{}", std::process::id()));
            let connection_id = participant_service
                .connect(participant_tls.client_config(&endpoint_for_participant))
                .map_err(format_slim_error)?;
            let participant_app = participant_service
                .create_app_with_secret(
                    participant_name_for_thread.clone(),
                    TEST_SHARED_SECRET.to_string(),
                )
                .map_err(format_slim_error)?;

            participant_app
                .subscribe(participant_name_for_thread, Some(connection_id))
                .map_err(format_slim_error)?;
            participant_app
                .subscribe(channel_name_for_thread.clone(), Some(connection_id))
                .map_err(format_slim_error)?;
            thread::sleep(Duration::from_millis(200));
            ready_tx.send(()).map_err(|err| err.to_string())?;

            let session = participant_app
                .listen_for_session(Some(Duration::from_secs(20)))
                .map_err(format_slim_error)?;
            let actual_channel = session.destination().map_err(format_slim_error)?;
            if actual_channel.to_string() != channel_name_for_thread.to_string() {
                return Err(format!(
                    "participant received session for {} instead of {}",
                    actual_channel, channel_name_for_thread
                ));
            }

            let session_id = session.session_id().map_err(format_slim_error)?;
            let _ = participant_app.delete_session_and_wait(session);
            participant_service
                .disconnect(connection_id)
                .map_err(format_slim_error)?;
            participant_service.shutdown().map_err(format_slim_error)?;
            Ok(session_id)
        });

        let mut state = SlimShellState::new();
        let start_message = state.start_node().expect("start node");
        assert!(start_message.contains("started SLIM node on"));
        thread::sleep(Duration::from_millis(250));

        ready_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("participant ready");

        let create_message = state
            .create_group_session("agntcy/agentbridge/secops-room")
            .expect("create group session");
        assert!(create_message.contains("created group session"));

        let created_status = state.status().expect("status after create");
        assert!(created_status.node_started);
        assert_eq!(
            created_status.active_channel.as_deref(),
            Some(
                parse_name("agntcy/agentbridge/secops-room")
                    .expect("expected channel name")
                    .to_string()
                    .as_str(),
            )
        );
        let session_id = created_status.active_session_id.expect("active session id");

        let invite_message = state
            .invite_participant("agntcy/agentbridge/secops-a")
            .expect("invite participant");
        assert!(invite_message.contains("invited"));
        assert!(invite_message.contains("agntcy/agentbridge/secops-a"));

        let joined_session_id = participant_handle
            .join()
            .expect("participant thread panicked")
            .expect("participant joined session");
        assert_eq!(session_id, joined_session_id);

        state.shutdown();

        let shutdown_status = state.status().expect("status after shutdown");
        assert!(!shutdown_status.node_started);
        assert!(shutdown_status.active_channel.is_none());
        assert!(shutdown_status.active_session_id.is_none());
        assert!(shutdown_status.connection_id.is_none());
    }

    #[cfg(not(windows))]
    fn test_client_tls_material(base_dir: &Path, agent_id: &str) -> ClientAccess {
        ClientAccess::mtls(
            base_dir.join(format!("client-{agent_id}.crt")),
            base_dir.join(format!("client-{agent_id}.key")),
            base_dir.join("ca.crt"),
        )
    }

    #[cfg(not(windows))]
    fn reserve_test_endpoint() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let endpoint = listener.local_addr().expect("local addr").to_string();
        drop(listener);
        endpoint
    }
}