// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::Layer;

mod commands;

#[derive(Parser)]
#[command(
    name = "agentbridge",
    about = "Interconnect CLI coding agents (Claude Code, Copilot, Codex, …) \
             via A2A (SLIMRPC, gRPC, JSON-RPC, or HTTP+JSON) with autonomous coordination."
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

// Parsed once per process; boxing the large `Register` variant would buy nothing.
#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
enum Cmd {
    /// Register and start a CLI tool adapter.
    Register {
        /// Tool type: generic-stdio or a bundled profile id
        /// (claude-code, copilot, codex, cursor-agent, goose, opencode).
        #[arg(long)]
        tool: String,

        /// The agent's name: its card's and announced workload's name, its SLIM
        /// name (agntcy/agentbridge/<NAME>-a2a), the name `delegate --to` reaches it
        /// by, and, with POLIS_HUMAN_SEED, its DID, so each name is its own
        /// identity. ASCII letters, digits, '-' and '_', at most 64. Defaults to
        /// `<record name>-<tool>` with --record, else to --tool. With --protocol
        /// concord it is the agent's id in the group.
        #[arg(long, value_name = "NAME")]
        name: Option<String>,

        /// Subprocess command (required for generic-stdio).
        #[arg(long)]
        command: Option<String>,

        /// Extra arguments forwarded to the subprocess.
        #[arg(long = "arg", value_name = "ARG")]
        args: Vec<String>,

        /// Retired: fails with a pointer to `--dir-announce`.
        #[arg(long, hide = true)]
        dir_publish: bool,

        /// Retired with `--dir-publish`; kept so the old command reaches that pointer.
        #[arg(long, hide = true)]
        dir_server: Option<String>,

        /// Retired with `--dir-publish`; kept so the old command reaches that pointer.
        #[arg(long, hide = true)]
        gh_token: Option<String>,

        /// Start a SLIM A2A listener so remote callers can reach this adapter.
        /// Authenticates via DID/keys (POLIS_AUTH=did, POLIS_HUMAN_SEED,
        /// SLIM_MEMBER_DIDS) — shared secrets are not supported.
        #[arg(long, env = "SLIM_ENDPOINT")]
        slim_endpoint: Option<String>,

        /// SLIM node to advertise in the card and the announced descriptor,
        /// when callers reach this agent at a different address from the one
        /// it attaches to (a published container port, an ingress hostname).
        /// Must carry a port. Defaults to `--slim-endpoint` and never changes
        /// it: the listener still attaches where that says.
        #[arg(long, value_name = "ADDR", value_parser = parse_slim_advertise)]
        slim_advertise: Option<String>,

        /// Start an official A2A unicast listener (`host:port`). Loopback may
        /// be plaintext HTTP; any other bind requires A2A_TLS_CERT / A2A_TLS_KEY
        /// (TLS 1.3). Does not use SLIM_TLS_*. One binding per listen.
        #[arg(long)]
        a2a_listen: Option<String>,

        /// Official A2A binding for `--a2a-listen`: grpc, jsonrpc, or http+json.
        #[arg(long, default_value = "grpc", value_parser = agentbridge_a2a::A2ABinding::parse_unicast)]
        a2a_binding: agentbridge_a2a::A2ABinding,

        /// Admission policy file; a caller must present a credential it accepts.
        #[arg(long, env = "AGENTBRIDGE_ADMISSION_POLICY")]
        admission_policy: Option<PathBuf>,

        /// Print the full text of every A2A request/response instead of a
        /// truncated one-line preview.
        #[arg(long)]
        verbose: bool,

        /// OASF skill the agent offers, by name (repeatable), advertised in the
        /// card's OASF discovery extension and checked against the OASF schema
        /// version below. Nothing is advertised by default: an agent without a
        /// skill has no discovery extension and isn't found by skill.
        #[arg(long = "skill", value_name = "OASF_SKILL")]
        skills: Vec<String>,

        /// OASF domain the agent applies to, by name (repeatable).
        #[arg(long = "domain", value_name = "OASF_DOMAIN")]
        domains: Vec<String>,

        /// The agent's version (semantic version, e.g. 1.2.0), shown in its card.
        /// Defaults to agentbridge's.
        #[arg(long = "version", value_name = "VERSION", value_parser = parse_semver)]
        agent_version: Option<String>,

        /// URL to advertise in the card for `--a2a-listen`, when clients reach
        /// the listener at another address (e.g. a published container port).
        /// Defaults to the listen address: http on loopback, https elsewhere.
        /// Needs `--a2a-listen`; `--dir-announce` of a wildcard address needs it.
        #[arg(long, value_name = "URL", value_parser = parse_http_url)]
        advertise_url: Option<String>,

        /// OASF schema the skills and domains come from: the card names it
        /// (`<url>/<version>/objects/discovery`), and its server checks them
        /// once at startup (plain http only on loopback). Consumers such as
        /// dir-runtime read the extension only for schema servers they accept,
        /// so a private schema is found only where it is accepted. To test
        /// offline, use --skip-oasf-validation rather than a local copy of the
        /// public schema; in a sandbox that blocks the network it also keeps the
        /// server off the allow-list.
        #[arg(long, env = "OASF_SCHEMA_URL", default_value = commands::card::DEFAULT_OASF_SCHEMA_URL,
              value_parser = parse_validator_url)]
        oasf_schema_url: String,

        /// OASF schema version to validate against and advertise.
        #[arg(long, env = "OASF_SCHEMA_VERSION", default_value = commands::card::DEFAULT_OASF_SCHEMA_VERSION)]
        oasf_schema_version: String,

        /// Advertise skills and domains without checking them against the OASF server.
        #[arg(long)]
        skip_oasf_validation: bool,

        /// Announce this agent to runtime discovery (dir-runtime) while it runs:
        /// write a process descriptor once the listeners are up, and delete it
        /// on Ctrl-C or SIGTERM. Needs --slim-endpoint or --a2a-listen. What it
        /// says (DID, locators, source record) is a claim nothing checks yet,
        /// and the sandbox's `--write` on the descriptor directory is inherited
        /// by the harness, which could rewrite any agent's descriptor.
        #[arg(long)]
        dir_announce: bool,

        /// dir-runtime's descriptor directory (used with --dir-announce); the
        /// same variable dir-runtime reads.
        #[arg(long, env = "DISCOVERY_RUNTIME_PROCESS_DIR", default_value = commands::announce::DEFAULT_WORKLOADS_DIR)]
        dir_announce_dir: String,

        /// Address for an HTTP listener serving only the agent card at
        /// /.well-known/agent-card.json, so runtime discovery can read it. With
        /// --dir-announce and a SLIM or gRPC binding, a free loopback port is used
        /// when unset (in a sandbox that blocks the network, set one and allow it). Set it
        /// to publish the card from a container (e.g. 0.0.0.0:8081) labelled
        /// `org.agntcy/discover=true` and `org.agntcy/agent-type=a2a`; it works
        /// without --dir-announce too, but needs --slim-endpoint or --a2a-listen.
        #[arg(long)]
        card_listen: Option<String>,

        /// CID of the OASF record the agent was built from, put on the announced
        /// workload as org.agntcy/agent-record. Defaults to the --record CID.
        /// Unchecked: any agent can name any record, including another agent's
        /// verified one.
        #[arg(long, value_name = "CID")]
        source_record: Option<String>,

        /// Don't put the --record CID on the announced workload.
        #[arg(long, conflicts_with = "source_record")]
        no_source_record: bool,

        /// Run an agent skill from a DIR record (CID or name[:version][@digest]):
        /// pull it from --record-server and give its agent skills to the harness,
        /// which starts without the host user's own configuration. Needs a
        /// profile with `isolation` and `provision.skills`. The record's skills
        /// and domains are advertised next to --skill / --domain.
        #[arg(long, value_name = "REF")]
        record: Option<String>,

        /// DIR node holding the --record (e.g. a local `dirctl daemon`).
        #[arg(long, value_name = "ADDR", default_value = commands::record::DEFAULT_RECORD_SERVER)]
        record_server: String,

        /// OIDC issuer the --record's signature must come from, exactly
        /// (`dirctl verify --oidc-issuer`). With --record-oidc-subject, a record
        /// not signed by that identity doesn't run; without them a valid
        /// signature is reported as unchecked.
        #[arg(long, value_name = "ISSUER", requires = "record_oidc_subject")]
        record_oidc_issuer: Option<String>,

        /// OIDC subject the --record's signature must come from, exactly
        /// (`dirctl verify --oidc-subject`).
        #[arg(long, value_name = "SUBJECT", requires = "record_oidc_issuer")]
        record_oidc_subject: Option<String>,

        /// Run a protocol. `concord`: take part in a group instead of serving
        /// prompts, negotiating one outcome with the other members over A2A
        /// Collaborate, with this tool as the model. Needs --slim-endpoint and
        /// --peer-agent-ids, and a build with the `concord` feature.
        /// `accord`: serve prompts as an ACCORD specialist, answering the
        /// requests of an initiator as the protocol's guidance says and any
        /// other prompt as usual. Needs --slim-endpoint, and a build with the
        /// `accord` feature. `both`: be an ACCORD specialist and a CONCORD
        /// member, in one process that ends when the CONCORD run does; needs
        /// both sets of flags and both features.
        #[arg(
            long,
            value_enum,
            requires_ifs([("concord", "peer_agent_ids"), ("both", "peer_agent_ids")]),
            conflicts_with_all = [
                "slim_advertise", "a2a_listen", "a2a_binding", "admission_policy",
                "dir_publish", "dir_announce", "card_listen", "record", "source_record",
                "no_source_record", "skills", "domains", "agent_version", "advertise_url",
                "skip_oasf_validation",
            ]
        )]
        protocol: Option<commands::protocol::Protocol>,

        /// Agent ids of the other members of the group, the coordinator
        /// included (with --protocol concord or both).
        #[arg(
            long,
            value_delimiter = ',',
            value_name = "ID1,ID2,...",
            requires = "protocol"
        )]
        peer_agent_ids: Vec<String>,
    },

    /// List running agents (on this machine or in dir-runtime).
    List {
        /// List listeners started by `register --slim-endpoint` / `--a2a-listen` on this host.
        #[arg(long)]
        local: bool,

        /// Only agents with this OASF skill (repeatable: any of them). Applies
        /// to running agents runtime discovery reports; listeners that aren't
        /// announced carry no skills, so they are left out.
        #[arg(long = "skill", value_name = "OASF_SKILL", conflicts_with = "local")]
        skills: Vec<String>,

        /// dir-runtime to ask for running agents (repeatable), e.g. a local
        /// `dirctl daemon`. An unreachable one is reported and skipped.
        #[arg(long = "runtime", value_name = "ADDR", default_value = "localhost:8888", conflicts_with = "local")]
        runtimes: Vec<String>,
    },

    /// Hand off context from one CLI tool to another.
    ///
    /// `--from` / `--to` accept the same specs as `coordinate`
    /// (`claude-code`, `copilot`, `codex`, `cursor-agent`, `goose`,
    /// `opencode`, `generic-stdio:<cmd>`, `slim:<id>`). A bare command still opens
    /// GenericStdio. The snapshot is an LLM session summary this cycle,
    /// not a true session export.
    Handoff {
        /// Source spec (native tool, generic-stdio:<cmd>, slim:<id>, or a command).
        #[arg(long)]
        from: String,

        /// Destination spec (same forms as --from).
        #[arg(long)]
        to: String,

        /// Save the captured ContextPacket to this path.
        #[arg(long)]
        save: Option<String>,

        /// Load a saved ContextPacket instead of snapshotting a live source.
        #[arg(long, value_name = "FILE")]
        from_file: Option<String>,

        /// SLIM node endpoint used for slim:<id> specs.
        #[arg(long, env = "SLIM_ENDPOINT", default_value = "127.0.0.1:47357")]
        slim_endpoint: String,
    },

    /// Delegate a single task to a remote agentbridge adapter over A2A/SLIM.
    Delegate {
        /// Prompt or task description to send.
        prompt: String,

        /// Agent DID (`did:key:…`) or local alias from `list --local`.
        /// The DID is the portable name; URLs are locators and can change.
        #[arg(long)]
        to: String,

        /// Your local agent ID (registered with the SLIM node).
        #[arg(long, env = "POLIS_AGENT_ID", default_value = "avatar")]
        agent_id: String,

        /// SLIM node endpoint.
        #[arg(long, env = "SLIM_ENDPOINT", default_value = "127.0.0.1:47357")]
        endpoint: String,

        /// Locator override (`grpc://host:port`, `jsonrpc://host:port`,
        /// `http+json://host:port`, or a bare `http(s)://` URL). Does not
        /// identify the peer — pass `--to did:key:…` as the name.
        #[arg(long)]
        a2a_url: Option<String>,

        /// Binding for a bare `--a2a-url http://…` (ignored when the URL
        /// already has a locator scheme). Default is grpc.
        #[arg(long, value_parser = agentbridge_a2a::A2ABinding::parse_unicast)]
        a2a_binding: Option<agentbridge_a2a::A2ABinding>,

        /// dir-runtime to look `--to` up in when it isn't a listener on this
        /// host (agents announced with `register --dir-announce`).
        #[arg(long, value_name = "ADDR", default_value = "localhost:8888")]
        runtime: String,

        /// A2A context to send the task in. Tasks from you in the same
        /// context can continue one harness session on the peer. When omitted,
        /// derive a peer-specific ID from the first nonblank `IOC_SESSION_ID`,
        /// `CLAUDE_CODE_SESSION_ID`, `CODEX_THREAD_ID`, or `CODEX_SESSION_ID`.
        /// Pass an empty value to start an independent task.
        #[arg(long)]
        context_id: Option<String>,

        /// Your OpenSSH Ed25519 private key. Each task carries a short-lived
        /// binding it signs for your agent DID, which a listener that admits
        /// agents by human DID (`AGENTBRIDGE_MEMBER_HUMAN_DIDS`) requires. An
        /// encrypted key is opened with `POLIS_SSH_PASSPHRASE`. Without
        /// `--human-key` or `--binding`, `AGENTBRIDGE_HUMAN_BINDING` or
        /// `AGENTBRIDGE_HUMAN_KEY` is used.
        // Not `env =`: a flag on the command line must beat a variable left in
        // the environment, and an empty variable means unset, not an error.
        #[arg(long, value_name = "PATH")]
        human_key: Option<std::path::PathBuf>,

        /// A binding certificate issued for your agent DID elsewhere
        /// (agntcy/shadi#354), attached to each task as it is. When it names
        /// your agent it is used instead of `--human-key`, and fails the send
        /// if it has expired or doesn't verify, or names another agent.
        #[arg(long, value_name = "PATH")]
        binding: Option<std::path::PathBuf>,
    },

    /// Ask a channel's owner over A2A to let someone into the channel.
    RequestInvite {
        /// The owner's SLIM name; the request goes to `<owner>-owner`.
        #[arg(long)]
        owner: String,

        /// The channel's SLIM name, `org/namespace/channel`.
        #[arg(long)]
        channel: String,

        /// The SLIM name the invite goes to.
        #[arg(long)]
        invitee_name: String,

        /// The DID the room admits under that name.
        #[arg(long)]
        invitee_did: String,

        /// Your local agent ID, whose DID signs the request.
        #[arg(long, env = "POLIS_AGENT_ID", default_value = "avatar")]
        agent_id: String,

        /// SLIM node endpoint.
        #[arg(long, env = "SLIM_ENDPOINT", default_value = "127.0.0.1:47357")]
        endpoint: String,

        /// The owner's DID, sealed into the signed request so it cannot be
        /// redirected to a different agent. No discovery for this exists yet;
        /// the caller must already know it.
        #[arg(long)]
        owner_did: Option<String>,
    },

    /// Run autonomous multi-round coordination toward a programming goal.
    Coordinate {
        /// The goal to achieve, e.g. "implement a JSON parser in Rust".
        #[arg(long)]
        goal: String,

        /// Comma-separated agent specs.
        /// Formats: claude-code, goose, opencode, claude-code:/path, generic-stdio:<command>, slim:<agent-id>, slim:<agent-id>@<host:port>
        #[arg(long, value_delimiter = ',')]
        agents: Vec<String>,

        /// Endorsements the winning artifact needs. A round without them is
        /// repeated, and the last round takes the most endorsed artifact.
        #[arg(long, default_value = "2")]
        quorum: usize,

        /// Maximum coordination rounds before force-finalizing.
        #[arg(long, default_value = "5")]
        max_rounds: u64,

        /// Write the winning artifact to this file.
        #[arg(long)]
        output: Option<String>,

        /// Require explicit human approval before accepting the result.
        #[arg(long)]
        require_human: bool,

        /// SLIM node endpoint used for slim:<agent-id> specs (env: SLIM_ENDPOINT).
        /// Authenticates via DID/keys (POLIS_AUTH=did, POLIS_HUMAN_SEED,
        /// SLIM_MEMBER_DIDS) — shared secrets are not supported.
        #[arg(long, env = "SLIM_ENDPOINT", default_value = "127.0.0.1:47357")]
        slim_endpoint: String,

        /// Coordination pattern. Each value is a CONVERGE class.
        /// `development` (default) is propose/vote for code.
        /// `preference`, `cascade`, and `resource` use the scalar paper driver.
        #[arg(long, default_value = "development", value_parser = agentbridge_mas::PatternKind::parse_cli)]
        pattern: agentbridge_mas::PatternKind,

        /// Run ASSEMBLY first and infer the CONVERGE class from agent replies.
        #[arg(long)]
        assembly: bool,

        /// Identifier for this coordination run. Scopes the coordinator's SLIM
        /// name so concurrent runs on one node do not collide, and keys the
        /// report. Generated when omitted, except with --protocol concord: there
        /// the coordinator is `coordinator-<SESSION>` when it is given, and the
        /// members must list that id in --peer-agent-ids; without it, it is
        /// `coordinator`, and two runs on one node collide.
        #[arg(long)]
        session: Option<String>,

        /// Write a machine-readable run report to this path as JSON.
        #[arg(long)]
        report: Option<String>,

        /// dir-runtime to look `slim:<agent-id>` specs up in when they aren't
        /// listeners on this host (agents announced with
        /// `register --dir-announce`). Not used with --protocol concord.
        #[arg(long, value_name = "ADDR", default_value = agentbridge::member_source::DEFAULT_RUNTIME_ADDR)]
        runtime: String,

        /// Run a group protocol instead of the coordination patterns.
        /// `concord`: open a run that looks for one outcome every participant
        /// rates above a threshold. The goal is the problem; needs
        /// --agents (agent ids, or `slim:<id>`), --reject and --ideal, and uses no
        /// model of its own. `accord`: align the specialists on one shared model
        /// and lock its Intent Contract. The goal is the task; needs --agents
        /// (slim:<name> specs) and --key-terms, and uses no model of its own.
        /// `both`: ACCORD first, then CONCORD among the same agents with the
        /// locked contract as context; needs the flags of both, and
        /// --agents as slim:<name> specs, each the --name (or profile id) its
        /// agent was started with.
        #[arg(
            long,
            value_enum,
            conflicts_with_all = ["quorum", "max_rounds", "output", "require_human", "pattern", "assembly"]
        )]
        protocol: Option<commands::protocol::Protocol>,

        /// The terms the specialists define in ACCORD's GROUND phase, because
        /// they could read them in different senses (with --protocol accord or both).
        #[arg(
            long,
            value_delimiter = ',',
            value_name = "TERM1,TERM2,...",
            requires = "protocol"
        )]
        key_terms: Vec<String>,

        /// The worst outcome, as a state and not as a proposal (with --protocol concord or both).
        #[arg(long, requires = "protocol", required_if_eq_any([("protocol", "concord"), ("protocol", "both")]))]
        reject: Option<String>,

        /// The best outcome, as a state and not as a proposal (with --protocol concord or both).
        #[arg(long, requires = "protocol", required_if_eq_any([("protocol", "concord"), ("protocol", "both")]))]
        ideal: Option<String>,

        /// What one candidate is (with --protocol concord or both): `default` or `open`
        /// for open text (the default), a list of options (`a,b,c`) to choose
        /// among, or a JSON Schema, inline or the path of a file.
        #[arg(long, requires = "protocol")]
        schema: Option<String>,

        /// Score every participant must reach, above 0 and at most 1 (with --protocol concord or both; default 0.6).
        #[arg(long, requires = "protocol")]
        threshold: Option<String>,

        /// Repair rounds before the run settles for the best outcome found (with --protocol concord or both; default 8).
        #[arg(long, requires = "protocol", value_parser = clap::value_parser!(i64).range(0..))]
        budget: Option<i64>,

        /// Seconds a participant waits for a message it is owed before asking
        /// again (with --protocol concord or both; default 300).
        #[arg(long, requires = "protocol", value_parser = clap::value_parser!(i64).range(1..))]
        timeout: Option<i64>,

        /// Times a participant asks again before the run is aborted (with --protocol concord or both; default 3).
        #[arg(long, requires = "protocol", value_parser = clap::value_parser!(i64).range(0..))]
        retries: Option<i64>,
    },
    /// Native SLIM helpers and the A2A-over-SLIMRPC surface.
    Slim {
        #[command(subcommand)]
        command: commands::slim::SlimCmd,
    },
    /// Interact with the AGNTCY Agent Directory via dirctl.
    Dir(commands::dir::DirCli),
}

