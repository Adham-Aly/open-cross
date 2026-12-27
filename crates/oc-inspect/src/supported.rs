//! The one list of what can be added. The file window, the check while something is dragged, and the words that tell people
//! about it are all made from it.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Given {
    /// Also most installers.
    Program,
    Installer,
    /// Starts a program beside it.
    Script,
    Archive,
    Disc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileType {
    /// Lower case, without the dot.
    pub ending: &'static str,
    pub is: Given,
    /// Named where people read what they can add. The others work as well, but few know them.
    pub is_named: bool,
}

/// Besides these, a folder that holds one of them can be added.
pub const SUPPORTED: [FileType; 10] = [
    named("exe", Given::Program),
    named("msi", Given::Installer),
    other("bat", Given::Script),
    other("cmd", Given::Script),
    named("zip", Given::Archive),
    named("7z", Given::Archive),
    named("rar", Given::Archive),
    other("lzh", Given::Archive),
    other("lha", Given::Archive),
    named("iso", Given::Disc),
];

const fn named(ending: &'static str, is: Given) -> FileType {
    FileType {
        ending,
        is,
        is_named: true,
    }
}
const fn other(ending: &'static str, is: Given) -> FileType {
    FileType {
        ending,
        is,
        is_named: false,
    }
}

/// By its name only. None for everything that cannot be added.
pub fn supported(file: &Path) -> Option<Given> {
    let ending = file.extension()?;
    let known = SUPPORTED.iter().find(|t| ending.eq_ignore_ascii_case(t.ending))?;
    Some(known.is)
}

/// For a sentence: “.zip, .7z, .rar”.
pub fn endings_of(is: Given) -> String {
    let endings: Vec<String> = SUPPORTED
        .iter()
        .filter(|t| t.is == is && t.is_named)
        .map(|t| format!(".{}", t.ending))
        .collect();
    endings.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn by_name() {
        assert_eq!(supported(Path::new("/a/Setup.EXE")), Some(Given::Program));
        assert_eq!(supported(Path::new("Game.7z")), Some(Given::Archive));
        for no in ["exe", "a.dmg", "a.exe.txt", ""] {
            assert_eq!(supported(Path::new(no)), None, "{no}");
        }
        assert_eq!(endings_of(Given::Archive), ".zip, .7z, .rar");
        assert_eq!(endings_of(Given::Script), "");
    }
}
