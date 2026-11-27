// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

//! The verifiable credential protocol for agentbridge: challenge and verify on
//! the listener side, select and present on the holder side, with SD-JWT VC as
//! the one format.
//!
//! agentbridge stores no credential. The holder's credentials come from a
//! [`CredentialSource`] the embedder implements over its own storage, and
//! [`sd_jwt::record`] turns an issued credential into the record it stores. A
//! holder in another process answers through [`bridge`]. A second credential
//! format lands as a sibling of `sd_jwt`.

// ponytail: Unix socket only. Ceiling: on Windows the CLI cannot present a credential out of process (it refuses the challenge); a named pipe comes when a Windows embedder needs it.
#[cfg(unix)]
pub mod bridge;
pub mod dcql;
pub mod jwks;
pub mod nonce;
pub mod policy;
pub mod presentation;
pub mod sd_jwt;
pub mod source;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
pub mod verify;

use thiserror::Error;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum CredentialError {
    /// The credential could not be read. Never embeds the credential itself —
    /// raw bytes stay with the holder.
    #[error("malformed credential: {0}")]
    Malformed(String),
    #[error("storage error: {0}")]
    Storage(String),
    /// Well-formed input that failed a check — an issuance response, a
    /// challenge, or a key lookup.
    #[error("refused: {0}")]
    Refused(String),
    /// A challenge nonce that could not be consumed. Renders exactly as
    /// [`Self::Refused`]; only the type tells a caller to re-challenge.
    #[error("refused: {0}")]
    NonceNotConsumable(String),
    /// The nonce store is full of other peers' only challenges. Retriable:
    /// a slot frees within `retry_after_secs`. Names no DID or nonce.
    #[error("challenge capacity exhausted, retry in {retry_after_secs}s")]
    ChallengeCapacity { retry_after_secs: u64 },
}

/// `s` made safe to put in an error: control characters dropped, cut to 64
/// characters. Errors reach log lines, so token text must never pass raw.
pub(crate) fn printable(s: &str) -> String {
    let mut chars = s.chars().filter(|c| !c.is_control());
    let mut out: String = chars.by_ref().take(64).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

/// Issuer identifiers match apart from one trailing slash; every issuer
/// comparison goes through this.
pub fn pin_issuer(issuer: &str) -> &str {
    issuer.strip_suffix('/').unwrap_or(issuer)
}

pub use dcql::{select, ClaimQuery, CredentialQuery, DcqlQuery, ReleasePolicy, Selection};
pub use jwks::JwksStore;
pub use nonce::{Challenge, NonceStore};
pub use policy::{AdmissionPolicy, Decision, IssuerPolicy};
pub use presentation::{answer_challenge, present};
pub use sd_jwt::{
    parse_presentation, parse_sd_jwt, record, Disclosure, Jwt, ParsedCredential,
    ParsedPresentation, SD_JWT_FORMAT,
};
pub use source::{CredentialRecord, CredentialSource};
pub use verify::{verify, VerifiedPresentation};

#[cfg(test)]
mod printable_tests {
    use super::printable;

    #[test]
    fn cuts_to_64_characters_and_marks_it() {
        assert_eq!(printable(&"a".repeat(64)), "a".repeat(64));
        assert_eq!(printable(&"a".repeat(65)), format!("{}…", "a".repeat(64)));
    }

    #[test]
    fn drops_control_characters() {
        assert_eq!(printable("a\nb\tc\r\x1b[31md\0"), "abc[31md");
    }

    #[test]
    fn cuts_on_a_character_boundary() {
        // 63 ASCII bytes then a 3-byte char straddling byte 64.
        let s = format!("{}€€", "a".repeat(63));
        assert_eq!(printable(&s), format!("{}€…", "a".repeat(63)));
    }

    #[test]
    fn counts_characters_after_dropping_controls() {
        let s = format!("{}x", "\n".repeat(100));
        assert_eq!(printable(&s), "x");
    }
}