/// The flags of a group protocol given without `--protocol`. clap's `requires`
/// does not catch them next to an argument that conflicts with `--protocol`
/// (`coordinate --agents x --budget 3`), and the command would then run the
/// other algorithm and ignore the flag.
fn misplaced_protocol_flags(command: &Cmd) -> Option<&'static str> {
    match command {
        Cmd::Register {
            protocol: None,
            peer_agent_ids,
            ..
        } if !peer_agent_ids.is_empty() => {
            Some("--peer-agent-ids needs --protocol concord or both")
        }
        Cmd::Coordinate {
            protocol: None,
            key_terms,
            ..
        } if !key_terms.is_empty() => Some("--key-terms needs --protocol accord or both"),
        Cmd::Register {
            protocol: Some(commands::protocol::Protocol::Accord),
            peer_agent_ids,
            ..
        } if !peer_agent_ids.is_empty() => Some(
            "--peer-agent-ids is for --protocol concord: an ACCORD specialist is called by the initiator and needs no peers",
        ),
        Cmd::Coordinate {
            protocol: None,
            reject,
            ideal,
            schema,
            threshold,
            budget,
            timeout,
            retries,
            ..
        } if reject.is_some()
            || ideal.is_some()
            || schema.is_some()
            || threshold.is_some()
            || budget.is_some()
            || timeout.is_some()
            || retries.is_some() =>
        {
            Some(
                "--reject, --ideal, --schema, --threshold, --budget, --timeout and --retries \
                 need --protocol concord or both",
            )
        }
        _ => None,
    }
}

