//! Why a program did not start, by its log and its files, and what may help.

use crate::tried;
use oc_bottles::safe_fs::{self, Kind};
use oc_engine::paths::{find_dll, to_mac};
use oc_inspect::{Around, Missing, Why};
use oc_model::*;
use std::path::{Path, PathBuf};

/// Windows' numbers for a DLL that is not there: when a program first uses it, and when it is loaded.
const NOT_FOUND_LATER: u32 = 0xc06d_007e;
const NOT_FOUND: u32 = 0xc000_0135;
/// How the names of the libraries begin that draw with the graphics chip.
const GRAPHICS: [&str; 5] = ["d3d", "dxgi", "ddraw", "opengl32", "vulkan-1"];

/// What the program's own files say.
pub struct Evidence {
    /// None when there is no file, as for Steam's games.
    pub program: Option<PeInfo>,
    /// The program and the DLLs of its own that it loads, by file name.
    pub files: Vec<(String, PeInfo)>,
    /// What it asks for and is nowhere, first what it cannot start without.
    pub missing: Vec<Missing>,
    /// Files and folders without which it is not whole, although it asks Windows for none of them.
    pub parts: Vec<String>,
    /// Components of Microsoft's that it lacks.
    pub components: Vec<String>,
}

impl Evidence {
    /// Reads the files of the program in the bottle's live tree. What cannot be read says nothing.
    pub fn of(l: &Layout, b: &BottleFile, p: &ProgramEntry) -> Self {
        let mut found = Self {
            program: None,
            files: Vec::new(),
            missing: Vec::new(),
            parts: Vec::new(),
            components: Vec::new(),
        };
        let Target::Windows { path } = &p.target else {
            return found;
        };
        // A link in the tree could lead anywhere.
        let mac = |windows: &str| to_mac(b, l, b.live_tree, windows);
        let Some(file) = mac(path).filter(|f| safe_fs::open_read(f).is_ok()) else {
            return found;
        };
        found.program = or_log("the program", oc_inspect::whole_info(&file)).or_else(|| found.program.take());
        found.files = or_log("the program's DLLs", oc_inspect::own_files(&file)).unwrap_or_default();
        found.missing = or_log("what it needs", missing(l, b, p, &file)).unwrap_or_default();
        found.parts = or_log("which parts it has", oc_inspect::missing_parts(&file)).unwrap_or_default();
        found.components = missing_dotnet(l, b, p, &file).into_iter().collect();
        for m in &found.missing {
            if let Some(id) = oc_help::component_for(&m.dll, p.arch)
                && !found.components.iter().any(|c| c == id)
            {
                found.components.push(id.to_owned());
            }
        }
        found.components.retain(|id| !b.runtimes.contains_key(id));
        found
    }

    /// Missing files and folders that only the program's maker has, and without which it cannot start.
    pub fn files_of_its_own(&self, arch: Arch) -> Vec<String> {
        let is_own =
            |m: &&Missing| m.at_start && matches!(m.why, Why::Absent) && oc_help::component_for(&m.dll, arch).is_none();
        let dlls = self.missing.iter().filter(is_own).map(|m| &m.dll);
        let mut names: Vec<String> = Vec::new();
        for name in self.parts.iter().chain(dlls) {
            if !names.iter().any(|known| known.eq_ignore_ascii_case(name)) {
                names.push(name.clone());
            }
        }
        names
    }
}

fn or_log<T>(what: &str, read: Result<T>) -> Option<T> {
    read.inspect_err(|e| tracing::warn!("cannot read {what}: {e}")).ok()
}

fn missing(l: &Layout, b: &BottleFile, p: &ProgramEntry, file: &Path) -> Result<Vec<Missing>> {
    let tree = l.tree(b.id, b.live_tree);
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let searched = oc_shell::search_folders(&tree, &name).unwrap_or_else(|e| {
        tracing::warn!("where Windows looks for DLLs is unknown: {e}");
        Vec::new()
    });
    let folders: Vec<PathBuf> = searched
        .iter()
        .chain([&p.work_dir])
        .filter(|f| !f.is_empty())
        .filter_map(|f| to_mac(b, l, b.live_tree, f))
        .collect();
    let around = Around {
        root: &oc_archive::root_of(file, &tree.join("drive_c")),
        folders: &folders,
        has: &|dll, arch| engine_has(dll, arch) || !find_dll(b, l, b.live_tree, "", arch, dll).is_empty(),
    };
    oc_inspect::needs(file, &around)
}

/// Libraries of the engine that lie outside of the Windows folders.
pub fn engine_has(dll: &str, arch: Arch) -> bool {
    arch == Arch::X64 && dll.eq_ignore_ascii_case("d3d12.dll")
}

