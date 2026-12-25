//! Export a project's outputs and sources to a destination outside it: the
//! compiled pdf as a copy, the sources as a zip. Nothing is written inside
//! the project.

use crate::{Project, fs, guard, outputs};

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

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
    /// What to know about the file, in a sentence (pdf only): it is older
    /// than the last compile.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub warning: Option<String>,
}

/// How the refusal of an export that `overwrite` would let through ends.
pub const PASS_OVERWRITE: &str = "pass overwrite: true to replace it";

/// Whether `error` is the refusal of [`check_overwrite`], which only asks.
pub fn asks_to_overwrite(error: &str) -> bool {
    error.ends_with(PASS_OVERWRITE)
}

/// An absolute destination whose directory exists, outside the root, and that
/// is not a link, which a write would follow. Its name ends in `ext`, in any
/// letter case, when the export writes one file. The destination itself may
/// not exist yet, so its parent is canonicalized.
pub fn destination(root: &Path, dest: &str, ext: Option<&str>) -> Result<PathBuf, String> {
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
    let parent = guard::canonicalize(dir).map_err(|e| {
        format!(
            "export destination's folder {} cannot be reached ({e}): the export writes {} inside a folder that already exists",
            dir.display(),
            name.to_string_lossy()
        )
    })?;
    fs::check_spelling(&name.to_string_lossy(), cfg!(windows))?;
    let out = parent.join(name);
    if out.is_symlink() {
        return Err(format!(
            "export destination is a symlink: {}",
            out.display()
        ));
    }
    if guard::within(&out, root)? {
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
    Ok(out)
}

/// Refuses to write over what is at `out` unless the caller said `overwrite`.
pub fn check_overwrite(out: &Path, overwrite: bool) -> Result<(), String> {
    if !overwrite && crate::fs::occupied(out) {
        return Err(format!(
            "{} already exists: choose another destination, or {PASS_OVERWRITE}",
            out.display()
        ));
    }
    Ok(())
}

/// A free hidden name beside `out`, for what becomes or was `out`.
pub fn hidden_beside(out: &Path, what: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = out.file_name().unwrap_or_default().to_string_lossy();
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let hidden = format!(".{name}.mfw-{what}-{}-{n}", std::process::id());
        let path = out.with_file_name(hidden);
        if std::fs::symlink_metadata(&path).is_err() {
            return path;
        }
    }
}

/// Writes `bytes` to `out` whole or not at all: they go to a file beside it,
/// which then takes its place, so a failed export leaves what was there. The new
/// file has the permissions of the one it replaces, where the disk keeps any;
/// they must let it be written.
fn write(out: &Path, overwrite: bool, bytes: &[u8]) -> Result<(), String> {
    let stage = hidden_beside(out, "partial");
    let failed = |e| format!("cannot write {}: {e}", out.display());
    let held = match File::options().write(true).open(out) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        held => Some(
            held.and_then(|f| f.metadata())
                .map_err(failed)?
                .permissions(),
        ),
    };
    let mut file = File::create_new(&stage)
        .map_err(|e| format!("cannot make a file beside {}: {e}", out.display()))?;
    if let Some(held) = held {
        // necro-allow rust/swallowed-error: a disk that keeps no permissions has none to lose
        let _ = file.set_permissions(held);
    }
    let written = file
        .write_all(bytes)
        .and_then(|()| fs::sync(&file))
        .map_err(failed);
    // Closed before it is renamed.
    drop(file);
    let written = written.and_then(|()| {
        // It may have appeared since the export began.
        check_overwrite(out, overwrite)?;
        std::fs::rename(&stage, out).map_err(failed)
    });
    if written.is_err() {
        // necro-allow rust/swallowed-error: the caller gets the first error; a failure leaves the hidden file beside the destination
        let _ = std::fs::remove_file(&stage);
    }
    written
}

