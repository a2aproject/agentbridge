//! The one check a message passes before it leaves agentbridge: the reply to
//! a task, the automatic `NEXT` handoff, and `delegate`, `handoff` and
//! `coordinate`.

use std::sync::Arc;

use a2a::Message;
use agentbridge_policy::{AgentVerifier, SecretResult, SessionContext};
use agentbridge_slim::{LiveA2ATaskAdapter, LiveA2ATaskAdapterConfig, Presenter};

const NO_HOLDER: &str = "the peer asked for a credential and no credential holder is configured (set AGENTBRIDGE_PRESENTER_SOCKET)";

/// Allows every message until egress rules exist.
struct NoRules;

impl AgentVerifier for NoRules {
    fn verify(&self, _session: &SessionContext) -> SecretResult<()> {
        Ok(())
    }
}

/// The policy every outbound message passes.
pub(crate) fn policy() -> Arc<dyn AgentVerifier> {
    Arc::new(NoRules)
}

/// A live adapter whose every send passes [`policy`] and whose credential
/// challenges go to [`holder`].
pub(crate) fn adapter(config: LiveA2ATaskAdapterConfig) -> LiveA2ATaskAdapter {
    let peer_did = config.peer_did.clone();
    LiveA2ATaskAdapter::new(config)
        .with_verifier(policy())
        .with_presenter(holder(peer_did))
}

/// Answers a credential challenge from a send to `peer_did` through the holder
/// at `AGENTBRIDGE_PRESENTER_SOCKET`. Attached even when no holder is
/// configured, so the sender refuses with a reason instead of burning its
/// retries on an unanswerable challenge.
#[cfg_attr(not(unix), allow(unused_variables))]
pub(crate) fn holder(peer_did: Option<String>) -> Presenter {
    #[cfg(unix)]
    if let Some(socket) = std::env::var_os("AGENTBRIDGE_PRESENTER_SOCKET") {
        let socket = std::path::PathBuf::from(socket);
        return Arc::new(move |challenge: &str| {
            let peer_did = peer_did
                .as_deref()
                .ok_or("the peer's DID is unknown, so the challenge audience cannot be checked")?;
            agentbridge_credential::bridge::request(
                &socket,
                peer_did,
                challenge,
                std::time::Duration::from_secs(10),
            )
        });
    }
    Arc::new(|_: &str| Err(NO_HOLDER.to_string()))
}

/// Check a message sent without an A2A channel, which is a listener's reply.
/// `Err` is the reason it may not leave, carrying the evaluation id the
/// refusal is logged under.
pub(crate) fn check(
    policy: &dyn AgentVerifier,
    session: &SessionContext,
    message: &Message,
) -> Result<(), String> {
    let request = agentbridge_a2a::request_context(message, policy.wants_content());
    let evaluation_id = request.evaluation_id();
    match policy.verify_request(session, &request) {
        Ok(()) => {
            tracing::info!(evaluation_id, "egress policy allowed a message");
            Ok(())
        }
        Err(err) => {
            tracing::warn!(evaluation_id, %err, "egress policy refused a message");
            Err(format!(
                "withheld by egress policy ({evaluation_id}): {err}"
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`holder`] with `AGENTBRIDGE_PRESENTER_SOCKET` set to `socket` while it
    /// reads the variable.
    fn holder_with(socket: Option<&std::path::Path>, peer_did: Option<&str>) -> Presenter {
        let _guard = crate::commands::test_env_lock();
        match socket {
            Some(socket) => std::env::set_var("AGENTBRIDGE_PRESENTER_SOCKET", socket),
            None => std::env::remove_var("AGENTBRIDGE_PRESENTER_SOCKET"),
        }
        let presenter = holder(peer_did.map(str::to_string));
        std::env::remove_var("AGENTBRIDGE_PRESENTER_SOCKET");
        presenter
    }

    #[test]
    fn without_a_socket_the_challenge_is_refused_with_the_variable_named() {
        let presenter = holder_with(None, Some("did:key:zPeer"));
        assert_eq!(presenter("{}").unwrap_err(), NO_HOLDER);
    }

    #[cfg(unix)]
    #[test]
    fn with_a_socket_the_holder_answers_the_challenge() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("holder.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            agentbridge_credential::bridge::serve_one(
                listener.accept().unwrap().0,
                |peer_did, challenge| Ok(format!("token-for-{peer_did}-{challenge}")),
            )
            .unwrap()
        });

        let presenter = holder_with(Some(&path), Some("did:key:zPeer"));
        assert_eq!(presenter("{}").unwrap(), "token-for-did:key:zPeer-{}");
        server.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn with_a_socket_an_unknown_peer_is_refused() {
        let presenter = holder_with(Some(std::path::Path::new("/nonexistent.sock")), None);
        let err = presenter("{}").unwrap_err();
        assert!(err.contains("audience cannot be checked"), "{err}");
    }
}
