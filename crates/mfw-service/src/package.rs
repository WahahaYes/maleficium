//! The interactive package, `maleficium-interactive.sty`, in a project: one
//! made from a template holds it, and any other can be given it.

use crate::Core;
use mfw_project::templates::{self, Created};
use std::path::Path;
use typed_path::Utf8UnixPath;

const PACKAGE: &str = "maleficium-interactive.sty";
const STY: &[u8] = include_bytes!("../../../embed-runtime/tex/maleficium-interactive.sty");

/// Makes a project from a template ([`templates::create`]), the package
/// beside its main file.
pub fn create_project(
    cx: &Core,
    template: &str,
    parent: Option<&str>,
    name: Option<&str>,
) -> Result<Created, String> {
    let (made, new) = templates::create(cx.dirs(), template, parent, name)?;
    if new {
        let main = Path::new(&made.root).join(made.main.as_str());
        std::fs::write(main.with_file_name(PACKAGE), STY)
            .map_err(|e| format!("cannot write {PACKAGE}: {e}"))?;
    }
    Ok(made)
}

/// Writes the package beside `main_rel` in project `root_id` and returns its
/// root-relative path. Refused when a file of that name is already there: the
/// project's own copy is never replaced.
pub fn add(cx: &Core, root_id: &str, main_rel: &Utf8UnixPath) -> Result<String, String> {
    let rel = mfw_project::fs::main_dir(main_rel).join(PACKAGE);
    let abs = mfw_project::fs::resolve_write(&cx.project(root_id)?, rel.as_str())?;
    let mut f = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&abs)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(format!("{rel} already exists; it is left as it is"));
        }
        Err(e) => return Err(format!("could not add {rel}: {e}")),
    };
    std::io::Write::write_all(&mut f, STY).map_err(|e| format!("could not add {rel}: {e}"))?;
    cx.owns().mark_written(&abs, STY);
    Ok(rel.into_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp(name: &str) -> PathBuf {
        let d = mfw_project::test_scratch::dir(&format!("package-{name}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        dunce::canonicalize(&d).unwrap()
    }

    #[test]
    fn a_created_project_and_welcome_both_carry_the_package() {
        let cx = &Core::on_fake_engine(mfw_project::Dirs::under(&tmp("data")));
        let parent = tmp("created");
        let sty = |made: &Created| Path::new(&made.root).join(PACKAGE);
        let ids = templates::list().templates.into_iter().map(|t| t.id);
        for id in ids.chain([templates::WELCOME.to_string()]) {
            let made = create_project(cx, &id, Some(&parent.to_string_lossy()), None).unwrap();
            assert_eq!(std::fs::read(sty(&made)).unwrap(), STY, "{id}");
        }
        let welcome = || create_project(cx, templates::WELCOME, None, None).unwrap();
        let sty = sty(&welcome());
        assert_eq!(std::fs::read(&sty).unwrap(), STY);
        // Welcome is made once: what its author did to the copy stays.
        std::fs::remove_file(&sty).unwrap();
        welcome();
        assert!(!sty.exists());
    }

    /// A project that lacks the package gets the bundled copy beside its
    /// main file, and never over a file of that name already there.
    #[test]
    fn a_project_without_the_interactive_package_gets_it_beside_its_main_file() {
        let cx = &Core::default();
        let dir = tmp("added");
        std::fs::create_dir_all(dir.join("paper")).unwrap();
        let (canon, id) = cx.roots().grant_project(&dir.to_string_lossy()).unwrap();

        assert_eq!(
            add(cx, &id, Utf8UnixPath::new("paper/main.tex")).unwrap(),
            "paper/maleficium-interactive.sty"
        );
        let added = std::fs::read(canon.join("paper").join(PACKAGE)).unwrap();
        assert_eq!(added, STY);
        assert_eq!(
            add(cx, &id, Utf8UnixPath::new("main.tex")).unwrap(),
            PACKAGE
        );

        std::fs::write(canon.join("paper").join(PACKAGE), "% mine").unwrap();
        assert_eq!(
            add(cx, &id, Utf8UnixPath::new("paper/main.tex")).unwrap_err(),
            "paper/maleficium-interactive.sty already exists; it is left as it is"
        );
        assert_eq!(
            std::fs::read_to_string(canon.join("paper").join(PACKAGE)).unwrap(),
            "% mine"
        );
        assert!(add(cx, &id, Utf8UnixPath::new("../main.tex")).is_err());
    }
}
