//! Places inside a tree, and walking through them.

use oc_bottles::{
    if_there,
    safe_fs::{self, Kind},
};
use oc_model::*;
use std::path::{Path, PathBuf};

/// Our own folder on the bottle's `C:` drive.
pub(crate) const OWN_FOLDER: &str = r"C:\opencross";
/// Where portable programs go.
pub(crate) const PROGRAMS: &str = r"C:\Programs";
/// The install source.
pub(crate) const SOURCE_LETTER: char = 'D';

pub(crate) fn drive_c(tree: &Path) -> PathBuf {
    tree.join("drive_c")
}
pub(crate) fn own_folder(tree: &Path) -> PathBuf {
    drive_c(tree).join("opencross")
}

/// Files below `folder` as relative paths, sorted, without following links. Empty when the folder is missing.
pub(crate) fn files_below(folder: &Path, depth: usize, limit: usize) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut open = vec![(PathBuf::new(), 0)];
    while let Some((relative, level)) = open.pop() {
        for (name, kind) in if_there(safe_fs::list(&folder.join(&relative)))?.unwrap_or_default() {
            match kind {
                Kind::Folder if level < depth => open.push((relative.join(name), level + 1)),
                Kind::File if files.len() < limit => files.push(relative.join(name)),
                Kind::File => {
                    tracing::warn!(folder = %folder.display(), "more than {limit} files, the rest is left out");
                    return Ok(files);
                }
                _ => {}
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Is the program installed, rather than a part of Windows, of ours, of an installer or something temporary?
/// Only judges the path.
pub(crate) fn is_program_place(windows: &str) -> bool {
    let path = windows.to_lowercase().replace('/', "\\");
    let Some((drive, rest)) = path.split_once(":\\") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('\\').collect();
    let installer_store = parts
        .iter()
        .any(|p| ["installshield installation information", "package cache"].contains(p));
    let temporary = parts[..parts.len() - 1].iter().any(|p| ["temp", "tmp"].contains(p));
    drive.len() == 1
        && drive != "d"
        && !installer_store
        && !temporary
        && !["windows", "opencross", "programdata"].contains(&parts[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places() {
        for program in [
            r"C:\Program Files\App\app.exe",
            r"C:\Program Files (x86)\Temperature\t.exe",
            r"c:/Games/x.exe",
            r"G:\Steam\steam.exe",
            r"C:\users\user\AppData\Local\Programs\Code\Code.exe",
            r"C:\Programs\temp",
        ] {
            assert!(is_program_place(program), "{program}");
        }
        for other in [
            r"C:\windows\system32\msiexec.exe",
            r"C:\OpenCross\oc-runner.exe",
            r"C:\users\user\AppData\Local\Temp\is-1.tmp\setup.tmp",
            r"C:\ProgramData\Package Cache\{1}\vc.exe",
            r"C:\Program Files (x86)\InstallShield Installation Information\{1}\setup.exe",
            r"D:\setup.exe",
            "",
            "app.exe",
        ] {
            assert!(!is_program_place(other), "{other}");
        }
    }

    #[test]
    fn walking_stays_inside() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("a/b/c")).unwrap();
        std::fs::write(root.join("a/b/c/deep"), "").unwrap();
        std::fs::write(root.join("a/one"), "").unwrap();
        std::fs::write(root.join("two"), "").unwrap();
        std::os::unix::fs::symlink("/etc", root.join("a/link")).unwrap();
        let names = |depth, limit| files_below(&root, depth, limit).unwrap().len();
        assert_eq!(names(8, 100), 3);
        assert_eq!(names(1, 100), 2);
        assert_eq!(names(8, 1), 1);
        assert_eq!(files_below(&root.join("none"), 1, 1).unwrap(), Vec::<PathBuf>::new());
    }
}
