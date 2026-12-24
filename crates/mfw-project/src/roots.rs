//! The projects a session has open, by id, and `roots.json` in the app's data
//! folder, which remembers projects across sessions. Every process that opens
//! projects writes that file, one at a time.

use crate::dirs::{self, Dirs};
use crate::{Project, guard};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use ts_rs::TS;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

/// A folder's id, half the SHA-256 of its canonical path. It is written as 32
/// lowercase hex digits, and any other spelling is refused as it is parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, schemars::JsonSchema, TS)]
#[schemars(inline)]
pub struct RootId(
    #[ts(as = "String")]
    #[schemars(with = "String")]
    [u8; 16],
);

impl RootId {
    /// The id of the folder at `canon`, a canonical path.
    pub(crate) fn of(canon: &Path) -> Self {
        let hash = Sha256::digest(canon.as_os_str().as_encoded_bytes());
        Self(std::array::from_fn(|i| hash[i]))
    }
}

impl fmt::Display for RootId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:032x}", u128::from_be_bytes(self.0))
    }
}

impl Serialize for RootId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl std::str::FromStr for RootId {
    type Err = String;
    fn from_str(id: &str) -> Result<Self, String> {
        let digits = id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        u128::from_str_radix(id, 16)
            .ok()
            .filter(|_| digits && id.len() == 32)
            .map(|id| Self(id.to_be_bytes()))
            .ok_or_else(|| "a project id is 32 lowercase hex digits".to_string())
    }
}

impl<'de> Deserialize<'de> for RootId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let id = String::deserialize(d)?;
        id.parse().map_err(serde::de::Error::custom)
    }
}

/// The most projects `roots.json` remembers.
const MAX_REMEMBERED: usize = 1_000;

/// What `roots.json` holds of a project.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Remembered {
    path: PathBuf,
    /// The main file the author chose.
    #[serde(skip_serializing_if = "Option::is_none")]
    main: Option<Utf8UnixPathBuf>,
    /// Epoch milliseconds.
    last_used: u64,
}

fn file(dirs: &Dirs) -> PathBuf {
    dirs.data().join("roots.json")
}

/// Every remembered project; none when the file is missing or damaged.
fn load(dirs: &Dirs) -> Result<BTreeMap<RootId, Remembered>, String> {
    match std::fs::read(file(dirs)) {
        Ok(json) => Ok(serde_json::from_slice(&json).unwrap_or_default()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("roots.json is unreadable: {e}")),
    }
}

/// Remember the project as used now, with `main` or else the main file it had.
/// Folders that are gone are forgotten, and then those used longest ago.
pub(crate) fn remember(p: &Project, main: Option<&Utf8UnixPath>) -> Result<(), String> {
    let _lock = dirs::lock(&p.dirs.data().join("roots.lock"))
        .map_err(|e| format!("roots.json cannot be locked: {e}"))?;
    let mut all = load(p.dirs)?;
    let had = all.remove(&p.id).and_then(|r| r.main);
    all.retain(|_, r| r.path.try_exists().unwrap_or(true));
    while all.len() >= MAX_REMEMBERED
        && let Some(oldest) = all.iter().min_by_key(|(_, r)| r.last_used)
    {
        let id = *oldest.0;
        all.remove(&id);
    }
    let now = Remembered {
        path: p.root.clone(),
        main: main.map(Utf8UnixPath::to_owned).or(had),
        last_used: crate::now_ms(),
    };
    all.insert(p.id, now);
    let json = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
    dirs::write_whole(&file(p.dirs), &json).map_err(|e| format!("roots.json is unwritable: {e}"))
}

/// The main file chosen for the project.
pub(crate) fn chosen_main(p: &Project) -> Option<Utf8UnixPathBuf> {
    load(p.dirs).ok()?.remove(&p.id)?.main
}

/// The open projects' canonical folders by id. A folder stays readable until
/// this is dropped.
pub struct Roots {
    dirs: Dirs,
    open: Mutex<HashMap<RootId, PathBuf>>,
}

