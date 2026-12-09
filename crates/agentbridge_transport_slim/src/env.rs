// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! Environment variables that moved from `SHADI_*` to `AGENTBRIDGE_*`.
//!
//! The old name is still read when the new one is unset, with a warning once
//! per process. When both are set to different values the new one wins, and
//! [`audit`] refuses to start so the mistake is not silent.

use std::collections::HashSet;
use std::ffi::OsString;
use std::sync::{Mutex, OnceLock};

/// A variable and the name it replaced.
#[derive(Clone, Copy, Debug)]
pub struct Var {
    pub name: &'static str,
    pub legacy: &'static str,
}

const fn var_named(name: &'static str, legacy: &'static str) -> Var {
    Var { name, legacy }
}

pub const TMP_DIR: Var = var_named("AGENTBRIDGE_TMP_DIR", "SHADI_TMP_DIR");
pub const DIRCTL_BINARY: Var = var_named("AGENTBRIDGE_DIRCTL_BINARY", "SHADI_DIRCTL_BINARY");
pub const ADMISSION_POLICY: Var = var_named("AGENTBRIDGE_ADMISSION_POLICY", "SHADI_ADMISSION_POLICY");
pub const MEMBER_HUMAN_DIDS: Var = var_named("AGENTBRIDGE_MEMBER_HUMAN_DIDS", "SHADI_MEMBER_HUMAN_DIDS");
pub const RELEASE_CLAIMS: Var = var_named("AGENTBRIDGE_RELEASE_CLAIMS", "SHADI_RELEASE_CLAIMS");
pub const SLIM_ADMISSION: Var = var_named("AGENTBRIDGE_SLIM_ADMISSION", "SHADI_SLIM_ADMISSION");
pub const SLIM_LOCAL_NAME: Var = var_named("AGENTBRIDGE_SLIM_LOCAL_NAME", "SHADI_SLIM_LOCAL_NAME");
pub const SLIM_SHARED_SECRET_KEY: Var =
    var_named("AGENTBRIDGE_SLIM_SHARED_SECRET_KEY", "SHADI_SLIM_SHARED_SECRET_KEY");
pub const AUTH_REQUIRED_POLICY: Var =
    var_named("AGENTBRIDGE_AUTH_REQUIRED_POLICY", "SHADI_AUTH_REQUIRED_POLICY");
pub const AUTH_REQUIRED_MAX_ATTEMPTS: Var =
    var_named("AGENTBRIDGE_AUTH_REQUIRED_MAX_ATTEMPTS", "SHADI_AUTH_REQUIRED_MAX_ATTEMPTS");
pub const AUTH_REQUIRED_TIMEOUT_MS: Var =
    var_named("AGENTBRIDGE_AUTH_REQUIRED_TIMEOUT_MS", "SHADI_AUTH_REQUIRED_TIMEOUT_MS");
pub const AUTH_REQUIRED_ESCALATE: Var =
    var_named("AGENTBRIDGE_AUTH_REQUIRED_ESCALATE", "SHADI_AUTH_REQUIRED_ESCALATE");
pub const LIVE_A2A_RETRY_ATTEMPTS: Var =
    var_named("AGENTBRIDGE_LIVE_A2A_RETRY_ATTEMPTS", "SHADI_LIVE_A2A_RETRY_ATTEMPTS");
pub const LIVE_A2A_RETRY_BACKOFF_MS: Var =
    var_named("AGENTBRIDGE_LIVE_A2A_RETRY_BACKOFF_MS", "SHADI_LIVE_A2A_RETRY_BACKOFF_MS");

/// Every renamed variable, for [`audit`].
pub const ALL: &[Var] = &[
    TMP_DIR,
    DIRCTL_BINARY,
    ADMISSION_POLICY,
    MEMBER_HUMAN_DIDS,
    RELEASE_CLAIMS,
    SLIM_ADMISSION,
    SLIM_LOCAL_NAME,
    SLIM_SHARED_SECRET_KEY,
    AUTH_REQUIRED_POLICY,
    AUTH_REQUIRED_MAX_ATTEMPTS,
    AUTH_REQUIRED_TIMEOUT_MS,
    AUTH_REQUIRED_ESCALATE,
    LIVE_A2A_RETRY_ATTEMPTS,
    LIVE_A2A_RETRY_BACKOFF_MS,
];

/// The value of `var`: the new name, else the legacy one.
pub fn var_os(var: &Var) -> Option<OsString> {
    match (std::env::var_os(var.name), std::env::var_os(var.legacy)) {
        (Some(new), _) => Some(new),
        (None, Some(old)) => {
            warn_deprecated(var);
            Some(old)
        }
        (None, None) => None,
    }
}

/// Like [`var_os`], for a value that is valid Unicode; anything else reads as unset.
pub fn var(var: &Var) -> Option<String> {
    var_os(var).and_then(|value| value.into_string().ok())
}

/// Warn about each legacy name that is set, and fail when a legacy name and its
/// replacement are both set to different values. Call it once at startup.
pub fn audit() -> Result<(), String> {
    audit_vars(ALL)
}

