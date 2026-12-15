// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! One agent of a CONCORD run.
//!
//! A [`Node`] runs the `ioc-concord` state machine for one agent. It reads the
//! messages of the group from a [`Channel`], asks a [`Responder`] (a harness)
//! to write whatever the state machine says is due, and broadcasts what the
//! state machine hands back. The state stays with the node: every member of a
//! run holds its own copy, and they agree because they see the same messages.
//! A node that only opens the run and takes no part in it is a node whose
//! agent is not among the participants.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ioc_concord::agent::{Agent, Event, Step};
use ioc_concord::guidance::{render_delivery, RawAnchors, RUN_DESCRIPTION};
use ioc_concord::report::Report;
use ioc_concord::schema::render_schema;
use ioc_concord::state::{Role, RunStatus};
use ioc_concord::tasks::Task;
use ioc_concord::wire::{build_cancel, new_uuid, InitParams};
use serde_json::Value;

use super::channel::Channel;
use super::reply::{answer_format, extract_json, submit, Refusals, Submitted};
use crate::adapter::CliAdapter;

/// What a node needs the model for: the text that answers a task.
pub trait Responder: Send {
    /// The model's reply to `prompt`, the text of `task`. The reply is read
    /// as JSON (see [`super::reply`]).
    fn respond(&mut self, task: &Task, prompt: &str) -> Result<String, String>;
}

/// A harness as the model of a node. Each run gets its own conversation, so
/// that a harness that keeps one keeps what it has read and written during
/// the run. One that starts afresh at every call (no `session` in its
/// profile) still has the frame of the run, which every task repeats (see
/// [`Node`]).
pub struct HarnessResponder {
    adapter: Arc<dyn CliAdapter>,
}

impl HarnessResponder {
    pub fn new(adapter: Arc<dyn CliAdapter>) -> Self {
        Self { adapter }
    }
}

impl Responder for HarnessResponder {
    fn respond(&mut self, task: &Task, prompt: &str) -> Result<String, String> {
        self.adapter
            .execute_prompt_in(task.run_id(), prompt)
            .map_err(|e| e.to_string())
    }
}

/// What opens a run: the problem, the two anchors of the scale, the shape of a
/// candidate, who negotiates, and the parameters.
#[derive(Debug, Clone)]
pub struct ConcordInit {
    pub participants: Vec<String>,
    pub context: String,
    /// The worst outcome, as a state and not as a proposal.
    pub x_reject: String,
    /// The best outcome, as a state and not as a proposal.
    pub x_ideal: String,
    /// The candidate schema, a JSON Schema.
    pub schema: Value,
    pub params: InitParams,
}

/// How a node paces itself.
#[derive(Debug, Clone)]
pub struct NodeConfig {
    /// How many times the model may answer one task before the node gives up.
    pub max_attempts: u32,
    /// How many times a failed harness call is repeated before the node gives
    /// up. A reply that is refused is not a failure: it counts against
    /// `max_attempts`.
    pub harness_retries: u32,
    /// How long to wait before repeating a failed harness call.
    pub harness_pause: Duration,
    /// How long to wait for a message before looking at the timers.
    pub poll: Duration,
    /// How long a run may take, from when the node first knows it (the init
    /// it accepted, or the run it opened); an agent that waits for a run to be
    /// opened waits for as long as it takes. It is looked at between the calls
    /// to the harness and not during one: a call that does not return is not
    /// interrupted by it. `None` runs until the run ends.
    pub deadline: Option<Duration>,
}

