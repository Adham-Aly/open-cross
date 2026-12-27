//! What is written of an archive: the same rules for every kind.

use crate::io_error;
use crate::plan::{Kind, check_amount, unsafe_archive};
use crate::staging::{CHUNK, Meter, Staging, open_below};
use oc_model::*;
use rustix::fs::OFlags;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// One file, or one folder, that an archive lists.
pub(crate) struct Entry {
    /// By which the reader finds it again.
    pub number: usize,
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// Seconds since 1970 in Greenwich.
pub(crate) fn from_unix(seconds: i64) -> Option<SystemTime> {
    let since = u64::try_from(seconds).ok().filter(|s| *s > 0)?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(since))
}

/// As Windows counts: tenths of microseconds since 1601.
pub(crate) fn from_windows(time: u64) -> Option<SystemTime> {
    from_unix(i64::try_from(time / 10_000_000).ok()? - 11_644_473_600)
}

/// A time as it was on the clock of the computer that made the archive. That it stood where this one does is the best guess.
/// Year, month from 1, day, hour, minute, second.
pub(crate) fn from_clock([year, month, day, hour, minute, second]: [i32; 6]) -> Option<SystemTime> {
    let is_date = year >= 1980 && (1..=12).contains(&month) && (1..=31).contains(&day);
    // SAFETY: `tm` is a plain struct of numbers and a pointer that `mktime` does not read.
    let mut clock: libc::tm = unsafe { std::mem::zeroed() };
    clock.tm_year = year - 1900;
    clock.tm_mon = month - 1;
    (clock.tm_mday, clock.tm_hour, clock.tm_min, clock.tm_sec) = (day, hour, minute, second);
    // Whether it was summer time is for macOS to find out.
    clock.tm_isdst = -1;
    // SAFETY: `clock` is valid and nobody else has it.
    from_unix(unsafe { libc::mktime(&raw mut clock) }).filter(|_| is_date)
}

/// Where the reader of an archive hands over the contents.
pub(crate) struct Output<'a> {
    staging: &'a Staging,
    meter: Meter<'a>,
    /// Those that have not come yet, by their numbers.
    wanted: HashMap<usize, (PathBuf, Option<SystemTime>)>,
    written: HashMap<usize, PathBuf>,
    /// The size of the archive.
    packed: u64,
    bytes: u64,
    fault: Option<OcError>,
}

impl<'a> Output<'a> {
    pub fn new(
        staging: &'a Staging,
        meter: Meter<'a>,
        files: Vec<((usize, Option<SystemTime>), PathBuf)>,
        packed: u64,
    ) -> Self {
        let wanted = files.into_iter().map(|((number, date), path)| (number, (path, date)));
        Self {
            staging,
            meter,
            wanted: wanted.collect(),
            written: HashMap::new(),
            packed,
            bytes: 0,
            fault: None,
        }
    }

    /// Finder's own files in an archive are not.
    pub fn wants(&self, number: usize) -> bool {
        self.wanted.contains_key(&number)
    }

    /// When the reader learns it only from the content.
    pub fn set_date(&mut self, number: usize, date: SystemTime) {
        if let Some((_, known)) = self.wanted.get_mut(&number) {
            *known = Some(date);
        }
    }

    /// One file, which `fill` writes. What nobody wants goes nowhere, but counts.
    pub fn file(&mut self, number: usize, fill: impl FnOnce(&mut dyn Write) -> Result<()>) -> Result<()> {
        let wanted = self.wanted.remove(&number);
        let file = match &wanted {
            Some((path, _)) => Some(self.staging.create_file(path)?),
            None => None,
        };
        let mut target = Target {
            path: wanted.as_ref().map_or(Path::new(""), |(path, _)| path),
            output: self,
            file,
        };
        let filled = fill(&mut target);
        let file = target.file;
        if let Err(e) = filled {
            return Err(self.fault.take().unwrap_or(e));
        }
        if let (Some(file), Some((path, date))) = (file, wanted) {
            if let Some(date) = date {
                file.set_modified(date).map_err(|e| io_error("date", &path, e))?;
            }
            self.written.insert(number, path);
        }
        Ok(())
    }

    /// The same content as a file that has been written already.
    pub fn copy(&mut self, number: usize, from: usize) -> Result<()> {
        if !self.wants(number) {
            return Ok(());
        }
        let original = self.written.get(&from).cloned();
        let original = original.ok_or_else(|| unsafe_archive("a copy of a file that is not there".into()))?;
        let file = open_below(self.staging.fd(), &original, OFlags::empty());
        let mut file = File::from(file.map_err(|e| io_error("open", &original, e))?);
        self.file(number, |to| {
            pour(&mut file, to).map_err(|e| io_error("copy", &original, e))
        })
    }

    /// Fails when something that the archive lists never came.
    pub fn finish(self) -> Result<()> {
        if let Some((path, _)) = self.wanted.values().next() {
            let detail = format!("{} is listed and not there", path.display());
            return Err(OcError::new(Code::ArchiveUnreadable, detail));
        }
        self.meter.finish()
    }

    fn take(&mut self, bytes: usize) -> Result<()> {
        // What is really written counts: the sizes in an archive are only a claim.
        self.bytes += bytes as u64;
        check_amount(self.bytes, self.packed)
    }
}

struct Target<'o, 'a> {
    output: &'o mut Output<'a>,
    file: Option<File>,
    path: &'o Path,
}

impl Write for Target<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut write = || {
            self.output.take(bytes.len())?;
            let Some(file) = &mut self.file else { return Ok(()) };
            self.output.staging.write(file, bytes, self.path)?;
            self.output.meter.add(bytes.len() as u64)
        };
        // The reader of the archive passes on that it went wrong, and `file` what it was.
        write().map_err(|e| {
            self.output.fault = Some(e);
            io::Error::other("the output is closed")
        })?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn pour(from: &mut dyn Read, to: &mut dyn Write) -> io::Result<()> {
    let mut buffer = vec![0; CHUNK];
    loop {
        match from.read(&mut buffer)? {
            0 => return Ok(()),
            n => to.write_all(&buffer[..n])?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let seconds = |time: Option<SystemTime>| Some(time?.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs());
        assert_eq!(seconds(from_unix(1_700_000_000)), Some(1_700_000_000));
        assert_eq!(seconds(from_windows(133_444_736_000_000_000)), Some(1_700_000_000));
        assert_eq!(from_windows(0), None);
        assert_eq!(from_unix(-5), None);
        assert_eq!(from_unix(0), None);
        // At most 14 hours from Greenwich, wherever this runs.
        let there = seconds(from_clock([2023, 11, 14, 22, 13, 20])).unwrap();
        assert!(there.abs_diff(1_700_000_000) <= 14 * 3600);
        for bad in [
            [1979, 12, 31, 0, 0, 0],
            [2023, 0, 1, 0, 0, 0],
            [2023, 13, 1, 0, 0, 0],
            [0; 6],
        ] {
            assert_eq!(from_clock(bad), None);
        }
    }
}
