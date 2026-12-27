//! A small Windows folder tree, like the one the engine makes.

use crate::{
    pe::Pe,
    registry::{Registry, Value},
};
use oc_model::Arch;
use std::{
    fs, io,
    os::unix::fs::{MetadataExt, symlink},
    path::{Path, PathBuf},
};

/// The engine's own programs that the fake ones know.
pub const PROGRAMS: [&str; 21] = [
    "cmd",
    "control",
    "explorer",
    "msiexec",
    "notepad",
    "plugplay",
    "reg",
    "regedit",
    "rpcss",
    "services",
    "start",
    "svchost",
    "taskmgr",
    "uninstaller",
    "wineboot",
    "winebrowser",
    "winecfg",
    "wineconsole",
    "winedbg",
    "winedevice",
    "winver",
];
const LIBRARIES: [&str; 8] = [
    "d3d11",
    "d3d9",
    "d3dx9_43",
    "kernel32",
    "mscoree",
    "msvcp140",
    "user32",
    "vcruntime140",
];

/// Makes the tree at `dest`, which may exist already.
pub fn create(dest: &Path) -> io::Result<()> {
    let c = dest.join("drive_c");
    let folders = [
        "opencross/home/tmp",
        "Program Files",
        "Program Files (x86)",
        "ProgramData/Microsoft/Windows/Start Menu/Programs",
        "users/Public/Desktop",
        "users/user/Desktop",
        "users/user/Documents",
        "users/user/Downloads",
        "users/user/Saved Games",
        "users/user/AppData/Local/Temp",
        "users/user/AppData/Roaming/Microsoft/Windows/Start Menu/Programs",
        "windows/system32",
        "windows/syswow64",
    ];
    for folder in folders {
        fs::create_dir_all(c.join(folder))?;
    }
    for (folder, arch) in [("system32", Arch::Arm64), ("syswow64", Arch::X86)] {
        let program = Pe::new(arch).builtin().build();
        let library = Pe::new(arch).dll().builtin().build();
        for name in PROGRAMS {
            fs::write(c.join(format!("windows/{folder}/{name}.exe")), &program)?;
        }
        for name in LIBRARIES {
            fs::write(c.join(format!("windows/{folder}/{name}.dll")), &library)?;
        }
    }
    fs::copy(c.join("windows/system32/explorer.exe"), c.join("windows/explorer.exe"))?;

    fs::create_dir_all(dest.join("dosdevices"))?;
    for (letter, target) in [("c:", "../drive_c"), ("z:", "/")] {
        match symlink(target, dest.join("dosdevices").join(letter)) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
    }
    let mut registry = Registry::default();
    let version = "Software\\Microsoft\\Windows NT\\CurrentVersion";
    registry
        .system
        .set(version, "ProductName", Value::Text("Windows 10 Pro".into()));
    registry.system.set(
        "Software\\Wow6432Node\\Microsoft\\Windows NT\\CurrentVersion",
        "CSDVersion",
        Value::Text("".into()),
    );
    registry
        .user
        .set("Control Panel\\Desktop", "LogPixels", Value::Dword(96));
    registry.user.add_key("Software\\Wine");
    registry.save(dest)?;
    fs::write(dest.join(".update-timestamp"), "disable\n")
}

/// The folder with the lock and the socket of the tree's server. Like the real engine's, its name comes from the tree's device
/// and inode.
pub fn server_folder(tree: &Path) -> io::Result<PathBuf> {
    let info = fs::metadata(tree)?;
    // SAFETY: a plain system call that cannot fail.
    let user = unsafe { libc::getuid() };
    // `/tmp` is a link, and the sandbox compares real paths.
    Ok(format!("/private/tmp/.wine-{user}/server-{:x}-{:x}", info.dev(), info.ino()).into())
}

/// Gives the tree these drive letters and `C:`, and no others.
pub fn set_drives(tree: &Path, drives: &[(char, &PathBuf)]) -> io::Result<()> {
    let folder = tree.join("dosdevices");
    for link in fs::read_dir(&folder)? {
        let link = link?;
        if link.file_name() != "c:" {
            fs::remove_file(link.path())?;
        }
    }
    for (letter, target) in drives {
        symlink(target, folder.join(format!("{}:", letter.to_ascii_lowercase())))?;
    }
    Ok(())
}

