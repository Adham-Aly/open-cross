//! Ways in which something of a person's was once lost, found by a review: in a removal that was interrupted, an undo, a copy of
//! the saves and bringing that back.
mod common;

use common::*;
use oc_bottles::{OTHER_SAVED_DATA, SET_ASIDE, SteamFolder, safe_fs};
use oc_model::*;
use std::{
    fs::{self, File},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const READY: u64 = 1_700_000_000;

fn write(path: &Path, text: &str, at: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    let file = File::options().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(at)).unwrap();
}
fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| format!("({e})"))
}
fn receipt(b: &BottleFile, tree: u32, ready: u64) -> Receipt {
    Receipt {
        schema: 1,
        program: b.programs[0].id,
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
/// Installed at READY into C:\Program Files\Game by an installer.
fn game() -> (Shop, BottleFile, PathBuf) {
    let shop = Shop::new();
    let b = shop.bottle("Game");
    shop.store.save_receipt(b.id, &receipt(&b, 1, READY)).unwrap();
    let drive = shop.layout.tree(b.id, 1).join("drive_c");
    write(&drive.join("Program Files/Game/Game.exe"), "x", READY - 5000);
    (shop, b, drive)
}
fn all(folder: &Path) -> Vec<String> {
    if !folder.exists() {
        return vec![];
    }
    let found = snapshot(folder);
    let files = found.keys().filter(|p| p.is_file());
    files
        .map(|p| p.strip_prefix(folder).unwrap().to_str().unwrap().to_owned())
        .collect()
}
/// An update came at `ready`: tree 2 is live, tree 1 the one before.
fn update(shop: &Shop, b: &BottleFile, ready: u64) -> (BottleFile, PathBuf) {
    shop.store.clone_tree((b.id, 1), (b.id, 2)).unwrap();
    shop.store.save_receipt(b.id, &receipt(b, 2, ready)).unwrap();
    let b = shop
        .store
        .update(b.id, &mut |b| {
            (b.live_tree, b.previous_tree) = (2, Some(1));
            Ok(())
        })
        .unwrap();
    let drive = shop.layout.tree(b.id, 2).join("drive_c");
    (b, drive)
}

/// What keeps a removal from reaching its end: a log that cannot be read. Returns that.
fn obstacle(shop: &Shop) -> PathBuf {
    let log = shop.layout.own_logs().join("job-1.log");
    write(&log, "x", READY);
    fs::set_permissions(&log, fs::Permissions::from_mode(0o000)).unwrap();
    log
}
/// A Steam in the chosen folder, with its program and a game. Returns the folder it got.
fn steam(shop: &Shop, chosen: &Path) -> (BottleFile, PathBuf) {
    let b = shop.bottle("Steam");
    let name = shop.store.make_steam_folder(b.id, chosen).unwrap();
    let folder = chosen.join(name);
    assert_eq!(all(&folder), [""; 0], "it is new and empty");
    install(&folder);
    (b, folder)
}
fn install(folder: &Path) {
    write(&folder.join(GAME), "game", READY);
    write(&folder.join("steam.exe"), "Steam's", READY);
    write(&folder.join("music/x"), "Steam's", READY);
    let list = "steam.exe,7;1\nmusic\\x,7;1\npackage\\x,7;1\n";
    write(&folder.join("package/steam_client_win64.installed"), list, READY);
}
const GAME: &str = "steamapps/common/Old/old.exe";
fn delete(shop: &Shop, b: &BottleFile, folder: &Path) -> Result<()> {
    let folders = shop.store.steam_folders(b.id, folder).unwrap();
    shop.store.delete_with_games(b.id, &folders)
}
fn games(shop: &Shop) -> PathBuf {
    shop.place.root.join("Games")
}

/// Steam was removed, which could not be finished, and added again since. Then comes the next start.
#[test]
fn steam_that_was_added_again_keeps_its_games() {
    let shop = Shop::new();
    let (old, first) = steam(&shop, &games(&shop));
    write(&games(&shop).join("Holiday.txt"), "mine", READY);
    let log = obstacle(&shop);
    delete(&shop, &old, &first).unwrap_err();
    assert!(!first.exists() && shop.store.list().unwrap().is_empty());

    let (new, second) = steam(&shop, &games(&shop));
    assert_eq!(second, first, "the name is free");
    // What every start does with a bottle folder without a bottle.toml, for as long as something is in the way.
    let before = all(&second);
    for _ in 0..2 {
        shop.store.delete(old.id, false).unwrap_err();
        assert_eq!(all(&second), before);
    }
    fs::set_permissions(&log, fs::Permissions::from_mode(0o600)).unwrap();
    shop.store.delete(old.id, false).unwrap();
    assert_eq!(shop.store.ids().unwrap(), [new.id]);
    assert_eq!(all(&second), before);
    assert_eq!(read(&games(&shop).join("Holiday.txt")), "mine");
}

/// Adding it again does not wait until the last of many games has gone.
#[test]
fn steam_can_be_added_while_the_old_one_goes() {
    let shop = Shop::new();
    let (old, first) = steam(&shop, &games(&shop));
    // The person's own, in there.
    write(&first.join("Backup/song.mp3"), "mine", READY);
    fill(&first.join("steamapps/common/Old"), 20_000);
    let (new, second) = std::thread::scope(|scope| {
        let removing = scope.spawn(|| delete(&shop, &old, &first));
        wait_for("the old one to leave the library", || {
            shop.store.list().unwrap().is_empty()
        });
        let new = steam(&shop, &games(&shop));
        assert!(!removing.is_finished(), "too fast to tell anything");
        removing.join().unwrap().unwrap();
        new
    });
    assert_eq!(second, games(&shop).join("Steam 2"));
    assert_eq!(all(&first), ["Backup/song.mp3"]);
    // The new one goes as well, and the next has nothing to do with what is left.
    delete(&shop, &new, &second).unwrap();
    assert_eq!(all(&games(&shop)), ["Steam/Backup/song.mp3"]);
    let (_, third) = steam(&shop, &games(&shop));
    assert_eq!(third, second);
}

/// Killed at any moment, a removal has either not begun or is finished at the next start.
#[test]
fn a_mark_of_a_removal_leads_only_to_folders_of_that_bottle() {
    let shop = Shop::new();
    let (b, folder) = steam(&shop, &games(&shop));
    let theirs = games(&shop).join("Holiday");
    write(&theirs.join("steamapps/x"), "mine", READY);
    let mark = format!("schema = 1\nfiles = \"Steam\"\ngames = [{folder:?}, {theirs:?}]\n");
    let mark = |b: &BottleFile| fs::write(shop.layout.bottle(b.id).join("deleted.toml"), &mark).unwrap();
    // Only begun: the bottle is there.
    mark(&b);
    let before = all(&folder);
    shop.store.delete(b.id, false).unwrap();
    assert_eq!(all(&folder), before, "it was to go without its games");
    // Of a bottle that is gone, so it may be had by the next one.
    let again = shop.bottle("Steam");
    let name = shop.store.make_steam_folder(again.id, &games(&shop)).unwrap();
    assert_eq!((games(&shop).join(name), all(&folder)), (folder.clone(), before));
    // And now to the end.
    mark(&again);
    fs::remove_file(shop.layout.bottle_file(again.id)).unwrap();
    shop.store.delete(again.id, false).unwrap();
    assert!(!folder.exists() && theirs.join("steamapps/x").exists());
    assert!(shop.store.ids().unwrap().is_empty());
}

/// Whatever was in the chosen folder, also in one that is called Steam.
#[test]
fn a_folder_that_was_there_is_never_touched() {
    let shop = Shop::new();
    let chosen = games(&shop);
    let mine = [
        "Steam 2/steam.exe",
        "Steam/config/router.txt",
        "Steam/steamapps/common/x",
        "Steam/my own backup.zip",
    ];
    for path in mine {
        write(&chosen.join(path), "mine", READY);
    }
    let before = all(&chosen);
    let (b, folder) = steam(&shop, &chosen);
    assert_eq!(folder, chosen.join("Steam 3"));
    // Put there later: by its name nobody can tell that it is Steam's.
    let alike = [
        "Backup.dll",
        "My Tool.exe",
        "My Tool.exe.old",
        "Screenshots.old",
        "Steam Guard codes.txt",
        "ssfn notes",
    ];
    for name in alike {
        write(&folder.join(name), "mine", READY);
    }
    write(&folder.join("steam backup/half.csd"), "mine", READY);
    write(&folder.join("userdata/1/save.dat"), "level 9", READY);
    let steams = [
        "ssfn1234567890123",
        "uninstall.exe",
        "Steam.exe.old",
        "crashhandler.dll",
        ".crash",
        "logs/x",
    ];
    steams
        .iter()
        .for_each(|name| write(&folder.join(name), "Steam's", READY));
    fs::write(folder.join(".DS_Store"), "Finder's").unwrap();
    let told = shop.store.steam_folders(b.id, &folder).unwrap();
    assert_eq!((told.len(), told[0].goes), (1, true));
    let mut stays: Vec<_> = alike.into_iter().chain(["steam backup"]).map(str::to_owned).collect();
    stays.sort();
    assert_eq!(told[0].stays, stays);
    shop.store.delete_with_games(b.id, &told).unwrap();
    let left = all(&folder);
    assert_eq!(left.len(), 8, "{left:?}");
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(all(&chosen), before);
}

/// The folder for Steam's games was changed. What somebody has moved there is still ours, and a copy that stayed too.
#[test]
fn a_folder_that_steam_had_before_goes_too() {
    let shop = Shop::new();
    let (first, second) = (shop.place.root.join("First"), shop.place.root.join("Second"));
    let (b, folder) = steam(&shop, &first);
    fs::create_dir(&second).unwrap();
    run(Command::new("/bin/cp").arg("-R").args([&folder, &second.join("Steam")]));
    shop.store.note_steam_folder(b.id, &second.join("Steam")).unwrap();
    let folders = shop.store.steam_folders(b.id, &second.join("Steam")).unwrap();
    let paths: Vec<_> = folders.iter().map(|f| (&f.path, f.goes)).collect();
    assert_eq!(paths, [(&second.join("Steam"), true), (&folder, true)]);
    shop.store.delete_with_games(b.id, &folders).unwrap();
    assert_eq!((all(&first), all(&second)), (vec![], vec![]));

    // One that was there already is told, and stays.
    let (b, folder) = steam(&shop, &first);
    install(&second.join("Steam"));
    shop.store.note_steam_folder(b.id, &second.join("Steam")).unwrap();
    let folders = shop.store.steam_folders(b.id, &second.join("Steam")).unwrap();
    assert!(!folders[0].goes && folders[0].stays.len() == 4 && folders[1].goes);
    shop.store.delete_with_games(b.id, &folders).unwrap();
    assert!(!folder.exists() && all(&second).len() == 4);
}

/// The disk with the games is gone, or a link is in the place of the folder. That is told, and the rest goes.
#[test]
fn what_nobody_can_reach_keeps_nothing_else_from_going() {
    let shop = Shop::new();
    let (b, folder) = steam(&shop, &games(&shop));
    let away = Path::new("/Volumes/not there/Steam");
    let disk = shop.place.root.join("Disk/Steam");
    fs::create_dir_all(disk.parent().unwrap()).unwrap();
    fs::rename(&folder, &disk).unwrap();
    std::os::unix::fs::symlink(&disk, &folder).unwrap();
    shop.store.note_steam_folder(b.id, away).unwrap();
    let told = shop.store.steam_folders(b.id, &folder).unwrap();
    assert!(told[0].unread && told[1].away && !told[0].goes && !told[1].goes);
    let before = all(&disk);
    shop.store.delete_with_games(b.id, &told).unwrap();
    assert!(shop.store.ids().unwrap().is_empty());
    assert_eq!(all(&disk), before);

    // It goes in the middle of a removal: said once, and then tried in silence.
    let b = shop.bottle("Steam");
    let gone = SteamFolder {
        goes: true,
        ..told[1].clone()
    };
    assert_eq!(code(shop.store.delete_with_games(b.id, &[gone])), Code::NotFound);
    assert!(shop.store.list().unwrap().is_empty());
    shop.store.delete(b.id, false).unwrap();
    assert_eq!(shop.store.ids().unwrap(), [b.id]);
}

/// What a failed install has put there goes. The games of an earlier Steam, and what is the person's, do not.
#[test]
fn steam_that_was_never_there_leaves_nothing_of_its_own() {
    for before in [false, true] {
        let shop = Shop::new();
        if before {
            let (old, _) = steam(&shop, &games(&shop));
            shop.store.delete(old.id, false).unwrap();
        }
        let b = shop.bottle("Steam");
        shop.store
            .update(b.id, &mut |b| {
                b.live_tree = 0;
                Ok(())
            })
            .unwrap();
        assert_eq!(shop.store.make_steam_folder(b.id, &games(&shop)).unwrap(), "Steam");
        let folder = games(&shop).join("Steam");
        install(&folder);
        write(&folder.join("Tax 2025.pdf"), "mine", READY);
        shop.store.delete_unfinished(b.id).unwrap();
        assert!(shop.store.ids().unwrap().is_empty());
        assert_eq!(all(&folder).len(), if before { 5 } else { 1 });
        assert_eq!(read(&folder.join("Tax 2025.pdf")), "mine");
    }
}

/// The mark can get lost on the way over a disk of another kind. Then nobody can tell for certain that a folder is ours.
#[test]
fn without_a_mark_everything_stays() {
    let shop = Shop::new();
    let (b, folder) = steam(&shop, &games(&shop));
    run(Command::new("/usr/bin/xattr").args(["-c"]).arg(&folder));
    let folders = shop.store.steam_folders(b.id, &folder).unwrap();
    assert!(!folders[0].goes && folders[0].stays.len() == 4);
    let before = all(&folder);
    shop.store.delete_with_games(b.id, &folders).unwrap();
    assert_eq!(all(&folder), before);
}

/// "Steam copy", as Finder names it, is the person's although it has the mark.
#[test]
fn a_persons_copy_of_steam_stays() {
    let shop = Shop::new();
    let (b, folder) = steam(&shop, &games(&shop));
    let copy = games(&shop).join("Steam copy");
    run(Command::new("/bin/cp").arg("-R").args([&folder, &copy]));
    shop.store.delete(b.id, false).unwrap();
    let left = SteamFolder::left_in(&games(&shop)).unwrap();
    assert_eq!(left.iter().map(|f| &f.path).collect::<Vec<_>>(), [&folder]);
    assert!(copy.join(GAME).is_file());
    // Nor is a copy of one that waits for the next Steam. The folder itself is, wherever it was moved to.
    let (copies, moved) = (shop.place.root.join("Copies"), shop.place.root.join("Moved"));
    for place in [&copies, &moved] {
        fs::create_dir(place).unwrap();
    }
    run(Command::new("/bin/cp").arg("-R").args([&folder, &copies.join("Steam")]));
    fs::rename(&folder, moved.join("Steam")).unwrap();
    let next = shop.bottle("Steam").id;
    let made = [copies, moved].map(|place| shop.store.make_steam_folder(next, &place).unwrap());
    assert_eq!(made, ["Steam 2", "Steam"]);
}

/// Two Macs, or two people on one, with the games on one disk. The Steam of the first is in use.
#[test]
fn two_libraries_can_use_one_disk() {
    let (one, two) = (Shop::new(), Shop::new());
    let disk = one.place.root.join("Disk");
    let (a, folder) = steam(&one, &disk);
    write(&folder.join("userdata/1/save.dat"), "level 9", READY);
    let b = two.bottle("Steam");
    let name = two.store.make_steam_folder(b.id, &disk).unwrap();
    assert_eq!(
        one.store.steam_folder_name(a.id, &disk).unwrap().as_deref(),
        Some("Steam")
    );
    let theirs = disk.join(name);
    delete(&two, &b, &theirs).unwrap();
    // It may even have chosen the folder itself, and a program of it that is damaged goes as well.
    let b = two.bottle("Steam");
    two.store.note_steam_folder(b.id, &folder).unwrap();
    delete(&two, &b, &folder).unwrap();
    let b = two.bottle("Steam");
    two.store.note_steam_folder(b.id, &folder).unwrap();
    two.store.delete_damaged(b.id).unwrap();
    assert_eq!(SteamFolder::left_in(&disk).unwrap(), []);
    assert_eq!(
        read(&folder.join("userdata/1/save.dat")),
        "level 9",
        "the second one has deleted it"
    );
}

/// The same without a deletion: the first one cannot find its own any more.
#[test]
fn another_library_takes_no_folder_away() {
    let (one, two) = (Shop::new(), Shop::new());
    let disk = one.place.root.join("Disk");
    let (a, folder) = steam(&one, &disk);
    two.store.make_steam_folder(two.bottle("Steam").id, &disk).unwrap();
    assert!(
        one.store.steam_folders(a.id, &folder).unwrap()[0].goes,
        "it is not its own any more"
    );
}

/// A copy that the person has made as a backup, of a Steam that is deleted with its games then.
#[test]
fn a_backup_of_steam_is_not_the_next_ones() {
    let shop = Shop::new();
    let (b, folder) = steam(&shop, &games(&shop));
    let backup = shop.place.root.join("Backup");
    fs::create_dir(&backup).unwrap();
    run(Command::new("/bin/cp").arg("-R").args([&folder, &backup.join("Steam")]));
    delete(&shop, &b, &folder).unwrap();
    let before = all(&backup.join("Steam"));
    assert_eq!(before.len(), 4, "premise");
    // Later the games are to be on that disk.
    let b = shop.bottle("Steam");
    let name = shop.store.make_steam_folder(b.id, &backup).unwrap();
    delete(&shop, &b, &backup.join(&name)).unwrap();
    assert_eq!(all(&backup.join("Steam")), before, "the new one got {name:?}");
}

/// With an update between putting the file there and the removal.
#[test]
fn what_was_put_there_by_hand_is_known_after_an_update() {
    for save in ["users/user/AppData/Local/Game/1.sav", "Program Files/Game/saves/1.sav"] {
        let (shop, b, drive) = telling();
        let files = shop.layout.program_files("Game");
        write(&files.join(OTHER_SAVED_DATA).join(save), "level 10", READY + 9000);
        write(&drive.join(save), "level 2", READY - 100);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let (b, _) = update(&shop, &b, now + 1);
        assert_eq!(shop.store.size_in_bottle(b.id).unwrap(), 7, "both are kept");
        shop.store.delete(b.id, false).unwrap();
        let left: Vec<_> = all(&files).iter().map(|p| read(&files.join(p))).collect();
        assert!(
            ["level 2", "level 10"].iter().all(|t| left.iter().any(|l| l == t)),
            "{save}: {left:?}"
        );
    }
}

/// A folder that Steam was in before, and nobody may read now.
#[test]
fn a_closed_folder_keeps_nobody_from_removing_steam() {
    let shop = Shop::new();
    let (b, folder) = steam(&shop, &games(&shop));
    let other = shop.place.root.join("Other/Steam");
    fs::create_dir_all(&other).unwrap();
    shop.store.note_steam_folder(b.id, &other).unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o000)).unwrap();
    let told = shop.store.steam_folders(b.id, &folder);
    fs::set_permissions(&other, fs::Permissions::from_mode(0o700)).unwrap();
    let told = told.unwrap();
    assert!(told[0].goes && told[1].unread, "{told:?}");
}

