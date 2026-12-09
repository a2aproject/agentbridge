// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! Signs the binding a listener that admits agents by human DID requires: the
//! human key's signature that the sending agent is theirs.
//!
//! The binding comes from one of two sources. A certificate file issued
//! elsewhere (agntcy/shadi#354) is attached as it is, after checking that it
//! names this agent and has not expired. Otherwise the human key, an OpenSSH
//! Ed25519 private key (the key published at `github.com/<user>.keys` in the
//! agntcy/shadi#140 model), signs a short-lived one for every send. Its
//! `did:key` is what such a listener lists in `AGENTBRIDGE_MEMBER_HUMAN_DIDS`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use agentbridge_mas::experiments::Binder;

/// Path of the human's OpenSSH Ed25519 private key.
pub const HUMAN_KEY_ENV: &str = "AGENTBRIDGE_HUMAN_KEY";

/// Path of a binding certificate issued elsewhere. When set, it is attached
/// instead of one signed from [`HUMAN_KEY_ENV`].
pub const HUMAN_BINDING_ENV: &str = "AGENTBRIDGE_HUMAN_BINDING";

/// Set to `1` or `true` to make a [`HUMAN_BINDING_ENV`] certificate that
/// names another agent an error instead of being skipped.
pub const HUMAN_BINDING_STRICT_ENV: &str = "AGENTBRIDGE_HUMAN_BINDING_STRICT";

/// Whether [`HUMAN_BINDING_STRICT_ENV`] is on. Unset, empty, `0` and `false`
/// are off, and any other value than `1` or `true` is an error, so a typo
/// doesn't turn it off.
fn strict_from_env() -> Result<bool, String> {
    let value = std::env::var(HUMAN_BINDING_STRICT_ENV).unwrap_or_default();
    match value.to_ascii_lowercase().as_str() {
        "" | "0" | "false" => Ok(false),
        "1" | "true" => Ok(true),
        _ => Err(format!(
            "{HUMAN_BINDING_STRICT_ENV} must be 1, true, 0 or false, not '{value}'"
        )),
    }
}

/// What happens to a certificate that names another agent.
#[derive(Clone, Copy)]
enum Mismatch {
    /// Skipped, with a note, for the key or no binding.
    Skip,
    /// An error, ending with why.
    Refuse(&'static str),
}

/// Whether `note` is new to `seen`, which then holds it.
fn first_time(seen: &std::sync::Mutex<std::collections::HashSet<String>>, note: &str) -> bool {
    seen.lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(note.to_string())
}

/// Passphrase of an encrypted human key, as `polisctl` reads it.
pub const PASSPHRASE_ENV: &str = "POLIS_SSH_PASSPHRASE";

/// How long a binding is good for. One is signed for every send, so it only
/// has to outlive the send and its `AUTH_REQUIRED` retries.
const BINDING_TTL_SECS: u64 = 300;

/// The human key `AGENTBRIDGE_HUMAN_KEY` names, if it is set.
pub fn human_key_from_env() -> Option<PathBuf> {
    path_from_env(HUMAN_KEY_ENV)
}

/// The binding certificate `AGENTBRIDGE_HUMAN_BINDING` names, if it is set.
pub fn binding_from_env() -> Option<PathBuf> {
    path_from_env(HUMAN_BINDING_ENV)
}

fn path_from_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// What a sender binds with, as chosen for one send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// A certificate for this agent, as it was read and verified.
    Certificate {
        /// Where it was read from.
        path: PathBuf,
        /// The certificate, attached as it is.
        bytes: Vec<u8>,
        /// The human it binds the agent to.
        human_did: String,
    },
    /// The human key, which signs a fresh binding.
    Key(PathBuf),
}

impl Chosen {
    /// The human DID the binding names: the certificate's, or the key's,
    /// which opens it.
    pub fn human_did(&self) -> Result<String, String> {
        match self {
            Self::Certificate { human_did, .. } => Ok(human_did.clone()),
            Self::Key(path) => human_did(path),
        }
    }

