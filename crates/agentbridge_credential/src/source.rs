// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

//! The holder's credentials, as the embedder's storage hands them over.

use serde::{Deserialize, Serialize};

use crate::CredentialError;

/// One stored credential. `raw` is the issued credential verbatim, disclosures
/// included; the other columns are lifted from it at import so queries never
/// re-parse it.
///
/// Nothing here names a credential format: `format` says how to read `raw`,
/// which is what lets a second format land without touching this table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialRecord {
    pub id: String,
    pub agent_did: String,
    pub issuer: String,
    /// `vct` for SD-JWT VC, `doctype` for an mdoc — whatever the format calls
    /// the thing a query selects on.
    pub credential_type: String,
    /// How to read `raw`, e.g. `dc+sd-jwt`.
    pub format: String,
    pub raw: String,
    pub created_at: i64,
    /// `None` when the credential carries no expiry — treated as non-expiring.
    pub expires_at: Option<i64>,
}

/// Where the holder's credentials come from. The embedder implements it
/// over its own storage; agentbridge only reads.
pub trait CredentialSource: Send + Sync {
    fn list(&self) -> Result<Vec<CredentialRecord>, CredentialError>;
}