impl Roots {
    /// None open yet; the app's files go into `dirs`.
    pub fn new(dirs: Dirs) -> Self {
        Self {
            dirs,
            open: Mutex::default(),
        }
    }

    /// Open the folder at `path`; its id.
    pub fn open(&self, path: &str) -> Result<RootId, String> {
        let root = guard::canonical_root(path)?;
        let id = RootId::of(&root);
        self.add(id, root)?;
        Ok(id)
    }

    /// Opens `root` as `id` and remembers it. A project that cannot be
    /// remembered is still open in this session.
    fn add(&self, id: RootId, root: PathBuf) -> Result<(), String> {
        let mut open = self.open.lock().map_err(|_| "roots lock poisoned")?;
        if open.get(&id).is_some_and(|held| *held != root) {
            return Err(format!("another open project has the id {id}"));
        }
        open.insert(id, root.clone());
        drop(open);
        let dirs = &self.dirs;
        if let Err(e) = remember(&Project { id, root, dirs }, None) {
            eprintln!("project {id} is open but not remembered: {e}");
        }
        Ok(())
    }

    /// The ids of the open projects, in the order of their paths.
    pub fn all(&self) -> Result<Vec<RootId>, String> {
        let open = self.open.lock().map_err(|_| "roots lock poisoned")?;
        let mut roots: Vec<_> = open.iter().collect();
        roots.sort_by_key(|(_, root)| *root);
        Ok(roots.into_iter().map(|(id, _)| *id).collect())
    }

    /// The canonical folder of the project `id`. One an earlier session opened
    /// is opened again if its folder still has that id.
    pub fn get(&self, id: RootId) -> Result<PathBuf, String> {
        let open = self.open.lock().map_err(|_| "roots lock poisoned")?;
        if let Some(root) = open.get(&id) {
            return Ok(root.clone());
        }
        drop(open);
        let root = load(&self.dirs)?
            .remove(&id)
            .and_then(|r| guard::canonical_root(r.path.to_str()?).ok())
            .filter(|root| RootId::of(root) == id)
            .ok_or_else(|| format!("unknown project root: {id}"))?;
        self.add(id, root.clone())?;
        Ok(root)
    }

