//! Whose a file beside a program is, and which of two stays. Names tell something, times tell something, and size alone tells
//! nothing: a saved world can be larger than the game.

use crate::safe_fs::Metadata;
use std::{ffi::OsStr, path::Path};

/// Files of programs. They come with the next install, and are no use without it.
const PROGRAM_FILES: [&str; 6] = ["exe", "dll", "sys", "msi", "lnk", "url"];
/// A changed file that is larger was often downloaded by the program itself.
pub(crate) const LARGE: u64 = 100_000_000;

/// Does its name, or that of a folder it is in, say that it holds what somebody has reached? `path` is below the folder of the
/// program, whose own name says nothing.
pub fn is_save(path: &Path) -> bool {
    const FOLDERS: [&str; 6] = [
        "mygames",
        "userdata",
        "profile",
        "profiles",
        "playerdata",
        "screenshots",
    ];
    let is_users = |folder: &OsStr| folder.to_str().is_some_and(|f| FOLDERS.contains(&plain(f).as_str()));
    is_named_as_save(path) || !is_program_file(path) && path.parent().into_iter().flatten().any(is_users)
}

/// The same by names that are used for nothing else.
pub(crate) fn is_named_as_save(path: &Path) -> bool {
    const ENDINGS: [&str; 7] = ["sav", "save", "savegame", "savedgame", "sl2", "srm", "state"];
    let mut names = path.iter().filter_map(|n| n.to_str());
    !is_program_file(path) && (has_ending(path, &ENDINGS) || names.any(|n| plain(n).starts_with("save")))
}

fn plain(name: &str) -> String {
    let letters = name.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

/// Does it hold settings, by its name?
pub fn is_setting(path: &Path) -> bool {
    has_ending(path, &["ini", "cfg", "conf", "config", "properties", "settings"])
}

pub(crate) fn is_program_file(path: &Path) -> bool {
    has_ending(path, &PROGRAM_FILES)
}

pub(crate) fn is_shortcut(path: &Path) -> bool {
    has_ending(path, &["lnk", "url"])
}

/// Might it as well be something that the program has downloaded? Only then is its size a reason to ask.
pub(crate) fn may_be_a_download(path: &Path, size: u64) -> bool {
    size > LARGE && !is_save(path) && !is_setting(path)
}

fn has_ending(path: &Path, endings: &[&str]) -> bool {
    path.extension()
        .is_some_and(|e| endings.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// When an archive says nothing about dates, those of its files are minutes apart, as they were written.
const UNPACKING: u64 = 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wins {
    Persons,
    /// What the person has goes to a place of its own.
    New,
}

/// A file that the person or the program has written, and one of the same name in another copy of the program, which `path`
/// is below. `newest_other` is the last change among those files of that copy that are no saves.
///
/// The person's file wins, with two exceptions: a save that somebody has played further in the other copy, and a large file
/// that says nothing about itself and is older than the other, which was a download for an earlier version.
pub fn wins(path: &Path, persons: Metadata, new: Metadata, newest_other: u64) -> Wins {
    let is_newer = new.modified > persons.modified;
    let was_played = is_save(path) && new.modified > newest_other.saturating_add(UNPACKING);
    if is_newer && (was_played || may_be_a_download(path, persons.size)) {
        Wins::New
    } else {
        Wins::Persons
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safe_fs::Kind;

    #[test]
    fn names() {
        for save in [
            "Saves/slot 1.dat",
            "Game/Saved/Config/x",
            "save_games/a/b.bin",
            "savegame.dat",
            "SAVE01.BIN",
            "world/one.SAV",
            "User Data/x.json",
            "Profiles/adam",
        ] {
            assert!(is_save(Path::new(save)), "{save}");
        }
        for other in [
            "data.pak",
            "Data/level1",
            "Saves/x.dll",
            "SaveEditor.exe",
            "options.ini",
            "unsaved",
            "",
        ] {
            assert!(!is_save(Path::new(other)), "{other}");
        }
        assert!(is_setting(Path::new("a/Options.INI")) && !is_setting(Path::new("a.ini/x")));
    }

    #[test]
    fn who_wins() {
        let file = |size, modified| Metadata {
            kind: Kind::File,
            size,
            modified,
        };
        let is = |path: &str, persons, new, other| wins(Path::new(path), persons, new, other);
        // The date of the copy itself is no reason to give it the last word.
        assert_eq!(is("saves/1.sav", file(5, 100), file(5, 200), 200), Wins::Persons);
        assert_eq!(is("options.ini", file(5, 100), file(5, 300), 200), Wins::Persons);
        assert_eq!(is("score", file(5, 100), file(5, 300), 200), Wins::Persons);
        // Played on another computer since.
        assert_eq!(is("saves/1.sav", file(5, 100), file(5, 9_000), 200), Wins::New);
        assert_eq!(is("saves/1.sav", file(5, 100), file(5, 900), 200), Wins::Persons);
        assert_eq!(is("saves/1.sav", file(5, 9_001), file(5, 9_000), 200), Wins::Persons);
        let large = LARGE + 1;
        assert_eq!(is("data.pak", file(large, 100), file(5, 200), 200), Wins::New);
        assert_eq!(is("world.dat", file(large, 300), file(5, 200), 200), Wins::Persons);
        assert_eq!(is("saves/world", file(large, 100), file(5, 200), 200), Wins::Persons);
    }
}
