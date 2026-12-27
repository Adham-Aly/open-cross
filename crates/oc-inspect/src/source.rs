//! Bounded reading. Every number in a file is a claim by its author, so no read or allocation is larger than both the
//! caller's limit and what the file really holds.

use crate::error;
use oc_model::Result;
use std::{fs::File, os::unix::fs::FileExt};

pub(crate) struct Source<'a> {
    file: &'a File,
    len: u64,
}

impl<'a> Source<'a> {
    pub fn new(file: &'a File) -> Result<Self> {
        let len = file.metadata().map_err(error::unreadable)?.len();
        Ok(Self { file, len })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    /// The bytes at `offset`, at most `limit`. Shorter, down to nothing, where the file ends.
    pub fn read(&self, offset: u64, limit: usize) -> Result<Vec<u8>> {
        let there = usize::try_from(self.len.saturating_sub(offset)).unwrap_or(usize::MAX);
        let mut data = vec![0; limit.min(there)];
        let mut done = 0;
        while let Some(rest) = data.get_mut(done..).filter(|rest| !rest.is_empty()) {
            match self.file.read_at(rest, offset + done as u64) {
                Ok(0) => break,
                Ok(n) => done += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(error::unreadable(e)),
            }
        }
        data.truncate(done);
        Ok(data)
    }
}

pub(crate) fn find(data: &[u8], wanted: &[u8]) -> Option<usize> {
    let first = *wanted.first()?;
    let mut from = 0;
    loop {
        let at = from + data.get(from..)?.iter().position(|b| *b == first)?;
        if data.get(at..)?.starts_with(wanted) {
            return Some(at);
        }
        from = at + 1;
    }
}

/// As it stands in Windows files.
pub(crate) fn in_utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}
