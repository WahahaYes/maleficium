//! Export a project's outputs and sources to a destination outside it: the
//! compiled pdf as a copy, the sources as a zip. Nothing is written inside
//! the project.

use crate::Core;

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use ts_rs::TS;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

/// What an export wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Exported {
    /// The file written.
    pub path: String,
    pub bytes: u64,
    /// Root-relative paths packed (zip only; empty for a pdf).
    #[ts(as = "Vec<String>")]
    pub files: Vec<Utf8UnixPathBuf>,
}

/// How the refusal of an export that `overwrite` would let through ends.
pub(crate) const PASS_OVERWRITE: &str = "pass overwrite: true to replace it";

/// An absolute destination whose directory exists, outside the root, and that
/// is not a link, which a write would follow. Its name ends in `ext`, in any
/// letter case, when the export writes one file. The destination itself may
/// not exist yet, so its parent is canonicalized.
pub(crate) fn destination(root: &Path, dest: &str, ext: Option<&str>) -> Result<PathBuf, String> {
    let d = Path::new(dest);
    if !d.is_absolute() {
        return Err(format!("export destination must be absolute: {dest}"));
    }
    let name = d
        .file_name()
        .ok_or_else(|| format!("export destination has no file name: {dest}"))?;
    let dir = d
        .parent()
        .ok_or_else(|| format!("export destination has no directory: {dest}"))?;
    let parent = dunce::canonicalize(dir).map_err(|e| {
        format!(
            "export destination's folder {} cannot be reached ({e}): the export writes {} inside a folder that already exists",
            dir.display(),
            name.to_string_lossy()
        )
    })?;
    let out = parent.join(name);
    if out.starts_with(root) {
        return Err(String::from(
            "export destination is inside the project: choose a folder outside it",
        ));
    }
    if let Some(ext) = ext
        && !name.to_string_lossy().to_lowercase().ends_with(ext)
    {
        return Err(format!(
            "export destination does not end in {ext}: {dest}. Pass a file path that does, such as {}",
            out.with_file_name(format!("paper{ext}")).display()
        ));
    }
    if out.is_symlink() {
        return Err(format!(
            "export destination is a symlink: {}",
            out.display()
        ));
    }
    Ok(out)
}

/// Refuses to write over what is at `out` unless the caller said `overwrite`.
pub(crate) fn check_overwrite(out: &Path, overwrite: bool) -> Result<(), String> {
    if !overwrite && crate::fs::occupied(out) {
        return Err(format!(
            "{} already exists: choose another destination, or {PASS_OVERWRITE}",
            out.display()
        ));
    }
    Ok(())
}

/// Refuses to write over one of `sources`, the files the export reads, under
/// whatever name `out` gives it.
fn check_not_source(out: &Path, sources: &[PathBuf]) -> Result<(), String> {
    if !out.is_file() {
        return Ok(());
    }
    let file = |path: &Path| {
        same_file::Handle::from_path(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))
    };
    let there = file(out)?;
    for source in sources {
        if file(source)? == there {
            return Err(format!(
                "export destination {} is a file the export reads: choose another destination",
                out.display()
            ));
        }
    }
    Ok(())
}

/// The file at `out`, open to be written: a new one, or an emptied one when
/// `overwrite`.
fn create(out: &Path, overwrite: bool) -> Result<std::fs::File, String> {
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .create_new(!overwrite)
        .open(out)
        .map_err(|e| format!("cannot write {}: {e}", out.display()))
}

/// Copy main_rel's compiled pdf to `dest`, over what is there only when
/// `overwrite`.
pub fn export_pdf(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    dest: &str,
    overwrite: bool,
) -> Result<Exported, String> {
    let root = super::fs::session_root(cx, root_id)?;
    let o = super::outputs_of(cx, root_id, main_rel)?;
    let pdf = o.outdir.join(&o.pdf_name);
    if !pdf.is_file() {
        return Err(super::outputs::no_pdf(main_rel));
    }
    let out = destination(&root, dest, Some(".pdf"))?;
    check_not_source(&out, std::slice::from_ref(&pdf))?;
    check_overwrite(&out, overwrite)?;
    let mut pdf = std::fs::File::open(&pdf).map_err(|e| format!("export failed: {e}"))?;
    let bytes = std::io::copy(&mut pdf, &mut create(&out, overwrite)?)
        .map_err(|e| format!("export failed: {e}"))?;
    Ok(Exported {
        path: out.to_string_lossy().to_string(),
        bytes,
        files: Vec::new(),
    })
}

