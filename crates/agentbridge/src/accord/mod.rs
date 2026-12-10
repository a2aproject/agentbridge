// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! ACCORD intent alignment between an initiator and specialist agents over
//! point-to-point A2A.
//!
//! All of it is behind the `accord` feature and builds on the `ioc-accord`
//! library:
//!
//! - [`initiator`] runs the initiator of a run with no model, to the lock.
//! - [`specialist`] is a harness that answers ACCORD requests as the
//!   library's guidance says.

/// The ACCORD library this crate is built on, so that a caller uses the
/// version this crate is pinned to.
#[cfg(feature = "accord")]
pub use ioc_accord;

#[cfg(feature = "accord")]
pub mod initiator;
#[cfg(feature = "accord")]
pub mod specialist;
