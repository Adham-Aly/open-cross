//! The engine's registry files, and above all the part of `user.reg` that programs save in: `HKCU\Software`. Text of its own
//! form, taken key by key and never understood any further. It is data to us and to the engine.

use std::collections::{BTreeMap, BTreeSet};

/// Of the Mac's Windows, the person, and new persons.
pub(crate) const FILES: [&str; 3] = ["system.reg", "user.reg", "userdef.reg"];

const HEADER: &[u8] = b"WINE REGISTRY Version 2";
const TIME: &[u8] = b"#time=";
const SOFTWARE: &[u8] = b"software\\\\";
const FOR_32_BIT: &[u8] = b"wow6432node\\\\";
const MICROSOFT: &[u8] = b"microsoft";
/// Below `Software`, in lower case. The engine's, and what an installer sets up for others.
const NOT_FROM_PROGRAMS: [&[u8]; 4] = [b"wine", b"classes", b"policies", b"wow6432node"];
/// Below `Software\Microsoft`, besides what begins with "windows": parts of Windows that write there only once they are used,
/// so no new registry has them.
const PARTS_OF_WINDOWS: [&[u8]; 19] = [
    b"activemovie",
    b"avalon.graphics",
    b"com3",
    b"command processor",
    b"devdiv",
    b"direct3d",
    b"directdraw",
    b"directinput",
    b"edge",
    b"edgeupdate",
    b"edgewebview",
    b"fusion",
    b"gdiplus",
    b"input",
    b"inputmethod",
    b"inputpersonalization",
    b"msbuild",
    b"security center",
    b"tracing",
];

/// What a registry has from the engine, before any program writes to it: names below `Software`, and those below
/// `Software\Microsoft`, where games of theirs save as well. Without it nothing below `Microsoft` counts as a program's.
#[derive(Default)]
pub(crate) struct Engines {
    makers: BTreeSet<Vec<u8>>,
    of_microsoft: BTreeSet<Vec<u8>>,
}
impl Engines {
    /// From the files of a tree that no program has used.
    pub fn of(files: &[Vec<u8>]) -> Self {
        let mut names = Self::default();
        for key in files.iter().filter_map(|text| keys(text)).flat_map(|(_, keys)| keys) {
            let Some(rest) = below_software(&key.name) else {
                continue;
            };
            let (maker, rest) = first_part(rest);
            names.makers.insert(maker.to_owned());
            if maker == MICROSOFT && !rest.is_empty() {
                names.of_microsoft.insert(first_part(rest).0.to_owned());
            }
        }
        names
    }

    /// `path` is below `Software`, in lower case.
    fn has(&self, path: &[u8]) -> bool {
        let (maker, rest) = first_part(path);
        if maker != MICROSOFT {
            return NOT_FROM_PROGRAMS.contains(&maker) || self.makers.contains(maker);
        }
        let name = first_part(rest).0;
        name.is_empty()
            || self.of_microsoft.is_empty()
            || name.starts_with(b"windows")
            || PARTS_OF_WINDOWS.contains(&name)
            || self.of_microsoft.contains(name)
    }
}

fn line_after(text: &[u8]) -> &[u8] {
    let end = text.iter().position(|b| *b == b'\n');
    end.map_or(b"", |end| &text[end + 1..])
}

/// What is before the first backslash, which is written twice, and what is behind it.
fn first_part(path: &[u8]) -> (&[u8], &[u8]) {
    match path.windows(2).position(|b| b == b"\\\\") {
        Some(end) => (&path[..end], &path[end + 2..]),
        None => (path, b""),
    }
}

/// 32-bit programs have a place of their own for what is the same for all persons.
fn below_software(name: &[u8]) -> Option<&[u8]> {
    let rest = name.strip_prefix(SOFTWARE)?;
    Some(rest.strip_prefix(FOR_32_BIT).unwrap_or(rest))
}

/// Whose a key is, as its path says. Games of Microsoft's lie beside each other, as if each had a maker of its own.
fn maker(name: &[u8]) -> Option<&[u8]> {
    let path = below_software(name)?;
    let (first, rest) = first_part(path);
    let length = match first == MICROSOFT && !rest.is_empty() {
        true => first.len() + 2 + first_part(rest).0.len(),
        false => first.len(),
    };
    path.get(..length)
}

