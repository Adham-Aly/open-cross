//! The links inside a tree: one per drive letter, and those that let programs find Wine Mono and the engine's fonts.
//!
//! Programs can put links of their own anywhere in the tree, so every folder is opened without following any.

use crate::io_error;
use oc_model::*;
use rustix::{
    fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags, mkdirat, openat, readlinkat, statat, symlinkat, unlinkat},
    io::Errno,
};
use std::{
    os::fd::{AsFd, OwnedFd},
    path::{Path, PathBuf},
};

/// macOS's fonts have to be on a drive, or no program made with .NET's WPF starts.
pub(crate) const FONTS: (char, &str) = ('Y', "/System/Library/Fonts");

/// Leaves `C:`, the fonts and the given drives, and no other.
pub(crate) fn set_drives(tree: &Path, drives: &[(char, PathBuf)]) -> Result<()> {
    let folder = open_folder(&tree.join("dosdevices"))?;
    let mut wanted = vec![
        ("c:".to_owned(), PathBuf::from("../drive_c")),
        ("y:".to_owned(), FONTS.1.into()),
    ];
    wanted.extend(
        drives
            .iter()
            .map(|(letter, path)| (format!("{}:", letter.to_ascii_lowercase()), path.clone())),
    );
    let mut found = Vec::new();
    for entry in Dir::read_from(&folder).map_err(|e| failed("listing the drives", e))? {
        let entry = entry.map_err(|e| failed("listing the drives", e))?;
        // `x:` is a drive, `x::` the disk behind it. Anything else, such as `com1`, is not ours.
        match entry.file_name().to_str() {
            Ok(name) if name.as_bytes().get(1) == Some(&b':') => found.push(name.to_owned()),
            _ => {}
        }
    }
    for name in found.iter().filter(|name| !wanted.iter().any(|(w, _)| w == *name)) {
        take_away(&folder, name)?;
    }
    for (name, target) in &wanted {
        put(&folder, name, target)?;
    }
    Ok(())
}

/// Wine accepts its .NET runtime only on a path with a drive letter, and the engine is on none.
pub(crate) fn link_mono(tree: &Path, mono: &Path) -> Result<()> {
    let windows = open_folder(&tree.join("drive_c/windows"))?;
    match mkdirat(&windows, "mono", Mode::from_raw_mode(0o755)) {
        Ok(()) | Err(Errno::EXIST) => {}
        Err(e) => return Err(failed("creating the Mono folder", e)),
    }
    let folder = openat(&windows, "mono", FOLDER, Mode::empty()).map_err(|e| failed("opening the Mono folder", e))?;
    // A real folder here is a Mono that somebody installed: it works as it is.
    let real =
        statat(&folder, MONO, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|s| FileType::from_raw_mode(s.st_mode).is_dir());
    if real { Ok(()) } else { put(&folder, MONO, mono) }
}
const MONO: &str = "mono-2.0";

/// The fonts of check marks, arrows and window buttons. As with macOS's, WPF programs end when one is on no drive.
const ENGINE_FONTS: [(&str, &str); 3] = [
    ("marlett.ttf", "Marlett"),
    ("symbol.ttf", "Symbol"),
    ("uno-fluentui-assets.ttf", "Symbols"),
];

/// Windows' own fonts under the names they have there, and what macOS calls the same ones. Windows' font functions find them on
/// the drive with macOS's fonts, but many games open `C:\windows\Fonts\arial.ttf` themselves. Unity's standard font is that
/// file: without it all its text stays away.
const MACS_FONTS: &[(&str, &str)] = &[
    ("arial.ttf", "Arial"),
    ("arialbd.ttf", "Arial Bold"),
    ("arialbi.ttf", "Arial Bold Italic"),
    ("ariali.ttf", "Arial Italic"),
    ("ariblk.ttf", "Arial Black"),
    ("comic.ttf", "Comic Sans MS"),
    ("comicbd.ttf", "Comic Sans MS Bold"),
    ("cour.ttf", "Courier New"),
    ("courbd.ttf", "Courier New Bold"),
    ("courbi.ttf", "Courier New Bold Italic"),
    ("couri.ttf", "Courier New Italic"),
    ("georgia.ttf", "Georgia"),
    ("georgiab.ttf", "Georgia Bold"),
    ("georgiai.ttf", "Georgia Italic"),
    ("georgiaz.ttf", "Georgia Bold Italic"),
    ("impact.ttf", "Impact"),
    ("micross.ttf", "Microsoft Sans Serif"),
    ("tahoma.ttf", "Tahoma"),
    ("tahomabd.ttf", "Tahoma Bold"),
    ("times.ttf", "Times New Roman"),
    ("timesbd.ttf", "Times New Roman Bold"),
    ("timesbi.ttf", "Times New Roman Bold Italic"),
    ("timesi.ttf", "Times New Roman Italic"),
    ("trebuc.ttf", "Trebuchet MS"),
    ("trebucbd.ttf", "Trebuchet MS Bold"),
    ("trebucbi.ttf", "Trebuchet MS Bold Italic"),
    ("trebucit.ttf", "Trebuchet MS Italic"),
    ("verdana.ttf", "Verdana"),
    ("verdanab.ttf", "Verdana Bold"),
    ("verdanai.ttf", "Verdana Italic"),
    ("verdanaz.ttf", "Verdana Bold Italic"),
    ("webdings.ttf", "Webdings"),
    ("wingding.ttf", "Wingdings"),
];

