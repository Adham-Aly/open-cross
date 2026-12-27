//! Nothing that a person has made goes without a word, however large it is and however it came into the program's folder.

mod common;

use common::*;
use oc_bottles::{Added, Holds, OTHER_SAVED_DATA, SET_ASIDE, safe_fs};
use oc_model::*;
use std::{
    fs::{self, File},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

/// The program was ready at this time.
const READY: u64 = 1_700_000_000;
const LARGE: u64 = 150_000_000;

/// A game that was added from a folder.
struct Game {
    shop: Shop,
    b: BottleFile,
}
impl Game {
    fn new() -> Self {
        Self::of(Shop::new())
    }
    fn of(shop: Shop) -> Self {
        let b = shop.bottle("Game");
        let change = &mut |b: &mut BottleFile| {
            b.programs[0].target = Target::Windows {
                path: r"C:\Programs\Game\Game.exe".into(),
            };
            Ok(())
        };
        let b = shop.store.update(b.id, change).unwrap();
        let game = Self { shop, b };
        game.shop
            .store
            .save_receipt(game.b.id, &game.receipt(1, READY))
            .unwrap();
        game.write(1, "Game.exe", 2, READY - 5000);
        game.write(1, "data.pak", 4, READY - 5000);
        game
    }
    fn receipt(&self, tree: u32, ready: u64) -> Receipt {
        Receipt {
            schema: 1,
            program: self.b.programs[0].id,
            installed: ready - 10,
            ready,
            first_ready: 0,
            source_name: "Game".into(),
            source_sha256: String::new(),
            family: None,
            silent: true,
            exit_code: None,
            tree,
            engine: engine(),
            uninstall_command: String::new(),
        }
    }
    fn folder(&self, tree: u32) -> PathBuf {
        self.shop.layout.tree(self.b.id, tree).join("drive_c/Programs/Game")
    }
    fn write(&self, tree: u32, name: &str, size: u64, at: u64) {
        write(&self.folder(tree).join(name), size, at);
    }
    /// A new bottle for the program, after the first was removed.
    fn bottle_again(&self, name: &str, path: &str) -> BottleFile {
        let store = &self.shop.store;
        let file = path.rsplit('\\').next();
        let mut b = bottle(name);
        b.programs[0].target = Target::Windows { path: path.into() };
        b.files_folder = store.files_folder_for(name, file).unwrap();
        b.live_tree = 0;
        store.save(&b).unwrap();
        fs::create_dir_all(self.shop.layout.tree(b.id, 1).join("drive_c")).unwrap();
        store.bring_progress_back(&b, 1).unwrap();
        b
    }
    fn beside(&self, b: &BottleFile) -> Vec<PathBuf> {
        let added = Added {
            program: &b.programs[0],
            main: true,
        };
        self.shop.store.bring_saves_beside(b, 1, &[added]).unwrap()
    }
    fn again(&self, name: &str, path: &str) -> BottleFile {
        let b = self.bottle_again(name, path);
        self.beside(&b);
        b
    }
    fn tree_of(&self, b: &BottleFile) -> PathBuf {
        self.shop.layout.tree(b.id, 1).join("drive_c")
    }
    fn kept(&self) -> PathBuf {
        let files = self.shop.layout.program_files(&self.b.files_folder);
        files.join(OTHER_SAVED_DATA).join("Programs/Game")
    }
}
fn write(path: &Path, size: u64, at: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = File::create(path).unwrap();
    file.set_len(size).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(at)).unwrap();
}
fn size(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|m| m.len())
}

/// Every file below, by its path.
fn names(folder: &Path) -> Vec<String> {
    let all = if folder.exists() {
        snapshot(folder)
    } else {
        Default::default()
    };
    // Disks of other kinds get a second file for what macOS notes about the first.
    let is_macos_own = |p: &Path| p.file_name().unwrap().to_str().unwrap().starts_with("._");
    let files = all
        .keys()
        .filter(|p| p.symlink_metadata().unwrap().is_file() && !is_macos_own(p));
    files
        .map(|p| p.strip_prefix(folder).unwrap().to_str().unwrap().to_owned())
        .collect()
}

