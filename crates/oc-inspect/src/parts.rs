//! Archives in several files: `Game.part1.rar`, `Game.rar` with `Game.r00`, `Game.7z.001`. Their names alone tell which files
//! belong together.

use crate::error;
use oc_model::Result;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// The files of one archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parts {
    /// Those that are there, the first part first.
    pub files: Vec<PathBuf>,
    /// The first name that is missing among them.
    pub missing: Option<String>,
    /// The name that a part behind the last one would have.
    pub next: String,
    /// The archive was cut through anywhere: `Game.7z.001`. RAR's own parts each have a head.
    pub is_cut: bool,
}

/// By its name only. The first part of an old archive, `Game.rar`, looks like any other one and is none.
pub fn is_archive_part(name: &str) -> bool {
    Part::of(name).is_some_and(|part| !matches!((part.kind, part.number), (Kind::OldRar, 0)))
}

/// The archive that a file belongs to, whichever part of it this is. None when its name is not that of a part, and for
/// everything that never has parts.
pub fn archive_parts(file: &Path) -> Result<Option<Parts>> {
    let name = |path: &Path| path.file_name().and_then(|n| n.to_str()).map(String::from);
    let Some(given) = name(file) else { return Ok(None) };
    let Some(part) = Part::of(&given) else { return Ok(None) };
    let folder = file.parent().unwrap_or(Path::new("."));
    let mut there = BTreeMap::from([(part.number, file.to_path_buf())]);
    for entry in fs::read_dir(folder).map_err(|e| error::cannot_open(folder, e))? {
        let path = entry.map_err(error::unreadable)?.path();
        let Some(name) = name(&path) else { continue };
        let other = Part::of(&name).filter(|other| part.is_beside(other));
        if let Some(other) = other
            && path.is_file()
        {
            there.entry(other.number).or_insert(path);
        }
    }
    let gap = (0..).find(|number| !there.contains_key(number)).unwrap_or_default();
    let last = there.keys().next_back().copied().unwrap_or_default();
    Ok(Some(Parts {
        missing: (gap < last).then(|| part.name(gap)),
        next: part.name(last + 1),
        is_cut: matches!(part.kind, Kind::Cut { .. }),
        files: there.into_values().collect(),
    }))
}

/// The path that the archive would have in one piece: `Game.rar` for `Game.part01.rar`, `Game.7z` for `Game.7z.001`.
pub(crate) fn as_one(file: &Path) -> PathBuf {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    match Part::of(name) {
        Some(Part {
            stem,
            kind: Kind::Cut { ending },
            ..
        }) => file.with_file_name(format!("{stem}.{ending}")),
        Some(part) => file.with_file_name(format!("{}.rar", part.stem)),
        None => file.to_path_buf(),
    }
}

