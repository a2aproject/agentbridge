// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

//! Native SLIM helpers and the A2A-over-SLIMRPC surface.
//!
//! These moved here from `shadictl`, which keeps only sandboxing after the
//! split (agntcy/shadi#649). `shadictl slim create-group` did not come with
//! them: it hands off into shadictl's interactive shell, which stays there.

use clap::Subcommand;
use std::path::PathBuf;

pub mod a2a;
pub mod controller;
pub mod group;
pub mod node;

#[derive(clap::Args, Clone, Debug)]
pub struct SlimControllerConnectArgs {
    /// Controller endpoint to connect to (host:port) — the node's controller
    /// server, not its data-plane endpoint.
    #[arg(long, value_name = "ENDPOINT")]
    pub endpoint: String,

    /// Connection to create: <link_id>@<target-endpoint>. Repeatable.
    #[arg(long = "create-connection", value_name = "LINK_ID@ENDPOINT")]
    pub create_connection: Vec<String>,

    /// Link id of a connection to delete. Repeatable.
    #[arg(long = "delete-connection", value_name = "LINK_ID")]
    pub delete_connection: Vec<String>,

    /// Route (subscription) to set: <name>@<link_id>, name as org/ns/agent or
    /// org/ns/agent/id (id: an integer, a UUID, or NULL_COMPONENT). Repeatable.
    #[arg(long = "set-route", value_name = "NAME@LINK_ID")]
    pub set_route: Vec<String>,

    /// Route to delete: <name>@<link_id> (same name format as --set-route). Repeatable.
    #[arg(long = "delete-route", value_name = "NAME@LINK_ID")]
    pub delete_route: Vec<String>,

    #[arg(long, default_value_t = 10)]
    pub timeout_seconds: u64,
}

#[derive(clap::Args, Clone, Debug)]
pub struct SlimControllerListArgs {
    #[arg(long, value_name = "ENDPOINT")]
    pub endpoint: String,

    #[arg(long, default_value_t = 10)]
    pub timeout_seconds: u64,
}

#[derive(clap::Args, Clone, Debug)]
pub struct SlimA2AEchoPeerArgs {
    #[arg(long, env = "SLIM_ENDPOINT", value_name = "ENDPOINT")]
    pub endpoint: Option<String>,

    #[arg(long, env = "SHADI_AGENT_ID", default_value = "secops-a")]
    pub agent_id: String,

    #[arg(long, default_value_t = 20)]
    pub listen_timeout_seconds: u64,

    #[arg(long)]
    pub ready_file: Option<PathBuf>,

    #[arg(long, default_value_t = false)]
    pub start_local_node: bool,
}

#[derive(clap::Args, Clone, Debug)]
pub struct SlimA2ASendArgs {
    #[arg(long, env = "SLIM_ENDPOINT", value_name = "ENDPOINT")]
    pub endpoint: Option<String>,

    #[arg(long, env = "SHADI_AGENT_ID", default_value = "avatar")]
    pub agent_id: String,

    #[arg(long, default_value = "secops-a")]
    pub peer_agent_id: String,

    #[arg(long)]
    pub destination: Option<String>,

    #[arg(long, default_value = "hello from SHADI A2A")]
    pub message: String,

    #[arg(long, default_value_t = false)]
    pub stream: bool,

    #[arg(long, default_value_t = 20)]
    pub timeout_seconds: u64,

    #[arg(long, default_value = "shadictl-a2a-session")]
    pub session_id: String,
}

#[derive(clap::Args, Clone, Debug)]
pub struct SlimA2ACollaborateArgs {
    #[arg(long, env = "SLIM_ENDPOINT", value_name = "ENDPOINT")]
    pub endpoint: Option<String>,

    #[arg(long, env = "SHADI_AGENT_ID", default_value = "avatar")]
    pub agent_id: String,

    /// Comma-separated agent ids of the other group members.
    #[arg(long, value_name = "ID1,ID2,...")]
    pub peer_agent_ids: String,

    #[arg(long, default_value = "hello from SHADI A2A")]
    pub message: String,

    #[arg(long, default_value_t = 20)]
    pub timeout_seconds: u64,
}

