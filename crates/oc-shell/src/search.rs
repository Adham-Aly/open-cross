//! Where Windows looks for the libraries of a program, besides its own folder and those of Windows itself.

use crate::{
    registry::{RegKey, RegValue, Registry},
    windows::{View, expand, is_full_path, same_name},
};
use oc_model::Result;
use std::path::Path;

const FOR_ALL: &str = "\\Control\\Session Manager\\Environment";
const FOR_USER: &str = "Environment";
const OF_PROGRAMS: [&str; 2] = [
    "Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\",
    "Software\\Wow6432Node\\Microsoft\\Windows\\CurrentVersion\\App Paths\\",
];
const WINDOWS: &str = "C:\\windows";

/// The Windows paths of these folders: what was registered for a program of this name, then `PATH`. From `system.reg` and
/// `user.reg` of a stopped tree.
pub fn search_folders(tree: &Path, exe_name: &str) -> Result<Vec<String>> {
    let (mut own, mut general) = (Vec::new(), Vec::new());
    for file in ["system.reg", "user.reg"] {
        for key in Registry::open(tree, file)?.keys() {
            let is_for_program = OF_PROGRAMS.iter().any(|parent| {
                let name = key.path.get(parent.len()..).unwrap_or_default();
                same_name(name, exe_name)
                    && key
                        .path
                        .get(..parent.len())
                        .is_some_and(|start| same_name(start, parent))
            });
            if is_for_program {
                add(&key, &mut own);
            } else if same_name(&key.path, FOR_USER) || ends_with(&key.path, FOR_ALL) {
                add(&key, &mut general);
            }
        }
    }
    let mut found: Vec<String> = Vec::new();
    for folder in own.into_iter().chain(general) {
        let is_windows = same_name(&folder, WINDOWS) || starts_with(&folder, &format!("{WINDOWS}\\"));
        if !is_windows && !found.iter().any(|known| same_name(known, &folder)) {
            found.push(folder);
        }
    }
    Ok(found)
}

fn add(key: &RegKey, folders: &mut Vec<String>) {
    let Some(RegValue::Text(list) | RegValue::Expand(list)) = key.value("Path") else {
        return;
    };
    let all = list
        .split(';')
        .map(|folder| expand(folder.trim().trim_matches('"'), View::Bits64));
    let all = all.map(|folder| folder.trim_end_matches('\\').to_owned());
    folders.extend(all.filter(|folder| is_full_path(folder)));
}

fn starts_with(text: &str, start: &str) -> bool {
    text.get(..start.len()).is_some_and(|there| same_name(there, start))
}

fn ends_with(text: &str, end: &str) -> bool {
    let at = text.len().checked_sub(end.len());
    at.and_then(|at| text.get(at..))
        .is_some_and(|there| same_name(there, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn registered_folders_come_before_path() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            fs::write(dir.path().join(name), format!("WINE REGISTRY Version 2\n\n{text}")).unwrap();
        };
        write(
            "system.reg",
            r#"[Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\Game.exe] 1
@="C:\\Games\\Game.exe"
"Path"="C:\\Games\\lib;C:\\Games\\more\\"

[Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\Other.exe] 1
"Path"="C:\\Other"

[System\\ControlSet001\\Control\\Session Manager\\Environment] 1
"PATH"=str(2):"%SystemRoot%\\system32;C:\\WINDOWS;%ProgramFiles%\\Tool\\bin;relative;;\"C:\\q r\""
"#,
        );
        write(
            "user.reg",
            r#"[Environment] 1
"path"="C:\\games\\lib;D:\\mine"
"#,
        );
        let found = search_folders(dir.path(), "GAME.exe").unwrap();
        let expected = [
            r"C:\Games\lib",
            r"C:\Games\more",
            r"C:\Program Files\Tool\bin",
            r"C:\q r",
            r"D:\mine",
        ];
        assert_eq!(found, expected);
        assert_eq!(search_folders(dir.path(), "none.exe").unwrap().len(), 4);
        fs::remove_file(dir.path().join("user.reg")).unwrap();
        assert!(search_folders(dir.path(), "none.exe").is_err());
    }
}