#[test]
fn saves_stay_whatever_their_size_when_the_files_do() {
    let game = Game::new();
    game.write(1, "Saves/world.dat", LARGE, READY + 100);
    game.write(1, "score", 3, READY + 100);
    game.write(1, "unknown.dat", LARGE, READY + 100);
    assert_eq!(game.shop.store.size_in_bottle(game.b.id).unwrap(), 2 * LARGE + 3);
    game.shop.store.delete(game.b.id, false).unwrap();
    assert_eq!(names(&game.kept()), ["Saves/world.dat", "score", "unknown.dat"]);
    assert_eq!(size(&game.kept().join("Saves/world.dat")), Some(LARGE));
}

#[test]
fn what_goes_is_known_before() {
    let game = Game::new();
    let store = &game.shop.store;
    let files = game.shop.layout.program_files("Game");
    game.write(1, "Saves/world.dat", 50_000, READY + 100);
    // Could be a download. It counts with the program, and a copy has it all the same.
    game.write(1, "unknown.dat", LARGE, READY + 100);
    for (path, bytes) in [
        ("Documents/My Games/Game/Saves/1", 10_000),
        ("Saved Games/x", 20_000),
        ("Other Saved Data/users/user/AppData/y", 30_000),
        ("Documents/Letters/a.txt", 7),
        ("Documents/Letters/old/b.txt", 8),
        ("Documents/.DS_Store", 9),
    ] {
        write(&files.join(path), bytes, READY + 100);
    }
    symlink(&game.shop.place.root, files.join("Documents/away")).unwrap();
    let goes = store.what_goes(game.b.id).unwrap();
    let saves: Vec<_> = goes.saves.iter().map(|p| (p.holds, p.path.clone(), p.bytes)).collect();
    assert_eq!(
        saves,
        [
            (Holds::Files, files.clone(), 60_000),
            (Holds::OwnFolder, game.folder(1), 50_000)
        ]
    );
    let documents = goes.documents;
    assert_eq!((documents.count, documents.bytes), (2, 15));
    assert_eq!(documents.path, files.join("Documents/Letters"));
}

#[test]
fn everything_goes_and_nothing_else() {
    let game = Game::new();
    let shop = &game.shop;
    let victim = shop.place.victim();
    let other = shop.bottle("Game 2");
    let steam = shop.place.root.join("My Games/Steam");
    shop.store
        .make_steam_folder(game.b.id, steam.parent().unwrap())
        .unwrap();
    for path in [
        steam.join("steamapps/common/Fx/fx.exe"),
        steam.with_file_name("Holiday.txt"),
    ] {
        write(&path, 5, READY);
    }
    let files = shop.layout.program_files("Game");
    for path in ["Documents/letter.txt", "Other Saved Data/x", "Set Aside/1/x"] {
        write(&files.join(path), 5, READY);
    }
    symlink(&victim.folder, files.join("Documents/away")).unwrap();
    symlink(&victim.folder, steam.join("steamapps/away")).unwrap();
    symlink(&victim.folder, game.folder(1).join("away")).unwrap();
    let before = snapshot(&shop.layout.program_files("Game 2"));

    let games = shop.store.steam_folders(game.b.id, &steam).unwrap();
    shop.store.delete_with_games(game.b.id, &games).unwrap();
    victim.assert_untouched();
    assert!(!files.exists() && !steam.exists() && !shop.layout.bottle(game.b.id).exists());
    assert_eq!(names(steam.parent().unwrap()), ["Holiday.txt"]);
    assert_eq!(shop.store.list().unwrap(), std::slice::from_ref(&other));
    assert_eq!(snapshot(&shop.layout.program_files("Game 2")), before);
    let left: Vec<_> = safe_fs::list(&shop.layout.program_files("")).unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
}

