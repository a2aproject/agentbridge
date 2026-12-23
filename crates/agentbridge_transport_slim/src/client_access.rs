// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! What a SLIM client presents to its node, and how it checks the node.
//!
//! Without `SLIM_AUTH_TOKEN_FILE` the connection is mTLS against the CA in
//! [`slim_tls_dir`]. With it, the token is sent as a bearer on the
//! connection, a client certificate is optional, and the node is checked
//! against the system roots unless `SLIM_TLS_CA` names a CA.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use slim_bindings::{
    CaSource, ClientAuthenticationConfig, ClientConfig, StaticJwtAuth, TlsClientConfig, TlsSource,
};

/// The bindings also reload the token file whenever it changes.
const TOKEN_REREAD: Duration = Duration::from_secs(3600);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientIdentity {
    pub pem: PathBuf,
    pub key: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientAccess {
    /// Certificate presented to the node; `None` presents none.
    pub identity: Option<ClientIdentity>,
    /// CA the node's certificate must chain to; `None` uses the system roots.
    pub ca: Option<PathBuf>,
    /// File holding a bearer token sent on the connection.
    pub token_file: Option<PathBuf>,
}

impl ClientAccess {
    pub fn mtls(pem: PathBuf, key: PathBuf, ca: PathBuf) -> Self {
        Self {
            identity: Some(ClientIdentity { pem, key }),
            ca: Some(ca),
            token_file: None,
        }
    }

    /// Reads `SLIM_AUTH_TOKEN_FILE`, `SLIM_TLS_CERT`, `SLIM_TLS_KEY` and
    /// `SLIM_TLS_CA`. Without a token, the certificate defaults to the
    /// agent's (`agent_id`, else `POLIS_AGENT_ID`) or the shared one.
    pub fn from_env(agent_id: Option<&str>) -> Result<Self, String> {
        Self::resolve(|name| std::env::var_os(name), agent_id)
    }

    fn resolve(
        var: impl Fn(&str) -> Option<OsString>,
        agent_id: Option<&str>,
    ) -> Result<Self, String> {
        let path = |name: &str| {
            var(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let identity = match (path("SLIM_TLS_CERT"), path("SLIM_TLS_KEY")) {
            (Some(pem), Some(key)) => Some(ClientIdentity { pem, key }),
            (None, None) => None,
            _ => return Err("SLIM_TLS_CERT and SLIM_TLS_KEY must be set together".to_string()),
        };
        let ca = path("SLIM_TLS_CA");

        let access = match path("SLIM_AUTH_TOKEN_FILE") {
            Some(token_file) => {
                check_token_file(&token_file)?;
                Self {
                    identity,
                    ca,
                    token_file: Some(token_file),
                }
            }
            None => {
                // Only consulted for a default, so explicit paths work without a home.
                let base = || {
                    let tmp_dir = var(crate::env::TMP_DIR.name)
                        .or_else(|| var(crate::env::TMP_DIR.legacy));
                    tls_dir(tmp_dir, std::env::home_dir())
                };
                let identity = match identity {
                    Some(identity) => identity,
                    None => {
                        let named =
                            |id: &str| Some(id.trim().to_owned()).filter(|id| !id.is_empty());
                        let agent_id = agent_id.and_then(named).or_else(|| {
                            var("POLIS_AGENT_ID")?
                                .into_string()
                                .ok()
                                .as_deref()
                                .and_then(named)
                        });
                        default_identity(&base()?, agent_id.as_deref())?
                    }
                };
                let ca = match ca {
                    Some(ca) => ca,
                    None => base()?.join("ca.crt"),
                };
                Self {
                    identity: Some(identity),
                    ca: Some(ca),
                    token_file: None,
                }
            }
        };

        if let Some(identity) = &access.identity {
            ensure_file(&identity.pem, "SLIM client certificate")?;
            ensure_file(&identity.key, "SLIM client key")?;
        }
        if let Some(ca) = &access.ca {
            ensure_file(ca, "SLIM client CA")?;
        }
        Ok(access)
    }

    pub fn tls(&self) -> TlsClientConfig {
        TlsClientConfig {
            insecure: false,
            insecure_skip_verify: false,
            source: match &self.identity {
                Some(identity) => TlsSource::File {
                    cert: identity.pem.display().to_string(),
                    key: identity.key.display().to_string(),
                },
                None => TlsSource::None,
            },
            ca_source: match &self.ca {
                Some(ca) => CaSource::File {
                    path: ca.display().to_string(),
                },
                None => CaSource::None,
            },
            include_system_ca_certs_pool: self.ca.is_none(),
            tls_version: "tls1.3".to_string(),
        }
    }

    pub fn auth(&self) -> Option<ClientAuthenticationConfig> {
        self.token_file
            .as_ref()
            .map(|file| ClientAuthenticationConfig::StaticJwt {
                config: StaticJwtAuth {
                    token_file: file.display().to_string(),
                    duration: TOKEN_REREAD,
                },
            })
    }

    /// `endpoint` without a scheme is taken as `https://`.
    ///
    /// A `unix://` socket is reached without TLS, which SLIM refuses there,
    /// and only when [`check_socket_dir`] passes.
    pub fn client_config(&self, endpoint: &str) -> Result<ClientConfig, String> {
        let mut tls = self.tls();
        if endpoint.starts_with("unix://") {
            check_socket_dir(endpoint)?;
            tls.insecure = true;
            if self.identity.is_some() || self.ca.is_some() {
                tracing::warn!(endpoint, "TLS off on unix://; client cert and CA unused");
            }
        }
        Ok(ClientConfig {
            endpoint: if endpoint.contains("://") {
                endpoint.to_string()
            } else {
                format!("https://{endpoint}")
            },
            tls,
            auth: self.auth(),
            ..ClientConfig::default()
        })
    }
}

/// The socket file of a `unix://` endpoint; `None` for any other endpoint.
pub fn socket_path(endpoint: &str) -> Option<PathBuf> {
    let path = endpoint.strip_prefix("unix://")?;
    let path = path.split(['?', '#']).next().unwrap_or(path);
    // unix:///C:/... names a drive path.
    #[cfg(windows)]
    let path = match path.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => &path[1..],
        _ => path,
    };
    Some(PathBuf::from(path))
}

fn socket_dir(socket: &Path) -> &Path {
    socket
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Refuses a `unix://` endpoint whose folder anyone but this user, the system
/// or an administrator can write to. With TLS off, whoever creates the socket
/// file receives the connection and the bearer token. On Windows an
/// AppContainer granted the folder also passes, since a sandboxed client
/// needs that grant to reach the socket.
pub fn check_socket_dir(endpoint: &str) -> Result<(), String> {
    let Some(socket) = socket_path(endpoint) else {
        return Ok(());
    };
    let dir = socket_dir(&socket);
    private_dir::check(dir).map_err(|reason| {
        format!(
            "refusing {endpoint}: its folder {} {reason}; keep the socket in a folder only you can write to",
            dir.display()
        )
    })
}

/// Creates the folder of a `unix://` endpoint, open to this user only, when it
/// is missing. An existing folder must pass [`check_socket_dir`].
pub fn prepare_socket_dir(endpoint: &str) -> Result<(), String> {
    let Some(socket) = socket_path(endpoint) else {
        return Ok(());
    };
    let dir = socket_dir(&socket);
    let created = if dir.exists() {
        Ok(())
    } else {
        dir.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| private_dir::create(dir))
            .or_else(|err| if dir.is_dir() { Ok(()) } else { Err(err) })
    };
    created
        .map_err(|err| format!("cannot create {}: {err}", dir.display()))
        .and_then(|()| check_socket_dir(endpoint))
}

#[cfg(unix)]
mod private_dir {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::path::Path;

    pub(super) fn check(dir: &Path) -> Result<(), String> {
        let meta = std::fs::metadata(dir).map_err(|err| format!("can't be read: {err}"))?;
        // SAFETY: geteuid has no preconditions.
        judge(meta.uid(), meta.mode(), unsafe { libc::geteuid() })
    }

    pub(super) fn judge(owner: u32, mode: u32, me: u32) -> Result<(), String> {
        if owner != me && owner != 0 {
            return Err(format!("is owned by uid {owner}"));
        }
        if mode & 0o022 != 0 {
            return Err("is writable by other users".to_string());
        }
        Ok(())
    }

    pub(super) fn create(dir: &Path) -> std::io::Result<()> {
        std::fs::DirBuilder::new().mode(0o700).create(dir)
    }
}

#[cfg(windows)]
mod private_dir {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{
        CloseHandle, LocalFree, ERROR_SUCCESS, GENERIC_ALL, GENERIC_WRITE, HANDLE,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        EqualSid, GetAce, GetSidIdentifierAuthority, GetSidSubAuthority, GetSidSubAuthorityCount,
        GetTokenInformation, IsWellKnownSid, TokenUser, WinBuiltinAdministratorsSid,
        WinCreatorOwnerRightsSid, WinLocalSystemSid, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL,
        DACL_SECURITY_INFORMATION, INHERIT_ONLY_ACE, OWNER_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateDirectoryW, FILE_ADD_FILE, FILE_DELETE_CHILD, WRITE_DAC, WRITE_OWNER,
    };
    use windows_sys::Win32::System::SystemServices::{
        ACCESS_ALLOWED_ACE_TYPE, ACCESS_ALLOWED_CALLBACK_ACE_TYPE,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    /// Rights that let a holder put its own socket file in the folder.
    const WRITE_RIGHTS: u32 =
        FILE_ADD_FILE | FILE_DELETE_CHILD | WRITE_DAC | WRITE_OWNER | GENERIC_WRITE | GENERIC_ALL;

    fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    /// The process token's user, held in a buffer aligned for `TOKEN_USER`.
    struct CurrentUser(Vec<u64>);

    impl CurrentUser {
        fn get() -> Result<Self, String> {
            let mut token: HANDLE = null_mut();
            if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
                return Err(format!(
                    "OpenProcessToken failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let mut len = 0u32;
            unsafe { GetTokenInformation(token, TokenUser, null_mut(), 0, &mut len) };
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            let ok = unsafe {
                GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len)
            };
            let err = std::io::Error::last_os_error();
            unsafe { CloseHandle(token) };
            if ok == 0 {
                return Err(format!("GetTokenInformation failed: {err}"));
            }
            Ok(Self(buf))
        }

        fn sid(&self) -> PSID {
            unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
        }

        fn sid_string(&self) -> std::io::Result<String> {
            let mut text = null_mut();
            if unsafe { ConvertSidToStringSidW(self.sid(), &mut text) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            let len = (0..).take_while(|&i| unsafe { *text.add(i) } != 0).count();
            let value = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
            unsafe { LocalFree(text.cast()) };
            Ok(value)
        }
    }

    fn trusted(user: PSID, sid: PSID) -> bool {
        unsafe {
            EqualSid(user, sid) != 0
                || IsWellKnownSid(sid, WinLocalSystemSid) != 0
                || IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0
                || IsWellKnownSid(sid, WinCreatorOwnerRightsSid) != 0
        }
    }

    /// One AppContainer's SID (S-1-15-2- and seven more sub-authorities), not
    /// the group of all of them (S-1-15-2-1).
    fn app_container(sid: PSID) -> bool {
        unsafe {
            (*GetSidIdentifierAuthority(sid)).Value == [0, 0, 0, 0, 0, 15]
                && *GetSidSubAuthorityCount(sid) == 8
                && *GetSidSubAuthority(sid, 0) == 2
        }
    }

    unsafe fn judge(user: PSID, owner: PSID, dacl: *const ACL) -> Result<(), String> {
        if !trusted(user, owner) {
            return Err("is owned by another user".to_string());
        }
        if dacl.is_null() {
            return Err("has no access list, so anyone can write to it".to_string());
        }
        for index in 0..u32::from((*dacl).AceCount) {
            let mut ace: *mut c_void = null_mut();
            if GetAce(dacl, index, &mut ace) == 0 {
                return Err("has an unreadable access list".to_string());
            }
            let header = &*ace.cast::<ACE_HEADER>();
            let allows = u32::from(header.AceType) == ACCESS_ALLOWED_ACE_TYPE
                || u32::from(header.AceType) == ACCESS_ALLOWED_CALLBACK_ACE_TYPE;
            if !allows || u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0 {
                continue;
            }
            // A callback ACE starts like ACCESS_ALLOWED_ACE.
            let entry = &*ace.cast::<ACCESS_ALLOWED_ACE>();
            let sid: PSID = (&entry.SidStart as *const u32).cast_mut().cast();
            if entry.Mask & WRITE_RIGHTS != 0 && !trusted(user, sid) && !app_container(sid) {
                return Err("is writable by other users".to_string());
            }
        }
        Ok(())
    }

    pub(super) fn check(dir: &Path) -> Result<(), String> {
        let user = CurrentUser::get()?;
        let mut owner: PSID = null_mut();
        let mut dacl: *mut ACL = null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        let status = unsafe {
            GetNamedSecurityInfoW(
                wide(dir.as_os_str()).as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut descriptor,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!(
                "can't be read: {}",
                std::io::Error::from_raw_os_error(status as i32)
            ));
        }
        let verdict = unsafe { judge(user.sid(), owner, dacl) };
        unsafe { LocalFree(descriptor) };
        verdict
    }

    /// Creates `dir` with a protected access list that grants only this user.
    pub(super) fn create(dir: &Path) -> std::io::Result<()> {
        let user = CurrentUser::get().map_err(std::io::Error::other)?;
        let sddl = format!("D:P(A;OICI;FA;;;{})", user.sid_string()?);
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(sddl.as_ref()).as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let ok = unsafe { CreateDirectoryW(wide(dir.as_os_str()).as_ptr(), &attributes) };
        let err = std::io::Error::last_os_error();
        unsafe { LocalFree(descriptor) };
        if ok == 0 {
            Err(err)
        } else {
            Ok(())
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod private_dir {
    use std::path::Path;

    pub(super) fn check(_dir: &Path) -> Result<(), String> {
        Err("can't be checked on this platform".to_string())
    }

    pub(super) fn create(dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir(dir)
    }
}

/// Where the local node's generated mTLS material lives:
/// `$AGENTBRIDGE_TMP_DIR/agentbridge-slim-mtls`, by default under
/// `~/.agntcy/agentbridge`.
pub fn slim_tls_dir() -> Result<PathBuf, String> {
    tls_dir(crate::env::var_os(&crate::env::TMP_DIR), std::env::home_dir())
}

/// Never the working directory or the shared temp dir: whoever controls
/// either would choose the CA the node and its clients trust.
// ponytail: one fixed per-user root beside ~/.agntcy/dir-runtime, no XDG/dirs
// crate; AGENTBRIDGE_TMP_DIR overrides it.
fn tls_dir(tmp_dir: Option<OsString>, home: Option<PathBuf>) -> Result<PathBuf, String> {
    let base = match tmp_dir.filter(|value| !value.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => home
            .filter(|home| home.is_absolute())
            .ok_or("no home directory for the SLIM mTLS material; set AGENTBRIDGE_TMP_DIR")?
            .join(".agntcy")
            .join("agentbridge"),
    };
    Ok(base.join("agentbridge-slim-mtls"))
}

fn default_identity(base: &Path, agent_id: Option<&str>) -> Result<ClientIdentity, String> {
    let mut stems = Vec::new();
    if let Some(agent_id) = agent_id {
        stems.push(format!("client-{agent_id}"));
    }
    stems.push("client".to_string());

    let candidates: Vec<ClientIdentity> = stems
        .iter()
        .map(|stem| ClientIdentity {
            pem: base.join(format!("{stem}.crt")),
            key: base.join(format!("{stem}.key")),
        })
        .collect();
    if let Some(found) = candidates
        .iter()
        .find(|c| c.pem.is_file() && c.key.is_file())
    {
        return Ok(found.clone());
    }
    let checked = candidates
        .iter()
        .map(|c| format!("{} + {}", c.pem.display(), c.key.display()))
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "no SLIM client certificate found; checked {checked}. Set POLIS_AGENT_ID or SLIM_TLS_CERT/SLIM_TLS_KEY explicitly, or SLIM_AUTH_TOKEN_FILE for a node that takes a bearer token"
    ))
}

fn ensure_file(path: &Path, label: &str) -> Result<(), String> {
    if path.is_file() {
        Ok(())
    } else {
        Err(format!("{label} not found at {}", path.display()))
    }
}

/// The bindings send the file's bytes as the header value, and panic if they
/// can't read it, so refuse what would fail later.
fn check_token_file(path: &Path) -> Result<(), String> {
    let contents = std::fs::read_to_string(path)
        .map_err(|err| format!("cannot read SLIM_AUTH_TOKEN_FILE {}: {err}", path.display()))?;
    if contents.is_empty() {
        return Err(format!("SLIM_AUTH_TOKEN_FILE {} is empty", path.display()));
    }
    if contents.chars().any(char::is_whitespace) {
        return Err(format!(
            "SLIM_AUTH_TOKEN_FILE {} must hold only the token, with no whitespace or trailing newline",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;

    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("agentbridge-client-access-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("agentbridge-slim-mtls")).expect("create dir");
            Self(path)
        }

        fn file(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, contents).expect("write file");
            path
        }

        fn tls(&self, name: &str) -> PathBuf {
            self.file(&format!("agentbridge-slim-mtls/{name}"), "pem")
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn resolve(vars: &[(&str, &Path)], agent_id: Option<&str>) -> Result<ClientAccess, String> {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|(name, value)| (name.to_string(), value.as_os_str().to_owned()))
            .collect();
        ClientAccess::resolve(|name| vars.get(name).cloned(), agent_id)
    }

    #[test]
    fn without_a_token_the_agent_certificate_and_local_ca_are_used() {
        let dir = Dir::new("agent-cert");
        let cert = dir.tls("client-avatar.crt");
        let key = dir.tls("client-avatar.key");
        dir.tls("client.crt");
        dir.tls("client.key");
        let ca = dir.tls("ca.crt");

        let access = resolve(&[("AGENTBRIDGE_TMP_DIR", &dir.0)], Some("avatar")).expect("access");

        assert_eq!(access, ClientAccess::mtls(cert, key, ca));
    }

    #[test]
    fn without_a_token_the_shared_certificate_is_the_fallback() {
        let dir = Dir::new("shared-cert");
        let cert = dir.tls("client.crt");
        let key = dir.tls("client.key");
        dir.tls("ca.crt");
        let agent = Path::new("avatar");

        let access = resolve(
            &[("AGENTBRIDGE_TMP_DIR", &dir.0), ("POLIS_AGENT_ID", agent)],
            None,
        )
        .expect("access");

        assert_eq!(access.identity, Some(ClientIdentity { pem: cert, key }));
    }

    #[test]
    fn without_a_token_a_missing_certificate_lists_the_candidates() {
        let dir = Dir::new("no-cert");
        let agent = Path::new("avatar");

        let err = resolve(
            &[("AGENTBRIDGE_TMP_DIR", &dir.0), ("POLIS_AGENT_ID", agent)],
            None,
        )
        .expect_err("no certificate");

        assert!(err.contains("no SLIM client certificate found"), "{err}");
        assert!(err.contains("client-avatar.crt"), "{err}");
        assert!(err.contains("SLIM_AUTH_TOKEN_FILE"), "{err}");
    }

    #[test]
    fn explicit_certificate_and_ca_override_the_defaults() {
        let dir = Dir::new("explicit");
        let cert = dir.file("my.crt", "pem");
        let key = dir.file("my.key", "pem");
        let ca = dir.file("my-ca.crt", "pem");

        let access = resolve(
            &[
                ("AGENTBRIDGE_TMP_DIR", &dir.0),
                ("SLIM_TLS_CERT", &cert),
                ("SLIM_TLS_KEY", &key),
                ("SLIM_TLS_CA", &ca),
            ],
            Some("avatar"),
        )
        .expect("access");

        assert_eq!(access, ClientAccess::mtls(cert, key, ca));
    }

    #[test]
    fn a_certificate_without_its_key_is_refused() {
        let dir = Dir::new("half-pair");
        let cert = dir.file("my.crt", "pem");

        for var in ["SLIM_TLS_CERT", "SLIM_TLS_KEY"] {
            let err = resolve(&[(var, &cert)], None).expect_err("half pair");
            assert!(err.contains("must be set together"), "{err}");
        }
    }

    #[test]
    fn a_missing_ca_is_reported() {
        let dir = Dir::new("no-ca");
        dir.tls("client.crt");
        dir.tls("client.key");

        let err = resolve(&[("AGENTBRIDGE_TMP_DIR", &dir.0)], None).expect_err("no CA");

        assert!(err.contains("SLIM client CA not found"), "{err}");
    }

    #[test]
    fn a_token_alone_uses_system_roots_and_no_certificate() {
        let dir = Dir::new("token-only");
        dir.tls("client.crt");
        dir.tls("client.key");
        dir.tls("ca.crt");
        let token = dir.file("token", "header.payload.sig");

        let access = resolve(
            &[("AGENTBRIDGE_TMP_DIR", &dir.0), ("SLIM_AUTH_TOKEN_FILE", &token)],
            Some("avatar"),
        )
        .expect("access");

        assert_eq!(
            access,
            ClientAccess {
                identity: None,
                ca: None,
                token_file: Some(token.clone()),
            }
        );
        let config = access.client_config("node.example:443").expect("config");
        assert_eq!(config.endpoint, "https://node.example:443");
        assert!(matches!(config.tls.source, TlsSource::None));
        assert!(matches!(config.tls.ca_source, CaSource::None));
        assert!(config.tls.include_system_ca_certs_pool);
        match config.auth {
            Some(ClientAuthenticationConfig::StaticJwt { config }) => {
                assert_eq!(config.token_file, token.display().to_string());
            }
            other => panic!("expected a static bearer token, got {other:?}"),
        }
    }

    #[test]
    fn a_token_keeps_an_explicit_certificate_and_ca() {
        let dir = Dir::new("token-mtls");
        let cert = dir.file("my.crt", "pem");
        let key = dir.file("my.key", "pem");
        let ca = dir.file("my-ca.crt", "pem");
        let token = dir.file("token", "header.payload.sig");

        let access = resolve(
            &[
                ("SLIM_AUTH_TOKEN_FILE", &token),
                ("SLIM_TLS_CERT", &cert),
                ("SLIM_TLS_KEY", &key),
                ("SLIM_TLS_CA", &ca),
            ],
            None,
        )
        .expect("access");

        assert_eq!(access.identity, Some(ClientIdentity { pem: cert, key }));
        assert_eq!(access.ca, Some(ca));
        assert!(!access.tls().include_system_ca_certs_pool);
    }

    #[test]
    fn an_unusable_token_file_is_refused() {
        let dir = Dir::new("bad-token");
        let missing = dir.0.join("missing");
        let empty = dir.file("empty", "");
        let newline = dir.file("newline", "header.payload.sig\n");

        let err = resolve(&[("SLIM_AUTH_TOKEN_FILE", &missing)], None).expect_err("missing");
        assert!(err.contains("cannot read SLIM_AUTH_TOKEN_FILE"), "{err}");
        let err = resolve(&[("SLIM_AUTH_TOKEN_FILE", &empty)], None).expect_err("empty");
        assert!(err.contains("is empty"), "{err}");
        let err = resolve(&[("SLIM_AUTH_TOKEN_FILE", &newline)], None).expect_err("newline");
        assert!(err.contains("trailing newline"), "{err}");
    }

    #[test]
    fn empty_variables_count_as_unset() {
        let dir = Dir::new("empty-vars");
        dir.tls("client.crt");
        dir.tls("client.key");
        dir.tls("ca.crt");
        let empty = Path::new("");

        let access = resolve(
            &[
                ("AGENTBRIDGE_TMP_DIR", &dir.0),
                ("SLIM_AUTH_TOKEN_FILE", empty),
                ("SLIM_TLS_CA", empty),
            ],
            None,
        )
        .expect("access");

        assert_eq!(access.token_file, None);
        assert_eq!(access.ca, Some(dir.0.join("agentbridge-slim-mtls/ca.crt")));
    }

    #[test]
    fn a_unix_socket_is_reached_without_tls_but_keeps_the_token() {
        let access = ClientAccess {
            identity: None,
            ca: None,
            token_file: Some("/token".into()),
        };

        let dir = Dir::new("unix-token");
        let endpoint = format!("unix://{}", dir.0.join("relay.sock").display());

        let config = access.client_config(&endpoint).expect("config");

        assert_eq!(config.endpoint, endpoint);
        assert!(config.tls.insecure);
        assert!(config.auth.is_some());
    }

    #[test]
    fn a_unix_socket_drops_tls_even_with_mtls_material() {
        let access = ClientAccess::mtls("/c".into(), "/k".into(), "/a".into());
        let dir = Dir::new("unix-mtls");
        let endpoint = format!("unix://{}", dir.0.join("relay.sock").display());

        assert!(access.client_config(&endpoint).expect("config").tls.insecure);
    }

    #[cfg(unix)]
    #[test]
    fn a_socket_in_a_folder_others_can_write_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Dir::new("unix-shared");
        fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o777)).expect("chmod");
        let endpoint = format!("unix://{}", dir.0.join("relay.sock").display());

        let err = ClientAccess::mtls("/c".into(), "/k".into(), "/a".into())
            .client_config(&endpoint)
            .expect_err("shared folder");

        assert!(err.contains("writable by other users"), "{err}");
    }

    #[test]
    fn only_unix_endpoints_have_a_socket_folder() {
        assert_eq!(socket_path("node.example:443"), None);
        assert!(check_socket_dir("node.example:443").is_ok());
        assert!(prepare_socket_dir("node.example:443").is_ok());
    }

    #[test]
    fn a_socket_folder_that_cannot_be_made_is_reported() {
        let dir = Dir::new("unix-blocked");
        let file = dir.file("taken", "");
        let endpoint = format!("unix://{}", file.join("relay").join("relay.sock").display());

        let err = prepare_socket_dir(&endpoint).expect_err("parent is a file");
        assert!(err.contains("cannot create"), "{err}");
        let err = check_socket_dir(&endpoint).expect_err("no folder");
        assert!(err.contains("can't be read"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn a_socket_folder_owned_by_another_user_is_refused() {
        assert!(private_dir::judge(1000, 0o700, 1000).is_ok());
        assert!(private_dir::judge(0, 0o755, 1000).is_ok());
        let err = private_dir::judge(1001, 0o700, 1000).expect_err("other owner");
        assert!(err.contains("owned by uid 1001"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn a_missing_socket_folder_is_created_for_this_user_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Dir::new("unix-create");
        let socket_dir = dir.0.join("relay");

        let endpoint = format!("unix://{}", socket_dir.join("relay.sock").display());
        prepare_socket_dir(&endpoint).expect("prepare");
        prepare_socket_dir(&endpoint).expect("prepare again");

        let mode = fs::metadata(&socket_dir).expect("created").permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn other_endpoints_keep_tls_on() {
        let access = ClientAccess::mtls("/c".into(), "/k".into(), "/a".into());

        for endpoint in ["node.example:443", "https://node.example:443"] {
            assert!(!access.client_config(endpoint).expect("config").tls.insecure, "{endpoint}");
        }
    }

    #[test]
    fn mtls_config_embeds_the_paths_and_no_auth() {
        let access = ClientAccess::mtls("/c".into(), "/k".into(), "/a".into());

        let config = access.client_config("https://node:1").expect("config");

        assert_eq!(config.endpoint, "https://node:1");
        assert_eq!(config.tls.tls_version, "tls1.3");
        assert!(!config.tls.insecure && !config.tls.insecure_skip_verify);
        assert!(!config.tls.include_system_ca_certs_pool);
        match config.tls.source {
            TlsSource::File { cert, key } => {
                assert_eq!((cert.as_str(), key.as_str()), ("/c", "/k"))
            }
            other => panic!("unexpected TLS source: {other:?}"),
        }
        match config.tls.ca_source {
            CaSource::File { path } => assert_eq!(path, "/a"),
            other => panic!("unexpected CA source: {other:?}"),
        }
        assert!(config.auth.is_none());
    }

    #[test]
    fn the_legacy_tmp_dir_name_is_read() {
        let dir = Dir::new("legacy-tmp");
        let ca = dir.tls("ca.crt");
        dir.tls("client.crt");
        dir.tls("client.key");

        let access = resolve(&[("SHADI_TMP_DIR", &dir.0)], None).expect("access");

        assert_eq!(access.ca, Some(ca));
    }

    #[test]
    fn the_new_tmp_dir_name_wins_over_the_legacy_one() {
        let new = Dir::new("tmp-new");
        let old = Dir::new("tmp-old");
        for dir in [&new, &old] {
            dir.tls("ca.crt");
            dir.tls("client.crt");
            dir.tls("client.key");
        }

        let access = resolve(
            &[("AGENTBRIDGE_TMP_DIR", &new.0), ("SHADI_TMP_DIR", &old.0)],
            None,
        )
        .expect("access");

        assert_eq!(access.ca, Some(new.0.join("agentbridge-slim-mtls/ca.crt")));
    }

    #[test]
    fn tls_dir_is_under_the_tmp_dir_else_a_per_user_dir() {
        let root = std::env::temp_dir();
        let home = root.join("home");
        let per_user = home
            .join(".agntcy")
            .join("agentbridge")
            .join("agentbridge-slim-mtls");

        assert_eq!(
            tls_dir(Some(root.clone().into_os_string()), Some(home.clone())),
            Ok(root.join("agentbridge-slim-mtls"))
        );
        assert_eq!(tls_dir(None, Some(home.clone())), Ok(per_user.clone()));
        assert_eq!(tls_dir(Some("".into()), Some(home)), Ok(per_user));

        let err = tls_dir(None, None).expect_err("no home");
        assert!(err.contains("AGENTBRIDGE_TMP_DIR"), "{err}");
        assert!(tls_dir(None, Some(PathBuf::from("home"))).is_err());
    }
}
