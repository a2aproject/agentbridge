// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

//! Adapters that record what they were asked to send, for tests and examples.

use std::sync::Mutex;

use crate::{MessagingAdapter, TaskAdapter, TaskEnvelope};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishedMessage {
    pub topic: String,
    pub payload: Vec<u8>,
}

#[derive(Default)]
pub struct RecordingMessagingAdapter {
    published: Mutex<Vec<PublishedMessage>>,
}

impl RecordingMessagingAdapter {
    pub fn published_messages(&self) -> Result<Vec<PublishedMessage>, String> {
        self.published
            .lock()
            .map(|guard| guard.clone())
            .map_err(|_| "recording messaging adapter lock poisoned".to_string())
    }
}

impl MessagingAdapter for RecordingMessagingAdapter {
    fn publish(&self, topic: &str, payload: &[u8]) -> Result<(), String> {
        self.published
            .lock()
            .map_err(|_| "recording messaging adapter lock poisoned".to_string())?
            .push(PublishedMessage {
                topic: topic.to_string(),
                payload: payload.to_vec(),
            });
        Ok(())
    }
}

#[derive(Default)]
pub struct RecordingTaskAdapter {
    tasks: Mutex<Vec<TaskEnvelope>>,
}

impl RecordingTaskAdapter {
    pub fn dispatched_tasks(&self) -> Result<Vec<TaskEnvelope>, String> {
        self.tasks
            .lock()
            .map(|guard| guard.clone())
            .map_err(|_| "recording task adapter lock poisoned".to_string())
    }
}

impl TaskAdapter for RecordingTaskAdapter {
    fn dispatch(&self, task: TaskEnvelope) -> Result<(), String> {
        self.tasks
            .lock()
            .map_err(|_| "recording task adapter lock poisoned".to_string())?
            .push(task);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Epoch, PatternKind};

    fn sample_task() -> TaskEnvelope {
        TaskEnvelope {
            task_id: "task-1".to_string(),
            pattern: PatternKind::Development,
            epoch: Epoch(3),
            correlation_id: Some("corr-1".to_string()),
            body: b"hello world".to_vec(),
        }
    }

    #[test]
    fn recording_messaging_adapter_captures_published_messages() {
        let adapter = RecordingMessagingAdapter::default();
        adapter.publish("topic-a", b"payload").expect("publish");
        let published = adapter.published_messages().expect("read");
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].topic, "topic-a");
        assert_eq!(published[0].payload, b"payload");
    }

    #[test]
    fn recording_task_adapter_captures_dispatched_tasks() {
        let adapter = RecordingTaskAdapter::default();
        adapter.dispatch(sample_task()).expect("dispatch");
        let tasks = adapter.dispatched_tasks().expect("read");
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].task_id, "task-1");
    }
}