/// The name of a files folder in a mark leads to no folder that somebody else uses.
#[test]
fn a_removal_that_was_begun_takes_only_what_is_still_its_own() {
    let game = Game::new();
    let shop = &game.shop;
    let folder = shop.layout.bottle(game.b.id);
    // Added again under the same name since.
    fs::rename(shop.layout.bottle_file(game.b.id), folder.join("bottle.removed")).unwrap();
    let again = shop.bottle("Game");
    let letter = shop.layout.program_files("Game").join("Documents/letter.txt");
    write(&letter, 5, READY);
    fs::write(folder.join("deleted.toml"), "schema = 1\nfiles = \"Game\"\n").unwrap();
    shop.store.delete(game.b.id, false).unwrap();
    assert!(letter.exists());
    assert_eq!(shop.store.ids().unwrap(), [again.id]);
}

/// Whoever then removes the bottle and keeps the files keeps them.
#[test]
fn a_mark_that_never_counted_takes_nothing_along() {
    let game = Game::new();
    let shop = &game.shop;
    let letter = shop.layout.program_files("Game").join("Documents/letter.txt");
    write(&letter, 5, READY);
    let in_the_way = shop.layout.program_files(&format!(".removed-{}", game.b.id));
    fs::create_dir(&in_the_way).unwrap();
    shop.store.delete(game.b.id, true).unwrap_err();
    fs::remove_dir(&in_the_way).unwrap();
    assert_eq!(shop.store.list().unwrap(), std::slice::from_ref(&game.b));
    let locked = shop.layout.tree(game.b.id, 1).join("mounted");
    fs::create_dir(&locked).unwrap();
    // Its trees cannot go now, so the folder of the bottle stays for another time.
    let disk = Disk::new(&shop.place, "APFS", &locked);
    shop.store.delete(game.b.id, false).unwrap_err();
    drop(disk);
    shop.store.delete(game.b.id, false).unwrap();
    assert_eq!(shop.store.ids().unwrap(), []);
    assert!(letter.exists());
}

/// What the program has saved in every place, and what the person has.
fn played(game: &Game) -> Vec<&'static str> {
    let drive = game.shop.layout.tree(game.b.id, 1).join("drive_c");
    let files = game.shop.layout.program_files("Game");
    let inside = ["users/user/AppData/LocalLow/Maker/Game/1.dat", "ProgramData/Maker/y"];
    for path in inside {
        write(&drive.join(path), 7, READY + 100);
    }
    game.write(1, "Saves/world.dat", LARGE, READY + 100);
    game.write(1, "unknown.dat", LARGE, READY + 100);
    write(&files.join("Documents/letter.txt"), 5, READY - 100);
    write(&files.join("Saved Games/x"), 5, READY);
    let key = "\n[Software\\\\Maker\\\\Game] 1700000100\n\"level\"=\"9\"\n";
    fs::write(
        game.shop.layout.tree(game.b.id, 1).join("user.reg"),
        format!("WINE REGISTRY Version 2\n{key}"),
    )
    .unwrap();
    vec![
        "About These Saves.txt",
        "Documents/letter.txt",
        "Other Saved Data/ProgramData/Maker/y",
        "Other Saved Data/Programs/Game/Saves/world.dat",
        "Other Saved Data/Programs/Game/unknown.dat",
        "Other Saved Data/programs.toml",
        "Other Saved Data/user.reg",
        "Other Saved Data/users/user/AppData/LocalLow/Maker/Game/1.dat",
        "Saved Games/x",
    ]
}