/// The list of its folders is damaged. The bottle's other lists may be.
#[test]
fn steam_goes_without_its_record() {
    let shop = Shop::new();
    let (b, folder) = steam(&shop, &games(&shop));
    fs::write(shop.layout.bottle(b.id).join("steam.toml"), "folder = 3").unwrap();
    let told = shop.store.steam_folders(b.id, &folder);
    assert!(told.unwrap()[0].goes);
}

/// Killed anywhere in a removal: what is the person's stays, and the rest goes at the next start.
#[test]
fn steams_removal_can_stop_half_way() {
    let shop = Shop::new();
    let (b, folder) = steam(&shop, &games(&shop));
    write(&folder.join("Backup/song.mp3"), "mine", READY);
    let log = obstacle(&shop);
    // Something of Steam's cannot be removed: another disk lies in it.
    let inner = folder.join("steamapps/common/Disk");
    fs::create_dir_all(&inner).unwrap();
    let disk = Disk::new(&shop.place, "APFS", &inner);
    write(&inner.join("photo.jpg"), "mine", READY);
    delete(&shop, &b, &folder).unwrap_err();
    assert_eq!(read(&inner.join("photo.jpg")), "mine");
    assert_eq!(read(&folder.join("Backup/song.mp3")), "mine");
    // Added again meanwhile.
    let (new, second) = steam(&shop, &games(&shop));
    assert_ne!(second, folder);
    drop(disk);
    fs::set_permissions(&log, fs::Permissions::from_mode(0o600)).unwrap();
    shop.store.delete(b.id, false).unwrap();
    assert_eq!(all(&folder), ["Backup/song.mp3"]);
    assert_eq!(all(&second).len(), 4);
    assert_eq!(shop.store.ids().unwrap(), [new.id]);
}