/// One key with its values.
struct Key<'a> {
    /// As it is written, in lower case. The engine writes the same name the same way each time.
    name: Vec<u8>,
    /// When it was last changed, in the engine's units.
    changed: u64,
    text: &'a [u8],
}
impl<'a> Key<'a> {
    /// The first line of each.
    fn values(&self) -> impl Iterator<Item = &'a [u8]> + use<'a> {
        let lines = self.text.split(|b| *b == b'\n');
        lines.filter(|l| l.starts_with(b"\"") || l.starts_with(b"@"))
    }
    /// Everything but its name and its time.
    fn contents(&self) -> &'a [u8] {
        let mut rest = line_after(self.text);
        if rest.starts_with(TIME) {
            rest = line_after(rest);
        }
        rest
    }
    /// The same, as if it had been changed at this time.
    fn written_at(&self, seconds: u64) -> Vec<u8> {
        let name = self.text.get(..self.name.len() + 2).unwrap_or_default();
        let time = format!(" {seconds}\n#time={:x}\n", engine_time(seconds));
        [name, time.as_bytes(), self.contents()].concat()
    }
}

/// `into` with the keys that programs have made or changed in `from` after `since`, in seconds since 1970. A key that is in
/// both stays the one that was changed last, or with `always` becomes that of `from`. None when nothing changes.
pub(crate) fn merged(from: &[u8], into: Option<&[u8]>, since: u64, always: bool, engines: &Engines) -> Option<Vec<u8>> {
    let (header, theirs) = keys(from)?;
    // A damaged file is no use to anybody, and the engine starts a new one.
    let (header, ours) = into.and_then(keys).unwrap_or((header, Vec::new()));
    let known: BTreeMap<&[u8], &Key<'_>> = ours.iter().map(|k| (&k.name[..], k)).collect();
    let newer: BTreeMap<&[u8], &Key<'_>> = theirs
        .iter()
        .filter(|k| is_a_programs(k, engines) && k.changed > engine_time(since))
        .filter(|k| {
            let there = known.get(&k.name[..]);
            there.is_none_or(|there| there.changed < k.changed || always && there.text != k.text)
        })
        .map(|k| (&k.name[..], k))
        .collect();
    if newer.is_empty() {
        return None;
    }
    let kept = ours.iter().filter(|k| !newer.contains_key(&k.name[..]));
    Some(written(header, kept.chain(newer.values().copied()).map(|k| k.text)))
}

fn written<'a>(header: &[u8], keys: impl Iterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut text = header.to_vec();
    for key in keys {
        if !text.ends_with(b"\n\n") {
            text.push(b'\n');
        }
        text.extend_from_slice(key);
    }
    text
}

/// Only the keys of programs, for a copy of them. None when it is no such file.
pub(crate) fn of_programs(text: &[u8], engines: &Engines) -> Option<Vec<u8>> {
    let (header, keys) = keys(text)?;
    let theirs = keys.iter().filter(|k| is_a_programs(k, engines));
    Some(written(header, theirs.map(|k| k.text)))
}

/// `text` with the keys of programs that `copy` has, and no others of theirs. Without `all`, those of makers that `copy` knows
/// nothing of stay. What `text` did not have counts as written at `now`, in seconds since 1970: that is when it became the present
/// one. None when one of them is no such file.
pub(crate) fn with_programs_of(text: &[u8], copy: &[u8], engines: &Engines, now: u64, all: bool) -> Option<Vec<u8>> {
    let ((header, ours), (_, theirs)) = (keys(text)?, keys(copy)?);
    let known: BTreeMap<&[u8], &Key<'_>> = ours.iter().map(|k| (&k.name[..], k)).collect();
    let is_new = |k: &Key<'_>| {
        known
            .get(&k.name[..])
            .is_none_or(|ours| ours.contents() != k.contents())
    };
    let dated: Vec<Vec<u8>> = theirs
        .iter()
        .filter(|k| is_a_programs(k, engines))
        .map(|k| {
            if is_new(k) {
                k.written_at(now)
            } else {
                k.text.to_owned()
            }
        })
        .collect();
    let makers: BTreeSet<&[u8]> = theirs.iter().filter_map(|k| maker(&k.name)).collect();
    let stays = |k: &&Key<'_>| {
        let is_known = maker(&k.name).is_some_and(|maker| makers.contains(maker));
        !is_a_programs(k, engines) || !all && !is_known
    };
    let rest = ours.iter().filter(stays).map(|k| k.text);
    Some(written(header, rest.chain(dated.iter().map(Vec::as_slice))))
}

