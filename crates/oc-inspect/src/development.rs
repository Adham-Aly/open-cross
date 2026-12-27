//! Programs that come straight from their makers' tools: in a build folder, without a version or an icon, with the runtime
//! libraries for testing, and with their data in the folder of the project.

use crate::{
    folder, needs, open,
    source::{Source, in_utf16},
};
use oc_model::Result;
use std::path::{Path, PathBuf};

/// Far more than programs hold.
const SEARCHED: usize = 64 << 20;
/// How many folders above the program its project may be: `Project/x64/Release/Game.exe`.
const ABOVE: usize = 4;
const BUILD_FOLDERS: [&str; 6] = [
    "debug",
    "release",
    "relwithdebinfo",
    "minsizerel",
    "debuggame",
    "development",
];
/// In the folder of a project, but nothing that a program reads while it runs.
const NO_DATA: [&str; 14] = [
    "bin",
    "build",
    "debug",
    "include",
    "intermediate",
    "lib",
    "obj",
    "out",
    "packages",
    "release",
    "source",
    "src",
    "x64",
    "x86",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Development {
    /// Runtime libraries for testing that it or its own libraries ask for, by name.
    pub debug_runtimes: Vec<String>,
    /// The folder it wants to be started in: one above its own, with data that it asks for by a path relative to it.
    pub work_dir: Option<PathBuf>,
}

/// None for a program without a sign of being such a build.
pub fn development(program: &Path) -> Result<Option<Development>> {
    let files = needs::own_files(program)?;
    let mut debug_runtimes: Vec<String> = Vec::new();
    for dll in files.into_iter().flat_map(|(_, about)| about.imports) {
        if needs::is_debug_runtime(&dll) && !debug_runtimes.contains(&dll) {
            debug_runtimes.push(dll);
        }
    }
    let is_built_here = in_build_folder(program) || program.with_extension("pdb").is_file();
    if debug_runtimes.is_empty() && !is_built_here {
        return Ok(None);
    }
    Ok(Some(Development {
        debug_runtimes,
        work_dir: if is_built_here { work_dir(program)? } else { None },
    }))
}

fn in_build_folder(program: &Path) -> bool {
    let above = program.ancestors().skip(1).take(ABOVE).filter_map(Path::file_name);
    let mut names = above.map(|name| name.to_string_lossy().to_lowercase()).enumerate();
    // CMake's own names for them; the others may be the name of something else further up.
    names.any(|(at, name)| at == 0 && BUILD_FOLDERS.contains(&name.as_str()) || name.starts_with("cmake-build"))
}

/// The nearest folder that holds data the program names, when that is not its own.
fn work_dir(program: &Path) -> Result<Option<PathBuf>> {
    let file = open(program)?;
    let mut text = Source::new(&file)?.read(0, SEARCHED)?;
    text.make_ascii_lowercase();
    let names = |folder: &str| {
        let (slash, backslash) = (format!("{folder}/"), format!("{folder}\\"));
        [slash, backslash].iter().any(|path| {
            let is_start = |at: usize, wide: usize| at < wide || !text[at - wide].is_ascii_alphanumeric();
            starts(&text, path.as_bytes()).any(|at| is_start(at, 1))
                || starts(&text, &in_utf16(path)).any(|at| is_start(at, 2))
        })
    };
    let has_data = |folder: &Path| {
        let inside = folder::folders(folder);
        let mut data = inside.keys().filter(|name| {
            name.is_ascii() && name.len() > 2 && !name.starts_with('.') && !NO_DATA.contains(&name.as_str())
        });
        data.any(|name| names(name))
    };
    let mut above = program.ancestors().skip(1).take(ABOVE);
    if above.next().is_none_or(has_data) {
        return Ok(None);
    }
    Ok(above.find(|folder| has_data(folder)).map(Path::to_owned))
}

fn starts<'a>(text: &'a [u8], wanted: &'a [u8]) -> impl Iterator<Item = usize> {
    let mut from = 0;
    std::iter::from_fn(move || {
        let at = from + crate::source::find(text.get(from..)?, wanted)?;
        from = at + 1;
        Some(at)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::Pe;
    use std::fs;

    fn of(program: &str, says: &[u8], imports: &[&str], folders: &[&str]) -> Option<Development> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(program);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        for folder in folders {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        let pe = Pe {
            imports: imports.iter().map(|name| name.to_string()).collect(),
            overlay: says.to_vec(),
            ..Pe::default()
        };
        fs::write(&path, pe.build()).unwrap();
        let found = development(&path).unwrap()?;
        let work_dir = found.work_dir.map(|f| f.strip_prefix(dir.path()).unwrap().to_owned());
        Some(Development { work_dir, ..found })
    }

    #[test]
    fn a_finished_program_is_none() {
        assert_eq!(
            of("Game/Game.exe", b"assets/a.png", &["msvcp140.dll"], &["assets"]),
            None
        );
        assert_eq!(of("Game/Binaries/Win64/Game.exe", b"", &[], &["Content"]), None);
    }

    #[test]
    fn debug_runtimes_are_named() {
        let imports = ["MSVCP140D.dll", "kernel32.dll", "ucrtbased.dll"];
        let found = of("Game/Game.exe", b"", &imports, &[]).unwrap();
        assert_eq!(found.debug_runtimes, ["msvcp140d.dll", "ucrtbased.dll"]);
    }

    #[test]
    fn a_build_that_reads_from_its_project() {
        let place = |program: &str, says: &[u8], folders: &[&str]| of(program, says, &[], folders).unwrap().work_dir;
        let project = Some(PathBuf::from("P"));
        assert_eq!(
            place("P/x64/Release/G.exe", b"\0Assets/a.png\0", &["P/assets", "P/src"]),
            project
        );
        assert_eq!(
            place("P/build/Debug/G.exe", &in_utf16("\0shaders\\a.hlsl"), &["P/Shaders"]),
            project
        );
        assert_eq!(
            place("P/cmake-build-debug/G.exe", b"\"../data/x data/x", &["P/data"]),
            project
        );
        // The data is beside it, or nothing says that it is data.
        assert_eq!(
            place("P/Release/G.exe", b"\0assets/a", &["P/assets", "P/Release/assets"]),
            None
        );
        assert_eq!(
            place("P/Release/G.exe", b"src/main.cpp myassets/b", &["P/src", "P/assets"]),
            None
        );
    }
}
