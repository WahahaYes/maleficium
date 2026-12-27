//! `compile <input> --tex D [--outdir D] [--synctex] [--keep-logs]`:
//! Tectonic 0.17's `-X compile` for the options the app passes, built from
//! the same library calls the CLI makes so the status lines match. Every TeX
//! file comes from the folder `--tex`. The LaTeX format Tectonic makes from it
//! is kept in `TECTONIC_CACHE_DIR`, and made once more when TeX cannot read it.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use tectonic::FORMAT_SERIAL;
use tectonic::config::PersistentConfig;
use tectonic::driver::{OutputFormat, PassSetting, ProcessingSession, ProcessingSessionBuilder};
use tectonic::errors::EngineError;
use tectonic::status::plain::PlainStatusBackend;
use tectonic::status::{ChatterLevel, StatusBackend};
use tectonic::unstable_opts::UnstableOptions;
use tectonic::{tt_error, tt_note};
use tectonic_bridge_core::{SecuritySettings, SecurityStance};
use tectonic_bundles::Bundle;
use tectonic_errors::{Error, Result};

use crate::tex_files::TexFiles;

struct Options {
    input: String,
    outdir: Option<PathBuf>,
    tex: PathBuf,
    synctex: bool,
    keep_logs: bool,
}

fn parse(args: Vec<OsString>) -> Result<Options> {
    let (mut input, mut outdir, mut tex) = (None, None, None);
    let (mut synctex, mut keep_logs) = (false, false);
    let mut it = args.into_iter();
    let value = |it: &mut std::vec::IntoIter<OsString>, flag: &str| {
        it.next()
            .map(PathBuf::from)
            .ok_or_else(|| Error::msg(format!("{flag} needs a value")))
    };
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("--outdir") => outdir = Some(value(&mut it, "--outdir")?),
            Some("--tex") => tex = Some(value(&mut it, "--tex")?),
            Some("--synctex") => synctex = true,
            Some("--keep-logs") => keep_logs = true,
            Some(flag) if flag.starts_with('-') && flag != "-" => {
                return Err(Error::msg(format!("unknown option {flag}")));
            }
            _ if input.is_none() => input = Some(a.to_string_lossy().into_owned()),
            _ => return Err(Error::msg("exactly one input file")),
        }
    }
    Ok(Options {
        input: input.ok_or_else(|| Error::msg("no input file"))?,
        outdir,
        tex: tex.ok_or_else(|| Error::msg("no --tex folder"))?,
        synctex,
        keep_logs,
    })
}

pub fn run(args: Vec<OsString>) -> i32 {
    let mut status = PlainStatusBackend::new(ChatterLevel::Normal);
    match execute(args, &mut status) {
        Ok(()) => 0,
        Err(e) => {
            status.report_error(&e);
            1
        }
    }
}

fn execute(args: Vec<OsString>, status: &mut dyn StatusBackend) -> Result<()> {
    let o = parse(args)?;
    // The first line the app has always seen from the engine (core's fixtures
    // carry it), kept so the transcript is unchanged.
    tt_note!(
        status,
        "\"version 2\" Tectonic command-line interface activated"
    );
    if !o.tex.is_dir() {
        return Err(Error::msg(format!("no TeX files at {}", o.tex.display())));
    }
    let formats = PersistentConfig::open(false)?.format_cache_path()?;
    let format = latex_format(&formats, &o.tex)?;
    let had_format = format.is_file();

    let mut sess = session(&o, &formats, status)?;
    let mut result = sess.run(status);
    if had_format && result.as_ref().is_err_and(|e| never_started(&o, &sess, e)) {
        // Windows deletes no file that is open.
        drop(sess);
        delete_format(&format)?;
        tt_note!(status, "TeX did not start; making the LaTeX format again");
        sess = session(&o, &formats, status)?;
        result = sess.run(status);
    }
    if let Err(e) = &result
        && let Some(err) = e.downcast_ref::<EngineError>()
    {
        let output = sess.get_stdout_content();
        if output.is_empty() {
            tt_error!(
                status,
                "something bad happened inside {}, but no output was logged",
                err.engine()
            );
        } else {
            tt_error!(
                status,
                "something bad happened inside {}; its output follows:\n",
                err.engine()
            );
            status.dump_error_logs(&output);
        }
    }
    result
}

/// The file in `formats` that Tectonic keeps the LaTeX format of the TeX files
/// in, by the name its `FormatCache` gives it.
fn latex_format(formats: &Path, tex: &Path) -> Result<PathBuf> {
    let digest = TexFiles::new(tex).get_digest()?;
    Ok(formats.join(format!("{digest}-latex-{FORMAT_SERIAL}.fmt")))
}

/// Whether an engine failed before TeX read the document. TeX prints the
/// document's name first, once it has the format and has opened the document,
/// so with a document that opens, no output means the format.
fn never_started(o: &Options, sess: &ProcessingSession, e: &Error) -> bool {
    e.downcast_ref::<EngineError>().is_some()
        && sess.get_stdout_content().is_empty()
        && File::open(&o.input).is_ok()
}

/// Another engine may have deleted the file already.
fn delete_format(format: &Path) -> Result<()> {
    match fs::remove_file(format) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(Error::msg(format!(
            "cannot delete the LaTeX format {}: {e}",
            format.display()
        ))),
        _ => Ok(()),
    }
}

fn session(
    o: &Options,
    formats: &Path,
    status: &mut dyn StatusBackend,
) -> Result<ProcessingSession> {
    let mut sb = ProcessingSessionBuilder::new_with_security(SecuritySettings::new(
        SecurityStance::MaybeAllowInsecures,
    ));
    sb.unstables(UnstableOptions::default())
        .format_name("latex")
        .keep_logs(o.keep_logs)
        .keep_intermediates(false)
        .format_cache_path(formats)
        .synctex(o.synctex)
        .output_format(OutputFormat::Pdf)
        .pass(PassSetting::Default);

    let input = Path::new(&o.input);
    sb.primary_input_path(input);
    let name = input
        .file_name()
        .ok_or_else(|| Error::msg(format!("no basename for input path \"{}\"", o.input)))?;
    sb.tex_input_name(&name.to_string_lossy());
    sb.output_dir(
        input
            .parent()
            .ok_or_else(|| Error::msg(format!("no parent directory for \"{}\"", o.input)))?,
    );
    if let Some(dir) = &o.outdir {
        if !dir.is_dir() {
            return Err(Error::msg(format!(
                "output directory \"{}\" does not exist",
                dir.display()
            )));
        }
        sb.output_dir(dir);
    }
    sb.print_stdout(false);
    sb.bundle(Box::new(TexFiles::new(&o.tex)));
    sb.build_date_from_env(false);

    sb.create(status)
}
