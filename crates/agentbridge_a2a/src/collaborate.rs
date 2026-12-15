// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! One member's end of an A2A Collaborate group on SLIM.
//!
//! A group is many-to-many, so every member plays two roles: a listener that
//! receives what the others broadcast, with the verified sender of each
//! message, and a group channel that broadcasts its own messages to every
//! peer ([`A2AGroupChannel`]). [`CollaborateGroup::join`] sets up both on one
//! SLIM connection, and a caller does the sending and receiving.
//!
//! The caller owns the tokio runtime and runs the listener on it.

use std::ops::Deref;
use std::sync::Arc;

use a2a::Message;
use a2a_pb::{pbconv, proto};
use futures::StreamExt;
use polis_secrets::{AgentVerifier, SessionContext};
use agentbridge_transport_slim::auth::SlimAuth;
use prost::Message as _;
use slim_bindings::{ClientConfig, Name, Service};
use slim_rpc::{Context, DecodedStream, RpcError, Server};
use tokio::runtime::Handle;

use crate::{A2AGroupChannel, A2AGroupChannelBuilder};

/// Where the SLIMRPC binding serves `Collaborate`, as
/// [`register_collaborate`](crate::register_collaborate) registers it.
const COLLABORATIVE_CHANNEL_SERVICE: &str =
    "experimental.slimrpc.collaborative_channel.v1.CollaborativeChannelService";
const METHOD_COLLABORATE: &str = "Collaborate";

/// The most characters of a dropped message's reason that reach the log.
const MAX_LOGGED_REASON_CHARS: usize = 256;

/// What a member needs to join a group.
pub struct CollaborateGroupConfig {
    /// How this process reaches the SLIM node, with its transport security.
    pub client: ClientConfig,
    /// How this member proves who it is.
    pub auth: SlimAuth,
    /// The name of the SLIM service this member starts.
    pub service_name: String,
    /// The agent id the group channel's session is for.
    pub agent_id: String,
    /// The id of that session.
    pub session_id: String,
    /// This member's SLIM name, `organization/namespace/application`.
    pub local_name: String,
    /// The SLIM names of the other members, in the same form.
    pub peers: Vec<String>,
    /// The check every broadcast passes before it leaves.
    pub verifier: Arc<dyn AgentVerifier>,
}

/// A member of a Collaborate group: the SLIM connection, the listener and the
/// channel to the peers.
pub struct CollaborateGroup {
    service: Service,
    app: Arc<slim_bindings::App>,
    connection_id: u64,
    local_name: Arc<Name>,
    server: Arc<Server>,
    channel: A2AGroupChannel,
}

impl CollaborateGroup {
    /// Connect to SLIM, subscribe this member, register `on_message` as the
    /// listener and build the channel to the peers. The listener runs once the
    /// caller serves [`Self::server`].
    ///
    /// `on_message` gets each message with the verified subject of the member
    /// that sent it (its DID under DID auth), which the session proves with
    /// MLS. A message whose sender the session cannot prove comes with `None`:
    /// every message of a call but its first, as those are routed by the
    /// call's id alone, which any member of the session can send.
    ///
    /// The listener and the channel capture the current tokio runtime when
    /// they are built, so they are built on `runtime`.
    pub fn join(
        runtime: &Handle,
        config: CollaborateGroupConfig,
        on_message: impl Fn(Message, Option<&str>) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let CollaborateGroupConfig {
            client,
            auth,
            service_name,
            agent_id,
            session_id,
            local_name,
            peers,
            verifier,
        } = config;
        let local_name = Arc::new(parse_name(&local_name)?);
        let peer_names: Vec<Arc<Name>> = peers
            .iter()
            .map(|peer| parse_name(peer).map(Arc::new))
            .collect::<Result<_, _>>()?;
        if peer_names.is_empty() {
            return Err("a Collaborate group needs at least one peer".to_string());
        }

        // stops the service when a step below fails
        let service = Started::new(Service::new(service_name));
        let connection_id = service.connect(client).map_err(|e| e.to_string())?;
        let app = agentbridge_transport_slim::auth::create_app(&service, local_name.clone(), &auth)
            .map_err(|e| e.to_string())?;
        app.subscribe(local_name.clone(), Some(connection_id))
            .map_err(|e| e.to_string())?;

        let mut session = SessionContext::new(&agent_id, &session_id);
        session.verified = true;
        let _enter = runtime.enter();
        let server = Arc::new(Server::new_with_shared_rx_and_connection(
            app.inner(),
            app.name().as_slim_name(),
            None,
            app.notification_receiver(),
            Some(runtime.clone()),
        ));
        register_listener(server.as_ref(), on_message);
        let channel = A2AGroupChannelBuilder::new(app.clone(), peer_names, verifier, session)
            .connection_id(connection_id)
            .build()
            .map_err(|e| format!("failed to build the group channel: {e}"))?;
        Ok(Self {
            service: service.keep(),
            app,
            connection_id,
            local_name,
            server,
            channel,
        })
    }

