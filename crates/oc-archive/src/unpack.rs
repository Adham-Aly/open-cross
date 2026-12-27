//! Unpacking archives of every kind.

use crate::choose::walk;
use crate::names::has_extension;
use crate::output::{Entry, Output};
use crate::packed::Packed;
use crate::password::{AskPassword, Fault, Keys, Password};
use crate::plan::{MAX_ENTRIES, Plan, check_amount, unsafe_archive};
use crate::staging::{Meter, Staging};
use crate::{io_error, lha, rar, seven, unzip};
use oc_model::*;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

/// How many archives may lie in each other, with nothing else around them.
const MAX_NESTED: usize = 3;
const ENDINGS: [&str; 5] = ["zip", "7z", "rar", "lzh", "lha"];

/// An archive whose list has been read, and whose password is right if it needs one.
pub(crate) trait Reader {
    fn entries(&self) -> &[Entry];
    /// Hands over every file that `out` wants.
    fn contents(self: Box<Self>, out: &mut Output<'_>) -> Result<()>;
}

/// Unpacks everything. An archive that only holds another one is as good as that one.
pub(crate) fn unpack(
    archive: &Path,
    dest: &Path,
    c: &CancelToken,
    p: &dyn Progress,
    ask: &dyn AskPassword,
) -> Result<PathBuf> {
    let mut keys = Keys::new(ask);
    unpack_one(archive, dest, c, p, &mut keys)?;
    for level in 1..MAX_NESTED {
        let Some(inner) = only_archive(dest)? else { break };
        let mut name = dest.file_name().unwrap_or_default().to_owned();
        name.push(format!("-{level}"));
        let around = dest.with_file_name(name);
        std::fs::rename(dest, &around).map_err(|e| io_error("move", dest, e))?;
        let unpacked = unpack_one(&around.join(inner), dest, c, p, &mut keys);
        // Made a moment ago, and holds nothing but this archive.
        std::fs::remove_dir_all(&around).map_err(|e| io_error("remove", &around, e))?;
        unpacked?;
    }
    Ok(dest.to_path_buf())
}

fn unpack_one(archive: &Path, dest: &Path, c: &CancelToken, p: &dyn Progress, keys: &mut Keys<'_>) -> Result<PathBuf> {
    let packed = Packed::find(archive, c)?;
    let unpacked = write_all(&packed, dest, c, p, keys);
    // The readers only know that something kept them from reading on.
    unpacked.map_err(|e| c.check().err().unwrap_or(e))
}

fn write_all(packed: &Packed, dest: &Path, c: &CancelToken, p: &dyn Progress, keys: &mut Keys<'_>) -> Result<PathBuf> {
    let opened = keys.open(&packed.name(), |password| open(packed, password));
    let reader = opened.map_err(|fault| packed.explain(fault))?;
    let mut plan = Plan::new(dest);
    for entry in reader.entries() {
        plan.add(&entry.name, entry.kind, entry.size, (entry.number, entry.modified))?;
    }
    check_amount(plan.bytes, packed.size())?;

    let staging = Staging::new(dest)?;
    staging.check_space(plan.bytes)?;
    let meter = Meter::new(&staging, c, p, Step::Unpacking, plan.bytes);
    for folder in &plan.folders {
        c.check()?;
        staging.create_folder(folder)?;
    }
    let mut out = Output::new(&staging, meter, plan.files, packed.size());
    reader.contents(&mut out)?;
    out.finish()?;
    staging.commit()
}

fn open<'a>(packed: &'a Packed, password: Option<&Password>) -> Result<Box<dyn Reader + 'a>, Fault> {
    let mut start = vec![];
    let read = packed.whole().take(8).read_to_end(&mut start);
    read.map_err(|e| packed.failed(e))?;
    let reader = match kind_of(&start) {
        Kind::Zip => unzip::open(packed, password)?,
        Kind::Seven => seven::open(packed, password)?,
        Kind::Rar => rar::open(packed, password)?,
        Kind::Lha => lha::open(packed)?,
    };
    if reader.entries().len() > MAX_ENTRIES {
        return Err(unsafe_archive(format!("{} entries", reader.entries().len())).into());
    }
    Ok(reader)
}

