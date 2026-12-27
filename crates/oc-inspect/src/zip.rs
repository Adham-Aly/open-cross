//! Counts what a zip holds from its table of contents. Nothing is unpacked.

use crate::source::Source;
use oc_model::{
    Code, OcError, Result,
    bytes::{u16_at, u32_at, u64_at},
};

/// The end record is 22 bytes and may be followed by a comment of up to 65,535 bytes.
const END: usize = 22;
const MAX_COMMENT: usize = 0xffff;
/// About two million files.
const MAX_DIRECTORY: u64 = 256 << 20;
const CHUNK: usize = 1 << 20;
/// Largest entry of the table of contents: three lengths of 16 bits after 46 bytes.
const MAX_ENTRY: usize = 46 + 3 * 0xffff;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Contents {
    pub entries: u64,
    pub unpacked: u64,
    pub store_package: bool,
    /// Something this product could start.
    pub has_program: bool,
}

pub(crate) fn contents(source: &Source) -> Result<Contents> {
    let damaged = || OcError::new(Code::ArchiveUnreadable, "the zip file is damaged or incomplete");
    let tail_start = source.len().saturating_sub((END + MAX_COMMENT + 20) as u64);
    let tail = source.read(tail_start, END + MAX_COMMENT + 20)?;
    let end = (0..=tail.len().saturating_sub(END))
        .rev()
        .find(|at| {
            tail.get(*at..).is_some_and(|t| t.starts_with(b"PK\x05\x06"))
                && u16_at(&tail, at + 20).is_some_and(|comment| at + END + usize::from(comment) <= tail.len())
        })
        .ok_or_else(damaged)?;
    let (Some(size), Some(start)) = (u32_at(&tail, end + 12), u32_at(&tail, end + 16)) else {
        return Err(damaged());
    };
    let (mut size, mut start) = (u64::from(size), u64::from(start));
    let mut behind = tail_start + end as u64;

    // Large archives keep the real numbers in a second record, found through a locator right before the first.
    let locator = end
        .checked_sub(20)
        .and_then(|at| tail.get(at..))
        .filter(|l| l.starts_with(b"PK\x06\x07"));
    if let Some(place) = locator.and_then(|l| u64_at(l, 8)) {
        let record = source.read(place, 56)?;
        if !record.starts_with(b"PK\x06\x06") {
            return Err(damaged());
        }
        (size, start) = u64_at(&record, 40).zip(u64_at(&record, 48)).ok_or_else(damaged)?;
        behind = place;
    }
    if size > MAX_DIRECTORY {
        return Err(OcError::new(
            Code::ArchiveUnreadable,
            format!("the table of contents claims {size} bytes"),
        ));
    }
    // Offsets count from the start of the zip data, which other data may precede.
    let real_start = behind.checked_sub(size).ok_or_else(damaged)?;
    if start > real_start {
        return Err(damaged());
    }
    walk(source, real_start, behind)?.ok_or_else(damaged)
}

/// None when the table is cut off or broken.
fn walk(source: &Source, start: u64, end: u64) -> Result<Option<Contents>> {
    let mut found = Contents::default();
    let mut at = start;
    let mut chunk = Vec::new();
    let mut chunk_start = at;
    while at < end {
        let mut inside = (at - chunk_start) as usize;
        if chunk.len().saturating_sub(inside) < MAX_ENTRY && chunk_start + (chunk.len() as u64) < end {
            let left = usize::try_from(end - at).unwrap_or(usize::MAX);
            chunk = source.read(at, left.min(CHUNK))?;
            chunk_start = at;
            inside = 0;
        }
        let Some((entry, len)) = chunk.get(inside..).and_then(entry) else {
            return Ok(None);
        };
        found.entries += 1;
        found.unpacked = found.unpacked.saturating_add(entry.size);
        let name = entry.name.to_ascii_lowercase();
        found.store_package |= matches!(
            name.as_slice(),
            b"appxmanifest.xml" | b"appxmetadata/appxbundlemanifest.xml"
        );
        found.has_program |= [b".exe".as_slice(), b".msi"]
            .iter()
            .any(|ending| name.ends_with(ending));
        at += len as u64;
    }
    Ok(Some(found))
}

struct Entry<'a> {
    name: &'a [u8],
    size: u64,
}

fn entry(data: &[u8]) -> Option<(Entry<'_>, usize)> {
    if !data.starts_with(b"PK\x01\x02") {
        return None;
    }
    let name_len = usize::from(u16_at(data, 28)?);
    let extra_len = usize::from(u16_at(data, 30)?);
    let len = 46 + name_len + extra_len + usize::from(u16_at(data, 32)?);
    let name = data.get(46..46 + name_len)?;
    let mut extra = data.get(46 + name_len..46 + name_len + extra_len)?;
    let mut size = u64::from(u32_at(data, 24)?);
    if size == u64::from(u32::MAX) {
        while let (Some(kind), Some(n)) = (u16_at(extra, 0), u16_at(extra, 2)) {
            if kind == 1 {
                size = u64_at(extra, 4).unwrap_or(size);
                break;
            }
            extra = extra.get(4 + usize::from(n)..).unwrap_or_default();
        }
    }
    data.get(..len)?;
    Some((Entry { name, size }, len))
}
