//! Gives a folder an icon of its own, as Finder does for "Get Info": in a hidden file inside it and a mark on the folder.
//!
//! The Dock shows the picture that the engine hands it. Everything else that shows an icon of a running program, such as Stage
//! Manager, asks for the icon of its app, and for macOS that is the folder it was started from. Stage Manager may not look into
//! that folder either, and then macOS draws a folder with a red badge. An icon of its own is shown to everybody.

use oc_bottles::safe_fs;
use oc_model::*;
use rustix::fs::{XattrFlags, getxattr, setxattr};
use std::path::Path;

/// macOS looks for exactly this name.
const FILE: &str = "Icon\r";
const CONTENT: &str = "com.apple.ResourceFork";
const MARKS: &str = "com.apple.FinderInfo";
/// Bits of the second byte group in `MARKS`.
const HAS_ICON: u8 = 0x04;
const IS_HIDDEN: u8 = 0x40;
/// Of an `.icns` file. The largest that this app makes has a tenth of it.
const LIMIT: u64 = 8 << 20;

pub fn give(folder: &Path, icns: &Path) -> Result<()> {
    let wanted = resource(&safe_fs::read(icns, LIMIT)?);
    let file = folder.join(FILE);
    if !(has(&file, CONTENT, &wanted) && has(folder, MARKS, &marks(HAS_ICON))) {
        safe_fs::remove(&file)?;
        drop(safe_fs::create(&file)?);
        set(&file, CONTENT, &wanted)?;
        set(&file, MARKS, &marks(IS_HIDDEN))?;
        set(folder, MARKS, &marks(HAS_ICON))?;
    }
    Ok(())
}

fn has(path: &Path, name: &str, wanted: &[u8]) -> bool {
    let mut now = vec![0; wanted.len() + 1];
    getxattr(path, name, &mut now).is_ok_and(|length| now[..length] == *wanted)
}

fn set(path: &Path, name: &str, value: &[u8]) -> Result<()> {
    setxattr(path, name, value, XattrFlags::empty())
        .map_err(|e| OcError::new(Code::Internal, format!("{}: cannot set {name}", path.display())).caused_by(e))
}

fn marks(bit: u8) -> [u8; 32] {
    let mut marks = [0; 32];
    marks[8] = bit;
    marks
}

/// A resource file with one entry, the way classic Mac OS laid it out: a head, the data, and a map of it.
fn resource(icns: &[u8]) -> Vec<u8> {
    const DATA: u32 = 256;
    const MAP: u32 = 50;
    /// The number under which macOS looks for a folder's own icon.
    const ID: i16 = -16455;
    let length = icns.len() as u32;
    let places = [DATA, DATA + 4 + length, 4 + length, MAP]
        .map(u32::to_be_bytes)
        .concat();
    let mut file = places.clone();
    file.resize(DATA as usize, 0);
    file.extend(length.to_be_bytes());
    file.extend(icns);
    file.extend(places);
    // Eight bytes that only mean something in memory. Where the list of kinds and that of names begin.
    file.extend([0; 8]);
    file.extend([28_u16, MAP as u16].map(u16::to_be_bytes).concat());
    // One kind, with one entry, whose place is ten bytes after this list begins.
    file.extend(0_u16.to_be_bytes());
    file.extend(b"icns");
    file.extend([0_u16, 10].map(u16::to_be_bytes).concat());
    // Its number, no name, no marks, at the beginning of the data.
    file.extend(ID.to_be_bytes());
    file.extend([0xff, 0xff]);
    file.extend([0; 8]);
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_folder_gets_an_icon_and_a_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, icon) = (
            dir.path().canonicalize().unwrap().join("app"),
            dir.path().join("a.icns"),
        );
        fs::create_dir(&folder).unwrap();
        fs::write(&icon, "icns: one").unwrap();
        give(&folder, &icon).unwrap();
        let file = folder.join(FILE);
        let made = || fs::metadata(&file).unwrap().created().unwrap();
        let first = made();
        assert!(has(&file, CONTENT, &resource(b"icns: one")) && has(&folder, MARKS, &marks(HAS_ICON)));
        give(&folder, &icon).unwrap();
        assert_eq!(made(), first);
        fs::write(&icon, "icns: another").unwrap();
        give(&folder, &icon).unwrap();
        assert!(has(&file, CONTENT, &resource(b"icns: another")));
        assert!(give(&folder, &dir.path().join("none")).is_err());
    }

    /// The system's own reader of such files finds it.
    #[test]
    fn macos_understands_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("icon.rsrc");
        fs::write(&file, resource(b"0123456789abcdef")).unwrap();
        let read = std::process::Command::new("/usr/bin/xcrun")
            .args(["DeRez", "-useDF"])
            .arg(&file)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&read.stdout).into_owned();
        assert!(
            text.starts_with("data 'icns' (-16455) {") && text.contains("3031 3233 3435 3637"),
            "{read:?}"
        );
    }
}
