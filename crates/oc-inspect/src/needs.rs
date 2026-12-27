//! Which libraries does a program ask for that are nowhere to be found?
//!
//! Windows does not start a program when a library that it, or one of those it loads, names among its normal imports is missing.
//! Delay-loaded ones are looked for when they are first used: many are never used, and a program may be prepared for their
//! absence.

use crate::{batch, folder, libraries::unreal_game, open, pe::Image, source::Source};
use oc_model::{Arch, PeInfo, Result};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
};

const MAX_LIBRARIES: usize = 400;
/// Folders of the program that are searched for a library that is not where Windows looks.
const MAX_FOLDERS: usize = 5000;
/// Windows' names for sets of functions. No file bears them: the system hands over the library that has the functions.
const SETS: [&str; 2] = ["api-ms-win-", "ext-ms-"];

/// Where else than beside the program its libraries may be.
pub struct Around<'a> {
    /// The folder with everything of the program.
    pub root: &'a Path,
    /// What Windows searches besides: the working folder, and those in PATH.
    pub folders: &'a [PathBuf],
    /// Does Windows itself have a library of this name for programs of this kind? The name is in lower case.
    pub has: &'a dyn Fn(&str, Arch) -> bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    /// Lower case, `.dll` included.
    pub dll: String,
    /// The program, or the library of its own, that asks for it.
    pub asked_by: PathBuf,
    /// Without it the program cannot start. Otherwise it is asked for while the program runs, or perhaps never.
    pub at_start: bool,
    pub why: Why,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    Absent,
    /// The one that is there is for other programs.
    WrongArch {
        file: PathBuf,
        made_for: Vec<Arch>,
    },
    /// It comes with Microsoft's tools for developers only.
    DebugRuntime,
}

/// What is missing, first what the program cannot start without. A library that lies in another folder of the program counts
/// as there: many programs add such folders themselves.
///
/// A batch file, and the small program that starts an Unreal game, count as what they start. Links are not followed.
pub fn needs(program: &Path, around: &Around) -> Result<Vec<Missing>> {
    let mut search = Search::new(around);
    for program in started_by(program) {
        search.follow(&program)?;
    }
    Ok(search.missing())
}

/// The same for a library that is to lie in the folder `place`, beside a program for `arch`. What is beside it now does not count.
pub fn needs_at(library: &Path, place: &Path, arch: Arch, around: &Around) -> Result<Vec<Missing>> {
    let mut search = Search::new(around);
    search.follow_from(library, Some(place), arch);
    Ok(search.missing())
}

/// Ordinary DLLs that a program made with .NET, or a .NET library beside it that it uses, calls by name while it runs, and that
/// are not beside it. Lower case. Many are for other systems or never used: only a name that somebody knows says something.
pub fn dotnet_calls(program: &Path) -> Result<Vec<String>> {
    let beside = program.parent().map(folder::files).unwrap_or_default();
    let (mut waiting, mut seen) = (VecDeque::from([program.to_owned()]), BTreeSet::new());
    let mut calls = BTreeSet::new();
    while let Some(file) = waiting.pop_front().filter(|_| seen.len() < MAX_LIBRARIES) {
        if !seen.insert(file.clone()) {
            continue;
        }
        let names = open(&file).and_then(|file| Image::read(&Source::new(&file)?)?.dotnet_names());
        for name in names.unwrap_or_default() {
            let name = name.to_lowercase();
            match beside.get(&name).or_else(|| beside.get(&format!("{name}.dll"))) {
                Some(own) => waiting.push_back(own.clone()),
                None if name.ends_with(".dll") => drop(calls.insert(name)),
                None => {}
            }
        }
    }
    Ok(calls.into_iter().collect())
}

/// The program with the libraries of its own that it loads, by file name, and what each of them says about itself.
pub fn own_files(program: &Path) -> Result<Vec<(String, PeInfo)>> {
    let around = Around {
        root: program.parent().unwrap_or(Path::new("/")),
        folders: &[],
        has: &|_, _| true,
    };
    let mut search = Search::new(&around);
    for program in started_by(program) {
        search.follow(&program)?;
    }
    let about = |path: &PathBuf| Some((path.file_name()?.to_str()?.to_owned(), crate::pe_info(path).ok()?));
    Ok(search.seen.iter().filter_map(about).collect())
}

