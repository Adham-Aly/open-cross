//! Batch files that start a program: some makers put one at the top of a program's folder.

use crate::{
    folder,
    markers::{says_installer, says_uninstaller},
    source::Source,
};
use oc_model::Arch;
use std::{
    fs::File,
    path::{Path, PathBuf},
};

const LARGEST: usize = 64 << 10;
/// How many folders below the batch file its program may lie.
const DEPTH: usize = 3;
const MAX_FOLDERS: usize = 1000;

pub(crate) fn is_batch(path: &Path) -> bool {
    let is = |ending: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ending));
    is("bat") || is("cmd")
}

/// The first program named in a batch file that lies in or below its folder, apart from installers and uninstallers. Of
/// several with that name, the one for 64-bit Windows. None for every other file.
pub fn batch_program(batch: &Path) -> Option<PathBuf> {
    program_in(batch, &text_of(batch)?)
}

/// The same, but only when the batch file gives the program something it does not have when it is started alone: arguments
/// or variables.
pub fn batch_with_arguments(batch: &Path) -> Option<PathBuf> {
    let text = text_of(batch)?;
    let program = program_in(batch, &text)?;
    let name = program.file_name()?.to_str()?.to_lowercase();
    let adds = |line: &str| {
        let line = line.trim().trim_start_matches('@').to_lowercase();
        let after = line.split_once(&name).map_or("", |(_, after)| after);
        line.starts_with("set ") || after.contains(|c: char| c.is_alphanumeric())
    };
    text.lines().any(adds).then_some(program)
}

fn text_of(batch: &Path) -> Option<String> {
    if !is_batch(batch) {
        return None;
    }
    let file = File::open(batch).ok()?;
    let text = Source::new(&file).ok()?.read(0, LARGEST).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

fn program_in(batch: &Path, text: &str) -> Option<PathBuf> {
    let mut names = programs_named_in(text);
    names.retain(|name| !says_installer(name) && !says_uninstaller(name));
    if names.is_empty() {
        return None;
    }
    let mut level = vec![batch.parent()?.to_path_buf()];
    let mut there: Vec<(String, PathBuf)> = Vec::new();
    for _ in 0..=DEPTH {
        there.extend(level.iter().flat_map(|folder| folder::files(folder)));
        let inside = level.iter().flat_map(|folder| folder::folders(folder).into_values());
        level = inside.take(MAX_FOLDERS).collect();
    }
    names.iter().find_map(|name| {
        let named = there.iter().filter(|(n, _)| n == name).map(|(_, path)| path);
        let programs = named.filter_map(|path| Some((path, crate::pe_info(path).ok().filter(|pe| !pe.is_dll)?.arch)));
        let best = programs.min_by_key(|(_, arch)| match arch {
            Arch::X64 => 0,
            Arch::X86 => 1,
            Arch::Arm64 => 2,
        });
        best.map(|(path, _)| path.clone())
    })
}

/// The names of program files in a batch file, in its order, in lower case and without their folders.
fn programs_named_in(batch: &str) -> Vec<String> {
    let is_comment = |line: &str| {
        let line = line.trim_start().trim_start_matches('@').to_lowercase();
        line.starts_with("::") || line.split_whitespace().next() == Some("rem")
    };
    // Spaces end a name only outside quotes; the characters here do so everywhere.
    let ends_name = |c: char| r#"\/%=&|<>(),;:"#.contains(c);
    let mut names = Vec::new();
    for line in batch.lines().filter(|l| !is_comment(l)) {
        for (at, part) in line.split('"').enumerate() {
            let is_quoted = at % 2 == 1;
            let pieces = part.split(|c: char| ends_name(c) || (!is_quoted && c.is_whitespace()));
            let pieces = pieces.map(|p| p.trim().to_lowercase());
            names.extend(pieces.filter(|p| p.len() > 4 && p.ends_with(".exe")));
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_batch_files() {
        let names = programs_named_in;
        assert_eq!(
            names("@echo off\r\ncd %~dp0/bin\r\nstart browser_x86.exe -config ../data/launcher/launcher.xml\r\n"),
            ["browser_x86.exe"]
        );
        assert_eq!(
            names("start \"My Game\" \"%~dp0bin\\My Game.exe\" -x & bin/b.EXE"),
            ["my game.exe", "b.exe"]
        );
        assert_eq!(
            names("REM old.exe\n@rem older.exe\n:: a.exe\nset APP=new.exe"),
            ["new.exe"]
        );
        assert!(names("java -jar app.jar\n.exe\n\"").is_empty());
    }
}
