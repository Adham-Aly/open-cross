//! An icon for a program that has none itself.

use super::icon_from;
use crate::input::{open, open_inside};
use oc_model::Result;
use std::{cmp::Reverse, fs, path::Path};

const MOST_ENTRIES: usize = 5000;
/// Files that are tried at most.
const MOST_FILES: usize = 10;
/// From these the search goes on in the folder around.
const INNER_FOLDERS: [&str; 6] = ["bin", "binaries", "x64", "x86", "win64", "win32"];

/// The icon of a program as [`icon_png`](crate::icon_png) gives it. When it has none, that of an `.ico` file or of a
/// program with a similar name beside it. Links beside it are not followed.
pub fn program_icon(program: &Path, size: u32) -> Result<Option<Vec<u8>>> {
    if let Some(png) = icon_from(&open(program)?, 0, size)? {
        return Ok(Some(png));
    }
    let stem = program.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut place = program.parent();
    while let Some(folder) = place {
        if let Some(png) = best_in(folder, &stem, size) {
            return Ok(Some(png));
        }
        let name = folder.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        place = folder.parent().filter(|_| INNER_FOLDERS.contains(&name.as_str()));
    }
    Ok(None)
}

fn best_in(folder: &Path, stem: &str, size: u32) -> Option<Vec<u8>> {
    let entries = fs::read_dir(folder).ok()?.take(MOST_ENTRIES).flatten();
    let mut files: Vec<(u8, String)> = entries
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            Some((worth(&name.to_lowercase(), stem)?, name))
        })
        .collect();
    files.sort_by_key(|(worth, name)| (Reverse(*worth), name.len(), name.clone()));
    let icon = |(_, name): &(u8, String)| icon_from(&open_inside(folder, name).ok()?, 0, size).ok()?;
    files.iter().take(MOST_FILES).find_map(icon)
}

/// None for files whose icon would be that of something else.
fn worth(name: &str, stem: &str) -> Option<u8> {
    let (own, ending) = name.rsplit_once('.')?;
    let is_similar =
        own.chars().count() >= 3 && stem.chars().count() >= 3 && (own.contains(stem) || stem.contains(own));
    let is_general = ["icon", "app", "game", "main", "logo"].contains(&own);
    match ending {
        _ if own.contains("unins") || own.contains("crash") => None,
        "ico" if own == stem => Some(4),
        "ico" if is_similar || is_general => Some(3),
        "exe" if is_similar && own != stem => Some(2),
        "ico" => Some(1),
        _ => None,
    }
}
