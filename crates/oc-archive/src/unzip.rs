//! Zips, in one file or cut through.

use crate::letters::{self, CodePage};
use crate::output::{Entry, Output, from_clock, from_unix, from_windows, pour};
use crate::packed::{Packed, Source};
use crate::password::{Fault, Password};
use crate::plan::{Kind, MAX_ENTRIES, is_special, unsafe_archive};
use crate::unpack::{Reader, total};
use oc_model::*;
use std::io::{BufReader, Read, Seek, SeekFrom, sink};
use std::path::Path;
use std::time::SystemTime;
use zeroize::Zeroizing;
use zip::ZipReadOptions;
use zip::extra_fields::ExtraField;
use zip::read::ZipFileEntry;
use zip::result::ZipError;
use zip::unstable::read::ZipIterable;

struct Unzip<'a> {
    packed: &'a Packed,
    entries: Vec<Entry>,
    /// The same in the words of the zip crate.
    found: Vec<ZipFileEntry<'static>>,
    password: Option<Zeroizing<Vec<u8>>>,
}

pub(crate) fn open<'a>(packed: &'a Packed, password: Option<&Password>) -> Result<Box<dyn Reader + 'a>, Fault> {
    let mut found = list(packed)?;
    let unmarked: Vec<&[u8]> = found
        .iter()
        .map(|e| e.name_raw())
        .filter(|name| str::from_utf8(name).is_err())
        .collect();
    let page = letters::guess(&unmarked);
    let entries = found.iter().enumerate().map(|(number, e)| entry(number, e, page));
    let entries = entries.collect::<Result<Vec<_>>>()?;
    let locked = found.iter().enumerate().filter(|(_, e)| e.encrypted());
    let easiest = locked
        .min_by_key(|(_, e)| (e.size() == 0, e.compressed_size()))
        .map(|(at, _)| at);
    let password = password.map(|p| Zeroizing::new(p.text().as_bytes().to_vec()));
    if let Some(at) = easiest {
        let Some(password) = &password else {
            return Err(Fault::Locked {
                unpacked: Some(total(&entries)),
            });
        };
        check_password(packed, found.swap_remove(at), password)?;
        // It cannot be copied, and is used up.
        found = list(packed)?;
    }
    Ok(Box::new(Unzip {
        packed,
        entries,
        found,
        password,
    }))
}

fn list(packed: &Packed) -> Result<Vec<ZipFileEntry<'static>>, Fault> {
    // An iterator, because `ZipArchive` silently keeps only one of two entries with the same name.
    let archive = ZipIterable::try_new(BufReader::new(packed.whole()), Default::default());
    let mut archive = archive.map_err(|e| match e {
        ZipError::InvalidArchive(_) if is_split(packed) => packed.unsupported("a zip of several disks").into(),
        // The list is at the end.
        ZipError::InvalidArchive(_) => Fault::CutOff(packed.unreadable(e)),
        e => fault(packed, e),
    })?;
    if archive.len() > MAX_ENTRIES {
        return Err(unsafe_archive(format!("{} entries", archive.len())).into());
    }
    let entries = archive.files().map_err(|e| fault(packed, e))?;
    entries.map(|entry| entry.map_err(|e| fault(packed, e))).collect()
}

/// Whether it is the last of `Game.z01`, `Game.z02`, `Game.zip`, in which every file is counted from its own part.
fn is_split(packed: &Packed) -> bool {
    /// The end mark, with the longest comment behind it.
    const LONGEST: u64 = 22 + 0xffff;
    let mut source = packed.whole();
    let mut end = vec![];
    let start = packed.size().saturating_sub(LONGEST);
    if source
        .seek(SeekFrom::Start(start))
        .and_then(|_| source.read_to_end(&mut end))
        .is_err()
    {
        return false;
    }
    let mark = end.windows(6).rfind(|bytes| bytes.starts_with(b"PK\x05\x06"));
    mark.is_some_and(|bytes| bytes[4..] != [0, 0])
}

/// Two bytes at the start of a file tell most wrong passwords, and its checksum the others.
fn check_password(packed: &Packed, easiest: ZipFileEntry<'static>, password: &[u8]) -> Result<(), Fault> {
    let mut source = BufReader::new(packed.whole());
    let options = ZipReadOptions::new().password(Some(password));
    let content = easiest.with_reader(&mut source, options);
    let mut content = content.map_err(|e| fault(packed, e))?;
    pour(&mut content, &mut sink()).map_err(|e| match packed.failed(e) {
        e if e.code == Code::ArchiveUnreadable => Fault::Locked { unpacked: None },
        e => e.into(),
    })
}

impl Reader for Unzip<'_> {
    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn contents(self: Box<Self>, out: &mut Output<'_>) -> Result<()> {
        let mut source = BufReader::new(self.packed.whole());
        for (number, entry) in self.found.into_iter().enumerate() {
            if !out.wants(number) {
                continue;
            }
            let options = ZipReadOptions::new().password(self.password.as_ref().map(|p| p.as_slice()));
            let content = entry.with_reader(&mut source, options);
            let mut content = content.map_err(|e| self.packed.explain(fault(self.packed, e)))?;
            if content.extra_data().is_some_and(|extra| names_link(&extra)) {
                return Err(unsafe_archive(format!("{:?} is a link", self.entries[number].name)));
            }
            if let Some(date) = exact_date(content.extra_data_fields()) {
                out.set_date(number, date);
            }
            out.file(number, |to| pour(&mut content, to).map_err(|e| self.packed.failed(e)))?;
        }
        Ok(())
    }
}

