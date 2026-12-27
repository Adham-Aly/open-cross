//! 7-Zip archives, in one file or cut through.

use crate::output::{Entry, Output, from_windows, pour};
use crate::packed::{Packed, Source};
use crate::password::{Fault, Password};
use crate::plan::{Kind, is_special, unsafe_archive};
use crate::unpack::{Reader, memory_limit, total};
use oc_model::*;
use sevenz_rust2::{Archive, BlockDecoder, Error};
use std::io::{BufReader, Read, Write, sink};

/// Length of the head, which says where the list is.
const HEAD: u64 = 32;
/// Data decrypted with a wrong password looks like noise, on which every method fails long before this.
const TELLING: u64 = 16 << 20;

struct Seven<'a> {
    packed: &'a Packed,
    archive: Archive,
    password: sevenz_rust2::Password,
    entries: Vec<Entry>,
}

pub(crate) fn open<'a>(packed: &'a Packed, password: Option<&Password>) -> Result<Box<dyn Reader + 'a>, Fault> {
    if ends_early(packed)? {
        return Err(Fault::CutOff(packed.unreadable("its end is missing")));
    }
    let mut source = BufReader::new(packed.whole());
    let key = password.map_or_else(sevenz_rust2::Password::empty, |p| p.text().into());
    let limit = usize::try_from(memory_limit() / 1024).unwrap_or(usize::MAX);
    let archive = Archive::read_with_memory_limit(&mut source, &key, limit).map_err(|e| match fault(packed, e) {
        // The list was locked, or nobody would have been asked: it has a checksum, so it was the password.
        Fault::Other(e) if password.is_some() && e.code == Code::ArchiveUnreadable => Fault::Locked { unpacked: None },
        fault => fault,
    })?;
    let entries = list(&archive)?;
    let seven = Seven {
        packed,
        archive,
        password: key,
        entries,
    };
    if let Some(block) = seven.easiest_locked() {
        if password.is_none() {
            return Err(Fault::Locked {
                unpacked: Some(total(&seven.entries)),
            });
        }
        seven.check_password(block)?;
    }
    Ok(Box::new(seven))
}

/// The first bytes say how long all of it is.
fn ends_early(packed: &Packed) -> Result<bool> {
    let mut head = [0; HEAD as usize];
    let read = packed.whole().read_exact(&mut head);
    if packed.size() < HEAD {
        return Ok(true);
    }
    read.map_err(|e| packed.failed(e))?;
    let number = |at: usize| u64::from_le_bytes(std::array::from_fn(|i| head[at + i]));
    let end = number(12).saturating_add(number(20)).saturating_add(HEAD);
    Ok(end > packed.size())
}

fn list(archive: &Archive) -> Result<Vec<Entry>> {
    /// 7-Zip's sign that a Unix mode is in the upper half of the attributes.
    const HAS_MODE: u32 = 0x8000;
    // An entry can also say that an update deletes something. That holds nothing.
    let files = archive.files.iter().enumerate().filter(|(_, f)| !f.is_anti_item);
    let entry = |(number, file): (usize, &sevenz_rust2::ArchiveEntry)| {
        let attributes = file.windows_attributes;
        if attributes & HAS_MODE != 0 && is_special(attributes >> 16) {
            return Err(unsafe_archive(format!("{:?} is a link or a device", file.name)));
        }
        let date = file.has_last_modified_date.then(|| u64::from(file.last_modified_date));
        Ok(Entry {
            number,
            name: file.name.clone(),
            kind: if file.is_directory { Kind::Folder } else { Kind::File },
            size: file.size,
            modified: date.and_then(from_windows),
        })
    };
    files.map(entry).collect()
}

impl Seven<'_> {
    fn packed_size(&self, block: usize) -> u64 {
        let map = &self.archive.stream_map;
        let first = map.block_first_pack_stream_index().get(block);
        first
            .and_then(|first| self.archive.pack_sizes().get(*first))
            .copied()
            .unwrap_or(0)
    }

    /// Files are packed together in blocks, of which each has a password or none.
    fn easiest_locked(&self) -> Option<usize> {
        let blocks = self.archive.stream_map.file_block_index.iter().enumerate();
        let locked = blocks.filter(|(file, _)| self.archive.is_file_encrypted(*file));
        locked
            .filter_map(|(_, block)| *block)
            .min_by_key(|block| self.packed_size(*block))
    }

    /// Nothing in these archives tells whether a password is right, except that the content makes sense.
    fn check_password(&self, block: usize) -> Result<(), Fault> {
        let is_compressed = self.archive.blocks[block].coders.len() > 1;
        // What is not compressed is only told by the checksum at its end.
        let enough = if is_compressed { TELLING } else { u64::MAX };
        let mut source = BufReader::new(self.packed.whole());
        let mut first = |_: &sevenz_rust2::ArchiveEntry, content: &mut dyn Read| {
            pour(&mut content.take(enough), &mut sink())?;
            Ok(false)
        };
        match self.block(block, &mut source).for_each_entries(&mut first) {
            Ok(_) => Ok(()),
            Err(e) => Err(match fault(self.packed, e) {
                Fault::Other(e) if e.code == Code::ArchiveUnreadable => Fault::Locked { unpacked: None },
                fault => fault,
            }),
        }
    }

    fn block<'s>(&'s self, block: usize, source: &'s mut BufReader<Source>) -> BlockDecoder<'s, BufReader<Source>> {
        BlockDecoder::new(1, block, &self.archive, &self.password, source)
    }
}

impl Reader for Seven<'_> {
    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn contents(self: Box<Self>, out: &mut Output<'_>) -> Result<()> {
        let mut source = BufReader::new(self.packed.whole());
        let failed = |e: Error| self.packed.explain(fault(self.packed, e));
        for (block, first) in self.archive.stream_map.block_first_file_index.iter().enumerate() {
            let mut number = *first;
            let mut stopped = None;
            let mut next = |_: &sevenz_rust2::ArchiveEntry, content: &mut dyn Read| {
                let written = out.file(number, |to: &mut dyn Write| {
                    pour(content, to).map_err(|e| failed(e.into()))
                });
                number += 1;
                stopped = written.err();
                Ok(stopped.is_none())
            };
            let read = self.block(block, &mut source).for_each_entries(&mut next);
            stopped.map_or(Ok(()), Err)?;
            read.map_err(failed)?;
        }
        // Empty files are in no block.
        for entry in self.entries.iter().filter(|e| e.size == 0) {
            if out.wants(entry.number) {
                out.file(entry.number, |_| Ok(()))?;
            }
        }
        Ok(())
    }
}

fn fault(packed: &Packed, e: Error) -> Fault {
    match e {
        Error::PasswordRequired | Error::MaybeBadPassword(_) => Fault::Locked { unpacked: None },
        Error::Io(e, _) => packed.failed(e).into(),
        Error::UnsupportedVersion { .. }
        | Error::ExternalUnsupported
        | Error::UnsupportedCompressionMethod(_)
        | Error::MaxMemLimited { .. }
        | Error::Unsupported(_) => packed.unsupported(e).into(),
        e => packed.unreadable(e).into(),
    }
}
