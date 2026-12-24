//! The session: what it is, the projects it has open, and the events the
//! service pushes to its subscribers as they happen.

use crate::Service;
use crate::compile::JobOutcome;
use maleficium_events::Actor;
use mfw_project::live::{self, Indexes};
use mfw_project::{Project, RootId};
use mfw_structure::CompileLine;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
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
    fn senders(&self) -> MutexGuard<'_, HashMap<u64, Sender<SessionEvent>>> {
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

/// The clients' unsaved texts by file, each file's in the order they were
/// laid: the index shows the last. Its lock is taken before an index's, never
/// under one.
#[derive(Default)]
pub(crate) struct Overlays(Mutex<HashMap<FileKey, Vec<(u64, String)>>>);

type FileKey = (RootId, Utf8UnixPathBuf);

impl Overlays {
    fn files(&self) -> MutexGuard<'_, HashMap<FileKey, Vec<(u64, String)>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lay `client`'s text over `file`, or lift it (`None`), which shows the
    /// text laid before it again.
    pub(crate) fn set(
        &self,
        indexes: &Indexes,
        client: u64,
        file: FileKey,
        text: Option<String>,
    ) -> Result<(), String> {
        let mut files = self.files();
        let mut held = files.remove(&file).unwrap_or_default();
        held.retain(|(c, _)| *c != client);
        held.extend(text.map(|t| (client, t)));
        let newest = held.last().map(|(_, t)| t.clone());
        live::overlay(indexes, file.0, &file.1, newest)?;
        if !held.is_empty() {
            files.insert(file, held);
        }
        Ok(())
    }

    /// Lift every text of `client`, or those in `root` alone.
    pub(crate) fn release(&self, indexes: &Indexes, client: u64, root: Option<RootId>) {
        let theirs: Vec<FileKey> = self
            .files()
            .iter()
            .filter(|((r, _), _)| root.is_none_or(|root| root == *r))
            .filter(|(_, held)| held.iter().any(|(c, _)| *c == client))
            .map(|(file, _)| file.clone())
            .collect();
        for file in theirs {
            if let Err(e) = self.set(indexes, client, file, None) {
                eprintln!("an unsaved text was not lifted: {e}");
            }
        }
    }

    /// The files of `p` with a text that is not, byte for byte, what the disk
    /// holds. One that cannot be read counts.
    pub(crate) fn unsaved(&self, p: &Project) -> Vec<Utf8UnixPathBuf> {
        let mut rels: Vec<_> = self
            .files()
            .iter()
            .filter(|((root, rel), held)| {
                *root == p.id() && {
                    let disk = mfw_project::fs::read_bytes(p, rel).ok();
                    held.iter()
                        .any(|(_, t)| disk.as_deref() != Some(t.as_bytes()))
                }
            })
            .map(|((_, rel), _)| rel.clone())
            .collect();
        rels.sort();
        rels
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Request, Response};
    use crate::{Attached, ClientKind, ServiceConfig};

    /// A session lists its open projects with their main files. The index
    /// shows the unsaved text laid last by any client, until that client lifts
    /// it, opens the project again or goes. A text is unsaved while it is not
    /// what the disk holds, whether or not the index shows it.
    #[test]
    fn a_session_holds_its_projects_and_its_clients_unsaved_texts() {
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

        let id = paper.root_id;
        let p = &cx.project(id).unwrap();
        let call = |by: &Attached, op: &str, rest: serde_json::Value| {
            let mut params = serde_json::json!({"rootId": id});
            params
                .as_object_mut()
                .unwrap()
                .extend(rest.as_object().unwrap().clone());
            let req = serde_json::json!({"op": op, "params": params});
            by.call(serde_json::from_value::<Request>(req).unwrap())
                .unwrap()
        };
        let lay = |by: &Attached, rel: &str, text: Option<&str>| {
            let answer = call(
                by,
                "bufferSync",
                serde_json::json!({"rel": rel, "text": text}),
            );
            assert!(matches!(answer, Response::BufferSync(())));
        };
        let open_index = |by: &Attached| call(by, "indexOpen", serde_json::json!({}));
        let shown = || {
            let text = |l: &live::Live| l.index.get("main.tex").unwrap().text.map(str::to_owned);
            live::with(p, cx.indexes(), text).unwrap().unwrap()
        };
        let unsaved = || cx.overlays().unsaved(p);
        let disk = "\\documentclass{article}";
        let (a, b) = (cx.attach(ClientKind::Window), cx.attach(ClientKind::Window));

        lay(&a, "main.tex", Some("a"));
        lay(&b, "main.tex", Some("b"));
        assert_eq!(shown(), "b", "the newest");
        lay(&a, "main.tex", Some("a again"));
        assert_eq!(shown(), "a again", "the newest, whoever attached last");
        lay(&a, "main.tex", None);
        assert_eq!(shown(), "b", "lifting one text leaves the other client's");
        lay(&a, "main.tex", Some("a"));
        open_index(&b);
        assert_eq!(shown(), "a", "opening the index lifts the caller's alone");
        lay(&b, "main.tex", Some("b"));
        drop(b.clone());
        assert_eq!(shown(), "b", "a clone is the same client, still here");
        drop(b);
        assert_eq!(shown(), "a", "a client's texts go with it");
        open_index(&a);
        assert_eq!(shown(), disk);
        assert!(unsaved().is_empty());

        lay(&a, "main.tex", Some(disk));
        assert!(unsaved().is_empty(), "the same as the disk");
        lay(&a, "new.tex", Some(""));
        lay(&a, "main.tex", Some("a"));
        let c = cx.attach(ClientKind::Window);
        lay(&c, "main.tex", Some(disk));
        assert_eq!(unsaved(), ["main.tex", "new.tex"], "a's, under c's");
        std::fs::write(dir.join("paper/main.tex"), "a\r\n").unwrap();
        lay(&c, "main.tex", None);
        lay(&a, "main.tex", Some("a\n"));
        assert_eq!(unsaved(), ["main.tex", "new.tex"], "other line endings");
        lay(&a, "main.tex", Some("a\r\n"));
        assert_eq!(unsaved(), ["new.tex"]);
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
