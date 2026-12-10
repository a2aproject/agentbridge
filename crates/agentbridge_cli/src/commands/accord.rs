// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! `--protocol accord`: align specialists on one shared model with ACCORD.
//!
//! `register --protocol accord` turns a harness into a specialist that
//! answers the requests of an initiator. `coordinate --protocol accord` drives
//! a run with no model of its own and reports the locked Intent Contract. The
//! specialists are reached as `coordinate` reaches a `slim:<name>` agent: a
//! signed task per request, ACCORD's text as its body. See
//! `agentbridge::accord`.

const NOT_BUILT: &str =
    "this agentbridge was built without ACCORD: rebuild with `--features accord`";

/// Whether this build can run `--protocol accord`: the error says how to get it
/// when it cannot.
pub fn ensure_enabled() -> anyhow::Result<()> {
    if cfg!(feature = "accord") {
        Ok(())
    } else {
        anyhow::bail!(NOT_BUILT)
    }
}

/// What `coordinate --protocol accord` is given.
#[cfg_attr(not(feature = "accord"), allow(dead_code))]
pub struct CoordinateOptions<'a> {
    /// The task, as the specialists read it.
    pub goal: &'a str,
    /// The specialists, as `slim:<name>` specs.
    pub agents: &'a [String],
    /// The terms the specialists define in GROUND.
    pub key_terms: &'a [String],
    pub slim_endpoint: &'a str,
    pub session: Option<String>,
    pub report: Option<&'a str>,
    /// dir-runtime to look the specialists up in, as for `coordinate`.
    pub runtime: &'a str,
}

#[cfg(feature = "accord")]
pub use enabled::coordinate;

// What `--protocol both` runs ACCORD with.
#[cfg(all(feature = "accord", feature = "concord"))]
pub use enabled::{report, run, Outcome};

#[cfg(not(feature = "accord"))]
pub fn coordinate(_: CoordinateOptions<'_>) -> anyhow::Result<()> {
    ensure_enabled()
}

#[cfg(feature = "accord")]
mod enabled {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use agentbridge::accord::initiator::{self, Brief, Event, Locked, Specialists};
    use agentbridge::mas::{Epoch, PatternKind};
    use agentbridge_mas::experiments::{LiveA2ATaskAdapter, LiveA2ATaskAdapterConfig};
    use agentbridge_mas::{TaskAdapter, TaskEnvelope};
    use serde_json::{json, Value};

    use super::super::coordinate::{
        check_binding_for_slim_agents, slim_peer_configs, COORDINATOR_AGENT_ID,
    };
    use super::super::egress::caller_adapter;
    use super::CoordinateOptions;

    /// What a run of ACCORD came to.
    pub struct Outcome {
        pub session: String,
        pub specialists: Vec<String>,
        pub key_terms: Vec<String>,
        pub locked: Locked,
    }

    /// `coordinate --protocol accord`: run ACCORD with the specialists to the
    /// lock, and report the contract.
    pub fn coordinate(opts: CoordinateOptions<'_>) -> anyhow::Result<()> {
        let outcome = run(&opts)?;
        if let Some(path) = opts.report {
            let doc = report(&outcome, opts.goal);
            std::fs::write(path, serde_json::to_string_pretty(&doc)? + "\n")
                .map_err(|e| anyhow::anyhow!("failed to write report to {path}: {e}"))?;
        }
        Ok(())
    }

    /// Run ACCORD with the specialists to the lock, and print the contract.
    pub fn run(opts: &CoordinateOptions<'_>) -> anyhow::Result<Outcome> {
        let CoordinateOptions {
            goal,
            agents,
            key_terms,
            slim_endpoint,
            session,
            runtime,
            ..
        } = opts;
        let terms = clean_terms(key_terms)?;

        let session = session
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        println!("session={session}");
        check_binding_for_slim_agents(agents, || {
            agentbridge::human_binding::Choice::from_env(COORDINATOR_AGENT_ID)
        })?;
        let peers = slim_peer_configs(agents, slim_endpoint, &session, runtime)?;
        let names: Vec<String> = peers.iter().map(|(name, _)| name.clone()).collect();
        let transport = Slim::new(peers, &session);

        let locked = initiator::run(
            &Brief {
                specialists: &names,
                key_terms: &terms,
                task: goal,
            },
            &transport,
            &mut |event| println!("{}", describe(&event)),
        )?;
        println!("\n{}", summary(&locked));
        Ok(Outcome {
            session,
            specialists: names,
            key_terms: terms,
            locked,
        })
    }

