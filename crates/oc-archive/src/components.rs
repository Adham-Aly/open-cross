//! Microsoft's installers that came along with a program.

use crate::choose::walk;
use crate::folder::folder_of;
use crate::is_general_place;
use crate::names::has_extension;
use oc_inspect::{Redistributable, redistributable};
use oc_model::*;
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 8;
/// Of a folder beside the program's: how deep it is searched, and how many programs may be in it.
const BESIDE_DEPTH: usize = 3;
const MOST_BESIDE: usize = 40;

/// Those anywhere in the folder of the program, and those beside that folder: in the place the program was given from, or in
/// a bottle. So the program alone leads to the same ones as its whole folder. The newest of each kind comes first.
///
/// Beside the folder only what holds nothing but such installers counts, and nothing in a general place such as Downloads:
/// `home` is `Layout::home`.
pub fn redistributables(program: &Path, home: &Path) -> Result<Vec<Redistributable>> {
    let folder = folder_of(&oc_inspect::inspect(program)?, home)?;
    let mut found = Vec::new();
    if let Some(folder) = &folder {
        found.extend(recognised(&installers(folder, MAX_DEPTH)?));
    }
    let around = match &folder {
        Some(folder) => folder.parent().filter(|around| !is_general_place(around, home)),
        // Alone among other things: those lying there as well are near enough.
        None => program.parent(),
    };
    if let Some(around) = around {
        found.extend(recognised(&installers(around, 0)?));
        if folder.is_some() {
            found.extend(folders_of_them(around, folder.as_deref()));
        }
    }
    found.sort_by(|a, b| (&a.component, number(&b.version)).cmp(&(&b.component, number(&a.version))));
    Ok(found)
}

/// A folder in which every program is such an installer. None when it holds something else, or no program.
pub(crate) fn only_redistributables(folder: &Path) -> Option<Vec<Redistributable>> {
    let programs = installers(folder, BESIDE_DEPTH).ok()?;
    if programs.len() > MOST_BESIDE {
        return None;
    }
    let found = recognised(&programs);
    (!found.is_empty() && found.len() == programs.len()).then_some(found)
}

fn folders_of_them(around: &Path, except: Option<&Path>) -> Vec<Redistributable> {
    let entries = std::fs::read_dir(around).into_iter().flatten().flatten();
    let mut folders: Vec<PathBuf> = entries
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .filter(|path| Some(path.as_path()) != except)
        .collect();
    folders.sort();
    let found = folders.iter().filter_map(|folder| only_redistributables(folder));
    found.flatten().collect()
}

fn installers(folder: &Path, depth: usize) -> Result<Vec<PathBuf>> {
    walk(folder, depth, |file| has_extension(file, &["exe", "msi"]))
}

fn recognised(files: &[PathBuf]) -> Vec<Redistributable> {
    let known = |file: &PathBuf| match redistributable(file) {
        Ok(found) => found,
        Err(e) => {
            tracing::debug!("{} cannot be read: {e}", file.display());
            None
        }
    };
    files.iter().filter_map(known).collect()
}

fn number(version: &str) -> Vec<u64> {
    version.split('.').map_while(|part| part.parse().ok()).collect()
}

#[cfg(test)]
pub(crate) mod tests;