/// The compiled pdf of `main_rel` at `pdf`, and when it was written, where the
/// platform tells. Refused while the engine writes it, or when it was stopped in
/// the middle of it.
pub fn whole_pdf(
    pdf: &Path,
    main_rel: &Utf8UnixPath,
) -> Result<(Vec<u8>, Option<SystemTime>), String> {
    let modified = || std::fs::metadata(pdf).and_then(|m| m.modified()).ok();
    let written = modified();
    let bytes = std::fs::read(pdf).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => outputs::no_pdf(main_rel),
        _ => format!("cannot read the compiled pdf of {main_rel}: {e}"),
    })?;
    // The engine writes the pdf in place, from its start to this mark.
    if !bytes.trim_ascii_end().ends_with(b"%%EOF") || modified() != written {
        return Err(format!(
            "the compiled pdf of {main_rel} is not whole: wait for a running compile to end, or compile again"
        ));
    }
    Ok((bytes, written))
}

/// Copy main_rel's compiled pdf to `dest`, over what is there only when
/// `overwrite`. Refused when that pdf is not whole ([`whole_pdf`]). Returns when
/// the pdf copied was written too, where the platform tells.
pub fn pdf(
    p: &Project,
    main_rel: &Utf8UnixPath,
    dest: &str,
    overwrite: bool,
) -> Result<(Exported, Option<SystemTime>), String> {
    let o = outputs::outputs_of(p, main_rel)?;
    let pdf = o.outdir.join(&o.pdf_name);
    if !pdf.is_file() {
        return Err(outputs::no_pdf(main_rel));
    }
    let out = destination(&p.root, dest, Some(".pdf"))?;
    if guard::within(&pdf, &out)? {
        return Err(format!(
            "export destination {} is the compiled pdf itself: choose another destination",
            out.display()
        ));
    }
    check_overwrite(&out, overwrite)?;
    let (bytes, written) = whole_pdf(&pdf, main_rel)?;
    write(&out, overwrite, &bytes)?;
    let exported = Exported {
        path: out.to_string_lossy().to_string(),
        bytes: bytes.len() as u64,
        files: Vec::new(),
        warning: None,
    };
    Ok((exported, written))
}

