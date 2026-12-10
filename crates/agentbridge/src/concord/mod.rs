// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! CONCORD negotiation between agents over an A2A group.
//!
//! All of it is behind the `concord` feature and builds on the `ioc-concord`
//! library:
//!
//! - [`binding`] is how a CONCORD message sits in an A2A message. The media
//!   type and the skill are the library's.
//! - [`node`] runs the state machine for one agent, with a harness as its
//!   model.
//! - [`initiator`] is how a model writes the frame of a run: its anchors, its
//!   threshold and the shape of a candidate.
//! - [`reply`] turns what the harness writes into a call the library accepts.
//! - [`channel`] is the broadcast channel a node talks through.

/// The CONCORD library the node is built on, so that a caller uses the
/// version this crate is pinned to.
#[cfg(feature = "concord")]
pub use ioc_concord;

#[cfg(feature = "concord")]
pub mod binding;
#[cfg(feature = "concord")]
pub mod channel;
#[cfg(feature = "concord")]
pub mod initiator;
#[cfg(feature = "concord")]
pub mod node;
#[cfg(feature = "concord")]
pub mod reply;