    /// The key terms as the library takes them: trimmed, none of them empty.
    fn clean_terms(key_terms: &[String]) -> anyhow::Result<Vec<String>> {
        let terms: Vec<String> = key_terms.iter().map(|t| t.trim().to_string()).collect();
        if terms.is_empty() || terms.iter().any(String::is_empty) {
            anyhow::bail!("--key-terms needs at least one term, and no term can be empty");
        }
        Ok(terms)
    }

    /// The specialists, reached as `coordinate` reaches a `slim:` agent: one
    /// caller each, all of the run in one A2A context.
    struct Slim {
        callers: Vec<(String, LiveA2ATaskAdapter)>,
        next: AtomicUsize,
    }

    impl Slim {
        fn new(peers: Vec<(String, LiveA2ATaskAdapterConfig)>, session: &str) -> Self {
            Self {
                callers: peers
                    .into_iter()
                    .map(|(name, config)| {
                        let caller =
                            caller_adapter(config).with_context_id(Some(session.to_string()));
                        (name, caller)
                    })
                    .collect(),
                next: AtomicUsize::new(0),
            }
        }

        /// One request: a task of its own, and the text its reply carries.
        fn send(&self, agent: &str, request: &str) -> Result<String, String> {
            let (_, caller) = self
                .callers
                .iter()
                .find(|(name, _)| name == agent)
                .ok_or_else(|| format!("no caller for '{agent}'"))?;
            let n = self.next.fetch_add(1, Ordering::SeqCst);
            caller.dispatch(TaskEnvelope {
                task_id: format!("accord-{n}"),
                // the envelope names a coordination pattern, which ACCORD has none of
                pattern: PatternKind::Development,
                epoch: Epoch(0),
                correlation_id: None,
                body: request.as_bytes().to_vec(),
            })?;
            caller
                .dispatches()?
                .last()
                .map(|record| record.response.clone())
                .ok_or_else(|| "the task left no reply".to_string())
        }
    }

    impl Specialists for Slim {
        fn ask(&self, requests: &[(String, String)]) -> Vec<Result<String, String>> {
            std::thread::scope(|scope| {
                let sent: Vec<_> = requests
                    .iter()
                    .map(|(agent, request)| scope.spawn(move || self.send(agent, request)))
                    .collect();
                sent.into_iter()
                    .map(|handle| {
                        handle
                            .join()
                            .unwrap_or_else(|_| Err("the send panicked".to_string()))
                    })
                    .collect()
            })
        }
    }

    fn describe(event: &Event<'_>) -> String {
        match event {
            Event::Asking { phase, agents } => {
                format!("[accord] {phase} → {}", agents.join(", "))
            }
            Event::Refused { agent, reason } => {
                format!("[accord] {agent}: {reason} Asking again.")
            }
        }
    }

