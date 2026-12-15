// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! The one check a message passes before it leaves agentbridge: the reply to
//! a task, the automatic `NEXT` handoff, and `delegate`, `handoff` and
//! `coordinate`.

use std::sync::Arc;
use std::time::Duration;

use a2a::Message;
use polis_secrets::{AgentVerifier, SecretResult, SessionContext};
use agentbridge_mas::experiments::{LiveA2ATaskAdapter, LiveA2ATaskAdapterConfig};

/// Allows every message: the policy until #367 and #368 add rules.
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

/// Seconds a send waits for the peer's answer, for the commands that have no
/// `--timeout` of their own and for a listener's sends.
pub(crate) const SEND_TIMEOUT_ENV: &str = "AGENTBRIDGE_SEND_TIMEOUT_SECS";

/// The wait `raw` asks for. Blank is unset; zero or anything that isn't a
/// number of seconds is ignored with a warning, and the default applies.
fn send_timeout(raw: Option<&str>) -> Option<Duration> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    match raw.parse::<u64>() {
        Ok(secs) if secs > 0 => Some(Duration::from_secs(secs)),
        _ => {
            tracing::warn!(value = raw, "{SEND_TIMEOUT_ENV} is not a positive number of seconds; ignored");
            None
        }
    }
}

/// A live adapter whose every send passes [`policy`].
pub(crate) fn live_adapter(config: LiveA2ATaskAdapterConfig) -> LiveA2ATaskAdapter {
    let adapter = agentbridge::live_adapter(config).with_verifier(policy());
    match send_timeout(std::env::var(SEND_TIMEOUT_ENV).ok().as_deref()) {
        Some(timeout) => adapter.with_timeout(timeout),
        None => adapter,
    }
}

/// Caller commands opt in to the harness trace; listener sends do not.
pub(crate) fn caller_adapter(config: LiveA2ATaskAdapterConfig) -> LiveA2ATaskAdapter {
    let adapter = live_adapter(config);
    match agentbridge_a2a::trace_parent_from_env() {
        Some(parent) => adapter.with_caller_trace_parent(parent),
        None => adapter,
    }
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
    use agentbridge_mas::experiments::{DEFAULT_SEND_TIMEOUT, MAX_SEND_TIMEOUT};

    /// Sets `SEND_TIMEOUT_ENV` (`None`: removed) under the shared env lock and
    /// restores it on drop.
    struct SendTimeoutEnv {
        prev: Option<std::ffi::OsString>,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl SendTimeoutEnv {
        fn set(value: Option<&str>) -> Self {
            let lock = crate::commands::test_env_lock();
            let prev = std::env::var_os(SEND_TIMEOUT_ENV);
            match value {
                Some(value) => std::env::set_var(SEND_TIMEOUT_ENV, value),
                None => std::env::remove_var(SEND_TIMEOUT_ENV),
            }
            Self { prev, _lock: lock }
        }
    }

    impl Drop for SendTimeoutEnv {
        fn drop(&mut self) {
            match self.prev.take() {
                Some(prev) => std::env::set_var(SEND_TIMEOUT_ENV, prev),
                None => std::env::remove_var(SEND_TIMEOUT_ENV),
            }
        }
    }

    fn config() -> LiveA2ATaskAdapterConfig {
        LiveA2ATaskAdapterConfig {
            endpoint: "node:47357".to_string(),
            agent_id: "avatar".to_string(),
            local_name: None,
            peer_agent_id: "peer".to_string(),
            destination: None,
            a2a_url: None,
            a2a_binding: None,
            peer_did: None,
            pin_peer_did: false,
        }
    }

    #[test]
    fn a_wait_is_a_positive_number_of_seconds() {
        assert_eq!(send_timeout(None), None);
        assert_eq!(send_timeout(Some("")), None);
        assert_eq!(send_timeout(Some("  ")), None);
        assert_eq!(send_timeout(Some("90")), Some(Duration::from_secs(90)));
        assert_eq!(send_timeout(Some(" 7200 ")), Some(Duration::from_secs(7200)));
        for bad in ["0", "-5", "1.5", "soon", "30s"] {
            assert_eq!(send_timeout(Some(bad)), None, "{bad}");
        }
    }

    #[test]
    fn every_live_adapter_takes_its_wait_from_the_environment() {
        {
            let _env = SendTimeoutEnv::set(None);
            assert_eq!(live_adapter(config()).timeout(), DEFAULT_SEND_TIMEOUT);
        }
        {
            let _env = SendTimeoutEnv::set(Some("7200"));
            assert_eq!(live_adapter(config()).timeout(), Duration::from_secs(7200));
            assert_eq!(caller_adapter(config()).timeout(), Duration::from_secs(7200));
            // a command's own timeout still wins
            let adapter = live_adapter(config()).with_timeout(Duration::from_secs(90));
            assert_eq!(adapter.timeout(), Duration::from_secs(90));
        }
        {
            let _env = SendTimeoutEnv::set(Some("0"));
            assert_eq!(live_adapter(config()).timeout(), DEFAULT_SEND_TIMEOUT);
        }
        {
            let _env = SendTimeoutEnv::set(Some("99999999999"));
            assert_eq!(live_adapter(config()).timeout(), MAX_SEND_TIMEOUT);
        }
    }
}
