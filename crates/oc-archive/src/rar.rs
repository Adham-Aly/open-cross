//! RAR archives of all versions since 2, in one or several files.

use crate::letters;
use crate::output::{Entry, Output, from_clock, from_unix};
use crate::packed::{Packed, Source};
use crate::password::{Fault, Password};
use crate::plan::{Kind, MAX_ENTRIES, unsafe_archive};
use crate::unpack::{Reader, memory_limit, total};
use oc_model::*;
use rar_reader::{Archive, DateTime, EntryKind, Error, LimitKind, Limits, NameEncoding, Unsupported};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Write};
use std::path::Path;

const MAX_PARTS: u32 = 10_000;

struct Rar<'a> {
    packed: &'a Packed,
    archive: Archive<BufReader<Source>>,
    entries: Vec<Entry>,
    /// Entries that only name an earlier one with the same content.
    copies: HashMap<usize, usize>,
}

/// Whether this file is an archive of its own, and not one part of several.
pub(crate) fn is_whole(file: &Path) -> bool {
    let Ok(file) = File::open(file) else { return false };
    let archive = Archive::with_limits(BufReader::new(file), limits());
    archive.is_ok_and(|archive| !archive.is_multi_volume())
}

pub(crate) fn open<'a>(packed: &'a Packed, password: Option<&Password>) -> Result<Box<dyn Reader + 'a>, Fault> {
    let volume = |number: u32| Ok(packed.volume(number as usize).map(BufReader::new));
    let fault = |e| fault(packed, e);
    let first = BufReader::new(packed.volume(0).unwrap_or_else(|| packed.whole()));
    let mut archive = Archive::with_volumes(first, volume, limits(), password.map(Password::text)).map_err(fault)?;
    let (entries, copies) = list(&archive)?;
    if archive.entries().iter().any(|e| e.encrypted) {
        if password.is_none() {
            return Err(Fault::Locked {
                unpacked: Some(total(&entries)),
            });
        }
        archive.check_password().map_err(fault)?;
    }
    Ok(Box::new(Rar {
        packed,
        archive,
        entries,
        copies,
    }))
}

impl Reader for Rar<'_> {
    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn contents(mut self: Box<Self>, out: &mut Output<'_>) -> Result<()> {
        for number in 0..self.archive.entries().len() {
            if let Some(original) = self.copies.get(&number) {
                out.copy(number, *original)?;
            } else if out.wants(number) {
                out.file(number, |to: &mut dyn Write| {
                    let extracted = self.archive.extract(number, to);
                    extracted
                        .map(drop)
                        .map_err(|e| self.packed.explain(fault(self.packed, e)))
                })?;
            }
        }
        Ok(())
    }
}

/// How much is written and from how little is checked for every kind of archive alike.
fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_memory = memory_limit();
    limits.max_entry_size = u64::MAX;
    limits.max_total_size = u64::MAX;
    limits.max_ratio = u64::MAX;
    limits.max_entries = MAX_ENTRIES as u32;
    limits.max_volumes = MAX_PARTS;
    limits
}

type Copies = HashMap<usize, usize>;

fn list(archive: &Archive<BufReader<Source>>) -> Result<(Vec<Entry>, Copies)> {
    let unmarked = |e: &rar_reader::Entry| e.name_encoding == NameEncoding::CodePage && !e.raw_name.is_ascii();
    let names: Vec<&[u8]> = archive
        .entries()
        .iter()
        .filter(|e| unmarked(e))
        .map(|e| &*e.raw_name)
        .collect();
    let page = letters::guess(&names);
    let mut listed: Vec<Entry> = vec![];
    let mut copies = Copies::new();
    // Name in the archive, number and size.
    let mut files: HashMap<&[u8], (usize, u64)> = HashMap::new();
    for (number, e) in archive.entries().iter().enumerate() {
        // What a file was before it was changed.
        if e.file_version.is_some() {
            continue;
        }
        let (kind, size) = match &e.kind {
            EntryKind::File => (Kind::File, e.size),
            EntryKind::Directory => (Kind::Folder, 0),
            EntryKind::FileCopy { target } | EntryKind::Hardlink { target } => {
                let original = files.get(&**target);
                let (original, size) =
                    *original.ok_or_else(|| unsafe_archive(format!("{:?} is a link to nothing here", e.name)))?;
                copies.insert(number, original);
                (Kind::File, size)
            }
            _ => return Err(unsafe_archive(format!("{:?} is a link", e.name))),
        };
        if kind == Kind::File {
            files.insert(e.name.as_bytes(), (number, size));
        }
        let guessed = page.filter(|_| unmarked(e)).and_then(|page| page.decode(&e.raw_name));
        listed.push(Entry {
            number,
            name: guessed.unwrap_or_else(|| e.name.clone()),
            kind,
            size,
            modified: e.modified.and_then(date),
        });
    }
    Ok((listed, copies))
}

fn date(d: DateTime) -> Option<std::time::SystemTime> {
    if d.utc {
        return from_unix(d.unix_seconds());
    }
    from_clock([
        d.year,
        d.month.into(),
        d.day.into(),
        d.hour.into(),
        d.minute.into(),
        d.second.into(),
    ])
}

fn fault(packed: &Packed, e: Error) -> Fault {
    match e {
        Error::WrongPassword | Error::Unsupported(Unsupported::EncryptedData | Unsupported::EncryptedHeaders) => {
            Fault::Locked { unpacked: None }
        }
        Error::MissingVolume(_) => packed.next_missing().into(),
        Error::Truncated => Fault::CutOff(packed.unreadable(e)),
        Error::Unsupported(_) | Error::Limit(LimitKind::Memory) => packed.unsupported(e).into(),
        Error::Limit(_) => unsafe_archive(e.to_string()).into(),
        Error::Io(e) => packed.failed(e).into(),
        e => packed.unreadable(e).into(),
    }
}