/// Do the program or its own DLLs use Direct3D, OpenGL or Vulkan? Then an empty window is no intention.
pub fn uses_graphics(l: &Layout, b: &BottleFile, p: &ProgramEntry) -> bool {
    let Target::Windows { path } = &p.target else {
        return false;
    };
    let file = to_mac(b, l, b.live_tree, path).filter(|f| safe_fs::open_read(f).is_ok());
    let files = file.and_then(|f| or_log("the program's DLLs", oc_inspect::own_files(&f)));
    let is_one = |dll: &String| GRAPHICS.iter().any(|start| dll.to_lowercase().starts_with(start));
    let uses = |(_, pe): &(String, PeInfo)| pe.imports.iter().chain(&pe.delay_imports).any(is_one);
    files.is_some_and(|all| all.iter().any(uses))
}

fn missing_dotnet(l: &Layout, b: &BottleFile, p: &ProgramEntry, file: &Path) -> Option<String> {
    let config = or_log("which .NET it needs", oc_inspect::dotnet_config(file))??;
    let versions = |folder: &str| {
        let entries = to_mac(b, l, b.live_tree, folder).and_then(|f| safe_fs::list(&f).ok());
        let folders = entries.into_iter().flatten().filter(|(_, kind)| *kind == Kind::Folder);
        folders.map(|(name, _)| name).collect()
    };
    oc_help::missing_dotnet(p.arch, &config, &versions)
}

/// The best explanation. The logs come first; where they are silent or name only a number, the files say which DLL that was.
/// `not_loaded`: the program's exit code means that a DLL was not there.
pub fn cause(logs: &[&Path], e: &Evidence, not_loaded: bool) -> Option<StartFailure> {
    let said = oc_help::start_failure(logs, &e.files);
    let nameless = match &said {
        Some(f) => f.cause == Cause::Crash && matches!(f.exception, Some(NOT_FOUND | NOT_FOUND_LATER)),
        None => not_loaded,
    };
    if !nameless {
        return said;
    }
    let exception = said.as_ref().and_then(|f| f.exception);
    let message = said.as_ref().and_then(|f| f.said.clone());
    // One that is missing at the start is never reached by a program that runs already.
    let wanted = |m: &&Missing| match exception {
        Some(NOT_FOUND_LATER) => !m.at_start,
        _ => m.at_start,
    };
    let Some(m) = e.missing.iter().find(wanted) else {
        return said;
    };
    let needed_by = m.asked_by.file_name().map(|n| n.to_string_lossy().to_lowercase());
    let cause = match m.why {
        Why::WrongArch { .. } => Cause::WrongArchitecture {
            dll: m.dll.clone(),
            needed_by,
        },
        Why::Absent | Why::DebugRuntime => Cause::MissingDll {
            dll: m.dll.clone(),
            needed_by,
            delayed: !m.at_start,
        },
    };
    Some(StartFailure {
        exception,
        place: said.and_then(|f| f.place),
        cause,
        said: message,
    })
}

/// What to try next, or None: what did not help this program before, or what the person took back, is not tried again.
/// `b` holds the person's own settings.
pub fn next(
    b: &BottleFile,
    p: &ProgramEntry,
    known: &StartFile,
    why: &StartFailure,
    e: &Evidence,
    logs: &[&Path],
) -> Option<Remedy> {
    let program = e.program.as_ref()?;
    let used: Vec<&Remedy> = known.failed.iter().chain(&known.declined).collect();
    let declined = known
        .declined
        .iter()
        .map(|r| r.id)
        .filter(|id| *id != FixId::AddRuntime);
    let tried: Vec<FixId> = tried(known).into_iter().chain(declined).collect();
    let mut components = e.components.clone();
    components.retain(|id| !used.iter().any(|r| r.runtime.as_ref() == Some(id)));
    oc_help::remedy(b, (p, &tried), program, &e.files, logs, why, &components).filter(|r| !used.contains(&r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oc_testkit::Pe;
    use std::fs;

    /// The question before a program is added names the same.
    #[test]
    fn a_folder_that_a_game_lacks_is_named_as_well() {
        let dir = tempfile::tempdir().unwrap();
        let l = Layout::inside(dir.path());
        let mut b = oc_testkit::bottle("Moss");
        b.programs.push(oc_testkit::program("Moss", r"C:\Moss\Moss.exe"));
        let folder = l.tree(b.id, b.live_tree).join("drive_c/Moss");
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("Moss.exe"),
            Pe::new(Arch::X64).imports("unityplayer.dll").build(),
        )
        .unwrap();
        let lacks = || Evidence::of(&l, &b, &b.programs[0]).files_of_its_own(Arch::X64);
        assert_eq!(lacks(), ["Moss_Data", "unityplayer.dll"]);
        fs::create_dir(folder.join("Moss_Data")).unwrap();
        assert_eq!(lacks(), ["unityplayer.dll"]);
    }
}