    fn binding(self, agent_id: &str, now: u64) -> Result<Vec<u8>, String> {
        match self {
            Self::Certificate { bytes, .. } => Ok(bytes),
            Self::Key(path) => issue(&path, agent_id, now),
        }
    }
}

/// The binding source chosen for one send, from one read of the certificate,
/// and why a certificate was skipped, when it was.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    /// What the send binds with; `None` sends it unbound.
    pub chosen: Option<Chosen>,
    /// Set when a certificate was skipped: whose it is and whose it isn't.
    /// [`Self::note`] adds what a send does instead.
    pub skipped: Option<String>,
}

impl Choice {
    /// The choice for the agent `agent_id` derives to, given a certificate
    /// path and a key path, either of which may be unset: the certificate when
    /// there is one, else the key. The certificate is read once, and the same
    /// bytes decide, are checked at `now` and are attached. A certificate names
    /// one agent, so one that verifies but names another agent is skipped, and
    /// the key signs instead, or nothing does. One that can't be read or
    /// verified is an error, and so is an expired one for this agent.
    pub fn of(
        certificate: Option<&Path>,
        key: Option<PathBuf>,
        agent_id: &str,
        now: u64,
    ) -> Result<Self, String> {
        Self::of_with_clock(certificate, key, agent_id, Mismatch::Skip, &|| now)
    }

    /// [`Self::of`], reading the clock for the expiry check only once the
    /// certificate has been read.
    fn of_with_clock(
        certificate: Option<&Path>,
        key: Option<PathBuf>,
        agent_id: &str,
        mismatch: Mismatch,
        clock: &dyn Fn() -> u64,
    ) -> Result<Self, String> {
        let skipped = match certificate {
            None => None,
            Some(path) => match load_binding(path, agent_id, clock)? {
                Loaded::ForThisAgent { bytes, human_did } => {
                    let chosen = Chosen::Certificate { path: path.to_path_buf(), bytes, human_did };
                    return Ok(Self { chosen: Some(chosen), skipped: None });
                }
                Loaded::ForAnotherAgent(reason) => match mismatch {
                    Mismatch::Skip => Some(format!("{reason}, so it is skipped")),
                    Mismatch::Refuse(why) => return Err(format!("{reason}: {why}")),
                },
            },
        };
        Ok(Self { chosen: key.map(Chosen::Key), skipped })
    }

    /// The choice `AGENTBRIDGE_HUMAN_BINDING` and `AGENTBRIDGE_HUMAN_KEY` make for the
    /// agent `agent_id` derives to, by [`Self::of`]. The variables reach every
    /// command, whatever agent it sends as (`coordinate` sends as
    /// `coordinator`, a listener's handoffs as its own agent), which is why a
    /// certificate for another agent is skipped rather than refused, unless
    /// [`HUMAN_BINDING_STRICT_ENV`] is on.
    pub fn from_env(agent_id: &str) -> Result<Self, String> {
        let mismatch = if strict_from_env()? {
            Mismatch::Refuse(
                "AGENTBRIDGE_HUMAN_BINDING_STRICT is on, so a certificate for another agent is an error",
            )
        } else {
            Mismatch::Skip
        };
        Self::of_with_clock(
            binding_from_env().as_deref(),
            human_key_from_env(),
            agent_id,
            mismatch,
            &now_unix,
        )
    }

    /// The choice for `agent_id` from command-line flags, or from the
    /// environment when neither flag is given: a flag beats a variable. A
    /// `--binding` certificate for another agent is an error: the flag names
    /// the certificate to attach, so skipping it would ignore what was asked.
    pub fn from_flags_or_env(
        certificate: Option<&Path>,
        key: Option<PathBuf>,
        agent_id: &str,
    ) -> Result<Self, String> {
        if certificate.is_some() || key.is_some() {
            let mismatch = Mismatch::Refuse(
                "--binding must be a certificate for the agent this command sends as",
            );
            Self::of_with_clock(certificate, key, agent_id, mismatch, &now_unix)
        } else {
            Self::from_env(agent_id)
        }
    }

