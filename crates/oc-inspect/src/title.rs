//! Human names from product names, descriptions and file names.

use crate::{batch, maker};
use oc_model::VersionStrings;
use std::{ffi::OsStr, path::Path};

const MAX_TITLE: usize = 80;
/// A longer description is a sentence, not a name.
const MAX_DESCRIPTION: usize = 60;
const INSTALLER_WORDS: [&str; 4] = ["setup", "installer", "install", "update"];
/// No words that also end the names of games, such as "Online", "Edition" and "V".
const TRAILING_WORDS: [&str; 10] = [
    "setup",
    "installer",
    "install",
    "update",
    "installation",
    "portable",
    "offline",
    "win",
    "version",
    "ver",
];
const PROCESSORS: [&str; 13] = [
    "x64", "x86", "amd64", "arm64", "i386", "i586", "i686", "64bit", "32bit", "64-bit", "32-bit", "win32", "win64",
];
/// Folders where files of many programs lie, and the one our own copies are in.
const PLACES: [&str; 7] = ["downloads", "desktop", "documents", "tmp", "temp", "volumes", "files"];
/// Folders inside a program's own folder.
const INNER_FOLDERS: [&str; 13] = [
    "bin", "binaries", "release", "build", "dist", "system", "program", "exe", "disk1", "disc1", "cd1", "cd", "dvd",
];
/// Parts that packers of games add to a name with a hyphen: for which Windows, and how it draws.
const PACKED_FOR: [&str; 9] = [
    "pc", "windows", "shipping", "vulkan", "opengl", "dx11", "dx12", "d3d11", "d3d12",
];
/// Runtimes whose own names stay in the programs made with them, in letters and digits only.
const RUNTIMES: [&str; 5] = [
    "selfextract",
    "openjdk",
    "javatmplatform",
    "temurin",
    "fusionapplicationruntime",
];
/// Names that say nothing about the program: words for installers, and what tools and game engines put in by default.
const GENERIC: [&str; 51] = [
    "setup",
    "installer",
    "install",
    "installation",
    "update",
    "setuplauncher",
    "setuplauncherunicode",
    "installshield",
    "installshieldsetup",
    "setupbootstrapper",
    "bootstrapper",
    "windowsinstaller",
    "nullsoftinstallsystem",
    "innosetup",
    "7zsfx",
    "7zipsfx",
    "7zsetupsfx",
    "sfx",
    "windowsinternetexplorer",
    "internetexplorer",
    "microsoftwindowsoperatingsystem",
    "autorun",
    "launcher",
    "application",
    "app",
    "program",
    "product",
    "productname",
    "myproduct",
    "myproductname",
    "game",
    "main",
    "start",
    "windows",
    "windowsnoeditor",
    "unrealengine",
    "unigineengine",
    "bootstrappackagedgame",
    "godotengine",
    "löve",
    "rgssplayer",
    "rgss2player",
    "rgss3player",
    "electron",
    "nwjs",
    "unity",
    "unityplayer",
    "windowsapplication1",
    "newfolder",
    "untitledfolder",
    "agamemakerstudiogame",
];

/// Product, else description, else file name, else the folder it lies in.
pub(crate) fn choose(version: &VersionStrings, path: &Path) -> String {
    own_name(version).unwrap_or_else(|| from_path(path))
}

/// What to call the program in this file: what its makers wrote, else what the file says about itself, else its name or
/// that of the folder it is in. `given` is the name of the zip file or folder the person gave, or empty.
pub fn program_title(program: &Path, given: &str) -> String {
    match batch::batch_program(program) {
        Some(started) => from_names(program, given).unwrap_or_else(|| title_of(&started, given)),
        None => title_of(program, given),
    }
}

fn title_of(program: &Path, given: &str) -> String {
    let own = || {
        let own = own_name(&crate::pe_info(program).ok()?.version)?;
        Some(with_its_number(own, program, given))
    };
    maker::title(program)
        .or_else(own)
        .or_else(|| from_names(program, given))
        .unwrap_or_else(|| whole(program.file_stem()))
}

/// The name of the file. A folder with the same name is often written better: "Cool Game" for `coolgame.exe`, or in full
/// for `cg2.exe`.
fn from_names(program: &Path, given: &str) -> Option<String> {
    let folders = names_above(program).chain(useful(given));
    let Some(own) = from_stem(program) else {
        return folders.into_iter().next();
    };
    let better = folders.into_iter().find(|folder| is_better(folder, &own));
    Some(better.unwrap_or_else(|| with_its_number(own, program, given)))
}