#[test]
fn a_copy_has_everything_and_comes_back_into_another_version() {
    for kind in ["APFS", "ExFAT"] {
        let game = Game::new();
        let (shop, store) = (&game.shop, &game.shop.store);
        let at = shop.place.root.join("disk");
        fs::create_dir(&at).unwrap();
        let _disk = Disk::sized(&shop.place, kind, &at, "600m");
        let whole = played(&game);
        let copy = at.join("Game Saves");
        store.save_copy(game.b.id, &copy).unwrap();
        assert_eq!(names(&copy), whole, "{kind}");
        let known = store.saves_copy(&copy).unwrap().unwrap();
        assert_eq!(known.name, "Game");
        assert!(known.bytes > 2 * LARGE && known.made > READY);
        assert!(store.is_copy_of(&copy, &game.b));
        assert_eq!(store.saves_copy(&at).unwrap(), None);
        store.delete(game.b.id, true).unwrap();

        let mut b = game.again("Game 2.0", r"C:\Programs\Game 2.0\Game.exe");
        b = store
            .update(b.id, &mut |b| {
                b.live_tree = 1;
                Ok(())
            })
            .unwrap();
        store.link_user_folders(&b, 1).unwrap();
        assert!(store.is_copy_of(&copy, &b));
        let drive = game.tree_of(&b);
        write(&drive.join("Programs/Game 2.0/Saves/world.dat"), 9, READY + 5000);
        write(&drive.join("users/user/Documents/letter.txt"), 5, READY - 100);
        let back = store.bring_copy_back(b.id, &copy).unwrap();
        // They came with another tree, and nothing is left of the one before.
        b = store.load(b.id).unwrap();
        assert_eq!(store.trees(b.id).unwrap(), [b.live_tree]);
        let drive = shop.layout.tree(b.id, b.live_tree).join("drive_c");
        assert_eq!(
            size(&drive.join("Programs/Game 2.0/Saves/world.dat")),
            Some(LARGE),
            "{kind}"
        );
        assert_eq!(size(&drive.join("Programs/Game 2.0/unknown.dat")), Some(LARGE));
        for path in [
            "users/user/AppData/LocalLow/Maker/Game/1.dat",
            "ProgramData/Maker/y",
            "users/user/Documents/letter.txt",
            "users/user/Saved Games/x",
        ] {
            assert!(drive.join(path).exists(), "{kind}: {path}");
        }
        let registry = fs::read_to_string(drive.with_file_name("user.reg")).unwrap();
        assert!(registry.contains("\"level\"=\"9\""), "{registry}");
        // Only what differs gave way.
        let aside = back.set_aside.unwrap();
        assert_eq!(names(&aside), ["Programs/Game 2.0/Saves/world.dat"]);
        assert_eq!(back.files, 5, "{kind}");
        // Once more changes nothing.
        let again = store.bring_copy_back(b.id, &copy).unwrap();
        assert_eq!((again.files, again.set_aside), (0, None));
        assert_eq!(names(&copy), whole);
    }
}

/// The copy is older than what is there. The person has chosen it.
#[test]
fn a_copy_that_was_brought_back_wins_also_after_an_undo() {
    let game = Game::new();
    let store = &game.shop.store;
    played(&game);
    game.write(1, "options.ini", 3, READY + 100);
    let copy = game.shop.place.root.join("Copy");
    store.save_copy(game.b.id, &copy).unwrap();

    store.clone_tree((game.b.id, 1), (game.b.id, 2)).unwrap();
    store.save_receipt(game.b.id, &game.receipt(2, READY + 90_000)).unwrap();
    store
        .update(game.b.id, &mut |b| {
            (b.live_tree, b.previous_tree) = (2, Some(1));
            Ok(())
        })
        .unwrap();
    for tree in [1, 2] {
        game.write(tree, "options.ini", 8, READY + 50_000);
    }
    let later = "WINE REGISTRY Version 2\n\n[Software\\\\Maker\\\\Game] 1700090000\n\"level\"=\"1\"\n";
    fs::write(game.shop.layout.tree(game.b.id, 2).join("user.reg"), later).unwrap();
    let back = store.bring_copy_back(game.b.id, &copy).unwrap();
    assert_eq!(
        names(&back.set_aside.unwrap()),
        ["Programs/Game/options.ini", "user.reg"]
    );
    let b = store.load(game.b.id).unwrap();
    store.take_progress_along(&b, 1).unwrap();
    for tree in [1, b.live_tree] {
        assert_eq!(size(&game.folder(tree).join("options.ini")), Some(3), "tree {tree}");
    }
    let registry = fs::read_to_string(game.shop.layout.tree(b.id, b.live_tree).join("user.reg")).unwrap();
    assert!(registry.contains("\"level\"=\"9\"") && !registry.contains("\"level\"=\"1\""));
    // And a second copy has the same, although all of it is older than the program now.
    let second = game.shop.place.root.join("Second");
    store.save_copy(b.id, &second).unwrap();
    assert_eq!(
        size(&second.join("Other Saved Data/Programs/Game/options.ini")),
        Some(3)
    );
}

