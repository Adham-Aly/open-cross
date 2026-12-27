//! LHA archives, read by macOS's own `bsdtar`.
//!
//! It gets a sandbox of its own, in which it can read the archive and write nothing. It first lists what is in the archive
//! and then hands over the contents of all files in one piece, in the order of the list.

use crate::io_error;
use crate::output::{Entry, Output};
use crate::packed::Packed;
use crate::plan::{Kind, unsafe_archive};
use crate::staging::CHUNK;
use crate::unpack::Reader;
use icu_normalizer::ComposingNormalizerBorrowed;
use oc_model::*;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::thread::{JoinHandle, spawn};
use std::time::{Duration, Instant};

const SANDBOX: &str = r#"(version 1)
(deny default)
(allow process-exec (literal "/usr/bin/bsdtar"))
(allow file-read* (literal "/") (literal "/dev/null") (literal "/usr/bin/bsdtar") (literal (param "ARCHIVE"))
    (subpath "/usr/lib") (subpath "/usr/share") (subpath "/System"))
(allow file-read-metadata sysctl-read)
"#;
/// Between two looks at whether the person has cancelled.
const PATIENCE: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 200_000_000,
};
/// It writes without a pause, unless a damaged archive leads it in a circle.
const SILENCE: Duration = Duration::from_secs(60);
/// Far more than the list of any program takes.
const MAX_LIST: usize = 64 << 20;

struct Lha<'a> {
    packed: &'a Packed,
    entries: Vec<Entry>,
}

pub(crate) fn open<'a>(packed: &'a Packed) -> Result<Box<dyn Reader + 'a>> {
    let entries = list(packed)?;
    Ok(Box::new(Lha { packed, entries }))
}

impl Reader for Lha<'_> {
    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn contents(self: Box<Self>, out: &mut Output<'_>) -> Result<()> {
        let mut tool = Tool::start(self.packed, "-xOf")?;
        let mut buffer = vec![0; CHUNK];
        // The contents have no names, so the sizes tell which file a byte belongs to, also of files that are not wanted.
        for entry in &self.entries {
            out.file(entry.number, |to: &mut dyn Write| {
                let mut left = entry.size;
                while left > 0 {
                    let most = usize::try_from(left).unwrap_or(CHUNK).min(CHUNK);
                    let n = tool.read(&mut buffer[..most])?;
                    if n == 0 {
                        tool.finish()?;
                        return Err(self.packed.unreadable("it holds less than it lists"));
                    }
                    left -= n as u64;
                    to.write_all(&buffer[..n]).map_err(|e| self.packed.failed(e))?;
                }
                Ok(())
            })?;
        }
        if tool.read(&mut buffer)? > 0 {
            return Err(self.packed.unreadable("it holds more than it lists"));
        }
        tool.finish()
    }
}

fn list(packed: &Packed) -> Result<Vec<Entry>> {
    let mut tool = Tool::start(packed, "-tvf")?;
    let mut text = vec![];
    let mut buffer = vec![0; 64 << 10];
    loop {
        let n = tool.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        text.extend_from_slice(&buffer[..n]);
        if text.len() > MAX_LIST {
            return Err(unsafe_archive("too many entries".into()));
        }
    }
    tool.finish()?;
    let text = String::from_utf8(text).map_err(|_| packed.unreadable("a list that is no text"))?;
    let entries = text.lines().enumerate().map(|(number, line)| {
        let (kind, size, name) =
            entry(line).ok_or_else(|| unsafe_archive(format!("an entry cannot be read: {line}")))?;
        let kind = match kind {
            '-' => Kind::File,
            'd' => Kind::Folder,
            _ => return Err(unsafe_archive(format!("{name:?} is a link or a device"))),
        };
        // Of the date, the list only has the day.
        Ok(Entry {
            number,
            name,
            kind,
            size,
            modified: None,
        })
    });
    entries.collect()
}

/// `-rw-r--r--  0 0      0           8 Jan  1  2024 Game/game.exe`: kind, size and name.
fn entry(line: &str) -> Option<(char, u64, String)> {
    let mut rest = line;
    let mut words = [""; 8];
    for word in &mut words {
        rest = rest.trim_start_matches(' ');
        (*word, rest) = rest.split_once(' ')?;
    }
    Some((words[0].chars().next()?, words[4].parse().ok()?, unescaped(rest)?))
}