/// What `--protocol` does not take, which clap cannot say because a conflict
/// does not depend on the value: `concord`, `accord` and `both` share these
/// flags, and `concord` and `accord` each refuse the other's. Only what the
/// protocol needs is checked here; a problem with the value of a flag is the
/// command's to report.
fn incompatible_protocol_flags(command: &Cmd) -> Option<&'static str> {
    use commands::protocol::Protocol::{Accord, Both, Concord};
    match command {
        Cmd::Register {
            protocol: Some(Accord | Both),
            slim_endpoint: None,
            ..
        } => Some(
            "--protocol accord and both need --slim-endpoint: the initiator calls the specialist over SLIM",
        ),
        Cmd::Coordinate {
            protocol: Some(Concord),
            key_terms,
            ..
        } if !key_terms.is_empty() => Some("--key-terms is for --protocol accord or both"),
        Cmd::Coordinate {
            protocol: Some(Accord),
            reject,
            ideal,
            schema,
            threshold,
            budget,
            timeout,
            retries,
            ..
        } if reject.is_some()
            || ideal.is_some()
            || schema.is_some()
            || threshold.is_some()
            || budget.is_some()
            || timeout.is_some()
            || retries.is_some() =>
        {
            Some(
                "--reject, --ideal, --schema, --threshold, --budget, --timeout and --retries \
                 are for --protocol concord: accord takes --key-terms and uses no model",
            )
        }
        Cmd::Coordinate {
            protocol: Some(Accord | Both),
            agents,
            key_terms,
            ..
        } if agents.is_empty() || key_terms.is_empty() => Some(
            "--protocol accord and both need --agents (slim:<name> specs) and --key-terms",
        ),
        Cmd::Coordinate {
            protocol: Some(Accord | Both),
            agents,
            ..
        } if agents.iter().any(|agent| !agent.starts_with("slim:")) => Some(
            "--protocol accord and both take only slim:<name> specs in --agents: the specialists are reached over SLIM",
        ),
        _ => None,
    }
}

/// The problem with the flags of `--protocol`, if there is one.
fn protocol_flag_problem(command: &Cmd) -> Option<&'static str> {
    misplaced_protocol_flags(command).or_else(|| incompatible_protocol_flags(command))
}

/// The console keeps RUST_LOG, warn by default. Traces go to the collector
/// from info up, so dependencies' debug spans stay out of it.
fn subscriber() -> impl tracing::Subscriber + Send + Sync {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer().with_filter(
                tracing_subscriber::EnvFilter::from_default_env()
                    .add_directive(tracing::Level::WARN.into()),
            ),
        )
        .with(polis_telemetry::layers("agentbridge").with_filter(LevelFilter::INFO))
}

/// `--version`: a semantic version, as the card and DIR record expect.
fn parse_semver(raw: &str) -> Result<String, String> {
    semver::Version::parse(raw)
        .map(|v| v.to_string())
        .map_err(|e| format!("not a semantic version (e.g. 1.2.0): {e}"))
}

