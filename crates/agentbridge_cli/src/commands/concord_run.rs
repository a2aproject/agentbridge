// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! The runners of `--protocol concord`: they join or open a run over a live
//! SLIM node and wait for signals, so they run only in a live `register` or
//! `coordinate`. Their decisions (the schema, the agent ids, how an event is
//! written, the report) are in `concord.rs`, which is unit-tested.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use agentbridge::concord::ioc_concord::agent::{Agent, Event};
use agentbridge::concord::ioc_concord::wire::InitParams;
use agentbridge::concord::node::{
    ConcordInit, HarnessResponder, Node, NodeConfig, NodeError,
};
use agentbridge::CliAdapter;
use agentbridge_transport_slim::client_access::ClientAccess;
use anyhow::{anyhow, bail};

use super::concord::{
    agent_ids, event_line, finish, open_adapter, pinned_dids, read_schema, CoordinateOptions,
    MemberOptions, NoModel, COORDINATOR,
};
use super::concord_channel::{CollaborateChannel, CollaborateConfig};
use super::register::{agent_name, require_sandbox_enforced};

/// How long one broadcast may take before it is given up.
const BROADCAST_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a run may take, from its init, before a node gives up on it. The
/// run's own timers end it when a member falls silent; this ends one that
/// never settles.
const RUN_DEADLINE: Duration = Duration::from_secs(6 * 60 * 60);

fn node_config() -> NodeConfig {
    NodeConfig {
        deadline: Some(RUN_DEADLINE),
        ..NodeConfig::default()
    }
}

/// How a member joins the group: its connection to the SLIM node and the
/// identity it proves, as `register` does for its A2A listener.
fn collaborate_config(
    name_id: &str,
    auth_id: &str,
    endpoint: &str,
    peers: &[String],
) -> anyhow::Result<CollaborateConfig> {
    let access = ClientAccess::from_env(Some(auth_id)).map_err(|e| anyhow!("{e}"))?;
    let auth = agentbridge_transport_slim::auth::require_did_auth_from_env(auth_id)
        .map_err(|e| anyhow!("SLIM auth error: {e}"))?;
    let mut config = CollaborateConfig::new(
        access.client_config(endpoint).map_err(|e| anyhow!("{e}"))?,
        auth,
        name_id,
        peers,
    );
    config.timeout = Some(BROADCAST_TIMEOUT);
    config.peer_dids = peer_dids(peers);
    let unpinned: Vec<&str> = peers
        .iter()
        .filter(|peer| !config.peer_dids.contains_key(*peer))
        .map(String::as_str)
        .collect();
    if !unpinned.is_empty() {
        eprintln!(
            "⚠️  No DID is known ahead for {}: each is taken to be the first member \
             that writes in its name.",
            unpinned.join(", ")
        );
    }
    Ok(config)
}

/// [`pinned_dids`] with the seed and the allow-list of the environment. None
/// without a seed: an agent given its key alone cannot tell another's.
fn peer_dids(peers: &[String]) -> HashMap<String, String> {
    let Some(seed) = std::env::var("POLIS_HUMAN_SEED")
        .ok()
        .filter(|seed| !seed.trim().is_empty())
    else {
        return HashMap::new();
    };
    let admitted = std::env::var("SLIM_MEMBER_DIDS").unwrap_or_default();
    let admitted: Vec<&str> = admitted
        .split(',')
        .map(str::trim)
        .filter(|did| !did.is_empty())
        .collect();
    pinned_dids(seed.as_bytes(), &admitted, peers)
}