/// Many programs leave out of their own name which part of a series they are: "Paint Box" in the folder "Paint Box 2". The
/// file, its folders or what was given say it when they have the very same name with a number behind it.
///
/// Nobody can tell the second part of a game from the second version of a tool, so both keep their number. Only when the
/// same program lies in a folder without the number beside it, the Mac has written it: it unpacks an archive for the second
/// time as "Paint Box 2".
pub fn with_its_number(own: String, program: &Path, given: &str) -> String {
    let folders = folders_above(program).map(|(folder, name)| (Some(folder), name));
    let names = from_stem(program).into_iter().chain(useful(given));
    let mut all = names.map(|name| (None, name)).chain(folders);
    let number = all.find_map(|(folder, name)| {
        let number = number_behind(&own, &name)?.to_owned();
        let is_second_copy = || {
            let written = folder?.file_name()?.to_str()?;
            let first = written.strip_suffix(&number)?.strip_suffix(' ')?;
            let same = folder?.with_file_name(first).join(program.strip_prefix(folder?).ok()?);
            Some(same.metadata().ok()?.len() == program.metadata().ok()?.len())
        };
        (is_second_copy() != Some(true)).then_some((name, number))
    });
    match number {
        // Written better: "Cool Game 2" for `CoolGame.exe`.
        Some((name, _)) if !own.contains(' ') && name.matches(' ').count() > 1 => name,
        Some((_, number)) => format!("{own} {number}"),
        None => own,
    }
}

/// "2" for "Paint Box" and "PaintBox 2". Also years and Roman numbers, but nothing that only counts builds or bits.
fn number_behind<'a>(own: &str, name: &'a str) -> Option<&'a str> {
    const ROMAN: [&str; 14] = [
        "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII", "XIII", "XIV", "XV",
    ];
    let (front, last) = name.rsplit_once(' ')?;
    let is_number = match last.parse::<u16>() {
        Ok(number) => {
            !last.starts_with(['0', '+'])
                && (number < 100 && ![32, 64, 86].contains(&number) || (1800..2100).contains(&number))
        }
        Err(_) => ROMAN.contains(&last),
    };
    let ends_in_one = own.ends_with(|c: char| c.is_ascii_digit());
    (is_number && !ends_in_one && letters(front) == letters(own)).then_some(last)
}