/// A person puts links to other places into Steam's folder, under names of Steam's.
#[test]
fn links_in_steams_folder_are_not_followed() {
    let shop = Shop::new();
    let (b, folder) = steam(&shop, &games(&shop));
    let victim = shop.place.victim();
    std::os::unix::fs::symlink(&victim.folder, folder.join("steamapps/common/Mine")).unwrap();
    std::os::unix::fs::symlink(&victim.folder, folder.join("userdata")).unwrap();
    delete(&shop, &b, &folder).unwrap();
    victim.assert_untouched();
    assert!(!folder.exists());
}

/// The first Steam goes without its games. Then the next one is added, twice, and cancelled.
#[test]
fn kept_games_are_found_again_and_a_cancel_keeps_them() {
    let shop = Shop::new();
    let (old, folder) = steam(&shop, &games(&shop));
    write(&folder.join("userdata/1/save.dat"), "level 9", READY);
    shop.store.delete(old.id, false).unwrap();
    let before = all(&folder);
    for _ in 0..2 {
        let b = shop.bottle("Steam");
        shop.store
            .update(b.id, &mut |b| {
                b.live_tree = 0;
                Ok(())
            })
            .unwrap();
        assert_eq!(shop.store.make_steam_folder(b.id, &games(&shop)).unwrap(), "Steam");
        shop.store.delete_unfinished(b.id).unwrap();
        assert_eq!(all(&folder), before);
    }
}