/// `register --protocol concord`: join the group and take part in the run
/// that arrives, with the harness as the model. Returns when it ends.
pub fn register(opts: MemberOptions<'_>) -> anyhow::Result<()> {
    let endpoint = opts
        .slim_endpoint
        .ok_or_else(|| anyhow!("--protocol concord needs --slim-endpoint"))?;
    if opts.peers.is_empty() {
        bail!(
            "--protocol concord needs --peer-agent-ids: the other members of the group, \
             and the coordinator"
        );
    }
    // The harness reads what the peers write and acts on it, as it does for
    // a task: the same sandbox requirement as the A2A listener.
    require_sandbox_enforced(opts.tool, endpoint).map_err(|e| anyhow!("{e}"))?;
    let (profile, adapter) = open_adapter(opts.tool, opts.command, opts.args)?;
    // The id in the group is `--name`, else the tool's profile id.
    let id = agent_name(opts.name, None, &profile)?.id;
    eprintln!(
        "⚠️  What the other members write is read by the local '{}' CLI tool, as part of \
         its prompt. Only join groups of trusted peers.",
        opts.tool
    );

    let config = collaborate_config(&id, &id, endpoint, opts.peers)?;
    let channel = CollaborateChannel::connect(config).map_err(|e| anyhow!("{e}"))?;
    let stopping = channel.stopping();
    println!("Joined the CONCORD group as {id}; waiting for a run. Press Ctrl-C to stop.");
    let mut node = Node::new(
        Agent::new(&id)?,
        channel,
        HarnessResponder::new(Arc::clone(&adapter)),
        node_config(),
    );
    node.observe(move |event| log_event(event, opts.verbose));
    stop_on_signal(node.stop_flag(), stopping, adapter);
    match node.run() {
        Ok(report) => finish(&report, None),
        Err(NodeError::Stopped) => {
            eprintln!("Stopped before the run ended.");
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

/// One line on stderr for an event of the run: its name and what it
/// carries, cut short unless `verbose`.
fn log_event(event: &Event, verbose: bool) {
    eprintln!("{}", event_line(event, verbose));
}

/// On Ctrl-C or SIGTERM, tell the node and its channel to stop and kill the
/// harness call in flight, so that no child outlives the agent.
fn stop_on_signal(
    stop: Arc<AtomicBool>,
    stopping: Arc<AtomicBool>,
    adapter: Arc<dyn CliAdapter>,
) {
    let on_stop = Arc::clone(&stop);
    let for_adapter = Arc::clone(&adapter);
    let spawned = std::thread::Builder::new()
        .name("concord-signals".into())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(wait_for_signal());
            on_stop.store(true, Ordering::SeqCst);
            stopping.store(true, Ordering::SeqCst);
            for_adapter.kill_in_flight();
            eprintln!("Stopping. Press Ctrl-C again to quit at once.");
            // telling the group waits on the SLIM node, which may be gone
            runtime.block_on(wait_for_signal());
            std::process::exit(130);
        });
    if spawned.is_err() {
        eprintln!("Could not watch for Ctrl-C: the harness may outlive this process.");
    }
}

#[cfg(unix)]
async fn wait_for_signal() {
    use tokio::signal::unix::{signal, SignalKind};
    let Ok(mut term) = signal(SignalKind::terminate()) else {
        let _ = tokio::signal::ctrl_c().await;
        return;
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}

#[cfg(not(unix))]
async fn wait_for_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

/// `coordinate --protocol concord`: open a run among `agents`, wait for it
/// to end, and report how. The initiator has no model: the anchors are
/// given, and the schema is open text unless `--schema` says otherwise.
pub fn coordinate(opts: CoordinateOptions<'_>) -> anyhow::Result<()> {
    let participants = agent_ids(opts.agents)?;
    if participants.len() < 2 {
        bail!("--protocol concord needs --agents: at least two agent ids");
    }
    let reject = opts
        .reject
        .ok_or_else(|| anyhow!("--protocol concord needs --reject"))?;
    let ideal = opts
        .ideal
        .ok_or_else(|| anyhow!("--protocol concord needs --ideal"))?;
    let schema = read_schema(opts.schema)?;
    if let Some(threshold) = opts.threshold {
        match threshold.trim().parse::<f64>() {
            Ok(t) if t > 0.0 && t <= 1.0 => {}
            _ => bail!("--threshold must be a number above 0 and at most 1, not '{threshold}'"),
        }
    }

    // The members name this id among their peers to reach the coordinator.
    let id = match opts.session {
        Some(session) => format!("{COORDINATOR}-{session}"),
        None => COORDINATOR.to_string(),
    };
    if participants.contains(&id) {
        bail!(
            "--agents names the coordinator ('{id}'), which has no model and takes no part \
             in the run"
        );
    }
    let config = collaborate_config(&id, COORDINATOR, opts.slim_endpoint, &participants)?;
    let channel = CollaborateChannel::connect(config).map_err(|e| anyhow!("{e}"))?;
    let mut node = Node::new(Agent::new(&id)?, channel, NoModel, node_config());
    node.observe(|event| log_event(event, false));

    println!("Frame of the run:");
    println!("  x_reject:  {reject}");
    println!("  x_ideal:   {ideal}");
    println!("  schema:    {schema}");
    if let Some(threshold) = opts.threshold {
        println!("  threshold: {threshold}");
    }

    let mut params = InitParams::default();
    if let Some(threshold) = opts.threshold {
        params = params.satisfaction_threshold(threshold);
    }
    if let Some(budget) = opts.budget {
        params = params.budget(budget);
    }
    if let Some(timeout) = opts.timeout {
        params = params.timeout(timeout);
    }
    if let Some(retries) = opts.retries {
        params = params.retries(retries);
    }
    let init = ConcordInit {
        participants: participants.clone(),
        context: opts.goal.to_string(),
        x_reject: reject.to_string(),
        x_ideal: ideal.to_string(),
        schema,
        params,
    };

    println!(
        "Opening a CONCORD run as {id} among {}. The members must already be running.",
        participants.join(", ")
    );
    node.start(&init)?;
    // No signal handler stops the initiator, so the run ends or fails.
    finish(&node.run()?, opts.report)
}
