//! What the engine and the programs print. They write to the log themselves; here it is searched for the few lines that
//! matter, and kept from growing without end.
//!
//! A pipe would do both more simply, but Wine shows it to programs as a named pipe, and then nothing built on Node.js or
//! Electron starts. A terminal would give every program a console.

use rustix::{
    event::kqueue::{Event, EventFilter, EventFlags, kevent, kqueue},
    fs::{FlockOperation, flock},
};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    os::{fd::AsRawFd, unix::fs::FileExt},
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

const LOG_LIMIT: u64 = 20 << 20;
/// The log is cut only when it is so much larger, so that the last words of a program that prints a lot are still there.
const SLACK: u64 = 1 << 20;
const FULL: &[u8] = b"\n[The log was full here. Something was left out.]\n";
/// Longer lines are searched only this far.
const LINE_LIMIT: usize = 4096;
/// Of more than this at once only the end is searched. Nobody prints that much between two looks, but a program can make
/// its log as large as it likes.
const BACKLOG: u64 = 64 << 20;
/// The end of a crash report may never come. Lines after this time do not belong to it.
const REPORT_LIMIT: Duration = Duration::from_secs(60);

/// The log as a program gets it. Readable as well: Wine loses what Windows programs write to a file that is only open for
/// writing. The lock goes with the file from program to program, so it is held until the last one has closed it.
pub fn open_for_program(log: &Path) -> io::Result<File> {
    let file = File::options().read(true).append(true).open(log)?;
    flock(&file, FlockOperation::NonBlockingLockShared)?;
    Ok(file)
}

pub struct Output {
    state: Mutex<State>,
}

struct State {
    /// Its position is where the search goes on.
    log: File,
    limit: u64,
    full: bool,
    line: Vec<u8>,
    first_line: Option<String>,
    not_begun: Option<String>,
    crash: Option<Crash>,
    lost_thread: bool,
}

/// The last report of a program that ended by a fault.
#[derive(Clone, Copy, Debug)]
pub struct Crash {
    pub began: Instant,
    /// When its last line came: the program is held until the report is complete, which can take a while.
    pub until: Instant,
    complete: bool,
}

impl Output {
    /// `log` is open for reading and writing. What it holds already is ours.
    pub fn new(log: File) -> io::Result<Self> {
        Self::with_limit(log, LOG_LIMIT)
    }

    fn with_limit(mut log: File, limit: u64) -> io::Result<Self> {
        log.seek(SeekFrom::End(0))?;
        Ok(Self {
            state: Mutex::new(State {
                log,
                limit,
                full: false,
                line: Vec::new(),
                first_line: None,
                not_begun: None,
                crash: None,
                lost_thread: false,
            }),
        })
    }

    /// Searches everything that is printed, as soon as it is there. Returns only when that is not possible.
    pub fn follow(&self) -> io::Error {
        let log = self.state().log.as_raw_fd();
        let queue = match kqueue() {
            Ok(queue) => queue,
            Err(e) => return e.into(),
        };
        let more = [Event::new(
            EventFilter::Read(log),
            EventFlags::ADD,
            std::ptr::null_mut(),
        )];
        let mut events = Vec::with_capacity(1);
        loop {
            // SAFETY: the log stays open for as long as `self` lives.
            match unsafe { kevent(&queue, &more, rustix::buffer::spare_capacity(&mut events), None) } {
                Ok(_) | Err(rustix::io::Errno::INTR) => events.clear(),
                Err(e) => return e.into(),
            }
            if let Err(e) = self.state().search() {
                return e;
            }
        }
    }

    /// Searches everything that has been printed until now, the last line even without its end.
    pub fn catch_up(&self) {
        let mut state = self.state();
        if let Err(e) = state.search() {
            tracing::warn!("cannot read the program's log: {e}");
        }
        state.end_line();
    }

    /// Can any program still print into the log?
    pub fn is_in_use(&self) -> bool {
        flock(&self.state().log, FlockOperation::NonBlockingLockExclusive).is_err()
    }

    pub fn first_line(&self) -> Option<String> {
        self.state().first_line.clone()
    }

    /// What the engine printed about the first program it could not begin.
    pub fn not_begun(&self) -> Option<String> {
        self.state().not_begun.clone()
    }

    pub fn last_crash(&self) -> Option<Crash> {
        self.state().crash
    }