/// Every file under `root` but hidden names and their folders.
pub fn walk_sources(root: &Path) -> Result<Vec<String>, String> {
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
            if crate::fs::is_hidden_name(name) {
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
pub fn zip(p: &Project, dest: &str, overwrite: bool) -> Result<Exported, String> {
    let out = destination(&p.root, dest, Some(".zip"))?;
    check_overwrite(&out, overwrite)?;
    let files = walk_sources(&p.root)?;
    let mut entries = Vec::with_capacity(files.len());
    for rel in &files {
        let data =
            std::fs::read(p.root.join(rel)).map_err(|e| format!("cannot read {rel}: {e}"))?;
        entries.push((rel.clone(), data));
    }
    let zip = zip_stored(&entries)?;
    write(&out, overwrite, &zip)?;
    Ok(Exported {
        path: out.to_string_lossy().to_string(),
        bytes: zip.len() as u64,
        files: files.into_iter().map(Utf8UnixPathBuf::from).collect(),
        warning: None,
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
fn zip_stored(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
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
    use crate::test_scratch;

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

    fn project(name: &'static str) -> (Project<'static>, PathBuf) {
        let sources = [("main.tex", "x"), ("ch/a.tex", "y")];
        let others = [("main.aux", "z"), (".git/HEAD", "ref")];
        test_scratch::project(name, &[sources, others].concat())
    }

    #[test]
    fn zip_packs_sources_only_and_refuses_a_destination_inside() {
        let (p, root) = &project("export-zip");
        let out = test_scratch::dir("export.zip");
        let zip_to = |dest: &Path, overwrite| zip(p, &dest.to_string_lossy(), overwrite);
        let zip = |overwrite| zip_to(&out, overwrite);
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
            zip_to(&inside, false)
                .unwrap_err()
                .contains("inside the project")
        );
        assert!(zip_to(Path::new("relative.zip"), false).is_err());
        // A link there is not written through, into the project or elsewhere.
        #[cfg(unix)]
        {
            let link = test_scratch::dir("export-link.zip");
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(root.join("main.tex"), &link).unwrap();
            let e = zip_to(&link, true).unwrap_err();
            assert!(e.contains("is a symlink"), "{e}");
            assert_eq!(std::fs::read(root.join("main.tex")).unwrap(), b"x");
        }
        // An earlier export keeps its permissions, and one that is protected is
        // not replaced.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = || std::fs::metadata(&out).unwrap().permissions().mode() & 0o777;
            let set = |m| std::fs::set_permissions(&out, PermissionsExt::from_mode(m)).unwrap();
            set(0o600);
            zip(true).unwrap();
            assert_eq!(mode(), 0o600);
            set(0o400);
            assert!(zip(true).unwrap_err().contains("cannot write"));
            assert_eq!(mode(), 0o400);
        }
        // A second name of a project file becomes a file of its own.
        std::fs::remove_file(&out).unwrap();
        std::fs::hard_link(root.join("main.tex"), &out).unwrap();
        zip(true).unwrap();
        assert_eq!(std::fs::read(root.join("main.tex")).unwrap(), b"x");
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn pdf_export_needs_a_compile_and_copies_bytes() {
        let (p, _) = &project("export-pdf");
        let out = test_scratch::dir("export.pdf");
        let main = Utf8UnixPath::new("main.tex");
        let pdf_to = |dest: &Path, overwrite| pdf(p, main, &dest.to_string_lossy(), overwrite);
        let pdf = |overwrite| pdf_to(&out, overwrite);
        assert!(pdf(false).unwrap_err().contains("no compiled pdf"));
        let o = outputs::outputs_of(p, main).unwrap();
        std::fs::create_dir_all(&o.outdir).unwrap();
        std::fs::write(o.outdir.join(&o.pdf_name), b"%PDF-1.7 %%EOF").unwrap();
        assert_eq!(pdf(false).unwrap().0.bytes, 14);
        assert_eq!(std::fs::read(&out).unwrap(), b"%PDF-1.7 %%EOF");
        std::fs::write(o.outdir.join(&o.pdf_name), b"%PDF-2%%EOF\n").unwrap();
        assert!(pdf(false).unwrap_err().contains("already exists"));
        assert_eq!(std::fs::read(&out).unwrap(), b"%PDF-1.7 %%EOF");
        assert_eq!(pdf(true).unwrap().0.bytes, 12);
        assert_eq!(std::fs::read(&out).unwrap(), b"%PDF-2%%EOF\n");
        // Only a name of its type is taken, in any letter case.
        let named = |name| {
            let dest = out.with_file_name(name);
            let _ = std::fs::remove_file(&dest);
            let done = pdf_to(&dest, true);
            assert_eq!(dest.exists(), done.is_ok(), "{name}");
            let _ = std::fs::remove_file(dest);
            done
        };
        named("export-named.b.PDF").unwrap();
        for name in ["export-named", "export-named.b", "export-named.html"] {
            let e = named(name).unwrap_err();
            assert!(
                e.contains("does not end in .pdf") && e.contains("paper.pdf"),
                "{e}"
            );
        }
        // Windows takes a name with a colon for another folder or a hidden part
        // of a file, and drops a dot or a space at the end.
        #[cfg(windows)]
        for (name, why) in [
            ("c:export-named.pdf", "cannot hold ':'"),
            ("export-named.txt:b.pdf", "cannot hold ':'"),
            ("export-named.pdf.", "cannot end with a dot"),
        ] {
            let dest = format!(r"{}\{name}", out.parent().unwrap().display());
            let e = pdf_to(Path::new(&dest), true).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
        // The compiled pdf is not written over itself.
        let pdf = o.outdir.join(&o.pdf_name);
        let e = pdf_to(&pdf, true).unwrap_err();
        assert!(e.contains("is the compiled pdf itself"), "{e}");
        assert_eq!(std::fs::read(&pdf).unwrap(), b"%PDF-2%%EOF\n");
        let _ = std::fs::remove_file(out);
        let _ = std::fs::remove_dir_all(&o.outdir);
    }
}
