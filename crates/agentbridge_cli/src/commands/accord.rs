// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! `--protocol accord`: align specialists on one shared model with ACCORD.
//!
//! `register --protocol accord` turns a harness into a specialist that
//! answers the requests of an initiator. `coordinate --protocol accord` drives
//! a run with no model of its own and reports the locked Intent Contract. The
//! specialists are reached as `coordinate` reaches a `slim:<name>` agent: a
//! signed task per request, ACCORD's text as its body. The initiator reaches a
//! specialist by its SLIM name, which its lease on this host gives. See
//! `agentbridge::accord`.

/// What `coordinate --protocol accord` is given.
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
    /// Seconds a specialist has to answer one request (default 300).
    pub timeout: Option<i64>,
    /// dir-runtime to look the specialists up in, as for `coordinate`, after
    /// this host's leases.
    pub runtime: &'a str,
}

pub use enabled::coordinate;

mod enabled {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use agentbridge::accord::initiator::{self, Brief, Event, Locked, Specialists};
    use agentbridge::mas::{Epoch, PatternKind};
    use agentbridge_mas::experiments::{
        LiveA2ATaskAdapter, LiveA2ATaskAdapterConfig, LiveTaskDispatchRecord,
    };
    use agentbridge_mas::{TaskAdapter, TaskEnvelope};
    use serde_json::{json, Value};

    use super::super::coordinate::{
        check_binding_for_slim_agents, slim_peer_configs, COORDINATOR_AGENT_ID,
    };
    use super::super::egress::caller_adapter;
    use super::super::record::printable;
    use super::CoordinateOptions;