/// New disks number their folders alike.
#[test]
fn a_copy_on_another_new_disk_is_not_free() {
    let shop = Shop::new();
    let [one, two] = ["One", "Two"].map(|name| shop.place.root.join(name));
    let _disks = [&one, &two].map(|at| {
        fs::create_dir(at).unwrap();
        Disk::new(&shop.place, "APFS", at)
    });
    // macOS writes a few files of its own on a new disk, sometimes more on the one than on the other. The first gets a lead.
    for n in 0..50 {
        fs::write(one.join(format!("{n}.jpg")), "x").unwrap();
    }
    let (b, folder) = steam(&shop, &one);
    shop.store.delete(b.id, false).unwrap();
    let number = |f: &Path| fs::metadata(f).unwrap().ino();
    // Other files of the person's until the next number is the same.
    let mut others = 0;
    loop {
        let file = two.join(format!("{others}.jpg"));
        fs::write(&file, "x").unwrap();
        others += 1;
        assert!(others < 100, "the numbers never met");
        if number(&file) + 1 == number(&folder) {
            break;
        }
    }
    let copy = two.join("Steam");
    run(Command::new("/bin/cp").arg("-R").args([&folder, &copy]));
    assert_eq!(number(&copy), number(&folder), "premise");
    let next = shop.bottle("Steam").id;
    assert_eq!(shop.store.make_steam_folder(next, &two).unwrap(), "Steam 2");
    assert_eq!(shop.store.make_steam_folder(next, &one).unwrap(), "Steam");
}

