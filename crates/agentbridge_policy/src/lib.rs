// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

pub mod auth;
pub mod request;
pub mod session;

use std::fmt;

pub use auth::{AgentVerifier, DidProofVerifier, NoopVerifier};
pub use request::RequestContext;
pub use session::SessionContext;

#[derive(Debug)]
pub enum SecretError {
    NotSupported,
    NotAuthorized,
    InvalidInput,
    StorageFailure,
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            SecretError::NotSupported => "operation not supported",
            SecretError::NotAuthorized => "not authorized",
            SecretError::InvalidInput => "invalid input",
            SecretError::StorageFailure => "storage failure",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for SecretError {}

pub type SecretResult<T> = Result<T, SecretError>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::AgentVerifier;

    struct AllowVerifier;

    impl AgentVerifier for AllowVerifier {
        fn verify(&self, _session: &SessionContext) -> SecretResult<()> {
            Ok(())
        }
    }

    struct DenyVerifier;

    impl AgentVerifier for DenyVerifier {
        fn verify(&self, _session: &SessionContext) -> SecretResult<()> {
            Err(SecretError::NotAuthorized)
        }
    }

    #[test]
    fn secret_error_display_formats_messages() {
        assert_eq!(
            SecretError::NotSupported.to_string(),
            "operation not supported"
        );
        assert_eq!(SecretError::NotAuthorized.to_string(), "not authorized");
        assert_eq!(SecretError::InvalidInput.to_string(), "invalid input");
        assert_eq!(SecretError::StorageFailure.to_string(), "storage failure");
    }

    #[test]
    fn verify_request_defaults_to_verify() {
        let session = SessionContext::new("agent", "session");
        let request = RequestContext::new();
        assert!(AllowVerifier.verify_request(&session, &request).is_ok());
        assert!(DenyVerifier.verify_request(&session, &request).is_err());
        assert!(!AllowVerifier.wants_content());
    }
}
