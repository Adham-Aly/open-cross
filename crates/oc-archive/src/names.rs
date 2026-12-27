//! What the names of files and folders tell about a program.

use oc_inspect::is_short_for;
use std::path::Path;

/// Marks of the processor and the way of drawing in a file or folder name. The programs of one group are the same one.
const VARIANTS: [&str; 30] = [
    "win", "win32", "win64", "windows", "x64", "x86", "amd64", "arm64", "i386", "i586", "i686", "aarch64", "arm",
    "armv7", "32bit", "64bit", "32", "64", "bit", "shipping", "dx9", "dx10", "dx11", "dx12", "d3d9", "d3d11", "d3d12",
    "vulkan", "vk", "opengl",
];
const NOISE: [&str; 3] = ["portable", "setup", "release"];

pub fn name_of(path: &Path) -> &str {
    path.file_name().and_then(|n| n.to_str()).unwrap_or_default()
}

pub fn stem_of(path: &Path) -> &str {
    path.file_stem().and_then(|n| n.to_str()).unwrap_or_default()
}

pub fn has_extension(path: &Path, wanted: &[&str]) -> bool {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    wanted.iter().any(|w| extension.eq_ignore_ascii_case(w))
}

fn parts(name: &str) -> impl Iterator<Item = String> {
    let lower = name.to_lowercase();
    let parts: Vec<String> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(String::from)
        .collect();
    parts.into_iter()
}

/// The telling words of a file or folder name in one piece: no versions, no kinds of processor.
pub fn words(name: &str) -> String {
    let is_number = |word: &String| {
        let word = word.strip_prefix('v').unwrap_or(word);
        word.chars().all(|c| c.is_ascii_digit())
    };
    parts(name)
        .filter(|word| !VARIANTS.contains(&word.as_str()) && !NOISE.contains(&word.as_str()) && !is_number(word))
        .collect()
}

/// A name without the marks of a variant: "paint" for `Paint64.exe`, `Paint-32.exe` and `paint_dx12.exe`.
pub fn without_variant(name: &str) -> String {
    let bare = |part: String| {
        let marks = ["x86", "win64", "win32", "64", "32"];
        let bare = marks.iter().find_map(|mark| part.strip_suffix(mark));
        match bare.filter(|p| p.chars().count() >= 2 && p.ends_with(char::is_alphabetic)) {
            Some(bare) => bare.to_owned(),
            None => part,
        }
    };
    let telling = parts(name).filter(|part| !VARIANTS.contains(&part.as_str()));
    telling.map(bare).collect::<Vec<_>>().join(" ")
}

pub fn is_same_but_for_variant(a: &str, b: &str) -> bool {
    // An "x" may belong to the name, as in "box64", or to the processor, as in "gamex64".
    let key = |name: &str| without_variant(name).trim_end_matches('x').to_owned();
    key(a) == key(b)
}

/// How a variant draws, by its name: what the engine does best comes first.
pub fn drawing_rank(path: &str) -> usize {
    const ORDER: [&[&str]; 6] = [
        &["dx11", "d3d11"],
        &[],
        &["dx12", "d3d12"],
        &["vulkan", "vk"],
        &["dx10"],
        &["dx9", "d3d9", "opengl"],
    ];
    let named: Vec<String> = parts(path).collect();
    let place = ORDER
        .iter()
        .position(|marks| marks.iter().any(|m| named.iter().any(|n| n == m)));
    place.unwrap_or(1)
}

pub fn resembles(a: &str, b: &str) -> bool {
    let shorter = a.chars().count().min(b.chars().count());
    shorter >= 2 && a == b || shorter >= 3 && (a.contains(b) || b.contains(a))
}

/// Does a file of this name belong to what `name` names? "cg2" does to "Cool Game 2".
pub fn fits(stem: &str, name: &str) -> bool {
    resembles(&words(stem), &words(name)) || is_short_for(&without_variant(stem), name)
}