/// Names and contents of the files of at most `largest` bytes whose name is `wanted`.
pub(crate) fn small_files(zip: &Path, wanted: impl Fn(&str) -> bool, largest: u64) -> Result<Vec<(String, Vec<u8>)>> {
    /// More than one or two copies of such a file no game has.
    const MOST: usize = 20;
    let packed = Packed::find(zip, &CancelToken::default())?;
    let explain = |fault| packed.explain(fault);
    let named = |e: &ZipFileEntry<'_>| e.name().map(|n| n.into_owned()).unwrap_or_default();
    let found = list(&packed).map_err(explain)?.into_iter();
    let found = found.filter(|e| wanted(&named(e)) && !e.encrypted() && e.size() <= largest);
    let mut source: BufReader<Source> = BufReader::new(packed.whole());
    let mut contents = vec![];
    for entry in found.take(MOST) {
        let name = named(&entry);
        let mut data = vec![];
        let content = entry.with_reader(&mut source, ZipReadOptions::new());
        let content = content.map_err(|e| explain(fault(&packed, e)))?;
        content
            .take(largest)
            .read_to_end(&mut data)
            .map_err(|e| packed.failed(e))?;
        contents.push((name, data));
    }
    Ok(contents)
}

fn fault(packed: &Packed, e: ZipError) -> Fault {
    match e {
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) | ZipError::InvalidPassword => {
            Fault::Locked { unpacked: None }
        }
        ZipError::UnsupportedArchive(_) | ZipError::CompressionMethodNotSupported(_) => packed.unsupported(e).into(),
        ZipError::Io(e) => packed.failed(e).into(),
        e => packed.unreadable(e).into(),
    }
}

fn entry(number: usize, entry: &ZipFileEntry<'static>, page: Option<CodePage>) -> Result<Entry> {
    let guessed = page.filter(|_| str::from_utf8(entry.name_raw()).is_err());
    let name = match guessed.and_then(|page| page.decode(entry.name_raw())) {
        Some(name) => name,
        None => entry
            .name()
            .map_err(|e| unsafe_archive(format!("a name cannot be read: {e}")))?
            .into_owned(),
    };
    let kind = entry_kind(entry, &name).ok_or_else(|| unsafe_archive(format!("{name:?} is a link or a device")))?;
    Ok(Entry {
        number,
        name,
        kind,
        size: entry.size(),
        modified: date(entry),
    })
}

/// Many zips have a second date, which counts from Greenwich.
fn exact_date<'a>(fields: impl Iterator<Item = &'a ExtraField>) -> Option<SystemTime> {
    let mut dates = fields.filter_map(|field| match field {
        ExtraField::ExtendedTimestamp(times) => from_unix(times.mod_time()?.into()),
        ExtraField::Ntfs(times) => from_windows(times.mtime()),
        _ => None,
    });
    dates.next()
}

fn date(entry: &ZipFileEntry<'_>) -> Option<SystemTime> {
    let d = entry.last_modified()?;
    let [month, day, hour, minute, second] = [d.month(), d.day(), d.hour(), d.minute(), d.second()].map(i32::from);
    from_clock([d.year().into(), month, day, hour, minute, second])
}

/// None for what is neither a file nor a folder.
fn entry_kind(entry: &ZipFileEntry<'_>, name: &str) -> Option<Kind> {
    const TYPE: u32 = 0o170000;
    const FOLDER: u32 = 0o040000;
    const DOS_FOLDER: u32 = 0x10;
    let attributes = entry.external_attributes();
    let mode = attributes >> 16;
    if is_special(mode) {
        return None;
    }
    let marked = attributes & DOS_FOLDER != 0 && entry.size() == 0;
    Some(if mode & TYPE == FOLDER || name.ends_with(['/', '\\']) || marked {
        Kind::Folder
    } else {
        Kind::File
    })
}

/// The two Unix extra fields can carry the target of a hard or symbolic link after their fixed part.
fn names_link(mut extra: &[u8]) -> bool {
    while let [a, b, c, d, rest @ ..] = extra {
        let id = u16::from_le_bytes([*a, *b]);
        let length = usize::from(u16::from_le_bytes([*c, *d]));
        if (id == 0x000d && length > 12) || (id == 0x756e && length > 14) {
            return true;
        }
        extra = rest.get(length..).unwrap_or_default();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_targets_are_found_in_unix_fields() {
        let field =
            |id: u16, length: u16| [&id.to_le_bytes()[..], &length.to_le_bytes(), &vec![0; length.into()]].concat();
        assert!(!names_link(&[]));
        assert!(!names_link(
            &[&field(0x5455, 5)[..], &field(0x000d, 12), &field(0x756e, 14)].concat()
        ));
        assert!(names_link(&[&field(0x5455, 5)[..], &field(0x000d, 13)].concat()));
        assert!(names_link(&field(0x756e, 20)));
        assert!(names_link(&[0x0d, 0, 200, 0, 1]), "cut off");
    }
}