    /// What a locked run says, for the terminal.
    pub(super) fn summary(locked: &Locked) -> String {
        let contract = &locked.contract;
        let list = |value: &Value, key: &str| -> Vec<String> {
            value
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .map(|item| item[key].as_str().unwrap_or("?").to_string())
                        .collect()
                })
                .unwrap_or_default()
        };
        let frame = contract["problem_frame"].as_array().map_or(0, Vec::len);
        let confirmed = contract["problem_frame"].as_array().map_or(0, |atoms| {
            atoms
                .iter()
                .filter(|a| a["support"].as_u64() > Some(1))
                .count()
        });
        let mut out = vec![format!(
            "ACCORD locked the Intent Contract in {} rounds.",
            locked.rounds
        )];
        out.push(format!(
            "Roster: {}",
            list(&contract["roster"], "identity").join(", ")
        ));
        out.push(format!(
            "Problem frame: {frame} atoms, {confirmed} confirmed by more than one specialist"
        ));
        for term in contract["glossary"].as_array().into_iter().flatten() {
            out.push(format!(
                "Glossary: {} ({})",
                term["term"].as_str().unwrap_or("?"),
                term["status"].as_str().unwrap_or("?")
            ));
        }
        let checks = contract["verifiable_objective"]["checks"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        out.push(format!("Acceptance checks: {}", checks.len()));
        for check in &checks {
            out.push(format!(
                "  [{}] {} (for: {})",
                check["assigned_to"].as_str().unwrap_or("?"),
                check["criterion"].as_str().unwrap_or("?"),
                check["atom"].as_str().unwrap_or("?")
            ));
        }
        if locked.flagged.is_empty() {
            out.push("Flagged items: none".to_string());
        } else {
            out.push("Flagged items:".to_string());
            out.extend(locked.flagged.iter().map(|item| format!("  - {item}")));
        }
        out.join("\n")
    }

    /// What `--report` writes.
    pub fn report(outcome: &Outcome, goal: &str) -> Value {
        json!({
            "protocol": "accord",
            "session": outcome.session,
            "goal": goal,
            "specialists": outcome.specialists,
            "key_terms": outcome.key_terms,
            "rounds": outcome.locked.rounds,
            "contract": outcome.locked.contract,
            "flagged_items": outcome.locked.flagged,
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn locked() -> Locked {
            let contract = json!({
                "status": "INTENT-LOCKED",
                "roster": [{"identity": "ops"}, {"identity": "dev"}],
                "problem_frame": [
                    {"text": "a", "support": 2},
                    {"text": "b", "support": 1}
                ],
                "glossary": [{"term": "latency", "status": "agreed"}],
                "verifiable_objective": {"checks": [
                    {"atom": "a", "criterion": "load test", "assigned_to": "ops"}
                ]},
                "flagged_items": ["coverage_untested: x"]
            });
            Locked {
                contract,
                flagged: vec!["coverage_untested: x".to_string()],
                rounds: 6,
            }
        }

        #[test]
        fn the_summary_says_what_was_locked_and_what_is_flagged() {
            let text = summary(&locked());
            assert!(
                text.contains("locked the Intent Contract in 6 rounds"),
                "{text}"
            );
            assert!(text.contains("Roster: ops, dev"));
            assert!(text.contains("2 atoms, 1 confirmed by more than one specialist"));
            assert!(text.contains("Glossary: latency (agreed)"));
            assert!(text.contains("[ops] load test (for: a)"));
            assert!(text.contains("  - coverage_untested: x"));
        }

        #[test]
        fn a_contract_with_nothing_flagged_says_so() {
            let mut run = locked();
            run.flagged.clear();
            assert!(summary(&run).contains("Flagged items: none"));
        }

        #[test]
        fn the_report_holds_the_run_and_the_whole_contract() {
            let doc = report(
                &Outcome {
                    session: "s1".to_string(),
                    specialists: vec!["ops".to_string(), "dev".to_string()],
                    key_terms: vec!["latency".to_string()],
                    locked: locked(),
                },
                "cut latency",
            );
            assert_eq!(doc["protocol"], "accord");
            assert_eq!(doc["session"], "s1");
            assert_eq!(doc["goal"], "cut latency");
            assert_eq!(doc["specialists"], json!(["ops", "dev"]));
            assert_eq!(doc["key_terms"], json!(["latency"]));
            assert_eq!(doc["contract"]["status"], "INTENT-LOCKED");
            assert_eq!(doc["flagged_items"], json!(["coverage_untested: x"]));
        }

        #[test]
        fn key_terms_are_trimmed_and_none_is_empty() {
            let terms = ["  latency ".to_string(), "error rate".to_string()];
            assert_eq!(clean_terms(&terms).unwrap(), ["latency", "error rate"]);
            assert!(clean_terms(&[]).is_err());
            assert!(clean_terms(&["latency".to_string(), "  ".to_string()]).is_err());
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(feature = "accord"))]
    #[test]
    fn without_the_feature_the_commands_say_how_to_get_it() {
        let error = super::ensure_enabled().unwrap_err().to_string();
        assert!(error.contains("--features accord"), "{error}");
        let error = super::coordinate(super::CoordinateOptions {
            goal: "g",
            agents: &[],
            key_terms: &[],
            slim_endpoint: "127.0.0.1:1",
            session: None,
            report: None,
            runtime: "localhost:8888",
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("--features accord"), "{error}");
    }

    #[cfg(feature = "accord")]
    #[test]
    fn with_the_feature_the_register_command_is_enabled() {
        assert!(super::ensure_enabled().is_ok());
    }
}