/// What a program is for that is not the one a person means, or not the first choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Starts the program, perhaps after questions of its own.
    Launcher,
    Settings,
    Editor,
    Server,
    /// Also what starts by itself from a disc.
    Installer,
    Uninstaller,
    Updater,
    CrashReporter,
    /// The program starts it for itself.
    Helper,
    /// Something of Microsoft or of the maker of a framework, such as Java.
    Component,
    /// Has no window of its own.
    Console,
    /// Works only on the machines of its makers.
    Testing,
    /// The same program for another processor or another way of drawing.
    Variant,
    /// Damaged, or of a kind that nothing here can run.
    Unusable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// Nothing that a person wants to install or open.
    Component,
    /// What starts or prepares a disc, and what frameworks bring along for themselves.
    Framework,
    /// Made for people, beside the program.
    Companion,
}

struct Sign {
    part: &'static str,
    /// At the start of a word: "Observer" is no server.
    at_start: bool,
    origin: Origin,
    purpose: Purpose,
}

const SIGNS: [Sign; 28] = {
    use Origin::{Companion, Component, Framework};
    const fn sign(part: &'static str, at_start: bool, origin: Origin, purpose: Purpose) -> Sign {
        Sign {
            part,
            at_start,
            origin,
            purpose,
        }
    }
    [
        sign("uninst", false, Component, Purpose::Uninstaller),
        sign("unins0", false, Component, Purpose::Uninstaller),
        sign("crash", false, Component, Purpose::CrashReporter),
        sign("redist", false, Component, Purpose::Component),
        sign("dxsetup", false, Component, Purpose::Component),
        sign("dxwebsetup", false, Component, Purpose::Component),
        sign("oalinst", false, Component, Purpose::Component),
        sign("physx", false, Component, Purpose::Component),
        sign("directx", false, Component, Purpose::Component),
        sign("prereq", false, Component, Purpose::Component),
        // The first word only: Paint.NET calls its program "paintdotnet".
        sign("dotnet", true, Component, Purpose::Component),
        sign("helper", false, Component, Purpose::Helper),
        sign("update", false, Component, Purpose::Updater),
        sign("setup", true, Framework, Purpose::Installer),
        sign("install", true, Framework, Purpose::Installer),
        sign("autorun", true, Framework, Purpose::Installer),
        sign("autoplay", true, Framework, Purpose::Installer),
        sign("touchup", true, Framework, Purpose::Installer),
        sign("elevate", true, Framework, Purpose::Helper),
        sign("createdump", true, Framework, Purpose::CrashReporter),
        sign("chromedriver", true, Framework, Purpose::Component),
        sign("python", true, Framework, Purpose::Component),
        sign("java", true, Framework, Purpose::Component),
        sign("server", true, Companion, Purpose::Server),
        sign("dedicated", true, Companion, Purpose::Server),
        sign("config", true, Companion, Purpose::Settings),
        sign("settings", true, Companion, Purpose::Settings),
        sign("editor", true, Companion, Purpose::Editor),
    ]
};

/// What the name of a program says it is for. A telling word says nothing when what is looked for has it in its own name:
/// "Crash Bandicoot" is a game.
pub fn purpose_of(stem: &str, wanted: &[&str]) -> Option<Purpose> {
    let launcher = || tells(stem, "launch", false, wanted).then_some(Purpose::Launcher);
    signs(stem, wanted).next().map(|sign| sign.purpose).or_else(launcher)
}

fn signs(stem: &str, wanted: &[&str]) -> impl Iterator<Item = &'static Sign> {
    SIGNS
        .iter()
        .filter(move |sign| tells(stem, sign.part, sign.at_start, wanted))
}

/// Programs that come along with another one.
pub fn is_side_program(stem: &str, wanted: &[&str]) -> bool {
    signs(stem, wanted).next().is_some()
}

/// What starts or prepares a disc, and what frameworks bring along for themselves.
pub fn is_framework_tool(stem: &str, wanted: &[&str]) -> bool {
    signs(stem, wanted).any(|sign| sign.origin == Origin::Framework)
}

/// Uninstallers, reporters, updaters and Windows components: nothing that a person wants to install or open.
pub fn is_component(stem: &str, wanted: &[&str]) -> bool {
    signs(stem, wanted).any(|sign| sign.origin == Origin::Component)
}