/// Every file under `root` but hidden names and their folders.
pub(crate) fn walk_sources(root: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut stack = vec![Utf8UnixPathBuf::new()];
    while let Some(rel) = stack.pop() {
        let dir = root.join(rel.as_str());
        let entries =
            std::fs::read_dir(&dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = crate::fs::path_text(Path::new(&name))?;
            let Ok(ft) = entry.file_type() else { continue };
            let child = rel.join(name);
            if super::is_hidden_name(name) {
                continue;
            }
            if ft.is_dir() {
                stack.push(child);
            } else if ft.is_file() {
                out.push(child.into_string());
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Zip the project's sources (uncompressed) to `dest`, over what is there
/// only when `overwrite`.
pub fn export_zip(
    cx: &Core,
    root_id: &str,
    dest: &str,
    overwrite: bool,
) -> Result<Exported, String> {
    let root = super::fs::session_root(cx, root_id)?;
    let out = destination(&root, dest, Some(".zip"))?;
    let files = walk_sources(&root)?;
    let sources: Vec<_> = files.iter().map(|rel| root.join(rel)).collect();
    check_not_source(&out, &sources)?;
    check_overwrite(&out, overwrite)?;
    let mut entries = Vec::with_capacity(files.len());
    for rel in &files {
        let data = std::fs::read(root.join(rel)).map_err(|e| format!("cannot read {rel}: {e}"))?;
        entries.push((rel.clone(), data));
    }
    let zip = zip_stored(&entries)?;
    create(&out, overwrite)?
        .write_all(&zip)
        .map_err(|e| format!("export failed: {e}"))?;
    Ok(Exported {
        path: out.to_string_lossy().to_string(),
        bytes: zip.len() as u64,
        files: files.into_iter().map(Utf8UnixPathBuf::from).collect(),
    })
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A zip archive of `(name, bytes)` entries, stored without compression.
/// UTF-8 names (general-purpose bit 11); no zip64, so each entry and the
/// whole archive stay under 4 GiB.
pub fn zip_stored(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    const UTF8: u16 = 1 << 11;
    let too_big = || String::from("project too large to zip (4 GiB limit)");
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, data) in entries {
        let offset = u32::try_from(out.len()).map_err(|_| too_big())?;
        let size = u32::try_from(data.len()).map_err(|_| too_big())?;
        let crc = crc32(data);
        let name_len = u16::try_from(name.len()).map_err(|_| format!("path too long: {name}"))?;
        let common = |v: &mut Vec<u8>| {
            v.extend_from_slice(&20u16.to_le_bytes()); // version needed
            v.extend_from_slice(&UTF8.to_le_bytes());
            v.extend_from_slice(&0u16.to_le_bytes()); // stored
            v.extend_from_slice(&0u16.to_le_bytes()); // mod time
            v.extend_from_slice(&0x21u16.to_le_bytes()); // mod date 1980-01-01
            v.extend_from_slice(&crc.to_le_bytes());
            v.extend_from_slice(&size.to_le_bytes());
            v.extend_from_slice(&size.to_le_bytes());
            v.extend_from_slice(&name_len.to_le_bytes());
            v.extend_from_slice(&0u16.to_le_bytes()); // extra length
        };
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        common(&mut out);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        common(&mut central);
        central.extend_from_slice(&0u16.to_le_bytes()); // comment length
        central.extend_from_slice(&0u16.to_le_bytes()); // disk number
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
        central.extend_from_slice(&0u32.to_le_bytes()); // external attributes
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let count = u16::try_from(entries.len()).map_err(|_| String::from("too many files to zip"))?;
    let cd_offset = u32::try_from(out.len()).map_err(|_| too_big())?;
    let cd_size = u32::try_from(central.len()).map_err(|_| too_big())?;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn stored_zip_has_one_entry_per_file_and_a_central_directory() {
        let z = zip_stored(&[
            ("main.tex".into(), b"x".to_vec()),
            ("ch/a.tex".into(), b"yy".to_vec()),
        ])
        .unwrap();
        assert_eq!(&z[..4], &[0x50, 0x4b, 0x03, 0x04]);
        let eocd = z.len() - 22;
        assert_eq!(&z[eocd..eocd + 4], &[0x50, 0x4b, 0x05, 0x06]);
        assert_eq!(u16::from_le_bytes([z[eocd + 10], z[eocd + 11]]), 2);
        let cd = u32::from_le_bytes(z[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
        assert_eq!(&z[cd..cd + 4], &[0x50, 0x4b, 0x01, 0x02]);
    }

    fn project(cx: &Core, name: &str) -> (String, PathBuf) {
        let dir = crate::test_scratch::dir(&format!("export-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("ch")).unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join("main.tex"), "x").unwrap();
        std::fs::write(dir.join("ch/a.tex"), "y").unwrap();
        std::fs::write(dir.join("main.aux"), "z").unwrap();
        std::fs::write(dir.join(".git/HEAD"), "ref").unwrap();
        let canon = dunce::canonicalize(&dir).unwrap();
        let id = format!("exp-{name}");
        super::super::fs::grant_root(cx, &id, &canon.to_string_lossy()).unwrap();
        (id, canon)
    }

    #[test]
    fn zip_packs_sources_only_and_refuses_a_destination_inside() {
        let cx = &Core::default();
        let (id, root) = project(cx, "zip");
        let out = crate::test_scratch::dir("export.zip");
        let zip = |overwrite| export_zip(cx, &id, &out.to_string_lossy(), overwrite);
        let e = zip(false).unwrap();
        assert_eq!(
            e.files,
            vec!["ch/a.tex".to_string(), "main.tex".to_string()]
        );
        assert_eq!(e.bytes, std::fs::metadata(&out).unwrap().len());
        // A second export replaces the first only when told to.
        std::fs::write(root.join("main.tex"), "changed").unwrap();
        let held = std::fs::read(&out).unwrap();
        let again = zip(false).unwrap_err();
        assert!(again.contains("already exists"), "{again}");
        assert_eq!(std::fs::read(&out).unwrap(), held);
        assert_eq!(zip(true).unwrap().files, e.files);
        assert_ne!(std::fs::read(&out).unwrap(), held);
        std::fs::write(root.join("main.tex"), "x").unwrap();
        let inside = root.join("ch/out.zip");
        assert!(
            export_zip(cx, &id, &inside.to_string_lossy(), false)
                .unwrap_err()
                .contains("inside the project")
        );
        assert!(export_zip(cx, &id, "relative.zip", false).is_err());
        // Another name of a file it would pack is not written over.
        let hard = crate::test_scratch::dir("export-hard.zip");
        let _ = std::fs::remove_file(&hard);
        std::fs::hard_link(root.join("main.tex"), &hard).unwrap();
        let e = export_zip(cx, &id, &hard.to_string_lossy(), true).unwrap_err();
        assert!(e.contains("is a file the export reads"), "{e}");
        assert_eq!(std::fs::read(root.join("main.tex")).unwrap(), b"x");
        std::fs::remove_file(hard).unwrap();
        // A link there is not written through, into the project or elsewhere.
        #[cfg(unix)]
        {
            let link = crate::test_scratch::dir("export-link.zip");
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(root.join("main.tex"), &link).unwrap();
            let e = export_zip(cx, &id, &link.to_string_lossy(), true).unwrap_err();
            assert!(e.contains("is a symlink"), "{e}");
            assert_eq!(std::fs::read(root.join("main.tex")).unwrap(), b"x");
        }
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn pdf_export_needs_a_compile_and_copies_bytes() {
        let cx = &Core::default();
        let (id, _root) = project(cx, "pdf");
        let out = crate::test_scratch::dir("export.pdf");
        let main = Utf8UnixPath::new("main.tex");
        let pdf = |overwrite| export_pdf(cx, &id, main, &out.to_string_lossy(), overwrite);
        assert!(pdf(false).unwrap_err().contains("no compiled pdf"));
        let o = super::super::outputs_of(cx, &id, main).unwrap();
        std::fs::create_dir_all(&o.outdir).unwrap();
        std::fs::write(o.outdir.join(&o.pdf_name), b"%PDF-1.7 test").unwrap();
        assert_eq!(pdf(false).unwrap().bytes, 13);
        assert_eq!(std::fs::read(&out).unwrap(), b"%PDF-1.7 test");
        std::fs::write(o.outdir.join(&o.pdf_name), b"%PDF-2").unwrap();
        assert!(pdf(false).unwrap_err().contains("already exists"));
        assert_eq!(std::fs::read(&out).unwrap(), b"%PDF-1.7 test");
        assert_eq!(pdf(true).unwrap().bytes, 6);
        assert_eq!(std::fs::read(&out).unwrap(), b"%PDF-2");
        // Only a name of its type is taken, in any letter case.
        let named = |name| {
            let dest = out.with_file_name(name);
            let _ = std::fs::remove_file(&dest);
            let done = export_pdf(cx, &id, main, &dest.to_string_lossy(), true);
            assert_eq!(dest.exists(), done.is_ok(), "{name}");
            let _ = std::fs::remove_file(dest);
            done
        };
        named("export-named.b.PDF").unwrap();
        for name in [
            "export-named",
            "export-named.b",
            "export-named.pdf.",
            "export-named.html",
        ] {
            let e = named(name).unwrap_err();
            assert!(
                e.contains("does not end in .pdf") && e.contains("paper.pdf"),
                "{e}"
            );
        }
        // The compiled pdf is not written over itself, under any name.
        let pdf = o.outdir.join(&o.pdf_name);
        let hard = out.with_file_name("export-hard.pdf");
        let _ = std::fs::remove_file(&hard);
        std::fs::hard_link(&pdf, &hard).unwrap();
        for dest in [&pdf, &hard] {
            for overwrite in [false, true] {
                let e = export_pdf(cx, &id, main, &dest.to_string_lossy(), overwrite).unwrap_err();
                assert!(e.contains("is a file the export reads"), "{e}");
                assert_eq!(std::fs::read(&pdf).unwrap(), b"%PDF-2");
            }
        }
        std::fs::remove_file(hard).unwrap();
        let _ = std::fs::remove_file(out);
        let _ = std::fs::remove_dir_all(&o.outdir);
    }
}
