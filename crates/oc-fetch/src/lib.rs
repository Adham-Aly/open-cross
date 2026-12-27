//! Downloads into an archive in which every file lies under its own SHA-256.
//!
//! An empty `Download::sha256` means that the hash is not known: such a file is fetched anew each time and stored under
//! the hash it turns out to have. A `Download::size` of 0 means that the size is not known.
//!
//! Errors, all with `name` set to the file's name:
//!
//! | Code | Meaning |
//! |---|---|
//! | `download-failed` | No connection, a server's refusal, a bad redirect. What was downloaded is kept and used next time |
//! | `hash-mismatch` | The file is complete but not the expected one, by size or by hash. It was deleted |
//! | `disk-full` | With `free`, and `need` unless the size is not known. What was downloaded is kept |
//! | `cancelled` | What was downloaded is kept |
//! | `not-found` | The file given to `import` does not exist |
//! | `internal` | A file could not be read or written, with `hint`; or the `Download` itself makes no sense |

mod http;
mod partial;
mod space;
#[cfg(test)]
mod tests;

use http::{Event, Head, Response, Timing};
use oc_model::*;
use partial::Partial;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

pub use space::{disk_full, require_space};

/// How often anything that waits looks at the cancel token.
const POLL: Duration = Duration::from_millis(100);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const BUFFER: usize = 1024 * 1024;
/// More than this is not accepted from a download that does not say its size.
const UNKNOWN_SIZE_LIMIT: u64 = 1 << 30;
/// Attempts after the first one, before giving up.
const RETRIES: u32 = 3;
/// A connection that keeps breaking may go on as long as each few attempts bring at least this much.
const STEADY_PROGRESS: u64 = 1024 * 1024;

pub struct Archive {
    layout: Layout,
    timing: Timing,
    https_only: bool,
    /// Nothing is asked of a server, for tests of what happens then.
    offline: bool,
}

impl Archive {
    pub fn new(layout: &Layout) -> Self {
        Self {
            layout: layout.clone(),
            timing: Timing::default(),
            https_only: true,
            offline: offline().is_some(),
        }
    }

