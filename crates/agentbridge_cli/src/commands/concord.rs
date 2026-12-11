// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! `--protocol concord`: negotiate one outcome with CONCORD.
//!
//! `register --protocol concord` turns a harness into a member of the group:
//! it runs a node that answers what the run asks of it. `coordinate
//! --protocol concord` opens a run and reports how it ended. Every member
//! holds its own copy of the run, and they exchange messages over A2A
//! Collaborate on SLIM. See `agentbridge::concord`.

/// A protocol `register` and `coordinate` can run besides their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Protocol {
    /// Negotiate one outcome that every participant rates above a threshold.
    Concord,
}

/// What `register --protocol concord` is given.
pub struct MemberOptions<'a> {
    pub tool: &'a str,
    /// The agent's id in the group: `--name`, else the tool's profile id.
    pub name: Option<&'a str>,
    pub command: Option<&'a str>,
    pub args: &'a [String],
    pub slim_endpoint: Option<&'a str>,
    /// The agent ids of the other members of the group, the coordinator
    /// included.
    pub peers: &'a [String],
    /// Print the whole of every event, not a line of it.
    pub verbose: bool,
}

/// What `coordinate --protocol concord` is given.
pub struct CoordinateOptions<'a> {
    /// The problem, as every participant reads it.
    pub goal: &'a str,
    pub agents: &'a [String],
    pub reject: Option<&'a str>,
    pub ideal: Option<&'a str>,
    /// `default` or `open`, a list of options, or a JSON Schema inline or in
    /// a file. Without one, a candidate is open text.
    pub schema: Option<&'a str>,
    pub threshold: Option<&'a str>,
    pub budget: Option<i64>,
    pub timeout: Option<i64>,
    pub retries: Option<i64>,
    pub slim_endpoint: &'a str,
    pub session: Option<&'a str>,
    pub report: Option<&'a str>,
}

pub use enabled::{coordinate, register};

mod enabled {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use agentbridge::adapters::generic_stdio::GenericStdioAdapter;
    use agentbridge::concord::ioc_concord::agent::{Agent, Event};
    use agentbridge::concord::ioc_concord::protocol::Outcome;
    use agentbridge::concord::ioc_concord::report::Report;
    use agentbridge::concord::ioc_concord::schema::{parse_schema, validate_schema};
    use agentbridge::concord::ioc_concord::tasks::Task;
    use agentbridge::concord::ioc_concord::wire::InitParams;
    use agentbridge::concord::node::{
        ConcordInit, HarnessResponder, Node, NodeConfig, NodeError, Responder,
    };
    use agentbridge::{open_profile_adapter, CliAdapter};
    use agentbridge_transport_slim::client_access::ClientAccess;
    use anyhow::{anyhow, bail, Context};

    use super::super::concord_channel::{CollaborateChannel, CollaborateConfig};
    use super::super::register::{agent_name, require_sandbox_enforced, work_dir};
    use super::{CoordinateOptions, MemberOptions};

    /// How long one broadcast may take before it is given up.
    const BROADCAST_TIMEOUT: Duration = Duration::from_secs(30);