/// Many games keep older saves by giving them another name. That does not change their date.
#[test]
fn undo_keeps_a_save_that_was_renamed() {
    let (shop, b, one) = game();
    let saves = "users/user/AppData/Local/Game";
    write(&one.join(saves).join("auto1.sav"), "A: level 5", READY + 100);
    let (b, two) = update(&shop, &b, READY + 1000);
    fs::rename(two.join(saves).join("auto1.sav"), two.join(saves).join("auto2.sav")).unwrap();
    write(&two.join(saves).join("auto1.sav"), "B: level 6", READY + 2000);
    shop.store.take_progress_along(&b, 1).unwrap();
    let there = [1, 2].map(|n| read(&one.join(saves).join(format!("auto{n}.sav"))));
    assert_eq!(there, ["B: level 6", "A: level 5"]);
}

/// Somebody copies a save in with Finder, which keeps its date.
#[test]
fn undo_keeps_a_save_that_was_copied_in() {
    let (shop, b, one) = game();
    let (b, two) = update(&shop, &b, READY + 1000);
    let save = "users/user/AppData/Local/Game/from my PC.sav";
    write(&two.join(save), "level 40", READY - 9000);
    shop.store.take_progress_along(&b, 1).unwrap();
    assert_eq!(read(&one.join(save)), "level 40");
}

/// It was lost.
#[test]
fn saves_of_a_program_without_a_receipt() {
    let (shop, b, drive) = game();
    shop.store.delete_receipt(b.id, b.programs[0].id).unwrap();
    write(&drive.join("Program Files/Game/save.dat"), "level 9", READY + 100);
    write(&drive.join("Game Data/save.dat"), "level 9", READY + 100);
    let goes = shop.store.what_goes(b.id).unwrap();
    let copy = shop.place.root.join("Copy");
    shop.store.save_copy(b.id, &copy).unwrap();
    let copied = all(&copy);
    assert!(
        copied.iter().any(|p| p.ends_with("Game/save.dat")),
        "copied {copied:?}, announced {:?}",
        goes.saves
    );
}

