//! Files that must travel with a lone program or installer.

use crate::{
    folder, libraries, msi,
    source::{Source, find, in_utf16},
};
use oc_model::{FileKind, Inspection, InstallerFamily, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::{Path, PathBuf},
};

const MAX_PACKAGES: usize = 64;
/// How much of each end of a program is searched for the names of packages.
const WINDOW: usize = 4 << 20;

/// With the same stem as the program, but something of their own. A package counts only when the program names it.
const UNRELATED: [&str; 28] = [
    "exe",
    "msi",
    "com",
    "scr",
    "zip",
    "rar",
    "7z",
    "gz",
    "xz",
    "tar",
    "iso",
    "dmg",
    "img",
    "torrent",
    "crdownload",
    "download",
    "part",
    "partial",
    "asc",
    "sig",
    "sha1",
    "sha256",
    "sha512",
    "md5",
    "url",
    "webloc",
    "lnk",
    "inetloc",
];
/// Endings of `setup-1.bin` and the like.
const PARTS: [&str; 6] = ["bin", "cab", "dat", "hdr", "pak", "pck"];
/// What InstallShield's set-up program needs beside `data1.cab`.
const INSTALLSHIELD: [&str; 9] = [
    "layout.bin",
    "issetup.dll",
    "ikernel.ex_",
    "engine32.cab",
    "setup.inx",
    "setup.ins",
    "setup.ini",
    "os.dat",
    "lang.dat",
];

/// Whether an installer has something beside it to install.
pub fn brings_packages(i: &Inspection) -> bool {
    let is_package = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let has_package_ending = ["cab", "msi", "bin", "hdr"]
            .iter()
            .any(|e| name.ends_with(&format!(".{e}")));
        has_package_ending || is_installshield_3(&name)
    };
    matches!(i.kind, FileKind::Installer { .. }) && i.companions.iter().any(is_package)
}

fn is_installshield_3(name: &str) -> bool {
    name.starts_with("_setup.") || name == "_inst32i.ex_"
}

/// `cabinets` are the files an MSI names. In the order of their names.
pub(crate) fn find_all(path: &Path, kind: &FileKind, cabinets: &[String], source: &Source) -> Result<Vec<PathBuf>> {
    use InstallerFamily::{Burn, Inno, Msi, Nsis};
    let (Some(folder), Some(own)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
        return Ok(Vec::new());
    };
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let folders = folder::folders(folder);
    let mut files = folder::files(folder);
    files.remove(&own.to_lowercase());
    let stem = Path::new(own)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(own)
        .to_lowercase();

    let (is_installer, family, pe) = match kind {
        FileKind::Program(pe) => (false, None, Some(pe)),
        FileKind::Installer { family, pe } => (true, *family, pe.as_ref()),
        _ => return Ok(Vec::new()),
    };
    let mut found: BTreeSet<String> = files
        .keys()
        .filter(|name| shares_stem(name, &stem) || is_volume(name, &stem))
        .cloned()
        .collect();
    found.extend(present(&files, cabinets));
    if is_installer && family != Some(Msi) {
        let installshield = files.contains_key("data1.cab") || files.contains_key("data1.hdr");
        found.extend(
            files
                .keys()
                .filter(|name| is_installer_part(name, installshield))
                .cloned(),
        );
    }
    // These carry everything inside. A library beside them comes from somewhere else, and Windows would load it.
    if !matches!(family, Some(Burn | Inno | Msi | Nsis)) {
        if is_installer {
            add_packages(&files, source, &mut found)?;
        }
        if let Some(pe) = pe {
            found.extend(libraries::own(&files, &pe.imports).names);
        }
    }
    if matches!(kind, FileKind::Program(_)) {
        add_game_folders(&files, &folders, &stem, &mut found);
    }
    let place = |name| files.get(name).or_else(|| folders.get(name)).cloned();
    Ok(found.iter().filter_map(place).collect())
}