#[test]
fn a_copy_is_whole_or_it_fails() {
    let game = Game::new();
    played(&game);
    let at = game.shop.place.root.join("disk");
    fs::create_dir(&at).unwrap();
    let _disk = Disk::new(&game.shop.place, "APFS", &at);
    let e = game.shop.store.save_copy(game.b.id, &at.join("Copy")).unwrap_err();
    assert_eq!(e.code, Code::DiskFull);
}

/// Somebody may have been sent one.
#[test]
fn a_copy_leads_nowhere_outside_and_brings_no_programs() {
    let game = Game::new();
    let store = &game.shop.store;
    let victim = game.shop.place.victim();
    played(&game);
    let copy = game.shop.place.root.join("Copy");
    store.save_copy(game.b.id, &copy).unwrap();
    let data = copy.join(OTHER_SAVED_DATA);
    for path in [
        "Programs/Game/evil.dll",
        "windows/system32/evil.dll",
        "opencross/x",
        "windows/evil.exe",
    ] {
        write(&data.join(path), 5, READY);
    }
    symlink(&victim.folder, data.join("ProgramData/away")).unwrap();
    symlink(&victim.folder, copy.join("Documents/away")).unwrap();
    let list = data.join("programs.toml");
    let text = fs::read_to_string(&list).unwrap();
    for folder in ["Programs/Game", "../../../victim", "Programs/../.."] {
        fs::write(&list, text.replace("Programs/Game", folder)).unwrap();
        store.bring_copy_back(game.b.id, &copy).unwrap();
        victim.assert_untouched();
    }
    let tree = game
        .shop
        .layout
        .tree(game.b.id, store.load(game.b.id).unwrap().live_tree);
    let found = names(&tree);
    assert!(
        !found.iter().any(|n| n.contains("evil") || n.contains("away")),
        "{found:?}"
    );
    assert!(!tree.join("drive_c/opencross/x").exists());
}

#[test]
fn a_large_save_beside_the_program_goes_along_when_an_update_is_undone() {
    let mut game = Game::new();
    game.write(1, "world.dat", LARGE, READY + 100);
    game.shop.store.clone_tree((game.b.id, 1), (game.b.id, 2)).unwrap();
    game.shop
        .store
        .save_receipt(game.b.id, &game.receipt(2, READY + 1000))
        .unwrap();
    let change = &mut |b: &mut BottleFile| {
        (b.live_tree, b.previous_tree) = (2, Some(1));
        Ok(())
    };
    game.b = game.shop.store.update(game.b.id, change).unwrap();
    game.write(2, "world.dat", LARGE + 7, READY + 2000);
    game.write(2, "another world.dat", LARGE, READY + 2000);
    game.shop.store.take_progress_along(&game.b, 1).unwrap();
    assert_eq!(size(&game.folder(1).join("world.dat")), Some(LARGE + 7));
    assert_eq!(size(&game.folder(1).join("another world.dat")), Some(LARGE));
}

#[test]
fn saves_that_came_with_the_folder_stay_although_nobody_has_played_since() {
    let game = Game::new();
    for name in ["Saves/slot 1.dat", "save02.dat", "world/one.sav"] {
        game.write(1, name, 5, READY - 4000);
    }
    game.shop.store.delete(game.b.id, false).unwrap();
    assert_eq!(names(&game.kept()), ["Saves/slot 1.dat", "save02.dat", "world/one.sav"]);
}

#[test]
fn a_mod_goes_with_the_program_but_not_what_somebody_made_of_it() {
    let game = Game::new();
    let (at, id) = (READY + 100, AdditionId::new());
    let tree = game.shop.layout.tree(game.b.id, 1);
    let mut list = String::from("schema = 1\n");
    for name in ["mods/sky.png", "mods/rules.txt", "saves/from a friend"] {
        game.write(1, name, 5, at);
        list += &format!("[[file]]\npath = \"Programs/Game/{name}\"\nsize = 5\nmodified = {at}\n");
    }
    let folder = oc_bottles::addition_folder(&tree, id);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("files.toml"), list).unwrap();
    game.write(1, "mods/rules.txt", 6, at + 50);
    game.shop.store.delete(game.b.id, false).unwrap();
    assert_eq!(names(&game.kept()), ["mods/rules.txt", "saves/from a friend"]);
}

