//! What the compiles of a main file leave, in the app's cache and never in the
//! project. Each run has a folder of its own that nothing changes afterwards. The
//! file `last.json` beside those says how the last run ended and names the folder
//! of the last that succeeded: writing it is what replaces the PDF.

use crate::{Project, RootId, dirs, fs, now_ms};
use mfw_structure::{Diagnostic, MissingDependency};
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use ts_rs::TS;
use typed_path::Utf8UnixPath;

/// What a run or a conversion began longer ago, in milliseconds, has ended,
/// if need be with the app.
const OVER_AFTER_MS: u64 = 60 * 60 * 1000;

/// How a job ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum JobStatus {
    Success,
    Failed,
    TimedOut,
    Cancelled,
}

/// How a finished compile ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CompileOutcome {
    pub status: JobStatus,
    /// Why there is no new PDF, in a sentence; empty on success.
    pub message: String,
    /// The dependency the run lacked, when that is why it failed.
    pub missing: Option<MissingDependency>,
    /// What the document asks for that is not there, and the errors and warnings
    /// of the compile and its widgets: the first 100, errors before warnings.
    pub diagnostics: Vec<Diagnostic>,
    /// How many diagnostics are left out.
    pub truncated: usize,
    /// The PDF's absolute path, on success. The next compile that succeeds
    /// removes the file.
    pub pdf_path: Option<String>,
}

impl CompileOutcome {
    pub fn new(status: JobStatus, message: String) -> Self {
        Self {
            status,
            message,
            missing: None,
            diagnostics: Vec::new(),
            truncated: 0,
            pdf_path: None,
        }
    }
}

/// What `last.json` holds.
#[derive(Default, Serialize, Deserialize)]
pub struct Last {
    /// The name of the folder of the last run that succeeded.
    good: Option<String>,
    /// How the last run ended, and the last lines it printed.
    pub outcome: Option<CompileOutcome>,
    pub lines: Vec<String>,
}

/// A main file, and the folder of what its runs leave.
#[derive(Clone, PartialEq)]
pub struct MainOutputs {
    /// The folder the main file is in, where the engine runs, and its name there.
    pub dir: PathBuf,
    pub main_file: String,
    folder: PathBuf,
}

/// One run.
#[derive(Clone)]
pub struct Run {
    /// The name of its folder: when it began.
    pub name: String,
    pub folder: PathBuf,
    /// The main file's name without `.tex`, by which TeX names its files.
    pub stem: String,
}

impl Run {
    /// The file with the extension `ext` that the run left.
    pub fn file(&self, ext: &str) -> PathBuf {
        self.folder.join(format!("{}.{ext}", self.stem))
    }

    pub fn pdf(&self) -> PathBuf {
        self.file("pdf")
    }
}

/// The outputs of the main file `main_rel`.
pub fn outputs_of(p: &Project, main_rel: &Utf8UnixPath) -> Result<MainOutputs, String> {
    let main = fs::resolve_in(p, main_rel.as_str())?;
    let (Some(dir), Some(name), true) = (main.parent(), main.file_name(), main.is_file()) else {
        return Err(format!("not a file: {main_rel}"));
    };
    let of_main = RootId::of(&main).to_string();
    Ok(MainOutputs {
        dir: dir.to_owned(),
        main_file: name.to_string_lossy().into_owned(),
        folder: p.dirs.cache().join("maleficium-out").join(of_main),
    })
}

impl MainOutputs {
    /// The main file's canonical path.
    pub fn main(&self) -> PathBuf {
        self.dir.join(&self.main_file)
    }

    fn record(&self) -> PathBuf {
        self.folder.join("last.json")
    }

    fn run(&self, name: String) -> Run {
        let stem = self.main_file.strip_suffix(".tex");
        Run {
            folder: self.folder.join(&name),
            name,
            stem: stem.unwrap_or(&self.main_file).to_owned(),
        }
    }

    /// How the last run ended. Empty before one, and for the record of another
    /// version of the app.
    pub fn last(&self) -> Result<Last, String> {
        match std::fs::read(self.record()) {
            Ok(text) => Ok(serde_json::from_slice(&text).unwrap_or_default()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Last::default()),
            Err(e) => Err(format!("cannot read {}: {e}", self.record().display())),
        }
    }