    /// The project `id`.
    pub fn project(&self, id: RootId) -> Result<Project<'_>, String> {
        let root = self.get(id)?;
        Ok(Project {
            id,
            root,
            dirs: &self.dirs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mainfile::{main_rel, set_association};
    use crate::test_scratch::{dir, project};

    /// Dirs no other test uses.
    fn own_dirs(name: &str) -> Dirs {
        let dir = dir(name);
        let _ = std::fs::remove_dir_all(&dir);
        Dirs::under(&dir)
    }

    #[test]
    fn a_folder_opens_under_the_id_of_its_canonical_path() {
        let roots = Roots::new(Dirs::scratch());
        let (p, root) = project("roots-ü", &[]);
        let id = roots.open(&root.join("..").join("roots-ü").to_string_lossy());
        assert_eq!(id, Ok(p.id));
        assert_eq!(roots.get(p.id).unwrap(), root);
        // Another folder never takes an id that is open.
        let other = dir("roots-other");
        roots.open.lock().unwrap().insert(p.id, other.clone());
        assert!(roots.open(&root.to_string_lossy()).is_err());
        assert_eq!(roots.get(p.id).unwrap(), other);
        for bad in ["relative/dir", "/tmp/a\0b", ""] {
            assert!(roots.open(bad).is_err(), "{bad:?}");
        }
    }

    /// A later session opens a remembered project by its id alone, while its
    /// folder still has that id.
    #[test]
    fn a_later_session_finds_a_project_and_its_main_file() {
        let dirs = own_dirs("roots-later");
        let (_, root) = project("roots-later-proj", &[]);
        let id = Roots::new(dirs.clone())
            .open(&root.to_string_lossy())
            .unwrap();
        let main = Utf8UnixPath::new("ch/main.tex");
        set_association(&Roots::new(dirs.clone()).project(id).unwrap(), main).unwrap();
        // Opening it again keeps the choice.
        Roots::new(dirs.clone())
            .open(&root.to_string_lossy())
            .unwrap();
        let later = Roots::new(dirs.clone());
        assert_eq!(later.get(id).unwrap(), root);
        assert_eq!(main_rel(&later.project(id).unwrap()).unwrap(), main);
        assert_eq!(later.all().unwrap(), [id]);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(Roots::new(dirs.clone()).get(id).is_err(), "it is gone");
        #[cfg(unix)]
        {
            let (_, other) = project("roots-later-other", &[]);
            std::os::unix::fs::symlink(other, &root).unwrap();
            let e = Roots::new(dirs).get(id).unwrap_err();
            assert_eq!(e, format!("unknown project root: {id}"));
        }
    }

    #[test]
    fn roots_json_forgets_missing_folders_and_the_longest_unused() {
        let dirs = &own_dirs("roots-cap");
        let (_, root) = project("roots-cap-proj", &[]);
        let id = |n: usize| -> RootId { format!("{n:032x}").parse().unwrap() };
        let remembered = |n: usize| Remembered {
            path: if n == 5 {
                root.join("gone")
            } else {
                root.clone()
            },
            main: None,
            last_used: n as u64,
        };
        let full: BTreeMap<_, _> = (0..=MAX_REMEMBERED)
            .map(|n| (id(n), remembered(n)))
            .collect();
        std::fs::create_dir_all(dirs.data()).unwrap();
        std::fs::write(file(dirs), serde_json::to_vec(&full).unwrap()).unwrap();
        let opened = Roots::new(dirs.clone())
            .open(&root.to_string_lossy())
            .unwrap();
        let left = load(dirs).unwrap();
        assert_eq!(left.len(), MAX_REMEMBERED);
        let kept = [id(0), id(1), id(5), opened].map(|id| left.contains_key(&id));
        assert_eq!(kept, [false, true, false, true]);
    }

    /// Sessions that open projects at once all have theirs remembered.
    #[test]
    fn sessions_share_roots_json() {
        let dirs = &own_dirs("roots-shared");
        std::thread::scope(|s| {
            for n in 0..8 {
                s.spawn(move || {
                    let (_, root) = project(&format!("roots-shared-{n}"), &[]);
                    Roots::new(dirs.clone()).open(&root.to_string_lossy())
                });
            }
        });
        assert_eq!(load(dirs).unwrap().len(), 8);
    }

    #[test]
    fn a_project_opens_when_roots_json_is_damaged_or_out_of_reach() {
        let dirs = &own_dirs("roots-damaged");
        let (_, root) = project("roots-damaged-proj", &[]);
        let main = Utf8UnixPath::new("main.tex");
        let open = || {
            let roots = Roots::new(dirs.clone());
            let id = roots.open(&root.to_string_lossy()).unwrap();
            set_association(&roots.project(id).unwrap(), main)
        };
        std::fs::create_dir_all(dirs.data()).unwrap();
        std::fs::write(file(dirs), "{nope").unwrap();
        assert_eq!(open(), Ok(()));
        assert_eq!(load(dirs).unwrap().len(), 1, "replaced");
        std::fs::remove_file(file(dirs)).unwrap();
        std::fs::create_dir(file(dirs)).unwrap();
        assert!(open().is_err(), "the choice is not saved");
    }

    #[test]
    fn a_sent_id_is_32_lowercase_hex_digits() {
        let parse = |id: &str| serde_json::from_value::<RootId>(id.into());
        let id = "00ff".repeat(8);
        assert_eq!(serde_json::to_value(parse(&id).unwrap()).unwrap(), id);
        for bad in [
            "",
            "api",
            &id[1..],
            &format!("{id}0"),
            &id.to_uppercase(),
            &format!("+{}", &id[1..]),
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