#[derive(clap::Args, Clone, Debug)]
pub struct SlimGroupArgs {
    /// Channel to create and moderate, e.g. agntcy/agentbridge/my-room.
    #[arg(long, value_name = "CHANNEL")]
    pub channel: String,

    /// Member source spec, repeatable: skill:<skill> (DIR records) |
    /// running:<skill> (running agents, through the dir-runtime at --runtime)
    /// | did:<did> | explicit:<name>=<did>[@<endpoint>]. Resolved DIDs form
    /// this group's trust set, and every candidate is invited at the listener
    /// its DID implies — not at its own name, which is what --invite is for.
    /// shadictl's create-group only built the trust set and left inviting to
    /// the shell; without a shell there is nothing to leave it to.
    #[arg(long = "members", value_name = "SPEC")]
    pub members: Vec<String>,

    /// Agent Directory server address (used by skill:/did: member specs).
    #[arg(long, default_value = "prod.gateway.ads.outshift.io:443")]
    pub dir_server: String,

    /// dir-runtime address for running: member specs (a local `dirctl daemon`).
    #[arg(long, default_value = agentbridge::member_source::DEFAULT_RUNTIME_ADDR)]
    pub runtime: String,

    /// GitHub token for DIR authentication (or set DIRECTORY_CLIENT_GITHUB_TOKEN).
    #[arg(long)]
    pub gh_token: Option<String>,

    /// Max results per resolved skill:/did:/running: member source.
    #[arg(long, default_value_t = 20)]
    pub limit: usize,

    /// SLIM name to invite literally, repeatable, e.g.
    /// agntcy/agentbridge/claude-code. Use this for a peer that joined with
    /// `slim join`: it registers under its own name, while a --members
    /// candidate is addressed at the listener its DID implies.
    #[arg(long = "invite", value_name = "SLIM_NAME")]
    pub invite: Vec<String>,
}

#[derive(clap::Args, Clone, Debug)]
pub struct SlimJoinArgs {
    /// Channel to join, e.g. agntcy/agentbridge/my-room.
    #[arg(long, value_name = "CHANNEL")]
    pub channel: String,

    /// How long to wait for the moderator's invitation before giving up.
    /// Without it, waits indefinitely.
    #[arg(long, value_name = "SECONDS")]
    pub timeout_seconds: Option<u64>,
}

#[derive(Subcommand, Debug)]
pub enum SlimCmd {
    /// Run a native SLIM node in the foreground with SHADI's mTLS defaults.
    #[command(name = "start-node")]
    StartNode,
    /// Serve one task-backed A2A request over SLIMRPC.
    #[command(name = "a2a-echo-peer")]
    A2AEchoPeer(SlimA2AEchoPeerArgs),
    /// Send a unary or streaming A2A request over SLIMRPC.
    #[command(name = "a2a-send")]
    A2ASend(SlimA2ASendArgs),
    /// Collaborate with a group of A2A peers over SLIMRPC.
    #[command(name = "a2a-collaborate")]
    A2ACollaborate(SlimA2ACollaborateArgs),
    /// Create a channel, invite its members, and stay attached as moderator.
    #[command(name = "group")]
    Group(SlimGroupArgs),
    /// Join a channel and wait for the moderator's invitation.
    #[command(name = "join")]
    Join(SlimJoinArgs),
    /// Print this agent's SLIM name, role and DID.
    #[command(name = "whoami")]
    Whoami,
    /// Drive a SLIM node's controller API.
    #[command(subcommand, name = "controller")]
    Controller(ControllerCmd),
}

#[derive(Subcommand, Debug)]
pub enum ControllerCmd {
    /// Create connections and routes on a running node.
    Connect(SlimControllerConnectArgs),
    /// List the routes a node currently holds.
    #[command(name = "list-routes")]
    ListRoutes(SlimControllerListArgs),
    /// List the connections a node currently holds.
    #[command(name = "list-connections")]
    ListConnections(SlimControllerListArgs),
}