/// Before there were folders for it, programs saved wherever they liked.
#[test]
fn saves_in_strange_places_stay_too() {
    let game = Game::new();
    let drive = game.shop.layout.tree(game.b.id, 1).join("drive_c");
    let write = |path: &str, at| {
        let path = drive.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "x").unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(at)).unwrap();
    };
    let saved = [
        "Projects/drawing.dwg",
        "highscore.dat",
        "users/user/Desktop/made.exe",
        "windows/OldGame.ini",
    ];
    for path in saved {
        write(path, READY + 100);
    }
    for path in [
        "windows/win.ini",
        "windows/system32/x.ini",
        "windows/x.log",
        "users/user/AppData/Roaming/a.dll",
    ] {
        write(path, READY + 100);
    }
    write("Setup/by the installer.txt", READY - 5);
    game.shop.store.delete(game.b.id, false).unwrap();
    let kept = game.shop.layout.program_files("Game").join(OTHER_SAVED_DATA);
    let mut found = names(&kept);
    found.retain(|n| n != "programs.toml");
    assert_eq!(found, saved);
    let b = game.again("Game", r"C:\Programs\Game\Game.exe");
    for path in saved {
        assert!(game.tree_of(&b).join(path).exists(), "{path}");
    }
}

/// Nothing else has made the folder for it by then.
#[test]
fn a_single_save_at_the_top_of_the_drive_stays_too() {
    let game = Game::new();
    let save = game.shop.layout.tree(game.b.id, 1).join("drive_c/highscore.dat");
    write(&save, 3, READY + 100);
    let copy = game.shop.layout.home.join("copy");
    game.shop.store.save_copy(game.b.id, &copy).unwrap();
    game.shop.store.delete(game.b.id, false).unwrap();
    for folder in [copy, game.shop.layout.program_files("Game")] {
        let save = folder.join(OTHER_SAVED_DATA).join("highscore.dat");
        assert_eq!(size(&save), Some(3), "{}", save.display());
    }
}

#[test]
fn another_version_or_shape_finds_them() {
    for (name, path, found) in [
        ("Game", r"C:\Programs\Game\Game.exe", true),
        ("Game 2.1", r"C:\Programs\Game 2.1\Game.exe", true),
        ("Game v3.0 (x64)", r"C:\Programs\G\Game64.exe", true),
        ("Game", r"C:\Program Files\Maker\bin\Game.exe", true),
        ("Game 2", r"C:\Programs\Game 2\Game2.exe", false),
        ("Other", r"C:\Programs\Other\Game.exe", false),
    ] {
        let game = Game::new();
        game.write(1, "Saves/slot", 5, READY + 100);
        game.shop.store.delete(game.b.id, false).unwrap();
        let b = game.again(name, path);
        let folder = path[3..].split('\\').take(2).collect::<Vec<_>>().join("/");
        let slot = size(&game.tree_of(&b).join(folder).join("Saves/slot"));
        assert_eq!(
            (slot.is_some(), b.files_folder == "Game"),
            (found, found),
            "{name} {path}"
        );
    }
}

