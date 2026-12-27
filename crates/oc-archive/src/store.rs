//! Copies of games that belong to a shop's own program, by the files that program needs beside them.

use crate::choose::walk;
use crate::folder::folder_of;
use crate::names::name_of;
use crate::{unpack, unzip};
use oc_model::*;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The program such a copy asks for when it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    Steam {
        /// The game's number.
        app: Option<u32>,
    },
    Epic,
}

const LIBRARIES: [&str; 2] = ["steam_api.dll", "steam_api64.dll"];
const NUMBER: &str = "steam_appid.txt";
/// Unity and Unreal keep the libraries that deep.
const DEPTH: usize = 7;
/// The number that Valve's own example uses.
const EXAMPLE: u32 = 480;
/// Valve's library has less than 1 MB.
const LARGEST: u64 = 4 << 20;

/// The shop that a folder, zip or program comes from. Only a sign: many games with these files run alone as well.
pub fn store_of(i: &Inspection, home: &Path) -> Option<Store> {
    match &i.kind {
        FileKind::Folder => below(&i.path, DEPTH),
        FileKind::Zip { .. } => in_archive(&i.path),
        FileKind::Program(_) => match folder_of(i, home).ok().flatten() {
            Some(folder) => below(&folder, DEPTH),
            None => told_by(&i.companions, false),
        },
        FileKind::Installer { .. } | FileKind::Disc { .. } => None,
    }
}

/// The same for a program that lies in a folder of its own, for example in a bottle. Links are not followed.
pub fn store_beside(program: &Path) -> Option<Store> {
    below(program.parent()?, DEPTH)
}

fn below(folder: &Path, depth: usize) -> Option<Store> {
    let wanted = |path: &Path| {
        let name = name_of(path).to_lowercase();
        LIBRARIES.contains(&name.as_str()) || name == NUMBER || name.starts_with("goggame-")
    };
    let files = walk(folder, depth, wanted).ok()?;
    let epic = folder.join(".egstore").symlink_metadata().is_ok_and(|m| m.is_dir());
    told_by(&files, epic)
}

fn told_by(files: &[PathBuf], epic: bool) -> Option<Store> {
    let named = |name: &'static str| files.iter().filter(move |f| name_of(f).eq_ignore_ascii_case(name));
    // What GOG sells runs alone, whatever library was left in it.
    if files.iter().any(|f| name_of(f).to_lowercase().starts_with("goggame-")) {
        return None;
    }
    let number = named(NUMBER).find_map(|f| read_number(f));
    let is_valves = |path: &PathBuf| {
        let pe = oc_inspect::pe_info(path);
        pe.is_ok_and(|pe| pe.version.company.to_lowercase().starts_with("valve"))
    };
    if number.is_some() || LIBRARIES.iter().flat_map(|name| named(name)).any(is_valves) {
        return Some(Store::Steam {
            app: number.filter(|n| *n != EXAMPLE),
        });
    }
    epic.then_some(Store::Epic)
}

fn read_number(file: &Path) -> Option<u32> {
    let mut text = Vec::new();
    File::open(file).ok()?.take(64).read_to_end(&mut text).ok()?;
    number(&text)
}

fn number(text: &[u8]) -> Option<u32> {
    str::from_utf8(text)
        .ok()?
        .trim_start_matches('\u{feff}')
        .trim()
        .parse()
        .ok()
}

fn in_archive(archive: &Path) -> Option<Store> {
    let is = |name: &str, wanted: &str| {
        let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
        file.eq_ignore_ascii_case(wanted)
    };
    let is_library = |name: &str| LIBRARIES.iter().any(|l| is(name, l));
    let names = unpack::names(archive)?;
    // The same signs as in a folder.
    let file = |name: &str| name.rsplit(['/', '\\']).next().unwrap_or(name).to_lowercase();
    if names.iter().any(|name| file(name).starts_with("goggame-")) {
        return None;
    }
    if !unpack::is_zip(archive).unwrap_or(false) {
        // To look inside one file, everything before it has to be unpacked. The name has to do.
        let has_library = names.iter().any(|name| is_library(name));
        return has_library.then_some(Store::Steam { app: None });
    }
    let wanted = |name: &str| is(name, NUMBER) || is_library(name);
    let found = unzip::small_files(archive, wanted, LARGEST).unwrap_or_default();
    let app = found
        .iter()
        .filter(|(name, _)| is(name, NUMBER))
        .find_map(|(_, data)| number(data));
    // As it stands in the version information of a program.
    let valve: Vec<u8> = "Valve Corporation".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut libraries = found.iter().filter(|(name, _)| !is(name, NUMBER));
    let is_valves = libraries.any(|(_, data)| data.windows(valve.len()).any(|part| part == valve));
    (app.is_some() || is_valves).then_some(Store::Steam {
        app: app.filter(|n| *n != EXAMPLE),
    })
}

#[cfg(test)]
mod tests;