/// The lifted modules report `String` errors, as they did in shadictl; the
/// rest of this CLI uses `anyhow`, so convert at the boundary.
pub fn run(command: SlimCmd) -> anyhow::Result<()> {
    let result = match command {
        SlimCmd::StartNode => node::run_foreground_node(),
        SlimCmd::Group(args) => group::run_slim_group(args),
        SlimCmd::Join(args) => group::run_slim_join(args),
        SlimCmd::Whoami => group::run_slim_whoami(),
        SlimCmd::A2AEchoPeer(args) => a2a::run_a2a_echo_peer(args),
        SlimCmd::A2ASend(args) => a2a::run_a2a_send(args),
        SlimCmd::A2ACollaborate(args) => a2a::run_a2a_collaborate(args),
        SlimCmd::Controller(ControllerCmd::Connect(args)) => {
            controller::run_controller_connect(args)
        }
        SlimCmd::Controller(ControllerCmd::ListRoutes(args)) => {
            controller::run_controller_list_routes(args)
        }
        SlimCmd::Controller(ControllerCmd::ListConnections(args)) => {
            controller::run_controller_list_connections(args)
        }
    };
    result.map_err(|err| anyhow::anyhow!("{err}"))
}


/// The secret store these commands read the SLIM shared secret from.
#[cfg(not(test))]
pub(crate) fn open_default_store() -> Box<dyn polis_secrets::SecretStore> {
    polis_secrets::default_store()
}

#[cfg(test)]
pub(crate) fn open_default_store() -> Box<dyn polis_secrets::SecretStore> {
    Box::new(test_store::Fake)
}

/// `InvalidInput` already says the key is absent, so repeating it adds noise.
fn lookup_failure(message: String, err: &polis_secrets::SecretError) -> String {
    match err {
        polis_secrets::SecretError::InvalidInput => message,
        err => format!("{message}: {err}"),
    }
}

/// These commands read process-wide environment variables, so their tests
/// serialise on one lock rather than racing each other.
#[cfg(test)]
pub(crate) fn lock_test_env() -> std::sync::MutexGuard<'static, ()> {
    test_store::env_lock()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
pub(crate) fn test_store_put(key: &str, secret: &[u8]) {
    test_store::map()
        .lock()
        .expect("test store")
        .insert(key.to_string(), secret.to_vec());
}

#[cfg(test)]
pub(crate) fn test_store_fail_get(key: &str, err: fn() -> polis_secrets::SecretError) {
    test_store::get_failures()
        .lock()
        .expect("test store")
        .insert(key.to_string(), err);
}

#[cfg(test)]
mod test_store {
    use polis_secrets::{SecretError, SecretResult, SecretStore};
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    type GetFailures = HashMap<String, fn() -> SecretError>;

    pub(super) fn map() -> &'static Mutex<HashMap<String, Vec<u8>>> {
        static MAP: OnceLock<Mutex<HashMap<String, Vec<u8>>>> = OnceLock::new();
        MAP.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub(super) fn get_failures() -> &'static Mutex<GetFailures> {
        static FAILURES: OnceLock<Mutex<GetFailures>> = OnceLock::new();
        FAILURES.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub(super) fn env_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    pub(super) struct Fake;

    impl SecretStore for Fake {
        fn put(&self, key: &str, secret: &[u8]) -> SecretResult<()> {
            map()
                .lock()
                .map_err(|_| SecretError::StorageFailure)?
                .insert(key.to_string(), secret.to_vec());
            Ok(())
        }

        fn get(&self, key: &str) -> SecretResult<polis_secrets::memory::SecretBytes> {
            if let Some(make_err) = get_failures()
                .lock()
                .map_err(|_| SecretError::StorageFailure)?
                .get(key)
            {
                return Err(make_err());
            }
            let guard = map().lock().map_err(|_| SecretError::StorageFailure)?;
            let value = guard.get(key).ok_or(SecretError::InvalidInput)?.clone();
            Ok(polis_secrets::memory::SecretBytes::new(value))
        }

        fn delete(&self, key: &str) -> SecretResult<()> {
            map()
                .lock()
                .map_err(|_| SecretError::StorageFailure)?
                .remove(key);
            Ok(())
        }

        fn list_keys(&self) -> SecretResult<Vec<String>> {
            Ok(map()
                .lock()
                .map_err(|_| SecretError::StorageFailure)?
                .keys()
                .cloned()
                .collect())
        }
    }
}
