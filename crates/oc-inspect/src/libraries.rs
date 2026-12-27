//! The libraries a program brings along, and what they in turn ask Windows for.

use crate::{
    batch, folder, open,
    pe::{Image, RESOURCE_DATA, Resource},
    pe_info,
    source::Source,
};
use oc_model::{PeInfo, ProgramClass, Result, bytes::utf16};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const MAX_LIBRARIES: usize = 200;
/// Where Unreal Engine keeps the game that the small program at the top starts, below `<name of the game>/Binaries`.
const UNREAL: [&str; 3] = ["win64", "win32", "wingdk"];

const UNREALS_GAME: u32 = 201;

#[derive(Default)]
pub(crate) struct Own {
    /// Lower case.
    pub names: BTreeSet<String>,
    /// What they import, those among them included.
    pub imports: Vec<String>,
}

/// Those among `files` that `imports` names, and those that they import.
pub(crate) fn own(files: &BTreeMap<String, PathBuf>, imports: &[String]) -> Own {
    let mut own = Own::default();
    let mut waiting = imports.to_vec();
    while let Some(name) = waiting.pop() {
        let Some(path) = files.get(&name).filter(|_| own.names.len() < MAX_LIBRARIES) else {
            continue;
        };
        if own.names.insert(name) {
            let imports = pe_info(path).map(|pe| pe.imports).unwrap_or_default();
            waiting.extend(imports.iter().cloned());
            own.imports.extend(imports);
        }
    }
    own
}

/// Like [`pe_info`], but `imports` also has those of the libraries beside the program. Many games ask for Direct3D only in
/// the library of their engine. A batch file, and the small program that starts an Unreal game, count as what they start.
///
/// Links are not followed.
pub fn whole_info(program: &Path) -> Result<PeInfo> {
    let started = batch::batch_program(program);
    let program = started.as_deref().unwrap_or(program);
    let mut info = with_libraries(program)?;
    if let Some(game) = unreal_game(program).and_then(|game| with_libraries(&game).ok()) {
        add(&mut info.imports, game.imports);
    }
    Ok(info)
}

fn with_libraries(program: &Path) -> Result<PeInfo> {
    let mut info = pe_info(program)?;
    let files = program.parent().map(folder::files).unwrap_or_default();
    let more = own(&files, &info.imports).imports;
    add(&mut info.imports, more);
    Ok(info)
}

fn add(imports: &mut Vec<String>, more: Vec<String>) {
    for name in more {
        if !imports.contains(&name) {
            imports.push(name);
        }
    }
}

/// The game that the small program at the top of its folder starts.
pub(crate) fn unreal_game(starter: &Path) -> Option<PathBuf> {
    if let Some(named) = named_by_starter(starter) {
        let mut parts: Vec<&str> = named.split('\\').collect();
        let file = parts.pop()?.to_lowercase();
        let place = parts
            .into_iter()
            .try_fold(starter.parent()?.to_owned(), |place, part| {
                folder::folders(&place).remove(&part.to_lowercase())
            })?;
        return folder::files(&place).remove(&file);
    }
    let stem = starter.file_stem()?.to_str()?.to_lowercase();
    let binaries = folder::folders(folder::folders(starter.parent()?).get(&stem)?).remove("binaries")?;
    let places = folder::folders(&binaries);
    let mut games = UNREAL
        .iter()
        .filter_map(|place| places.get(*place))
        .flat_map(|place| folder::files(place));
    games
        .find(|(name, _)| name.starts_with(&stem) && name.ends_with(".exe"))
        .map(|(_, path)| path)
}

/// Unreal's starter keeps the path of its game, from its own folder on, in a resource. None for every other program.
pub(crate) fn named_by_starter(starter: &Path) -> Option<String> {
    let file = open(starter).ok()?;
    let source = Source::new(&file).ok()?;
    let image = Image::read(&source).ok()?;
    if image.info().ok()?.pe.version.product != "BootstrapPackagedGame" {
        return None;
    }
    let path = image
        .resource(RESOURCE_DATA, Resource::Number(UNREALS_GAME), 1024)
        .ok()??;
    let path = utf16(&path);
    path.to_lowercase().ends_with(".exe").then_some(path)
}

/// Is it a game, an application or a program for the command line? `pe` is from [`whole_info`].
pub fn class_of(pe: &PeInfo) -> ProgramClass {
    const EXACT: [&str; 6] = ["d3d8", "d3d9", "d3d11", "d3d12", "ddraw", "opengl32"];
    const STARTS: [&str; 3] = ["d3d10", "dinput", "xinput"];
    let draws = |dll: &String| {
        let name = dll.strip_suffix(".dll").unwrap_or(dll);
        EXACT.contains(&name) || STARTS.iter().any(|s| name.starts_with(s))
    };
    if !pe.dotnet && pe.imports.iter().any(draws) {
        ProgramClass::Game
    } else if !pe.gui {
        ProgramClass::Console
    } else {
        ProgramClass::App
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oc_model::{Arch, VersionStrings};

    #[test]
    fn classes() {
        let class = |gui, dotnet, imports: &[&str]| {
            class_of(&PeInfo {
                arch: Arch::X64,
                gui,
                is_dll: false,
                dotnet,
                imports: imports.iter().map(|i| i.to_string()).collect(),
                delay_imports: Vec::new(),
                version: VersionStrings::default(),
                wants_admin: false,
            })
        };
        assert_eq!(class(true, false, &["user32.dll", "d3d11.dll"]), ProgramClass::Game);
        assert_eq!(class(false, false, &["xinput1_3.dll"]), ProgramClass::Game);
        assert_eq!(class(true, true, &["d3d9.dll"]), ProgramClass::App);
        assert_eq!(class(true, false, &["d3dcompiler_47.dll"]), ProgramClass::App);
        assert_eq!(class(false, false, &["kernel32.dll"]), ProgramClass::Console);
    }
}