/// The programs that can load this file as a library, by their processor: more than one for .NET libraries made for any, and
/// for those that hold code for both kinds of programs on an ARM processor.
pub fn made_for(file: &Path) -> Result<Vec<Arch>> {
    Image::read(&Source::new(&open(file)?)?)?.made_for()
}

/// Is this one of the runtime libraries for testing, which Microsoft does not allow anybody to pass on? The name is in lower
/// case: `vcruntime140_1d.dll`, `msvcp140d_atomic_wait.dll`, `mfc140ud.dll`, `d3dx9d_43.dll`.
pub fn is_debug_runtime(dll: &str) -> bool {
    const RUNTIMES: [&str; 9] = [
        "msvcr",
        "msvcp",
        "vcruntime",
        "ucrtbase",
        "concrt",
        "vccorlib",
        "vcomp",
        "mfc",
        "vcamp",
    ];
    let name = dll.strip_suffix(".dll").unwrap_or(dll);
    if let Some(rest) = name.strip_prefix("d3dx") {
        return rest.contains("d_");
    }
    if name == "msvcrtd" {
        return true;
    }
    let Some(rest) = RUNTIMES.iter().find_map(|start| name.strip_prefix(start)) else {
        return false;
    };
    // After the number of the version, `d` stands alone or before a part's name: `140d`, `140_1d`, `140ud`, `140d_atomic_wait`.
    let first = rest.split_once("d_").map_or(rest, |(first, _)| first);
    let is_marked = first.len() < rest.len() || rest.ends_with('d');
    let number = first
        .trim_end_matches('d')
        .trim_end_matches('u')
        .trim_start_matches('m');
    is_marked && number.chars().all(|c| c.is_ascii_digit() || c == '_')
}

/// The program itself, or the one that a batch file starts, and the game that Unreal's small starter starts.
pub fn started_by(program: &Path) -> Vec<PathBuf> {
    let program = batch::batch_program(program).unwrap_or_else(|| program.to_owned());
    let game = unreal_game(&program);
    [program].into_iter().chain(game).collect()
}

struct Search<'a> {
    around: &'a Around<'a>,
    seen: BTreeSet<PathBuf>,
    missing: BTreeMap<String, Missing>,
    /// Libraries in all folders of the program, read when they are first needed.
    elsewhere: Option<BTreeMap<String, Vec<PathBuf>>>,
}

impl<'a> Search<'a> {
    fn new(around: &'a Around) -> Self {
        Self {
            around,
            seen: BTreeSet::new(),
            missing: BTreeMap::new(),
            elsewhere: None,
        }
    }

    fn follow(&mut self, program: &Path) -> Result<()> {
        // Only of the program itself it matters that it can be read.
        let arch = crate::pe_info(program)?.arch;
        self.follow_from(program, program.parent(), arch);
        Ok(())
    }

    fn follow_from(&mut self, first: &Path, place: Option<&Path>, arch: Arch) {
        let places = place.into_iter();
        let places = places.chain(self.around.folders.iter().map(PathBuf::as_path));
        let places: Vec<_> = places.map(folder::files).collect();
        // What is needed at the start is followed first, so that each file is looked at once, for the stronger reason.
        let (mut certain, mut possible) = (VecDeque::from([first.to_owned()]), VecDeque::new());
        while self.seen.len() < MAX_LIBRARIES {
            let (file, at_start) = match certain.pop_front() {
                Some(file) => (file, true),
                None => match possible.pop_front() {
                    Some(file) => (file, false),
                    None => break,
                },
            };
            if !self.seen.insert(file.clone()) {
                continue;
            }
            let read = || Image::read(&Source::new(&open(&file)?)?)?.libraries();
            let Ok(asks) = read() else { continue };
            let normal = asks.normal.into_iter().map(|dll| (dll, at_start));
            for (dll, at_start) in normal.chain(asks.delayed.into_iter().map(|dll| (dll, false))) {
                match self.find(&dll, arch, &places) {
                    Ok(Some(own)) if at_start => certain.push_back(own),
                    Ok(Some(own)) => possible.push_back(own),
                    Ok(None) => {}
                    Err(why) => self.note(dll, &file, at_start, why),
                }
            }
        }
    }