    /// The copy in the archive, if its content is right. It is read in full each time: that takes a fraction of a
    /// second, and a damaged file is then replaced instead of used.
    fn verified(&self, want: &Wanted, meter: &mut Meter, cancel: &CancelToken) -> Result<Option<PathBuf>> {
        let Some(sha256) = &want.sha256 else { return Ok(None) };
        let path = self.layout.archive(sha256, want.name);
        let mut file = match File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(want.io_error("open", &path, e)),
        };
        let size = file.metadata().map_err(|e| want.io_error("read", &path, e))?.len();
        if want.size.is_none_or(|expected| expected == size) {
            let mut hasher = Sha256::new();
            let read = hash_file(&mut file, &mut hasher, &mut |done| {
                meter.tick(Step::Checking, done, Some(size));
                cancel.check()
            });
            match read {
                Ok(_) if hex(hasher) == *sha256 => return Ok(Some(path)),
                Ok(_) => {}
                Err(Stop::Code(e)) => return Err(e),
                Err(Stop::Io(e)) => tracing::warn!("cannot read {}: {e}", path.display()),
            }
        }
        tracing::warn!("{} is damaged and will be replaced", path.display());
        Ok(None)
    }

    /// Fills `part` until it holds the whole file. Returns the file's hash.
    fn download(&self, want: &Wanted, part: &mut Partial, meter: &mut Meter, cancel: &CancelToken) -> Result<String> {
        let mut best = part.len();
        let mut failures = 0;
        let mut started_over = false;
        loop {
            cancel.check()?;
            let end = if want.size == Some(part.len()) {
                Attempt::Complete
            } else {
                self.attempt(want, part, meter, cancel)?
            };
            match end {
                Attempt::Complete => {
                    let sha256 = part.sha256();
                    if want.sha256.as_ref().is_none_or(|expected| *expected == sha256) {
                        return Ok(sha256);
                    }
                    // Pieces of two different versions of the file do not fit together. One try from the beginning.
                    if part.resumed() && !started_over {
                        tracing::warn!("{} does not fit together, starting over", want.name);
                        started_over = true;
                        (best, failures) = (0, 0);
                        part.reset().map_err(|e| want.io_error("write", part.path(), e))?;
                        continue;
                    }
                    return Err(want.mismatch(format!("SHA-256 is {sha256}")));
                }
                Attempt::Interrupted(reason) => {
                    if part.len() >= best + STEADY_PROGRESS {
                        best = part.len();
                        failures = 0;
                    }
                    failures += 1;
                    if failures > RETRIES {
                        return Err(want.failed(reason));
                    }
                    tracing::warn!("{} stopped at {} bytes, trying again: {reason}", want.url, part.len());
                    sleep(self.timing.pause * 2u32.pow(failures - 1), cancel)?;
                }
            }
        }
    }

    /// One request. Errors are final; whatever is worth another try is `Interrupted`.
    fn attempt(&self, want: &Wanted, part: &mut Partial, meter: &mut Meter, cancel: &CancelToken) -> Result<Attempt> {
        let write_error = |path: &Path, e| want.io_error("write", path, e);
        if want.sha256.is_none() {
            // Without a hash nothing would show that two pieces do not belong together.
            part.reset().map_err(|e| write_error(part.path(), e))?;
        }
        tracing::info!("downloading {} from byte {}", want.url, part.len());
        let response = Response::start(want.url, part.len(), part.etag(), &self.timing, self.https_only)
            .map_err(|e| want.io_error("start a thread for", part.path(), e))?;
        let head = match response.next(cancel)? {
            Ok(Event::Head(head)) => head,
            Ok(_) => return Err(want.failed("no response".into())),
            Err(e) if http::is_transient(&e) => return Ok(Attempt::Interrupted(e.to_string())),
            Err(e) => return Err(want.failed(e.to_string())),
        };
        let total = match self.accept(want, part, &head)? {
            Ok(total) => total,
            Err(attempt) => return Ok(attempt),
        };
        if let Some(total) = total {
            require_space(part.path(), total.saturating_sub(part.len())).map_err(|e| e.with("name", want.name))?;
        }
        meter.report(Step::Downloading, part.len(), total);
        loop {
            match response.next(cancel)? {
                Ok(Event::Data(data)) => {
                    let limit = total.unwrap_or(UNKNOWN_SIZE_LIMIT);
                    if part.len() + data.len() as u64 > limit {
                        return Err(match want.size {
                            Some(_) => want.mismatch(format!("longer than {limit} bytes")),
                            None => want.failed(format!("longer than {limit} bytes")),
                        });
                    }
                    part.write(&data).map_err(|e| match e.kind() {
                        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                            disk_full(part.path(), total.map(|total| total - part.len()))
                                .with("name", want.name)
                                .caused_by(e)
                        }
                        _ => write_error(part.path(), e),
                    })?;
                    meter.tick(Step::Downloading, part.len(), total);
                }
                Ok(Event::End) => {
                    meter.report(Step::Downloading, part.len(), total);
                    return Ok(match total {
                        Some(total) if part.len() < total => Attempt::Interrupted("the response was cut short".into()),
                        _ if part.len() == 0 => Attempt::Interrupted("the response was empty".into()),
                        _ => Attempt::Complete,
                    });
                }
                Ok(Event::Head(_)) => return Err(want.failed("two responses".into())),
                Err(e) => return Ok(Attempt::Interrupted(e.to_string())),
            }
        }
    }

    /// Decides what a response is good for and prepares `part` for its body. Returns the whole file's size if known.
    fn accept(&self, want: &Wanted, part: &mut Partial, head: &Head) -> Result<Result<Option<u64>, Attempt>> {
        let total = match head.status {
            200 => head.length,
            206 => match head.range {
                Some((start, total)) if start == part.len() => total.or(head.length.map(|rest| start + rest)),
                _ => {
                    part.reset().map_err(|e| want.io_error("write", part.path(), e))?;
                    return Ok(Err(Attempt::Interrupted(
                        "the server sent another part than the one asked for".into(),
                    )));
                }
            },
            // Nothing follows what we have: either it is the whole file, or it is something else.
            416 if part.len() > 0 => return Ok(Err(Attempt::Complete)),
            408 | 429 | 500 | 502 | 503 | 504 => {
                return Ok(Err(Attempt::Interrupted(format!(
                    "the server answered {}",
                    head.status
                ))));
            }
            status => return Err(want.failed(format!("the server answered {status}"))),
        };
        if let (Some(expected), Some(total)) = (want.size, total)
            && expected != total
        {
            return Err(want.mismatch(format!("{total} bytes long instead of {expected}")));
        }
        if want.size.or(total).is_none() && !head.chunked {
            return Err(want.failed("the server does not say where the file ends".into()));
        }
        if head.status == 200 {
            // The server knows no ranges, or its file is not the one we have a part of.
            part.start(head.etag.as_deref())
                .map_err(|e| want.io_error("write", part.path(), e))?;
        } else {
            part.resume();
        }
        Ok(Ok(want.size.or(total)))
    }
}

