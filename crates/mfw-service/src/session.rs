//! The session: what it is, the projects it has open, and the events the
//! core pushes to its subscribers as they happen.

use crate::Core;
use crate::compile::JobOutcome;
use maleficium_events::Actor;
use mfw_structure::CompileLine;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};
use ts_rs::TS;
use typed_path::Utf8UnixPathBuf;

/// Who can reach a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SessionMode {
    /// The app's, with its window open.
    Window,
    /// The app's, with no window.
    Background,
    /// One process's own: nothing else can join it.
    Private,
}

/// An open project: the id the other operations take, its canonical path and
/// its main file (root-relative), when it has one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    pub root_id: String,
    pub path: String,
    #[ts(as = "Option<String>")]
    pub main: Option<Utf8UnixPathBuf>,
}

/// The session as a client sees it.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub pid: u32,
    pub mode: SessionMode,
    pub version: String,
    pub data_dir: String,
    pub projects: Vec<ProjectInfo>,
}

fn project(cx: &Core, root_id: String, path: &std::path::Path) -> Result<ProjectInfo, String> {
    Ok(ProjectInfo {
        path: path.to_string_lossy().into_owned(),
        main: mfw_project::mainfile::main_rel(&cx.project(&root_id)?),
        root_id,
    })
}

/// Register the folder at `path` as a session root.
pub fn open_project(cx: &Core, path: &str) -> Result<ProjectInfo, String> {
    let (canon, root_id) = cx.roots().grant_project(path)?;
    project(cx, root_id, &canon)
}

/// This session, and every project open in it.
pub fn info(cx: &Core) -> Result<SessionInfo, String> {
    Ok(SessionInfo {
        pid: std::process::id(),
        mode: cx.mode(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        data_dir: cx.dirs().data().to_string_lossy().into_owned(),
        projects: cx
            .roots()
            .all()?
            .into_iter()
            .map(|(id, path)| project(cx, id, &path))
            .collect::<Result<_, _>>()?,
    })
}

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
    fn the_session_lists_its_open_projects_with_their_main_files() {
        let cx = &Core::default();
        let dir = mfw_project::test_scratch::dir("session-info");
        let _ = std::fs::remove_dir_all(&dir);
        for name in ["empty", "paper"] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
        }
        std::fs::write(dir.join("paper/main.tex"), "\\documentclass{article}").unwrap();
        let open = |name: &str| open_project(cx, &dir.join(name).to_string_lossy()).unwrap();
        let (paper, empty) = (open("paper"), open("empty"));
        assert_eq!(paper.main, Some("main.tex".into()));
        assert_eq!(empty.main, None);
        let i = info(cx).unwrap();
        assert_eq!((i.pid, i.mode), (std::process::id(), SessionMode::Private));
        assert_eq!(i.data_dir, cx.dirs().data().to_string_lossy());
        assert_eq!(i.projects, [empty, paper]);
    }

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