/// `--advertise-url`: an absolute http(s) URL clients can connect to.
fn parse_http_url(raw: &str) -> Result<String, String> {
    let url = url::Url::parse(raw).map_err(|e| format!("not an absolute URL: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("must be an http:// or https:// URL with a host".to_string());
    }
    // A `user:token@` would be sent as Basic auth and copied into the card,
    // the published record and error messages.
    if !url.username().is_empty() || url.password().is_some() {
        return Err("must not carry credentials (`user:password@`)".to_string());
    }
    // As `Url` normalizes it (`HTTPS://` → `https://`, `https:host` →
    // `https://host`), since locators compare the scheme as is; without the
    // root `/` it adds when none was given.
    let mut normalized = url.to_string();
    if url.path() == "/" && url.query().is_none() && url.fragment().is_none() && !raw.ends_with('/')
    {
        normalized.pop();
    }
    Ok(normalized)
}

/// `--slim-advertise`: a SLIM node, scheme optional, carrying a port.
/// `slim_node` passes the authority through as it was given and dir-runtime
/// discards a `slim://` locator that names no port, so one without a port
/// would write a plausible-looking card that promotes to nothing.
fn parse_slim_advertise(raw: &str) -> Result<String, String> {
    let authority = raw
        .split_once("://")
        .map_or(raw, |(_, rest)| rest)
        .trim_end_matches('/');
    // `[::1]:47357` carries colons inside the brackets too.
    let port = match authority.rsplit_once(']') {
        Some((_, after)) => after.strip_prefix(':'),
        None => authority.rsplit_once(':').map(|(_, port)| port),
    };
    match port {
        Some(port) if port.parse::<u16>().is_ok_and(|port| port != 0) => Ok(raw.to_string()),
        Some(_) => Err("must name a port between 1 and 65535".to_string()),
        None => Err(
            "must name a port: dir-runtime discards a slim:// locator without one".to_string(),
        ),
    }
}

/// `--slim-advertise` renames the node others dial for a SLIM listener, so it
/// says nothing without one.
fn slim_advertisable(
    slim_endpoint: Option<&str>,
    slim_advertise: Option<&str>,
) -> anyhow::Result<()> {
    if slim_endpoint.is_none() && slim_advertise.is_some() {
        anyhow::bail!(
            "--slim-advertise needs --slim-endpoint: it is the node callers reach a SLIM \
             listener at"
        );
    }
    Ok(())
}

/// An OASF validator: https, or http on loopback, since a plain-http answer
/// from elsewhere could come from anyone on the path.
fn parse_validator_url(raw: &str) -> Result<String, String> {
    let normalized = parse_http_url(raw)?;
    let url = url::Url::parse(&normalized).map_err(|e| e.to_string())?;
    let loopback = match url.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if url.scheme() == "http" && !loopback {
        return Err("a plain-http OASF server is accepted only on loopback; use https".to_string());
    }
    Ok(normalized)
}

/// `--advertise-url` only replaces the `--a2a-listen` address, and a
/// wildcard address or port 0 (the bound port isn't read back) can't be
/// reached at, so it isn't published (`advertised_by`
/// names the flag that would, `--dir-announce`) as is.
fn advertisable(
    a2a_listen: Option<&str>,
    advertise_url: Option<&str>,
    advertised_by: Option<&str>,
) -> anyhow::Result<()> {
    let Some(listen) = a2a_listen else {
        if advertise_url.is_some() {
            anyhow::bail!("--advertise-url needs --a2a-listen: it is the address clients use for it");
        }
        return Ok(());
    };
    let unreachable = listen
        .parse::<std::net::SocketAddr>()
        .is_ok_and(|a| a.ip().is_unspecified() || a.port() == 0);
    if let Some(flag) = advertised_by.filter(|_| unreachable && advertise_url.is_none()) {
        anyhow::bail!(
            "{flag} would advertise {listen}, which clients can't connect to; \
             pass --advertise-url with the address they reach the listener at"
        );
    }
    Ok(())
}

fn main() {
    subscriber().init();
    // a2a-grpc enables rustls `ring` beside SLIM aws-lc-rs.
    slim_config::tls::provider::initialize_crypto_provider();

    let cli = Cli::parse();
    if let Err(err) = agentbridge_transport_slim::env::audit() {
        eprintln!("error: {err}");
        std::process::exit(2);
    }
    if let Some(message) = protocol_flag_problem(&cli.command) {
        eprintln!("error: {message}");
        std::process::exit(2);
    }

    let result = match cli.command {
        Cmd::Slim { command } => commands::slim::run(command),
        Cmd::Dir(cli) => match commands::dir::run(cli) {
            0 => Ok(()),
            code => {
                polis_telemetry::shutdown();
                std::process::exit(code);
            }
        },
        Cmd::Register {
            protocol: Some(commands::protocol::Protocol::Concord),
            tool,
            name,
            command,
            args,
            slim_endpoint,
            peer_agent_ids,
            verbose,
            ..
        } => commands::concord::register(commands::concord::MemberOptions {
            tool: &tool,
            name: name.as_deref(),
            command: command.as_deref(),
            args: &args,
            slim_endpoint: slim_endpoint.as_deref(),
            peers: &peer_agent_ids,
            verbose,
        }),
        Cmd::Register {
            tool,
            name,
            command,
            args,
            dir_publish,
            dir_server,
            gh_token,
            slim_endpoint,
            slim_advertise,
            a2a_listen,
            a2a_binding,
            admission_policy,
            verbose,
            skills,
            domains,
            agent_version,
            advertise_url,
            oasf_schema_url,
            oasf_schema_version,
            skip_oasf_validation,
            dir_announce,
            dir_announce_dir,
            card_listen,
            source_record,
            no_source_record,
            record,
            record_server,
            record_oidc_issuer,
            record_oidc_subject,
            protocol: protocol @ (None | Some(commands::protocol::Protocol::Accord | commands::protocol::Protocol::Both)),
            peer_agent_ids,
        } => {
            let accord = protocol.is_some();
            let both = protocol == Some(commands::protocol::Protocol::Both);
            let admission_policy = admission_policy.or_else(|| {
                agentbridge_transport_slim::env::var_os(&agentbridge_transport_slim::env::ADMISSION_POLICY)
                    .map(PathBuf::from)
            });
            // All three serve or announce a listener, so they need one; a
            // --record without one would be provisioned and removed at once.
            let needs_listener = slim_endpoint.is_none()
                && a2a_listen.is_none()
                && (dir_announce || card_listen.is_some() || record.is_some());
            let listener_flag = if record.is_some() {
                "--record"
            } else if dir_announce {
                "--dir-announce"
            } else {
                "--card-listen"
            };
            let mut announce_opts = commands::announce::AnnounceOptions {
                enabled: dir_announce,
                dir: dir_announce_dir,
                card_listen,
                source_record,
            };
            let record_opts = commands::record::RecordOptions {
                reference: record,
                server: record_server,
                signer: record_oidc_issuer.zip(record_oidc_subject).map(|(issuer, subject)| {
                    commands::record::Signer { issuer, subject }
                }),
            };
            let mut card_opts = commands::card::CardOptions {
                skills,
                domains,
                version: agent_version,
                advertise_url,
                oasf_schema_url,
                oasf_schema_version,
                skip_validation: skip_oasf_validation,
            };
            let result = if dir_publish || dir_server.is_some() || gh_token.is_some() {
                Err(anyhow::anyhow!(
                    "--dir-publish, --dir-server and --gh-token are gone: pass --dir-announce, so runtime discovery (dir-runtime) \
                     finds the agent while it runs"
                ))
            } else if needs_listener {
                Err(anyhow::anyhow!(
                    "{listener_flag} needs an A2A listener: pass --slim-endpoint or --a2a-listen"
                ))
            } else {
                Ok(())
            }
            .and_then(|()| match protocol {
                Some(commands::protocol::Protocol::Accord) => commands::accord::ensure_enabled(),
                Some(commands::protocol::Protocol::Both) => commands::both::ensure_enabled(),
                _ => Ok(()),
            })
            .and_then(|()| match name.as_deref() {
                Some(name) => commands::register::validate_agent_name(name),
                None => Ok(()),
            })
            .and_then(|()| slim_advertisable(slim_endpoint.as_deref(), slim_advertise.as_deref()))
            .and_then(|()| {
                advertisable(
                    a2a_listen.as_deref(),
                    card_opts.advertise_url.as_deref(),
                    dir_announce.then_some("--dir-announce"),
                )
            })
            // A bad tool or a missing sandbox fails before DIR or the OASF
            // server is asked.
            .and_then(|()| {
                commands::register::preflight(
                    &tool,
                    command.as_deref(),
                    slim_endpoint.as_deref(),
                    a2a_listen.as_deref(),
                )
            })
            .and_then(|()| {
                commands::record::prepare(
                    &record_opts,
                    &tool,
                    &commands::register::work_dir(command.as_deref()),
                )
            })
            .and_then(|source| {
                let agent_name = commands::register::agent_name(
                    name.as_deref(),
                    source.as_ref().map(|source| source.name.as_str()),
                    &commands::register::profile_id(&tool)?,
                )?;
                if let Some(source) = source {
                    card_opts.add_record(&source);
                    if !no_source_record && announce_opts.source_record.is_none() {
                        announce_opts.source_record = Some(source.cid);
                    }
                }
                commands::announce::configure(announce_opts)?;
                Ok(agent_name)
            })
            .and_then(|agent_name| {
                commands::card::configure(&card_opts)?;
                Ok(agent_name)
            })
            .and_then(|agent_name| {
                // Both: the CONCORD member runs on a thread of its own, and
                // stops the listener when its run ends.
                let member = if both {
                    Some(commands::concord::register_in_background(
                        commands::concord::MemberOptions {
                            tool: &tool,
                            name: name.as_deref(),
                            command: command.as_deref(),
                            args: &args,
                            slim_endpoint: slim_endpoint.as_deref(),
                            peers: &peer_agent_ids,
                            verbose,
                        },
                    )?)
                } else {
                    None
                };
                commands::register::run(
                    &tool,
                    &agent_name,
                    command.as_deref(),
                    &args,
                    commands::register::ListenerOptions {
                        slim_endpoint: slim_endpoint.as_deref(),
                        slim_advertise: slim_advertise.as_deref(),
                        a2a_listen: a2a_listen.as_deref(),
                        a2a_binding,
                        admission_policy: admission_policy.as_deref(),
                        verbose,
                    },
                    accord,
                )?;
                member.map_or(Ok(()), commands::concord::Background::finish)
            });
            // Also when configuring the card failed after provisioning.
            commands::record::cleanup();
            result
        }
        Cmd::List {
            local,
            skills,
            runtimes,
        } => commands::list::run(&commands::list::ListOptions {
            local,
            skills: &skills,
            runtimes: &runtimes,
        }),
        Cmd::Handoff {
            from,
            to,
            save,
            from_file,
            slim_endpoint,
        } => {
            if let Some(file) = from_file {
                commands::handoff::run_from_file(std::path::Path::new(&file), &to, &slim_endpoint)
            } else {
                commands::handoff::run(&from, &to, save.as_deref(), &slim_endpoint)
            }
        }
        Cmd::Delegate {
            prompt,
            to,
            agent_id,
            endpoint,
            a2a_url,
            a2a_binding,
            runtime,
            context_id,
            human_key,
            binding,
        } => commands::delegate::run(
            &prompt,
            &to,
            &agent_id,
            &endpoint,
            a2a_url.as_deref(),
            a2a_binding,
            &runtime,
            context_id.as_deref(),
            binding,
            human_key,
        ),
        Cmd::RequestInvite {
            owner,
            channel,
            invitee_name,
            invitee_did,
            agent_id,
            endpoint,
            owner_did,
        } => commands::request_invite::run(
            &owner,
            &channel,
            &invitee_name,
            &invitee_did,
            &agent_id,
            &endpoint,
            owner_did.as_deref(),
        ),
        Cmd::Coordinate {
            protocol: Some(commands::protocol::Protocol::Both),
            goal,
            agents,
            key_terms,
            slim_endpoint,
            session,
            report,
            runtime,
            reject,
            ideal,
            schema,
            threshold,
            budget,
            timeout,
            retries,
            ..
        } => commands::both::coordinate(
            commands::accord::CoordinateOptions {
                goal: &goal,
                agents: &agents,
                key_terms: &key_terms,
                slim_endpoint: &slim_endpoint,
                session: session.clone(),
                report: report.as_deref(),
                runtime: &runtime,
            },
            commands::concord::CoordinateOptions {
                goal: &goal,
                agents: &agents,
                reject: reject.as_deref(),
                ideal: ideal.as_deref(),
                schema: schema.as_deref(),
                threshold: threshold.as_deref(),
                budget,
                timeout,
                retries,
                slim_endpoint: &slim_endpoint,
                session: session.as_deref(),
                report: None,
            },
        ),
        Cmd::Coordinate {
            protocol: Some(commands::protocol::Protocol::Accord),
            goal,
            agents,
            key_terms,
            slim_endpoint,
            session,
            report,
            runtime,
            ..
        } => commands::accord::coordinate(commands::accord::CoordinateOptions {
            goal: &goal,
            agents: &agents,
            key_terms: &key_terms,
            slim_endpoint: &slim_endpoint,
            session,
            report: report.as_deref(),
            runtime: &runtime,
        }),
        Cmd::Coordinate {
            protocol: Some(commands::protocol::Protocol::Concord),
            goal,
            slim_endpoint,
            session,
            report,
            agents,
            reject,
            ideal,
            schema,
            threshold,
            budget,
            timeout,
            retries,
            ..
        } => commands::concord::coordinate(commands::concord::CoordinateOptions {
            goal: &goal,
            agents: &agents,
            reject: reject.as_deref(),
            ideal: ideal.as_deref(),
            schema: schema.as_deref(),
            threshold: threshold.as_deref(),
            budget,
            timeout,
            retries,
            slim_endpoint: &slim_endpoint,
            session: session.as_deref(),
            report: report.as_deref(),
        }),
        Cmd::Coordinate {
            goal,
            agents,
            quorum,
            max_rounds,
            output,
            require_human,
            slim_endpoint,
            pattern,
            assembly,
            session,
            report,
            runtime,
            ..
        } => commands::coordinate::run(commands::coordinate::Options {
            goal: &goal,
            agent_specs: &agents,
            quorum,
            max_rounds,
            output: output.as_deref(),
            require_human,
            slim_endpoint: &slim_endpoint,
            pattern,
            assembly,
            session: session.clone(),
            report: report.as_deref(),
            runtime: &runtime,
        }),
    };

    // Export is batched, so queued spans need flushing before we exit.
    polis_telemetry::shutdown();
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    /// Each layer has its own filter: an info event the console drops at its
    /// default of warn still reaches the trace sink.
    #[test]
    fn info_events_reach_the_trace_sink_but_not_the_console_filter() {
        let path =
            std::env::temp_dir().join(format!("agentbridge-traces-{}.jsonl", std::process::id()));
        std::env::remove_var("RUST_LOG");
        std::env::set_var("POLIS_OTEL_FILE", &path);
        tracing::subscriber::with_default(subscriber(), || {
            tracing::info!("bound for the trace sink");
        });
        std::env::remove_var("POLIS_OTEL_FILE");

        // The file writer runs on its own thread.
        let mut written = String::new();
        for _ in 0..100 {
            written = std::fs::read_to_string(&path).unwrap_or_default();
            if written.contains("bound for the trace sink") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = std::fs::remove_file(&path);
        assert!(written.contains("bound for the trace sink"), "{written:?}");
    }

    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_list_local_subcommand() {
        let cli = Cli::try_parse_from(["agentbridge", "list", "--local"]).expect("parse");
        match cli.command {
            Cmd::List { local, .. } => assert!(local),
            _ => panic!("expected list subcommand"),
        }
    }

    #[test]
    fn parses_coordinate_with_comma_separated_agents() {
        let cli = Cli::try_parse_from([
            "agentbridge",
            "coordinate",
            "--goal",
            "build a parser",
            "--agents",
            "claude-code,copilot",
        ])
        .expect("parse");
        match cli.command {
            Cmd::Coordinate {
                goal,
                agents,
                quorum,
                pattern,
                assembly,
                ..
            } => {
                assert_eq!(goal, "build a parser");
                assert_eq!(agents, ["claude-code", "copilot"]);
                assert_eq!(quorum, 2);
                assert_eq!(pattern, agentbridge_mas::PatternKind::Development);
                assert!(!assembly);
            }
            _ => panic!("expected coordinate subcommand"),
        }
    }

    #[test]
    fn parses_coordinate_converge_pattern_and_assembly() {
        let cli = Cli::try_parse_from([
            "agentbridge",
            "coordinate",
            "--goal",
            "share a renewable stock",
            "--agents",
            "goose,goose",
            "--pattern",
            "resource",
            "--assembly",
        ])
        .expect("parse");
        match cli.command {
            Cmd::Coordinate {
                pattern, assembly, ..
            } => {
                assert_eq!(pattern, agentbridge_mas::PatternKind::Resource);
                assert!(assembly);
            }
            _ => panic!("expected coordinate subcommand"),
        }
    }

    #[test]
    fn parses_register_concord() {
        let cli = Cli::try_parse_from([
            "agentbridge",
            "register",
            "--tool",
            "claude-code",
            "--slim-endpoint",
            "127.0.0.1:47357",
            "--protocol",
            "concord",
            "--peer-agent-ids",
            "copilot,codex,coordinator",
        ])
        .expect("parse");
        match cli.command {
            Cmd::Register {
                protocol,
                peer_agent_ids,
                ..
            } => {
                assert_eq!(protocol, Some(commands::protocol::Protocol::Concord));
                assert_eq!(peer_agent_ids, ["copilot", "codex", "coordinator"]);
            }
            _ => panic!("expected register subcommand"),
        }
    }

    #[test]
    fn register_concord_takes_the_name_of_the_member() {
        let cli = Cli::try_parse_from([
            "agentbridge",
            "register",
            "--tool",
            "claude-code",
            "--name",
            "microservices",
            "--slim-endpoint",
            "127.0.0.1:47357",
            "--protocol",
            "concord",
            "--peer-agent-ids",
            "monolith,coordinator",
        ])
        .expect("--name is the id of the member in the group");
        match cli.command {
            Cmd::Register { name, .. } => assert_eq!(name.as_deref(), Some("microservices")),
            _ => panic!("expected register subcommand"),
        }
    }

    /// The problem `main` would report for these arguments.
    fn problem(args: &[&str]) -> Option<&'static str> {
        let cli = Cli::try_parse_from(args).expect("clap accepts it");
        protocol_flag_problem(&cli.command)
    }

    const REGISTER_ACCORD: [&str; 8] = [
        "agentbridge",
        "register",
        "--tool",
        "claude-code",
        "--slim-endpoint",
        "127.0.0.1:47357",
        "--protocol",
        "accord",
    ];

    const COORDINATE_ACCORD: [&str; 6] = [
        "agentbridge",
        "coordinate",
        "--goal",
        "decide",
        "--protocol",
        "accord",
    ];

    #[test]
    fn register_accord_needs_no_peers() {
        let cli = Cli::try_parse_from(REGISTER_ACCORD.iter().copied().chain(["--name", "ops"]))
            .expect("an ACCORD specialist is called, so it needs no peers");
        match &cli.command {
            Cmd::Register {
                protocol,
                name,
                peer_agent_ids,
                ..
            } => {
                assert_eq!(*protocol, Some(commands::protocol::Protocol::Accord));
                assert_eq!(name.as_deref(), Some("ops"));
                assert!(peer_agent_ids.is_empty());
            }
            _ => panic!("expected register subcommand"),
        }
        assert_eq!(protocol_flag_problem(&cli.command), None);
    }

    #[test]
    fn register_accord_refuses_peers_and_the_group_flags() {
        let with_peers = problem(
            &REGISTER_ACCORD
                .iter()
                .copied()
                .chain(["--peer-agent-ids", "a,b"])
                .collect::<Vec<_>>(),
        );
        assert!(with_peers.is_some_and(|m| m.contains("--peer-agent-ids")));
        // the flags a specialist does not take are refused by clap, as for concord
        assert!(Cli::try_parse_from(
            REGISTER_ACCORD
                .iter()
                .copied()
                .chain(["--a2a-listen", "127.0.0.1:9000"])
        )
        .is_err());
    }

    #[test]
    fn register_accord_needs_an_endpoint_to_be_called_on() {
        // `--slim-endpoint` also reads SLIM_ENDPOINT, so there is nothing to
        // say when the environment gives one
        if std::env::var_os("SLIM_ENDPOINT").is_some() {
            return;
        }
        let message = problem(&[
            "agentbridge",
            "register",
            "--tool",
            "claude-code",
            "--protocol",
            "accord",
        ]);
        assert!(message.is_some_and(|m| m.contains("--slim-endpoint")));
    }

    #[test]
    fn coordinate_accord_takes_its_specialists_and_key_terms() {
        let args: Vec<&str> = COORDINATE_ACCORD
            .iter()
            .copied()
            .chain([
                "--agents",
                "slim:ops,slim:dev",
                "--key-terms",
                "latency,error rate",
            ])
            .collect();
        let cli = Cli::try_parse_from(&args).expect("parse");
        match &cli.command {
            Cmd::Coordinate {
                protocol,
                agents,
                key_terms,
                ..
            } => {
                assert_eq!(*protocol, Some(commands::protocol::Protocol::Accord));
                assert_eq!(agents, &["slim:ops", "slim:dev"]);
                assert_eq!(key_terms, &["latency", "error rate"]);
            }
            _ => panic!("expected coordinate subcommand"),
        }
        assert_eq!(protocol_flag_problem(&cli.command), None);
    }

    #[test]
    fn coordinate_accord_needs_specialists_and_key_terms() {
        let only = |extra: &[&'static str]| {
            problem(
                &COORDINATE_ACCORD
                    .iter()
                    .copied()
                    .chain(extra.iter().copied())
                    .collect::<Vec<_>>(),
            )
        };
        for extra in [
            &[][..],
            &["--agents", "slim:ops"],
            &["--key-terms", "latency"],
        ] {
            let message = only(extra);
            assert!(
                message.is_some_and(|m| m.contains("--agents") && m.contains("--key-terms")),
                "{extra:?}: {message:?}"
            );
        }
    }

    #[test]
    fn coordinate_accord_reaches_its_specialists_over_slim() {
        let message = problem(
            &COORDINATE_ACCORD
                .iter()
                .copied()
                .chain(["--agents", "slim:ops,claude-code", "--key-terms", "latency"])
                .collect::<Vec<_>>(),
        );
        assert!(
            message.is_some_and(|m| m.contains("slim:<name>")),
            "{message:?}"
        );
    }

    const REGISTER_BOTH: [&str; 8] = [
        "agentbridge",
        "register",
        "--tool",
        "claude-code",
        "--slim-endpoint",
        "127.0.0.1:1",
        "--protocol",
        "both",
    ];

    #[test]
    fn register_both_takes_the_peers_of_the_group() {
        let cli = Cli::try_parse_from(
            REGISTER_BOTH
                .iter()
                .copied()
                .chain(["--peer-agent-ids", "b,coordinator"]),
        )
        .expect("a specialist and a member");
        match &cli.command {
            Cmd::Register {
                protocol,
                peer_agent_ids,
                ..
            } => {
                assert_eq!(*protocol, Some(commands::protocol::Protocol::Both));
                assert_eq!(peer_agent_ids, &["b", "coordinator"]);
            }
            _ => panic!("expected register subcommand"),
        }
        assert_eq!(protocol_flag_problem(&cli.command), None);
        // the member needs its peers
        assert!(Cli::try_parse_from(REGISTER_BOTH).is_err());
    }

    #[test]
    fn register_both_refuses_the_server_flags_as_the_others_do() {
        assert!(Cli::try_parse_from(REGISTER_BOTH.iter().copied().chain([
            "--peer-agent-ids",
            "b",
            "--a2a-listen",
            "127.0.0.1:9000"
        ]))
        .is_err());
    }

    #[test]
    fn register_both_needs_an_endpoint_to_be_called_on() {
        if std::env::var_os("SLIM_ENDPOINT").is_some() {
            return;
        }
        let message = problem(&[
            "agentbridge",
            "register",
            "--tool",
            "claude-code",
            "--protocol",
            "both",
            "--peer-agent-ids",
            "b",
        ]);
        assert!(message.is_some_and(|m| m.contains("--slim-endpoint")));
    }

    const COORDINATE_BOTH: [&str; 6] = [
        "agentbridge",
        "coordinate",
        "--goal",
        "decide",
        "--protocol",
        "both",
    ];

    #[test]
    fn coordinate_both_takes_the_flags_of_both_protocols() {
        let args: Vec<&str> = COORDINATE_BOTH
            .iter()
            .copied()
            .chain([
                "--agents",
                "slim:ops,slim:dev",
                "--key-terms",
                "latency",
                "--reject",
                "nothing is decided",
                "--ideal",
                "everyone is satisfied",
                "--threshold",
                "0.7",
                "--schema",
                "a,b",
                "--budget",
                "4",
            ])
            .collect();
        let cli = Cli::try_parse_from(&args).expect("parse");
        match &cli.command {
            Cmd::Coordinate {
                protocol,
                agents,
                key_terms,
                reject,
                schema,
                threshold,
                budget,
                ..
            } => {
                assert_eq!(*protocol, Some(commands::protocol::Protocol::Both));
                assert_eq!(agents, &["slim:ops", "slim:dev"]);
                assert_eq!(key_terms, &["latency"]);
                assert_eq!(reject.as_deref(), Some("nothing is decided"));
                assert_eq!(schema.as_deref(), Some("a,b"));
                assert_eq!(threshold.as_deref(), Some("0.7"));
                assert_eq!(*budget, Some(4));
            }
            _ => panic!("expected coordinate subcommand"),
        }
        assert_eq!(protocol_flag_problem(&cli.command), None);
    }

    #[test]
    fn coordinate_both_needs_the_anchors_and_the_flags_of_accord() {
        // the anchors are CONCORD's, and clap asks for them
        assert!(Cli::try_parse_from(
            COORDINATE_BOTH
                .iter()
                .copied()
                .chain(["--agents", "slim:ops", "--key-terms", "latency"])
        )
        .is_err());
        // the specialists and the key terms are ACCORD's
        let message = problem(
            &COORDINATE_BOTH
                .iter()
                .copied()
                .chain(["--reject", "x", "--ideal", "y"])
                .collect::<Vec<_>>(),
        );
        assert!(
            message.is_some_and(|m| m.contains("--agents") && m.contains("--key-terms")),
            "{message:?}"
        );
    }

    #[test]
    fn coordinate_both_reaches_its_agents_over_slim() {
        let message = problem(
            &COORDINATE_BOTH
                .iter()
                .copied()
                .chain([
                    "--agents",
                    "ops,dev",
                    "--key-terms",
                    "latency",
                    "--reject",
                    "x",
                    "--ideal",
                    "y",
                ])
                .collect::<Vec<_>>(),
        );
        assert!(
            message.is_some_and(|m| m.contains("slim:<name>")),
            "{message:?}"
        );
    }

    #[test]
    fn coordinate_accord_refuses_what_belongs_to_concord() {
        for flag in [
            ["--reject", "none"],
            ["--ideal", "all"],
            ["--schema", "{}"],
            ["--threshold", "0.7"],
            ["--budget", "3"],
            ["--timeout", "60"],
            ["--retries", "2"],
        ] {
            let cli = Cli::try_parse_from(
                COORDINATE_ACCORD
                    .iter()
                    .copied()
                    .chain(["--agents", "slim:ops", "--key-terms", "latency"])
                    .chain(flag),
            );
            let message = protocol_flag_problem(&cli.expect("parses").command);
            assert!(
                message.is_some_and(|m| m.contains("for --protocol concord")),
                "{flag:?}: {message:?}"
            );
        }
    }

    #[test]
    fn coordinate_accord_does_not_mix_with_the_other_algorithms() {
        for flag in [
            ["--quorum", "2"],
            ["--max-rounds", "3"],
            ["--pattern", "preference"],
            ["--output", "out.rs"],
        ] {
            let err = Cli::try_parse_from(COORDINATE_ACCORD.iter().copied().chain(flag));
            assert!(err.is_err(), "{flag:?} must conflict with --protocol");
        }
    }

    #[test]
    fn coordinate_concord_refuses_what_belongs_to_accord() {
        let message = problem(&[
            "agentbridge",
            "coordinate",
            "--goal",
            "g",
            "--protocol",
            "concord",
            "--agents",
            "a,b",
            "--reject",
            "x",
            "--ideal",
            "y",
            "--key-terms",
            "latency",
        ]);
        assert!(
            message.is_some_and(|m| m.contains("for --protocol accord")),
            "{message:?}"
        );
    }

    #[test]
    fn key_terms_without_a_protocol_are_refused() {
        // `requires = "protocol"`: clap itself refuses them, with or without --agents
        for extra in [&[][..], &["--agents", "slim:ops"][..]] {
            let cli = Cli::try_parse_from(
                ["agentbridge", "coordinate", "--goal", "g", "--key-terms", "latency"]
                    .into_iter()
                    .chain(extra.iter().copied()),
            );
            assert!(cli.is_err(), "{extra:?}");
        }
    }

    #[test]
    fn register_concord_needs_its_peers_and_peers_need_concord() {
        let base = ["agentbridge", "register", "--tool", "claude-code"];
        assert!(
            Cli::try_parse_from(base.iter().copied().chain(["--protocol", "concord"])).is_err()
        );
        assert!(
            Cli::try_parse_from(base.iter().copied().chain(["--peer-agent-ids", "a,b"])).is_err()
        );
    }

    #[test]
    fn coordinate_concord_needs_the_anchors_and_takes_the_schema_as_it_comes() {
        let base = [
            "agentbridge",
            "coordinate",
            "--goal",
            "decide",
            "--protocol",
            "concord",
            "--agents",
            "a,b",
        ];
        assert!(Cli::try_parse_from(base).is_err(), "no anchors");
        assert!(Cli::try_parse_from(base.iter().copied().chain(["--reject", "x"])).is_err());
        let cli = Cli::try_parse_from(
            base.iter()
                .copied()
                .chain(["--reject", "x", "--ideal", "y"]),
        )
        .expect("the anchors are enough");
        match cli.command {
            Cmd::Coordinate { schema, .. } => assert!(schema.is_none()),
            _ => panic!("expected coordinate subcommand"),
        }
    }

    #[test]
    fn register_concord_refuses_the_flags_it_would_ignore() {
        for flag in [
            ["--admission-policy", "policy.json"],
            ["--skill", "some/skill"],
            ["--domain", "some/domain"],
            ["--version", "1.2.0"],
            ["--advertise-url", "http://localhost:9000"],
            ["--source-record", "some-cid"],
            ["--a2a-binding", "jsonrpc"],
        ] {
            let parsed = Cli::try_parse_from(
                [
                    "agentbridge",
                    "register",
                    "--tool",
                    "claude-code",
                    "--protocol",
                    "concord",
                    "--peer-agent-ids",
                    "a,b",
                ]
                .into_iter()
                .chain(flag),
            );
            assert!(parsed.is_err(), "{} was accepted", flag[0]);
        }
    }

    #[test]
    fn register_concord_does_not_mix_with_a_listener_or_a_record() {
        for flag in [
            ["--a2a-listen", "127.0.0.1:9000"],
            ["--record", "some-record"],
        ] {
            let err = Cli::try_parse_from(
                [
                    "agentbridge",
                    "register",
                    "--tool",
                    "claude-code",
                    "--protocol",
                    "concord",
                    "--peer-agent-ids",
                    "a",
                ]
                .into_iter()
                .chain(flag),
            );
            assert!(err.is_err(), "{flag:?} must conflict with --protocol");
        }
    }

    #[test]
    fn parses_coordinate_concord() {
        let cli = Cli::try_parse_from([
            "agentbridge",
            "coordinate",
            "--protocol",
            "concord",
            "--goal",
            "choose the evacuation city",
            "--agents",
            "a,slim:b,c",
            "--reject",
            "the evacuation fails",
            "--ideal",
            "everyone is safe",
            "--schema",
            r#"{"type":"string"}"#,
            "--threshold",
            "0.7",
            "--budget",
            "4",
        ])
        .expect("parse");
        match cli.command {
            Cmd::Coordinate {
                protocol,
                agents,
                threshold,
                budget,
                timeout,
                ..
            } => {
                assert_eq!(protocol, Some(commands::protocol::Protocol::Concord));
                assert_eq!(agents, ["a", "slim:b", "c"]);
                assert_eq!(threshold.as_deref(), Some("0.7"));
                assert_eq!(budget, Some(4));
                assert_eq!(timeout, None);
            }
            _ => panic!("expected coordinate subcommand"),
        }
    }

    #[test]
    fn coordinate_concord_does_not_mix_with_the_other_algorithms() {
        for flag in [
            ["--quorum", "2"],
            ["--max-rounds", "3"],
            ["--pattern", "preference"],
            ["--output", "out.rs"],
        ] {
            let err = Cli::try_parse_from(
                [
                    "agentbridge",
                    "coordinate",
                    "--goal",
                    "g",
                    "--protocol",
                    "concord",
                ]
                .into_iter()
                .chain(flag),
            );
            assert!(err.is_err(), "{flag:?} must conflict with --protocol");
        }
    }

    #[test]
    fn register_concord_takes_a_name() {
        let cli = Cli::try_parse_from([
            "agentbridge",
            "register",
            "--tool",
            "claude-code",
            "--protocol",
            "concord",
            "--peer-agent-ids",
            "b,coordinator",
            "--name",
            "ops",
        ])
        .expect("two members started with the same tool need their own names");
        match cli.command {
            Cmd::Register { name, .. } => assert_eq!(name.as_deref(), Some("ops")),
            _ => panic!("expected register subcommand"),
        }
    }

    #[test]
    fn the_numbers_of_a_run_cannot_be_negative() {
        let base = [
            "agentbridge",
            "coordinate",
            "--goal",
            "g",
            "--protocol",
            "concord",
            "--agents",
            "a,b",
            "--reject",
            "x",
            "--ideal",
            "y",
        ];
        for flag in [["--budget", "-1"], ["--timeout", "0"], ["--retries", "-2"]] {
            assert!(
                Cli::try_parse_from(base.iter().copied().chain(flag)).is_err(),
                "{flag:?}"
            );
        }
        assert!(Cli::try_parse_from(base.iter().copied().chain(["--budget", "0"])).is_ok());
    }

    #[test]
    fn coordinate_without_a_protocol_is_unchanged() {
        let cli = Cli::try_parse_from([
            "agentbridge",
            "coordinate",
            "--goal",
            "g",
            "--agents",
            "goose",
        ])
        .expect("parse");
        assert_eq!(misplaced_protocol_flags(&cli.command), None);
        match cli.command {
            Cmd::Coordinate {
                protocol,
                quorum,
                pattern,
                ..
            } => {
                assert_eq!(protocol, None);
                assert_eq!(quorum, 2);
                assert_eq!(pattern, agentbridge_mas::PatternKind::Development);
            }
            _ => panic!("expected coordinate subcommand"),
        }
    }

    #[test]
    fn concord_flags_without_a_protocol_are_refused_even_next_to_quorum() {
        // `--quorum` conflicts with `--protocol`, which makes clap skip `requires`
        for flag in [
            ["--reject", "x"],
            ["--ideal", "x"],
            ["--schema", "{}"],
            ["--threshold", "0.5"],
            ["--budget", "3"],
            ["--timeout", "9"],
            ["--retries", "1"],
        ] {
            let cli = Cli::try_parse_from(
                [
                    "agentbridge",
                    "coordinate",
                    "--goal",
                    "g",
                    "--quorum",
                    "2",
                ]
                .into_iter()
                .chain(flag),
            )
            .expect("clap alone lets it through");
            assert!(
                misplaced_protocol_flags(&cli.command).is_some(),
                "{flag:?} must be refused without --protocol"
            );
        }
        let cli = Cli::try_parse_from([
            "agentbridge",
            "register",
            "--tool",
            "claude-code",
            "--a2a-listen",
            "127.0.0.1:9000",
            "--peer-agent-ids",
            "a",
        ])
        .expect("clap alone lets it through");
        assert!(misplaced_protocol_flags(&cli.command).is_some());
    }

    #[test]
    fn rejects_unknown_subcommand() {
        assert!(Cli::try_parse_from(["agentbridge", "nope"]).is_err());
    }

    #[test]
    fn a_plain_http_oasf_server_must_be_on_loopback() {
        assert!(parse_validator_url("https://schema.oasf.outshift.com").is_ok());
        assert!(parse_validator_url("http://localhost:8080").is_ok());
        assert!(parse_validator_url("http://127.0.0.1:8080").is_ok());
        assert!(parse_validator_url("http://[::1]:8080").is_ok());
        assert!(parse_validator_url("http://schema.example.com").is_err());
        assert!(parse_validator_url("http://192.168.1.5:8080").is_err());
    }

    #[test]
    fn urls_with_credentials_are_refused() {
        for raw in ["https://user:token@schema.example.com", "https://token@schema.example.com"] {
            let err = parse_validator_url(raw).unwrap_err();
            assert!(err.contains("credentials"), "{err}");
            assert!(!err.contains("token"), "the token isn't repeated: {err}");
            assert!(parse_http_url(raw).is_err());
        }
    }

    #[test]
    fn an_oasf_server_url_is_normalized_like_advertise_url() {
        assert_eq!(
            parse_validator_url("HTTPS://schema.oasf.outshift.com").unwrap(),
            "https://schema.oasf.outshift.com"
        );
        assert_eq!(
            parse_validator_url("http://LOCALHOST:8080/").unwrap(),
            "http://localhost:8080/"
        );
    }

    #[test]
    fn advertise_url_needs_a_listener_and_a_wildcard_needs_one_to_announce() {
        let url = Some("https://agent.example:8443");
        let announce = Some("--dir-announce");
        assert!(advertisable(None, url, None).is_err());
        assert!(advertisable(None, None, announce).is_ok());
        let err = advertisable(Some("0.0.0.0:8443"), None, announce).unwrap_err();
        assert!(err.to_string().starts_with("--dir-announce"), "{err}");
        assert!(advertisable(Some("0.0.0.0:8443"), url, announce).is_ok());
        assert!(advertisable(Some("0.0.0.0:8443"), None, None).is_ok());
        assert!(advertisable(Some("127.0.0.1:8443"), None, announce).is_ok());
        assert!(advertisable(Some("127.0.0.1:0"), None, announce).is_err());
        assert!(advertisable(Some("127.0.0.1:0"), url, announce).is_ok());
        assert!(advertisable(Some("127.0.0.1:0"), None, None).is_ok());
    }

    #[test]
    fn slim_advertise_needs_a_listener_to_rename() {
        let node = Some("slim.example.org:443");
        assert!(slim_advertisable(None, node).is_err());
        assert!(slim_advertisable(Some("127.0.0.1:47660"), node).is_ok());
        assert!(slim_advertisable(Some("127.0.0.1:47660"), None).is_ok());
        assert!(slim_advertisable(None, None).is_ok());
    }

    /// dir-runtime discards a `slim://` locator with no port, so an advertised
    /// node without one would publish a card that promotes to nothing.
    #[test]
    fn slim_advertise_requires_a_port_and_keeps_the_endpoint_as_given() {
        for ok in [
            "slim.example.org:443",
            "https://slim.example.org:443",
            "https://slim.example.org:443/",
            "[::1]:47357",
            "127.0.0.1:47660",
        ] {
            assert_eq!(parse_slim_advertise(ok).as_deref(), Ok(ok), "{ok}");
        }
        for bad in [
            "slim.example.org",
            "https://slim.example.org",
            "slim.example.org:",
            "slim.example.org:https",
            "slim.example.org:0",
            "[::1]",
            "",
        ] {
            assert!(parse_slim_advertise(bad).is_err(), "{bad}");
        }
    }

    /// The retired flags still parse, so `main` can say what replaced them
    /// rather than clap reporting an unknown argument.
    #[test]
    fn the_retired_dir_publish_flags_still_parse() {
        use clap::CommandFactory;
        let cli = Cli::try_parse_from([
            "agentbridge",
            "register",
            "--tool",
            "copilot",
            "--dir-publish",
            "--dir-server",
            "dir.example:443",
            "--gh-token",
            "t",
        ])
        .expect("parse");
        match cli.command {
            Cmd::Register {
                dir_publish,
                dir_server,
                gh_token,
                ..
            } => {
                assert!(dir_publish);
                assert_eq!(dir_server.as_deref(), Some("dir.example:443"));
                assert_eq!(gh_token.as_deref(), Some("t"));
            }
            _ => panic!("expected register subcommand"),
        }
        let register = Cli::command()
            .find_subcommand("register")
            .expect("register")
            .clone();
        for id in ["dir_publish", "dir_server", "gh_token"] {
            assert!(
                register
                    .get_arguments()
                    .find(|a| a.get_id() == id)
                    .is_some_and(|a| a.is_hide_set()),
                "--{id} should stay hidden from --help"
            );
        }
    }

    #[test]
    fn parses_native_handoff_specs() {
        let cli = Cli::try_parse_from([
            "agentbridge",
            "handoff",
            "--from",
            "claude-code",
            "--to",
            "copilot",
        ])
        .expect("parse");
        match cli.command {
            Cmd::Handoff { from, to, .. } => {
                assert_eq!(from, "claude-code");
                assert_eq!(to, "copilot");
            }
            _ => panic!("expected handoff subcommand"),
        }
    }

    #[test]
    fn parses_register_name() {
        let cli = Cli::try_parse_from([
            "agentbridge",
            "register",
            "--tool",
            "claude-code",
            "--name",
            "reviewer",
        ])
        .expect("parse register --name");
        match cli.command {
            Cmd::Register { name, .. } => assert_eq!(name.as_deref(), Some("reviewer")),
            _ => panic!("expected register subcommand"),
        }
    }

    #[test]
    fn parses_register_a2a_listen_and_delegate_a2a_url() {
        let register = Cli::try_parse_from([
            "agentbridge",
            "register",
            "--tool",
            "copilot",
            "--a2a-listen",
            "127.0.0.1:50051",
        ])
        .expect("parse register");
        match register.command {
            Cmd::Register {
                a2a_listen,
                a2a_binding,
                verbose,
                ..
            } => {
                assert_eq!(a2a_listen.as_deref(), Some("127.0.0.1:50051"));
                assert_eq!(a2a_binding, agentbridge_a2a::A2ABinding::Grpc);
                assert!(!verbose, "--verbose should default to false");
            }
            _ => panic!("expected register subcommand"),
        }

        let jsonrpc = Cli::try_parse_from([
            "agentbridge",
            "register",
            "--tool",
            "copilot",
            "--a2a-listen",
            "127.0.0.1:8080",
            "--a2a-binding",
            "jsonrpc",
        ])
        .expect("parse register jsonrpc");
        match jsonrpc.command {
            Cmd::Register { a2a_binding, .. } => {
                assert_eq!(a2a_binding, agentbridge_a2a::A2ABinding::Jsonrpc);
            }
            _ => panic!("expected register subcommand"),
        }

        let verbose = Cli::try_parse_from([
            "agentbridge",
            "register",
            "--tool",
            "copilot",
            "--verbose",
        ])
        .expect("parse register verbose");
        match verbose.command {
            Cmd::Register { verbose, .. } => assert!(verbose),
            _ => panic!("expected register subcommand"),
        }

        let card = Cli::try_parse_from([
            "agentbridge",
            "register",
            "--tool",
            "copilot",
            "--skill",
            "software_engineering/code_debugging/error_handling",
            "--skill",
            "software_engineering/code_generation",
            "--domain",
            "technology/networking/network_security",
            "--version",
            "2.1.0",
            "--skip-oasf-validation",
        ])
        .expect("parse register card flags");
        match card.command {
            Cmd::Register {
                skills,
                domains,
                agent_version,
                oasf_schema_url,
                oasf_schema_version,
                skip_oasf_validation,
                ..
            } => {
                assert_eq!(skills.len(), 2);
                assert_eq!(domains, vec!["technology/networking/network_security"]);
                assert_eq!(agent_version.as_deref(), Some("2.1.0"));
                assert_eq!(oasf_schema_url, commands::card::DEFAULT_OASF_SCHEMA_URL);
                assert_eq!(oasf_schema_version, commands::card::DEFAULT_OASF_SCHEMA_VERSION);
                assert!(skip_oasf_validation);
            }
            _ => panic!("expected register subcommand"),
        }

        let delegate = Cli::try_parse_from([
            "agentbridge",
            "delegate",
            "hello",
            "--to",
            "copilot",
            "--a2a-url",
            "http://127.0.0.1:50051",
        ])
        .expect("parse delegate");
        match delegate.command {
            Cmd::Delegate { a2a_url, to, .. } => {
                assert_eq!(to, "copilot");
                assert_eq!(a2a_url.as_deref(), Some("http://127.0.0.1:50051"));
            }
            _ => panic!("expected delegate subcommand"),
        }

        let request = Cli::try_parse_from([
            "agentbridge",
            "request-invite",
            "--owner",
            "agntcy/agentbridge/avatar",
            "--channel",
            "agntcy/agentbridge/review-room",
            "--invitee-name",
            "agntcy/agentbridge/copilot",
            "--invitee-did",
            "did:key:zPeer",
        ])
        .expect("parse request-invite");
        match request.command {
            Cmd::RequestInvite {
                owner,
                channel,
                invitee_name,
                invitee_did,
                owner_did,
                ..
            } => {
                assert_eq!(
                    [owner, channel, invitee_name, invitee_did],
                    [
                        "agntcy/agentbridge/avatar",
                        "agntcy/agentbridge/review-room",
                        "agntcy/agentbridge/copilot",
                        "did:key:zPeer"
                    ]
                );
                assert_eq!(owner_did, None);
            }
            _ => panic!("expected request-invite subcommand"),
        }

        let request_with_owner_did = Cli::try_parse_from([
            "agentbridge",
            "request-invite",
            "--owner",
            "agntcy/agentbridge/avatar",
            "--channel",
            "agntcy/agentbridge/review-room",
            "--invitee-name",
            "agntcy/agentbridge/copilot",
            "--invitee-did",
            "did:key:zPeer",
            "--owner-did",
            "did:key:zOwner",
        ])
        .expect("parse request-invite with owner-did");
        match request_with_owner_did.command {
            Cmd::RequestInvite { owner_did, .. } => {
                assert_eq!(owner_did.as_deref(), Some("did:key:zOwner"));
            }
            _ => panic!("expected request-invite subcommand"),
        }
    }

    #[test]
    fn register_rejects_a_non_semver_version_and_a_non_http_advertise_url() {
        let base = ["agentbridge", "register", "--tool", "x"];
        let parse = |extra: &[&str]| {
            let mut args = base.to_vec();
            args.extend_from_slice(extra);
            Cli::try_parse_from(args)
        };

        assert!(parse(&["--version", "latest"]).is_err());
        assert!(parse(&["--version", "1.2.0"]).is_ok());
        assert!(parse(&["--advertise-url", "not-a-url"]).is_err());
        assert!(parse(&["--advertise-url", "ftp://host:21"]).is_err());
        assert!(parse(&["--advertise-url", ""]).is_err());
        assert!(parse(&["--advertise-url", "https://127.0.0.1:28443"]).is_ok());
        assert_eq!(
            parse_http_url("HTTPS://agent.example:8443").as_deref(),
            Ok("https://agent.example:8443"),
            "the scheme is lower-cased"
        );
        assert_eq!(
            parse_http_url("https:agent.example:8443").as_deref(),
            Ok("https://agent.example:8443"),
            "a slashless URL gets its //"
        );
        assert_eq!(
            parse_http_url("https://agent.example:8443/a2a").as_deref(),
            Ok("https://agent.example:8443/a2a")
        );
    }
}