    /// The channel that broadcasts to the peers.
    pub fn channel(&self) -> &A2AGroupChannel {
        &self.channel
    }

    /// The listener. Serve it on the runtime (`server.serve().await`) and stop
    /// it with `server.shutdown().await`.
    pub fn server(&self) -> Arc<Server> {
        self.server.clone()
    }

    /// Leave the group: drop the subscription and the connection, and stop
    /// the SLIM service.
    pub fn leave(self) {
        let _ = self
            .app
            .unsubscribe(self.local_name, Some(self.connection_id));
        let _ = self.service.disconnect(self.connection_id);
        let _ = self.service.shutdown();
    }
}

/// A SLIM service that is shut down when dropped, unless it is [kept](Self::keep).
struct Started(Option<Service>);

impl Started {
    fn new(service: Service) -> Self {
        Self(Some(service))
    }

    fn keep(mut self) -> Service {
        self.0.take().expect("the service is taken once")
    }
}

impl Deref for Started {
    type Target = Service;

    fn deref(&self) -> &Service {
        self.0.as_ref().expect("the service is taken once")
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        if let Some(service) = self.0.take() {
            let _ = service.shutdown();
        }
    }
}

/// Register `on_message` as the listen-only `Collaborate` participant, as
/// [`register_collaborate`](crate::register_collaborate) does, with the
/// sender of each message.
fn register_listener<F>(server: &Server, on_message: F)
where
    F: Fn(Message, Option<&str>) + Send + Sync + 'static,
{
    let on_message = Arc::new(on_message);
    server.register_stream_stream::<_, Vec<u8>, Vec<u8>, _, _>(
        COLLABORATIVE_CHANNEL_SERVICE,
        METHOD_COLLABORATE,
        move |mut stream: DecodedStream<Vec<u8>>, context: Context| {
            let on_message = on_message.clone();
            // the context is that of the first message of the call
            let mut sender = context.peer_subject();
            async move {
                // drained apart from the (empty) replies, so that this member
                // is seen not to answer at once
                tokio::spawn(async move {
                    while let Some(item) = stream.next().await {
                        match collaborate_message(item) {
                            Ok(message) => on_message(message, sender.as_deref()),
                            Err(reason) => {
                                // text the peer chose: `?` escapes it, the cap bounds it
                                let reason = capped(&reason);
                                tracing::warn!(?reason, "dropping a Collaborate message");
                            }
                        }
                        sender = None;
                    }
                });
                Ok(futures::stream::empty::<Result<Vec<u8>, RpcError>>())
            }
        },
    );
}

/// One broadcast item as a `Message`, or why it cannot be delivered.
fn collaborate_message(item: Result<Vec<u8>, RpcError>) -> Result<Message, String> {
    let bytes = item.map_err(|e| e.to_string())?;
    let message = proto::Message::decode(bytes.as_slice())
        .map_err(|e| format!("invalid Message payload: {e}"))?;
    pbconv::from_proto_message(&message).map_err(|violation| {
        format!(
            "{} (message {})",
            pbconv::invalid_request(violation).message,
            message.message_id
        )
    })
}