/// One that [`link_fonts`] links into `C:\windows\Fonts`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Font {
    pub(crate) file: &'static str,
    name: &'static str,
}
impl Font {
    /// What it is called in the registry.
    pub(crate) fn entry(&self) -> String {
        format!("{} (TrueType)", self.name)
    }
}

pub(crate) fn fonts() -> impl Iterator<Item = Font> {
    let all = ENGINE_FONTS.iter().chain(MACS_FONTS);
    all.map(|&(file, name)| Font { file, name })
}

/// `fonts`: the engine's folder with its own. A real file here is a font that somebody installed, and stays.
pub(crate) fn link_fonts(tree: &Path, fonts: &Path) -> Result<()> {
    let windows = open_folder(&tree.join("drive_c/windows"))?;
    match mkdirat(&windows, "Fonts", Mode::from_raw_mode(0o755)) {
        Ok(()) | Err(Errno::EXIST) => {}
        Err(e) => return Err(failed("creating the fonts folder", e)),
    }
    let folder = openat(&windows, "Fonts", FOLDER, Mode::empty()).map_err(|e| failed("opening the fonts folder", e))?;
    let macs = Path::new(FONTS.1).join("Supplemental");
    let engines = ENGINE_FONTS.iter().map(|(name, _)| (*name, fonts.join(name)));
    let macs = MACS_FONTS
        .iter()
        .map(|(name, font)| (*name, macs.join(format!("{font}.ttf"))));
    for (name, font) in engines.chain(macs) {
        let real = statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|s| !FileType::from_raw_mode(s.st_mode).is_symlink());
        if !real && font.is_file() {
            put(&folder, name, &font)?;
        }
    }
    Ok(())
}

const FOLDER: OFlags = OFlags::DIRECTORY.union(OFlags::NOFOLLOW_ANY).union(OFlags::CLOEXEC);

fn open_folder(path: &Path) -> Result<OwnedFd> {
    openat(CWD, path, FOLDER, Mode::empty()).map_err(|e| failed(&format!("opening {}", path.display()), e))
}

fn put(folder: impl AsFd, name: &str, target: &Path) -> Result<()> {
    if readlinkat(&folder, name, Vec::new()).is_ok_and(|now| now.to_str() == Ok(&*target.to_string_lossy())) {
        return Ok(());
    }
    take_away(&folder, name)?;
    symlinkat(target, &folder, name).map_err(|e| failed(&format!("linking {name}"), e))
}

fn take_away(folder: impl AsFd, name: &str) -> Result<()> {
    match unlinkat(folder, name, AtFlags::empty()) {
        Ok(()) | Err(Errno::NOENT) => Ok(()),
        Err(e) => Err(failed(&format!("removing the link {name}"), e)),
    }
}