fn letters(text: &str) -> String {
    let letters = text.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

fn is_better(folder: &str, own: &str) -> bool {
    let (long, short) = (letters(folder), letters(own));
    if long == short {
        let quality = |text: &str| (text.contains(' '), text.contains(char::is_uppercase));
        return quality(folder) > quality(own);
    }
    // A name with capital letters was written for people, one without may be cut short.
    let is_plain = !own.contains(char::is_uppercase);
    is_plain && short.chars().count() >= 3 && long.contains(&short) || is_short_for(own, folder)
}

/// "gta5" and "Grand Theft Auto 5": the first letter of each word, and numbers whole.
pub fn is_short_for(short: &str, long: &str) -> bool {
    let long = long.to_lowercase();
    let words: Vec<&str> = long.split(|c: char| !c.is_alphanumeric() && c != '\'').collect();
    let first = |word: &&str| match word.chars().all(|c| c.is_ascii_digit()) {
        true => word.to_string(),
        false => word.chars().take(1).collect(),
    };
    words.len() >= 2
        && short.chars().count() >= 2
        && words.iter().map(first).collect::<String>() == short.to_lowercase()
}

/// What a program calls itself, unless that is only something like "Setup".
pub fn own_name(version: &VersionStrings) -> Option<String> {
    let description = || useful(&version.description).filter(|name| name.chars().count() <= MAX_DESCRIPTION);
    useful(&version.product).or_else(description)
}

/// The name in a text, unless it says nothing about the program.
pub(crate) fn useful(text: &str) -> Option<String> {
    let name = clean(text);
    (is_name(text) && is_name(&name)).then_some(name)
}

pub(crate) fn from_path(path: &Path) -> String {
    from_stem(path)
        .or_else(|| from_parent(path))
        .unwrap_or_else(|| whole(path.file_stem()))
}

pub(crate) fn from_stem(path: &Path) -> Option<String> {
    useful(&spaced(&tidy(&path.file_stem()?.to_string_lossy())))
}

/// For an archive. The folder where it happens to lie says nothing about it.
pub(crate) fn from_name(path: &Path) -> String {
    from_stem(path).unwrap_or_else(|| whole(path.file_stem()))
}

fn from_parent(path: &Path) -> Option<String> {
    names_above(path).next()
}

/// The names of the folders it is in, the nearest first, up to a place where unrelated files lie.
fn names_above(path: &Path) -> impl Iterator<Item = String> {
    folders_above(path).map(|(_, name)| name)
}

fn folders_above(path: &Path) -> impl Iterator<Item = (&Path, String)> {
    let folders = path.ancestors().skip(1).take(5);
    let names = folders.map_while(|folder| {
        let name = tidy(&folder.file_name()?.to_string_lossy());
        // A person's own folder bears the person's name.
        let is_home = folder.parent() == Some(Path::new("/Users"));
        let is_place = is_home || name.starts_with('.') || PLACES.contains(&name.to_lowercase().as_str());
        (!is_place).then_some((folder, name))
    });
    names.filter_map(|(folder, name)| {
        let useful = useful(&spaced(&name)).filter(|_| !is_inner_folder(&name))?;
        Some((folder, useful))
    })
}

/// `bin`, `x64`, `Win64` and the like: folders inside a program's own folder.
pub fn is_inner_folder(name: &str) -> bool {
    let name = name.to_lowercase();
    INNER_FOLDERS.contains(&name.as_str()) || PROCESSORS.contains(&name.as_str())
}

/// For a folder: its whole name, since a dot in it starts no ending.
pub(crate) fn from_folder(path: &Path) -> String {
    let name = tidy(&path.file_name().unwrap_or_default().to_string_lossy());
    useful(&spaced(&name)).unwrap_or_else(|| whole(path.file_name()))
}

fn whole(name: Option<&OsStr>) -> String {
    let name: String = tidy(&name.unwrap_or_default().to_string_lossy())
        .chars()
        .take(MAX_TITLE)
        .collect();
    if name.is_empty() {
        "Windows Program".into()
    } else {
        name
    }
}

/// False for nothing, a mere version and names such as "Setup".
fn is_name(text: &str) -> bool {
    let plain: String = text
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    !plain.is_empty()
        && !is_version(text)
        && !GENERIC.contains(&plain.as_str())
        && !RUNTIMES.iter().any(|name| plain.contains(name))
        && !text.starts_with("TODO:")
        && !text.starts_with('<')
}

/// One line without invisible characters. Names come from strangers and are shown beside our own words, so nothing in
/// them may change the direction of text or break lines.
pub(crate) fn tidy(text: &str) -> String {
    let visible: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffd}' | '\u{e0000}'..='\u{e007f}')
        })
        .take(1024)
        .collect();
    visible.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Removes version, processor and installer words around a name: "Foo 1.2.3 (x64) Setup" is "Foo".
pub(crate) fn clean(text: &str) -> String {
    let mut text = tidy(text);
    for mark in ["®", "™", "©", "(R)", "(r)", "(TM)", "(tm)", "(C)", "(c)"] {
        text = text.replace(mark, "");
    }
    let text = text.replace("x86-64", "x64").replace("x86_64", "x64");
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let leading = words
        .iter()
        .take_while(|w| INSTALLER_WORDS.contains(&w.to_lowercase().as_str()))
        .count();
    words.drain(..leading);
    if let Some(at) = words.iter().skip(1).position(|w| is_version(w)) {
        words.truncate(at + 1);
    }
    while let Some(last) = words.last() {
        if let [name @ .., "for", "Windows"] = words.as_slice() {
            words.truncate(name.len());
        } else if is_trailing(last) {
            words.pop();
        } else {
            break;
        }
    }
    if let Some(last) = words.last_mut() {
        *last = without_joined_word(last);
    }
    let name = words.join(" ");
    let name = name.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | ',' | ':' | '|'));
    match name.char_indices().nth(MAX_TITLE) {
        Some((end, _)) => name[..end].trim_end().into(),
        None => name.into(),
    }
}