    /// The human DID the chosen source names, `None` when the send goes unbound.
    pub fn human_did(&self) -> Result<Option<String>, String> {
        self.chosen.as_ref().map(Chosen::human_did).transpose()
    }

    /// For a sender: why the certificate was skipped, and what the send does
    /// instead.
    pub fn note(&self) -> Option<String> {
        let skipped = self.skipped.as_deref()?;
        let instead = match self.chosen {
            Some(_) => "signing with the human key instead",
            None => "sending without a human binding",
        };
        Some(format!("{skipped}; {instead}"))
    }

    /// Checks the choice the way a send uses it, before any send: a binding is
    /// built from it (a key opens and signs for `agent_id`'s DID), and the
    /// human DID it names is returned.
    pub fn check(&self, agent_id: &str) -> Result<Option<String>, String> {
        if let Some(chosen) = &self.chosen {
            chosen.clone().binding(agent_id, now_unix())?;
        }
        self.human_did()
    }
}

/// Told, on every send, that send's [`Choice::note`]: `None` when no
/// certificate was skipped.
pub type NoteSink = Arc<dyn Fn(Option<&str>) + Send + Sync>;

/// A binder that makes the [`Choice`] from the environment again for every
/// send, so an adapter that sends many tasks follows a certificate reissued or
/// replaced in between. It reads nothing until the first send, and warns
/// about a skipped certificate once per certificate, sender and fallback in
/// this process.
pub fn env_binder(agent_id: String) -> Binder {
    static WARNED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    flags_or_env_binder(
        None,
        None,
        agent_id,
        Arc::new(|note| {
            if let Some(note) = note {
                if first_time(WARNED.get_or_init(Default::default), note) {
                    tracing::warn!("{note}");
                }
            }
        }),
    )
}

/// Like [`env_binder`], but with the flags of [`Choice::from_flags_or_env`],
/// telling `on_note` what each send chose.
pub fn flags_or_env_binder(
    certificate: Option<PathBuf>,
    key: Option<PathBuf>,
    agent_id: String,
    on_note: NoteSink,
) -> Binder {
    Arc::new(move || {
        let choice = Choice::from_flags_or_env(certificate.as_deref(), key.clone(), &agent_id)?;
        on_note(choice.note().as_deref());
        choice
            .chosen
            .map(|chosen| chosen.binding(&agent_id, now_unix()))
            .transpose()
    })
}

/// The human DID the environment's [`Choice`] names for `agent_id`: `Ok(None)`
/// when there is none, an error when the source there can't be used.
pub fn human_did_from_env(agent_id: &str) -> Result<Option<String>, String> {
    Choice::from_env(agent_id)?.human_did()
}

/// A certificate as read once, for this agent or skipped for another.
enum Loaded {
    ForThisAgent { bytes: Vec<u8>, human_did: String },
    ForAnotherAgent(String),
}

/// Reads the certificate at `path` once and decides on those bytes. One that
/// verifies but names an agent other than the one `agent_id` derives to is
/// skipped, with a note naming both agents with their DIDs (when the names
/// match, the DIDs differ by `POLIS_HUMAN_SEED` or `POLIS_AGENT_KEY`). Expiry is
/// checked only for this agent's: an expired one must fail its send, not be
/// skipped.
fn load_binding(path: &Path, agent_id: &str, clock: &dyn Fn() -> u64) -> Result<Loaded, String> {
    let cert = read_binding(path)?;
    let label = |e: polis_identity::IdentityError| format!("binding certificate {}: {e}", path.display());
    // At time 0 nothing has expired, so this checks only the signature.
    let named = polis_identity::verify_binding(&cert, 0).map_err(label)?;
    let this = polis_identity::agent_identity_from_env(agent_id)
        .map_err(|e| e.to_string())?
        .did();
    if named.agent_did != this {
        return Ok(Loaded::ForAnotherAgent(format!(
            "binding certificate {} is for agent '{}' ({}), not this agent '{agent_id}' ({this})",
            path.display(),
            named.agent_name,
            named.agent_did,
        )));
    }
    // The clock is read after the file, so a read that outlasts the
    // certificate doesn't pass it.
    let verified = polis_identity::verify_binding(&cert, clock()).map_err(label)?;
    Ok(Loaded::ForThisAgent { bytes: cert, human_did: verified.human_did })
}