    /// The program's own library of that name, or None when Windows has it.
    fn find(
        &mut self,
        dll: &str,
        arch: Arch,
        places: &[BTreeMap<String, PathBuf>],
    ) -> std::result::Result<Option<PathBuf>, Why> {
        if SETS.iter().any(|start| dll.starts_with(start)) {
            return Ok(None);
        }
        // Windows passes over files for other processors.
        let mut unfit = None;
        for file in places.iter().filter_map(|files| files.get(dll)) {
            match made_for(file) {
                Ok(made_for) if !made_for.contains(&arch) => {
                    unfit.get_or_insert((file.clone(), made_for));
                }
                _ => return Ok(Some(file.clone())),
            }
        }
        if (self.around.has)(dll, arch) {
            return Ok(None);
        }
        let elsewhere = self.elsewhere.get_or_insert_with(|| all_libraries(self.around.root));
        let fits = |file: &&PathBuf| made_for(file).is_ok_and(|made_for| made_for.contains(&arch));
        if elsewhere
            .get(dll)
            .is_some_and(|files| files.iter().any(|file| fits(&file)))
        {
            return Ok(None);
        }
        Err(match unfit {
            Some((file, made_for)) => Why::WrongArch { file, made_for },
            None if is_debug_runtime(dll) => Why::DebugRuntime,
            None => Why::Absent,
        })
    }

    fn note(&mut self, dll: String, asked_by: &Path, at_start: bool, why: Why) {
        if self.missing.get(&dll).is_some_and(|known| known.at_start || !at_start) {
            return;
        }
        let missing = Missing {
            dll: dll.clone(),
            asked_by: asked_by.to_owned(),
            at_start,
            why,
        };
        self.missing.insert(dll, missing);
    }

    fn missing(self) -> Vec<Missing> {
        let mut missing: Vec<Missing> = self.missing.into_values().collect();
        missing.sort_by_key(|m| !m.at_start);
        missing
    }
}

