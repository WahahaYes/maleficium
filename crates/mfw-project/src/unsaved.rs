//! The clients' unsaved texts: what each has typed into a file and not saved.
//!
//! A text belongs to a file, whichever project it came through. Every read of
//! an index lays the texts over the files its project holds (`live::read`), so
//! one opened later shows them too. A change to a file under the text of another
//! client is refused where every change begins (`OwnWrites::changing`).
//!
//! The texts are locked only to copy or change their list, whatever else is
//! locked: never while the disk is looked at.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use crate::fs::{project_path, rel_to};
use crate::{Project, RootId, guard};

/// The texts of one session, in the order they were laid. A clone shares them.
#[derive(Clone, Default)]
pub struct Unsaved(Arc<Mutex<Vec<Text>>>);

/// One client's text of a file.
#[derive(Clone)]
struct Text {
    client: u64,
    /// The project it came through, which lifts it when the client closes that.
    through: RootId,
    /// The file as the client names it.
    path: PathBuf,
    text: Arc<str>,
}

impl Text {
    /// The canonical path of its file now, which a link on the way may change.
    fn file(&self) -> PathBuf {
        guard::resolved(&self.path)
    }

    /// Whether the disk holds anything else, byte for byte. A file that cannot
    /// be read does.
    fn differs(&self) -> bool {
        !std::fs::read(&self.path).is_ok_and(|disk| disk == self.text.as_bytes())
    }
}

impl Unsaved {
    fn texts(&self) -> MutexGuard<'_, Vec<Text>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The texts as they are now.
    fn list(&self) -> Vec<Text> {
        self.texts().clone()
    }

    /// Lift every text of `client`, or those that came through `root` alone.
    pub fn lift(&self, client: u64, root: Option<RootId>) {
        self.texts()
            .retain(|t| t.client != client || root.is_some_and(|root| root != t.through));
    }
}

/// Lay `client`'s text over the file `rel`, or lift it (no text), which shows
/// the text laid before it again.
pub fn lay(
    p: &Project,
    client: u64,
    rel: &Utf8UnixPath,
    text: Option<String>,
) -> Result<(), String> {
    guard::reject_empty_nul(rel.as_str())?;
    let (through, path) = (p.id, p.root.join(project_path(rel.as_str())?.as_str()));
    let mut texts = p.unsaved.texts();
    texts.retain(|t| (t.client, t.through, &t.path) != (client, through, &path));
    texts.extend(text.map(|text| Text {
        client,
        through,
        path,
        text: text.into(),
    }));
    Ok(())
}

/// The text laid last over each file of the project.
pub(crate) fn shown(p: &Project) -> BTreeMap<String, Arc<str>> {
    let of_project = |t: Text| Some((rel_to(&p.root, &t.file()).ok()?, t.text));
    let shown = p.unsaved.list().into_iter().filter_map(of_project);
    shown.map(|(rel, text)| (rel.into_string(), text)).collect()
}

/// The files of the project with a text, of any client, that is not what the
/// disk holds.
pub fn files(p: &Project) -> Vec<Utf8UnixPathBuf> {
    let texts = p.unsaved.list();
    let of_project = |t: &Text| rel_to(&p.root, &t.file()).ok().filter(|_| t.differs());
    let rels: BTreeSet<_> = texts.iter().filter_map(of_project).collect();
    rels.into_iter().collect()
}

/// Refuses to change what is at `paths`, each a file or a folder with all in it,
/// while a client other than `client` has unsaved text there. A link is changed
/// for those who name their file through it.
pub(crate) fn spare(p: &Project, client: u64, paths: &[impl AsRef<Path>]) -> Result<(), String> {
    let texts = p.unsaved.list();
    let under = |t: &Text| {
        let mut names = [t.path.clone(), t.file()].into_iter();
        let at = names.find(|at| paths.iter().any(|path| at.starts_with(path)))?;
        let rel = rel_to(&p.root, &at).map(Utf8UnixPathBuf::into_string);
        t.differs()
            .then(|| rel.unwrap_or_else(|_| at.display().to_string()))
    };
    let theirs = texts.iter().filter(|t| t.client != client);
    let rels: BTreeSet<_> = theirs.filter_map(under).collect();
    if rels.is_empty() {
        return Ok(());
    }
    let rels = rels.into_iter().collect::<Vec<_>>().join(", ");
    Err(format!("unsaved in an editor: {rels}"))
}