/// Load the human identity from an OpenSSH Ed25519 private key, decrypting it
/// with `POLIS_SSH_PASSPHRASE` when it is encrypted.
pub fn human_identity(path: &Path) -> Result<polis_identity::AgentIdentity, String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("could not read the human key {}: {e}", path.display()))?;
    let passphrase = std::env::var(PASSPHRASE_ENV).ok().filter(|p| !p.is_empty());
    let seed = polis_identity::ssh::seed_from_openssh_private_key(&bytes, passphrase.as_deref())
        .map_err(|e| {
            let hint = if passphrase.is_none() {
                format!(" (an encrypted key needs {PASSPHRASE_ENV})")
            } else {
                String::new()
            };
            format!("human key {}: {e}{hint}", path.display())
        })?;
    Ok(polis_identity::AgentIdentity::from_signing_key_bytes(&seed))
}

/// The human DID of the key at `path`: what a listener lists in
/// `AGENTBRIDGE_MEMBER_HUMAN_DIDS` to admit this human's agents.
pub fn human_did(path: &Path) -> Result<String, String> {
    human_identity(path).map(|h| h.did())
}

fn issue(path: &Path, agent_id: &str, now: u64) -> Result<Vec<u8>, String> {
    let human = human_identity(path)?;
    let agent = polis_identity::agent_identity_from_env(agent_id).map_err(|e| e.to_string())?;
    polis_identity::issue_binding(
        &human,
        &agent.did(),
        agent_id,
        now.saturating_add(BINDING_TTL_SECS),
    )
    .map_err(|e| format!("could not sign the human binding: {e}"))
}