/// The list writes `\` twice, and what cannot be shown as `\` and three octal digits. The other marks stand for control
/// characters, which no name may have.
fn unescaped(name: &str) -> Option<String> {
    let mut bytes = vec![];
    let mut rest = name.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        rest = after;
        match (first, after) {
            (b'\\', [b'\\', after @ ..]) => {
                bytes.push(b'\\');
                rest = after;
            }
            (b'\\', [a @ b'0'..=b'3', b @ b'0'..=b'7', c @ b'0'..=b'7', after @ ..]) => {
                bytes.push((a - b'0') * 64 + (b - b'0') * 8 + (c - b'0'));
                rest = after;
            }
            (b'\\', _) => return None,
            _ => bytes.push(*first),
        }
    }
    // macOS takes letters and their accents apart. Windows programs look for the names as they were.
    let name = String::from_utf8(bytes).ok()?;
    Some(ComposingNormalizerBorrowed::new_nfc().normalize(&name).into_owned())
}

/// What the tool writes.
struct Tool<'a> {
    packed: &'a Packed,
    child: Child,
    output: ChildStdout,
    words: Option<JoinHandle<Vec<u8>>>,
}

impl<'a> Tool<'a> {
    fn start(packed: &'a Packed, task: &str) -> Result<Self> {
        let archive = packed.first();
        let real = std::fs::canonicalize(archive).map_err(|e| io_error("find", archive, e))?;
        let mut parameter = OsString::from("ARCHIVE=");
        parameter.push(&real);
        let mut command = Command::new("/usr/bin/sandbox-exec");
        command
            .arg("-D")
            .arg(parameter)
            .args(["-p", SANDBOX, "/usr/bin/bsdtar"])
            // These archives do not say how their names are written. Nearly all that are not plain are Japanese.
            .args(["--options", "hdrcharset=CP932", task])
            .arg(&real)
            .env_clear()
            .env("LC_ALL", "en_US.UTF-8")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| io_error("run bsdtar for", archive, e))?;
        let (Some(output), Some(mut said)) = (child.stdout.take(), child.stderr.take()) else {
            return Err(OcError::new(Code::Internal, "a tool without pipes"));
        };
        let words = spawn(move || {
            let mut words = vec![];
            // The rest is read as well, or the tool would wait for ever.
            let _ = said.by_ref().take(64 << 10).read_to_end(&mut words);
            let _ = io::copy(&mut said, &mut io::sink());
            words
        });
        Ok(Self {
            packed,
            child,
            output,
            words: Some(words),
        })
    }

    /// 0 at the end.
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        let fault = |e: io::Error| io_error("read bsdtar's output for", self.packed.first(), e);
        let started = Instant::now();
        while started.elapsed() < SILENCE {
            self.packed.check_cancel()?;
            match poll(&mut [PollFd::new(&self.output, PollFlags::IN)], Some(&PATIENCE)) {
                Ok(0) | Err(rustix::io::Errno::INTR) => {}
                Ok(_) => return self.output.read(buffer).map_err(fault),
                Err(e) => return Err(fault(e.into())),
            }
        }
        Err(self.packed.unreadable("it has no end"))
    }

    /// After the end of the output: whether the tool was content. If not, its own words tell why.
    fn finish(&mut self) -> Result<()> {
        let status = self.child.wait();
        let status = status.map_err(|e| io_error("wait for bsdtar with", self.packed.first(), e))?;
        if status.success() {
            return Ok(());
        }
        let words = self
            .words
            .take()
            .and_then(|words| words.join().ok())
            .unwrap_or_default();
        Err(self.packed.unreadable(String::from_utf8_lossy(&words).trim()))
    }
}

impl Drop for Tool<'_> {
    fn drop(&mut self) {
        // It is still at work after a fault, or when the person has cancelled.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_the_list() {
        let line = |name: &str| format!("-rw-r--r--  0 0      0  5000000000 Jan  1  2024 {name}");
        let name = |name: &str| entry(&line(name)).map(|(_, _, name)| name);
        assert_eq!(entry(&line("G/a.exe")), Some(('-', 5_000_000_000, "G/a.exe".into())));
        assert_eq!(entry("drwxr-xr-x  0 me staff 0 Dec 31 12:30 G/").unwrap().0, 'd');
        assert_eq!(name(" two  spaces ").as_deref(), Some(" two  spaces "));
        assert_eq!(name(r"G\\Gr\303\266\303\237e").as_deref(), Some(r"G\Größe"));
        assert_eq!(name("Gro\u{308}\u{df}e").as_deref(), Some("Größe"));
        assert_eq!(name(r"a\012b").as_deref(), Some("a\nb"), "`Plan` refuses it later");
        for bad in [r"a\nb", r"a\377", r"a\", r"a\77"] {
            assert_eq!(name(bad), None, "{bad}");
        }
        assert_eq!(entry("-rw-r--r-- 0 0 0 x Jan 1 2024 a"), None);
        assert_eq!(entry("-rw-r--r-- 0 0"), None);
    }
}
