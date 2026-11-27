// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

#[cfg(feature = "slim")]
mod channel;
mod locator;
pub mod message_content;
mod metadata;
#[cfg(feature = "slim")]
mod trace_context;

#[cfg(feature = "slim")]
pub use a2a_slimrpc::{
    register_collaborate, SlimRpcHandler, SLIM_PEER_SUBJECT_METADATA_KEY, SLIM_SRC_METADATA_KEY,
};
#[cfg(feature = "slim")]
pub use channel::{
    request_context, A2AChannel, A2AChannelBuilder, A2AGroupChannel, A2AGroupChannelBuilder,
    GroupMember,
};
pub use locator::{A2ABinding, A2ALocator, SLIM_NAMESPACE};
pub use metadata::{
    challenge_from_message, dest_did_from_message, insert_challenge, insert_dest_did,
    insert_retry_after, retry_after_from_message, A2A_CHALLENGE_METADATA_KEY,
    A2A_DST_DID_METADATA_KEY, A2A_RETRY_AFTER_METADATA_KEY, A2A_SRC_DID_METADATA_KEY,
};
#[cfg(feature = "slim")]
pub use trace_context::set_remote_parent;

// Gated as a whole: the test needs the SLIM re-export, so without the feature
// `use super::*` would have nothing to import.
#[cfg(all(test, feature = "slim"))]
mod tests {
    use super::*;

    /// The key under which SLIM's verified session peer reaches a handler.
    /// Open admission relies on it, so a rename upstream must fail here.
    #[test]
    fn the_session_peer_key_is_the_one_slim_sets() {
        assert_eq!(SLIM_PEER_SUBJECT_METADATA_KEY, "slim-peer-subject");
    }
}