/// Do both have the same keys with the same values, in whatever order and whenever they were written?
pub(crate) fn have_same(a: &[u8], b: &[u8]) -> bool {
    let sorted = |text| {
        let mut keys: Vec<_> = keys(text).map(|(_, keys)| keys).unwrap_or_default();
        keys.sort_by(|a, b| a.name.cmp(&b.name));
        keys.iter()
            .map(|k| (k.name.clone(), k.contents().trim_ascii_end().to_owned()))
            .collect::<Vec<_>>()
    };
    sorted(a) == sorted(b)
}

/// Has a program written something after `since`, in seconds since 1970?
pub(crate) fn has_programs_values(text: &[u8], since: u64, engines: &Engines) -> bool {
    let keys = keys(text).map(|(_, keys)| keys).unwrap_or_default();
    let is_written = |k: &Key<'_>| k.changed > engine_time(since) && k.values().next().is_some();
    keys.iter().any(|k| is_a_programs(k, engines) && is_written(k))
}

/// The keys below which programs have saved something, each with the size of its text. One for each program: what all of the
/// keys of a maker have in common.
pub(crate) fn programs_keys(text: &[u8], engines: &Engines) -> Vec<(String, u64)> {
    let mut groups: BTreeMap<String, (Vec<String>, u64)> = BTreeMap::new();
    for key in keys(text).map(|(_, keys)| keys).unwrap_or_default() {
        // A key that only holds others was made on the way to them.
        if !is_a_programs(&key, engines) || key.values().next().is_none() {
            continue;
        }
        let first = key.text.split(|b| *b == b'\n').next().unwrap_or_default();
        let name = String::from_utf8_lossy(first.get(1..=key.name.len()).unwrap_or_default());
        let parts: Vec<String> = name.split("\\\\").map(str::to_owned).collect();
        let maker = parts
            .iter()
            .take(2)
            .map(|p| p.to_lowercase())
            .collect::<Vec<_>>()
            .join("\\");
        let size = key.text.len() as u64;
        let group = groups.entry(maker).or_insert_with(|| (parts.clone(), 0));
        let same = group
            .0
            .iter()
            .zip(&parts)
            .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
            .count();
        group.0.truncate(same);
        group.1 += size;
    }
    groups
        .into_values()
        .map(|(parts, size)| (parts.join("\\"), size))
        .collect()
}

/// Has it been written to its end?
pub(crate) fn is_whole(text: &[u8]) -> bool {
    text.starts_with(HEADER) && text.ends_with(b"\n")
}

/// `new` was made from `old` by an engine whose own registry is `template`. Is something missing that has to be in it? That is
/// what programs have written, and what the engine had and has. None as well when `old` was damaged already.
pub(crate) fn lost_key(old: &[u8], new: &[u8], template: &[u8], engines: &Engines) -> Option<String> {
    let read = |text| keys(text).map(|(_, keys)| keys).unwrap_or_default();
    let (new, template) = (read(new), read(template));
    let there: BTreeMap<&[u8], &Key<'_>> = new.iter().map(|k| (&k.name[..], k)).collect();
    let common: BTreeSet<&[u8]> = template.iter().map(|k| &k.name[..]).collect();
    let is_lost = |k: &Key<'_>| match there.get(&k.name[..]) {
        // The engine changes its own values.
        Some(now) => is_a_programs(k, engines) && now.values().count() < k.values().count(),
        None => is_a_programs(k, engines) || k.name.starts_with(SOFTWARE) && common.contains(&k.name[..]),
    };
    let lost = read(old).into_iter().find(is_lost)?;
    Some(String::from_utf8_lossy(&lost.name).replace("\\\\", "\\"))
}

