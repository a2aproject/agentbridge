// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! A harness as an ACCORD specialist.
//!
//! An initiator's request reaches the harness as the text it wrote. The
//! library's guidance says how a model answers it ([`render_task`]), so a
//! harness with no ACCORD skill installed still answers as the protocol asks.
//! [`Specialist`] puts that guidance in front of an ACCORD request and passes
//! every other prompt through as it is.
//!
//! An ACCORD request is recognised by its text: after an optional delivery
//! line it starts with the name of one of its requests (see
//! [`ioc_accord::guidance::Task::parse`]).

use std::borrow::Cow;
use std::sync::Arc;

use agentbridge_mas::AgentId;
use ioc_accord::guidance::{render_task, Task};

use crate::adapter::{CliAdapter, CliAdapterError};
use crate::context::ContextPacket;

/// A [`CliAdapter`] that answers ACCORD requests as the library's guidance
/// says, and everything else as the adapter it wraps does.
pub struct Specialist {
    inner: Arc<dyn CliAdapter>,
}

impl Specialist {
    pub fn new(inner: Arc<dyn CliAdapter>) -> Self {
        Self { inner }
    }

    /// What the harness reads for `prompt`: the guidance and the request when
    /// it is an ACCORD request, else `prompt` itself. The guidance asks for
    /// "your agent id", which the initiator checks each reply against: `agent`.
    pub fn prompt<'a>(agent: &str, prompt: &'a str) -> Cow<'a, str> {
        match Task::parse(prompt) {
            Ok(task) => Cow::Owned(format!(
                "Your agent id is `{agent}`.\n\n{}",
                render_task(&task)
            )),
            Err(_) => Cow::Borrowed(prompt),
        }
    }

    fn prompt_for<'a>(&self, prompt: &'a str) -> Cow<'a, str> {
        Self::prompt(&self.inner.agent_id().0, prompt)
    }
}

impl CliAdapter for Specialist {
    fn agent_id(&self) -> &AgentId {
        self.inner.agent_id()
    }

    fn snapshot_context(&self) -> Result<ContextPacket, CliAdapterError> {
        self.inner.snapshot_context()
    }

    fn inject_context(&self, ctx: &ContextPacket) -> Result<(), CliAdapterError> {
        self.inner.inject_context(ctx)
    }

    fn execute_prompt(&self, prompt: &str) -> Result<String, CliAdapterError> {
        self.inner.execute_prompt(&self.prompt_for(prompt))
    }

    fn execute_prompt_in(
        &self,
        conversation: &str,
        prompt: &str,
    ) -> Result<String, CliAdapterError> {
        self.inner
            .execute_prompt_in(conversation, &self.prompt_for(prompt))
    }

    fn execute_prompt_in_traced(
        &self,
        conversation: &str,
        prompt: &str,
        trace_env: &[(String, String)],
    ) -> Result<String, CliAdapterError> {
        self.inner
            .execute_prompt_in_traced(conversation, &self.prompt_for(prompt), trace_env)
    }

    fn kill_in_flight(&self) {
        self.inner.kill_in_flight()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ioc_accord::session::{InitArgs, Session};
    use std::sync::Mutex;

    /// Answers `reply` and keeps what it was asked.
    struct Recorder {
        id: AgentId,
        asked: Mutex<Vec<(Option<String>, String)>>,
        killed: Mutex<bool>,
    }

    impl Recorder {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                id: AgentId("harness".to_string()),
                asked: Mutex::new(Vec::new()),
                killed: Mutex::new(false),
            })
        }

        fn asked(&self) -> Vec<(Option<String>, String)> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl CliAdapter for Recorder {
        fn agent_id(&self) -> &AgentId {
            &self.id
        }
        fn snapshot_context(&self) -> Result<ContextPacket, CliAdapterError> {
            Ok(ContextPacket::new(self.id.0.clone()))
        }
        fn inject_context(&self, _: &ContextPacket) -> Result<(), CliAdapterError> {
            Ok(())
        }
        fn execute_prompt(&self, prompt: &str) -> Result<String, CliAdapterError> {
            self.asked.lock().unwrap().push((None, prompt.to_string()));
            Ok("reply".to_string())
        }
        fn execute_prompt_in(
            &self,
            conversation: &str,
            prompt: &str,
        ) -> Result<String, CliAdapterError> {
            self.asked
                .lock()
                .unwrap()
                .push((Some(conversation.to_string()), prompt.to_string()));
            Ok("reply".to_string())
        }
        fn kill_in_flight(&self) {
            *self.killed.lock().unwrap() = true;
        }
    }

    /// The request of each phase that a real session writes first.
    fn convene_request() -> String {
        let mut session = Session::new();
        let out = session
            .init(&InitArgs {
                specialists: "ops,dev".into(),
                key_terms: "latency".into(),
                task: "cut the p95 latency".into(),
                state_id: Some("abcd1234".into()),
                ..InitArgs::default()
            })
            .unwrap();
        out["messages"]["ops"].as_str().unwrap().to_string()
    }

    #[test]
    fn an_accord_request_is_read_with_the_guidance() {
        let request = convene_request();
        let harness = Recorder::new();
        let specialist = Specialist::new(harness.clone());
        assert_eq!(
            specialist.execute_prompt_in("ctx", &request).unwrap(),
            "reply"
        );
        let asked = harness.asked();
        assert_eq!(asked.len(), 1);
        let (conversation, prompt) = &asked[0];
        assert_eq!(conversation.as_deref(), Some("ctx"));
        assert_ne!(prompt, &request, "the guidance is added");
        assert!(prompt.contains(&request), "and the request stays as it was");
        assert_eq!(
            prompt,
            &format!(
                "Your agent id is `harness`.\n\n{}",
                render_task(&Task::parse(&request).unwrap())
            ),
            "it is the library's own rendering, after the id its replies name"
        );
    }

    #[test]
    fn every_way_of_asking_gets_the_guidance() {
        let request = convene_request();
        let harness = Recorder::new();
        let specialist = Specialist::new(harness.clone());
        specialist.execute_prompt(&request).unwrap();
        specialist.execute_prompt_in("c", &request).unwrap();
        specialist
            .execute_prompt_in_traced("c", &request, &[])
            .unwrap();
        let asked = harness.asked();
        assert_eq!(asked.len(), 3);
        assert!(asked
            .iter()
            .all(|(_, p)| p.contains(&request) && p != &request));
    }

    #[test]
    fn any_other_prompt_goes_through_as_it_is() {
        let harness = Recorder::new();
        let specialist = Specialist::new(harness.clone());
        for prompt in [
            "write a parser",
            "",
            "please do the GROUND_REQUEST later",
            // leading whitespace: the text is taken as the initiator wrote it
            " CONVENE_REQUEST",
        ] {
            specialist.execute_prompt_in("c", prompt).unwrap();
        }
        let asked: Vec<String> = harness.asked().into_iter().map(|(_, p)| p).collect();
        assert_eq!(
            asked,
            [
                "write a parser",
                "",
                "please do the GROUND_REQUEST later",
                " CONVENE_REQUEST"
            ]
        );
    }

    #[test]
    fn what_is_not_a_prompt_is_the_harness_own() {
        let harness = Recorder::new();
        let specialist = Specialist::new(harness.clone());
        assert_eq!(specialist.agent_id().0, "harness");
        assert!(specialist.snapshot_context().is_ok());
        assert!(specialist
            .inject_context(&ContextPacket::new("harness".to_string()))
            .is_ok());
        specialist.kill_in_flight();
        assert!(*harness.killed.lock().unwrap());
    }
}