#[derive(PartialEq, Eq)]
enum Kind {
    Zip,
    Seven,
    Rar,
    Lha,
}

/// By the first bytes. What is nothing else is a zip: those may begin with anything.
fn kind_of(start: &[u8]) -> Kind {
    if !oc_inspect::is_other_archive(start) {
        Kind::Zip
    } else if start.starts_with(b"7z") {
        Kind::Seven
    } else if start.starts_with(b"Rar!") {
        Kind::Rar
    } else {
        Kind::Lha
    }
}

/// The bytes that an archive says it unpacks to. `listed` is what a zip has told already. When even the list is locked, only
/// the size of the archive is known; the rest shows before anything is written.
pub(crate) fn unpacked_size(archive: &Path, listed: u64) -> Result<u64> {
    let packed = Packed::find(archive, &CancelToken::default())?;
    if packed.files().len() == 1 && starts_as_zip(&packed)? {
        return Ok(listed);
    }
    match open(&packed, None) {
        Ok(reader) => Ok(total(reader.entries())),
        Err(Fault::Locked { unpacked }) => Ok(unpacked.unwrap_or(packed.size())),
        Err(fault) => Err(packed.explain(fault)),
    }
}

pub(crate) fn total(entries: &[Entry]) -> u64 {
    entries.iter().fold(0, |sum, entry| entry.size.saturating_add(sum))
}

/// None when they cannot be read, or not without a password.
pub(crate) fn names(archive: &Path) -> Option<Vec<String>> {
    let packed = Packed::find(archive, &CancelToken::default()).ok()?;
    let reader = open(&packed, None).ok()?;
    Some(reader.entries().iter().map(|e| e.name.clone()).collect())
}

pub(crate) fn is_zip(archive: &Path) -> Result<bool> {
    starts_as_zip(&Packed::find(archive, &CancelToken::default())?)
}

fn starts_as_zip(packed: &Packed) -> Result<bool> {
    let mut start = vec![];
    let read = packed.whole().take(8).read_to_end(&mut start);
    read.map_err(|e| packed.failed(e))?;
    Ok(kind_of(&start) == Kind::Zip)
}

/// The largest table of earlier content that a reader may keep: half of this Mac's memory.
pub(crate) fn memory_limit() -> u64 {
    // SAFETY: `sysconf` only takes and returns numbers.
    let (pages, size) = unsafe { (libc::sysconf(libc::_SC_PHYS_PAGES), libc::sysconf(libc::_SC_PAGESIZE)) };
    let bytes = u64::try_from(pages).unwrap_or(0) * u64::try_from(size).unwrap_or(0);
    (bytes / 2).max(1 << 30)
}

/// When a person takes several parts of one archive at once, they mean the archive. One of each stays.
pub fn without_other_parts(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let is_new = |path: &PathBuf| match oc_inspect::archive_parts(path) {
        Ok(Some(parts)) if !parts.is_cut && rar::is_whole(path) => true,
        Ok(Some(parts)) => seen.insert(parts.files),
        // What is wrong with it shows when it is opened.
        _ => true,
    };
    let mut paths = paths;
    paths.retain(is_new);
    paths
}

fn only_archive(folder: &Path) -> Result<Option<PathBuf>> {
    let is_archive = |path: &Path| {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        has_extension(path, &ENDINGS) || oc_inspect::is_archive_part(name)
    };
    let files = walk(folder, MAX_NESTED, |_| true)?;
    if files.is_empty() || !files.iter().all(|file| is_archive(file)) {
        return Ok(None);
    }
    Ok(match without_other_parts(files).as_slice() {
        [only] => only.strip_prefix(folder).ok().map(Path::to_path_buf),
        _ => None,
    })
}