/// Words of a file name, which has other separators than spaces.
fn spaced(stem: &str) -> String {
    let stem = stem
        .replace("x86-64", "x64")
        .replace("x86_64", "x64")
        .replace("64-bit", "64bit")
        .replace("32-bit", "32bit");
    let mut text = String::with_capacity(stem.len());
    let mut previous = ' ';
    for (at, c) in stem.char_indices() {
        let rest = &stem[at + c.len_utf8()..];
        let next = rest.chars().next().unwrap_or(' ');
        let keep_dot = previous.is_ascii_digit() && next.is_ascii_digit() || is_domain(rest);
        text.push(if c == '_' || (c == '.' && !keep_dot) { ' ' } else { c });
        previous = c;
    }
    // A hyphen is part of "Half-Life", but separates in "foo-win64" and "foo-1.2".
    let separate = |word: &str| {
        let mut joined = String::new();
        let mut previous_is_name = true;
        for (i, part) in word.split('-').enumerate() {
            if i > 0 && PACKED_FOR.contains(&part.to_lowercase().as_str()) {
                continue;
            }
            let is_name = !is_version(part) && !is_trailing(part);
            if i > 0 {
                joined.push(if is_name && previous_is_name { '-' } else { ' ' });
            }
            joined.push_str(part);
            previous_is_name = is_name;
        }
        joined
    };
    let text = text.split_whitespace().map(separate).collect::<Vec<_>>().join(" ");
    let mut words: Vec<&str> = text.split(' ').collect();
    // What follows the processor is a version or a kind of package: "winrar x64 701".
    if let Some(at) = words.iter().position(|w| PROCESSORS.contains(&bare(w).as_str()))
        && words[..at].iter().any(|w| !INSTALLER_WORDS.contains(&bare(w).as_str()))
    {
        words.truncate(at);
    }
    // "Cool Game PC 02 05 20" and "Cool Game Windows".
    let says_nothing = |w: &&str| w.chars().all(|c| c.is_ascii_digit()) || is_version(w) || is_trailing(w);
    if let Some(at) = words
        .iter()
        .skip(1)
        .position(|w| ["pc", "windows"].contains(&bare(w).as_str()))
        && words[at + 2..].iter().all(says_nothing)
    {
        words.truncate(at + 1);
    }
    words.join(" ")
}

/// The dot in "paint.net" and "draw.io" belongs to the name.
fn is_domain(rest: &str) -> bool {
    let word = rest.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
    ["net", "io", "com", "js"].iter().any(|d| word.eq_ignore_ascii_case(d))
}

/// `1.2`, `v3`, `2.0b1`; not `2`, which is part of "Portal 2".
fn is_version(word: &str) -> bool {
    let word = word.trim_matches(['(', ')', '[', ']', ',']);
    let (marked, number) = match word.strip_prefix(['v', 'V']) {
        Some(rest) => (true, rest),
        None => (false, word),
    };
    number.starts_with(|c: char| c.is_ascii_digit())
        && number.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
        && (marked
            || number
                .split('.')
                .nth(1)
                .is_some_and(|part| part.starts_with(|c: char| c.is_ascii_digit())))
}

/// Also hyphens left alone, and numbers in brackets such as the "(1)" a browser adds.
fn is_trailing(word: &str) -> bool {
    let bare = bare(word);
    let bracketed = word.starts_with('(') && word.ends_with(')');
    let number = bracketed && bare.chars().all(|c| c.is_ascii_digit());
    let word = bare.as_str();
    word.is_empty() || number || TRAILING_WORDS.contains(&word) || PROCESSORS.contains(&word)
}

fn bare(word: &str) -> String {
    word.trim_matches(['(', ')', '[', ']', ',', '-']).to_lowercase()
}