/// They lie on the drive, and are not the documents of the one user.
#[test]
fn public_documents_come_back_to_their_place() {
    let (shop, b, drive) = game();
    let save = "users/Public/Documents/Maker/Game/save.dat";
    write(&drive.join(save), "level 9", READY + 100);
    let copy = shop.place.root.join("Copy");
    shop.store.save_copy(b.id, &copy).unwrap();
    assert!(copy.join(OTHER_SAVED_DATA).join(save).exists());
    fs::remove_file(drive.join(save)).unwrap();
    let back = shop.store.bring_copy_back(b.id, &copy).unwrap();
    let files = all(&shop.layout.program_files("Game"));
    let live = shop.store.load(b.id).unwrap().live_tree;
    let drive = shop.layout.tree(b.id, live).join("drive_c");
    assert_eq!(read(&drive.join(save)), "level 9", "{back:?}; files folder: {files:?}");
}

/// The copy has one file twice: there can be `users/user/Pictures` beside `Pictures`.
#[test]
fn what_gave_way_first_is_set_aside() {
    let (shop, b, _) = game();
    let files = shop.layout.program_files("Game");
    write(&files.join("Pictures/shot.png"), "older one", READY + 100);
    write(
        &files.join(OTHER_SAVED_DATA).join("users/user/Pictures/shot.png"),
        "from inside the bottle",
        READY + 50,
    );
    let copy = shop.place.root.join("Copy");
    shop.store.save_copy(b.id, &copy).unwrap();
    write(&files.join("Pictures/shot.png"), "the one it has now", READY + 9000);
    let back = shop.store.bring_copy_back(b.id, &copy).unwrap();
    let aside = back.set_aside.unwrap();
    let kept: Vec<_> = all(&aside).iter().map(|p| read(&aside.join(p))).collect();
    assert!(kept.iter().any(|t| t == "the one it has now"), "{kept:?}");
}

/// What lies only in Other Saved Data gives way as well.
#[test]
fn other_saved_data_is_not_overwritten_without_a_copy() {
    let (shop, b, _) = game();
    let files = shop.layout.program_files("Game");
    let place = "Program Files/Game/saves/1.sav";
    let copy = shop.place.root.join("Copy");
    write(&files.join(OTHER_SAVED_DATA).join(place), "copy", READY + 100);
    shop.store.save_copy(b.id, &copy).unwrap();
    write(&files.join(OTHER_SAVED_DATA).join(place), "only here", READY + 9000);
    shop.store.bring_copy_back(b.id, &copy).unwrap();
    let left: Vec<_> = all(&files).iter().map(|p| read(&files.join(p))).collect();
    assert!(left.iter().any(|t| t == "only here"), "{left:?}");
}

/// Names that look like a cache or like Windows' own, and dates that say nothing.
#[test]
fn a_copy_has_all_or_says_so() {
    let shop = Shop::new();
    let windows = shop.layout.template(&engine()).join("drive_c/windows");
    write(&windows.join("explorer.exe"), "x", READY);
    let b = shop.bottle("Game");
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let drive = shop.layout.tree(b.id, 1).join("drive_c");
    write(&drive.join("Program Files/Game/data.pak"), "x", READY - 5000);
    shop.store.save_receipt(b.id, &receipt(&b, 1, now)).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    let saves = [
        "Program Files/Game/world/one.dat",
        "Program Files/Maker/save.dat",
        "Program Files/Maker/world",
        "users/user/AppData/Local/Game/cache/level9.sav",
        "users/user/AppData/Local/Microsoft/Halo/save.dat",
        "users/user/AppData/Roaming/Geocache/one.dat",
    ];
    for save in saves {
        // Put there by hand, with the date it had.
        write(&drive.join(save), "level 9", READY - 9000);
    }
    let others = [
        "Program Files/Game/mod.dll",
        "users/user/AppData/Local/Game/GPUCache/data_1",
        "users/user/AppData/Local/Game/GPUCache/data_2",
        "users/user/AppData/Local/Microsoft/Windows/WebCache/x",
    ];
    for path in others {
        write(&drive.join(path), "123", READY + 100);
    }
    let left_out = |id| {
        let goes = shop.store.what_goes(id).unwrap().left_out.into_iter();
        goes.map(|l| {
            (
                l.path.file_name().unwrap().to_str().unwrap().to_owned(),
                l.count,
                l.bytes,
                l.remade,
            )
        })
        .collect::<Vec<_>>()
    };
    let expected = [("Game", 1, 3, false), ("GPUCache", 2, 6, true), ("Windows", 1, 3, true)];
    let expected = expected.map(|(name, count, bytes, remade)| (name.to_owned(), count, bytes, remade));
    assert_eq!(left_out(b.id), expected);
    let copy = shop.place.root.join("Copy");
    shop.store.save_copy(b.id, &copy).unwrap();
    let list = "programs.toml".to_owned();
    assert_eq!(
        all(&copy.join(OTHER_SAVED_DATA)),
        [&saves[..3], &[&list], &saves[3..]].concat()
    );
    let about = read(&copy.join("About These Saves.txt"));
    assert!(
        about.contains("users/user/AppData/Local/Game/GPUCache: 2 files, 6 bytes\n"),
        "{about}"
    );

    // An update gives everything another date, and they are known all the same.
    let (_, two) = update(&shop, &b, now + 10);
    write(&two.join("Program Files/Game/data.pak"), "2", READY - 4000);
    let second = shop.place.root.join("Second");
    shop.store.save_copy(b.id, &second).unwrap();
    assert_eq!(all(&second), all(&copy));
    // Back they go where they were.
    let again = shop.bottle("Game 2");
    shop.store.bring_copy_back(again.id, &copy).unwrap();
    let live = shop.store.load(again.id).unwrap().live_tree;
    let there = all(&shop.layout.tree(again.id, live).join("drive_c"));
    let place = |save: &str| save.replace("Program Files/Game/", "Program Files/Game 2/");
    assert!(saves.iter().all(|s| there.contains(&place(s))), "{there:?}");
}