/// One of the parts that only the first one's first bytes describe, `Game.7z.002`.
pub(crate) fn is_cut_through(name: &str) -> bool {
    Part::of(name).is_some_and(|part| matches!(part.kind, Kind::Cut { .. }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind<'a> {
    /// `.part1.rar`, with this many digits at least.
    Rar { digits: usize },
    /// `.rar`, `.r00` to `.r99`, `.s00` and so on.
    OldRar,
    /// `.7z.001`: an archive that was cut through anywhere.
    Cut { ending: &'a str },
}

#[derive(Clone, Copy, Debug)]
struct Part<'a> {
    stem: &'a str,
    kind: Kind<'a>,
    /// The first is 0.
    number: u32,
    is_upper: bool,
}

impl<'a> Part<'a> {
    fn of(name: &'a str) -> Option<Self> {
        let (stem, ending) = name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty())?;
        let is_upper = ending.starts_with(|c: char| c.is_ascii_uppercase());
        let part = |stem, kind, number| {
            Some(Self {
                stem,
                kind,
                number,
                is_upper,
            })
        };
        if ending.eq_ignore_ascii_case("rar") {
            let numbered = stem.rsplit_once('.').and_then(|(stem, part)| {
                let digits = part.get(4..).filter(|_| part[..4].eq_ignore_ascii_case("part"))?;
                Some((stem, digits.len(), number(digits)?.checked_sub(1)?))
            });
            return match numbered {
                Some((stem, digits, number)) => part(stem, Kind::Rar { digits }, number),
                None => part(stem, Kind::OldRar, 0),
            };
        }
        if ending.len() != 3 {
            return None;
        }
        if let Some(number) = number(ending) {
            let (stem, ending) = stem.rsplit_once('.')?;
            let is_known = ["7z", "zip", "rar"].iter().any(|e| ending.eq_ignore_ascii_case(e));
            return part(stem, Kind::Cut { ending }, number.checked_sub(1).filter(|_| is_known)?);
        }
        let letter = ending.as_bytes()[0].to_ascii_lowercase();
        let number = number(ending.get(1..)?)?;
        let hundreds = letter.checked_sub(b'r').filter(|_| letter <= b'z')?;
        part(stem, Kind::OldRar, u32::from(hundreds) * 100 + number + 1)
    }

    fn is_beside(&self, other: &Part<'_>) -> bool {
        let is_same_kind = match (self.kind, other.kind) {
            (Kind::Rar { .. }, Kind::Rar { .. }) | (Kind::OldRar, Kind::OldRar) => true,
            (Kind::Cut { ending: a }, Kind::Cut { ending: b }) => a.eq_ignore_ascii_case(b),
            _ => false,
        };
        is_same_kind && self.stem.to_lowercase() == other.stem.to_lowercase()
    }

    /// The name of another part, written like this one.
    fn name(&self, number: u32) -> String {
        let stem = self.stem;
        let cased = |ending: String| if self.is_upper { ending.to_uppercase() } else { ending };
        match self.kind {
            Kind::Rar { digits } => format!("{stem}.{}", cased(format!("part{:0digits$}.rar", number + 1))),
            Kind::OldRar if number == 0 => format!("{stem}.{}", cased("rar".into())),
            Kind::OldRar => {
                let (hundreds, rest) = ((number - 1) / 100, (number - 1) % 100);
                let letter = char::from(b'r'.saturating_add(u8::try_from(hundreds).unwrap_or(u8::MAX)));
                format!("{stem}.{}", cased(format!("{letter}{rest:02}")))
            }
            Kind::Cut { ending } => format!("{stem}.{ending}.{:03}", number + 1),
        }
    }
}

fn number(digits: &str) -> Option<u32> {
    let is_plain = !digits.is_empty() && digits.len() <= 6 && digits.bytes().all(|b| b.is_ascii_digit());
    digits.parse().ok().filter(|_| is_plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_parts() {
        for (name, whole) in [
            ("Game.part1.rar", "Game.rar"),
            ("My.Game v1.2.PART007.RAR", "My.Game v1.2.rar"),
            ("Game.r00", "Game.rar"),
            ("Game.S17", "Game.rar"),
            ("Game.7z.001", "Game.7z"),
            ("Game.zip.012", "Game.zip"),
        ] {
            assert!(is_archive_part(name), "{name}");
            assert_eq!(as_one(Path::new(name)), Path::new(whole), "{name}");
        }
        for name in [
            "Game.rar",
            "Game.partly.rar",
            "Game.part.rar",
            "Game.part0.rar",
            "Game.p\u{e4}rt1.rar",
            "Game.7z",
            "Game.001",
            "Game.iso.001",
            "Game.7z.000",
            "Game.q00",
            ".r00",
            "r00",
            "",
        ] {
            assert!(!is_archive_part(name), "{name}");
        }
    }

    #[test]
    fn all_are_found_from_each() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        let of = |name: &str| archive_parts(&at(name)).unwrap().unwrap();
        let names = |parts: &Parts| -> Vec<String> {
            let names = parts.files.iter().map(|f| f.file_name().unwrap().to_string_lossy());
            names.map(|n| n.into_owned()).collect()
        };
        let sets = [
            ["A.part01.rar", "a.part02.RAR", "A.part10.rar"],
            ["A.rar", "A.r00", "A.r01"],
            ["A.7z.001", "A.7z.002", "A.7z.004"],
        ];
        for name in sets.iter().flatten().chain(&["A.zip.001", "B.r00", "A.txt"]) {
            fs::write(at(name), "").unwrap();
        }
        for (set, missing, next) in [
            (sets[0], Some("A.part03.rar"), "A.part11.rar"),
            (sets[1], None, "A.r02"),
            (sets[2], Some("A.7z.003"), "A.7z.005"),
        ] {
            for name in set {
                let parts = of(name);
                assert_eq!(names(&parts), set, "{name}");
                assert_eq!(parts.missing.map(|m| m.to_lowercase()), missing.map(str::to_lowercase));
                assert_eq!(parts.next.to_lowercase(), next.to_lowercase());
            }
        }
        assert_eq!(of("B.r00").missing.as_deref(), Some("B.rar"));
        assert_eq!(archive_parts(&at("A.txt")).unwrap(), None);
    }
}
