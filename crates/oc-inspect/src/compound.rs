//! Microsoft's compound file: a small file system inside a file, used by MSI. Reads named streams of the top folder.

use crate::source::Source;
use oc_model::{
    Result,
    bytes::{u16_at, u32_at, u64_at, utf16},
};

pub(crate) const SIGNATURE: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
/// Larger sector numbers mean "end", "free" or "part of the table itself".
const LAST_SECTOR: u32 = 0xffff_fffa;
const FREE: u32 = 0xffff_ffff;
const HEAD: usize = 512;
const MAX_DIRECTORY: usize = 16 << 20;
const SMALL_SECTOR: usize = 64;
/// Shorter streams are kept together in one other stream.
const SMALL_LIMIT: u64 = 4096;

pub(crate) struct Compound<'a> {
    source: &'a Source<'a>,
    sector_size: usize,
    /// Sectors that hold the table of which sector follows which.
    table: Vec<u32>,
    /// The table for streams under `SMALL_LIMIT` bytes, and the sectors of the stream they all live in.
    small_table: Vec<u8>,
    small_sectors: Vec<u32>,
    streams: Vec<Stream>,
}

struct Stream {
    name: String,
    start: u32,
    size: u64,
}

impl<'a> Compound<'a> {
    /// None when it is not a readable compound file.
    pub fn read(source: &'a Source<'a>) -> Result<Option<Self>> {
        let head = source.read(0, HEAD)?;
        let (Some(mut this), Some(directory), Some(small_table)) =
            (Self::tables(source, &head)?, u32_at(&head, 48), u32_at(&head, 60))
        else {
            return Ok(None);
        };

        let entries = this.contents(directory, MAX_DIRECTORY)?;
        let entries = entries.as_chunks::<128>().0;
        let Some(root) = entries.first() else { return Ok(None) };
        let (Some(small_start), Some(small_size), Some(child)) =
            (u32_at(root, 116), u64_at(root, 120), u32_at(root, 76))
        else {
            return Ok(None);
        };
        let small_size = usize::try_from(small_size.min(source.len())).unwrap_or(usize::MAX);
        this.small_sectors = this.chain(small_start, small_size)?;
        this.small_table = this.contents(small_table, small_size / SMALL_SECTOR * 4)?;
        this.streams = streams(entries, child);
        Ok(Some(this))
    }

    /// Knows only which sector follows which. None when the header is none of a compound file.
    fn tables(source: &'a Source<'a>, head: &[u8]) -> Result<Option<Self>> {
        let sector_size = match (head.starts_with(SIGNATURE), u16_at(head, 30)) {
            (true, Some(9)) => 512,
            (true, Some(12)) => 4096,
            _ => return Ok(None),
        };
        let Some(mut more) = u32_at(head, 68) else {
            return Ok(None);
        };
        // No table can be longer than one that covers the whole file.
        let longest = source.len() / (sector_size as u64 * (sector_size as u64 / 4)) + 1;
        let mut this = Self {
            source,
            sector_size,
            table: Vec::new(),
            small_table: Vec::new(),
            small_sectors: Vec::new(),
            streams: Vec::new(),
        };
        let mut table: Vec<u32> = (0..109)
            .filter_map(|i| u32_at(head, 76 + i * 4))
            .filter(|s| *s < LAST_SECTOR)
            .collect();
        while more < LAST_SECTOR && (table.len() as u64) < longest {
            let list = this.numbers(more)?;
            let Some((next, sectors)) = list.split_last() else {
                break;
            };
            table.extend(sectors.iter().filter(|s| **s < LAST_SECTOR));
            more = *next;
            if sectors.is_empty() {
                break;
            }
        }
        table.truncate(usize::try_from(longest).unwrap_or(usize::MAX));
        this.table = table;
        Ok(Some(this))
    }