/// The dates of a tree that was brought to another Mac are all new. Then its names have to do, or everything would be a save.
#[test]
fn a_tree_that_was_copied_does_not_tell_what_was_put_into_it() {
    let (shop, b, drive) = game();
    write(&drive.join("windows/explorer.exe"), "x", READY - 10);
    write(&drive.join("Program Files/Game/data.pak"), "x", READY - 10);
    write(&drive.join("Program Files/Game/saves/1"), "level 9", READY - 9000);
    let copy = shop.place.root.join("Copy");
    shop.store.save_copy(b.id, &copy).unwrap();
    assert_eq!(
        all(&copy.join(OTHER_SAVED_DATA)),
        ["Program Files/Game/saves/1", "programs.toml"]
    );
}

/// The tree came from another Mac, so its names tell. After an update its dates tell again, but not of these.
#[test]
fn what_was_known_by_its_name_is_known_after_an_update() {
    let (shop, b, drive) = game();
    write(&drive.join("windows/explorer.exe"), "x", READY - 10);
    let save = "Program Files/Game/saves/1";
    write(&drive.join(save), "level 9", READY - 9000);
    let first = shop.place.root.join("First");
    shop.store.save_copy(b.id, &first).unwrap();
    assert!(first.join(OTHER_SAVED_DATA).join(save).exists(), "premise");
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let (b, two) = update(&shop, &b, now + 1);
    assert_eq!(read(&two.join(save)), "level 9");
    shop.store.delete(b.id, false).unwrap();
    let files = shop.layout.program_files("Game");
    assert_eq!(
        read(&files.join(OTHER_SAVED_DATA).join(save)),
        "level 9",
        "gone with the bottle"
    );
}

/// A tree whose dates tell.
fn telling() -> (Shop, BottleFile, PathBuf) {
    let shop = Shop::new();
    let windows = shop.layout.template(&engine()).join("drive_c/windows");
    write(&windows.join("explorer.exe"), "x", READY);
    let b = shop.bottle("Game");
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    shop.store.save_receipt(b.id, &receipt(&b, 1, now)).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    let drive = shop.layout.tree(b.id, 1).join("drive_c");
    (shop, b, drive)
}

/// A later date in Other Saved Data, which was kept from an earlier removal. Only its rights change in the tree.
#[test]
fn a_newer_one_in_other_saved_data_is_not_lost() {
    let (shop, b, drive) = telling();
    let save = "users/user/AppData/Local/Game/1.sav";
    let kept = shop.layout.program_files("Game").join(OTHER_SAVED_DATA);
    write(&kept.join(save), "level 10", READY + 9000);
    write(&drive.join(save), "level 2", READY + 100);
    shop.store.delete(b.id, false).unwrap();
    let files = shop.layout.program_files("Game");
    let left: Vec<_> = all(&files).iter().map(|p| read(&files.join(p))).collect();
    assert!(
        ["level 10", "level 2"].iter().all(|l| left.iter().any(|t| t == l)),
        "{left:?}"
    );
}