/// Names that say "this one" in a game's folder.
pub fn is_main_name(stem: &str) -> bool {
    let bare = without_variant(stem);
    !bare.is_empty()
        && bare
            .split(' ')
            .all(|word| ["game", "main", "start", "play", "run"].contains(&word))
}

fn tells(stem: &str, part: &str, at_start: bool, wanted: &[&str]) -> bool {
    let lower = stem.to_lowercase();
    let own = words(stem);
    let is_wanted = |name: &&str| name.to_lowercase().contains(part) && resembles(&own, &words(name));
    let starts_word = |at: usize| {
        // Small and capital letters of a name may differ in length, then its words cannot be told apart.
        let before = stem.get(..at).unwrap_or_default();
        let capital = stem.get(at..).is_some_and(|rest| rest.starts_with(char::is_uppercase));
        !before.ends_with(char::is_alphabetic)
            || capital && before.ends_with(char::is_lowercase)
            || wanted.iter().any(|name| words(name) == words(before))
    };
    let found = lower.match_indices(part).any(|(at, _)| !at_start || starts_word(at));
    found && !wanted.iter().any(is_wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_programs() {
        for side in [
            "unins000",
            "UnityCrashHandler64",
            "FrontierServer",
            "frontierserver",
            "server_x64",
            "ModConfig",
            "javaw",
            "vcredist_x86",
            "dotnet-runtime-8.0.4",
            "AUTORUN",
            "pythonw",
        ] {
            assert!(is_side_program(side, &["Frontier"]), "{side}");
        }
        for (name, wanted) in [
            ("Observer", "x"),
            ("Frontier", "x"),
            ("CrashBandicoot", "Crash Bandicoot 1.0"),
            ("game", ""),
            ("paintdotnet", ""),
        ] {
            assert!(!is_side_program(name, &[wanted]), "{name}");
        }
        for (name, wanted, purpose) in [
            ("GameLauncher", "Game", Some(Purpose::Launcher)),
            ("Prism Launcher", "PrismLauncher-9", None),
            ("Uninstall", "Game", Some(Purpose::Uninstaller)),
            ("UnityCrashHandler64", "Game", Some(Purpose::CrashReporter)),
            ("LevelEditor", "Game", Some(Purpose::Editor)),
            ("Game", "Game", None),
        ] {
            assert_eq!(purpose_of(name, &[wanted]), purpose, "{name}");
        }
    }

    #[test]
    fn words_leave_out_versions_and_processors() {
        assert_eq!(words("SumatraPDF-3.6.1-64"), "sumatrapdf");
        assert_eq!(words("npp.8.9.9.1.portable.x64"), "npp");
        assert_eq!(words("Half-Life 2 (v1.0) Win64"), "halflife");
        assert!(resembles("sumatrapdf", "sumatrapdf"));
        assert!(resembles("game", "thegamedemo"));
        assert!(!resembles("", "game"));
        assert!(!resembles("go", "algorithm"));
        assert!(fits("cg2", "Cool Game 2") && fits("cg2_x64", "Cool Game 2") && !fits("cg3", "Cool Game 2"));
    }

    #[test]
    fn variants_have_one_name() {
        for name in [
            "Paint",
            "paint64",
            "Paint-32",
            "paint_dx12",
            "PaintWin64",
            "Paint.x64",
            "Paint_x86",
            "paint-i686",
            "paint_aarch64",
        ] {
            assert_eq!(without_variant(name), "paint", "{name}");
        }
        assert!(is_same_but_for_variant("PaintBox", "PaintBox64") && is_same_but_for_variant("gamex86", "Gamex64"));
        // These are different programs.
        assert_ne!(without_variant("Episode 1"), without_variant("Episode 2"));
        assert_eq!(without_variant("f64"), "f64");
        assert!(drawing_rank("bin/game_dx11") < drawing_rank("bin/game"));
        assert!(drawing_rank("bin/x64/game") < drawing_rank("bin/x64_dx12/game"));
    }
}
