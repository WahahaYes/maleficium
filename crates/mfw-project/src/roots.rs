//! A project's id, and `roots.json` in the app's data folder, which remembers
//! projects across sessions. Every process that opens projects writes that
//! file, one at a time.

use crate::dirs::{self, Dirs};
use crate::{Project, guard};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use ts_rs::TS;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

/// A folder's id, the [`dirs::path_hash`] of its canonical path. It is written as 32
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
        Self(dirs::path_hash(canon))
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
/// Past [`MAX_REMEMBERED`], those used longest ago are forgotten.
pub(crate) fn remember(p: &Project, main: Option<&Utf8UnixPath>) -> Result<(), String> {
    let _lock = dirs::lock(&p.dirs.data().join("roots.lock"))
        .map_err(|e| format!("roots.json cannot be locked: {e}"))?;
    let mut all = load(&p.dirs)?;
    let had = all.remove(&p.id).and_then(|r| r.main);
    while all.len() >= MAX_REMEMBERED
        && let Some(oldest) = all.iter().min_by_key(|(_, r)| r.last_used)
    {
        let id = *oldest.0;
        all.remove(&id);
    }
    let now = Remembered {
        path: p.root.to_path_buf(),
        main: main.map(Utf8UnixPath::to_owned).or(had),
        last_used: crate::now_ms(),
    };
    all.insert(p.id, now);
    let json = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
    dirs::write_whole(&file(&p.dirs), &json).map_err(|e| format!("roots.json is unwritable: {e}"))
}

/// The main file chosen for the project, unless `roots.json` cannot be read.
pub(crate) fn chosen_main(p: &Project) -> Result<Option<Utf8UnixPathBuf>, String> {
    Ok(load(&p.dirs)?.remove(&p.id).and_then(|r| r.main))
}

/// The folder remembered as `id`, if it still has that id.
pub(crate) fn remembered(id: RootId, dirs: &Dirs) -> Result<PathBuf, String> {
    load(dirs)?
        .remove(&id)
        .and_then(|r| guard::canonical_root(r.path.to_str()?).ok())
        .filter(|root| RootId::of(root) == id)
        .ok_or_else(|| format!("unknown project root: {id}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mainfile::set_association;
    use crate::test_scratch::{dir, project};

    /// Dirs no other test uses.
    fn own_dirs(name: &str) -> Dirs {
        let dir = dir(name);
        let _ = std::fs::remove_dir_all(&dir);
        Dirs::under(&dir)
    }

    #[test]
    fn a_folder_opens_under_the_id_of_its_canonical_path() {
        let dirs = &Dirs::scratch();
        let (p, root) = project("roots-ü", &[]);
        let around = root.join("..").join("roots-ü");
        let opened = Project::open(&around.to_string_lossy(), dirs, &Default::default()).unwrap();
        assert_eq!((opened.id, opened.root()), (p.id, &*root));
        for bad in ["relative/dir", "/tmp/a\0b", ""] {
            assert!(
                Project::open(bad, dirs, &Default::default()).is_err(),
                "{bad:?}"
            );
        }
    }

    /// A later session opens a remembered project by its id alone, while its
    /// folder still has that id.
    #[test]
    fn a_later_session_finds_a_project_and_its_main_file() {
        let dirs = &own_dirs("roots-later");
        let (_, root) = project("roots-later-proj", &[("ch/main.tex", "")]);
        let open = || {
            let p = Project::open(&root.to_string_lossy(), dirs, &Default::default()).unwrap();
            p.remember().unwrap();
            p
        };
        let id = open().id;
        let main = Utf8UnixPath::new("ch/main.tex");
        set_association(
            &Project::reopen(id, dirs, &Default::default()).unwrap(),
            main,
        )
        .unwrap();
        // Opening it again keeps the choice.
        open();
        let later = &Project::reopen(id, dirs, &Default::default()).unwrap();
        assert_eq!(later.root(), root);
        assert_eq!(chosen_main(later).unwrap().unwrap(), main);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(
            Project::reopen(id, dirs, &Default::default()).is_err(),
            "it is gone"
        );
        #[cfg(unix)]
        {
            let (_, other) = project("roots-later-other", &[]);
            std::os::unix::fs::symlink(other, &root).unwrap();
            let e = Project::reopen(id, dirs, &Default::default())
                .err()
                .unwrap();
            assert_eq!(e, format!("unknown project root: {id}"));
        }
    }

    #[test]
    fn roots_json_forgets_the_longest_unused() {
        let dirs = &own_dirs("roots-cap");
        let (_, root) = project("roots-cap-proj", &[]);
        let id = |n: usize| -> RootId { format!("{n:032x}").parse().unwrap() };
        let remembered = |n: usize| Remembered {
            path: root.clone(),
            main: None,
            last_used: n as u64,
        };
        let full: BTreeMap<_, _> = (0..MAX_REMEMBERED)
            .map(|n| (id(n), remembered(n)))
            .collect();
        std::fs::create_dir_all(dirs.data()).unwrap();
        std::fs::write(file(dirs), serde_json::to_vec(&full).unwrap()).unwrap();
        let opened = Project::open(&root.to_string_lossy(), dirs, &Default::default()).unwrap();
        opened.remember().unwrap();
        let left = load(dirs).unwrap();
        assert_eq!(left.len(), MAX_REMEMBERED);
        let kept = [id(0), id(1), opened.id].map(|id| left.contains_key(&id));
        assert_eq!(kept, [false, true, true]);
    }

    /// Sessions that open projects at once all have theirs remembered.
    #[test]
    fn sessions_share_roots_json() {
        let dirs = &own_dirs("roots-shared");
        std::thread::scope(|s| {
            for n in 0..8 {
                s.spawn(move || {
                    let (_, root) = project(&format!("roots-shared-{n}"), &[]);
                    let p = Project::open(&root.to_string_lossy(), dirs, &Default::default());
                    p.unwrap().remember().unwrap();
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
            let p = Project::open(&root.to_string_lossy(), dirs, &Default::default()).unwrap();
            set_association(&p, main)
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
