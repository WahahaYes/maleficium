//! The session: what it is, the projects it has open, and the events the
//! service pushes to its subscribers as they happen.

use crate::Service;
use crate::compile::JobOutcome;
use maleficium_events::Actor;
use mfw_project::RootId;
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
    /// The app's.
    Window,
    /// One process's own: nothing else can join it.
    Private,
}

/// An open project: the id the other operations take, its canonical path and
/// its main file (root-relative), when it has one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    pub root_id: RootId,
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

fn project(cx: &Service, root_id: RootId) -> Result<ProjectInfo, String> {
    let p = cx.project(root_id)?;
    Ok(ProjectInfo {
        root_id,
        path: p.root().to_string_lossy().into_owned(),
        main: mfw_project::mainfile::main_rel(&p),
    })
}

/// Open the folder at `path` in the session.
pub(crate) fn open_project(cx: &Service, path: &str) -> Result<ProjectInfo, String> {
    project(cx, cx.roots().open(path)?)
}

/// This session, and every project open in it.
pub(crate) fn info(cx: &Service) -> Result<SessionInfo, String> {
    Ok(SessionInfo {
        pid: std::process::id(),
        mode: cx.mode(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        data_dir: cx.dirs().data().to_string_lossy().into_owned(),
        projects: cx
            .roots()
            .all()?
            .into_iter()
            .map(|id| project(cx, id))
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

/// The subscribed clients' channels by client; one whose receiver is gone is
/// dropped at the next publish.
#[derive(Default)]
pub(crate) struct Bus(Mutex<HashMap<u64, Sender<SessionEvent>>>);

impl Bus {
    fn senders(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Sender<SessionEvent>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn publish(&self, event: &SessionEvent) {
        self.senders().retain(|_, s| s.send(event.clone()).is_ok());
    }

    /// A channel for `client`; its earlier channel, if any, ends.
    pub(crate) fn subscribe(&self, client: u64) -> Receiver<SessionEvent> {
        let (tx, rx) = channel();
        self.senders().insert(client, tx);
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientKind, ServiceConfig};

    #[test]
    fn the_session_lists_its_open_projects_with_their_main_files() {
        let cx = &Service::new(ServiceConfig::scratch());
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
        assert_eq!(i.projects, [empty, paper.clone()]);

        // A later service knows the project by its id, with its chosen main.
        let chosen = Some(Utf8UnixPathBuf::from("ch/other.tex"));
        let p = cx.project(paper.root_id).unwrap();
        mfw_project::mainfile::set_association(&p, chosen.as_deref().unwrap()).unwrap();
        let later = &Service::new(ServiceConfig::scratch());
        let found = project(later, paper.root_id).unwrap();
        assert_eq!(
            found,
            ProjectInfo {
                main: chosen,
                ..paper
            }
        );
    }

    #[test]
    fn a_subscriber_that_subscribes_again_ends_its_earlier_channel() {
        let cx = Service::new(ServiceConfig::scratch());
        let (window, other) = (cx.attach(ClientKind::Window), cx.attach(ClientKind::Window));
        let (old, _others) = (window.subscribe(), other.subscribe());
        let _new = window.subscribe();
        assert!(old.recv().is_err(), "the old channel ends");
        assert_eq!(cx.bus().senders().len(), 2);
    }
}
