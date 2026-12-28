//! `logs/app.log`: what the app did, one line per event. At 5 MB it becomes `app.old.log`.

use crate::failure::io_error;
use oc_bottles::safe_fs;
use oc_model::{Layout, Result};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    os::unix::fs::MetadataExt,
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

const LIMIT: u64 = 5_000_000;
static LAYOUT: OnceLock<Layout> = OnceLock::new();
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Sends the events of this process to the log. Later calls change nothing.
pub(crate) fn start(l: &Layout) -> Result<()> {
    let folder = l.own_logs();
    fs::create_dir_all(&folder).map_err(|e| io_error("create", &folder, e))?;
    let path = folder.join("app.log");
    let log = Log::open(path.clone()).map_err(|e| io_error("open", &path, e))?;
    let _ = LAYOUT.set(l.clone());
    let subscriber = tracing_subscriber::fmt()
        .with_writer(Mutex::new(log))
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .finish();
    // Fails when there is one already, for example in tests.
    let _ = tracing::subscriber::set_global_default(subscriber);
    Ok(())
}

/// Writes nothing more: the folder of the log goes, and nothing of ours may come back.
pub(crate) fn stop() {
    STOPPED.store(true, Ordering::Relaxed);
}

/// Takes every line out of our own logs that names one of these `words`: they are about a program that is deleted, and nothing of
/// it may remain. What another process writes in this very moment can get lost.
pub(crate) fn forget(l: &Layout, words: &[String]) -> Result<()> {
    let copies = safe_fs::remove_tree(&l.shown_logs());
    let words: Vec<String> = words
        .iter()
        // A name such as "Go" is in every other line, and its lines have the ID as well.
        .filter(|w| w.chars().count() > 2)
        .map(|w| w.to_lowercase())
        .collect();
    for name in ["app.log", "app.old.log", "helper.log", "helper.old.log"] {
        let path = l.own_logs().join(name);
        let failed = |e| io_error("clean", &path, e);
        let mut file = match OpenOptions::new().read(true).write(true).open(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            file => file.map_err(failed)?,
        };
        let mut text = Vec::new();
        file.read_to_end(&mut text).map_err(failed)?;
        let text = String::from_utf8_lossy(&text);
        let names = |line: &&str| {
            let line = line.to_lowercase();
            words.iter().any(|w| has_word(&line, w))
        };
        let kept: String = text.split_inclusive('\n').filter(|l| !names(l)).collect();
        if kept.len() < text.len() {
            // In place: the processes that write to it go on with the same file.
            file.set_len(0).map_err(failed)?;
            file.rewind().map_err(failed)?;
            file.write_all(kept.as_bytes()).map_err(failed)?;
        }
    }
    copies
}

fn has_word(line: &str, word: &str) -> bool {
    let is_part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let ends = |(at, found): (usize, &str)| {
        !is_part(line[..at].chars().next_back()) && !is_part(line[at + found.len()..].chars().next())
    };
    line.match_indices(word).any(ends)
}

/// Where our logs are, once the service has begun.
pub(crate) fn layout() -> Option<&'static Layout> {
    LAYOUT.get()
}
pub(crate) fn path() -> Option<PathBuf> {
    layout().map(|l| l.own_logs().join("app.log"))
}

struct Log {
    path: PathBuf,
    file: File,
    size: u64,
}
impl Log {
    fn open(path: PathBuf) -> io::Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let size = file.metadata()?.len();
        Ok(Self { path, file, size })
    }
}
impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if STOPPED.load(Ordering::Relaxed) {
            return Ok(bytes.len());
        }
        let is_deleted = self.file.metadata()?.nlink() == 0;
        if self.size >= LIMIT || is_deleted {
            // Only this one: when the folder around it is gone as well, nothing of ours should come back.
            match self.path.parent().map(fs::create_dir) {
                Some(Err(e)) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
            match fs::rename(&self.path, self.path.with_extension("old.log")) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            *self = Self::open(self.path.clone())?;
        }
        let written = self.file.write(bytes)?;
        self.size += written as u64;
        Ok(written)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_about_a_deleted_program_go() {
        let dir = tempfile::tempdir().unwrap();
        let l = Layout::inside(dir.path());
        fs::create_dir_all(l.own_logs()).unwrap();
        let path = l.own_logs().join("app.log");
        fs::write(
            &path,
            "one\ncannot read /Users/me/Rocket/x\nPROGRAM ab-12 ended\nis go in Rockets\n",
        )
        .unwrap();
        forget(&l, &["rocket".into(), "ab-12".into(), "Go".into()]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\nis go in Rockets\n");
    }

    #[test]
    fn a_log_that_somebody_deleted_begins_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logs/app.log");
        fs::create_dir(path.parent().unwrap()).unwrap();
        for size in [0, LIMIT] {
            let mut log = Log::open(path.clone()).unwrap();
            log.size = size;
            log.write_all(b"old\n").unwrap();
            fs::remove_dir_all(path.parent().unwrap()).unwrap();
            log.write_all(b"new\n").unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"new\n");
        }
    }

    #[test]
    fn a_full_log_is_kept_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.log");
        fs::write(&path, vec![b'x'; LIMIT as usize]).unwrap();
        let mut log = Log::open(path.clone()).unwrap();
        log.write_all(b"new\n").unwrap();
        log.write_all(b"line\n").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new\nline\n");
        assert_eq!(fs::metadata(dir.path().join("app.old.log")).unwrap().len(), LIMIT);
    }
}