fn capped(text: &str) -> &str {
    text.char_indices()
        .nth(MAX_LOGGED_REASON_CHARS)
        .map_or(text, |(end, _)| &text[..end])
}

fn parse_name(raw: &str) -> Result<Name, String> {
    Name::from_string(raw.to_string()).map_err(|e| {
        format!("invalid SLIM name {raw}: {e} (expected organization/namespace/application)")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use polis_secrets::SecretResult;

    struct AllowAll;

    impl AgentVerifier for AllowAll {
        fn verify(&self, _session: &SessionContext) -> SecretResult<()> {
            Ok(())
        }
    }

    fn config(local_name: &str, peers: &[&str]) -> CollaborateGroupConfig {
        CollaborateGroupConfig {
            client: ClientConfig::default(),
            auth: SlimAuth::SharedSecret("a secret that is long enough to be a secret".into()),
            service_name: "agentbridge-collaborate-test".to_string(),
            agent_id: "member".to_string(),
            session_id: "test".to_string(),
            local_name: local_name.to_string(),
            peers: peers.iter().map(ToString::to_string).collect(),
            verifier: Arc::new(AllowAll),
        }
    }

    /// What joining says when the names are not usable, before any SLIM
    /// service is started.
    fn join_error(config: CollaborateGroupConfig) -> String {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        match CollaborateGroup::join(runtime.handle(), config, |_, _| {}) {
            Ok(_) => panic!("joined with unusable names"),
            Err(error) => error,
        }
    }

    #[test]
    fn a_member_whose_own_name_is_not_a_slim_name_does_not_join() {
        let error = join_error(config("member", &["org/ns/peer"]));
        assert!(error.contains("invalid SLIM name member"), "{error}");
        assert!(
            error.contains("organization/namespace/application"),
            "{error}"
        );
    }

    #[test]
    fn a_peer_whose_name_is_not_a_slim_name_does_not_join() {
        let error = join_error(config("org/ns/member", &["org/ns/peer", "peer"]));
        assert!(error.contains("invalid SLIM name peer"), "{error}");
    }

    #[test]
    fn a_group_needs_a_peer() {
        let error = join_error(config("org/ns/member", &[]));
        assert_eq!(error, "a Collaborate group needs at least one peer");
    }

    #[test]
    fn a_broadcast_item_is_read_as_the_message_it_carries() {
        let sent = a2a::Message::new(a2a::Role::Agent, vec![a2a::Part::text("hello")]);
        let bytes = pbconv::to_proto_message(&sent).encode_to_vec();
        let got = collaborate_message(Ok(bytes)).unwrap();
        assert_eq!(got.parts[0].as_text(), Some("hello"));

        let error = collaborate_message(Ok(vec![0xff, 0xff])).unwrap_err();
        assert!(error.starts_with("invalid Message payload"), "{error}");
        let error = collaborate_message(Err(RpcError::invalid_argument("gone"))).unwrap_err();
        assert!(error.contains("gone"), "{error}");
    }

    #[test]
    fn a_reason_that_reaches_the_log_is_capped() {
        let long = "é".repeat(MAX_LOGGED_REASON_CHARS + 10);
        assert_eq!(capped(&long).chars().count(), MAX_LOGGED_REASON_CHARS);
        assert_eq!(capped("short"), "short");
    }

    #[test]
    fn a_started_service_is_handed_over_once_and_shut_down_otherwise() {
        let kept = Started::new(Service::new("agentbridge-collaborate-kept".to_string()));
        let service = kept.keep();
        let _ = service.shutdown();
        // dropped without being kept: shuts the service down, and does not panic
        drop(Started::new(Service::new(
            "agentbridge-collaborate-dropped".to_string(),
        )));
    }
}
