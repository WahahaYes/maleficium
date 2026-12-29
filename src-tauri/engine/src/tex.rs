//! `tex --url U --sha256 S --dir D`: installs the TeX files, one zip of plain
//! files, as the folder `D`. A folder that is there is complete, so the command
//! ends at once.
//!
//! Beside `D` it keeps `D.lock`, held through an install; `D.zip.part`, the
//! download, which the next run continues; and `D.tmp`, the files being
//! unpacked, renamed to `D` when all are there. A run may be killed at any point.
//!
//! stdout: `progress <step> <done> <total>` in bytes, step `waiting` (another
//! process installs; `0 0`), `download`, `check` or `unpack`. A failure is one
//! `error:` line on stderr and exit 1.

use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::{CONTENT_RANGE, RANGE};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

/// How many tries in a row may bring nothing before the download gives up.
const TRIES: u32 = 3;
/// The wait before another try.
const PAUSE: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 2 });
/// The least time between two progress lines.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
const BUFFER: usize = 256 * 1024;

pub fn run(args: Vec<OsString>) -> i32 {
    match parse(args).and_then(|i| i.run()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn parse(args: Vec<OsString>) -> Result<Install, String> {
    let (mut url, mut sha256, mut dir) = (None, None, None);
    let mut it = args.into_iter();
    while let Some(flag) = it.next() {
        let slot = match flag.to_str() {
            Some("--url") => &mut url,
            Some("--sha256") => &mut sha256,
            Some("--dir") => &mut dir,
            _ => return Err(format!("unknown argument {}", flag.to_string_lossy())),
        };
        let value = it.next();
        *slot = Some(value.ok_or_else(|| format!("{} needs a value", flag.to_string_lossy()))?);
    }
    let text = |v: Option<OsString>, flag: &str| {
        v.and_then(|v| v.into_string().ok())
            .ok_or_else(|| format!("no {flag}"))
    };
    let dir = std::path::absolute(dir.ok_or("no --dir")?).map_err(|e| format!("bad --dir: {e}"))?;
    Ok(Install {
        url: text(url, "--url")?,
        sha256: text(sha256, "--sha256")?.to_ascii_lowercase(),
        // Without a trailing separator, so the names beside it can be made.
        dir: dir.components().collect(),
    })
}

struct Install {
    url: String,
    sha256: String,
    dir: PathBuf,
}

/// Why one try of the download ended early.
enum Stopped {
    /// Another try may bring the rest.
    Connection(String),
    Disk(String),
}

impl Install {
    fn beside(&self, suffix: &str) -> PathBuf {
        let mut name = self.dir.clone().into_os_string();
        name.push(suffix);
        name.into()
    }

    fn part(&self) -> PathBuf {
        self.beside(".zip.part")
    }

    fn lock_file(&self) -> io::Result<File> {
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.beside(".lock"))
    }

    fn run(&self) -> Result<(), String> {
        if self.dir.is_dir() {
            self.sweep();
            return Ok(());
        }
        let parent = self.dir.parent().ok_or("--dir names no folder")?;
        fs::create_dir_all(parent).map_err(|e| cannot("create", parent, &e))?;
        let lock = self
            .lock_file()
            .map_err(|e| cannot("open", &self.beside(".lock"), &e))?;
        let locked = match lock.try_lock() {
            Err(TryLockError::WouldBlock) => {
                Progress::new("waiting").at(0, 0);
                lock.lock()
            }
            Err(TryLockError::Error(e)) => Err(e),
            Ok(()) => Ok(()),
        };
        locked.map_err(|e| cannot("lock", &self.beside(".lock"), &e))?;
        if self.dir.is_dir() {
            return Ok(());
        }

        let part = self.part();
        let downloaded = self.download(&part);
        // Checked after a failure too: a zip that came whole in an earlier run
        // needs no server.
        if hash(&part)? != self.sha256 {
            downloaded?;
            fs::remove_file(&part).map_err(|e| cannot("delete", &part, &e))?;
            return Err(String::from(
                "the downloaded TeX files do not match their checksum",
            ));
        }
        let tmp = self.beside(".tmp");
        remove_dir(&tmp)?;
        if let Err(e) = unpack(&part, &tmp).and_then(|()| put_in_place(&tmp, &self.dir)) {
            // necro-allow rust/swallowed-error: the caller gets the first error; the next run deletes a folder that stays
            let _ = remove_dir(&tmp);
            return Err(e);
        }
        delete_zip(&part);
        Ok(())
    }

    /// Deletes the zip of a run killed after its last rename, unless that run
    /// is about to do it.
    fn sweep(&self) {
        let part = self.part();
        if part.exists()
            && let Ok(lock) = self.lock_file()
            && lock.try_lock().is_ok()
        {
            delete_zip(&part);
        }
    }

    /// Fills `part` from where it ends.
    fn download(&self, part: &Path) -> Result<(), String> {
        let mut file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(part)
            .map_err(|e| cannot("open", part, &e))?;
        let client = Client::builder().build().map_err(|e| causes(&e))?;
        let mut progress = Progress::new("download");
        let mut idle = 0;
        loop {
            let before = size(&file, part)?;
            let why = match self.fetch(&client, &mut file, part, &mut progress) {
                Ok(()) => return Ok(()),
                Err(Stopped::Disk(e)) => return Err(e),
                Err(Stopped::Connection(e)) => e,
            };
            idle = if size(&file, part)? > before {
                0
            } else {
                idle + 1
            };
            if idle == TRIES {
                return Err(format!("cannot download the TeX files: {why}"));
            }
            thread::sleep(PAUSE);
        }
    }

    /// One request for the rest of the zip. It starts one byte early, so a
    /// `part` that is whole still asks for a range the server has.
    fn fetch(
        &self,
        client: &Client,
        file: &mut File,
        part: &Path,
        progress: &mut Progress,
    ) -> Result<(), Stopped> {
        let from = size(file, part).map_err(Stopped::Disk)?.saturating_sub(1);
        let mut answer = client
            .get(&self.url)
            .header(RANGE, format!("bytes={from}-"))
            .send()
            .map_err(|e| Stopped::Connection(causes(&e.without_url())))?;
        let status = answer.status();
        if status == StatusCode::RANGE_NOT_SATISFIABLE {
            // `part` is longer than the zip, so it is another file's.
            file.set_len(0)
                .map_err(|e| Stopped::Disk(cannot("write", part, &e)))?;
        }
        if status != StatusCode::PARTIAL_CONTENT {
            return Err(Stopped::Connection(format!("the server says {status}")));
        }
        let total = total_after(&answer, from)
            .ok_or_else(|| Stopped::Connection(String::from("the server sent another range")))?;

        let failed = |e: io::Error| {
            Stopped::Disk(if is_full(&e) {
                format!(
                    "the disk is full: the download needs {} and the unpacked files about twice \
                     as much again, in {}",
                    gigabytes(total),
                    folder_of(part).display()
                )
            } else {
                cannot("write", part, &e)
            })
        };
        file.seek(SeekFrom::Start(from)).map_err(failed)?;
        let mut have = from;
        let mut buffer = vec![0; BUFFER];
        while have < total {
            let n = answer
                .read(&mut buffer)
                .map_err(|e| Stopped::Connection(causes(&e)))?;
            if n == 0 {
                return Err(Stopped::Connection(String::from("the connection closed")));
            }
            file.write_all(&buffer[..n]).map_err(failed)?;
            have += n as u64;
            progress.at(have, total);
        }
        Ok(())
    }
}

/// The whole length in `Content-Range: bytes <from>-<to>/<total>`, when the
/// answer starts at `from`.
fn total_after(answer: &Response, from: u64) -> Option<u64> {
    let range = answer.headers().get(CONTENT_RANGE)?.to_str().ok()?;
    let (span, total) = range.strip_prefix("bytes ")?.split_once('/')?;
    let start: u64 = span.split_once('-')?.0.parse().ok()?;
    if start == from {
        total.parse().ok()
    } else {
        None
    }
}

/// The SHA-256 of `part`, in lower-case hex.
fn hash(part: &Path) -> Result<String, String> {
    let failed = |e: io::Error| cannot("read", part, &e);
    let mut file = File::open(part).map_err(failed)?;
    let total = size(&file, part)?;
    let mut progress = Progress::new("check");
    let mut sha = Sha256::new();
    let mut buffer = vec![0; BUFFER];
    let mut done = 0;
    loop {
        let n = file.read(&mut buffer).map_err(failed)?;
        if n == 0 {
            break;
        }
        sha.update(&buffer[..n]);
        done += n as u64;
        progress.at(done, total);
    }
    Ok(hex(&sha.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Unpacks the zip into the new folder `tmp`. On unix, flushes the files to the
/// disk.
fn unpack(part: &Path, tmp: &Path) -> Result<(), String> {
    let bad = |e: zip::result::ZipError| format!("cannot unpack {}: {e}", part.display());
    let file = File::open(part).map_err(|e| cannot("read", part, &e))?;
    let mut zip = ZipArchive::new(BufReader::new(file)).map_err(bad)?;
    let total = zip
        .decompressed_size()
        .and_then(|n| u64::try_from(n).ok())
        .ok_or("the zip does not say how large its files are")?;
    let failed = |path: &Path, e: io::Error| {
        if is_full(&e) {
            format!(
                "the disk is full: the unpacked TeX files need about {} in {}",
                gigabytes(total),
                folder_of(tmp).display()
            )
        } else {
            cannot("unpack", path, &e)
        }
    };
    fs::create_dir(tmp).map_err(|e| failed(tmp, e))?;
    let mut progress = Progress::new("unpack");
    let mut done = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(bad)?;
        let name = entry.name().map_err(bad)?.into_owned();
        if !is_plain(&name) {
            return Err(format!("the zip holds a bad file name: {name:?}"));
        }
        let path = tmp.join(name);
        done += File::create(&path)
            .and_then(|mut out| io::copy(&mut entry, &mut out))
            .map_err(|e| failed(&path, e))?;
        progress.at(done, total);
    }
    // SAFETY: a plain syscall without arguments.
    #[cfg(unix)]
    unsafe {
        libc::sync();
    }
    Ok(())
}

/// Whether a name is one file name, with no path, on every system.
pub fn is_plain(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', ':', '\0'])
}

/// Renames `tmp` to `dir`. Tried for ten seconds: Windows refuses while a virus
/// scanner has one of the new files open.
fn put_in_place(tmp: &Path, dir: &Path) -> Result<(), String> {
    let mut tries = 0;
    while let Err(e) = fs::rename(tmp, dir) {
        tries += 1;
        if tries == 20 {
            return Err(cannot("make", dir, &e));
        }
        thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

fn remove_dir(dir: &Path) -> Result<(), String> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(cannot("delete", dir, &e)),
        _ => Ok(()),
    }
}

fn delete_zip(part: &Path) {
    // necro-allow rust/swallowed-error: the folder is in place; the next run deletes a zip that stays
    let _ = fs::remove_file(part);
}

fn size(file: &File, path: &Path) -> Result<u64, String> {
    file.metadata()
        .map(|m| m.len())
        .map_err(|e| cannot("read", path, &e))
}

fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

fn cannot(what: &str, path: &Path, e: &io::Error) -> String {
    format!("cannot {what} {}: {e}", path.display())
}

fn is_full(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// An error with its causes: the HTTP client's own text names only the outermost.
fn causes(e: &dyn std::error::Error) -> String {
    let mut text = e.to_string();
    let mut source = e.source();
    while let Some(e) = source {
        text = format!("{text}: {e}");
        source = e.source();
    }
    text
}

/// One step's `progress` lines.
struct Progress {
    step: &'static str,
    last: Option<(Instant, u64)>,
}

impl Progress {
    fn new(step: &'static str) -> Progress {
        Progress { step, last: None }
    }

    /// Prints the first line, the last, and a few a second between them.
    fn at(&mut self, done: u64, total: u64) {
        if let Some((when, shown)) = self.last
            && when.elapsed() < PROGRESS_EVERY
            && (done < total || done == shown)
        {
            return;
        }
        self.last = Some((Instant::now(), done));
        // An install goes on when nobody reads its progress.
        let _ = writeln!(io::stdout(), "progress {} {done} {total}", self.step);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;
    use std::net::TcpListener;
    use zip::write::{SimpleFileOptions, ZipWriter};

    const FILES: [(&str, &str); 2] = [("article.cls", "class"), ("plain.tex", "text")];

    fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = ZipWriter::new(io::Cursor::new(Vec::new()));
        for (name, text) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// Serves `body` by ranges, closing the connection after `most` bytes of
    /// each answer. Returns its address.
    fn serve(body: &[u8], most: usize) -> String {
        let body = body.to_vec();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/tex.zip", listener.local_addr().unwrap());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut from = 0;
                for line in BufReader::new(&stream).lines().map_while(Result::ok) {
                    if let Some(range) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        from = range.trim_end_matches('-').parse().unwrap();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let total = body.len();
                let answer = if from < total {
                    let (last, length) = (total - 1, total - from);
                    format!(
                        "206 Partial Content\r\nContent-Range: bytes {from}-{last}/{total}\r\nContent-Length: {length}"
                    )
                } else {
                    String::from("416 Range Not Satisfiable\r\nContent-Length: 0")
                };
                write!(stream, "HTTP/1.1 {answer}\r\nConnection: close\r\n\r\n").unwrap();
                let end = total.min(from.saturating_add(most));
                stream
                    .write_all(body.get(from..end).unwrap_or_default())
                    .unwrap();
            }
        });
        url
    }

    struct Row<'a> {
        name: &'a str,
        zip: &'a [u8],
        url: String,
        /// What an earlier run left in `.zip.part` and, when set, `.tmp`.
        part: &'a [u8],
        tmp: bool,
        /// What the run's error says and leaves in `.zip.part`; none means it installs.
        error: Option<(&'a str, &'a [u8])>,
    }

    #[test]
    fn a_run_finishes_what_an_earlier_one_left_or_says_why_not() {
        let good = zip_of(&FILES);
        let bad = zip_of(&[("../plain.tex", "text")]);
        let long = vec![b'x'; good.len() + 9];
        let half = &good[..good.len() / 2];
        let closed = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let row = |name, url| Row {
            name,
            zip: &good,
            url,
            part: &[],
            tmp: false,
            error: None,
        };
        let all = usize::MAX;
        let gone = format!("http://{closed}/tex.zip");
        let rows = [
            row("a first run", serve(&good, all)),
            row("dropped connections", serve(&good, 40)),
            Row {
                part: half,
                ..row("killed in the download", serve(&good, all))
            },
            Row {
                part: &good,
                tmp: true,
                ..row("killed in the unpacking, now offline", gone.clone())
            },
            Row {
                part: &long,
                ..row("a longer zip's part", serve(&good, all))
            },
            Row {
                part: half,
                error: Some(("cannot download", half)),
                ..row("no server", gone)
            },
            Row {
                error: Some(("checksum", &[])),
                ..row("another zip on the server", serve(&bad, all))
            },
            Row {
                zip: &bad,
                error: Some(("bad file name", &bad)),
                ..row("a path in the zip", serve(&bad, all))
            },
        ];
        for (i, row) in rows.into_iter().enumerate() {
            let name = row.name;
            let root = std::env::temp_dir().join(format!("tex-install-{}-{i}", std::process::id()));
            fs::create_dir_all(&root).unwrap();
            let install = Install {
                url: row.url,
                sha256: hex(&Sha256::digest(row.zip)),
                dir: root.join("tex"),
            };
            let (part, tmp) = (install.part(), install.beside(".tmp"));
            if !row.part.is_empty() {
                fs::write(&part, row.part).unwrap();
            }
            if row.tmp {
                fs::create_dir(&tmp).unwrap();
                fs::write(tmp.join("stale.tex"), "").unwrap();
            }
            let done = install.run();
            if let Some((says, left)) = row.error {
                assert!(done.unwrap_err().contains(says), "{name}");
                assert!(!install.dir.exists(), "{name}");
                assert_eq!(fs::read(&part).unwrap_or_default(), left, "{name}");
            } else {
                assert_eq!(done, Ok(()), "{name}");
                assert_eq!(fs::read_dir(&install.dir).unwrap().count(), 2, "{name}");
                for (file, text) in FILES {
                    let read = fs::read_to_string(install.dir.join(file)).unwrap();
                    assert_eq!(read, text, "{name}");
                }
                assert!(!part.exists(), "{name}");
            }
            assert!(!tmp.exists(), "{name}");
            fs::remove_dir_all(&root).unwrap();
        }
    }

    #[test]
    fn only_plain_file_names_are_unpacked() {
        for name in ["article.cls", "a b.tex", "..a", "é.sty"] {
            assert!(is_plain(name), "{name}");
        }
        for name in ["", ".", "..", "../a", "a/", "/a", "a\\b", "C:a", "a\0"] {
            assert!(!is_plain(name), "{name:?}");
        }
    }
}
