//! The file or files that an archive consists of, read as if they were one.

use crate::password::Fault;
use crate::{io_error, rar};
use oc_model::*;
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(crate) struct Packed {
    files: Rc<Files>,
    /// The one that the person knows it by.
    given: PathBuf,
    /// The parts were one file that was cut through anywhere.
    is_cut: bool,
    /// The name of the part that would follow.
    next: String,
    /// Where the archive begins: behind the program in a self-extractor.
    begin: u64,
}

struct Files {
    paths: Vec<PathBuf>,
    /// Where each begins, and where the last one ends.
    starts: Vec<u64>,
    /// Only one at a time: there can be hundreds of parts, and an app may have 256 files open.
    open: RefCell<Option<(usize, File)>>,
    cancel: CancelToken,
}

impl Packed {
    /// `given` may be any of the parts. Fails when one between them is missing.
    pub fn find(given: &Path, cancel: &CancelToken) -> Result<Self> {
        let parts = oc_inspect::archive_parts(given)?.filter(|parts| {
            let has_others = parts.files.len() > 1 || parts.missing.is_some();
            // "Tools.part2.rar" can be the name of a whole archive.
            parts.is_cut || !(has_others && rar::is_whole(given))
        });
        let name = given.file_name().unwrap_or_default().to_string_lossy();
        let (paths, is_cut, next) = match parts {
            Some(parts) => match parts.missing {
                Some(missing) => return Err(part_missing(given, missing)),
                None => (parts.files, parts.is_cut, parts.next),
            },
            None => (vec![given.to_path_buf()], false, format!("The part after “{name}”")),
        };
        // A zip may begin with anything, so what cannot be read as a program is none.
        let begin = match &paths[..] {
            [only] => oc_inspect::archive_start(only).unwrap_or(0),
            _ => 0,
        };
        let mut starts = vec![0];
        for path in &paths {
            let about = path.metadata().map_err(|e| io_error("look at", path, e))?;
            starts.push(starts.last().copied().unwrap_or(0) + about.len());
        }
        Ok(Self {
            files: Rc::new(Files {
                paths,
                starts,
                open: RefCell::default(),
                cancel: cancel.clone(),
            }),
            given: given.to_path_buf(),
            is_cut,
            next,
            begin,
        })
    }

    pub fn check_cancel(&self) -> Result<()> {
        self.files.cancel.check()
    }

    /// For messages.
    pub fn name(&self) -> String {
        self.given
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    pub fn first(&self) -> &Path {
        self.files.paths.first().unwrap_or(&self.given)
    }

    pub fn files(&self) -> &[PathBuf] {
        &self.files.paths
    }

    /// Of all parts together.
    pub fn size(&self) -> u64 {
        self.end() - self.begin
    }

    fn end(&self) -> u64 {
        self.files.starts.last().copied().unwrap_or(0)
    }

    /// Everything from the start of the archive to the end of the last file.
    pub fn whole(&self) -> Source {
        self.source(self.begin, self.end())
    }

    /// One file of a RAR archive, where each has a head of its own.
    pub fn volume(&self, number: usize) -> Option<Source> {
        let (start, end) = (self.files.starts.get(number)?, self.files.starts.get(number + 1)?);
        // A joined archive is one volume.
        match self.is_cut {
            true => (number == 0).then(|| self.whole()),
            false => Some(self.source(*start, *end)),
        }
    }

    fn source(&self, start: u64, end: u64) -> Source {
        Source {
            files: self.files.clone(),
            start,
            end,
            position: start,
        }
    }

    pub fn unreadable(&self, why: impl std::fmt::Display) -> OcError {
        OcError::new(Code::ArchiveUnreadable, format!("{}: {why}", self.given.display()))
    }

    pub fn unsupported(&self, why: impl std::fmt::Display) -> OcError {
        OcError::new(Code::ArchiveUnsupported, format!("{}: {why}", self.given.display()))
    }

    /// Either the disk failed, or the reader found something that cannot be.
    pub fn failed(&self, e: io::Error) -> OcError {
        match e.raw_os_error() {
            Some(_) => io_error("read", &self.given, e),
            None => self.unreadable(e),
        }
    }

    pub fn next_missing(&self) -> OcError {
        part_missing(&self.given, self.next.clone())
    }

    /// Only the end of the last part can tell that there should be another.
    pub fn explain(&self, fault: Fault) -> OcError {
        match fault {
            Fault::CutOff(_) if self.is_cut => self.next_missing(),
            Fault::CutOff(e) | Fault::Other(e) => e,
            Fault::Locked { .. } => OcError::new(
                Code::ArchiveLocked,
                format!("{} needs a password", self.given.display()),
            ),
        }
    }
}

fn part_missing(given: &Path, missing: String) -> OcError {
    let detail = format!("{}: {missing} is not there", given.display());
    OcError::new(Code::ArchivePartMissing, detail).with("file", missing)
}

/// Stops with an error when the person cancels, so that whatever reads it stops too.
#[derive(Clone)]
pub(crate) struct Source {
    files: Rc<Files>,
    start: u64,
    end: u64,
    position: u64,
}

impl Read for Source {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.files.cancel.check().map_err(io::Error::other)?;
        if self.position >= self.end || buffer.is_empty() {
            return Ok(0);
        }
        let Files { paths, starts, .. } = &*self.files;
        let number = starts.partition_point(|start| *start <= self.position) - 1;
        let left = starts[number + 1].min(self.end) - self.position;
        let most = usize::try_from(left).unwrap_or(usize::MAX).min(buffer.len());
        let mut open = self.files.open.borrow_mut();
        let file = match &mut *open {
            Some((which, file)) if *which == number => file,
            other => &mut other.insert((number, File::open(&paths[number])?)).1,
        };
        let n = file.read_at(&mut buffer[..most], self.position - starts[number])?;
        self.position += n as u64;
        Ok(n)
    }
}

impl Seek for Source {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = match to {
            SeekFrom::Start(from_start) => self.start.checked_add(from_start),
            SeekFrom::End(from_end) => self.end.checked_add_signed(from_end),
            SeekFrom::Current(further) => self.position.checked_add_signed(further),
        };
        let inside = to.filter(|to| *to >= self.start);
        self.position = inside.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position - self.start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parts_read_like_one_file() {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in [("a.7z.001", "one "), ("a.7z.002", ""), ("a.7z.003", "two three")] {
            fs::write(dir.path().join(name), text).unwrap();
        }
        let cancel = CancelToken::default();
        let packed = Packed::find(&dir.path().join("a.7z.003"), &cancel).unwrap();
        assert_eq!(packed.size(), 13);
        let mut source = packed.whole();
        let mut text = String::new();
        source.read_to_string(&mut text).unwrap();
        assert_eq!(text, "one two three");
        assert_eq!(source.seek(SeekFrom::End(-7)).unwrap(), 6);
        let mut four = [0; 4];
        source.read_exact(&mut four).unwrap();
        assert_eq!(&four, b"o th");
        assert!(source.seek(SeekFrom::Current(-11)).is_err());
        assert_eq!(source.seek(SeekFrom::Start(100)).unwrap(), 100);
        assert_eq!(source.read(&mut four).unwrap(), 0);

        source.rewind().unwrap();
        cancel.cancel();
        assert!(source.read(&mut four).is_err());
    }
}