impl Default for NodeConfig {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            harness_retries: 2,
            harness_pause: Duration::from_secs(2),
            poll: Duration::from_millis(200),
            deadline: None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NodeError {
    #[error("channel: {0}")]
    Channel(String),
    #[error("harness: {0}")]
    Harness(String),
    #[error("concord: {0}")]
    Concord(#[from] ioc_concord::ConcordError),
    #[error("the answer to a {kind} task was refused {attempts} times: {last}")]
    Refused {
        kind: &'static str,
        attempts: u32,
        last: String,
    },
    #[error("a {0} task is not supported by this version of the node")]
    Unsupported(&'static str),
    #[error("the run did not end within {0:?}")]
    Deadline(Duration),
    #[error("the node was stopped before the run ended")]
    Stopped,
}

/// What a node calls for every event.
type Observer = Box<dyn Fn(&Event) + Send>;

pub struct Node<C: Channel, R: Responder> {
    agent: Agent,
    channel: C,
    responder: R,
    config: NodeConfig,
    /// Messages of the others that the model has not read yet.
    inbox: Vec<String>,
    /// Whether the model has been told how a run goes.
    described: bool,
    /// The agent's own raw anchors, once its init reply is sent.
    anchors: Option<RawAnchors>,
    /// The problem, the anchors and the form of a candidate, as the init
    /// gave them, for every task after the first.
    frame: Option<String>,
    observer: Option<Observer>,
    stop: Arc<AtomicBool>,
    /// When the node first knew the run, for the deadline.
    started: Option<Instant>,
}

impl<C: Channel, R: Responder> Node<C, R> {
    pub fn new(agent: Agent, channel: C, responder: R, config: NodeConfig) -> Self {
        Self {
            agent,
            channel,
            responder,
            config,
            inbox: Vec::new(),
            described: false,
            anchors: None,
            frame: None,
            observer: None,
            stop: Arc::new(AtomicBool::new(false)),
            started: None,
        }
    }

    /// Call `observer` for every event as it happens, for a log.
    pub fn observe(&mut self, observer: impl Fn(&Event) + Send + 'static) {
        self.observer = Some(Box::new(observer));
    }

    /// A flag that, once set, ends [`Node::run`] with [`NodeError::Stopped`]
    /// the next time the node looks at it: between messages, and before a
    /// failed harness call is repeated.
    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stop)
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    pub fn agent(&self) -> &Agent {
        &self.agent
    }

    /// Open a run, as the initiator. The node is a participant too when its
    /// agent is listed in `init.participants`.
    pub fn start(&mut self, init: &ConcordInit) -> Result<(), NodeError> {
        let step = self.agent.start(
            &init.participants,
            &init.context,
            &init.x_reject,
            &init.x_ideal,
            &init.schema,
            Some(&init.params),
            None,
            None,
        )?;
        self.apply(step)
    }

    /// Take part until the run ends, and return its report. A channel that
    /// fails after the run has ended here (the last message of the agent that
    /// reports the result, sent into a group that is gone) does not take the
    /// report with it. A participant that ends before its run does tells the
    /// others, so that they do not wait for it until their timers run out.
    pub fn run(&mut self) -> Result<Report, NodeError> {
        let error = match self.run_until_done() {
            Ok(report) => return Ok(report),
            Err(error) => error,
        };
        if let NodeError::Channel(reason) = &error {
            if let Some(report) = self.finished() {
                tracing::warn!(%reason, "concord: the run ended, but the channel failed after it");
                return Ok(report);
            }
            // the channel is what failed: a cancel would not get through,
            // and the others' timers name whoever they stop hearing from
            return Err(error);
        }
        self.leave();
        Err(error)
    }

    fn run_until_done(&mut self) -> Result<Report, NodeError> {
        loop {
            if self.stopped() {
                return Err(NodeError::Stopped);
            }
            self.answer_due()?;
            if let Some(report) = self.finished() {
                return Ok(report);
            }
            self.check_deadline()?;
            let received = self
                .channel
                .recv(self.config.poll)
                .map_err(NodeError::Channel)?;
            if let Some(text) = received {
                match self.agent.receive(&text, None) {
                    Ok(step) => self.apply(step)?,
                    // a message that does not fit the run is not the end of it
                    Err(error) => tracing::warn!(%error, "concord: a message was not taken"),
                }
            }
            // after a message too: a peer that keeps sending would otherwise
            // hold back every timer of the run
            let step = self.agent.tick(None)?;
            self.apply(step)?;
        }
    }

    /// An error once the deadline has passed. It is looked at before every
    /// call to the harness too, as one answer can take several, each of them
    /// minutes.
    fn check_deadline(&mut self) -> Result<(), NodeError> {
        let Some(limit) = self.config.deadline else {
            return Ok(());
        };
        if self.agent.status(None).is_none() {
            return Ok(());
        }
        if self.started.get_or_insert_with(Instant::now).elapsed() >= limit {
            return Err(NodeError::Deadline(limit));
        }
        Ok(())
    }

    /// Cancel the run this agent takes part in, as the agent that is missing
    /// from it. Best effort: the channel may be what failed.
    fn leave(&mut self) {
        let Some(status) = self.agent.status(None) else {
            return;
        };
        if status.status != RunStatus::Active || status.role != Role::Participant {
            return;
        }
        let me = self.agent.me();
        let sent = build_cancel(
            me,
            &status.run_id,
            "missing-agent",
            None,
            Some(me),
            Some(&new_uuid()),
        )
        .map_err(|e| e.to_string())
        .and_then(|cancel| self.channel.broadcast(&cancel));
        if let Err(error) = sent {
            tracing::warn!(%error, "concord: the group was not told that this agent left the run");
        }
    }

    /// The report, once the run has ended (or been aborted) for this agent.
    fn finished(&self) -> Option<Report> {
        let status = self.agent.status(None)?;
        (status.status != RunStatus::Active)
            .then(|| self.agent.report(None))
            .flatten()
    }

    /// Hand to the channel what a call produced, tell the observer what
    /// happened, and keep what the model has yet to read.
    fn apply(&mut self, step: Step) -> Result<(), NodeError> {
        for text in &step.send {
            self.channel.broadcast(text).map_err(NodeError::Channel)?;
        }
        for event in &step.events {
            tracing::debug!(event = %event.event, "concord");
            if let Some(observer) = &self.observer {
                observer(event);
            }
        }
        self.inbox.extend(step.accepted);
        Ok(())
    }

    /// Answer every task that is due, until none is.
    fn answer_due(&mut self) -> Result<(), NodeError> {
        // answering one can make another due (the init reply is followed by
        // the scores), and a run that has ended owes nothing
        while let Some(task) = self.agent.due().into_iter().next() {
            if !self.answer(&task)? {
                break;
            }
        }
        Ok(())
    }

    /// Get an answer to `task` from the model and send it. `false` when the
    /// task turned out not to be the agent's to answer any more.
    fn answer(&mut self, task: &Task) -> Result<bool, NodeError> {
        let first = self.prompt(task)?;
        let mut prompt = first.clone();
        let mut refusals = Refusals::default();
        for attempt in 1..=self.config.max_attempts {
            self.check_deadline()?;
            let reply = self.ask(task, &prompt)?;
            let outcome = match extract_json(&reply) {
                Some(answer) => submit(&mut self.agent, task, &answer, self.anchors, &refusals),
                None => {
                    let problem = "your answer is not a JSON object".to_string();
                    let text =
                        ioc_concord::guidance::refusal_text(&problem, refusals.count(&problem));
                    Submitted::Refused { problem, text }
                }
            };
            match outcome {
                Submitted::Sent { step, anchors } => {
                    if anchors.is_some() {
                        self.anchors = anchors;
                    }
                    // the model has now been told how a run goes, and has read
                    // what the others sent
                    self.described = true;
                    self.inbox.clear();
                    self.apply(step)?;
                    return Ok(true);
                }
                Submitted::Unsupported(kind) => return Err(NodeError::Unsupported(kind)),
                // `break` and not `continue` in the caller: the harness is
                // called before an answer is submitted, so a task that stayed
                // due would be answered, paid for, again and again
                Submitted::Settled(why) => {
                    tracing::debug!(%why, kind = task.kind(), "concord: task no longer owed");
                    return Ok(false);
                }
                Submitted::Refused { problem, text } => {
                    refusals.record(&problem);
                    // The task goes with the refusal: a harness that keeps no
                    // conversation between calls has nothing else to answer
                    // from. A refusal is rare, so the longer prompt is too.
                    prompt = format!("{text}\n\nThe task, again:\n\n{first}");
                    tracing::debug!(attempt, kind = task.kind(), "concord: answer refused");
                }
            }
        }
        Err(NodeError::Refused {
            kind: task.kind(),
            attempts: self.config.max_attempts,
            last: refusals.last().to_string(),
        })
    }

    /// The model's reply to `prompt`. A call that fails is repeated after a
    /// pause, as a harness may fail once (a rate limit, a dropped connection)
    /// and answer the next time.
    fn ask(&mut self, task: &Task, prompt: &str) -> Result<String, NodeError> {
        let mut failures = 0;
        loop {
            match self.responder.respond(task, prompt) {
                Ok(reply) => return Ok(reply),
                Err(_) if self.stopped() => return Err(NodeError::Stopped),
                Err(error) if failures >= self.config.harness_retries => {
                    return Err(NodeError::Harness(error));
                }
                Err(error) => {
                    failures += 1;
                    tracing::warn!(
                        %error, failures, what = task.kind(),
                        "concord: the harness failed, trying again"
                    );
                    std::thread::sleep(self.config.harness_pause);
                }
            }
        }
    }

    /// What the model reads for `task`: how a run goes (once), the frame of
    /// the run (with every task but the init reply, which states it itself:
    /// a harness may keep no conversation), what the others sent since its
    /// last answer, the task, and the form of the answer.
    fn prompt(&mut self, task: &Task) -> Result<String, NodeError> {
        let mut parts = Vec::new();
        if !self.described {
            parts.push(RUN_DESCRIPTION.clone());
        }
        if let Task::InitReply(init) = task {
            self.frame = Some(format!(
                "THE RUN, as it was opened:\ncontext: {}\nx_reject: {}\nx_ideal: {}\n\
                 candidate format: {}",
                init.context,
                init.x_reject,
                init.x_ideal,
                render_schema(&init.schema)
            ));
        } else if let Some(frame) = &self.frame {
            parts.push(frame.clone());
        }
        let delivery = render_delivery(&self.inbox);
        if !delivery.is_empty() {
            parts.push(delivery);
        }
        parts.push(self.agent.instructions(task)?);
        parts.push(answer_format(task));
        Ok(parts.join("\n\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;
    use std::thread;

    /// One member's end of an in-memory group: what it broadcasts goes to
    /// every other member, and it does not get its own back.
    struct Mesh {
        to_others: Vec<mpsc::Sender<String>>,
        inbox: mpsc::Receiver<String>,
    }

    impl Channel for Mesh {
        fn broadcast(&mut self, text: &str) -> Result<(), String> {
            for other in &self.to_others {
                // a member that has ended is gone, as from a real group
                let _ = other.send(text.to_string());
            }
            Ok(())
        }

        fn recv(&mut self, wait: Duration) -> Result<Option<String>, String> {
            match self.inbox.recv_timeout(wait) {
                Ok(text) => Ok(Some(text)),
                Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
                Err(mpsc::RecvTimeoutError::Disconnected) => Err("the group is gone".to_string()),
            }
        }
    }

    fn group(n: usize) -> Vec<Mesh> {
        let (senders, inboxes): (Vec<_>, Vec<_>) = (0..n).map(|_| mpsc::channel()).unzip();
        inboxes
            .into_iter()
            .enumerate()
            .map(|(i, inbox)| Mesh {
                to_others: senders
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, s)| s.clone())
                    .collect(),
                inbox,
            })
            .collect()
    }

    /// How a member answers, whatever it is asked: well, or not.
    #[derive(Clone)]
    enum Mode {
        /// Every answer is valid, and rates what it reads well.
        Good,
        /// The first `n` calls fail, as a harness may, then answers are valid.
        FailsFirst(usize),
        /// Every call fails.
        AlwaysFails,
        /// Every answer is text that is not an answer.
        NotAnAnswer,
    }

    struct Scripted {
        mode: Mode,
        calls: Arc<AtomicUsize>,
    }

    impl Scripted {
        fn new(mode: Mode) -> (Self, Arc<AtomicUsize>) {
            let calls = Arc::new(AtomicUsize::new(0));
            (
                Self {
                    mode,
                    calls: Arc::clone(&calls),
                },
                calls,
            )
        }
    }

    impl Responder for Scripted {
        fn respond(&mut self, task: &Task, _prompt: &str) -> Result<String, String> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            match &self.mode {
                Mode::AlwaysFails => return Err("the harness failed".to_string()),
                Mode::FailsFirst(n) if call < *n => return Err("rate limited".to_string()),
                Mode::NotAnAnswer => return Ok("I would rather not say.".to_string()),
                _ => {}
            }
            let why = "this is the reason for the number, in more than twenty characters";
            Ok(match task {
                Task::InitReply(_) => serde_json::json!({
                    "raw_reject": 5, "raw_ideal": 95,
                    "candidate": "one option, in plain words",
                    "rationale": why, "raw": 90, "reasoning": why,
                }),
                Task::Score(task) => serde_json::json!({
                    "scores": task.candidates.iter()
                        .map(|c| serde_json::json!({"id": c.id, "raw": 80, "reasoning": why}))
                        .collect::<Vec<_>>(),
                }),
                _ => serde_json::json!({}),
            }
            .to_string())
        }
    }

    /// The initiator has no model: it is never asked for an answer.
    struct NoModel;

    impl Responder for NoModel {
        fn respond(&mut self, task: &Task, _prompt: &str) -> Result<String, String> {
            Err(format!("a {} task is not the initiator's", task.kind()))
        }
    }

    fn quick() -> NodeConfig {
        NodeConfig {
            max_attempts: 2,
            harness_retries: 2,
            harness_pause: Duration::from_millis(1),
            poll: Duration::from_millis(5),
            deadline: Some(Duration::from_secs(20)),
        }
    }

    fn init(participants: &[&str]) -> ConcordInit {
        ConcordInit {
            participants: participants.iter().map(ToString::to_string).collect(),
            context: "pick one".to_string(),
            x_reject: "nothing is decided".to_string(),
            x_ideal: "everyone is satisfied".to_string(),
            schema: serde_json::json!({"type": "string", "description": "one option"}),
            params: InitParams::default(),
        }
    }

    type Done = Result<Report, NodeError>;

    /// A run among `members` and an initiator: what each of the members ends
    /// with, and what the initiator does.
    fn run_group(members: Vec<(&'static str, Mode, NodeConfig)>) -> (Vec<Done>, Done) {
        let names: Vec<&str> = members.iter().map(|(name, _, _)| *name).collect();
        let mut channels = group(members.len() + 1);
        let initiator_channel = channels.pop().unwrap();
        let handles: Vec<_> = members
            .into_iter()
            .zip(channels)
            .map(|((name, mode, config), channel)| {
                thread::spawn(move || {
                    let (responder, _) = Scripted::new(mode);
                    Node::new(Agent::new(name).unwrap(), channel, responder, config).run()
                })
            })
            .collect();
        let mut initiator = Node::new(
            Agent::new("coordinator").unwrap(),
            initiator_channel,
            NoModel,
            quick(),
        );
        initiator.start(&init(&names)).unwrap();
        let initiator_done = initiator.run();
        let members_done = handles.into_iter().map(|h| h.join().unwrap()).collect();
        (members_done, initiator_done)
    }

    #[test]
    fn a_run_among_members_ends_with_the_same_winner_for_all() {
        let (members, initiator) =
            run_group(vec![("a", Mode::Good, quick()), ("b", Mode::Good, quick())]);
        let winners: Vec<_> = members
            .iter()
            .map(|done| {
                let report = done.as_ref().expect("a member reaches the end");
                assert_eq!(
                    report.outcome,
                    Some(ioc_concord::protocol::Outcome::Success)
                );
                report.winner.as_ref().map(|w| w.id.clone())
            })
            .collect();
        assert!(winners[0].is_some());
        assert_eq!(winners[0], winners[1]);
        // the initiator takes no part, and sees the same end
        let report = initiator.expect("the initiator reaches the end");
        assert_eq!(
            report.outcome,
            Some(ioc_concord::protocol::Outcome::Success)
        );
    }

    #[test]
    fn a_harness_that_fails_once_is_called_again() {
        let (members, _) = run_group(vec![
            ("a", Mode::FailsFirst(1), quick()),
            ("b", Mode::Good, quick()),
        ]);
        assert!(members.iter().all(|done| done.is_ok()), "{members:?}");
    }

    #[test]
    fn a_harness_that_keeps_failing_ends_its_node_with_the_error() {
        let broken = NodeConfig {
            harness_retries: 1,
            ..quick()
        };
        let (members, initiator) = run_group(vec![
            ("a", Mode::AlwaysFails, broken),
            ("b", Mode::Good, quick()),
        ]);
        assert!(
            matches!(&members[0], Err(NodeError::Harness(error)) if error.contains("failed")),
            "{:?}",
            members[0]
        );
        // a tells the others it is gone, and they end the run at once rather
        // than at their timers or their deadline
        for done in [&members[1], &initiator] {
            let report = done.as_ref().expect("the run ends");
            assert_eq!(
                report.outcome,
                Some(ioc_concord::protocol::Outcome::Aborted)
            );
            let reason = report.reason.as_ref().expect("a reason");
            assert_eq!(reason.reason, "missing-agent");
            assert_eq!(reason.agent.as_deref(), Some("a"));
        }
    }

    #[test]
    fn an_answer_that_is_refused_every_time_ends_the_node() {
        let patient = NodeConfig {
            deadline: Some(Duration::from_secs(3)),
            ..quick()
        };
        let (members, _) = run_group(vec![
            ("a", Mode::NotAnAnswer, quick()),
            ("b", Mode::Good, patient),
        ]);
        // `attempts` is the `max_attempts` of `quick()`
        assert!(
            matches!(
                &members[0],
                Err(NodeError::Refused { kind: "init-reply", attempts: 2, .. })
            ),
            "{:?}",
            members[0]
        );
    }

    #[test]
    fn a_stopped_node_returns_at_once() {
        let mut channels = group(2);
        let (responder, calls) = Scripted::new(Mode::Good);
        let mut node = Node::new(
            Agent::new("a").unwrap(),
            channels.remove(0),
            responder,
            quick(),
        );
        node.stop_flag().store(true, Ordering::SeqCst);
        assert!(matches!(node.run(), Err(NodeError::Stopped)));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    /// Set `stop` after `after`, from another thread.
    fn stop_after(stop: Arc<AtomicBool>, after: Duration) {
        thread::spawn(move || {
            thread::sleep(after);
            stop.store(true, Ordering::SeqCst);
        });
    }

    #[test]
    fn the_deadline_counts_from_the_run_and_not_from_the_wait_for_one() {
        let mut channels = group(2);
        let (responder, _) = Scripted::new(Mode::Good);
        let config = NodeConfig {
            deadline: Some(Duration::from_millis(50)),
            ..quick()
        };
        let mut node = Node::new(
            Agent::new("a").unwrap(),
            channels.remove(0),
            responder,
            config,
        );
        // no run comes: the node waits past its deadline, until it is stopped
        stop_after(node.stop_flag(), Duration::from_millis(300));
        assert!(matches!(node.run(), Err(NodeError::Stopped)));
    }

    #[test]
    fn a_run_that_does_not_end_is_given_up_at_the_deadline() {
        let mut channels = group(3);
        let _b = channels.pop().unwrap();
        let mut initiator = Node::new(
            Agent::new("coordinator").unwrap(),
            channels.pop().unwrap(),
            NoModel,
            quick(),
        );
        // b never answers, and the run's own timers are far off
        initiator.start(&init(&["a", "b"])).unwrap();
        let config = NodeConfig {
            deadline: Some(Duration::from_millis(300)),
            ..quick()
        };
        let (responder, _) = Scripted::new(Mode::Good);
        let mut node = Node::new(
            Agent::new("a").unwrap(),
            channels.pop().unwrap(),
            responder,
            config,
        );
        assert!(matches!(node.run(), Err(NodeError::Deadline(_))));
        // and a tells the others it is gone
        let cancel = (0..10)
            .filter_map(|_| initiator.channel.recv(Duration::from_millis(10)).unwrap())
            .find(|text| text.contains("concord-cancel"))
            .expect("a cancel");
        assert!(cancel.contains(r#"agent="a""#), "{cancel}");
    }

    #[test]
    fn a_peer_that_keeps_sending_does_not_hold_back_the_timers_of_the_run() {
        // a, the initiator and a chatty member that is not in the run
        let mut channels = group(3);
        let mut chatty = channels.pop().unwrap();
        let mut initiator = Node::new(
            Agent::new("coordinator").unwrap(),
            channels.pop().unwrap(),
            NoModel,
            quick(),
        );
        // b, the other participant, never answers: a gives up on it after a
        // second, as nobody is asked again
        let params = InitParams::default().timeout(1).retries(0);
        initiator
            .start(&ConcordInit {
                params,
                ..init(&["a", "b"])
            })
            .unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let chatting = Arc::clone(&done);
        let chat = thread::spawn(move || {
            while !chatting.load(Ordering::SeqCst) {
                chatty.broadcast("not a CONCORD message").unwrap();
                thread::sleep(Duration::from_millis(1));
            }
        });
        let (responder, _) = Scripted::new(Mode::Good);
        // a poll far longer than the gaps between the messages: `recv` does
        // not time out while the peer chats
        let config = NodeConfig {
            poll: Duration::from_millis(500),
            deadline: Some(Duration::from_secs(20)),
            ..quick()
        };
        let mut node = Node::new(
            Agent::new("a").unwrap(),
            channels.pop().unwrap(),
            responder,
            config,
        );
        let ended = node.run();
        done.store(true, Ordering::SeqCst);
        chat.join().unwrap();
        let report = ended.expect("the run is aborted, not given up at the deadline");
        assert_eq!(
            report.outcome,
            Some(ioc_concord::protocol::Outcome::Aborted)
        );
        let reason = report.reason.expect("a reason");
        assert_eq!(
            (reason.reason.as_str(), reason.agent.as_deref()),
            ("missing-agent", Some("b"))
        );
    }

    /// Fails after setting a flag: a harness that is stopped while it works.
    struct StopsThenFails(Arc<AtomicBool>);

    impl Responder for StopsThenFails {
        fn respond(&mut self, _task: &Task, _prompt: &str) -> Result<String, String> {
            self.0.store(true, Ordering::SeqCst);
            Err("the harness was stopped".to_string())
        }
    }

    /// A harness that remembers the conversation it was asked in.
    struct Recording {
        id: agentbridge_mas::AgentId,
        asked: std::sync::Mutex<Vec<(String, String)>>,
        fail: bool,
    }

    impl CliAdapter for Recording {
        fn agent_id(&self) -> &agentbridge_mas::AgentId {
            &self.id
        }
        fn snapshot_context(
            &self,
        ) -> Result<crate::context::ContextPacket, crate::adapter::CliAdapterError> {
            Ok(crate::context::ContextPacket::new(self.id.0.clone()))
        }
        fn inject_context(
            &self,
            _: &crate::context::ContextPacket,
        ) -> Result<(), crate::adapter::CliAdapterError> {
            Ok(())
        }
        fn execute_prompt(&self, prompt: &str) -> Result<String, crate::adapter::CliAdapterError> {
            self.execute_prompt_in("", prompt)
        }
        fn execute_prompt_in(
            &self,
            conversation: &str,
            prompt: &str,
        ) -> Result<String, crate::adapter::CliAdapterError> {
            self.asked
                .lock()
                .unwrap()
                .push((conversation.to_string(), prompt.to_string()));
            if self.fail {
                Err(crate::adapter::CliAdapterError::Subprocess(
                    "no harness".to_string(),
                ))
            } else {
                Ok("an answer".to_string())
            }
        }
    }

    /// `a` has read the init of a run that `coordinator` opened, and owes its
    /// init reply.
    fn a_node_that_owes_its_init_reply<R: Responder>(
        responder: R,
        config: NodeConfig,
    ) -> (Node<Mesh, R>, Task) {
        let mut channels = group(2);
        let mut initiator = Node::new(
            Agent::new("coordinator").unwrap(),
            channels.pop().unwrap(),
            NoModel,
            quick(),
        );
        initiator.start(&init(&["a", "b"])).unwrap();
        let mut node = Node::new(
            Agent::new("a").unwrap(),
            channels.pop().unwrap(),
            responder,
            config,
        );
        let text = node.channel.recv(Duration::from_secs(1)).unwrap().unwrap();
        let step = node.agent.receive(&text, None).unwrap();
        node.apply(step).unwrap();
        let task = node.agent.due().into_iter().next().unwrap();
        (node, task)
    }

    #[test]
    fn the_harness_is_asked_in_the_conversation_of_the_run() {
        let adapter = |fail| {
            Arc::new(Recording {
                id: agentbridge_mas::AgentId("harness".to_string()),
                asked: Default::default(),
                fail,
            })
        };
        let (mut node, task) = a_node_that_owes_its_init_reply(NoModel, quick());
        let working = adapter(false);
        assert_eq!(working.agent_id().0, "harness");
        working.snapshot_context().unwrap();
        working.inject_context(&crate::context::ContextPacket::new("harness")).unwrap();
        assert_eq!(working.execute_prompt("unscoped").unwrap(), "an answer");
        working.asked.lock().unwrap().clear();
        let mut responder = HarnessResponder::new(working.clone());
        assert_eq!(responder.respond(&task, "write it").unwrap(), "an answer");
        assert_eq!(
            *working.asked.lock().unwrap(),
            [(task.run_id().to_string(), "write it".to_string())]
        );
        let mut responder = HarnessResponder::new(adapter(true));
        let error = responder.respond(&task, "write it").unwrap_err();
        assert!(error.contains("no harness"), "{error}");
        // and a node takes the failure as the error of its harness
        assert!(matches!(node.ask(&task, "x"), Err(NodeError::Harness(_))));
    }

    #[test]
    fn a_node_tells_its_observer_what_happens_and_sends_the_init_to_the_group() {
        let mut channels = group(2);
        let mut initiator = Node::new(
            Agent::new("coordinator").unwrap(),
            channels.remove(0),
            NoModel,
            quick(),
        );
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        initiator.observe(move |event| log.lock().unwrap().push(event.event.to_string()));
        initiator.start(&init(&["a", "b"])).unwrap();
        assert_eq!(initiator.agent().me(), "coordinator");
        assert!(!seen.lock().unwrap().is_empty());
        let sent = channels[0].recv(Duration::from_secs(1)).unwrap().unwrap();
        assert!(sent.contains("concord-init"), "{sent}");
        // a run is opened once
        let again = initiator.start(&init(&["a", "b"]));
        assert!(matches!(again, Err(NodeError::Concord(_))), "{again:?}");
    }

    #[test]
    fn a_message_that_does_not_fit_the_run_is_skipped() {
        let mut channels = group(2);
        let (responder, _) = Scripted::new(Mode::Good);
        let config = NodeConfig {
            deadline: Some(Duration::from_millis(100)),
            ..quick()
        };
        let mut node = Node::new(
            Agent::new("a").unwrap(),
            channels.remove(0),
            responder,
            config,
        );
        channels[0].broadcast("this is not a CONCORD message").unwrap();
        // it is not the end of the run: the node goes on until it is stopped
        stop_after(node.stop_flag(), Duration::from_millis(100));
        assert!(matches!(node.run(), Err(NodeError::Stopped)));
    }

    #[test]
    fn a_group_that_is_gone_before_the_run_ends_is_an_error_of_the_channel() {
        let mut channels = group(2);
        let (responder, _) = Scripted::new(Mode::Good);
        let mut node = Node::new(
            Agent::new("a").unwrap(),
            channels.remove(0),
            responder,
            quick(),
        );
        drop(channels);
        let done = node.run();
        assert!(
            matches!(&done, Err(NodeError::Channel(error)) if error.contains("gone")),
            "{done:?}"
        );
    }

    #[test]
    fn a_node_that_is_stopped_while_its_harness_fails_does_not_try_again() {
        let flag = Arc::new(AtomicBool::new(false));
        let (mut node, _) =
            a_node_that_owes_its_init_reply(StopsThenFails(Arc::clone(&flag)), quick());
        node.stop = flag;
        assert!(matches!(node.run(), Err(NodeError::Stopped)));
    }

    #[test]
    fn what_the_others_sent_is_read_with_the_task_and_the_form_of_the_answer() {
        let (mut node, task) = a_node_that_owes_its_init_reply(NoModel, quick());
        node.inbox
            .push("<concord-message>from b</concord-message>".to_string());
        let prompt = node.prompt(&task).unwrap();
        assert!(prompt.contains("from b"), "{prompt}");
        assert!(prompt.contains("HOW TO ANSWER"), "{prompt}");
        assert!(prompt.contains(&*RUN_DESCRIPTION), "{prompt}");
        // how a run goes is told once
        node.described = true;
        assert!(!node.prompt(&task).unwrap().contains(&*RUN_DESCRIPTION));
    }

    #[test]
    fn every_task_after_the_first_carries_the_frame_of_the_run() {
        let (mut node, task) = a_node_that_owes_its_init_reply(NoModel, quick());
        let first = node.prompt(&task).unwrap();
        assert!(!first.contains("THE RUN, as it was opened"), "{first}");
        // a score, for a harness that remembers nothing of the init
        let score = Task::Score(ioc_concord::tasks::ScoreTask {
            run_id: task.run_id().to_string(),
            candidates: Vec::new(),
        });
        let parts = [
            "THE RUN, as it was opened",
            "context: pick one",
            "x_reject: nothing is decided",
            "x_ideal: everyone is satisfied",
            "candidate format: one option",
        ];
        node.described = true;
        let prompt = node.prompt(&score).unwrap();
        for part in parts {
            assert!(prompt.contains(part), "{part}: {prompt}");
        }
    }

    #[test]
    fn a_node_is_paced_by_default_and_its_errors_say_what_happened() {
        let config = NodeConfig::default();
        assert_eq!((config.max_attempts, config.harness_retries), (3, 2));
        assert_eq!(config.deadline, None);
        let errors = [
            (NodeError::Channel("down".into()), "channel: down"),
            (NodeError::Harness("busy".into()), "harness: busy"),
            (
                NodeError::Refused {
                    kind: "score",
                    attempts: 3,
                    last: "no".into(),
                },
                "the answer to a score task was refused 3 times: no",
            ),
            (
                NodeError::Unsupported("vote"),
                "a vote task is not supported by this version of the node",
            ),
            (
                NodeError::Deadline(Duration::from_secs(5)),
                "the run did not end within 5s",
            ),
            (
                NodeError::Stopped,
                "the node was stopped before the run ended",
            ),
        ];
        for (error, text) in errors {
            assert_eq!(error.to_string(), text);
        }
    }
}
