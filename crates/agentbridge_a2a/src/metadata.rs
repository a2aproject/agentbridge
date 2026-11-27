// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

//! `Message.metadata` keys and helpers for recipient routing, `AUTH_REQUIRED`
//! parks and retry hints. Always built: they need only `a2a` and `serde_json`,
//! so a build without the `slim` feature can still read and write these keys.

use a2a::Message;

/// `Message.metadata` key the A2A group API sets to the proven sender DID.
/// SLIM still also sets `SLIM_SRC_METADATA_KEY` on the wire.
pub const A2A_SRC_DID_METADATA_KEY: &str = "a2a-src-did";

/// `Message.metadata` key naming the intended recipient DID.
///
/// The URL is only a locator. Two agents can share one gRPC URL (proxy,
/// multiplexer); this key says which DID the message is for. Listeners whose
/// DID does not match must not execute the task.
pub const A2A_DST_DID_METADATA_KEY: &str = "a2a-dst-did";

/// `Message.metadata` key carrying an `AUTH_REQUIRED` challenge.
pub const A2A_CHALLENGE_METADATA_KEY: &str = "a2a-challenge";

/// `Message.metadata` key on an `AUTH_REQUIRED` park the listener could not
/// challenge yet: whole seconds, as a JSON number, before re-sending.
pub const A2A_RETRY_AFTER_METADATA_KEY: &str = "a2a-retry-after";

pub(crate) fn insert_metadata_str(mut message: Message, key: &str, value: &str) -> Message {
    message
        .metadata
        .get_or_insert_with(std::collections::HashMap::new)
        .insert(
            key.to_string(),
            serde_json::Value::String(value.to_string()),
        );
    message
}

/// Tag an outbound A2A message with the recipient DID (the portable name).
pub fn insert_dest_did(message: Message, did: &str) -> Message {
    insert_metadata_str(message, A2A_DST_DID_METADATA_KEY, did)
}

/// Recipient DID from `Message.metadata`, if the caller set one.
pub fn dest_did_from_message(message: &Message) -> Option<&str> {
    message
        .metadata
        .as_ref()
        .and_then(|metadata| metadata.get(A2A_DST_DID_METADATA_KEY))
        .and_then(|value| value.as_str())
        .filter(|did| !did.is_empty())
}

/// Attach an `AUTH_REQUIRED` challenge to a parked task's status message. The
/// challenge is an opaque JSON string; this crate never parses it.
pub fn insert_challenge(message: Message, challenge: &str) -> Message {
    insert_metadata_str(message, A2A_CHALLENGE_METADATA_KEY, challenge)
}

/// Challenge from `Message.metadata`, if the listener attached one.
pub fn challenge_from_message(message: &Message) -> Option<&str> {
    message
        .metadata
        .as_ref()
        .and_then(|metadata| metadata.get(A2A_CHALLENGE_METADATA_KEY))
        .and_then(|value| value.as_str())
        .filter(|c| !c.is_empty())
}

/// Tell the caller of a parked task to wait `secs` before sending again.
pub fn insert_retry_after(mut message: Message, secs: u64) -> Message {
    message
        .metadata
        .get_or_insert_with(std::collections::HashMap::new)
        .insert(A2A_RETRY_AFTER_METADATA_KEY.to_string(), secs.into());
    message
}

/// Retry-after seconds from `Message.metadata`. Anything but a positive
/// integer reads as no hint.
pub fn retry_after_from_message(message: &Message) -> Option<u64> {
    message
        .metadata
        .as_ref()
        .and_then(|metadata| metadata.get(A2A_RETRY_AFTER_METADATA_KEY))
        .and_then(serde_json::Value::as_u64)
        .filter(|secs| *secs > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use a2a::{Part, Role};

    #[test]
    fn dest_did_is_a_routing_key_not_a_locator() {
        let message = insert_dest_did(
            Message::new(Role::User, vec![Part::text("hi".to_string())]),
            "did:key:zPeer",
        );
        assert_eq!(dest_did_from_message(&message), Some("did:key:zPeer"));
        assert_eq!(
            message
                .metadata
                .as_ref()
                .and_then(|m| m.get(A2A_DST_DID_METADATA_KEY))
                .and_then(|v| v.as_str()),
            Some("did:key:zPeer")
        );
        let unlabeled = Message::new(Role::User, vec![Part::text("hi".to_string())]);
        assert_eq!(dest_did_from_message(&unlabeled), None);
        let empty = insert_dest_did(unlabeled, "");
        assert_eq!(dest_did_from_message(&empty), None);
    }

    #[test]
    fn retry_after_round_trips_as_a_json_number() {
        let message = insert_retry_after(
            Message::new(Role::Agent, vec![Part::text("busy".to_string())]),
            50,
        );
        assert_eq!(retry_after_from_message(&message), Some(50));
        assert_eq!(
            message
                .metadata
                .as_ref()
                .and_then(|m| m.get(A2A_RETRY_AFTER_METADATA_KEY)),
            Some(&serde_json::json!(50))
        );
        let both = insert_challenge(message, "{}");
        assert_eq!(retry_after_from_message(&both), Some(50));
        assert_eq!(challenge_from_message(&both), Some("{}"));
    }

    #[test]
    fn a_missing_or_garbage_retry_after_reads_as_none() {
        let plain = Message::new(Role::Agent, vec![Part::text("busy".to_string())]);
        assert_eq!(retry_after_from_message(&plain), None);
        for garbage in [
            serde_json::json!("50"),
            serde_json::json!(-5),
            serde_json::json!(1.5),
            serde_json::json!(0),
            serde_json::json!(null),
            serde_json::json!({"secs": 50}),
        ] {
            let mut message = plain.clone();
            message.metadata = Some(
                [(A2A_RETRY_AFTER_METADATA_KEY.to_string(), garbage.clone())]
                    .into_iter()
                    .collect(),
            );
            assert_eq!(retry_after_from_message(&message), None, "{garbage}");
        }
    }
}
