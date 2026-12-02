// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

//! The agent identity this process runs as, taken from the environment.
//!
//! Reads key material only; nothing here knows how the identity is later
//! presented to a transport.

use base64::Engine as _;

use crate::{AgentIdentity, IdentityError};

/// The agent identity named by the environment.
///
/// `SLIM_HUMAN_SEED` (the key is derived) or `SHADI_AGENT_KEY` (base64 of the
/// 32-byte signing key, as `polisctl derive-agent-identity` stores it); setting
/// both is an error. `agent_id` only names the derived key: it is ignored when
/// `SHADI_AGENT_KEY` is set.
pub fn agent_identity_from_env(agent_id: &str) -> Result<AgentIdentity, IdentityError> {
    let mode = std::env::var("SHADI_SLIM_AUTH").unwrap_or_default();
    if !mode.eq_ignore_ascii_case("did") {
        return Err(IdentityError::Config(
            "an agent identity requires SHADI_SLIM_AUTH=did and SLIM_HUMAN_SEED or SHADI_AGENT_KEY"
                .to_string(),
        ));
    }
    // A blank value counts as unset, as for SHADI_AGENT_KEY, so a compose file
    // passing `SLIM_HUMAN_SEED=${SLIM_HUMAN_SEED}` with the host variable unset
    // is not "set both".
    let seed = std::env::var("SLIM_HUMAN_SEED")
        .ok()
        .filter(|s| !s.trim().is_empty());
    if let Some(key) = std::env::var("SHADI_AGENT_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
    {
        if seed.is_some() {
            return Err(IdentityError::Config(
                "set only one of SLIM_HUMAN_SEED and SHADI_AGENT_KEY".to_string(),
            ));
        }
        let key = zeroize::Zeroizing::new(key);
        let bytes = zeroize::Zeroizing::new(
            base64::engine::general_purpose::STANDARD
                .decode(key.trim())
                .map_err(|_| IdentityError::Config("SHADI_AGENT_KEY is not base64".to_string()))?,
        );
        return AgentIdentity::from_signing_key_slice(&bytes)
            .map_err(|_| IdentityError::Config("SHADI_AGENT_KEY is not a 32-byte key".to_string()));
    }
    let human_seed = seed.ok_or_else(|| {
        IdentityError::Config(
            "SHADI_SLIM_AUTH=did requires SLIM_HUMAN_SEED or SHADI_AGENT_KEY".to_string(),
        )
    })?;
    Ok(AgentIdentity::derive(human_seed.as_bytes(), agent_id)?)
}

/// These read process-wide environment variables, so their tests serialise on
/// one lock rather than racing each other.
#[cfg(test)]
pub(crate) fn lock_identity_env() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}