    /// Has the engine ended a thread of a program because of a fault of its own?
    pub fn has_lost_thread(&self) -> bool {
        self.state().lost_thread
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn search(&mut self) -> io::Result<()> {
        let size = self.log.metadata()?.len();
        let at = self.log.stream_position()?;
        // The programs may do anything to this file, also make it shorter.
        let from = if size < at || size - at > BACKLOG {
            self.line.clear();
            self.log
                .seek(SeekFrom::Start(size.saturating_sub(SLACK).max(at.min(size))))?
        } else {
            at
        };
        let mut left = size - from;
        let mut buffer = vec![0; 1 << 16];
        while left > 0 {
            let part = buffer.len().min(usize::try_from(left).unwrap_or(usize::MAX));
            match self.log.read(&mut buffer[..part]) {
                Ok(0) => break,
                Ok(n) => {
                    self.accept(&buffer[..n]);
                    left -= n as u64;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        if size > self.limit + SLACK {
            self.cut()?;
        }
        Ok(())
    }

    /// The programs append, so they go on after the cut.
    fn cut(&mut self) -> io::Result<()> {
        self.log.set_len(self.limit)?;
        if !self.full {
            self.full = true;
            self.log.write_all_at(FULL, self.limit)?;
            self.limit += FULL.len() as u64;
        }
        self.log.seek(SeekFrom::Start(self.limit)).map(drop)
    }

    /// The bytes may be anything: the encoding is the program's own affair.
    fn accept(&mut self, bytes: &[u8]) {
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            let space = LINE_LIMIT.saturating_sub(self.line.len());
            self.line.extend_from_slice(&part[..part.len().min(space)]);
            if part.ends_with(b"\n") {
                self.end_line();
            }
        }
    }

    fn end_line(&mut self) {
        if self.line.is_empty() {
            return;
        }
        let line = String::from_utf8_lossy(&self.line);
        let line = line.trim_end_matches(['\n', '\r']);
        let now = Instant::now();
        if oc_engine::output::is_crash(line) {
            self.crash = Some(Crash {
                began: now,
                until: now,
                complete: false,
            });
        } else if let Some(crash) = &mut self.crash
            && !crash.complete
            && now - crash.began < REPORT_LIMIT
        {
            crash.until = now;
            crash.complete = oc_engine::output::ends_crash_report(line);
        }
        self.lost_thread |= oc_engine::output::is_lost_thread(line);
        if self.not_begun.is_none() && oc_engine::output::is_no_beginning(line) {
            self.not_begun = Some(line.to_owned());
        }
        if self.first_line.is_none() {
            self.first_line = Some(line.to_owned());
        }
        self.line.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write, path::PathBuf, sync::Arc};

    const CRASH: &str = "wine: Unhandled page fault (thread 0024), starting debugger...\n";

    struct Case {
        _dir: tempfile::TempDir,
        path: PathBuf,
        output: Arc<Output>,
        program: File,
    }

    /// A log with our own first line.
    fn case(limit: u64) -> Case {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        fs::write(&path, "# ours\n").unwrap();
        let log = File::options().read(true).write(true).open(&path).unwrap();
        let output = Arc::new(Output::with_limit(log, limit).unwrap());
        let program = File::options().append(true).open(&path).unwrap();
        Case {
            _dir: dir,
            path,
            output,
            program,
        }
    }

    #[test]
    fn finds_what_is_printed_while_it_follows() {
        let mut case = case(1 << 20);
        let output = case.output.clone();
        std::thread::spawn(move || output.follow());
        std::thread::sleep(Duration::from_millis(50));
        for text in ["fir", "st\n", "second\n", CRASH] {
            case.program.write_all(text.as_bytes()).unwrap();
        }
        oc_testkit::wait_until("the crash", Duration::from_secs(10), || {
            case.output.last_crash().is_some()
        });
        assert_eq!(case.output.first_line().as_deref(), Some("first"));
    }

    #[test]
    fn a_log_does_not_grow_without_end_and_the_end_is_still_seen() {
        let mut case = case(1000);
        for _ in 0..40 {
            case.program.write_all(&vec![b'x'; 100_000]).unwrap();
            case.output.catch_up();
        }
        case.program.write_all(format!("\n{CRASH}").as_bytes()).unwrap();
        case.output.catch_up();
        assert!(case.output.last_crash().is_some());
        let log = fs::read(&case.path).unwrap();
        assert!(log.starts_with(b"# ours\nxxx") && log.ends_with(CRASH.as_bytes()));
        assert_eq!(&log[1000..1000 + FULL.len()], FULL);
        assert!(log.len() < 1000 + 2 * SLACK as usize, "{}", log.len());
    }

    #[test]
    fn a_program_may_do_anything_to_its_log() {
        let mut case = case(1000);
        case.program.write_all(b"one\n").unwrap();
        case.output.catch_up();
        case.program.set_len(0).unwrap();
        case.output.catch_up();
        case.program.set_len(1 << 40).unwrap();
        case.output.catch_up();
        assert!(fs::metadata(&case.path).unwrap().len() < 2000);
        case.program.write_all(CRASH.as_bytes()).unwrap();
        case.output.catch_up();
        assert!(case.output.last_crash().is_some());
    }

    #[test]
    fn a_crash_lasts_until_its_report_is_complete() {
        let mut case = case(1 << 20);
        let mut until = |text: &str| {
            std::thread::sleep(Duration::from_millis(20));
            case.program.write_all(text.as_bytes()).unwrap();
            case.output.catch_up();
            case.output.last_crash().map(|c| c.until)
        };
        assert_eq!(until("Unhandled exception: only words of the program\n"), None);
        let began = until(CRASH.trim_end());
        let middle = until("Backtrace:\n");
        let end = until("System information:\n");
        assert!(began < middle && middle < end);
        assert_eq!(until("the program that started it goes on\n"), end);
    }

    #[test]
    fn a_line_without_end_uses_little_memory() {
        let mut case = case(1 << 30);
        case.program.write_all(&vec![0xff; 1 << 20]).unwrap();
        case.output.catch_up();
        assert_eq!(case.output.first_line().unwrap().chars().count(), LINE_LIMIT);
    }
}