/// What comes before the first key, and the keys. None when it is no such file.
fn keys(text: &[u8]) -> Option<(&[u8], Vec<Key<'_>>)> {
    if !text.starts_with(HEADER) {
        return None;
    }
    // A line that begins with a bracket is always a key: a value never has a line of its own for it.
    let mut starts: Vec<usize> = (1..text.len())
        .filter(|at| text[at - 1..].starts_with(b"\n["))
        .collect();
    starts.push(text.len());
    let keys = starts.windows(2).filter_map(|at| key(&text[at[0]..at[1]])).collect();
    Some((&text[..starts[0]], keys))
}

fn key(text: &[u8]) -> Option<Key<'_>> {
    let mut lines = text.split(|b| *b == b'\n');
    let first = lines.next()?;
    let end = first.iter().rposition(|b| *b == b']')?;
    let number = |text: &[u8], radix| u64::from_str_radix(std::str::from_utf8(text).ok()?.trim(), radix).ok();
    let exact = lines.find_map(|l| number(l.strip_prefix(TIME)?, 16));
    let changed = exact.or_else(|| number(&first[end + 1..], 10).map(engine_time));
    Some(Key {
        name: first[1..end].to_ascii_lowercase(),
        changed: changed.unwrap_or(0),
        text,
    })
}

/// Has a program written it, and not the engine or Windows?
fn is_a_programs(key: &Key<'_>, engines: &Engines) -> bool {
    // One key can stand for another, as a link does for a file.
    let is_link = || key.text.split(|b| *b == b'\n').any(|l| l.starts_with(b"#link"));
    below_software(&key.name).is_some_and(|path| !engines.has(path)) && !is_link()
}