fn all_libraries(root: &Path) -> BTreeMap<String, Vec<PathBuf>> {
    let mut found: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut waiting = VecDeque::from([root.to_owned()]);
    for _ in 0..MAX_FOLDERS {
        let Some(place) = waiting.pop_front() else { break };
        for (name, path) in folder::files(&place) {
            found.entry(name).or_default().push(path);
        }
        waiting.extend(folder::folders(&place).into_values());
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::Pe;
    use std::fs;

    const WINDOWS: [&str; 3] = ["kernel32.dll", "msvcr90.dll", "d3d12.dll"];

    fn pe(imports: &[&str], delayed: &[&str]) -> Pe {
        let names = |all: &[&str]| all.iter().map(|name| name.to_string()).collect();
        Pe {
            imports: names(imports),
            delayed_imports: names(delayed),
            ..Pe::default()
        }
    }
    fn dll(imports: &[&str], delayed: &[&str]) -> Vec<u8> {
        Pe {
            dll: true,
            ..pe(imports, delayed)
        }
        .build()
    }

    struct Place(tempfile::TempDir);
    impl Place {
        fn new(files: &[(&str, Vec<u8>)]) -> Self {
            let place = Self(tempfile::tempdir().unwrap());
            for (name, data) in files {
                fs::create_dir_all(place.path(name).parent().unwrap()).unwrap();
                fs::write(place.path(name), data).unwrap();
            }
            place
        }
        fn path(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }
        fn missing(&self, program: &str, folders: &[&str]) -> Vec<Missing> {
            let folders: Vec<PathBuf> = folders.iter().map(|name| self.path(name)).collect();
            let around = Around {
                root: self.0.path(),
                folders: &folders,
                has: &|dll, _| WINDOWS.contains(&dll),
            };
            needs(&self.path(program), &around).unwrap()
        }
        /// Name, who asks, and whether the program cannot start.
        fn short(&self, program: &str) -> Vec<(String, String, bool)> {
            let name = |path: PathBuf| path.file_name().unwrap().to_str().unwrap().to_owned();
            let missing = self.missing(program, &[]).into_iter();
            missing.map(|m| (m.dll, name(m.asked_by), m.at_start)).collect()
        }
    }
    fn is(dll: &str, by: &str, at_start: bool) -> (String, String, bool) {
        (dll.into(), by.into(), at_start)
    }

    #[test]
    fn a_whole_program_needs_nothing() {
        let sets = ["api-ms-win-crt-runtime-l1-1-0.dll", "ext-ms-win-foo-l1-1-0.dll"];
        let place = Place::new(&[
            (
                "a.exe",
                pe(&[&["KERNEL32.dll", "Engine.dll"][..], &sets].concat(), &["d3d12.dll"]).build(),
            ),
            ("engine.dll", dll(&["msvcr90.dll", "a.exe"], &["ENGINE.dll"])),
        ]);
        assert_eq!(place.missing("a.exe", &[]), []);
    }

    #[test]
    fn what_dotnet_calls_while_it_runs() {
        let made_with = |names: &[&str]| Pe {
            dotnet: true,
            dotnet_names: names.iter().map(|n| n.to_string()).collect(),
            ..Pe::default()
        };
        let place = Place::new(&[
            (
                "a.exe",
                made_with(&["Main", "Framework", "own.dll", "Elsewhere"]).build(),
            ),
            (
                "Framework.dll",
                made_with(&["OpenAL32.dll", "openal32", "a", "libX11"]).build(),
            ),
            ("own.dll", dll(&["gone.dll"], &[])),
            ("unused.dll", made_with(&["other.dll"]).build()),
        ]);
        assert_eq!(dotnet_calls(&place.path("a.exe")).unwrap(), ["openal32.dll"]);
        assert_eq!(dotnet_calls(&place.path("own.dll")).unwrap(), [""; 0]);
    }

    #[test]
    fn what_is_missing_and_who_asks() {
        let place = Place::new(&[
            (
                "a.exe",
                pe(&["engine.dll", "gone.dll"], &["later.dll", "lost.dll"]).build(),
            ),
            ("engine.dll", dll(&["fmod.dll"], &["steam_api64.dll", "gone.dll"])),
            ("later.dll", dll(&["deep.dll"], &[])),
        ]);
        assert_eq!(
            place.short("a.exe"),
            [
                is("fmod.dll", "engine.dll", true),
                is("gone.dll", "a.exe", true),
                is("deep.dll", "later.dll", false),
                is("lost.dll", "a.exe", false),
                is("steam_api64.dll", "engine.dll", false),
            ]
        );
    }

    /// Engine loads it both ways, and both ways lead to the same library.
    #[test]
    fn the_stronger_reason_counts() {
        let place = Place::new(&[
            ("a.exe", pe(&["second.dll"], &["first.dll"]).build()),
            ("first.dll", dll(&["gone.dll"], &[])),
            ("second.dll", dll(&["first.dll"], &[])),
        ]);
        assert_eq!(place.short("a.exe"), [is("gone.dll", "first.dll", true)]);
    }

    #[test]
    fn libraries_in_other_folders_of_the_program_are_there() {
        let place = Place::new(&[
            ("a.exe", pe(&["ext.dll"], &["plug.dll"]).build()),
            ("bin/x64/Ext.dll", dll(&[], &[])),
            ("plugins/plug.dll", dll(&[], &[])),
        ]);
        assert_eq!(place.missing("a.exe", &[]), []);
        // Only where Windows looks is it known which one is loaded, and what that one needs.
        fs::write(place.path("plugins/plug.dll"), dll(&["gone.dll"], &[])).unwrap();
        assert_eq!(place.missing("a.exe", &[]), []);
        let missing = place.missing("a.exe", &["plugins"]);
        assert_eq!((missing.len(), missing[0].dll.as_str()), (1, "gone.dll"));
    }

    #[test]
    fn a_library_for_other_programs_does_not_help() {
        let small = Pe {
            machine: 0x014c,
            dll: true,
            ..Pe::default()
        }
        .build();
        let place = Place::new(&[("a.exe", pe(&["fmod.dll"], &[]).build()), ("fmod.dll", small.clone())]);
        let missing = place.missing("a.exe", &[]);
        let why = Why::WrongArch {
            file: place.path("fmod.dll"),
            made_for: vec![Arch::X86],
        };
        assert_eq!((missing.len(), &missing[0].why, missing[0].at_start), (1, &why, true));
        // Windows goes on looking, and takes its own or one that fits.
        fs::write(place.path("a.exe"), pe(&["d3d12.dll"], &[]).build()).unwrap();
        fs::write(place.path("d3d12.dll"), small).unwrap();
        assert_eq!(place.missing("a.exe", &[]), []);
    }

    #[test]
    fn libraries_and_their_processors() {
        let of = |pe: Pe| {
            let place = Place::new(&[("a.dll", pe.build())]);
            made_for(&place.path("a.dll")).unwrap()
        };
        let machine = |machine| Pe {
            machine,
            ..Pe::default()
        };
        assert_eq!(of(machine(0x014c)), [Arch::X86]);
        assert_eq!(of(machine(0x8664)), [Arch::X64]);
        assert_eq!(of(machine(0xaa64)), [Arch::Arm64]);
        let both = |machine| Pe {
            arm_with_x64: true,
            ..Pe {
                machine,
                ..Pe::default()
            }
        };
        assert_eq!(of(both(0xaa64)), [Arch::Arm64, Arch::X64]);
        // Code of this kind calls itself x64.
        assert_eq!(of(both(0x8664)), [Arch::X64]);
        let dotnet = |dotnet_flags| Pe {
            machine: 0x014c,
            dotnet: true,
            dotnet_flags,
            ..Pe::default()
        };
        assert_eq!(of(dotnet(1)), [Arch::X86, Arch::X64, Arch::Arm64]);
        assert_eq!(of(dotnet(3)), [Arch::X86]);
        assert_eq!(of(dotnet(0)), [Arch::X86]);
    }

    #[test]
    fn debug_runtimes() {
        for yes in [
            "msvcr100d.dll",
            "msvcr71d.dll",
            "msvcrtd.dll",
            "msvcp140d.dll",
            "msvcp140_1d.dll",
            "msvcp140d_atomic_wait.dll",
            "vcruntime140d.dll",
            "vcruntime140_1d.dll",
            "ucrtbased.dll",
            "concrt140d.dll",
            "vccorlib140d.dll",
            "vcomp140d.dll",
            "mfc140d.dll",
            "mfc140ud.dll",
            "mfcm140ud.dll",
            "d3dx9d_43.dll",
        ] {
            assert!(is_debug_runtime(yes), "{yes}");
        }
        for no in [
            "msvcr100.dll",
            "msvcrt.dll",
            "msvcp140.dll",
            "msvcp140_atomic_wait.dll",
            "msvcp140_codecvt_ids.dll",
            "msvcp120_app.dll",
            "msvcp_win.dll",
            "vcruntime140_1.dll",
            "vcruntime140_threads.dll",
            "ucrtbase.dll",
            "ucrtbase_clr0400.dll",
            "mfc140.dll",
            "mfc140u.dll",
            "mfc140deu.dll",
            "mfcaptureengine.dll",
            "d3dx9_43.dll",
            "d3d11.dll",
            "sound.dll",
            "",
        ] {
            assert!(!is_debug_runtime(no), "{no}");
        }
        let place = Place::new(&[("a.exe", pe(&["VCRUNTIME140D.dll"], &[]).build())]);
        assert_eq!(place.missing("a.exe", &[])[0].why, Why::DebugRuntime);
    }

    #[test]
    fn batch_files_and_unreals_starter_lead_to_the_game() {
        let place = Place::new(&[
            ("Game.exe", pe(&["kernel32.dll"], &[]).build()),
            (
                "Game/Binaries/Win64/Game-Win64-Shipping.exe",
                pe(&["gone.dll"], &[]).build(),
            ),
            ("run.bat", b"start bin\\tool.exe -x".to_vec()),
            ("bin/tool.exe", pe(&["lost.dll"], &[]).build()),
        ]);
        assert_eq!(
            place.short("Game.exe"),
            [is("gone.dll", "Game-Win64-Shipping.exe", true)]
        );
        assert_eq!(place.short("run.bat"), [is("lost.dll", "tool.exe", true)]);
    }

    #[test]
    fn damaged_libraries_and_links() {
        let place = Place::new(&[
            ("a.exe", pe(&["bad.dll", "link.dll"], &[]).build()),
            ("bad.dll", b"MZ".to_vec()),
            ("other/real.dll", dll(&[], &[])),
        ]);
        std::os::unix::fs::symlink(place.path("other/real.dll"), place.path("link.dll")).unwrap();
        assert_eq!(place.short("a.exe"), [is("link.dll", "a.exe", true)]);
        let around = Around {
            root: place.0.path(),
            folders: &[],
            has: &|_, _| true,
        };
        assert!(needs(&place.path("bad.dll"), &around).is_err());
        assert!(needs(&place.path("none.exe"), &around).is_err());
    }

    #[test]
    fn the_files_of_its_own() {
        let place = Place::new(&[
            ("a.exe", pe(&["Engine.dll"], &[]).build()),
            ("Engine.dll", dll(&["kernel32.dll"], &["d3d12.dll"])),
            ("other.dll", dll(&[], &[])),
        ]);
        let files = own_files(&place.path("a.exe")).unwrap();
        let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["Engine.dll", "a.exe"]);
        assert_eq!(files[0].1.imports, ["kernel32.dll", "d3d12.dll"]);
    }
}