    /// The agent id the coordinator proves itself as, as for `coordinate`.
    const COORDINATOR: &str = "coordinator";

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
        let mut config =
            CollaborateConfig::new(access.client_config(endpoint), auth, name_id, peers);
        config.timeout = Some(BROADCAST_TIMEOUT);
        Ok(config)
    }

    /// The harness for `tool`, as `register` opens it.
    fn open_adapter(
        tool: &str,
        command: Option<&str>,
        args: &[String],
    ) -> anyhow::Result<(String, Arc<dyn CliAdapter>)> {
        if tool == "generic-stdio" {
            let command = command
                .ok_or_else(|| anyhow!("--command is required for tool type 'generic-stdio'"))?;
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let adapter = GenericStdioAdapter::spawn(tool, command, &args)?;
            return Ok((tool.to_string(), Arc::new(adapter)));
        }
        let spec = format!("{tool}:{}", work_dir(command).display());
        match open_profile_adapter(&spec).map_err(|e| anyhow!("{e}"))? {
            Some((id, adapter)) => Ok((id, Arc::new(adapter))),
            None => bail!("unknown tool type '{tool}'"),
        }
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
        println!("Joined the CONCORD group as {id}; waiting for a run. Press Ctrl-C to stop.");
        let mut node = Node::new(
            Agent::new(&id)?,
            channel,
            HarnessResponder::new(Arc::clone(&adapter)),
            NodeConfig::default(),
        );
        node.observe(move |event| log_event(event, opts.verbose));
        stop_on_signal(node.stop_flag(), adapter);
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

    fn event_line(event: &Event, verbose: bool) -> String {
        const SHORT: usize = 120;
        let details = serde_json::Value::Object(event.details.clone()).to_string();
        let details = if verbose || details.chars().count() <= SHORT {
            details
        } else {
            let cut: String = details.chars().take(SHORT).collect();
            format!("{cut}…")
        };
        format!("concord: {} {details}", event.event)
    }

    /// On Ctrl-C or SIGTERM, tell the node to stop and kill the harness call
    /// in flight, so that no child outlives the agent.
    fn stop_on_signal(stop: Arc<AtomicBool>, adapter: Arc<dyn CliAdapter>) {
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
                for_adapter.kill_in_flight();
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

    /// An initiator that does not take part has no model to ask.
    struct NoModel;

    impl Responder for NoModel {
        fn respond(&mut self, task: &Task, _prompt: &str) -> Result<String, String> {
            Err(format!(
                "the coordinator is asked for a {} task, which is not its to answer",
                task.kind()
            ))
        }
    }

    /// A candidate that is open text.
    fn open_schema() -> serde_json::Value {
        serde_json::json!({"type": "string", "description": "one option, in plain words"})
    }

    /// The candidate schema `--schema` names: open text when it says `default`
    /// or `open` or is absent, a closed list when it is a list of options, else
    /// JSON Schema, inline or in a file.
    fn read_schema(value: Option<&str>) -> anyhow::Result<serde_json::Value> {
        let value = match value.map(str::trim) {
            None | Some("default" | "open") => return Ok(open_schema()),
            Some(value) => value,
        };
        let text = if value.starts_with('{') {
            value.to_string()
        } else if Path::new(value).is_file() {
            std::fs::read_to_string(value).with_context(|| format!("reading {value}"))?
        } else if value.contains(',') {
            let options: Vec<&str> = value.split(',').map(str::trim).collect();
            let schema = serde_json::json!({ "enum": options });
            validate_schema(&schema, "--schema")
                .map_err(|e| anyhow!("--schema as a list of options: {e}"))?;
            return Ok(schema);
        } else {
            bail!(
                "--schema is not `default`, a list of at least two options (a,b,c), a JSON \
                 Schema or the path of one"
            );
        };
        parse_schema(&text, "--schema").map_err(|e| anyhow!("{e}"))
    }

    /// The agent ids `--agents` names: `a` or `slim:a`, any other spec is not
    /// a member of a group.
    fn agent_ids(agents: &[String]) -> anyhow::Result<Vec<String>> {
        agents
            .iter()
            .map(|spec| {
                let id = spec.strip_prefix("slim:").unwrap_or(spec).trim();
                if id.is_empty() || id.contains([':', '@', '/']) {
                    bail!("--protocol concord takes agent ids, `a` or `slim:a`, and not '{spec}'");
                }
                Ok(id.to_string())
            })
            .collect()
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
        let mut node = Node::new(Agent::new(&id)?, channel, NoModel, NodeConfig::default());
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

    /// Print the report, write it when asked, and turn an aborted run into an
    /// error.
    fn finish(report: &Report, path: Option<&str>) -> anyhow::Result<()> {
        let json = serde_json::to_string_pretty(report)?;
        println!("{json}");
        if let Some(path) = path {
            std::fs::write(path, &json).with_context(|| format!("writing {path}"))?;
        }
        if report.outcome == Some(Outcome::Aborted) {
            bail!("the run was aborted: {:?}", report.reason);
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn options<'a>(agents: &'a [String]) -> CoordinateOptions<'a> {
            CoordinateOptions {
                goal: "pick one",
                agents,
                reject: Some("nothing is decided"),
                ideal: Some("everyone is satisfied"),
                schema: None,
                threshold: None,
                budget: None,
                timeout: None,
                retries: None,
                slim_endpoint: "127.0.0.1:1",
                session: None,
                report: None,
            }
        }

        fn names(ids: &[&str]) -> Vec<String> {
            ids.iter().map(ToString::to_string).collect()
        }

        fn event(name: &str, details: serde_json::Value) -> Event {
            use agentbridge::concord::ioc_concord::event::EventKind;
            use agentbridge::concord::ioc_concord::state::Role;
            Event {
                event: name.to_string(),
                at: 0.0,
                kind: EventKind::Started {
                    participants: vec!["a".to_string()],
                    run_id: "r1".to_string(),
                    role: Role::Initiator,
                },
                details: details.as_object().unwrap().clone(),
            }
        }

        fn report(outcome: Outcome) -> Report {
            use agentbridge::concord::ioc_concord::report::{
                Compared, MismatchSummary, ReportStatus,
            };
            use agentbridge::concord::ioc_concord::state::Abort;
            let aborted = outcome == Outcome::Aborted;
            Report {
                run_id: "r1".to_string(),
                outcome: Some(outcome),
                winner: None,
                scores: Default::default(),
                shortfall: Default::default(),
                rounds: None,
                reason: aborted.then(|| Abort {
                    reason: "a member did not answer".to_string(),
                    agent: None,
                    superseded_by: None,
                    note: None,
                }),
                results_compared: Compared {
                    reporter: "a".to_string(),
                    result: None,
                    matches: None,
                },
                mismatches: MismatchSummary {
                    sent: 0,
                    received: Vec::new(),
                },
                status: if aborted {
                    ReportStatus::Aborted
                } else {
                    ReportStatus::Unverified
                },
            }
        }

        #[test]
        fn an_event_is_a_line_with_its_name_and_details() {
            let line = event_line(&event("sent", serde_json::json!({"to": "b"})), false);
            assert_eq!(line, r#"concord: sent {"to":"b"}"#);
        }

        #[test]
        fn long_details_are_cut_unless_verbose() {
            let long = "x".repeat(300);
            let event = event("recorded", serde_json::json!({ "text": long }));
            let short = event_line(&event, false);
            assert!(short.ends_with('…'), "{short}");
            assert!(short.chars().count() < 160, "{short}");
            let whole = event_line(&event, true);
            assert!(whole.contains(&long), "{whole}");
        }

        #[test]
        fn the_initiator_has_no_model_to_ask() {
            use agentbridge::concord::ioc_concord::tasks::ScoreTask;
            let task = Task::Score(ScoreTask {
                run_id: "r1".to_string(),
                candidates: Vec::new(),
            });
            let error = NoModel.respond(&task, "rate these").unwrap_err();
            assert!(error.contains("score"), "{error}");
        }

        #[test]
        fn a_finished_run_is_reported_and_written_when_asked() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("report.json");
            finish(&report(Outcome::Success), path.to_str()).unwrap();
            let written: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            assert_eq!(written["run_id"], "r1");
            assert_eq!(written["outcome"], "SUCCESS");
            finish(&report(Outcome::Success), None).unwrap();
        }

        #[test]
        fn an_aborted_run_is_an_error_and_its_report_is_still_written() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("report.json");
            let error = finish(&report(Outcome::Aborted), path.to_str())
                .unwrap_err()
                .to_string();
            assert!(error.contains("aborted"), "{error}");
            assert!(path.is_file());
        }

        #[test]
        fn a_report_that_cannot_be_written_is_an_error_naming_the_path() {
            let error = finish(&report(Outcome::Success), Some("/no/such/dir/report.json"))
                .unwrap_err()
                .to_string();
            assert!(error.contains("/no/such/dir/report.json"), "{error}");
        }

        #[test]
        fn a_generic_harness_needs_its_command() {
            let error = open_adapter("generic-stdio", None, &[])
                .err()
                .expect("no command")
                .to_string();
            assert!(error.contains("--command"), "{error}");
        }

        #[test]
        fn a_tool_that_is_not_known_is_refused() {
            let error = open_adapter("no-such-tool", None, &[])
                .err()
                .expect("unknown tool")
                .to_string();
            assert!(error.contains("no-such-tool"), "{error}");
        }

        #[cfg(unix)]
        #[test]
        fn a_generic_harness_is_the_command_it_names() {
            let (id, _adapter) = open_adapter("generic-stdio", Some("cat"), &[]).unwrap();
            assert_eq!(id, "generic-stdio");
        }

        #[test]
        fn the_open_schema_is_one_the_library_accepts() {
            validate_schema(&open_schema(), "--schema").unwrap();
        }

        #[test]
        fn a_schema_is_open_text_unless_it_says_otherwise() {
            for value in [None, Some("default"), Some("open"), Some(" open ")] {
                assert_eq!(read_schema(value).unwrap(), open_schema(), "{value:?}");
            }
        }

        #[test]
        fn a_schema_is_a_list_of_options_inline_json_or_a_file() {
            let list = read_schema(Some("use a queue, use a table")).unwrap();
            assert_eq!(
                list,
                serde_json::json!({"enum": ["use a queue", "use a table"]})
            );

            let inline =
                read_schema(Some(r#"{"type":"string","description":"one city"}"#)).unwrap();
            assert_eq!(inline["description"], "one city");

            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("schema.json");
            std::fs::write(
                &path,
                r#"{"type":"string","maxLength":20,"description":"a city"}"#,
            )
            .unwrap();
            let from_file = read_schema(path.to_str()).unwrap();
            assert_eq!(from_file["maxLength"], 20);
        }

        #[test]
        fn a_schema_that_is_none_of_these_is_refused_with_the_reason() {
            for value in ["one", "not json and not a file", "a,a", "a,", "{}"] {
                let error = read_schema(Some(value)).unwrap_err().to_string();
                assert!(error.contains("--schema"), "{value}: {error}");
            }
        }

        #[test]
        fn agents_are_ids_with_or_without_slim() {
            assert_eq!(agent_ids(&names(&["a", "slim:b"])).unwrap(), ["a", "b"]);
            for spec in ["claude-code:/x", "slim:b@host:1", "slim:", ""] {
                let error = agent_ids(&names(&[spec])).unwrap_err().to_string();
                assert!(error.contains("agent ids"), "{spec}: {error}");
            }
        }

        #[test]
        fn the_coordinator_cannot_be_one_of_the_agents() {
            let agents = names(&["a", "coordinator"]);
            let error = coordinate(options(&agents)).unwrap_err().to_string();
            assert!(error.contains("coordinator"), "{error}");

            let mut opts = options(&agents);
            let with_session = names(&["a", "coordinator-s1"]);
            opts.agents = &with_session;
            opts.session = Some("s1");
            let error = coordinate(opts).unwrap_err().to_string();
            assert!(error.contains("coordinator-s1"), "{error}");
        }

        #[test]
        fn a_threshold_is_checked_before_anything_is_connected() {
            let agents = names(&["a", "b"]);
            for threshold in ["0", "1.5", "-0.2", "high"] {
                let mut opts = options(&agents);
                opts.threshold = Some(threshold);
                let error = coordinate(opts).unwrap_err().to_string();
                assert!(error.contains("--threshold"), "{threshold}: {error}");
            }
        }

        #[test]
        fn a_run_needs_two_participants() {
            let one = names(&["a"]);
            let error = coordinate(options(&one)).unwrap_err().to_string();
            assert!(error.contains("--agents"), "{error}");
        }

        #[test]
        fn the_anchors_are_required() {
            let two = names(&["a", "b"]);
            for (flag, mut opts) in [("--reject", options(&two)), ("--ideal", options(&two))] {
                match flag {
                    "--reject" => opts.reject = None,
                    _ => opts.ideal = None,
                }
                let error = coordinate(opts).unwrap_err().to_string();
                assert!(error.contains(flag), "{flag}: {error}");
            }
        }

        #[test]
        fn a_member_needs_an_endpoint_and_peers_before_anything_else() {
            let peers = names(&["b"]);
            let no_endpoint = register(MemberOptions {
                tool: "claude-code",
                name: None,
                command: None,
                args: &[],
                slim_endpoint: None,
                peers: &peers,
                verbose: false,
            })
            .unwrap_err()
            .to_string();
            assert!(no_endpoint.contains("--slim-endpoint"), "{no_endpoint}");

            let no_peers = register(MemberOptions {
                tool: "claude-code",
                name: None,
                command: None,
                args: &[],
                slim_endpoint: Some("127.0.0.1:1"),
                peers: &[],
                verbose: false,
            })
            .unwrap_err()
            .to_string();
            assert!(no_peers.contains("--peer-agent-ids"), "{no_peers}");
        }
    }
}