#[test]
fn a_new_copy_does_not_take_the_place_of_a_save() {
    let game = Game::new();
    let played = READY + 1000;
    for name in ["Saves/slot", "Saves/other", "options.ini", "score"] {
        game.write(1, name, 5, played);
    }
    game.shop.store.delete(game.b.id, false).unwrap();
    let b = game.bottle_again("Game", r"C:\Programs\Game\Game.exe");
    let folder = game.tree_of(&b).join("Programs/Game");
    let built = played + 100_000;
    for name in ["Game.exe", "data.pak", "Saves/slot", "options.ini", "score"] {
        write(&folder.join(name), 9, built);
    }
    // On another computer it was played further than here.
    write(&folder.join("Saves/other"), 9, built + 50_000);
    let gave_way = game.beside(&b);
    let gave_way: Vec<_> = gave_way.iter().map(|p| p.to_str().unwrap()).collect();
    assert_eq!(
        gave_way,
        [
            "Programs/Game/Saves/slot",
            "Programs/Game/options.ini",
            "Programs/Game/score"
        ]
    );
    for (name, bytes) in [
        ("Saves/slot", 5),
        ("options.ini", 5),
        ("score", 5),
        ("Saves/other", 9),
        ("data.pak", 9),
    ] {
        assert_eq!(size(&folder.join(name)), Some(bytes), "{name}");
    }
    // Known as the person's, although they are older than the program now. And all of it can be done again.
    let added = Added {
        program: &b.programs[0],
        main: true,
    };
    let known = game.shop.store.brought_back(&b, 1, &added).unwrap();
    let known: Vec<_> = known.iter().map(String::as_str).collect();
    assert_eq!(
        known,
        [
            "programs/game/options.ini",
            "programs/game/saves/slot",
            "programs/game/score"
        ]
    );
    assert!(game.beside(&b).is_empty());

    // Whatever was replaced can still be found.
    game.shop
        .store
        .set_aside(&b, 1, Path::new("Programs/Game/Saves/slot"))
        .unwrap();
    let aside = game.shop.layout.program_files("Game").join(SET_ASIDE);
    let name = &names(&aside)[0];
    let (when, file) = name.split_once('/').unwrap();
    assert_eq!(file, "Programs/Game/Saves/slot");
    // As `date` writes it, to the minute before or after.
    let date = |seconds: i64| {
        let mut date = std::process::Command::new("/bin/date");
        let out = date
            .args([&format!("-v{seconds}S"), "+%Y-%m-%d %H.%M"])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    assert!(
        [date(-30), date(0)].iter().any(|d| when.starts_with(d.as_str())),
        "{when}"
    );
}

#[test]
fn a_list_that_somebody_wrote_leads_nowhere_else() {
    let game = Game::new();
    let victim = game.shop.place.victim();
    game.write(1, "Saves/slot", 5, READY + 100);
    game.shop.store.delete(game.b.id, false).unwrap();
    let list = game
        .shop
        .layout
        .program_files("Game")
        .join(OTHER_SAVED_DATA)
        .join("programs.toml");
    let text = fs::read_to_string(&list).unwrap();
    assert!(text.contains("folder = \"Programs/Game\""), "{text}");
    for bad in ["../../../victim", "/etc", "Programs/../.."] {
        fs::write(&list, text.replace("Programs/Game", bad)).unwrap();
        let b = game.again("Game", r"C:\Programs\Game\Game.exe");
        victim.assert_untouched();
        assert!(!game.tree_of(&b).join("Programs/Game/precious.txt").exists());
        game.shop.store.delete(b.id, false).unwrap();
        fs::write(&list, "nonsense [").unwrap();
    }
}

#[test]
fn the_places_of_a_program() {
    let game = Game::new();
    game.write(1, "score", 3, READY + 100);
    let tree = game.shop.layout.tree(game.b.id, 1);
    let drive = tree.join("drive_c");
    for path in [
        "users/user/AppData/LocalLow/Maker/Game/Saves/1",
        "users/user/AppData/LocalLow/Maker/Game/settings",
        "users/user/AppData/Roaming/Other/x",
        "ProgramData/Maker/y",
    ] {
        write(&drive.join(path), 7, READY + 100);
    }
    let key = "\n[Software\\\\Maker\\\\Game] 9\n\"x\"=\"y\"\n";
    fs::write(tree.join("user.reg"), format!("WINE REGISTRY Version 2\n{key}")).unwrap();
    let places = game.shop.store.save_places(game.b.id).unwrap();
    let mut found: Vec<_> = places.iter().map(|p| (p.holds, p.path.clone(), p.bytes)).collect();
    let registry = found.pop().unwrap();
    assert_eq!(
        (registry.0, registry.1),
        (Holds::Registry, r"HKEY_CURRENT_USER\Software\Maker\Game".into())
    );
    assert_eq!(
        found,
        [
            (Holds::OwnFolder, drive.join("Programs/Game"), 9),
            (Holds::AppData, drive.join("users/user/AppData/LocalLow/Maker/Game"), 14),
            (Holds::AppData, drive.join("users/user/AppData/Roaming/Other"), 7),
            (Holds::AllUsers, drive.join("ProgramData/Maker"), 7),
        ]
    );
}