/// The certificate file at `path`, without the trailing newline an editor or
/// `echo` leaves. Anything after the certificate's own lines is refused: the
/// signature doesn't cover it, and the listener would read it as the task.
fn read_binding(path: &Path) -> Result<Vec<u8>, String> {
    let mut cert = std::fs::read(path)
        .map_err(|e| format!("could not read the binding certificate {}: {e}", path.display()))?;
    while cert.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
        cert.pop();
    }
    let mut framed = cert.clone();
    framed.push(b'\n');
    let (_, rest) = polis_identity::split_binding(&framed)
        .map_err(|e| format!("binding certificate {}: {e}", path.display()))?;
    if !rest.is_empty() {
        return Err(format!(
            "binding certificate {} has content after its signature line",
            path.display()
        ));
    }
    Ok(cert)
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Env(Vec<(&'static str, Option<std::ffi::OsString>)>);

    impl Env {
        fn set(vars: &[(&'static str, Option<&str>)]) -> Self {
            let prev = vars
                .iter()
                .map(|(k, v)| {
                    let old = std::env::var_os(k);
                    match v {
                        Some(v) => std::env::set_var(k, v),
                        None => std::env::remove_var(k),
                    }
                    (*k, old)
                })
                .collect();
            Self(prev)
        }
    }

    impl Drop for Env {
        fn drop(&mut self) {
            for (k, v) in &self.0 {
                match v {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
    }

    fn write_key(dir: &Path, passphrase: Option<&str>) -> PathBuf {
        let (pem, _) = polis_identity::ssh::generate_ed25519_openssh("human", passphrase).unwrap();
        let path = dir.join("human_ed25519");
        std::fs::write(&path, pem).unwrap();
        path
    }

    const SEED: &str = "human-binding-test-seed";

    #[test]
    fn the_binding_names_the_key_s_human_and_the_derived_agent() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = Env::set(&[
            ("POLIS_AUTH", Some("did")),
            ("POLIS_HUMAN_SEED", Some(SEED)),
            ("POLIS_AGENT_KEY", None),
            (PASSPHRASE_ENV, None),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let key = write_key(dir.path(), None);

        let cert = issue(&key, "avatar", now_unix()).unwrap();
        let verified = polis_identity::verify_binding(&cert, now_unix()).unwrap();

        let agent = polis_identity::AgentIdentity::derive(SEED.as_bytes(), "avatar").unwrap();
        assert_eq!(verified.agent_did, agent.did());
        assert_eq!(verified.human_did, human_did(&key).unwrap());
        assert_eq!(verified.agent_name, "avatar");
        assert!(verified.not_after > now_unix());
    }

    #[test]
    fn an_encrypted_key_opens_with_the_passphrase() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let key = write_key(dir.path(), Some("correct horse"));

        let _env = Env::set(&[(PASSPHRASE_ENV, None)]);
        let err = human_did(&key).unwrap_err();
        assert!(err.contains(PASSPHRASE_ENV), "{err}");

        let _env = Env::set(&[(PASSPHRASE_ENV, Some("correct horse"))]);
        assert!(human_did(&key).unwrap().starts_with("did:key:z6Mk"));
    }

    #[test]
    fn an_empty_passphrase_counts_as_unset() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let key = write_key(dir.path(), Some("correct horse"));

        let _env = Env::set(&[(PASSPHRASE_ENV, Some(""))]);
        let err = human_did(&key).unwrap_err();
        assert!(err.contains(PASSPHRASE_ENV), "{err}");
    }

    /// A certificate for `agent_id` from a fresh human key, expiring at `not_after`.
    fn write_certificate(dir: &Path, agent_id: &str, not_after: u64, trailer: &str) -> (PathBuf, String) {
        let human = human_identity(&write_key(dir, None)).unwrap();
        let agent = polis_identity::agent_identity_from_env(agent_id).unwrap();
        let mut cert = polis_identity::issue_binding(&human, &agent.did(), agent_id, not_after).unwrap();
        cert.extend_from_slice(trailer.as_bytes());
        let path = dir.join("avatar.binding");
        std::fs::write(&path, cert).unwrap();
        (path, human.did())
    }

    fn did_env() -> Env {
        Env::set(&[
            ("POLIS_AUTH", Some("did")),
            ("POLIS_HUMAN_SEED", Some(SEED)),
            ("POLIS_AGENT_KEY", None),
            (PASSPHRASE_ENV, None),
            (HUMAN_KEY_ENV, None),
            (HUMAN_BINDING_ENV, None),
        ])
    }

    fn quiet() -> NoteSink {
        Arc::new(|_| {})
    }

    fn human_of(binding: &[u8]) -> String {
        polis_identity::verify_binding(binding, now_unix()).unwrap().human_did
    }

    #[test]
    fn a_certificate_file_is_attached_as_issued() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        let dir = tempfile::tempdir().unwrap();
        // An editor or `echo` leaves a newline; the listener needs exactly one
        // between the certificate and the payload.
        let (path, human) = write_certificate(dir.path(), "avatar", now_unix() + 3600, "\n");

        let bind = flags_or_env_binder(Some(path.clone()), None, "avatar".to_string(), quiet());
        let cert = bind().unwrap().unwrap();
        assert!(!cert.ends_with(b"\n"));
        assert_eq!(human_of(&cert), human);
        let choice = Choice::of(Some(&path), None, "avatar", now_unix()).unwrap();
        assert_eq!(choice.human_did().unwrap(), Some(human));
        assert_eq!(choice.skipped, None);
    }

    #[test]
    fn a_certificate_for_another_agent_is_skipped_with_a_note() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        let dir = tempfile::tempdir().unwrap();
        let (cert, _) = write_certificate(dir.path(), "someone-else", now_unix() + 3600, "");
        let this = polis_identity::agent_identity_from_env("avatar").unwrap().did();

        let unbound = Choice::of(Some(&cert), None, "avatar", now_unix()).unwrap();
        assert_eq!(unbound.chosen, None);
        let note = unbound.note().unwrap();
        assert!(note.contains("'someone-else'") && note.contains(&this), "{note}");
        assert!(note.ends_with("sending without a human binding"), "{note}");
        assert!(unbound.skipped.unwrap().ends_with("so it is skipped"));

        let key = PathBuf::from("/nonexistent/k");
        let keyed = Choice::of(Some(&cert), Some(key.clone()), "avatar", now_unix()).unwrap();
        assert_eq!(keyed.chosen, Some(Chosen::Key(key)));
        assert!(keyed.note().unwrap().ends_with("signing with the human key instead"));
    }

    #[test]
    fn an_expired_certificate_fails_for_its_agent_only() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        let dir = tempfile::tempdir().unwrap();
        let (cert, _) = write_certificate(dir.path(), "avatar", now_unix() - 1, "");

        let err = Choice::of(Some(&cert), None, "avatar", now_unix()).unwrap_err();
        assert!(err.contains("expired"), "{err}");
        // Not this agent's: skipped, expired or not.
        let other = Choice::of(Some(&cert), None, "coordinator", now_unix()).unwrap();
        assert_eq!(other.chosen, None);
        assert!(other.skipped.is_some());
    }

    #[test]
    fn a_certificate_wins_over_the_key_and_a_broken_one_fails() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        let dir = tempfile::tempdir().unwrap();
        let (cert, human) = write_certificate(dir.path(), "avatar", now_unix() + 3600, "");
        let key = PathBuf::from("/nonexistent/k");

        let choice = Choice::of(Some(&cert), Some(key.clone()), "avatar", now_unix()).unwrap();
        assert_eq!(choice.human_did().unwrap(), Some(human));
        assert!(matches!(choice.chosen, Some(Chosen::Certificate { .. })));
        assert_eq!(
            Choice::of(None, Some(key.clone()), "avatar", now_unix()).unwrap().chosen,
            Some(Chosen::Key(key.clone()))
        );
        assert_eq!(Choice::of(None, None, "avatar", now_unix()).unwrap(), Choice::default());

        let missing = Path::new("/nonexistent/avatar.binding");
        let err = Choice::of(Some(missing), Some(key), "avatar", now_unix()).unwrap_err();
        assert!(err.contains("/nonexistent/avatar.binding"), "{err}");
    }

    #[test]
    fn the_check_signs_a_binding_as_a_send_would() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        let dir = tempfile::tempdir().unwrap();
        let key = write_key(dir.path(), None);
        let choice = Choice::of(None, Some(key.clone()), "avatar", now_unix()).unwrap();
        assert_eq!(choice.check("avatar").unwrap(), Some(human_did(&key).unwrap()));

        // The key opens, but no agent DID can be derived to sign for.
        let _no_agent = Env::set(&[("POLIS_HUMAN_SEED", None), ("POLIS_AGENT_KEY", Some("not base64!"))]);
        assert!(choice.human_did().is_ok());
        assert!(choice.check("avatar").is_err());
    }

    #[test]
    fn a_flag_beats_the_environment() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        let dir = tempfile::tempdir().unwrap();
        let (env_cert, env_human) = write_certificate(dir.path(), "avatar", now_unix() + 3600, "");
        let _vars = Env::set(&[(HUMAN_BINDING_ENV, Some(env_cert.to_str().unwrap()))]);
        let flag_key = PathBuf::from("/nonexistent/flag_key");

        // A key flag alone beats a certificate in the environment.
        assert_eq!(
            Choice::from_flags_or_env(None, Some(flag_key.clone()), "avatar").unwrap().chosen,
            Some(Chosen::Key(flag_key))
        );
        let from_env = Choice::from_flags_or_env(None, None, "avatar").unwrap();
        assert_eq!(from_env.human_did().unwrap(), Some(env_human));
    }

    #[test]
    fn the_env_binder_picks_its_source_for_every_send() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        let dir = tempfile::tempdir().unwrap();
        let (cert, _) = write_certificate(dir.path(), "avatar", now_unix() + 3600, "");
        // Built before any variable is set: it reads nothing yet.
        let bind = env_binder("avatar".to_string());
        assert_eq!(bind().unwrap(), None);

        let _cert = Env::set(&[(HUMAN_BINDING_ENV, Some(cert.to_str().unwrap()))]);
        assert!(bind().unwrap().is_some());

        // Replaced by a certificate for another agent: this send goes unbound.
        write_certificate(dir.path(), "someone-else", now_unix() + 3600, "");
        assert_eq!(bind().unwrap(), None);
    }

    #[test]
    fn the_flags_binder_keeps_its_flags_and_fails_on_another_agent_s_certificate() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        let cert_dir = tempfile::tempdir().unwrap();
        let env_dir = tempfile::tempdir().unwrap();
        let flag_dir = tempfile::tempdir().unwrap();
        // Set, so a binder that fell back to the environment would sign with it.
        let env_key = write_key(env_dir.path(), None);
        let _vars = Env::set(&[(HUMAN_KEY_ENV, Some(env_key.to_str().unwrap()))]);
        let flag_key = write_key(flag_dir.path(), None);
        let (cert, cert_human) = write_certificate(cert_dir.path(), "avatar", now_unix() + 3600, "");

        let notes = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = {
            let notes = notes.clone();
            Arc::new(move |note: Option<&str>| notes.lock().unwrap().push(note.map(str::to_string)))
        };
        let with_key = flags_or_env_binder(Some(cert.clone()), Some(flag_key.clone()), "avatar".into(), sink);
        let cert_only = flags_or_env_binder(Some(cert.clone()), None, "avatar".into(), quiet());
        assert_eq!(human_of(&with_key().unwrap().unwrap()), cert_human);
        assert!(cert_only().unwrap().is_some());

        // Reissued for another agent: the flag names the certificate to
        // attach, so the send fails, and neither key signs in its place.
        write_certificate(cert_dir.path(), "someone-else", now_unix() + 3600, "");
        for bind in [&with_key, &cert_only] {
            let err = bind().unwrap_err();
            assert!(err.contains("'someone-else'") && err.contains("--binding"), "{err}");
        }
        assert_eq!(*notes.lock().unwrap(), vec![None]);
    }

    #[test]
    fn the_environment_names_the_binding_source() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        assert_eq!(human_did_from_env("avatar").unwrap(), None);

        let dir = tempfile::tempdir().unwrap();
        let key = write_key(dir.path(), None);
        let _key = Env::set(&[(HUMAN_KEY_ENV, Some(key.to_str().unwrap()))]);
        assert_eq!(
            human_did_from_env("avatar").unwrap(),
            Some(human_did(&key).unwrap())
        );

        let _empty = Env::set(&[(HUMAN_BINDING_ENV, Some(""))]);
        assert_eq!(Choice::from_env("avatar").unwrap().chosen, Some(Chosen::Key(key)));

        let _missing = Env::set(&[(HUMAN_BINDING_ENV, Some("/nonexistent/avatar.binding"))]);
        let err = human_did_from_env("avatar").unwrap_err();
        assert!(err.contains("/nonexistent/avatar.binding"), "{err}");
    }

    #[test]
    fn a_certificate_for_another_agent_falls_back_to_the_key() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        let dir = tempfile::tempdir().unwrap();
        let (cert, cert_human) = write_certificate(dir.path(), "avatar", now_unix() + 3600, "");
        let _cert = Env::set(&[(HUMAN_BINDING_ENV, Some(cert.to_str().unwrap()))]);

        // `avatar` gets its certificate; `coordinator` has none and no key: unbound.
        assert_eq!(human_did_from_env("avatar").unwrap(), Some(cert_human));
        assert_eq!(human_did_from_env("coordinator").unwrap(), None);
        assert!(Choice::from_env("coordinator").unwrap().skipped.is_some());
        assert_eq!(Choice::from_env("avatar").unwrap().skipped, None);

        // With a key as well, `coordinator` signs with the key.
        let key_dir = tempfile::tempdir().unwrap();
        let key = write_key(key_dir.path(), None);
        let _key = Env::set(&[(HUMAN_KEY_ENV, Some(key.to_str().unwrap()))]);
        assert_eq!(Choice::from_env("coordinator").unwrap().chosen, Some(Chosen::Key(key)));
    }

    #[test]
    fn a_binding_flag_for_another_agent_is_an_error() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        let dir = tempfile::tempdir().unwrap();
        let (cert, _) = write_certificate(dir.path(), "someone-else", now_unix() + 3600, "");
        let key = PathBuf::from("/nonexistent/k");

        for key in [None, Some(key)] {
            let err = Choice::from_flags_or_env(Some(&cert), key, "avatar").unwrap_err();
            assert!(err.contains("'someone-else'") && err.contains("--binding"), "{err}");
        }
    }

    #[test]
    fn strict_mode_refuses_an_env_certificate_for_another_agent() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        let dir = tempfile::tempdir().unwrap();
        let (cert, _) = write_certificate(dir.path(), "avatar", now_unix() + 3600, "");
        let _cert = Env::set(&[(HUMAN_BINDING_ENV, Some(cert.to_str().unwrap()))]);

        // Outside strict mode `coordinator` falls back, as `coordinate` needs.
        for off in [None, Some(""), Some("0"), Some("false")] {
            let _strict = Env::set(&[(HUMAN_BINDING_STRICT_ENV, off)]);
            assert!(Choice::from_env("coordinator").unwrap().skipped.is_some(), "{off:?}");
        }
        for on in ["1", "true", "TRUE"] {
            let _strict = Env::set(&[(HUMAN_BINDING_STRICT_ENV, Some(on))]);
            let err = Choice::from_env("coordinator").unwrap_err();
            assert!(err.contains("'avatar'") && err.contains(HUMAN_BINDING_STRICT_ENV), "{err}");
            // This agent's certificate is still attached.
            assert!(Choice::from_env("avatar").unwrap().chosen.is_some());
        }
        let _strict = Env::set(&[(HUMAN_BINDING_STRICT_ENV, Some("yes please"))]);
        let err = Choice::from_env("avatar").unwrap_err();
        assert!(err.contains(HUMAN_BINDING_STRICT_ENV) && err.contains("yes please"), "{err}");
    }

    #[test]
    fn a_skipped_certificate_is_warned_about_once() {
        let seen = std::sync::Mutex::new(std::collections::HashSet::new());
        assert!(first_time(&seen, "cert a skipped for coordinator; unbound"));
        assert!(!first_time(&seen, "cert a skipped for coordinator; unbound"));
        // Another sender or another fallback is another warning.
        assert!(first_time(&seen, "cert a skipped for avatar; unbound"));
        assert!(first_time(&seen, "cert a skipped for coordinator; key"));
    }

    #[test]
    fn a_certificate_with_trailing_content_is_refused() {
        let _guard = crate::env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let _env = did_env();
        let dir = tempfile::tempdir().unwrap();
        let (path, _) = write_certificate(
            dir.path(),
            "avatar",
            now_unix() + 3600,
            "\n# issued by shadi#354\n",
        );

        let err = Choice::of(Some(&path), None, "avatar", now_unix()).unwrap_err();
        assert!(err.contains("content after its signature line"), "{err}");
    }

    #[test]
    fn a_missing_key_names_its_path() {
        let err = human_did(Path::new("/nonexistent/human_ed25519")).unwrap_err();
        assert!(err.contains("/nonexistent/human_ed25519"), "{err}");
    }
}
