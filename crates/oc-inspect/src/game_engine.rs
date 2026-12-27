//! Which engine a game is made with, for the start options that all games of an engine understand.

use crate::{folder, libraries, open, pe::Image, source::Source};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameEngine {
    Unity,
    Unreal,
    Godot,
}

/// Holds the game's data when that is not in a file of its own.
const GODOTS_DATA: &[u8; 8] = b"pck\0\0\0\0\0";

/// `program`: the file that is started. Unreal's small starter counts, because it passes its options on.
pub fn game_engine(program: &Path) -> Option<GameEngine> {
    let place = program.parent()?;
    let stem = program.file_stem()?.to_str()?.to_lowercase();
    let files = folder::files(place);
    let data = folder::folders(place).remove(&format!("{stem}_data"));
    if data.is_some_and(|data| folder::files(&data).keys().any(|name| UNITYS.contains(&name.as_str()))) {
        return Some(GameEngine::Unity);
    }
    if stem.ends_with("-shipping") || libraries::unreal_game(program).is_some() {
        return Some(GameEngine::Unreal);
    }
    let file = open(program).ok()?;
    let source = Source::new(&file).ok()?;
    let is_godot = Image::read(&source).ok()?.has_section(GODOTS_DATA) || files.contains_key(&format!("{stem}.pck"));
    is_godot.then_some(GameEngine::Godot)
}

/// Is it a game of RPG Maker VX Ace? Those are drawn by a library of the maker's called RGSS3. The settings beside the program
/// name it, and the program reads it from there.
pub fn uses_rgss3(program: &Path) -> bool {
    let settings = program.with_extension("ini");
    let name = settings.file_name().and_then(|n| n.to_str()).map(str::to_lowercase);
    let files = program.parent().map(folder::files).unwrap_or_default();
    name.and_then(|name| files.get(&name))
        .is_some_and(|file| names_rgss3(file))
}

/// The same for a folder with a game whose program nobody has named.
pub fn holds_rgss3(folder: &Path) -> bool {
    let files = folder::files(folder);
    let settings = files.iter().filter(|(name, _)| {
        let program = name.strip_suffix(".ini").map(|stem| format!("{stem}.exe"));
        program.is_some_and(|program| files.contains_key(&program))
    });
    settings.into_iter().any(|(_, file)| names_rgss3(file))
}

/// `Library=System\RGSS301.dll`
fn names_rgss3(settings: &Path) -> bool {
    let read = open(settings).and_then(|file| Source::new(&file)?.read(0, MAX_SETTINGS));
    // The title may be in any encoding.
    read.is_ok_and(|text| {
        String::from_utf8_lossy(&text).lines().any(|line| {
            let line = line.to_ascii_lowercase();
            let value = line.split_once('=').filter(|(key, _)| key.trim() == "library");
            let library = value.and_then(|(_, path)| path.trim().rsplit(['\\', '/']).next());
            library.is_some_and(|name| name.starts_with("rgss3") && name.ends_with(".dll"))
        })
    })
}

/// Real ones have some lines.
const MAX_SETTINGS: usize = 64 << 10;

/// One of these is in the data folder of every version.
const UNITYS: [&str; 3] = ["globalgamemanagers", "data.unity3d", "maindata"];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::Pe;
    use std::fs;

    fn engine_of(program: &str, others: &[&str], pe: Pe) -> Option<GameEngine> {
        let place = tempfile::tempdir().unwrap();
        for (name, data) in others.iter().map(|o| (*o, Vec::new())).chain([(program, pe.build())]) {
            let path = place.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        game_engine(&place.path().join(program))
    }

    #[test]
    fn engines_by_their_files() {
        let cases: [(&str, &[&str], Option<GameEngine>); 8] = [
            (
                "Rocket.exe",
                &["Rocket_Data/globalgamemanagers"],
                Some(GameEngine::Unity),
            ),
            ("Rocket.exe", &["Rocket_Data/data.unity3d"], Some(GameEngine::Unity)),
            ("Rocket.exe", &["Rocket_Data/levels.dat"], None),
            ("Tool.exe", &["Rocket_Data/globalgamemanagers", "Rocket.exe"], None),
            (
                "Rocket.exe",
                &["Rocket/Binaries/Win64/Rocket-Win64-Shipping.exe"],
                Some(GameEngine::Unreal),
            ),
            ("Rocket-Win64-Shipping.exe", &[], Some(GameEngine::Unreal)),
            ("Rocket.exe", &["Rocket.pck"], Some(GameEngine::Godot)),
            ("Rocket.exe", &["data.win"], None),
        ];
        for (program, others, wanted) in cases {
            assert_eq!(
                engine_of(program, others, Pe::default()),
                wanted,
                "{program} with {others:?}"
            );
        }
    }

    #[test]
    fn rpg_maker_vx_ace_by_the_library_it_names() {
        for (settings, text, wanted) in [
            ("Game.ini", "[Game]\r\nLibrary=System\\RGSS301.dll\r\nTitle=x", true),
            (
                "game.INI",
                "[Game]\r\nTitle=\u{3b1}\r\n library = System/rgss300.DLL \r\n",
                true,
            ),
            ("Game.ini", "[Game]\r\nLibrary=RGSS202E.dll", false),
            ("Game.ini", "[Game]\r\nTitle=RGSS301.dll", false),
            ("Other.ini", "[Game]\r\nLibrary=System\\RGSS301.dll", false),
        ] {
            let place = tempfile::tempdir().unwrap();
            let program = place.path().join("Game.exe");
            fs::write(&program, "MZ").unwrap();
            fs::write(place.path().join(settings), text).unwrap();
            assert_eq!(uses_rgss3(&program), wanted, "{settings}: {text}");
            assert_eq!(holds_rgss3(place.path()), wanted, "{settings}: {text}");
        }
        assert!(!uses_rgss3(Path::new("/nowhere/Game.exe")));
    }

    #[test]
    fn godot_with_its_data_inside() {
        let pe = Pe {
            extra_section: Some("pck".into()),
            ..Pe::default()
        };
        assert_eq!(engine_of("Rocket.exe", &[], pe), Some(GameEngine::Godot));
    }
}
