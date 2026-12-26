//! The folder of TeX files as the bundle Tectonic reads.

use std::path::{Path, PathBuf};

use tectonic_bundles::Bundle;
use tectonic_bundles::dir::DirBundle;
use tectonic_errors::Result;
use tectonic_io_base::digest::DigestData;
use tectonic_io_base::{InputHandle, IoProvider, OpenResult};
use tectonic_status_base::StatusBackend;

use crate::tex::is_plain;

/// Has only the files of one flat folder. Any other name is not available, so
/// Tectonic goes on to the name with an extension: `DirBundle` alone fails on an
/// absolute path, and leaves the folder by `..`.
pub struct TexFiles {
    dir: PathBuf,
    files: DirBundle,
}

impl TexFiles {
    pub fn new(dir: &Path) -> TexFiles {
        TexFiles {
            dir: dir.to_owned(),
            files: DirBundle::new(dir),
        }
    }

    /// Checks the disk too: opening a name the system cannot hold, such as a
    /// very long one, is an error and not a missing file.
    fn has(&self, name: &str) -> bool {
        is_plain(name) && self.dir.join(name).is_file()
    }
}

impl IoProvider for TexFiles {
    fn input_open_name(
        &mut self,
        name: &str,
        status: &mut dyn StatusBackend,
    ) -> OpenResult<InputHandle> {
        if !self.has(name) {
            return OpenResult::NotAvailable;
        }
        self.files.input_open_name(name, status)
    }

    fn input_open_name_with_abspath(
        &mut self,
        name: &str,
        status: &mut dyn StatusBackend,
    ) -> OpenResult<(InputHandle, Option<PathBuf>)> {
        if !self.has(name) {
            return OpenResult::NotAvailable;
        }
        self.files.input_open_name_with_abspath(name, status)
    }
}

impl Bundle for TexFiles {
    fn get_digest(&mut self) -> Result<DigestData> {
        self.files.get_digest()
    }

    fn all_files(&self) -> Vec<String> {
        self.files.all_files()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Read;
    use tectonic_status_base::NoopStatusBackend;

    #[test]
    fn only_the_folders_own_files_are_there() {
        let root = std::env::temp_dir().join(format!("tex-files-{}", std::process::id()));
        let tex = root.join("tex");
        fs::create_dir_all(&tex).unwrap();
        let digest = "ab".repeat(32);
        fs::write(tex.join("SHA256SUM"), &digest).unwrap();
        fs::write(tex.join("article.cls"), "class").unwrap();
        fs::write(root.join("outside.tex"), "").unwrap();

        let mut files = TexFiles::new(&tex);
        assert_eq!(files.get_digest().unwrap().to_string(), digest);
        let inside = tex.join("article.cls").display().to_string();
        let outside = root.join("outside").display().to_string();
        let long = "a".repeat(300);
        for (name, found) in [
            ("article.cls", true),
            ("missing.sty", false),
            ("../outside.tex", false),
            ("../tex/article.cls", false),
            ("./article.cls", false),
            (&inside, false),
            (&outside, false),
            (&long, false),
            ("", false),
        ] {
            let status = &mut NoopStatusBackend::default();
            match files.input_open_name_with_abspath(name, status) {
                OpenResult::Ok((mut file, path)) => {
                    let mut text = String::new();
                    file.read_to_string(&mut text).unwrap();
                    assert_eq!((found, text.as_str()), (true, "class"), "{name}");
                    assert!(path.is_some(), "{name}");
                }
                OpenResult::NotAvailable => assert!(!found, "{name}"),
                OpenResult::Err(e) => panic!("{name}: {e}"),
            }
            let opened = files.input_open_name(name, status);
            assert_eq!(matches!(opened, OpenResult::Ok(_)), found, "{name}");
        }
        fs::remove_dir_all(&root).unwrap();
    }
}
