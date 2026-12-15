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


pub use super::concord_run::{coordinate, register};

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use agentbridge::adapters::generic_stdio::GenericStdioAdapter;
use agentbridge::concord::ioc_concord::agent::Event;
use agentbridge::concord::ioc_concord::protocol::Outcome;
use agentbridge::concord::ioc_concord::report::Report;
use agentbridge::concord::ioc_concord::schema::{parse_schema, validate_schema};
use agentbridge::concord::ioc_concord::tasks::Task;
use agentbridge::concord::node::Responder;
use agentbridge::{load_profile, CliAdapter, ProfileAdapter};
use anyhow::{anyhow, bail, Context};
use polis_identity::AgentIdentity;

use super::register::work_dir;

/// The agent id the coordinator proves itself as, whatever its session.
pub(super) const COORDINATOR: &str = "coordinator";

/// The harness for `tool`, as `register` opens it.
pub(super) fn open_adapter(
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
    let Some(profile) = load_profile(tool).map_err(|e| anyhow!("{e}"))? else {
        bail!("unknown tool type '{tool}'");
    };
    // As `register` refuses it: every call to the harness would fail.
    if profile.is_isolated() && super::record::config_root().is_none() {
        bail!(
            "profile '{tool}' runs isolated, and its config root comes from `--record`, which \
             --protocol concord does not take; use a profile without isolation"
        );
    }
    profile.extra_args().map_err(|e| anyhow!("{e}"))?;
    let id = profile.id.clone();
    Ok((
        id,
        Arc::new(ProfileAdapter::new(profile, work_dir(command))),
    ))
}

/// The agent id a member of the group proves itself as: its own, and
/// [`COORDINATOR`] for a coordinator (`coordinator-<SESSION>` too).
pub(super) fn auth_id(id: &str) -> &str {
    match id.strip_prefix(COORDINATOR) {
        Some(rest) if rest.is_empty() || rest.starts_with('-') => COORDINATOR,
        _ => id,
    }
}

/// The DID each of `peers` signs as, when this member can tell: from a human
/// seed, a member's key is derived from the agent id it proves, as this
/// member's own is, and its DID is pinned when the allow-list `admitted` has
/// it. A peer that is not pinned (its key injected with `POLIS_AGENT_KEY`, or
/// derived from another human's seed) is known by its first message.
pub(super) fn pinned_dids(
    seed: &[u8],
    admitted: &[&str],
    peers: &[String],
) -> HashMap<String, String> {
    peers
        .iter()
        .filter_map(|peer| {
            let did = AgentIdentity::derive(seed, auth_id(peer)).ok()?.did();
            admitted
                .contains(&did.as_str())
                .then(|| (peer.clone(), did))
        })
        .collect()
}

pub(super) fn event_line(event: &Event, verbose: bool) -> String {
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

/// An initiator that does not take part has no model to ask.
pub(super) struct NoModel;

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
pub(super) fn read_schema(value: Option<&str>) -> anyhow::Result<serde_json::Value> {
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
pub(super) fn agent_ids(agents: &[String]) -> anyhow::Result<Vec<String>> {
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

/// Print the report, write it when asked, and turn an aborted run into an
/// error.
pub(super) fn finish(report: &Report, path: Option<&str>) -> anyhow::Result<()> {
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

    #[test]
    fn a_bad_extra_args_value_is_refused_before_the_run_starts() {
        let _env = crate::commands::ScopedEnv::set("CLAUDE_CODE_ARGS", "--model \"oops");
        let error = open_adapter("claude-code", None, &[])
            .err()
            .expect("unbalanced quote")
            .to_string();
        assert_eq!(error, "CLAUDE_CODE_ARGS has an unbalanced quote");
    }

    #[test]
    fn an_isolated_profile_is_refused_as_register_refuses_it() {
        let error = open_adapter("claude-code-isolated", None, &[])
            .err()
            .expect("isolated")
            .to_string();
        assert!(error.contains("runs isolated"), "{error}");
        let (id, _adapter) = open_adapter("claude-code", None, &[]).unwrap();
        assert_eq!(id, "claude-code");
    }

    #[test]
    fn a_coordinator_proves_itself_as_the_coordinator_whatever_its_session() {
        assert_eq!(auth_id("coordinator"), "coordinator");
        assert_eq!(auth_id("coordinator-s1"), "coordinator");
        assert_eq!(auth_id("coordinators"), "coordinators");
        assert_eq!(auth_id("codex"), "codex");
    }

    #[test]
    fn a_peer_is_pinned_to_the_did_its_id_derives_when_the_allow_list_admits_it() {
        let seed = b"the human seed of this test";
        let did = |id: &str| AgentIdentity::derive(seed, id).unwrap().did();
        let (coordinator, codex) = (did("coordinator"), did("codex"));
        let elsewhere = AgentIdentity::derive(b"another human", "copilot")
            .unwrap()
            .did();
        let admitted = [coordinator.as_str(), codex.as_str(), elsewhere.as_str()];
        let pinned = pinned_dids(
            seed,
            &admitted,
            &names(&["coordinator-s1", "codex", "copilot"]),
        );
        assert_eq!(pinned.get("coordinator-s1"), Some(&coordinator));
        assert_eq!(pinned.get("codex"), Some(&codex));
        // copilot's key is another human's: this seed does not tell its DID
        assert_eq!(pinned.get("copilot"), None);
        assert!(pinned_dids(seed, &[], &names(&["codex"])).is_empty());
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
