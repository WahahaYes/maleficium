//! Session events: what the core pushes to its subscribers as it happens.

use crate::compile::JobOutcome;
use maleficium_events::{Actor, CompileLine};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};
use ts_rs::TS;

/// One thing that happened in the session.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum SessionEvent {
    /// A job of `main` in `root` moved on.
    Job {
        job: String,
        kind: JobKind,
        root: String,
        main: String,
        actor: Actor,
        update: JobUpdate,
    },
}

/// What a job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum JobKind {
    Compile,
    Bundle,
    Preview,
}

/// How a job moved on: a line it printed, or its outcome.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum JobUpdate {
    Line(CompileLine),
    Done(JobOutcome),
}

/// The subscribers' channels by subscriber; one whose receiver is gone is
/// dropped at the next publish.
#[derive(Default)]
pub(crate) struct Bus(Mutex<HashMap<String, Sender<SessionEvent>>>);

impl Bus {
    fn senders(&self) -> std::sync::MutexGuard<'_, HashMap<String, Sender<SessionEvent>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn publish(&self, event: &SessionEvent) {
        self.senders().retain(|_, s| s.send(event.clone()).is_ok());
    }

    /// A channel for subscriber `key`; its earlier channel, if any, ends.
    pub(crate) fn subscribe(&self, key: &str) -> Receiver<SessionEvent> {
        let (tx, rx) = channel();
        self.senders().insert(key.to_string(), tx);
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_subscriber_that_subscribes_again_ends_its_earlier_channel() {
        let bus = Bus::default();
        let old = bus.subscribe("main");
        let other = bus.subscribe("other");
        let new = bus.subscribe("main");
        assert!(old.recv().is_err(), "the old channel ends");
        drop((new, other));
        assert_eq!(bus.senders().len(), 2);
    }
}
