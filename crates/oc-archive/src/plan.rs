//! What an archive may create, and how much: names and sizes are checked before anything is written.

use crate::is_mac_clutter;
use oc_model::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(crate) const MAX_ENTRIES: usize = 200_000;
const MAX_BYTES: u64 = 100_000_000_000;
/// Unpacked bytes for each byte of the archive, once more than `RATIO_FROM` bytes have been written.
const MAX_RATIO: u64 = 100;
const RATIO_FROM: u64 = 1_000_000_000;
/// macOS allows paths of 1024 bytes.
const PATH_LIMIT: usize = 1000;
/// In UTF-16 units, as both Windows and APFS count.
const NAME_LIMIT: usize = 255;

/// `packed` is the size of the archive.
pub(crate) fn check_amount(unpacked: u64, packed: u64) -> Result<()> {
    if unpacked > MAX_BYTES || (unpacked > RATIO_FROM && unpacked / MAX_RATIO > packed) {
        return Err(unsafe_archive(format!("{unpacked} bytes from {packed}")));
    }
    Ok(())
}

pub(crate) fn unsafe_archive(why: String) -> OcError {
    OcError::new(Code::UnsafeArchive, why)
}

/// Everything that will be created. Complete before anything is written, so an archive with one bad name writes nothing.
pub(crate) struct Plan<E> {
    path_limit: usize,
    /// Parents before children.
    pub folders: Vec<PathBuf>,
    /// With what the reader of the archive needs to find each again.
    pub files: Vec<(E, PathBuf)>,
    /// What the archive says the files come to.
    pub bytes: u64,
    /// Paths as Windows compares them.
    taken: HashMap<String, Taken>,
}

enum Taken {
    /// With the spelling that was seen first.
    Folder(PathBuf),
    File,
}

impl<E> Plan<E> {
    pub fn new(dest: &Path) -> Self {
        Self {
            path_limit: PATH_LIMIT.saturating_sub(dest.as_os_str().len()),
            folders: vec![],
            files: vec![],
            bytes: 0,
            taken: HashMap::new(),
        }
    }

    /// `size` is what the archive claims.
    pub fn add(&mut self, name: &str, kind: Kind, size: u64, entry: E) -> Result<()> {
        let refuse = |why: &str| unsafe_archive(format!("{name:?}: {why}"));
        let parts = split_name(name).map_err(refuse)?;
        let Some((last, above)) = parts.split_last() else {
            return if kind == Kind::Folder {
                Ok(())
            } else {
                Err(refuse("it has no name"))
            };
        };
        if parts.iter().any(|part| is_mac_clutter(part)) {
            return Ok(());
        }
        if name.len() > self.path_limit {
            return Err(refuse("it is too long"));
        }

        let mut key = String::new();
        let mut path = PathBuf::new();
        for part in above {
            self.enter(&mut key, &mut path, part).map_err(refuse)?;
        }
        match kind {
            Kind::Folder => self.enter(&mut key, &mut path, last).map_err(refuse)?,
            Kind::File => {
                extend_key(&mut key, last);
                if self.taken.insert(key, Taken::File).is_some() {
                    return Err(refuse("another entry has the same name"));
                }
                self.bytes = self.bytes.saturating_add(size);
                self.files.push((entry, path.join(last)));
            }
        }
        if self.folders.len() > MAX_ENTRIES {
            return Err(refuse("too many folders"));
        }
        Ok(())
    }

    /// Goes into a folder. "Data" and "data" are one folder, as on Windows, and keep the first spelling.
    fn enter(&mut self, key: &mut String, path: &mut PathBuf, part: &str) -> Result<(), &'static str> {
        extend_key(key, part);
        match self.taken.get(key) {
            Some(Taken::Folder(known)) => path.clone_from(known),
            Some(Taken::File) => return Err("a file has the name of its folder"),
            None => {
                path.push(part);
                self.taken.insert(key.clone(), Taken::Folder(path.clone()));
                self.folders.push(path.clone());
            }
        }
        Ok(())
    }
}

/// Windows ignores case, and dots and spaces at the end. What the disk regards as equal beyond that, such as two ways to
/// write "é", shows when the file is created.
fn extend_key(key: &mut String, part: &str) {
    key.push('/');
    key.push_str(&trimmed(part).to_lowercase());
}

fn trimmed(part: &str) -> &str {
    part.trim_end_matches([' ', '.'])
}

/// The parts of a name that stays inside its folder and is an ordinary file name on Windows.
fn split_name(name: &str) -> Result<Vec<&str>, &'static str> {
    const SEPARATORS: [char; 2] = ['/', '\\'];
    if name.starts_with(SEPARATORS) {
        return Err("the path is absolute");
    }
    let mut parts = vec![];
    for part in name.split(SEPARATORS) {
        if part.is_empty() || part == "." {
            continue;
        }
        if trimmed(part).is_empty() {
            return Err("it leads to a parent folder");
        }
        if part.contains(':') {
            return Err("it names a drive or a second data stream");
        }
        if part.chars().any(char::is_control) && !is_mac_clutter(part) {
            return Err("it contains control characters");
        }
        if is_device(part) {
            return Err("it is the name of a Windows device");
        }
        if part.encode_utf16().count() > NAME_LIMIT {
            return Err("it is too long");
        }
        parts.push(part);
    }
    Ok(parts)
}

/// `NUL`, `com1.txt`: Windows programs that open such a file reach a device instead.
fn is_device(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or(part).trim_end().to_ascii_uppercase();
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) {
        return true;
    }
    let number = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    number.is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Folder,
}

/// By the Unix mode that an archive notes, whether it is a link, a device or a socket. Windows keeps other things in these
/// bits, but nothing that reaches the ones for them.
pub(crate) fn is_special(mode: u32) -> bool {
    matches!(mode & 0o170000, 0o120000 | 0o020000 | 0o060000 | 0o010000 | 0o140000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_split_like_windows_does() {
        assert_eq!(split_name("a/b\\c.txt"), Ok(vec!["a", "b", "c.txt"]));
        assert_eq!(split_name("./a//b/"), Ok(vec!["a", "b"]));
        assert_eq!(split_name("./"), Ok(vec![]));
        assert_eq!(split_name("a..b/...c"), Ok(vec!["a..b", "...c"]));
        assert_eq!(split_name("common/console.exe"), Ok(vec!["common", "console.exe"]));
        for bad in [
            "../a",
            "a/../b",
            "a\\..\\b",
            "a/.. /b",
            "a/.../b",
            "a/. ./b",
            "a/ /b",
            "/a",
            "\\a",
            "//server/a",
            "\\\\?\\C:\\a",
            "C:\\a",
            "c:a",
            "a:b",
            "a/b:c",
            "a\0b",
            "a\nb",
            "NUL",
            "a/con.txt",
            "aux .h",
            "COM1",
            "lpt9.log",
            "com¹",
            "CONIN$",
        ] {
            assert!(split_name(bad).is_err(), "{bad:?}");
        }
        assert!(split_name(&"x".repeat(256)).is_err());
        assert!(split_name(&"漢".repeat(255)).is_ok());
        assert!(split_name(&"🎮".repeat(128)).is_err());
    }

    #[test]
    fn amounts_count_what_is_written() {
        const GB: u64 = 1_000_000_000;
        assert!(check_amount(GB, 1).is_ok());
        assert!(check_amount(GB + 1, GB / 100).is_ok());
        assert!(check_amount(GB + 100, GB / 100).is_err());
        assert!(check_amount(100 * GB, GB).is_ok());
        assert!(check_amount(100 * GB + 1, 100 * GB).is_err());
    }
}
