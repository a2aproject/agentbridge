// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! The initiator of an ACCORD run, with no model.
//!
//! [`run`] opens a session with the specialists, the key terms and the task,
//! sends the request of each phase to the specialists that owe a reply, gives
//! every reply to the library's `Session`, and stops at the lock. What it
//! sends and how it reaches the specialists is the [`Specialists`] it is given;
//! what is merged, and when a phase is over, is the library's.
//!
//! Where a model would have written something, the code takes it from what
//! there is: the objective clauses VERIFY checks are the objectives of the
//! problem frame, which the library's session takes from it. The key terms are
//! the caller's. The run ends with the locked Intent Contract: no assignment and
//! no EXECUTION request are sent.

use std::fmt;

use ioc_accord::session::{InitArgs, Session};
use serde_json::Value;

/// The most rounds of requests a run may take. A run takes about six; this only
/// stops a session that never reaches the lock.
const MAX_ROUNDS: usize = 40;

/// What an initiator sends requests through.
pub trait Specialists {
    /// Send each `(specialist, request)` and bring back the reply of each, in
    /// the same order. The requests of a round go out together. An `Err` is a
    /// specialist that could not be reached or did not complete the task.
    fn ask(&self, requests: &[(String, String)]) -> Vec<Result<String, String>>;
}

/// What a run is about.
pub struct Brief<'a> {
    /// The specialists, by the names they are reached by.
    pub specialists: &'a [String],
    /// The terms the specialists define in GROUND.
    pub key_terms: &'a [String],
    /// The task, as the specialists read it.
    pub task: &'a str,
}

/// Something the run did, for the caller to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event<'a> {
    /// A round of requests of `phase` goes to `agents`.
    Asking {
        phase: &'a str,
        agents: &'a [String],
    },
    /// `agent` answered in a way the library refused, and is asked once more.
    Refused { agent: &'a str, reason: &'a str },
}

/// How a run ended: with the contract locked.
#[derive(Debug, Clone, PartialEq)]
pub struct Locked {
    /// The locked Intent Contract.
    pub contract: Value,
    /// The rounds of requests it took.
    pub rounds: usize,
}

/// Why a run did not end locked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A specialist did not answer: the run is abandoned.
    Specialist { agent: String, reason: String },
    /// The library refused something the run cannot go on without.
    Library(String),
    /// The session did not reach the lock in [`MAX_ROUNDS`] rounds.
    NoLock { rounds: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Specialist { agent, reason } => {
                write!(f, "specialist '{agent}' did not answer: {reason}")
            }
            Error::Library(reason) => write!(f, "{reason}"),
            Error::NoLock { rounds } => {
                write!(f, "the session did not reach the lock in {rounds} rounds")
            }
        }
    }
}

impl std::error::Error for Error {}

fn library(error: impl fmt::Display) -> Error {
    Error::Library(error.to_string())
}

fn names(value: &Value) -> Vec<String> {
    serde_json::from_value(value.clone()).unwrap_or_default()
}

