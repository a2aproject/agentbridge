// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! Which `dirctl` to run.

/// The environment variable that names the `dirctl` to run.
pub const DIRCTL_BINARY_ENV: &str = agentbridge_transport_slim::env::DIRCTL_BINARY.name;

pub fn dirctl_binary() -> String {
    agentbridge_transport_slim::env::var(&agentbridge_transport_slim::env::DIRCTL_BINARY)
        .unwrap_or_else(|| "dirctl".to_string())
}

/// Lock serializing `AGENTBRIDGE_DIRCTL_BINARY` mutation. Aliases the crate-wide
/// [`crate::env_lock`], so these tests also exclude the modules that fake
/// out `HOME` and `AGENTBRIDGE_PROFILES_DIR`.
#[cfg(test)]
pub(crate) fn dirctl_env_lock() -> &'static std::sync::Mutex<()> {
    crate::env_lock()
}

#[cfg(test)]
mod tests {
    use super::dirctl_env_lock as env_lock;
    use super::*;

    const LEGACY_DIRCTL_BINARY_ENV: &str = agentbridge_transport_slim::env::DIRCTL_BINARY.legacy;

    #[test]
    fn dirctl_binary_prefers_the_new_name_and_still_reads_the_old_one() {
        let _g = env_lock().lock().expect("lock");
        std::env::remove_var(DIRCTL_BINARY_ENV);
        std::env::remove_var(LEGACY_DIRCTL_BINARY_ENV);
        assert_eq!(dirctl_binary(), "dirctl");

        std::env::set_var(LEGACY_DIRCTL_BINARY_ENV, "/old/dirctl");
        assert_eq!(dirctl_binary(), "/old/dirctl");

        std::env::set_var(DIRCTL_BINARY_ENV, "/new/dirctl");
        assert_eq!(dirctl_binary(), "/new/dirctl");

        std::env::remove_var(DIRCTL_BINARY_ENV);
        std::env::remove_var(LEGACY_DIRCTL_BINARY_ENV);
    }
}