    /// The last run that succeeded.
    pub fn good(&self) -> Result<Run, String> {
        let good = self.last()?.good.map(|name| self.run(name));
        good.filter(|run| run.pdf().is_file())
            .ok_or_else(|| format!("{} has no compiled pdf: compile it first", self.main_file))
    }

    /// The path of the PDF of the last run that succeeded.
    pub fn pdf_path(&self) -> Option<String> {
        let run = self.good().ok()?;
        Some(run.pdf().to_string_lossy().into_owned())
    }

    /// Whether the last run did not succeed, or is another one than `run`.
    pub fn outdated(&self, run: &Run) -> Result<bool, String> {
        let last = self.last()?;
        let failed = last.outcome.is_some_and(|o| o.status != JobStatus::Success);
        Ok(failed || last.good.as_ref() != Some(&run.name))
    }

    /// A run that begins now. Its folder is not made yet.
    pub fn next(&self) -> Run {
        self.run(now_ms().to_string())
    }

    /// Makes the folder of `run`, and removes what was left by a run or a
    /// conversion that ended with the app, or while a program had a file open.
    pub fn begin(&self, run: &Run) -> Result<(), String> {
        let (now, good) = (now_ms(), self.last()?.good);
        for entry in std::fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            let began = name.split('.').next().and_then(|n| n.parse::<u64>().ok());
            if good.as_ref() != Some(&name) && began.is_some_and(|b| b + OVER_AFTER_MS < now) {
                remove(&entry.path());
            }
        }
        make(&run.folder)
    }

    /// An empty folder for a conversion of the outputs, for the caller to remove.
    pub fn scratch(&self) -> Result<PathBuf, String> {
        let folder = self.folder.join(format!("{}.page", now_ms()));
        make(&folder).map(|()| folder)
    }

    /// Records how `run` ended. The folder that this leaves without use goes:
    /// that of a run that did not succeed, or of the one that `run` replaces.
    pub fn keep(
        &self,
        run: &Run,
        outcome: &CompileOutcome,
        lines: Vec<String>,
    ) -> Result<(), String> {
        let succeeded = outcome.status == JobStatus::Success;
        if !succeeded {
            // Before the record is written: the disk may be full.
            remove(&run.folder);
        }
        let recorded = self.last().and_then(|last| {
            let good = if succeeded {
                Some(run.name.clone())
            } else {
                last.good.clone()
            };
            let outcome = Some(outcome.clone());
            let now = Last {
                good,
                outcome,
                lines,
            };
            let text = serde_json::to_vec(&now).map_err(|e| e.to_string())?;
            make(&self.folder)?;
            let tmp = self.folder.join(format!("{}.json", run.name));
            dirs::write_by(&tmp, &self.record(), &text)
                .map_err(|e| format!("cannot write {}: {e}", self.record().display()))?;
            Ok(last.good)
        });
        match recorded {
            Ok(replaced) => {
                if let Some(replaced) = replaced.filter(|_| succeeded) {
                    remove(&self.folder.join(replaced));
                }
                Ok(())
            }
            Err(why) => {
                remove(&run.folder);
                Err(why)
            }
        }
    }

    /// Removes what the runs left. A file that another program holds may stay,
    /// for a later run to remove.
    pub fn clean(&self) -> Result<(), String> {
        match std::fs::remove_file(self.record()) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(format!("cannot remove {}: {e}", self.record().display()));
            }
            _ => {}
        }
        remove(&self.folder);
        Ok(())
    }
}

fn make(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("cannot make {}: {e}", folder.display()))
}

/// Removes the folder or the file at `path`, as far as that goes.
fn remove(path: &Path) {
    let removed = if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    // necro-allow rust/swallowed-error: a later run removes what stays
    let _ = removed;
}

/// The PDF of the last compile of `main_rel` that succeeded.
pub fn output_pdf_bytes(p: &Project, main_rel: &Utf8UnixPath) -> Result<Vec<u8>, String> {
    let pdf = outputs_of(p, main_rel)?.good()?.pdf();
    std::fs::read(&pdf).map_err(|e| format!("cannot read {}: {e}", pdf.display()))
}