/// Give one reply to the session. A reply that does not echo its check is asked
/// for once more; the library records a second one as it is, with a defect.
fn handle_reply(
    session: &mut Session,
    specialists: &dyn Specialists,
    (agent, request): (&String, &String),
    reply: Result<String, String>,
    progress: &mut dyn FnMut(Event<'_>),
) -> Result<Value, Error> {
    let unanswered = |reason| Error::Specialist {
        agent: agent.clone(),
        reason,
    };
    let mut text = reply.map_err(unanswered)?;
    let mut asked_again = false;
    loop {
        match session.handle(agent, &text, None, None) {
            Ok(result) => return Ok(result),
            Err(error) if error.is_refusal() && !asked_again => {
                asked_again = true;
                progress(Event::Refused {
                    agent,
                    reason: error.message(),
                });
                text = specialists
                    .ask(&[(agent.clone(), request.clone())])
                    .pop()
                    .unwrap_or_else(|| Err("no reply".to_string()))
                    .map_err(unanswered)?;
            }
            Err(error) => return Err(Error::Library(format!("{agent}: {error}"))),
        }
    }
}

/// Run ACCORD to the lock. `progress` is told what the run is doing.
pub fn run(
    brief: &Brief<'_>,
    specialists: &dyn Specialists,
    progress: &mut dyn FnMut(Event<'_>),
) -> Result<Locked, Error> {
    if brief.key_terms.iter().all(|term| term.trim().is_empty()) {
        return Err(Error::Library(
            "at least one key term is needed".to_string(),
        ));
    }
    for (i, agent) in brief.specialists.iter().enumerate() {
        if brief.specialists[..i].contains(agent) {
            return Err(Error::Library(format!(
                "specialist '{agent}' is listed twice"
            )));
        }
    }
    let mut session = Session::new();
    let mut out = session
        .init(&InitArgs {
            specialists: brief.specialists.join(","),
            key_terms: brief.key_terms.join(","),
            task: brief.task.to_string(),
            ..InitArgs::default()
        })
        .map_err(library)?;

    for round in 1..=MAX_ROUNDS {
        if out["status"] == "LOCKED" {
            return Ok(locked(&out, round - 1));
        }
        let awaiting = names(&out["awaiting"]);
        if awaiting.is_empty() {
            return Err(Error::Library(format!(
                "the session is waiting for nobody and is not locked: {}",
                out["status"]
            )));
        }
        let requests: Vec<(String, String)> = awaiting
            .iter()
            .map(|agent| {
                out["messages"][agent.as_str()]
                    .as_str()
                    .map(|request| (agent.clone(), request.to_string()))
                    .ok_or_else(|| Error::Library(format!("no request for '{agent}'")))
            })
            .collect::<Result<_, _>>()?;
        progress(Event::Asking {
            phase: out["phase"].as_str().unwrap_or("?"),
            agents: &awaiting,
        });

        let replies = specialists.ask(&requests);
        let mut last = None;
        for ((agent, request), reply) in requests.iter().zip(replies) {
            last = Some(handle_reply(
                &mut session,
                specialists,
                (agent, request),
                reply,
                progress,
            )?);
        }
        out = last.ok_or_else(|| Error::Library("a round with no request".to_string()))?;
    }
    if out["status"] == "LOCKED" {
        return Ok(locked(&out, MAX_ROUNDS));
    }
    Err(Error::NoLock { rounds: MAX_ROUNDS })
}

fn locked(out: &Value, rounds: usize) -> Locked {
    Locked {
        contract: out["locked_intent_contract"].clone(),
        rounds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    /// What the contract flags.
    fn flagged(locked: &Locked) -> Vec<String> {
        locked.contract["flagged_items"]
            .as_array()
            .unwrap()
            .iter()
            .map(Value::to_string)
            .collect()
    }

    /// The list a request carries (`OBJECTIVE_CLAUSES`, ...).
    fn list_in(request: &str, label: &str) -> Vec<String> {
        let start = request.find(&format!("{label}: ")).unwrap() + label.len() + 2;
        let end = start + request[start..].find("\n\n").unwrap();
        serde_json::from_str(&request[start..end]).unwrap()
    }

    fn echo(request: &str, body: Value) -> String {
        format!("{}\n{body}", request.lines().next().unwrap())
    }

    /// Specialists that answer as a script says, and keep what they were asked.
    #[derive(Default)]
    struct Script {
        asked: RefCell<Vec<(String, String)>>,
        /// This agent's first reply has no delivery line.
        headless_once: RefCell<Option<String>>,
        /// This agent never echoes the delivery line.
        headless_always: Option<String>,
        /// This agent cannot be reached.
        unreachable: Option<String>,
    }

    impl Script {
        fn answer(&self, agent: &str, request: &str) -> Result<String, String> {
            if self.unreachable.as_deref() == Some(agent) {
                return Err("task rejected".to_string());
            }
            let body = if request.contains("CONVENE_REQUEST") {
                json!({"agent": agent, "roles": [agent]})
            } else if request.contains("FRAME_REQUEST") {
                json!({"agent": agent, "atoms": [
                    {"text": "p95 latency below 200ms", "type": "objective"},
                    {"text": format!("{agent} owns the rollback"), "type": "constraint"},
                    {"text": "error rate under 1 percent", "type": "objective"}]})
            } else if request.contains("GROUND_REQUEST") {
                let unit = if agent == "ops" {
                    "time in milliseconds taken to answer one request"
                } else {
                    "time in seconds between a request and its response"
                };
                json!({"agent": agent, "units": {"latency": unit}})
            } else if request.contains("CLARIFY_REQUEST") {
                json!({"agent": agent, "term": "latency",
                       "extended_definition": format!("{agent}: time from request to last byte"),
                       "distinguishing_context": format!("measured by {agent}")})
            } else if request.contains("VERIFY_REQUEST") {
                let checks: Vec<Value> = list_in(request, "OBJECTIVE_CLAUSES")
                    .iter()
                    .map(|c| json!({"criterion": format!("{agent} checks {c}"), "covers": [c]}))
                    .collect();
                json!({"agent": agent, "holds": [], "checks": if agent == "ops" { checks } else { vec![] }})
            } else {
                return Err(format!("a request nobody knows: {request}"));
            };
            if self.headless_always.as_deref() == Some(agent)
                || self.headless_once.borrow().as_deref() == Some(agent)
            {
                *self.headless_once.borrow_mut() = None;
                return Ok(body.to_string());
            }
            Ok(echo(request, body))
        }
    }

    impl Specialists for Script {
        fn ask(&self, requests: &[(String, String)]) -> Vec<Result<String, String>> {
            requests
                .iter()
                .map(|(agent, request)| {
                    self.asked
                        .borrow_mut()
                        .push((agent.clone(), request.clone()));
                    self.answer(agent, request)
                })
                .collect()
        }
    }

    fn brief<'a>(specialists: &'a [String], key_terms: &'a [String]) -> Brief<'a> {
        Brief {
            specialists,
            key_terms,
            task: "cut the p95 latency",
        }
    }

    fn pair() -> (Vec<String>, Vec<String>) {
        (
            vec!["ops".to_string(), "dev".to_string()],
            vec!["latency".to_string()],
        )
    }

    #[test]
    fn a_run_reaches_the_lock_with_the_verify_lists_taken_from_the_frame() {
        let (specialists, terms) = pair();
        let script = Script::default();
        let mut events = Vec::new();
        let locked = run(&brief(&specialists, &terms), &script, &mut |e| {
            events.push(format!("{e:?}"))
        })
        .unwrap();

        assert_eq!(locked.contract["status"], "INTENT-LOCKED");
        assert!(
            locked.rounds >= 6,
            "convene, two frames, ground, clarify, verify: {}",
            locked.rounds
        );
        // every VERIFY request carries the objectives of the frame, in its order
        let verify: Vec<String> = script
            .asked
            .borrow()
            .iter()
            .filter(|(_, r)| r.contains("VERIFY_REQUEST"))
            .map(|(_, r)| r.clone())
            .collect();
        assert_eq!(verify.len(), 2);
        for request in &verify {
            assert_eq!(
                list_in(request, "OBJECTIVE_CLAUSES"),
                ["p95 latency below 200ms", "error rate under 1 percent"]
            );
        }
        // the checks ops proposed are in the contract, assigned to it
        let checks = locked.contract["verifiable_objective"]["checks"]
            .as_array()
            .unwrap();
        assert_eq!(checks.len(), 2);
        assert!(checks.iter().all(|c| c["assigned_to"] == "ops"));
        // what could not be tested is said, and what could is not
        assert!(
            flagged(&locked)
                .iter()
                .any(|f| f.contains("--required-knowledge")),
            "{:?}",
            flagged(&locked)
        );
        assert!(!flagged(&locked)
            .iter()
            .any(|f| f.contains("--objective-clauses")));
        // the run was told about each round, CLARIFY included
        assert!(events.iter().any(|e| e.contains("clarify")), "{events:?}");
    }

    #[test]
    fn no_assignment_and_no_execution_request_is_sent() {
        let (specialists, terms) = pair();
        let script = Script::default();
        run(&brief(&specialists, &terms), &script, &mut |_| {}).unwrap();
        assert!(script
            .asked
            .borrow()
            .iter()
            .all(|(_, r)| !r.contains("EXECUTION_REQUEST")));
    }

    #[test]
    fn a_reply_without_its_delivery_line_is_asked_for_once_more() {
        let (specialists, terms) = pair();
        let script = Script::default();
        *script.headless_once.borrow_mut() = Some("ops".to_string());
        let mut refused = Vec::new();
        let locked = run(&brief(&specialists, &terms), &script, &mut |e| {
            if let Event::Refused { agent, .. } = e {
                refused.push(agent.to_string());
            }
        })
        .unwrap();
        assert_eq!(refused, ["ops"]);
        assert_eq!(locked.contract["status"], "INTENT-LOCKED");
        // the same request was sent twice to ops, and only to ops
        let asked = script.asked.borrow();
        let convene: Vec<&(String, String)> = asked
            .iter()
            .filter(|(a, r)| a == "ops" && r.contains("CONVENE_REQUEST"))
            .collect();
        assert_eq!(convene.len(), 2);
        assert_eq!(convene[0].1, convene[1].1);
    }

    #[test]
    fn a_specialist_that_never_echoes_the_line_is_recorded_after_one_more_ask() {
        let (specialists, terms) = pair();
        let script = Script {
            headless_always: Some("dev".to_string()),
            ..Script::default()
        };
        let mut refusals = 0;
        let locked = run(&brief(&specialists, &terms), &script, &mut |e| {
            if matches!(e, Event::Refused { .. }) {
                refusals += 1;
            }
        })
        .unwrap();
        assert!(refusals >= 1);
        assert_eq!(locked.contract["status"], "INTENT-LOCKED");
        assert!(
            flagged(&locked)
                .iter()
                .any(|f| f.contains("unverified_reply")),
            "{:?}",
            flagged(&locked)
        );
    }

    #[test]
    fn a_run_needs_a_key_term_and_distinct_specialists() {
        let (specialists, _) = pair();
        let script = Script::default();
        for terms in [vec![], vec![" ".to_string()]] {
            let error = run(&brief(&specialists, &terms), &script, &mut |_| {}).unwrap_err();
            assert!(error.to_string().contains("key term"), "{error}");
        }
        let twice = vec!["ops".to_string(), "ops".to_string()];
        let terms = vec!["latency".to_string()];
        let error = run(&brief(&twice, &terms), &script, &mut |_| {}).unwrap_err();
        assert!(
            error.to_string().contains("'ops' is listed twice"),
            "{error}"
        );
        assert!(script.asked.borrow().is_empty());
    }

    #[test]
    fn a_specialist_that_cannot_be_reached_ends_the_run_and_is_named() {
        let (specialists, terms) = pair();
        let script = Script {
            unreachable: Some("dev".to_string()),
            ..Script::default()
        };
        let error = run(&brief(&specialists, &terms), &script, &mut |_| {}).unwrap_err();
        assert_eq!(
            error,
            Error::Specialist {
                agent: "dev".to_string(),
                reason: "task rejected".to_string()
            }
        );
        assert!(error.to_string().contains("'dev'"));
    }

    #[test]
    fn a_run_with_nobody_to_ask_is_reported() {
        let (_, terms) = pair();
        let error = run(&brief(&[], &terms), &Script::default(), &mut |_| {}).unwrap_err();
        assert!(matches!(error, Error::Library(_)), "{error:?}");
    }
}