/// Tenths of a microsecond since 1601.
fn engine_time(seconds: u64) -> u64 {
    const FROM_1601_TO_1970: u64 = 11_644_473_600;
    seconds.saturating_add(FROM_1601_TO_1970).saturating_mul(10_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str =
        "WINE REGISTRY Version 2\n;; All keys relative to REGISTRY\\\\User\\\\S-1-5-21-0-0-0-1000\n\n#arch=win64\n";

    fn file(keys: &[(&str, u64, &str)]) -> String {
        let key = |(name, at, values): &(&str, u64, &str)| {
            format!("\n[{name}] {at}\n#time={:x}\n{values}\n", engine_time(*at))
        };
        START.to_owned() + &keys.iter().map(key).collect::<String>()
    }
    fn merge(from: &str, into: &str, since: u64) -> Option<String> {
        merged(
            from.as_bytes(),
            Some(into.as_bytes()),
            since,
            false,
            &Engines::default(),
        )
        .map(|t| String::from_utf8(t).unwrap())
    }

    #[test]
    fn only_what_programs_save_goes_over_and_the_newer_wins() {
        let from = file(&[
            (r"Control Panel\\Desktop", 9, "\"LogPixels\"=dword:00000060"),
            (
                r"Software\\Fx\\Game",
                9,
                "\"level_h1\"=hex:07,00,\\\n  00,00\n\"name\"=\"[a]\"",
            ),
            (r"Software\\fx\\Old", 2, "\"x\"=\"theirs\""),
            (r"Software\\J\xf6rg", 9, "@=\"new\""),
            (
                r"Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                9,
                "\"x\"=\"evil.exe\"",
            ),
            (r"Software\\Wine\\Mac Driver", 9, "\"RetinaMode\"=\"Y\""),
            (r"Software\\Linked", 9, "#link\n\"SymbolicLinkValue\"=hex(6):00"),
            ("Software", 9, "\"x\"=\"y\""),
        ]);
        let into = file(&[
            (r"Software\\Fx\\Game", 3, "\"level_h1\"=hex:01,00,00,00"),
            (r"Software\\Fx\\Old", 5, "\"x\"=\"ours\""),
            (r"Software\\Wine\\Mac Driver", 1, "\"RetinaMode\"=\"N\""),
        ]);
        let wanted = file(&[
            (r"Software\\Fx\\Old", 5, "\"x\"=\"ours\""),
            (r"Software\\Wine\\Mac Driver", 1, "\"RetinaMode\"=\"N\""),
            (
                r"Software\\Fx\\Game",
                9,
                "\"level_h1\"=hex:07,00,\\\n  00,00\n\"name\"=\"[a]\"",
            ),
            (r"Software\\J\xf6rg", 9, "@=\"new\""),
        ]);
        let result = merge(&from, &into, 0).unwrap();
        assert_eq!(result.trim_end(), wanted.trim_end());
        // A second time there is nothing to do, nor when all of it is from before.
        assert_eq!(merge(&from, &result, 0), None);
        assert_eq!(merge(&from, &into, 9), None);
    }

    #[test]
    fn the_keys_of_programs() {
        let text = file(&[
            (r"Software\\Maker", 1, ""),
            (r"Software\\Maker\\Game\\Video", 1, "\"w\"=dword:00000001"),
            (r"Software\\Maker\\Game\\Sound", 1, "\"v\"=dword:00000001"),
            (r"Software\\Other", 1, "@=\"x\""),
            (r"Software\\Wine\\Mac Driver", 1, "\"x\"=\"y\""),
        ]);
        let found = programs_keys(text.as_bytes(), &Engines::default());
        let names: Vec<_> = found.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, [r"Software\Maker\Game", r"Software\Other"]);
        assert!(found.iter().all(|(_, size)| *size > 20));
        assert!(programs_keys(b"nonsense", &Engines::default()).is_empty());
    }

    /// Some games of Microsoft's save beside what belongs to Windows and to the engine.
    #[test]
    fn nothing_of_the_engine_or_of_windows_is_a_programs() {
        let template = [
            r"Software\\Microsoft\\Internet Explorer\\Main",
            r"Software\\Wow6432Node\\Microsoft\\DirectX",
            r"Software\\Khronos\\Vulkan",
            r"Software\\Wine\\Fonts",
        ];
        let template = file(&template.map(|name| (name, 1, "\"x\"=\"new\"")));
        let engines = Engines::of(&[template.into_bytes(), b"damaged".to_vec()]);
        let of_programs = [
            r"Software\\Microsoft\\Microsoft Games\\Age of Empires",
            r"Software\\WOW6432Node\\Microsoft\\Halo",
            r"Software\\Maker\\Microsoft\\Windows",
            r"Software\\Wow6432Node\\Maker",
        ];
        let of_others = [
            "Software",
            r"Software\\Microsoft",
            r"Software\\Microsoft\\Internet Explorer\\Settings",
            r"Software\\Microsoft\\directx",
            r"Software\\Microsoft\\Command Processor",
            r"Software\\Microsoft\\Windows\\CurrentVersion\\Run",
            r"Software\\Microsoft\\Windows NT\\CurrentVersion",
            r"Software\\Microsoft\\WindowsUpdate",
            r"Software\\Khronos\\OpenCL",
            r"Software\\Wine",
            r"Software\\Classes\\.sav",
            r"Software\\Wow6432Node\\Classes\\.sav",
            r"Software\\Policies\\Maker",
            r"System\\CurrentControlSet",
        ];
        let all = |value: &str, but: &[&str]| {
            let names = of_programs.iter().chain(&of_others).filter(|n| !but.contains(n));
            file(&names.map(|name| (*name, 1, value)).collect::<Vec<_>>())
        };
        let (old, today) = (all("\"x\"=\"old\"", &[]), all("\"x\"=\"today\"", &of_programs[..1]));
        let names = |text: &[u8], value: &str| {
            let (_, keys) = keys(text).unwrap();
            let with_it = keys
                .into_iter()
                .filter(|k| k.text.windows(value.len()).any(|w| w == value.as_bytes()));
            with_it
                .map(|k| String::from_utf8(k.name).unwrap())
                .collect::<BTreeSet<_>>()
        };
        let lower = |names: &[&str]| names.iter().map(|n| n.to_lowercase()).collect::<BTreeSet<_>>();

        let copy = of_programs_only(&old, &engines);
        assert_eq!(names(&copy, "old"), lower(&of_programs));
        let back = with_programs_of(today.as_bytes(), old.as_bytes(), &engines, 9, true).unwrap();
        assert_eq!(names(&back, "old"), lower(&of_programs));
        assert_eq!(names(&back, "today"), lower(&of_others));
        let carried = merged(old.as_bytes(), Some(today.as_bytes()), 0, true, &engines).unwrap();
        assert_eq!(names(&carried, "old"), lower(&of_programs));
        // An undo takes along what is newer than the install, so what came back is new.
        let new = keys(&back)
            .unwrap()
            .1
            .into_iter()
            .filter(|k| k.changed == engine_time(9));
        assert_eq!(new.count(), of_programs.len());
        // In whatever order.
        assert!(have_same(
            &back,
            &with_programs_of(&back, &copy, &engines, 9, true).unwrap()
        ));
        assert!(!have_same(&back, today.as_bytes()));

        // Nobody knows what the engine had.
        let unknown = of_programs_only(&old, &Engines::default());
        let names: Vec<_> = names(&unknown, "old")
            .into_iter()
            .filter(|n| n.contains("microsoft"))
            .collect();
        assert_eq!(names, [r"software\\maker\\microsoft\\windows"]);
        assert_eq!(super::of_programs(b"damaged", &engines), None);
    }
    fn of_programs_only(text: &str, engines: &Engines) -> Vec<u8> {
        of_programs(text.as_bytes(), engines).unwrap()
    }

    #[test]
    fn what_a_new_registry_must_not_have_lost() {
        let old = file(&[
            (r"Control Panel\\Desktop", 1, "\"LogPixels\"=dword:00000060"),
            (r"Software\\Wine\\Old", 1, "\"x\"=\"y\""),
            (r"Software\\Wine\\Fonts", 1, "\"x\"=\"y\"\n\"z\"=\"y\""),
            (r"Software\\Wow6432Node\\Maker\\Fx", 1, "\"a\"=hex:00,\\\n  01\n@=\"b\""),
        ]);
        let template = file(&[(r"Software\\Wine\\Fonts", 1, ""), (r"Software\\Wine\\New", 1, "")]);
        let engines = Engines::of(&[template.clone().into_bytes()]);
        let lost =
            |new: &[(&str, u64, &str)]| lost_key(old.as_bytes(), file(new).as_bytes(), template.as_bytes(), &engines);
        let fonts = (r"Software\\Wine\\Fonts", 2, "");
        let fx = (r"Software\\WOW6432Node\\maker\\Fx", 2, "@=\"\"\n\"a\"=hex:00,01");
        assert_eq!(lost(&[fonts, fx]), None);
        assert_eq!(lost(&[fx]).unwrap(), r"software\wine\fonts");
        assert_eq!(lost(&[fonts]).unwrap(), r"software\wow6432node\maker\fx");
        assert_eq!(
            lost(&[fonts, (fx.0, 2, "@=\"\"")]).unwrap(),
            r"software\wow6432node\maker\fx"
        );
        assert_eq!(lost_key(b"\0\0", b"", template.as_bytes(), &engines), None);
        assert!(is_whole(old.as_bytes()));
        for damaged in ["", "\n", &old[..old.len() - 1]] {
            assert!(!is_whole(damaged.as_bytes()));
        }
    }

    #[test]
    fn without_a_file_there_or_with_a_damaged_one() {
        let from = file(&[(r"Software\\Fx", 9, "\"x\"=\"y\""), (r"Volatile Environment", 9, "")]);
        let wanted = file(&[(r"Software\\Fx", 9, "\"x\"=\"y\"")]);
        for into in [None, Some(&b"\0\0\0"[..])] {
            let result = merged(from.as_bytes(), into, 0, false, &Engines::default()).unwrap();
            assert_eq!(result.trim_ascii_end(), wanted.trim_ascii_end().as_bytes());
        }
        for damaged in [
            "",
            "REGEDIT4\n[a]\n",
            START,
            "WINE REGISTRY Version 2\n[",
            "WINE REGISTRY Version 2\n[]\n[x\n[y] z",
        ] {
            assert_eq!(merge(damaged, &from, 0), None, "{damaged:?}");
        }
        // Without its own line for it, the time is the one after the name.
        let short = format!("{START}\n[Software\\\\Fx] 12\n\"x\"=\"z\"");
        assert!(merge(&short, &from, 0).unwrap().contains("\"x\"=\"z\""));
        assert_eq!(merge(&short, &from, 12), None);
    }
}
