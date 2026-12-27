//! Which folder belongs to a program that a person picked inside it?

use crate::is_general_place;
use crate::names::{fits, has_extension, is_component, is_side_program, name_of, stem_of};
use oc_inspect::is_inner_folder;
use oc_model::*;
use std::path::{Path, PathBuf};

/// Beside `bin`, these say that the folder above is the program's.
const DATA_FOLDERS: [&str; 12] = [
    "data",
    "content",
    "assets",
    "resources",
    "res",
    "media",
    "lib",
    "config",
    "maps",
    "sounds",
    "paks",
    "engine",
];
/// How many things that belong to nobody make a folder one where such things are kept.
const STRANGERS: usize = 2;
/// Entries of a folder that are looked at.
const MOST: usize = 2000;

/// The folder that has to come along with the program. None when the program lies loose among other things: then the files
/// that are certainly its own have to do.
///
/// It is the folder the program is in, or, from `bin` or `Binaries/Win64`, the one around that. For a program fresh from its
/// maker's tools it is the folder of the project, if the program reads its data there. A folder counts as loose
/// when it is a general place such as Downloads, or when unrelated things are kept in it and it is not named after the program.
pub fn program_folder(i: &Inspection, home: &Path) -> Option<PathBuf> {
    let own = i.path.parent()?;
    let project = matches!(i.kind, FileKind::Program(_))
        .then(|| oc_inspect::development(&i.path).ok()??.work_dir)
        .flatten();
    if let Some(project) = project.filter(|project| !is_general_place(project, home)) {
        return Some(project);
    }
    let is_its_own = |folder: &Path| !is_general_place(folder, home) && !is_storage(folder, i);
    if let Some(root) = root_around(own, i).filter(|root| is_its_own(root)) {
        return Some(root);
    }
    is_its_own(own).then(|| own.to_path_buf())
}

fn is_named_after(folder: &Path, i: &Inspection) -> bool {
    let name = name_of(folder);
    fits(stem_of(&i.path), name) || fits(&i.title, name)
}

/// From an inner folder up to the first that has a name of its own, if there is a sign that it is the program's.
fn root_around(own: &Path, i: &Inspection) -> Option<PathBuf> {
    if !is_inner_folder(name_of(own)) {
        return None;
    }
    let root = own.ancestors().find(|folder| !is_inner_folder(name_of(folder)))?;
    // Unreal Engine lies beside the folder of the game: `Engine`, `Game/Binaries/Win64/Game-Win64-Shipping.exe`.
    let unreal = own
        .ancestors()
        .any(|folder| name_of(folder).eq_ignore_ascii_case("binaries"));
    let around = root.parent().filter(|around| unreal && around.join("Engine").is_dir());
    if let Some(around) = around {
        return Some(around.to_path_buf());
    }
    let has_data = || {
        let folders = entries(root).into_iter().filter(|e| e.is_folder);
        folders
            .into_iter()
            .any(|e| DATA_FOLDERS.contains(&name_of(&e.path).to_lowercase().as_str()))
    };
    (is_named_after(root, i) || has_data()).then(|| root.to_path_buf())
}

/// Are things kept here that have nothing to do with each other?
fn is_storage(folder: &Path, i: &Inspection) -> bool {
    if is_named_after(folder, i) {
        return false;
    }
    // Files that it needs or that bear its name tie the program to its folder.
    let tied = !i.companions.is_empty();
    let (mut strangers, mut programs, mut parts) = (0, 0, 0);
    for entry in entries(folder) {
        if entry.path == i.path || i.companions.contains(&entry.path) {
            continue;
        }
        match kind(&entry, i) {
            Entry::Stranger => strangers += 1,
            // The data of a game may be in archives.
            Entry::Archive if tied => parts += 1,
            Entry::Archive => strangers += 1,
            Entry::Program => programs += 1,
            Entry::Part => parts += 1,
        }
    }
    let nothing_of_its_own = !tied && parts == 0 && programs > 0;
    strangers >= if tied { STRANGERS + 1 } else { STRANGERS } || nothing_of_its_own
}

enum Entry {
    /// Something a person downloads or keeps: an installer, a disc image, another program in a folder of its name.
    Stranger,
    Archive,
    /// Another program that is not known to belong to this one.
    Program,
    /// Everything that may be a part of a program.
    Part,
}

fn kind(entry: &Listed, i: &Inspection) -> Entry {
    let path = &entry.path;
    if entry.is_folder {
        let is_after_folder =
            |file: &Listed| has_extension(&file.path, &["exe"]) && fits(stem_of(&file.path), name_of(path));
        return match entries(path).iter().any(is_after_folder) {
            true => Entry::Stranger,
            false => Entry::Part,
        };
    }
    const DOWNLOADS: [&str; 12] = [
        "iso",
        "dmg",
        "pkg",
        "img",
        "crdownload",
        "download",
        "part",
        "torrent",
        "msix",
        "appx",
        "apk",
        "deb",
    ];
    if has_extension(path, &DOWNLOADS) {
        return Entry::Stranger;
    }
    if has_extension(path, &["zip", "rar", "7z", "gz", "xz"]) {
        return Entry::Archive;
    }
    if !has_extension(path, &["exe", "msi"]) {
        return Entry::Part;
    }
    let Ok(other) = oc_inspect::inspect(path) else {
        return Entry::Part;
    };
    match (&other.kind, &i.kind) {
        // Components that games bring along are no strangers to them, whatever their files are called.
        (FileKind::Installer { .. }, _) if matches!(oc_inspect::redistributable(path), Ok(Some(_))) => Entry::Part,
        (FileKind::Installer { .. }, _) if is_component(stem_of(path), &[]) => Entry::Part,
        (FileKind::Installer { .. }, _) => Entry::Stranger,
        (FileKind::Program(theirs), FileKind::Program(own)) if !is_related(&theirs.version, &own.version) => {
            if is_side_program(stem_of(path), &[]) {
                Entry::Part
            } else {
                Entry::Program
            }
        }
        _ => Entry::Part,
    }
}

fn is_related(a: &VersionStrings, b: &VersionStrings) -> bool {
    let same = |a: &str, b: &str| !a.is_empty() && a.eq_ignore_ascii_case(b);
    same(&a.company, &b.company) || same(&a.product, &b.product)
}

struct Listed {
    path: PathBuf,
    is_folder: bool,
}

fn entries(folder: &Path) -> Vec<Listed> {
    let inside = std::fs::read_dir(folder).into_iter().flatten().flatten().take(MOST);
    inside
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;
            (kind.is_dir() || kind.is_file()).then(|| Listed {
                path: entry.path(),
                is_folder: kind.is_dir(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