/// A file of the new version whose rights the program changes when it starts. Undo has to bring the old version back.
#[test]
fn undo_brings_back_the_old_version() {
    let (shop, b, one) = telling();
    let data = "Program Files/Game/data.pak";
    write(&one.join(data), "version 1", READY - 5000);
    shop.store.clone_tree((b.id, 1), (b.id, 2)).unwrap();
    let two = shop.layout.tree(b.id, 2).join("drive_c");
    write(&two.join(data), "version 2", READY - 4000);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    shop.store.save_receipt(b.id, &receipt(&b, 2, now)).unwrap();
    let b = shop
        .store
        .update(b.id, &mut |b| {
            (b.live_tree, b.previous_tree) = (2, Some(1));
            Ok(())
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    fs::set_permissions(two.join(data), fs::Permissions::from_mode(0o600)).unwrap();
    shop.store.take_progress_along(&b, 1).unwrap();
    assert_eq!(read(&one.join(data)), "version 1");
    // It might have been somebody's all the same.
    let files = shop.layout.program_files("Game").join(SET_ASIDE);
    assert_eq!(
        all(&files).iter().map(|p| read(&files.join(p))).collect::<Vec<_>>(),
        ["version 2"]
    );
}

/// A program took away the right to read one of its folders.
#[test]
fn a_closed_folder_is_looked_into() {
    let (shop, b, drive) = game();
    write(
        &shop.layout.program_files("Game").join("Documents/letter.txt"),
        "dear",
        READY,
    );
    let closed = drive.join("users/user/AppData/Local/Game/closed");
    let own = shop.layout.program_files("Game").join("Saved Games");
    for closed in [&closed, &own] {
        write(&closed.join("a.sav"), "level 9", READY + 100);
        fs::set_permissions(closed, fs::Permissions::from_mode(0o000)).unwrap();
    }
    let goes = shop.store.what_goes(b.id).unwrap();
    assert_eq!((goes.documents.count, goes.saves.len()), (1, 2));
    for closed in [&closed, &own] {
        fs::set_permissions(closed, fs::Permissions::from_mode(0o000)).unwrap();
    }
    let copy = shop.place.root.join("Copy");
    shop.store.save_copy(b.id, &copy).unwrap();
    assert_eq!(all(&copy).iter().filter(|p| p.ends_with("a.sav")).count(), 2);
}

/// The person has moved the program's files to another disk and left a link. Only that is ours. A program could have put it
/// there as well, so nobody follows it.
#[test]
fn a_link_in_place_of_the_files_folder_is_removed_and_not_followed() {
    let (shop, b, _) = game();
    let files = shop.layout.program_files("Game");
    let there = shop.place.root.join("Big Disk/Game");
    write(&files.join("Documents/letter.txt"), "dear", READY);
    fs::create_dir_all(there.parent().unwrap()).unwrap();
    fs::rename(&files, &there).unwrap();
    std::os::unix::fs::symlink(&there, &files).unwrap();
    let goes = shop.store.what_goes(b.id).unwrap();
    assert_eq!((goes.documents.count, goes.saves.len()), (0, 0));
    shop.store.size_in_bottle(b.id).unwrap();
    let e = shop.store.save_copy(b.id, &shop.place.root.join("Copy")).unwrap_err();
    assert!(e.params["hint"].contains("a link"), "{e:?}");
    shop.store.delete(b.id, true).unwrap();
    assert_eq!(read(&there.join("Documents/letter.txt")), "dear");
    assert!(fs::symlink_metadata(&files).is_err());
}

/// A window can tell it, and a copy is not made without it.
#[test]
fn a_folder_that_cannot_be_read_is_named() {
    let (shop, b, drive) = game();
    let save = "users/user/AppData/Local/Game/save.dat";
    write(&drive.join(save), "level 9", READY + 100);
    // Another disk is as good as anything that nobody can open.
    let broken = drive.join("users/user/AppData/Local/Broken");
    fs::create_dir(&broken).unwrap();
    let _disk = Disk::new(&shop.place, "APFS", &broken);
    let goes = shop.store.what_goes(b.id).unwrap();
    assert_eq!((goes.unread, goes.saves.len()), (vec![broken], 1));
    let e = shop.store.save_copy(b.id, &shop.place.root.join("Copy")).unwrap_err();
    assert!(e.params["hint"].contains("Broken"), "{e:?}");
    shop.store.delete(b.id, false).unwrap_err();
    assert_eq!(read(&drive.join(save)), "level 9");
}

/// "Delete OpenCross's Data" without the files says that saved games stay.
#[test]
fn what_stays_when_only_the_data_goes() {
    for (save, has_receipt) in [
        ("users/user/AppData/Roaming/Geocache/save.dat", true),
        ("Program Files/Game/world/one.dat", false),
        ("Program Files/Game/save.dat", false),
    ] {
        let (shop, b, drive) = game();
        if !has_receipt {
            shop.store.delete_receipt(b.id, b.programs[0].id).unwrap();
        }
        write(&drive.join(save), "level 9", READY + 100);
        shop.store.delete(b.id, false).unwrap();
        let kept = shop.layout.program_files("Game").join(OTHER_SAVED_DATA).join(save);
        assert_eq!(read(&kept), "level 9", "{save}");
    }
}

/// The app was killed while it made one, into a folder that people look into.
#[test]
fn half_a_copy_does_not_stay_for_ever() {
    let (shop, b, _) = game();
    let place = shop.place.root.join("Backups");
    fs::create_dir(&place).unwrap();
    let killed = |id: BottleId| {
        let half = place.join(format!(".saves-{id}"));
        write(&half.join("Documents/x"), "x", READY);
        let note = shop.layout.bottle(id).join("copying.toml");
        if shop.layout.bottle(id).exists() {
            fs::write(note, format!("folder = {half:?}\n")).unwrap();
        }
    };
    killed(b.id);
    shop.store.remove_unfinished_copy(b.id).unwrap();
    assert_eq!(safe_fs::list(&place).unwrap().len(), 0);
    killed(b.id);
    // Of a program that was deleted since.
    killed(BottleId::new());
    for name in ["Game Saves", "Game Saves 2"] {
        let made = shop.store.save_copy_in(b.id, &place, "Game Saves").unwrap();
        assert_eq!(made, place.join(name));
    }
    assert_eq!(safe_fs::list(&place).unwrap().len(), 2);
    assert!(!shop.layout.bottle(b.id).join("copying.toml").exists());
}
