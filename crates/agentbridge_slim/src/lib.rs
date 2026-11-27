// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

pub mod auth_required;
pub mod client_access;
mod live;

pub use live::{
    require_peer_did_when_open, LiveA2ATaskAdapter, LiveA2ATaskAdapterConfig,
    LiveTaskDispatchRecord, Presenter,
};

/// Serializes every test in this crate that mutates the process environment.
///
/// `std::env::set_var` rewrites a process-global table, so a module-local
/// lock only stops its own tests from racing: the AUTH_REQUIRED loop and the
/// live adapter share this binary and both set SLIM variables. One lock for the
/// whole crate is the only thing that actually serializes them.
#[cfg(test)]
pub(crate) fn env_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
}
