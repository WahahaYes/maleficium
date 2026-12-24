//! The projects a session has open, by id.

use crate::{Dirs, Project, guard};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use ts_rs::TS;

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
        let mut open = self.open.lock().map_err(|_| "roots lock poisoned")?;
        if open.get(&id).is_some_and(|held| *held != root) {
            return Err(format!("another open project has the id {id}"));
        }
        open.insert(id, root);
        Ok(id)
    }

    /// The ids of the open projects, in the order of their paths.
    pub fn all(&self) -> Result<Vec<RootId>, String> {
        let open = self.open.lock().map_err(|_| "roots lock poisoned")?;
        let mut roots: Vec<_> = open.iter().collect();
        roots.sort_by_key(|(_, root)| *root);
        Ok(roots.into_iter().map(|(id, _)| *id).collect())
    }

    /// The canonical folder of the project `id`.
    pub fn get(&self, id: RootId) -> Result<PathBuf, String> {
        let open = self.open.lock().map_err(|_| "roots lock poisoned")?;
        open.get(&id)
            .cloned()
            .ok_or_else(|| format!("unknown project root: {id}"))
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
    use crate::test_scratch::{dir, project};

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