fn failed(what: &str, e: Errno) -> OcError {
    match e {
        // A link in the way, or something else than the folder or link that belongs there.
        Errno::LOOP | Errno::NOTDIR | Errno::PERM | Errno::ISDIR => OcError::new(Code::BadData, format!("{what}: {e}")),
        _ => io_error(what, e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, fs, os::unix::fs::symlink};
    use tempfile::TempDir;

    fn tree() -> (TempDir, PathBuf) {
        let dir = TempDir::new().unwrap();
        let tree = dir.path().canonicalize().unwrap().join("tree");
        for folder in ["dosdevices", "drive_c/windows"] {
            fs::create_dir_all(tree.join(folder)).unwrap();
        }
        (dir, tree)
    }
    fn links(folder: &Path) -> BTreeMap<String, String> {
        let entries = fs::read_dir(folder).unwrap().map(|e| e.unwrap());
        entries
            .map(|e| {
                let target = fs::read_link(e.path()).unwrap();
                (
                    e.file_name().into_string().unwrap(),
                    target.to_str().unwrap().to_owned(),
                )
            })
            .collect()
    }
    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn exactly_the_wanted_drives() {
        let (_dir, tree) = tree();
        let devices = tree.join("dosdevices");
        for (name, target) in [
            ("c:", "/wrong"),
            ("z:", "/"),
            ("e:", "/Volumes/X"),
            ("e::", "/dev/disk9"),
            ("com1", "/dev/x"),
        ] {
            symlink(target, devices.join(name)).unwrap();
        }
        set_drives(&tree, &[('M', "/Users/x/Müsik".into())]).unwrap();
        assert_eq!(
            links(&devices),
            map(&[
                ("c:", "../drive_c"),
                ("com1", "/dev/x"),
                ("m:", "/Users/x/Müsik"),
                ("y:", FONTS.1)
            ])
        );
        set_drives(&tree, &[('D', "/Volumes/CD".into())]).unwrap();
        assert_eq!(
            links(&devices),
            map(&[
                ("c:", "../drive_c"),
                ("com1", "/dev/x"),
                ("d:", "/Volumes/CD"),
                ("y:", FONTS.1)
            ])
        );
    }

    #[test]
    fn a_planted_link_is_not_followed() {
        let (_dir, tree) = tree();
        let outside = tree.with_file_name("outside");
        fs::create_dir(&outside).unwrap();
        fs::remove_dir(tree.join("dosdevices")).unwrap();
        symlink(&outside, tree.join("dosdevices")).unwrap();
        assert_eq!(set_drives(&tree, &[]).unwrap_err().code, Code::BadData);
        symlink(&outside, tree.join("drive_c/windows/mono")).unwrap();
        assert_eq!(link_mono(&tree, Path::new("/mono")).unwrap_err().code, Code::BadData);
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn fonts_follow_the_engine_and_leave_installed_ones() {
        let (_dir, tree) = tree();
        let engine = |name: &str| {
            let fonts = tree.with_file_name(name);
            fs::create_dir(&fonts).unwrap();
            for (font, _) in &ENGINE_FONTS[..2] {
                fs::write(fonts.join(font), "").unwrap();
            }
            fonts
        };
        let (old, new) = (engine("old"), engine("new"));
        link_fonts(&tree, &old).unwrap();
        link_fonts(&tree, &new).unwrap();
        let folder = tree.join("drive_c/windows/Fonts");
        let to = |font: &str| new.join(font).to_str().unwrap().to_owned();
        let (macs, engines): (BTreeMap<_, _>, BTreeMap<_, _>) = links(&folder)
            .into_iter()
            .partition(|(_, font)| font.starts_with(FONTS.1));
        // The third is not in this engine.
        assert_eq!(
            engines,
            map(&[("marlett.ttf", &to("marlett.ttf")), ("symbol.ttf", &to("symbol.ttf"))])
        );
        // All of them are part of macOS.
        assert_eq!(macs.len(), MACS_FONTS.len());
        assert_eq!(macs["arial.ttf"], "/System/Library/Fonts/Supplemental/Arial.ttf");
        fs::remove_file(folder.join("symbol.ttf")).unwrap();
        fs::write(folder.join("symbol.ttf"), "installed").unwrap();
        link_fonts(&tree, &old).unwrap();
        assert_eq!(fs::read(folder.join("symbol.ttf")).unwrap(), b"installed");
    }

    #[test]
    fn mono_follows_the_engine() {
        let (_dir, tree) = tree();
        let folder = tree.join("drive_c/windows/mono");
        link_mono(&tree, Path::new("/old")).unwrap();
        link_mono(&tree, Path::new("/new")).unwrap();
        assert_eq!(links(&folder), map(&[("mono-2.0", "/new")]));
        fs::remove_file(folder.join("mono-2.0")).unwrap();
        fs::create_dir(folder.join("mono-2.0")).unwrap();
        link_mono(&tree, Path::new("/new")).unwrap();
        assert!(folder.join("mono-2.0").is_dir());
    }
}