    /// Whether the file ends before the last sector in use.
    pub fn is_cut_off(source: &Source) -> Result<bool> {
        let head = source.read(0, HEAD)?;
        if head.len() < HEAD {
            return Ok(true);
        }
        let Some(this) = Compound::tables(source, &head)? else {
            return Ok(false);
        };
        if u32_at(&head, 44).is_some_and(|sectors| sectors as usize > this.table.len()) {
            return Ok(true);
        }
        let missing = |sector: u32| this.place(sector) >= source.len();
        if this.table.iter().any(|sector| missing(*sector)) {
            return Ok(true);
        }
        for (i, sector) in this.table.iter().enumerate().rev() {
            let numbers = this.numbers(*sector)?;
            if numbers.len() < this.sector_size / 4 {
                return Ok(true);
            }
            if let Some(last) = numbers.iter().rposition(|next| *next != FREE) {
                return Ok(u32::try_from(i * numbers.len() + last).map_or(true, missing));
            }
        }
        Ok(false)
    }

    /// The first `limit` bytes of a stream, or None when there is no such stream.
    pub fn stream(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>> {
        let Some(stream) = self.streams.iter().find(|s| s.name == name) else {
            return Ok(None);
        };
        let size = usize::try_from(stream.size.min(self.source.len()))
            .unwrap_or(usize::MAX)
            .min(limit);
        if stream.size >= SMALL_LIMIT {
            return self.contents(stream.start, size).map(Some);
        }
        let mut data = Vec::new();
        let mut at = stream.start;
        while data.len() < size {
            let place = at as usize * SMALL_SECTOR;
            let Some(sector) = self.small_sectors.get(place / self.sector_size) else {
                break;
            };
            let part = self
                .source
                .read(self.place(*sector) + (place % self.sector_size) as u64, SMALL_SECTOR)?;
            if part.is_empty() {
                break;
            }
            data.extend(part);
            match u32_at(&self.small_table, at as usize * 4) {
                Some(next) if next < LAST_SECTOR => at = next,
                _ => break,
            }
        }
        data.truncate(size);
        Ok(Some(data))
    }

    fn place(&self, sector: u32) -> u64 {
        (u64::from(sector) + 1) * self.sector_size as u64
    }

    fn sector(&self, sector: u32) -> Result<Vec<u8>> {
        self.source.read(self.place(sector), self.sector_size)
    }

    fn numbers(&self, sector: u32) -> Result<Vec<u32>> {
        let data = self.sector(sector)?;
        Ok(data.as_chunks::<4>().0.iter().map(|n| u32::from_le_bytes(*n)).collect())
    }

    /// The sectors from `start` on, enough for `size` bytes. A chain that runs in a circle ends there too.
    fn chain(&self, start: u32, size: usize) -> Result<Vec<u32>> {
        let mut sectors = Vec::new();
        let mut held = (u32::MAX, Vec::new());
        let mut at = start;
        while at < LAST_SECTOR && sectors.len() < size.div_ceil(self.sector_size) && self.place(at) < self.source.len()
        {
            sectors.push(at);
            let per_sector = self.sector_size as u32 / 4;
            let Some(table) = self.table.get((at / per_sector) as usize) else {
                break;
            };
            if held.0 != *table {
                held = (*table, self.sector(*table)?);
            }
            at = u32_at(&held.1, (at % per_sector) as usize * 4).unwrap_or(u32::MAX);
        }
        Ok(sectors)
    }

    fn contents(&self, start: u32, size: usize) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        for sector in self.chain(start, size)? {
            data.extend(self.sector(sector)?);
        }
        data.truncate(size);
        Ok(data)
    }
}

/// Streams of the top folder only: an MSI can hold whole other databases with the same stream names in folders below.
fn streams(entries: &[[u8; 128]], top: u32) -> Vec<Stream> {
    let mut seen = vec![false; entries.len()];
    let mut waiting = vec![top];
    let mut streams = Vec::new();
    while let Some(index) = waiting.pop() {
        let index = index as usize;
        let (Some(entry), Some(seen)) = (entries.get(index), seen.get_mut(index)) else {
            continue;
        };
        if std::mem::replace(seen, true) {
            continue;
        }
        waiting.extend([u32_at(entry, 68), u32_at(entry, 72)].into_iter().flatten());
        if let (2, Some(start), Some(size)) = (entry[66], u32_at(entry, 116), u64_at(entry, 120)) {
            streams.push(Stream {
                name: utf16(&entry[..64]),
                start,
                size,
            });
        }
    }
    streams
}