/// Where a Windows path is on the Mac, through the tree's drive letters and ignoring case. It need not exist.
/// None for a path without a drive letter, or with a letter the tree does not have.
pub fn to_mac(tree: &Path, windows: &str) -> Option<PathBuf> {
    let (drive, rest) = split_drive(windows)?;
    let link = tree.join("dosdevices").join(format!("{}:", drive.to_ascii_lowercase()));
    let root = link.parent()?.join(fs::read_link(&link).ok()?);
    let mut path = root.canonicalize().ok()?;
    for name in rest.split(['\\', '/']).filter(|name| !name.is_empty() && *name != ".") {
        if name == ".." {
            path.pop();
            continue;
        }
        let exact = path.join(name);
        path = match exact.symlink_metadata() {
            Ok(_) => exact,
            Err(_) => same_name(&path, name).unwrap_or(exact),
        };
    }
    Some(path)
}

fn same_name(folder: &Path, name: &str) -> Option<PathBuf> {
    let name = name.to_lowercase();
    let mut entries = fs::read_dir(folder).ok()?.flatten();
    entries
        .find(|e| e.file_name().to_string_lossy().to_lowercase() == name)
        .map(|e| e.path())
}

/// The Windows path of a file on the Mac; None when no drive letter leads there.
pub fn to_windows(tree: &Path, mac: &Path) -> Option<String> {
    let mac = mac.canonicalize().ok()?;
    let links = fs::read_dir(tree.join("dosdevices")).ok()?.flatten();
    let mut drives: Vec<_> = links
        .filter_map(|link| Some((link.file_name().into_string().ok()?, link.path().canonicalize().ok()?)))
        .collect();
    // The nearest folder first, so that `Z:` comes last.
    drives.sort_by_key(|(_, root)| std::cmp::Reverse(root.components().count()));
    let (letter, rest) = drives
        .iter()
        .find_map(|(letter, root)| Some((letter, mac.strip_prefix(root).ok()?)))?;
    Some(format!(
        "{}\\{}",
        letter.to_uppercase(),
        rest.to_str()?.replace('/', "\\")
    ))
}

/// `C:\a\b` gives `C` and `a\b`.
pub fn split_drive(windows: &str) -> Option<(char, &str)> {
    let mut chars = windows.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    let rest = chars.as_str().strip_prefix(':')?;
    let rest = rest.strip_prefix(['\\', '/'])?;
    Some((letter, rest))
}

/// `name.exe` of `C:\folder\name.exe`.
pub fn file_name(windows: &str) -> &str {
    windows.rsplit(['\\', '/']).next().unwrap_or(windows)
}

/// The engine's own helpers, which do not count as programs of the user.
pub fn is_system(image: &str, args: &[String]) -> bool {
    let name = file_name(image).to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    match name {
        "explorer" => args.iter().any(|a| a.to_lowercase().starts_with("/desktop")),
        "winedbg" => args == ["--command", "info wnd"],
        "oc-runner" => matches!(args, [service] if service.starts_with("--")),
        "services" | "winedevice" | "plugplay" | "svchost" | "rpcss" | "conhost" | "tabtip" | "wineboot" | "start" => {
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_both_ways() {
        let folder = tempfile::tempdir().unwrap();
        let tree = folder.path().canonicalize().unwrap().join("tree");
        create(&tree).unwrap();
        create(&tree).unwrap();
        let c = tree.join("drive_c");
        let cmd = to_mac(&tree, r"c:\Windows\SYSTEM32\cmd.exe").unwrap();
        assert_eq!(cmd.canonicalize().unwrap(), c.join("windows/system32/cmd.exe"));
        assert_eq!(to_mac(&tree, r"C:\New\file.txt").unwrap(), c.join("New/file.txt"));
        assert_eq!(to_mac(&tree, r"D:\a"), None);
        assert_eq!(to_mac(&tree, "cmd.exe"), None);
        assert_eq!(
            to_windows(&tree, &c.join("windows/explorer.exe")).unwrap(),
            r"C:\windows\explorer.exe"
        );
        assert!(
            to_windows(&tree, &folder.path().canonicalize().unwrap())
                .unwrap()
                .starts_with("Z:\\")
        );
        fs::remove_file(tree.join("dosdevices/z:")).unwrap();
        assert_eq!(to_windows(&tree, folder.path()), None);
    }

    #[test]
    fn system_programs() {
        assert!(is_system(r"C:\windows\system32\services.exe", &[]));
        assert!(is_system(r"C:\windows\explorer.exe", &["/desktop".into()]));
        assert!(!is_system(r"C:\windows\explorer.exe", &[]));
        assert!(!is_system(r"C:\Game\start-game.exe", &[]));
    }
}