/// Folders that two game engines give a name by which they clearly belong to this program.
fn add_game_folders(
    files: &BTreeMap<String, PathBuf>,
    folders: &BTreeMap<String, PathBuf>,
    stem: &str,
    found: &mut BTreeSet<String>,
) {
    let mut add = |names: &[&str]| {
        let there = |name: &&&str| files.contains_key(**name) || folders.contains_key(**name);
        found.extend(names.iter().filter(there).map(|name| name.to_string()));
    };
    let holds = |folder: &str, wanted: &[&str]| {
        let inside = folders
            .get(folder)
            .map(|path| folder::folders(path))
            .unwrap_or_default();
        wanted.iter().any(|name| inside.contains_key(*name))
    };
    let unity = format!("{stem}_data");
    if folders.contains_key(&unity) {
        // Unity loads the libraries by name, so they are not among the imports.
        add(&[&unity, "monobleedingedge", "d3d12", "gameassembly.dll", "baselib.dll"]);
    }
    if holds(stem, &["binaries", "content"]) {
        add(&[stem]);
        if holds("engine", &["binaries"]) {
            add(&["engine"]);
        }
    }
}

/// Those of these names that lie in the folder.
fn present(files: &BTreeMap<String, PathBuf>, names: &[String]) -> impl Iterator<Item = String> {
    names.iter().map(|n| n.to_lowercase()).filter(|n| files.contains_key(n))
}

fn shares_stem(name: &str, stem: &str) -> bool {
    let Some(rest) = name.strip_prefix(stem).filter(|_| !stem.is_empty()) else {
        return false;
    };
    let ending = rest.rsplit_once('.').map_or("", |(_, ending)| ending);
    match rest.chars().next() {
        Some('.') => !UNRELATED.contains(&ending),
        Some('-' | '_' | ' ') => PARTS.contains(&ending),
        _ => false,
    }
}

/// `game.part2.rar` beside the self-extractor `game.part1.exe`.
fn is_volume(name: &str, stem: &str) -> bool {
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let Some((archive, _)) = stem.rsplit_once(".part").filter(|(_, n)| number(n)) else {
        return false;
    };
    let rest = name.strip_prefix(archive).and_then(|rest| rest.strip_prefix(".part"));
    rest.and_then(|rest| rest.strip_suffix(".rar")).is_some_and(number)
}

fn is_installer_part(name: &str, installshield: bool) -> bool {
    let is = |start: &str, ending: &str| name.starts_with(start) && name.ends_with(ending);
    is("data", ".cab")
        || is("setup-", ".bin")
        || is_installshield_3(name)
        || installshield
            && (is("data", ".hdr")
                || is("_sys", ".cab")
                || is("_user", ".cab")
                || is("0x", ".ini")
                || INSTALLSHIELD.contains(&name))
}

/// `.msi` files whose name a starter program contains, itself or in its `setup.ini`, with their cabinets.
fn add_packages(files: &BTreeMap<String, PathBuf>, source: &Source, found: &mut BTreeSet<String>) -> Result<()> {
    let packages: Vec<&String> = files
        .keys()
        .filter(|name| name.ends_with(".msi"))
        .take(MAX_PACKAGES)
        .collect();
    if packages.is_empty() {
        return Ok(());
    }
    let mut texts = vec![
        source.read(0, WINDOW)?,
        source.read(source.len().saturating_sub(WINDOW as u64), WINDOW)?,
    ];
    if let Some(ini) = files.get("setup.ini").and_then(|path| File::open(path).ok()) {
        texts.push(Source::new(&ini)?.read(0, 64 << 10)?);
    }
    texts.iter_mut().for_each(|text| text.make_ascii_lowercase());
    for name in packages {
        let named = |text: &Vec<u8>| find(text, name.as_bytes()).is_some() || find(text, &in_utf16(name)).is_some();
        if !found.contains(name) && !texts.iter().any(named) {
            continue;
        }
        found.insert(name.clone());
        let Some(file) = files.get(name).and_then(|path| File::open(path).ok()) else {
            continue;
        };
        if let Ok(Some(package)) = msi::read(&Source::new(&file)?) {
            found.extend(present(files, &package.cabinets));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_stem() {
        for (name, stem, expected) in [
            ("setup-1.bin", "setup", true),
            ("setup.ini", "setup", true),
            ("setup.exe.config", "setup", true),
            ("game.pak", "game", true),
            ("setup-other.exe", "setup", false),
            ("setup.msi", "setup", false),
            ("setupper.dat", "setup", false),
            ("setup.zip", "setup", false),
            ("setup.exe.sha256", "setup", false),
            ("anything", "", false),
        ] {
            assert_eq!(shares_stem(name, stem), expected, "{name}");
        }
    }
}