impl Fetcher for Archive {
    fn fetch(&self, d: &Download, progress: &dyn Progress, cancel: &CancelToken) -> Result<PathBuf> {
        let want = Wanted::new(d)?;
        let mut meter = Meter {
            progress,
            last: Instant::now(),
        };
        cancel.check()?;
        if let Some(path) = self.verified(&want, &mut meter, cancel)? {
            return Ok(path);
        }
        if self.offline {
            return Err(want.failed(format!("{OFFLINE} is set")));
        }
        let folder = want.sha256.as_deref().unwrap_or("incoming");
        let path = self.layout.archive(folder, &format!("{}.part", want.name));
        // Whoever else fetches the same file writes the same partial file: wait for them and show how far they are.
        let mut part = Partial::open(&path, &mut |done| {
            meter.tick(Step::Downloading, done, want.size);
            cancel.check()
        })
        .map_err(|stop| stop.or("write", &want, &path))?;
        if let Some(finished) = self.verified(&want, &mut meter, cancel)? {
            part.discard();
            return Ok(finished);
        }
        // Without a hash every attempt starts from nothing.
        if want.sha256.is_some() {
            part.load(want.size, &mut |done| {
                meter.tick(Step::Checking, done, want.size);
                cancel.check()
            })
            .map_err(|stop| stop.or("read", &want, &path))?;
        }
        let sha256 = match self.download(&want, &mut part, &mut meter, cancel) {
            Ok(sha256) => sha256,
            Err(e) => {
                if e.code == Code::HashMismatch || part.len() == 0 {
                    part.discard();
                }
                return Err(e);
            }
        };
        let dest = self.layout.archive(&sha256, want.name);
        part.finish(&dest).map_err(|e| want.io_error("write", &dest, e))?;
        tracing::info!("downloaded {}", dest.display());
        Ok(dest)
    }

    fn import(&self, d: &Download, file: &Path) -> Result<PathBuf> {
        let mut want = Wanted::new(d)?;
        let archived_name = want.name;
        // Messages are about the file the user picked.
        let picked = file.file_name().map(|name| name.to_string_lossy());
        want.name = picked.as_deref().unwrap_or(archived_name);

        let about = fs::metadata(file).map_err(|e| want.cannot_import(file, e))?;
        if !about.is_file() {
            return Err(want.mismatch("not a file".into()));
        }
        let size = about.len();
        if size == 0 || want.size.is_some_and(|expected| expected != size) {
            return Err(want.mismatch(format!("{size} bytes long")));
        }
        want.size = Some(size);
        let mut source = File::open(file).map_err(|e| want.cannot_import(file, e))?;

        let folder = want.sha256.as_deref().unwrap_or("incoming");
        let path = self.layout.archive(folder, &format!("{archived_name}.import"));
        require_space(&path, size).map_err(|e| e.with("name", want.name))?;
        let mut part = Partial::open(&path, &mut |_| Ok(())).map_err(|stop| stop.or("write", &want, &path))?;
        let sha256 = match copy(&want, file, &mut source, size, &mut part) {
            Ok(sha256) => sha256,
            Err(e) => {
                part.discard();
                return Err(e);
            }
        };
        let dest = self.layout.archive(&sha256, archived_name);
        part.finish(&dest).map_err(|e| want.io_error("write", &dest, e))?;
        partial::remove_abandoned(&self.layout.archive(folder, &format!("{archived_name}.part")));
        tracing::info!("imported {}", dest.display());
        Ok(dest)
    }
}

/// Fills `part` with the file a user picked and returns its hash, taken from the bytes that are written, so a file that
/// changes meanwhile cannot slip through.
fn copy(want: &Wanted, from: &Path, source: &mut File, size: u64, part: &mut Partial) -> Result<String> {
    part.start(None).map_err(|e| want.io_error("write", part.path(), e))?;
    let mut buffer = vec![0; BUFFER];
    loop {
        let n = match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(want.cannot_import(from, e)),
        };
        if part.len() + n as u64 > size {
            return Err(want.mismatch("it grew while it was read".into()));
        }
        part.write(&buffer[..n])
            .map_err(|e| want.io_error("write", part.path(), e))?;
    }
    let sha256 = part.sha256();
    match &want.sha256 {
        Some(expected) if *expected != sha256 => Err(want.mismatch(format!("SHA-256 is {sha256}"))),
        _ => Ok(sha256),
    }
}