fn audit_vars(vars: &[Var]) -> Result<(), String> {
    let mut conflicts = Vec::new();
    for var in vars {
        let (new, old) = (std::env::var_os(var.name), std::env::var_os(var.legacy));
        match (new, old) {
            (Some(new), Some(old)) if new != old => conflicts.push(format!(
                "{} and {} are both set, to different values; set only {}",
                var.name, var.legacy, var.name
            )),
            (_, Some(_)) => warn_deprecated(var),
            _ => {}
        }
    }
    if conflicts.is_empty() {
        Ok(())
    } else {
        Err(conflicts.join("\n"))
    }
}

fn warn_deprecated(var: &Var) {
    static WARNED: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let first = WARNED
        .get_or_init(Mutex::default)
        .lock()
        .is_ok_and(|mut seen| seen.insert(var.legacy));
    if first {
        eprintln!(
            "warning: {} is deprecated and will stop being read in a later release; use {}",
            var.legacy, var.name
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROBE: Var = var_named("AGENTBRIDGE_ENV_TEST_PROBE", "SHADI_ENV_TEST_PROBE");

    /// Runs `body` with the probe's two names set as given, restoring them after.
    fn with_probe(new: Option<&str>, old: Option<&str>, body: impl FnOnce()) {
        static LOCK: Mutex<()> = Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let set = |name: &str, value: Option<&str>| match value {
            Some(v) => std::env::set_var(name, v),
            None => std::env::remove_var(name),
        };
        set(PROBE.name, new);
        set(PROBE.legacy, old);
        body();
        set(PROBE.name, None);
        set(PROBE.legacy, None);
    }

    #[test]
    fn unset_reads_as_none() {
        with_probe(None, None, || assert_eq!(var(&PROBE), None));
    }

    #[test]
    fn the_new_name_is_read() {
        with_probe(Some("new"), None, || assert_eq!(var(&PROBE).as_deref(), Some("new")));
    }

    #[test]
    fn the_legacy_name_is_read_when_the_new_one_is_unset() {
        with_probe(None, Some("old"), || assert_eq!(var(&PROBE).as_deref(), Some("old")));
    }

    #[test]
    fn the_new_name_wins_over_the_legacy_one() {
        with_probe(Some("new"), Some("old"), || {
            assert_eq!(var(&PROBE).as_deref(), Some("new"));
        });
    }

    #[test]
    fn an_empty_new_name_still_wins() {
        with_probe(Some(""), Some("old"), || assert_eq!(var(&PROBE).as_deref(), Some("")));
    }

    #[cfg(unix)]
    #[test]
    fn a_value_that_is_not_unicode_reads_as_unset() {
        use std::os::unix::ffi::OsStringExt;
        let raw = OsString::from_vec(vec![0x66, 0xff]);
        with_probe(None, None, || {
            std::env::set_var(PROBE.name, &raw);
            assert_eq!(var(&PROBE), None);
            assert_eq!(var_os(&PROBE), Some(raw.clone()));
        });
    }

    #[test]
    fn audit_passes_when_the_names_agree_or_only_one_is_set() {
        for (new, old) in [(None, None), (Some("a"), None), (None, Some("a")), (Some("a"), Some("a"))] {
            with_probe(new, old, || assert!(audit_vars(&[PROBE]).is_ok(), "{new:?} {old:?}"));
        }
    }

    #[test]
    fn audit_refuses_a_legacy_name_that_disagrees_with_its_replacement() {
        with_probe(Some("/a"), Some("/b"), || {
            let err = audit_vars(&[PROBE]).unwrap_err();
            assert_eq!(
                err,
                "AGENTBRIDGE_ENV_TEST_PROBE and SHADI_ENV_TEST_PROBE are both set, to different \
                 values; set only AGENTBRIDGE_ENV_TEST_PROBE"
            );
        });
    }

    #[test]
    fn audit_reports_every_conflict() {
        const OTHER: Var = var_named("AGENTBRIDGE_ENV_TEST_OTHER", "SHADI_ENV_TEST_OTHER");
        with_probe(Some("a"), Some("b"), || {
            std::env::set_var(OTHER.name, "c");
            std::env::set_var(OTHER.legacy, "d");
            let err = audit_vars(&[PROBE, OTHER]).unwrap_err();
            std::env::remove_var(OTHER.name);
            std::env::remove_var(OTHER.legacy);
            assert_eq!(err.lines().count(), 2, "{err}");
        });
    }

    #[test]
    fn every_variable_pairs_a_new_name_with_a_legacy_one() {
        for var in ALL {
            assert!(var.name.starts_with("AGENTBRIDGE_"), "{}", var.name);
            assert!(var.legacy.starts_with("SHADI_"), "{}", var.legacy);
            assert_eq!(var.name.trim_start_matches("AGENTBRIDGE_"), var.legacy.trim_start_matches("SHADI_"));
        }
    }
}
