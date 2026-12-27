//! Microsoft's Visual C++ runtime. The engine has one of its own and prefers it, but its exceptions go wrong in some large
//! programs: an outer `__finally` runs before the inner `__except`. Microsoft's does not have that fault.

use crate::is_builtin;
use std::path::{Path, PathBuf};

/// For `rules.txt`: Microsoft's files where they are, and else the engine's.
pub(crate) const PREFERRED: &str = "vcruntime140,vcruntime140_1,msvcp140,msvcp140_1,msvcp140_2=n,b";

/// The files belong together: a program does not start with some of each kind.
const X64: [&str; 5] = ["vcruntime140", "vcruntime140_1", "msvcp140", "msvcp140_1", "msvcp140_2"];
const X86: [&str; 4] = ["vcruntime140", "msvcp140", "msvcp140_1", "msvcp140_2"];

/// How much of Microsoft's runtime for 64-bit programs a tree has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Share {
    Nothing,
    /// An installer brought what its program names, and trusted Windows to have the rest.
    Part,
    All,
}

pub fn microsofts_share(tree: &Path) -> Share {
    let count = |files: Vec<PathBuf>| files.iter().filter(|dll| dll.is_file() && !is_builtin(dll)).count();
    let (x64, x86) = (
        count(files(tree, "system32", &X64)),
        count(files(tree, "syswow64", &X86)),
    );
    match x64 {
        0 => Share::Nothing,
        5 if x86 == 0 || x86 == X86.len() => Share::All,
        _ => Share::Part,
    }
}

/// The engine's own files in the places of Microsoft's. One of them bears the version of Microsoft's newest, whose installer
/// leaves it there and puts the others around it.
pub fn stand_ins(tree: &Path) -> Vec<PathBuf> {
    let all = [files(tree, "system32", &X64), files(tree, "syswow64", &X86)].concat();
    all.into_iter().filter(|dll| is_builtin(dll)).collect()
}

fn files(tree: &Path, folder: &str, names: &[&str]) -> Vec<PathBuf> {
    let folder = tree.join("drive_c/windows").join(folder);
    names.iter().map(|name| folder.join(format!("{name}.dll"))).collect()
}

/// Does it run in .NET? That loads the engine's `icu.dll`, which cannot work with Microsoft's runtime.
pub fn is_dotnet(program: &Path) -> bool {
    let has_config = oc_inspect::dotnet_config(program).is_ok_and(|config| config.is_some());
    has_config || program.with_file_name("coreclr.dll").is_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use oc_model::Arch;
    use oc_testkit::Pe;
    use std::fs;

    #[test]
    fn the_files_count_only_together() {
        let folder = tempfile::tempdir().unwrap();
        let tree = &fs::canonicalize(folder.path()).unwrap();
        oc_testkit::tree::create(tree).unwrap();
        let put = |folder: &str, names: &[&str]| {
            for name in names {
                let file = tree.join(format!("drive_c/windows/{folder}/{name}.dll"));
                fs::write(file, Pe::new(Arch::X64).dll().build()).unwrap();
            }
        };
        assert_eq!(microsofts_share(tree), Share::Nothing, "only the engine's own");
        put("system32", &X64[..2]);
        assert_eq!(microsofts_share(tree), Share::Part);
        put("system32", &X64);
        assert_eq!(microsofts_share(tree), Share::All);
        put("syswow64", &X86[..1]);
        assert_eq!(
            microsofts_share(tree),
            Share::Part,
            "32-bit programs would get a mixture"
        );
        put("syswow64", &X86);
        assert_eq!(microsofts_share(tree), Share::All);
    }

    #[test]
    fn dotnet_shows_beside_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("New.exe");
        fs::write(&program, Pe::new(Arch::X64).build()).unwrap();
        assert!(!is_dotnet(&program));
        fs::write(folder.path().join("coreclr.dll"), "").unwrap();
        assert!(is_dotnet(&program), "it brings its own .NET");
        fs::remove_file(folder.path().join("coreclr.dll")).unwrap();
        fs::write(folder.path().join("New.runtimeconfig.json"), "{}").unwrap();
        assert!(is_dotnet(&program));
    }
}