/// How one request ended.
enum Attempt {
    /// The server has nothing more to send.
    Complete,
    Interrupted(String),
}

/// Why a loop over a file ended early: the file, or the caller.
enum Stop {
    Io(io::Error),
    Code(OcError),
}

impl From<io::Error> for Stop {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<OcError> for Stop {
    fn from(e: OcError) -> Self {
        Self::Code(e)
    }
}

impl Stop {
    fn or(self, action: &str, want: &Wanted, path: &Path) -> OcError {
        match self {
            Self::Io(e) => want.io_error(action, path, e),
            Self::Code(e) => e,
        }
    }
}

/// A `Download` that was checked, with its unknown values as `None`.
struct Wanted<'a> {
    url: &'a str,
    name: &'a str,
    sha256: Option<String>,
    size: Option<u64>,
}

impl<'a> Wanted<'a> {
    fn new(d: &'a Download) -> Result<Self> {
        let mut parts = Path::new(&d.file_name).components();
        let plain = matches!((parts.next(), parts.next()), (Some(Component::Normal(name)), None) if name == d.file_name.as_str());
        if !plain || d.file_name.contains('\0') {
            return Err(OcError::new(
                Code::Internal,
                format!("{:?} is not a file name", d.file_name),
            ));
        }
        let sha256 = d.sha256.to_ascii_lowercase();
        if !sha256.is_empty() && (sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err(OcError::new(Code::Internal, format!("{:?} is not a SHA-256", d.sha256)));
        }
        Ok(Self {
            url: &d.url,
            name: &d.file_name,
            sha256: (!sha256.is_empty()).then_some(sha256),
            size: (d.size != 0).then_some(d.size),
        })
    }

    fn failed(&self, reason: String) -> OcError {
        OcError::new(Code::DownloadFailed, format!("{}: {reason}", self.url)).with("name", self.name)
    }

    fn mismatch(&self, reason: String) -> OcError {
        OcError::new(
            Code::HashMismatch,
            format!("{} is not the expected file: {reason}", self.name),
        )
        .with("name", self.name)
    }

    fn cannot_import(&self, file: &Path, e: io::Error) -> OcError {
        if e.kind() == io::ErrorKind::NotFound {
            OcError::new(Code::NotFound, format!("{} does not exist", file.display()))
                .with("name", self.name)
                .caused_by(e)
        } else {
            self.io_error("read", file, e)
        }
    }

    fn io_error(&self, action: &str, path: &Path, e: io::Error) -> OcError {
        let error = match e.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => disk_full(path, self.size),
            _ => OcError::new(Code::Internal, format!("cannot {action} {}: {e}", path.display()))
                .with("hint", format!("“{}” could not be read or written.", self.name)),
        };
        error.with("name", self.name).caused_by(e)
    }
}

/// Passes progress on, but not for every few kilobytes.
struct Meter<'a> {
    progress: &'a dyn Progress,
    last: Instant,
}

impl Meter<'_> {
    fn report(&mut self, step: Step, done: u64, total: Option<u64>) {
        self.last = Instant::now();
        self.progress.report(step, done, total);
    }

    fn tick(&mut self, step: Step, done: u64, total: Option<u64>) {
        if self.last.elapsed() >= PROGRESS_INTERVAL {
            self.report(step, done, total);
        }
    }
}

/// Reads to the end. `each` hears how much was read so far and may stop it.
fn hash_file(file: &mut File, hasher: &mut Sha256, each: &mut dyn FnMut(u64) -> Result<()>) -> Result<u64, Stop> {
    let mut buffer = vec![0; BUFFER];
    let mut done = 0;
    loop {
        each(done)?;
        match file.read(&mut buffer) {
            Ok(0) => return Ok(done),
            Ok(n) => {
                hasher.update(&buffer[..n]);
                done += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
}

fn hex(hasher: Sha256) -> String {
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sleep(time: Duration, cancel: &CancelToken) -> Result<()> {
    let end = Instant::now() + time;
    loop {
        cancel.check()?;
        let rest = end.saturating_duration_since(Instant::now());
        if rest.is_zero() {
            return Ok(());
        }
        std::thread::sleep(rest.min(POLL));
    }
}
