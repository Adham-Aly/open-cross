//! Folders, mounted discs and disc images.

use crate::{
    error,
    source::{Source, find},
    title,
};
use oc_model::{
    Code, FileKind, Inspection, InstallerFamily, OcError, Result,
    bytes::{u32_at, utf16, western},
};
use rustix::fs::{StatVfsMountFlags, statvfs};
use std::{
    collections::BTreeMap,
    fs::{self, FileType},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const MAX_ENTRIES: usize = 20_000;
/// Files counted for the size of a folder. Beyond it the size is a lower limit.
const MAX_COUNTED: usize = 200_000;
const MAX_AUTORUN: u64 = 64 << 10;
const SECTOR: u64 = 2048;
/// The first sixteen sectors of every disc are free for other uses.
const DESCRIPTORS: u64 = 16 * SECTOR;

/// Regular files in a folder by lower-case name. Links are left out: what they point to is not beside the program.
pub(crate) fn files(folder: &Path) -> BTreeMap<String, PathBuf> {
    inside(folder, FileType::is_file)
}

/// Folders in a folder, in the same way.
pub(crate) fn folders(folder: &Path) -> BTreeMap<String, PathBuf> {
    inside(folder, FileType::is_dir)
}

fn inside(folder: &Path, wanted: fn(&FileType) -> bool) -> BTreeMap<String, PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().take(MAX_ENTRIES).flatten();
    entries
        .filter(|e| e.file_type().is_ok_and(|t| wanted(&t)))
        .filter_map(|e| Some((e.file_name().to_str()?.to_lowercase(), e.path())))
        .collect()
}

pub(crate) fn inspect(path: &Path) -> Result<Inspection> {
    // Asked first so that a folder macOS keeps closed is an error, not an empty one.
    fs::read_dir(path).map_err(|e| error::cannot_open(path, e))?;
    let files = files(path);
    let autorun = files
        .get("autorun.inf")
        .map(|file| Autorun::read(file))
        .unwrap_or_default();
    let start = autorun.start(path).or_else(|| from_root(&files));
    let is_copy = files.contains_key("autorun.inf") && !is_installed(&files, start.as_deref());
    let (kind, title) = if is_copy || is_mounted_disc(path) {
        let label = title::useful(&autorun.label);
        // A generic start file takes the name of the folder it lies in.
        let title = label.or_else(|| Some(crate::inspect(start.as_ref()?).ok()?.title));
        (
            FileKind::Disc { start },
            title.unwrap_or_else(|| title::from_folder(path)),
        )
    } else {
        let label = title::useful(&autorun.label);
        (FileKind::Folder, label.unwrap_or_else(|| title::from_folder(path)))
    };
    Ok(Inspection {
        path: path.into(),
        kind,
        title,
        size: size(path),
        companions: Vec::new(),
        icon_png: None,
    })
}

/// Old games keep the `autorun.inf` of their disc after they were installed. Then a program lies there, and no installer
/// that still has something to install. What a disc starts from a folder inside it is most often that installer.
fn is_installed(files: &BTreeMap<String, PathBuf>, start: Option<&Path>) -> bool {
    if start.is_some_and(|start| !files.values().any(|file| file == start)) {
        return false;
    }
    let mut has_program = false;
    for (name, path) in files
        .iter()
        .filter(|(name, _)| name.ends_with(".exe") || name.ends_with(".msi"))
    {
        let Ok(found) = crate::inspect(path) else { continue };
        match found.kind {
            FileKind::Installer { family, .. } => {
                let is_certain = family.is_some_and(InstallerFamily::can_be_silent);
                if is_certain || crate::brings_packages(&found) {
                    return false;
                }
            }
            _ => has_program |= start != Some(path) && !name.starts_with("auto"),
        }
    }
    has_program
}

/// Read-only and on another disk than the folder around it.
fn is_mounted_disc(path: &Path) -> bool {
    let (Ok(own), Some(Ok(parent))) = (fs::metadata(path), path.parent().map(fs::metadata)) else {
        return false;
    };
    own.dev() != parent.dev() && statvfs(path).is_ok_and(|disk| disk.f_flag.contains(StatVfsMountFlags::RDONLY))
}

fn from_root(files: &BTreeMap<String, PathBuf>) -> Option<PathBuf> {
    let known = ["setup.exe", "install.exe", "installer.exe", "autorun.exe", "setup.msi"];
    let mut programs = files
        .iter()
        .filter(|(name, _)| name.ends_with(".exe") || name.ends_with(".msi"));
    let only = match (programs.next(), programs.next()) {
        (Some((_, path)), None) => Some(path),
        _ => None,
    };
    known.iter().find_map(|name| files.get(*name)).or(only).cloned()
}

