//! Translation between Mac paths and what the programs of a bottle see.

use crate::links::FONTS;
use oc_bottles::{
    USER_FOLDERS,
    safe_fs::{self, real_path},
};
use oc_model::*;
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

/// A drive letter besides `C:`. `D:` is the source folder during an install.
pub(crate) struct Drive {
    pub letter: char,
    pub path: PathBuf,
    pub writable: bool,
}

/// The folders this bottle shares, with real paths. One that is missing or has become a link is left out.
pub(crate) fn drives(b: &BottleFile, l: &Layout) -> Vec<Drive> {
    let steam = (b.kind == BottleKind::Steam).then(|| ('G', real_folder(&l.steam), true));
    // These were real paths when they were shared. A program that may write further up can have put a link in one since.
    let shared = |path: &Path| (!path.ancestors().any(Path::is_symlink)).then(|| real_folder(path))?;
    let folders = b
        .folders
        .iter()
        .map(|f| (f.letter.to_ascii_uppercase(), shared(&f.path), f.writable));
    let mut drives: Vec<Drive> = Vec::new();
    for (letter, path, writable) in steam.into_iter().chain(folders) {
        if !('D'..FONTS.0).contains(&letter) || drives.iter().any(|d| d.letter == letter) {
            tracing::warn!(%letter, "this drive letter cannot be used for a folder");
        } else if let Some(path) = path {
            drives.push(Drive { letter, path, writable });
        } else {
            tracing::warn!(%letter, "a shared folder is not there and is left out");
        }
    }
    drives
}

/// The real path of a folder that is not a link itself.
pub(crate) fn real_folder(path: &Path) -> Option<PathBuf> {
    fs::symlink_metadata(path)
        .ok()?
        .is_dir()
        .then(|| fs::canonicalize(path).ok())?
}

/// The same places without links in their paths. Inside the sandbox a path through a link outside the bottle is refused, even
/// when it leads to something allowed, and our own code opens nothing through links.
pub(crate) fn real_layout(l: &Layout) -> Layout {
    Layout {
        support: real_path(&l.support),
        files: real_path(&l.files),
        launchers: l.launchers.clone(),
        // The folder itself becomes a drive: when it is a link, it has to be seen and left out.
        steam: match (l.steam.parent(), l.steam.file_name()) {
            (Some(parent), Some(name)) => real_path(parent).join(name),
            _ => l.steam.clone(),
        },
        home: l.home.clone(),
    }
}

/// Every place a program sees: its Windows name in parts, and the Mac folder.
fn places(b: &BottleFile, l: &Layout, tree: u32) -> Vec<(Vec<String>, PathBuf)> {
    let files = l.program_files(&b.files_folder);
    let user = USER_FOLDERS.map(|name| (["C:", "users", "user", name].map(String::from).into(), files.join(name)));
    let shared = drives(b, l)
        .into_iter()
        .map(|d| (vec![format!("{}:", d.letter)], d.path));
    let mut all = vec![(vec!["C:".to_owned()], l.tree(b.id, tree).join("drive_c"))];
    all.extend(user);
    all.extend(shared);
    all
}