/// "SteamSetup" is "Steam". Small letters need more before them: "Uninstall" is no "Un".
fn without_joined_word(word: &str) -> &str {
    let without = |ending: &str| {
        let (rest, end) = word.split_at_checked(word.len().checked_sub(ending.len())?)?;
        let enough = if end.starts_with(char::is_uppercase) { 2 } else { 3 };
        let fits = end.eq_ignore_ascii_case(ending) && rest.chars().count() >= enough;
        (fits && rest.ends_with(char::is_alphanumeric)).then_some(rest)
    };
    ["setup", "installer", "install"]
        .into_iter()
        .find_map(without)
        .unwrap_or(word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        for (file, title) in [
            ("npp.8.9.1.Installer.x64.exe", "npp"),
            ("npp.8.9.9.1.portable.x64.zip", "npp"),
            ("paint.net.5.2.1.install.x64.zip", "paint.net"),
            ("DB.Browser.for.SQLite-v3.13.1-win64.msi", "DB Browser for SQLite"),
            ("LibreOffice_26.8.4_Win_x86-64.msi", "LibreOffice"),
            ("SumatraPDF-3.6.1-64-install.exe", "SumatraPDF"),
            ("audacity-win-3.7.9-64bit.exe", "audacity"),
            ("python-3.15.3-amd64.exe", "python"),
            ("setup_stardew_valley_1.6.15_(64bit)_(78675).exe", "stardew valley"),
            ("Half-Life 2 Setup (1).exe", "Half-Life 2"),
            ("half-life-2.exe", "half-life-2"),
            ("SteamSetup.exe", "Steam"),
            ("putty.exe", "putty"),
            ("Portal 2.exe", "Portal 2"),
            ("7z2606-x64.exe", "7z2606"),
            ("Setup.exe", "Setup"),
            ("/games/Old Game/Setup.exe", "Old Game"),
            ("/Users/x/Downloads/Setup.exe", "Setup"),
            ("1.2.exe", "1.2"),
            ("winrar-x64-701.exe", "winrar"),
            ("jre-8u401-windows-x64.exe", "jre-8u401"),
            ("cool_win64_release.exe", "cool"),
            ("coolgamesetup.exe", "coolgame"),
            ("SkyRun-Win64-Shipping.exe", "SkyRun"),
            ("SummerTale-1.3-pc.zip", "SummerTale"),
            ("SummerTale-pc.zip", "SummerTale"),
            ("Cool Game [v1.02].zip", "Cool Game"),
            ("windowkill-vulkan.exe", "windowkill"),
            ("Orange_County_PC_02_05_20.zip", "Orange County"),
            ("SortTheCourt Windows.zip", "SortTheCourt"),
            ("x64.exe", "x64"),
            ("/games/Old Game/bin/x64/Launcher.exe", "Old Game"),
            ("/games/Old Game/Disk1/setup.exe", "Old Game"),
            ("/Users/somebody/setup.exe", "setup"),
            ("/Users/x/Downloads/bin/setup.exe", "setup"),
            ("/Volumes/OLD_GAME/setup.exe", "OLD GAME"),
            ("ゲーム_1.0.exe", "ゲーム"),
        ] {
            assert_eq!(from_path(Path::new(file)), title, "{file}");
        }
    }

    #[test]
    fn a_folder_with_the_same_name_may_be_written_better() {
        for (file, given, title) in [
            ("/x/Cool Game 1.2/coolgame.exe", "", "Cool Game"),
            ("/x/openttd-14.1-windows-win64/OpenTTD.exe", "", "OpenTTD"),
            ("/x/Grand Tour Again 5/bin/x64/gta5.exe", "", "Grand Tour Again 5"),
            (
                "/x/The Kingdom 3 Long Road/bin/kingdom3.exe",
                "",
                "The Kingdom 3 Long Road",
            ),
            ("/x/tools/putty.exe", "", "putty"),
            ("/x/WindowsNoEditor/SkyRun.exe", "", "SkyRun"),
            ("/x/files/platformer.exe", "Platformer Deluxe", "Platformer Deluxe"),
            ("/x/files/game.exe", "Old Moon", "Old Moon"),
            ("/x/files/game.exe", "", "game"),
            ("/x/files/DELTARUNE.exe", "LTS DELTARUNE Chapter 1&2", "DELTARUNE"),
            ("/x/files/Escaped Chasm.exe", "Escaped Chasm Contents", "Escaped Chasm"),
        ] {
            assert_eq!(program_title(Path::new(file), given), title, "{file}");
        }
    }

    #[test]
    fn a_number_that_belongs_to_the_name_stays() {
        // What the program calls itself, the folder it lies in, and what it is called.
        for (own, folder, title) in [
            ("Portal", "Portal 2", "Portal 2"),
            ("Left 4 Dead", "Left 4 Dead 2", "Left 4 Dead 2"),
            ("Half-Life", "Half-Life 2", "Half-Life 2"),
            ("Workbench", "Workbench 5", "Workbench 5"),
            ("Paint Box", "PaintBox 2 (x64)", "Paint Box 2"),
            ("Quake", "Quake III", "Quake III"),
            ("Mega Man", "Mega Man X", "Mega Man X"),
            ("Farming Simulator", "Farming Simulator 22", "Farming Simulator 22"),
            ("Football Manager", "Football Manager 2024", "Football Manager 2024"),
            ("Anno", "Anno 1800", "Anno 1800"),
            ("FL Studio", "FL_Studio_21", "FL Studio 21"),
            ("Grand Theft Auto V", "Grand Theft Auto V", "Grand Theft Auto V"),
            // Versions, builds and bits.
            ("Blender", "blender-4.2.1-windows-x64", "Blender"),
            ("Tool", "Tool 5.2.1", "Tool"),
            ("Tool", "Tool_v2", "Tool"),
            ("Tool", "Tool v2 Setup", "Tool"),
            ("WinRAR", "winrar 701", "WinRAR"),
            ("Tool", "Tool 20240115", "Tool"),
            ("Tool", "Tool 64", "Tool"),
            ("Tool", "Tool (2)", "Tool"),
            ("Tool", "Tool 02", "Tool"),
            // Another name, or one with its number already.
            ("Portal", "Portal Stories 2", "Portal"),
            ("Portal 2", "Portal 2 3", "Portal 2"),
            ("Chapter", "Games 7", "Chapter"),
            // A guess: this may only be the version.
            ("Blender", "Blender 4", "Blender 4"),
        ] {
            let inside = format!("/x/{folder}/bin/start.exe");
            assert_eq!(with_its_number(own.into(), Path::new(&inside), ""), title, "{folder}");
            let given = from_folder(Path::new(folder));
            let zipped = with_its_number(own.into(), Path::new("/x/files/start.exe"), &given);
            assert_eq!(zipped, title, "{folder} given");
        }
        assert_eq!(
            program_title(Path::new("/x/Workbench 5/Workbench.exe"), ""),
            "Workbench 5"
        );
    }

    #[test]
    fn the_number_of_a_second_copy_is_not_its_name() {
        let place = tempfile::tempdir().unwrap();
        let program = place.path().join("Cool Game 2/CoolGame.exe");
        let first = place.path().join("Cool Game/CoolGame.exe");
        for (file, content) in [(&program, "the same"), (&first, "another part")] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, content).unwrap();
        }
        let named = || with_its_number("Cool Game".into(), &program, "");
        assert_eq!(
            (named(), program_title(&program, "")),
            ("Cool Game 2".into(), "Cool Game 2".into())
        );
        std::fs::write(&first, "the same").unwrap();
        assert_eq!(named(), "Cool Game");
    }

    #[test]
    fn product_names() {
        for (product, title) in [
            ("7-Zip 26.06 (x64 edition)", "7-Zip"),
            ("Python 3.15.3 (64-bit)", "Python"),
            ("Visual Studio Code Setup            ", "Visual Studio Code"),
            (
                "Microsoft Visual C++ 2022 Redistributable (x64) - 14.44.35211",
                "Microsoft Visual C++ 2022 Redistributable",
            ),
            ("PuTTY for Windows", "PuTTY"),
            ("Adobe® Reader™ 9.1", "Adobe Reader"),
            ("FIFA 23", "FIFA 23"),
            ("EVE Online", "EVE Online"),
            ("Grand Theft Auto V", "Grand Theft Auto V"),
            ("Windows Terminal", "Windows Terminal"),
            ("Portal\u{202e}exe\n2", "Portalexe 2"),
        ] {
            assert_eq!(clean(product), title, "{product}");
        }
    }

    #[test]
    fn generic_names_fall_back() {
        let version = |product: &str, description: &str| VersionStrings {
            product: product.into(),
            description: description.into(),
            ..VersionStrings::default()
        };
        let path = Path::new("coolgame-1.0.exe");
        assert_eq!(choose(&version("Setup", "Cool Game Installer"), path), "Cool Game");
        assert_eq!(
            choose(&version("InstallShield (R)", "Setup Launcher Unicode"), path),
            "coolgame"
        );
        assert_eq!(choose(&version("", &"long words ".repeat(9)), path), "coolgame");
        for generic in [
            "1.0.0.0",
            "7z Self-Extracting Archive",
            "WinRAR self-extracting archive",
            "RGSS3 Player",
            "OpenJDK Platform 17.0.20.1",
            "Java(TM) Platform SE 8 U401",
            "Multimedia Fusion Application Runtime",
        ] {
            assert_eq!(choose(&version(generic, generic), path), "coolgame", "{generic}");
        }
        assert_eq!(choose(&version("TODO: <Product name>", ""), path), "coolgame");
    }
}