fn size(folder: &Path) -> u64 {
    let mut waiting = vec![folder.to_path_buf()];
    let mut counted = 0;
    let mut size = 0u64;
    while let Some(folder) = waiting.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            counted += 1;
            if counted > MAX_COUNTED {
                return size;
            }
            // Does not follow links.
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                waiting.push(entry.path());
            } else if meta.is_file() {
                size = size.saturating_add(meta.len());
            }
        }
    }
    size
}

#[derive(Default)]
struct Autorun {
    /// Commands in the order of the file. The first may name a web page and only the second a program.
    open: Vec<String>,
    label: String,
}

impl Autorun {
    fn read(file: &Path) -> Self {
        let mut data = Vec::new();
        let read = fs::File::open(file).and_then(|f| f.take(MAX_AUTORUN).read_to_end(&mut data));
        if read.is_err() {
            return Self::default();
        }
        let text = match data.as_slice() {
            [0xff, 0xfe, rest @ ..] => utf16(rest),
            [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
            _ => String::from_utf8(data).unwrap_or_else(|e| western(e.as_bytes())),
        };
        let mut found = Self::default();
        let mut inside = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                inside = line.eq_ignore_ascii_case("[autorun]");
            }
            let Some((key, value)) = line.split_once('=').filter(|_| inside) else {
                continue;
            };
            match key.trim().to_ascii_lowercase().as_str() {
                "open" | "shellexecute" => found.open.push(value.trim().into()),
                "label" if found.label.is_empty() => found.label = value.trim().into(),
                _ => {}
            }
        }
        found
    }

    /// The first named program that is a real file inside the disc.
    fn start(&self, disc: &Path) -> Option<PathBuf> {
        self.open.iter().take(16).find_map(|command| program(disc, command))
    }
}

fn program(disc: &Path, command: &str) -> Option<PathBuf> {
    let whole = match command.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => command,
    };
    let whole = match whole.as_bytes() {
        [letter, b':', ..] if letter.is_ascii_alphabetic() => &whole[2..],
        _ => whole,
    };
    // Without quotes a name may hold spaces and may be followed by arguments.
    let spaces = whole.char_indices().filter(|(_, c)| *c == ' ').map(|(at, _)| at);
    spaces
        .chain([whole.len()])
        .take(16)
        .find_map(|end| named(disc, &whole[..end]))
}

/// A program by its Windows path from `disc`, in any case and with or without `.exe`. Each step must be listed in the
/// folder before it and be no link, so the result is always inside the disc.
fn named(disc: &Path, path: &str) -> Option<PathBuf> {
    let mut parts: Vec<&str> = path.split(['\\', '/']).filter(|p| !matches!(*p, "" | ".")).collect();
    let file = parts.pop()?.to_lowercase();
    let mut folder = disc.to_path_buf();
    for part in parts {
        let entries = fs::read_dir(&folder).ok()?.take(MAX_ENTRIES).flatten();
        let mut folders = entries.filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
        folder = folders
            .find(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.to_lowercase() == part.to_lowercase())
            })?
            .path();
    }
    let files = files(&folder);
    let is_program = file.ends_with(".exe") || file.ends_with(".msi");
    files
        .get(&file)
        .filter(|_| is_program)
        .or_else(|| files.get(&format!("{file}.exe")))
        .cloned()
}

/// A disc image's title, or None when it holds neither of the two disc formats. What it starts is known once mounted.
pub(crate) fn image_title(source: &Source, path: &Path) -> Result<Option<String>> {
    // A few descriptors of 2048 bytes: ISO 9660 first, or UDF alone.
    let data = source.read(DESCRIPTORS, 16 * SECTOR as usize)?;
    if let Some(volume) = data.strip_prefix(b"\x01CD001") {
        let sectors = u32_at(volume, 80 - 6).map(u64::from).unwrap_or(0);
        // Some writers leave out the padding that they count.
        if sectors.saturating_sub(300) * SECTOR > source.len() || volume.len() < 100 {
            return Err(OcError::new(
                Code::DiscUnreadable,
                "the disc image is shorter than it says",
            ));
        }
        let label = String::from_utf8_lossy(&volume[40 - 6..72 - 6]).replace('_', " ");
        let title = title::from_stem(path).or_else(|| title::useful(&label));
        return Ok(Some(title.unwrap_or_else(|| title::from_path(path))));
    }
    let udf = data.starts_with(b"\0BEA01") && find(&data, b"NSR0").is_some();
    Ok(udf.then(|| title::from_path(path)))
}