/// The Mac path of an absolute Windows path, existing or not. None when it lies on no drive of the bottle or a link stands in
/// the way: programs control what links there are in a tree, so they are never followed.
pub fn to_mac(b: &BottleFile, l: &Layout, tree: u32, windows: &str) -> Option<PathBuf> {
    let exact = windows.strip_prefix(r"\\?\");
    let windows = exact.unwrap_or(windows);
    let mut parts: Vec<&str> = Vec::new();
    for (i, part) in windows.split(['\\', '/']).enumerate() {
        match part {
            drive if i == 0 => {
                let bytes = drive.as_bytes();
                (bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':').then(|| parts.push(drive))?;
            }
            "" | "." => {}
            ".." => parts.truncate(parts.len().saturating_sub(1).max(1)),
            // Windows drops dots and spaces at the end of a name.
            name if exact.is_none() => parts.extend(Some(name.trim_end_matches(['.', ' '])).filter(|n| !n.is_empty())),
            name => parts.push(name),
        }
    }
    let starts = |place: &[String]| place.len() <= parts.len() && place.iter().zip(&parts).all(|(a, b)| same(a, b));
    let (place, mut path) = places(b, l, tree)
        .into_iter()
        .filter(|(place, _)| starts(place))
        .max_by_key(|(place, _)| place.len())?;
    for part in &parts[place.len()..] {
        path = below(&path, part)?;
    }
    Some(path)
}

/// Every copy of `dll` that a program could load, with Mac paths: beside it, in Windows' folder for its kind, and side by
/// side in WinSxS, where installers put Visual C++ 2005 and 2008. `program` is its Windows path; without one, only Windows'
/// folders count. The engine's stand-ins are among them: [`crate::is_builtin`] tells them apart.
pub fn find_dll(b: &BottleFile, l: &Layout, tree: u32, program: &str, arch: Arch, dll: &str) -> Vec<PathBuf> {
    const SIDE_BY_SIDE: &str = r"C:\windows\winsxs";
    let (system, kind) = match arch {
        Arch::X86 => (r"C:\windows\syswow64", "x86_"),
        Arch::X64 => (r"C:\windows\system32", "amd64_"),
        Arch::Arm64 => (r"C:\windows\system32", "arm64_"),
    };
    let packages = to_mac(b, l, tree, SIDE_BY_SIDE)
        .filter(|folder| safe_fs::exists(folder))
        .map(|folder| safe_fs::list(&folder))
        .transpose()
        .unwrap_or_else(|e| {
            tracing::warn!("WinSxS cannot be read: {e}");
            None
        });
    let is_ours = |name: &str| {
        name.get(..kind.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(kind))
    };
    let side_by_side = packages
        .into_iter()
        .flatten()
        .filter(|(name, _)| is_ours(name))
        .map(|(name, _)| format!(r"{SIDE_BY_SIDE}\{name}"));
    let beside = program.rsplit_once('\\').map(|(folder, _)| folder.to_owned());
    beside
        .into_iter()
        .chain([system.to_owned()])
        .chain(side_by_side)
        .filter_map(|folder| to_mac(b, l, tree, &format!(r"{folder}\{dll}")))
        .filter(|file| safe_fs::exists(file))
        .collect()
}

/// `folder/name`, with the spelling the folder has. None for a link.
fn below(folder: &Path, name: &str) -> Option<PathBuf> {
    let mut path = folder.join(name);
    if fs::symlink_metadata(&path).is_err() {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        if let Some(found) = entries.into_iter().find(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| same(n, name) || is_short_for(name, n))
        }) {
            path = found.path();
        }
    }
    let link = fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink());
    (!link).then_some(path)
}

/// Old installers write `C:\PROG~FBU\Game`. The engine makes these names from the long ones, in this way.
fn is_short_for(short: &str, long: &str) -> bool {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ012345";
    if !short.contains('~') {
        return false;
    }
    let units: Vec<u16> = long.encode_utf16().collect();
    let lower = |unit: u16| match char::from_u32(unit.into()).map(char::to_lowercase) {
        Some(mut small) if small.len() == 1 => small.next().map_or(unit, |c| c as u16),
        _ => unit,
    };
    let hash = (0..units.len()).fold(0xbeef_u16, |hash, i| {
        let next = units.get(i + 1).map_or(0, |&u| lower(u) << 8);
        (hash << 3) ^ (hash >> 5) ^ lower(units[i]) ^ next
    });
    let dot = long.rfind('.').filter(|&at| at > 0 && at + 1 < long.len());
    let (stem, extension) = dot.map_or((long, None), |at| (&long[..at], Some(&long[at + 1..])));
    let plain = |text: &str, most: usize| -> String {
        let odd = |c: char| !c.is_ascii_graphic() || "*?<>|\"+=,;[]".contains(c);
        let kept = text.chars().filter(|&c| c != '.').take(most);
        kept.map(|c| if odd(c) { '_' } else { c }).collect()
    };
    let mut name = format!("{:~<5}", plain(stem, 4));
    name.extend([10, 5, 0].map(|shift| char::from(DIGITS[usize::from(hash >> shift & 31)])));
    if let Some(extension) = extension {
        name.push('.');
        name.push_str(&plain(extension, 3));
    }
    same(&name, short)
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase()
}

/// The Windows path of a file. None: the program cannot see it, or Windows has no way to write its name.
pub fn to_windows(b: &BottleFile, l: &Layout, tree: u32, mac: &Path) -> Option<String> {
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let mac = real(mac);
    let (place, rest) = places(b, l, tree)
        .into_iter()
        .filter_map(|(place, root)| Some((place, mac.strip_prefix(real(&root)).ok()?.to_owned())))
        .min_by_key(|(_, rest)| rest.as_os_str().len())?;
    if rest.file_name().and_then(OsStr::to_str).is_some_and(is_device) {
        return None;
    }
    let mut windows = place.join("\\");
    for part in rest.components() {
        let part = part.as_os_str().to_str()?;
        let odd = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
        if part == ".." || part.ends_with(['.', ' ']) || part.contains(odd) {
            return None;
        }
        windows.push('\\');
        windows.push_str(part);
    }
    if windows.len() == 2 {
        windows.push('\\');
    }
    Some(windows)
}

/// To Windows, `nul.txt` in any folder is a device and not a file.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_ascii_uppercase();
    match stem.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" => true,
        port => {
            let number = port.strip_prefix("COM").or_else(|| port.strip_prefix("LPT"));
            matches!(number.map(str::as_bytes), Some([b'1'..=b'9']))
        }
    }
}

#[cfg(test)]
mod tests;