    /// How long a specialist has to answer one request, unless `--timeout` says.
    const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);

    /// `coordinate --protocol accord`: run ACCORD with the specialists to the
    /// lock, and report the contract.
    pub fn coordinate(opts: CoordinateOptions<'_>) -> anyhow::Result<()> {
        let CoordinateOptions {
            goal,
            agents,
            key_terms,
            slim_endpoint,
            session,
            report,
            timeout,
            runtime,
        } = opts;
        // Checked before the run, so a path that cannot be written fails now
        // and not once the specialists have done their work.
        let report = report.map(Report::check).transpose()?;
        let session = session.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        println!("session={session}");
        check_binding_for_slim_agents(agents, || {
            agentbridge::human_binding::Choice::from_env(COORDINATOR_AGENT_ID)
        })?;
        let peers = slim_peer_configs(agents, slim_endpoint, &session, runtime)?;
        let names: Vec<String> = peers.iter().map(|(name, _)| name.clone()).collect();
        let timeout = timeout
            .and_then(|secs| u64::try_from(secs).ok())
            .map_or(DEFAULT_TIMEOUT, Duration::from_secs);
        let transport = Slim::new(peers, &session, timeout);
        run_with(&transport, &session, goal, &names, key_terms, report)
    }

    /// The run, once the specialists can be reached.
    fn run_with(
        transport: &dyn Specialists,
        session: &str,
        goal: &str,
        names: &[String],
        key_terms: &[String],
        mut report: Option<Report<'_>>,
    ) -> anyhow::Result<()> {
        let locked = initiator::run(
            &Brief {
                specialists: names,
                key_terms,
                task: goal,
            },
            transport,
            &mut |event| println!("{}", describe(&event)),
        )
        .map_err(|e| anyhow::anyhow!(printable(&e.to_string())))?;
        println!("\n{}", summary(&locked));
        if let Some(report) = &mut report {
            let doc = self::report(session, goal, names, key_terms, &locked);
            report.write(&(serde_json::to_string_pretty(&doc)? + "\n"))?;
        }
        Ok(())
    }

    /// Where `--report` goes. A run that fails leaves an earlier report as it
    /// was, and no empty file where there was none.
    struct Report<'a> {
        path: &'a str,
        /// The file was made by the check, and nothing is written to it yet.
        made: bool,
    }

    impl<'a> Report<'a> {
        fn check(path: &'a str) -> anyhow::Result<Self> {
            let fail = |e: std::io::Error| anyhow::anyhow!("failed to write report to {path}: {e}");
            match std::fs::OpenOptions::new().append(true).open(path) {
                Ok(_) => Ok(Self { path, made: false }),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(path)
                        .map_err(fail)?;
                    Ok(Self { path, made: true })
                }
                Err(e) => Err(fail(e)),
            }
        }

        fn write(&mut self, text: &str) -> anyhow::Result<()> {
            std::fs::write(self.path, text)
                .map_err(|e| anyhow::anyhow!("failed to write report to {}: {e}", self.path))?;
            self.made = false;
            Ok(())
        }
    }

    impl Drop for Report<'_> {
        fn drop(&mut self) {
            if self.made {
                let _ = std::fs::remove_file(self.path);
            }
        }
    }

    /// The specialists, reached as `coordinate` reaches a `slim:` agent: one
    /// caller each, all of the run in one A2A context.
    struct Slim {
        callers: Vec<(String, Arc<LiveA2ATaskAdapter>)>,
        next: AtomicUsize,
        /// How long a specialist has to answer one request.
        timeout: Duration,
    }

    impl Slim {
        fn new(
            peers: Vec<(String, LiveA2ATaskAdapterConfig)>,
            session: &str,
            timeout: Duration,
        ) -> Self {
            Self {
                callers: peers
                    .into_iter()
                    .map(|(name, config)| {
                        let caller = caller_adapter(config)
                            .with_context_id(Some(session.to_string()))
                            .with_timeout(timeout);
                        (name, Arc::new(caller))
                    })
                    .collect(),
                next: AtomicUsize::new(0),
                timeout,
            }
        }

        /// One request: a task of its own, and the text its reply carries.
        fn send(
            caller: &LiveA2ATaskAdapter,
            task_id: String,
            request: &str,
        ) -> Result<String, String> {
            caller.dispatch(TaskEnvelope {
                task_id: task_id.clone(),
                // the envelope names a coordination pattern, which ACCORD has none of
                pattern: PatternKind::Development,
                epoch: Epoch(0),
                correlation_id: None,
                body: request.as_bytes().to_vec(),
            })?;
            Self::reply_of(caller.dispatches()?, &task_id)
        }

        /// The reply of the task `task_id`, found by its id: a send that timed
        /// out can still finish after a later one.
        fn reply_of(records: Vec<LiveTaskDispatchRecord>, task_id: &str) -> Result<String, String> {
            records
                .into_iter()
                .rev()
                .find(|record| record.task.task_id == task_id)
                .map(|record| record.response)
                .ok_or_else(|| "the task left no reply".to_string())
        }
    }

    impl Specialists for Slim {
        fn ask(&self, requests: &[(String, String)]) -> Vec<Result<String, String>> {
            let sends = requests
                .iter()
                .map(|(agent, request)| {
                    let caller = self
                        .callers
                        .iter()
                        .find(|(name, _)| name == agent)
                        .map(|(_, caller)| Arc::clone(caller));
                    let task_id = format!("accord-{}", self.next.fetch_add(1, Ordering::SeqCst));
                    let (agent, request) = (agent.clone(), request.clone());
                    move || {
                        let caller = caller.ok_or_else(|| format!("no caller for '{agent}'"))?;
                        Self::send(&caller, task_id, &request)
                    }
                })
                .collect();
            within(self.timeout, sends)
        }
    }

    /// Run every send on a thread of its own and wait for each at most
    /// `timeout` from now. A send not back by then is a failed reply: its
    /// thread is left to finish alone, and what it brings back is dropped.
    fn within<F>(timeout: Duration, sends: Vec<F>) -> Vec<Result<String, String>>
    where
        F: FnOnce() -> Result<String, String> + Send + 'static,
    {
        let deadline = Instant::now() + timeout;
        let pending: Vec<_> = sends
            .into_iter()
            .map(|send| {
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(send());
                });
                rx
            })
            .collect();
        pending
            .into_iter()
            .map(|rx| {
                let left = deadline.saturating_duration_since(Instant::now());
                match rx.recv_timeout(left) {
                    Ok(reply) => reply,
                    Err(RecvTimeoutError::Timeout) => Err(format!("no reply in {timeout:?}")),
                    Err(RecvTimeoutError::Disconnected) => Err("the send panicked".to_string()),
                }
            })
            .collect()
    }

    /// A line for the terminal, which a specialist's words cannot drive.
    fn describe(event: &Event<'_>) -> String {
        let line = match event {
            Event::Asking { phase, agents } => {
                format!("[accord] {phase} → {}", agents.join(", "))
            }
            Event::AskingAgain { agent, reason } => {
                format!(
                    "[accord] {agent}: {}. Asking again.",
                    reason.trim_end_matches('.')
                )
            }
        };
        printable(&line)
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
        let flagged = contract["flagged_items"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if flagged.is_empty() {
            out.push("Flagged items: none".to_string());
        } else {
            out.push("Flagged items:".to_string());
            out.extend(flagged.iter().map(|item| match item.as_str() {
                Some(text) => format!("  - {text}"),
                None => format!("  - {item}"),
            }));
        }
        // most of it is what the specialists wrote
        out.iter()
            .map(|line| printable(line))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// What `--report` writes.
    pub(super) fn report(
        session: &str,
        goal: &str,
        specialists: &[String],
        key_terms: &[String],
        locked: &Locked,
    ) -> Value {
        json!({
            "protocol": "accord",
            "session": session,
            "goal": goal,
            "specialists": specialists,
            "key_terms": key_terms,
            "rounds": locked.rounds,
            "contract": locked.contract,
            "flagged_items": locked.contract["flagged_items"],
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
            run.contract["flagged_items"] = json!([]);
            assert!(summary(&run).contains("Flagged items: none"));
        }

        #[test]
        fn what_a_specialist_wrote_cannot_drive_the_terminal() {
            let mut run = locked();
            run.contract["roster"][0]["identity"] = json!("ops\u{1b}[2J");
            run.contract["verifiable_objective"]["checks"][0]["criterion"] =
                json!("load\u{202e}test\rdone");
            run.contract["flagged_items"] = json!(["x\n\u{1b}[31mfake", {"k": "\u{9b}"}]);
            let text = summary(&run);
            assert!(text.contains("Roster: ops\\u{1b}[2J, dev"), "{text}");
            assert!(text.contains("[ops] load\\u{202e}test\\rdone (for: a)"), "{text}");
            assert!(text.contains("  - x\\n\\u{1b}[31mfake"), "{text}");
            assert!(
                !text.contains(['\u{1b}', '\u{202e}', '\r', '\u{9b}']),
                "{text:?}"
            );

            let again = describe(&Event::AskingAgain {
                agent: "ops",
                reason: "A2A task accord-3 failed on the peer: \u{1b}]8;;evil\u{7}",
            });
            assert_eq!(
                again,
                "[accord] ops: A2A task accord-3 failed on the peer: \\u{1b}]8;;evil\\u{7}. \
                 Asking again."
            );
        }

        #[test]
        fn a_send_not_back_in_time_is_a_failed_reply_and_the_others_are_kept() {
            type Job = Box<dyn FnOnce() -> Result<String, String> + Send>;
            let sends: Vec<Job> = vec![
                Box::new(|| Ok("fast".to_string())),
                Box::new(|| {
                    std::thread::sleep(Duration::from_secs(5));
                    Ok("late".to_string())
                }),
                Box::new(|| Err("task rejected".to_string())),
                Box::new(|| panic!("the send broke")),
            ];
            let started = Instant::now();
            let replies = within(Duration::from_millis(200), sends);
            assert!(started.elapsed() < Duration::from_secs(4), "it waited for the late send");
            assert_eq!(
                replies,
                [
                    Ok("fast".to_string()),
                    Err("no reply in 200ms".to_string()),
                    Err("task rejected".to_string()),
                    Err("the send panicked".to_string()),
                ]
            );
        }

        #[test]
        fn a_run_that_fails_leaves_no_new_report_and_keeps_an_old_one() {
            let dir = tempfile::tempdir().unwrap();
            let new = dir.path().join("new.json");
            let new = new.to_str().unwrap();
            drop(Report::check(new).unwrap());
            assert!(!std::path::Path::new(new).exists());

            let old = dir.path().join("old.json");
            std::fs::write(&old, "{\"earlier\":true}\n").unwrap();
            drop(Report::check(old.to_str().unwrap()).unwrap());
            assert_eq!(std::fs::read_to_string(&old).unwrap(), "{\"earlier\":true}\n");

            let mut report = Report::check(old.to_str().unwrap()).unwrap();
            report.write("{}\n").unwrap();
            drop(report);
            assert_eq!(std::fs::read_to_string(&old).unwrap(), "{}\n");
            let mut report = Report::check(new).unwrap();
            report.write("{}\n").unwrap();
            drop(report);
            assert_eq!(std::fs::read_to_string(new).unwrap(), "{}\n");
        }

        #[test]
        fn a_report_path_that_cannot_be_written_fails_before_the_run() {
            let agents = ["slim:ops".to_string()];
            let key_terms = ["latency".to_string()];
            let error = coordinate(CoordinateOptions {
                goal: "cut latency",
                agents: &agents,
                key_terms: &key_terms,
                // nothing listens here: the run would fail on it, later
                slim_endpoint: "127.0.0.1:9",
                session: Some("s1".to_string()),
                report: Some("/no/such/dir/report.json"),
                timeout: Some(1),
                runtime: "127.0.0.1:9",
            })
            .unwrap_err()
            .to_string();
            assert!(
                error.contains("failed to write report to /no/such/dir/report.json"),
                "{error}"
            );
        }

        /// A transport that answers every request as a cooperative specialist.
        struct Scripted;

        impl Scripted {
            /// The list a request carries (`OBJECTIVE_CLAUSES`, ...).
            fn list_in(request: &str, label: &str) -> Vec<String> {
                let start = request.find(&format!("{label}: ")).unwrap() + label.len() + 2;
                let end = start + request[start..].find("\n\n").unwrap();
                serde_json::from_str(&request[start..end]).unwrap()
            }

            fn answer(agent: &str, request: &str) -> Result<String, String> {
                let body = if request.contains("CONVENE_REQUEST") {
                    json!({"agent": agent, "roles": [agent]})
                } else if request.contains("FRAME_REQUEST") {
                    json!({"agent": agent, "atoms": [
                        {"text": "p95 latency below 200ms", "type": "objective"},
                        {"text": format!("{agent} owns the rollback"), "type": "constraint"}]})
                } else if request.contains("GROUND_REQUEST") {
                    json!({"agent": agent, "units": {"latency": "time taken to answer one request"}})
                } else if request.contains("CLARIFY_REQUEST") {
                    json!({"agent": agent, "term": "latency",
                           "extended_definition": format!("{agent}: time to the last byte"),
                           "distinguishing_context": format!("measured by {agent}")})
                } else if request.contains("VERIFY_REQUEST") {
                    let checks: Vec<Value> = Self::list_in(request, "OBJECTIVE_CLAUSES")
                        .iter()
                        .map(|c| json!({"criterion": format!("{agent} checks {c}"), "covers": [c]}))
                        .collect();
                    json!({"agent": agent, "holds": [], "checks": if agent == "ops" { checks } else { vec![] }})
                } else {
                    return Err(format!("a request nobody knows: {request}"));
                };
                // the line a receiver echoes, so the reply is known for its request's
                Ok(format!("{}\n{body}", request.lines().next().unwrap()))
            }
        }

        impl Specialists for Scripted {
            fn ask(&self, requests: &[(String, String)]) -> Vec<Result<String, String>> {
                requests
                    .iter()
                    .map(|(agent, request)| Self::answer(agent, request))
                    .collect()
            }
        }

        /// A transport that reaches nobody, and says why with a hostile cause.
        struct Down;

        impl Specialists for Down {
            fn ask(&self, requests: &[(String, String)]) -> Vec<Result<String, String>> {
                requests
                    .iter()
                    .map(|_| Err("task rejected\u{1b}[2J".to_string()))
                    .collect()
            }
        }

        fn names() -> Vec<String> {
            vec!["ops".to_string(), "dev".to_string()]
        }

        #[test]
        fn a_run_that_locks_is_summarised_and_its_report_written() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("contract.json");
            let path = path.to_str().unwrap();
            let report = Report::check(path).unwrap();
            run_with(
                &Scripted,
                "s1",
                "cut latency",
                &names(),
                &["latency".to_string()],
                Some(report),
            )
            .unwrap();
            let doc: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            assert_eq!(doc["protocol"], "accord");
            assert_eq!(doc["session"], "s1");
            assert_eq!(doc["specialists"], json!(["ops", "dev"]));
            assert_eq!(doc["contract"]["status"], "INTENT-LOCKED");
        }

        #[test]
        fn a_run_without_a_report_still_runs() {
            run_with(
                &Scripted,
                "s1",
                "cut latency",
                &names(),
                &["latency".to_string()],
                None,
            )
            .unwrap();
        }

        #[test]
        fn a_run_that_fails_reports_a_cause_the_terminal_can_show_and_no_report() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("contract.json");
            let report = Report::check(path.to_str().unwrap()).unwrap();
            let error = run_with(
                &Down,
                "s1",
                "cut latency",
                &names(),
                &["latency".to_string()],
                Some(report),
            )
            .unwrap_err()
            .to_string();
            assert!(error.contains("specialist 'ops' did not answer"), "{error}");
            assert!(error.contains("task rejected\\u{1b}[2J"), "{error}");
            assert!(!error.contains('\u{1b}'), "{error:?}");
            assert!(!path.exists());
        }

        #[test]
        fn a_send_to_a_specialist_waits_as_long_as_the_run_does() {
            let config = || LiveA2ATaskAdapterConfig {
                endpoint: "http://127.0.0.1:9".to_string(),
                agent_id: "coordinator".to_string(),
                local_name: None,
                peer_agent_id: "ops".to_string(),
                destination: None,
                a2a_url: None,
                a2a_binding: None,
                peer_did: None,
                pin_peer_did: false,
            };
            for timeout in [Duration::from_secs(45), Duration::from_secs(7200)] {
                let transport = Slim::new(vec![("ops".to_string(), config())], "s1", timeout);
                assert_eq!(transport.callers[0].1.timeout(), timeout);
            }
        }

        #[test]
        fn a_request_to_a_specialist_with_no_caller_fails_alone() {
            let transport = Slim::new(Vec::new(), "s1", Duration::from_secs(1));
            let replies = transport.ask(&[("ops".to_string(), "request".to_string())]);
            assert_eq!(replies, [Err("no caller for 'ops'".to_string())]);
        }

        #[test]
        fn a_specialist_that_cannot_be_reached_is_a_failed_reply() {
            let config = LiveA2ATaskAdapterConfig {
                // nothing listens here
                endpoint: "http://127.0.0.1:9".to_string(),
                agent_id: "coordinator".to_string(),
                local_name: None,
                peer_agent_id: "ops".to_string(),
                destination: Some("agntcy/agentbridge/ops-a2a".to_string()),
                a2a_url: None,
                a2a_binding: None,
                peer_did: None,
                pin_peer_did: false,
            };
            let transport = Slim::new(
                vec![("ops".to_string(), config)],
                "s1",
                Duration::from_secs(3),
            );
            let replies = transport.ask(&[("ops".to_string(), "request".to_string())]);
            assert_eq!(replies.len(), 1);
            assert!(replies[0].is_err(), "{replies:?}");
        }

        #[test]
        fn a_reply_is_found_by_the_id_of_its_task() {
            let record = |task_id: &str, response: &str| LiveTaskDispatchRecord {
                task: TaskEnvelope {
                    task_id: task_id.to_string(),
                    pattern: PatternKind::Development,
                    epoch: Epoch(0),
                    correlation_id: None,
                    body: Vec::new(),
                },
                response: response.to_string(),
                elapsed_ms: 0.0,
            };
            // accord-0 timed out and finished after accord-1 did
            let records = vec![record("accord-1", "second"), record("accord-0", "first")];
            assert_eq!(
                Slim::reply_of(records.clone(), "accord-0"),
                Ok("first".to_string())
            );
            assert_eq!(
                Slim::reply_of(records.clone(), "accord-1"),
                Ok("second".to_string())
            );
            assert_eq!(
                Slim::reply_of(records, "accord-2"),
                Err("the task left no reply".to_string())
            );
        }

        #[test]
        fn a_report_that_cannot_be_opened_or_written_is_an_error() {
            let dir = tempfile::tempdir().unwrap();
            // a directory is neither a file to append to nor a missing one
            let error = Report::check(dir.path().to_str().unwrap())
                .err()
                .unwrap()
                .to_string();
            assert!(error.contains("failed to write report to"), "{error}");

            let inner = dir.path().join("inner");
            std::fs::create_dir(&inner).unwrap();
            let path = inner.join("contract.json");
            let mut report = Report::check(path.to_str().unwrap()).unwrap();
            std::fs::remove_dir_all(&inner).unwrap();
            let error = report.write("{}\n").unwrap_err().to_string();
            assert!(error.contains("failed to write report to"), "{error}");
        }

        #[test]
        fn the_report_holds_the_run_and_the_whole_contract() {
            let doc = report(
                "s1",
                "cut latency",
                &["ops".to_string(), "dev".to_string()],
                &["latency".to_string()],
                &locked(),
            );
            assert_eq!(doc["protocol"], "accord");
            assert_eq!(doc["session"], "s1");
            assert_eq!(doc["goal"], "cut latency");
            assert_eq!(doc["specialists"], json!(["ops", "dev"]));
            assert_eq!(doc["key_terms"], json!(["latency"]));
            assert_eq!(doc["contract"]["status"], "INTENT-LOCKED");
            assert_eq!(doc["flagged_items"], json!(["coverage_untested: x"]));
        }
    }
}
