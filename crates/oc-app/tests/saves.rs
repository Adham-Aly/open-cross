//! What a program has saved: where a person finds it, that it goes when the program is deleted, and copies of it.

mod common;

use common::*;
use oc_app::{PlaceKind, ProgramView, RemovalKind};
use oc_model::*;
use oc_testkit::wait_until;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

fn drive(s: &Service, p: &ProgramView) -> PathBuf {
    let bottle = p.bottle.parse().unwrap();
    let live = oc_bottles::Store::new(s.layout().clone())
        .load(bottle)
        .unwrap()
        .live_tree;
    s.layout().tree(bottle, live).join("drive_c")
}
/// Written a while after the install.
fn save(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "x".repeat(bytes)).unwrap();
    let later = SystemTime::now() + Duration::from_secs(100);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(later).unwrap();
}
fn played(s: &Service) -> ProgramView {
    played_as(s, "Fx")
}
fn played_as(s: &Service, name: &str) -> ProgramView {
    let p = s.installed(name);
    save(&Path::new(&p.files_path).join("Documents/letter.txt"), 100);
    save(&drive(s, &p).join(format!("Program Files/{name}/score")), 20);
    save(&drive(s, &p).join("users/user/AppData/LocalLow/Maker/Fx/a.sav"), 3);
    p
}

#[test]
fn a_person_knows_before_what_goes() {
    let s = Service::new();
    let p = played(&s);
    let drive = drive(&s, &p);
    let offer = s.app.before_remove(&p.id).unwrap();
    let saves: Vec<_> = offer.saves.iter().map(|s| (s.kind, &s.path[..], s.bytes)).collect();
    let (beside, data) = (
        drive.join("Program Files/Fx"),
        drive.join("users/user/AppData/LocalLow/Maker/Fx"),
    );
    assert_eq!(
        saves,
        [
            (PlaceKind::OwnFolder, beside.to_str().unwrap(), 20),
            (PlaceKind::AppData, data.to_str().unwrap(), 3)
        ]
    );
    let documents = offer.documents.unwrap();
    assert_eq!((documents.count, documents.bytes), (1, 100));
    assert_eq!(Path::new(&documents.path), Path::new(&p.files_path).join("Documents"));
    assert_eq!(offer.saves_bytes, 23);
    assert_eq!(offer.total_bytes, 123 + offer.program_bytes);
    assert_eq!(offer.copy_bytes, 123);
    assert!(offer.name == "Fx" && offer.programs.is_empty() && offer.games.is_none() && !offer.running);
    let _running = s.session(&p);
    assert!(s.app.before_remove(&p.id).unwrap().running);
}

/// Every place of ours, with what is in it.
fn everything(s: &Service) -> BTreeMap<PathBuf, Vec<u8>> {
    let l = s.layout();
    let mut all = BTreeMap::new();
    let mut open = vec![l.support.clone(), l.files.clone(), l.launchers.clone(), l.steam.clone()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            let about = path.symlink_metadata().unwrap();
            // The app's own log, and up to when its messages were told.
            let is_general = [l.own_logs().join("app.log"), l.told()].contains(&path);
            if about.is_dir() {
                all.insert(path.clone(), Vec::new());
                open.push(path);
            } else if about.is_file() && !is_general {
                all.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }
    all
}

#[test]
fn nothing_of_a_deleted_program_stays_and_nothing_else_changes() {
    let s = Service::new();
    let other = played_as(&s, "Other");
    // Folders that the first program of all makes, and what is measured, are there now.
    s.app.remove(&s.installed("First").id).unwrap();
    let wait = || {
        wait_until("the background", LONG, || {
            s.programs().iter().all(|p| p.files_bytes.is_some())
        });
    };
    wait();
    let before = everything(&s);

    let p = played(&s);
    let mut running = s.session(&p);
    running.ends(Outcome::Crashed);
    assert!(s.app.log_path(&p.id).unwrap().is_some());
    s.app.duplicate(&p.id).unwrap();
    let copy = s.programs().into_iter().find(|c| c.name == "Fx copy").unwrap();
    let id = p.bottle.clone();
    wait();
    s.app.remove(&p.id).unwrap();
    s.app.remove(&copy.id).unwrap();
    wait();
    let after = everything(&s);
    let new: Vec<_> = after.keys().filter(|k| !before.contains_key(*k)).collect();
    let gone: Vec<_> = before.keys().filter(|k| !after.contains_key(*k)).collect();
    assert!(new.is_empty() && gone.is_empty(), "left: {new:?}, missing: {gone:?}");
    for (path, text) in &after {
        assert!(before[path] == *text, "{} has changed", path.display());
        assert!(
            !String::from_utf8_lossy(text).contains(&id),
            "{} names it",
            path.display()
        );
    }
    assert!(s.programs().len() == 1 && s.programs()[0].id == other.id);
}

/// Somebody pulls the plug right after the program has left the library. The next start finishes it.
#[test]
fn a_deletion_that_was_interrupted_is_finished_at_the_next_start() {
    let s = Service::new();
    let (other, steam) = (s.installed("Other"), with_steam(&s));
    add_game(&s, "Half");
    let l = s.layout().clone();
    let (games, mine) = (l.steam.join("Steam"), l.steam.join("Holiday.txt"));
    fs::write(&mine, "mine").unwrap();
    let folder = s.bottle(&steam).files_folder;
    let (files, bottle) = (l.program_files(&folder), l.bottle(steam.bottle.parse().unwrap()));
    let mark = format!("schema = 1\nfiles = {folder:?}\ngames = [{games:?}]\n");
    let logs = |id: &str| {
        let all = fs::read_dir(l.own_logs()).unwrap().map(|e| e.unwrap().path());
        let of_it = |p: &PathBuf| fs::read_to_string(p).is_ok_and(|t| t.contains(&format!("Bottle: {id}")));
        all.filter(|p| p.is_file() && of_it(p)).count()
    };
    assert_eq!((logs(&steam.bottle), logs(&other.bottle)), (1, 1));
    let s = s.restarted_after(|| {
        fs::write(bottle.join("deleted.toml"), mark).unwrap();
        fs::rename(bottle.join("bottle.toml"), bottle.join("bottle.removed")).unwrap();
        assert!(games.is_dir() && files.is_dir());
    });
    let there = [&games, &files, &bottle, &mine].map(|p| p.exists());
    assert_eq!(there, [false, false, false, true]);
    assert_eq!((logs(&steam.bottle), logs(&other.bottle)), (0, 1));
    let left: Vec<_> = s.programs().into_iter().map(|p| p.id).collect();
    assert_eq!(left, [other.id]);
    let apps = fs::read_dir(&l.launchers).unwrap().count();
    assert_eq!(apps, 1);
}

/// The same, one moment earlier: Steam is still in the library.
#[test]
fn a_deletion_of_steam_that_had_only_begun_takes_no_games() {
    let s = Service::new();
    let steam = with_steam(&s);
    let game = add_game(&s, "Half");
    let games = s.layout().steam.join("Steam");
    let bottle = s.layout().bottle(steam.bottle.parse().unwrap());
    let s = s.restarted_after(|| {
        let mark = format!("schema = 1\nfiles = \"Steam\"\ngames = [{games:?}]\n");
        fs::write(bottle.join("deleted.toml"), mark).unwrap();
    });
    assert!(game.is_file());
    assert_eq!(s.program(&steam.id).name, steam.name);
}

/// Something keeps the first deletion from its end, also at every later start.
#[test]
fn steam_added_again_after_an_unfinished_deletion_keeps_its_games() {
    let s = Service::new();
    let steam = with_steam(&s);
    add_game(&s, "Half");
    let log = s.layout().own_logs().join("job-1.log");
    fs::write(&log, "x").unwrap();
    fs::set_permissions(&log, fs::Permissions::from_mode(0o000)).unwrap();
    s.app.remove(&steam.id).unwrap_err();
    assert!(s.programs().is_empty());
    with_steam(&s);
    add_game(&s, "Half");
    let slot = s.layout().steam.join("Steam/userdata/1/save.dat");
    save(&slot, 7);
    let s = s.restarted();
    assert_eq!(fs::read(&slot).unwrap(), b"xxxxxxx");
    let steam = s.programs().into_iter().find(|p| p.is_steam && p.steam_app.is_none());
    let games = s.app.before_remove(&steam.unwrap().id).unwrap().games.unwrap();
    assert_eq!(games.names, ["Half"]);
}

/// The person chose another folder for Steam's games, and moves them later.
#[test]
fn the_folder_that_steam_had_before_is_named_and_goes_too() {
    let s = Service::new();
    let steam = with_steam(&s);
    add_game(&s, "Half");
    let (old, disk) = (s.layout().steam.join("Steam"), s.layout().home.join("Disk"));
    // A Steam that is not ours.
    let new = disk.join("Steam");
    save(&new.join("steamapps/common/Theirs/x"), 1000);
    s.app.set_steam_dir(disk.to_str().unwrap()).unwrap();
    let removal = s.app.removal().unwrap();
    let games = removal.with_files.iter().filter(|i| i.kind == RemovalKind::SteamGames);
    let places: Vec<_> = games.filter_map(|i| i.path.as_deref()).collect();
    assert_eq!(places, [old.to_str().unwrap()]);
    let games = || s.app.before_remove(&steam.id).unwrap().games.unwrap();
    let told = games();
    let folders: Vec<_> = told
        .folders
        .iter()
        .map(|f| (Path::new(&f.path), f.stays.len()))
        .collect();
    assert_eq!(folders, [(&*new, 1), (&*old, 0)]);
    assert!(told.names == ["Half"] && told.folders[0].bytes == 0 && told.bytes == told.folders[1].bytes);
    let places = s.app.places(&steam.id).unwrap().into_iter();
    let places: Vec<_> = places
        .filter(|p| p.kind == PlaceKind::SteamGames)
        .map(|p| p.path)
        .collect();
    assert_eq!(places, [old.to_str().unwrap()]);

    // Now they are where Steam looks, with something of the person's among them.
    let theirs = disk.join("Theirs");
    fs::rename(&new, &theirs).unwrap();
    fs::rename(&old, &new).unwrap();
    save(&new.join("userdata/1/slot"), 10);
    let backup = new.join("my own backup.zip");
    save(&backup, 1000);
    let told = games();
    assert_eq!((told.folders.len(), &told.path), (1, &told.folders[0].path));
    assert!(told.has_saves && told.names == ["Half"] && told.folders[0].stays == ["my own backup.zip"]);
    let all = oc_bottles::safe_fs::folder_size(&new).unwrap();
    assert_eq!(told.bytes, all - 1000, "without what stays");
    s.app.remove(&steam.id).unwrap();
    assert!(backup.is_file() && theirs.join("steamapps/common/Theirs/x").is_file());
    assert_eq!(fs::read_dir(&new).unwrap().count(), 1);
}

/// Its installer fails, or somebody cancels it.
#[test]
fn steam_that_was_not_added_leaves_nothing_in_the_folder_for_games() {
    for (before, name) in [(false, "Steam"), (true, "Steam 2")] {
        let s = Service::new();
        let old = s.layout().steam.join("Steam/steamapps/common/Old/save.dat");
        if before {
            save(&old, 5);
        }
        // It has written its files and waits for something.
        let waits = oc_testkit::behaviour::Spawn {
            behaviour: Some(oc_testkit::Behaviour::hangs()),
            ..Default::default()
        };
        let installer = oc_testkit::Behaviour {
            spawn: vec![waits],
            ..Default::default()
        };
        serve_steam_into(&s, &format!(r"G:\{name}"), installer);
        let job = s.app.add_steam(None).unwrap();
        let folder = s.layout().steam.join(name);
        wait_until("what the installer writes", LONG, || folder.join("steam.exe").exists());
        s.app.cancel(&job).unwrap();
        s.ended(&job);
        assert!(s.programs().is_empty());
        assert_eq!((folder.exists(), old.exists()), (false, before));
    }
}

/// The window says what a copy would not have, and does not fail over a folder that nobody can read.
#[test]
fn a_person_knows_what_nobody_can_copy() {
    let s = Service::new();
    let p = played(&s);
    let local = drive(&s, &p).join("users/user/AppData/Local/Maker");
    save(&local.join("GPUCache/data_1"), 5);
    save(&local.join("Temp/x"), 6);
    let closed = local.join("Closed");
    save(&closed.join("a.sav"), 7);
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    let offer = s.app.before_remove(&p.id).unwrap();
    assert_eq!(offer.left_out, None, "nobody misses these");
    assert_eq!((offer.unread.len(), offer.copy_bytes), (0, 130));
    save(&local.join("Tools/helper.dll"), 8);
    let left_out = s.app.before_remove(&p.id).unwrap().left_out.unwrap();
    assert_eq!((left_out.count, left_out.bytes), (1, 8));
    assert_eq!(left_out.names, ["Maker"]);
}

#[test]
fn steam_goes_with_its_games_and_nothing_else_in_that_folder() {
    let s = Service::new();
    let steam = with_steam(&s);
    add_game(&s, "Half");
    let folder = s.layout().steam.join("Steam");
    save(&folder.join("userdata/123/70/remote/slot"), 50);
    save(&s.layout().steam.join("Holiday.txt"), 50);
    let offer = s.app.before_remove(&steam.id).unwrap();
    let games = offer.games.unwrap();
    assert_eq!(games.path, folder.to_str().unwrap());
    assert_eq!(games.bytes, oc_bottles::safe_fs::folder_size(&folder).unwrap());
    assert!(offer.total_bytes >= games.bytes && offer.programs.is_empty());
    assert!(games.has_saves && games.names == ["Half"], "{games:?}");
    let places = s.app.places(&steam.id).unwrap();
    assert!(
        places
            .iter()
            .any(|p| p.kind == PlaceKind::SteamGames && p.path == games.path)
    );
    s.app.remove(&steam.id).unwrap();
    assert!(!folder.exists() && s.layout().steam.join("Holiday.txt").is_file());
}

#[test]
fn a_copy_of_the_saves_comes_back_after_everything_was_deleted() {
    let s = Service::new();
    let p = played(&s);
    let place = s.layout().home.join("My Backups");
    fs::create_dir_all(&place).unwrap();
    let place = place.to_str().unwrap().to_owned();
    let first = s.app.save_copy(&p.id, &place).unwrap();
    let copy = s.app.save_copy(&p.id, &place).unwrap();
    assert!(
        first.ends_with("/Fx Saves") && copy.ends_with("/Fx Saves 2"),
        "{first} {copy}"
    );
    assert_eq!(fs::read_dir(&place).unwrap().count(), 2);

    s.app.remove(&p.id).unwrap();
    let known = s.app.saves_copy(&copy).unwrap().unwrap();
    assert!(known.name == "Fx" && known.programs.is_empty() && known.bytes > 0);
    let p = s.installed("Fx");
    let letter = Path::new(&p.files_path).join("Documents/letter.txt");
    let saved = || {
        let drive = drive(&s, &p);
        ["Program Files/Fx/score", "users/user/AppData/LocalLow/Maker/Fx/a.sav"].map(|save| drive.join(save).is_file())
    };
    assert!(!letter.exists() && saved() == [false; 2]);
    assert_eq!(s.app.saves_copy(&copy).unwrap().unwrap().programs, [p.id.as_str()]);
    let back = s.app.bring_saves_back(&p.id, &copy).unwrap();
    assert_eq!((back.files, back.set_aside), (3, None));
    assert!(letter.is_file() && saved() == [true; 2]);
}

/// Quit in the middle of it waits. Half of the copy would be there otherwise until the next start.
#[test]
fn saves_that_are_being_brought_back_are_there_when_the_app_has_ended() {
    let s = Service::new();
    let p = played(&s);
    let documents = Path::new(&p.files_path).join("Documents");
    let texts = || {
        let texts = (0..400).map(|n| fs::read_to_string(documents.join(format!("{n}.txt"))).unwrap());
        texts.collect::<std::collections::BTreeSet<_>>()
    };
    let write = |text: &str| (0..400).for_each(|n| fs::write(documents.join(format!("{n}.txt")), text).unwrap());
    let place = s.layout().home.join("My Backups");
    fs::create_dir_all(&place).unwrap();
    write("of the copy");
    let copy = s.app.save_copy(&p.id, place.to_str().unwrap()).unwrap();
    write("of today");
    std::thread::scope(|t| {
        let back = t.spawn(|| s.app.bring_saves_back(&p.id, &copy));
        let new = s.layout().program_files(&format!(".back-{}", p.bottle));
        wait_until("the exchange", Duration::from_secs(60), || {
            new.exists() || back.is_finished()
        });
        s.app.close().unwrap();
        assert!(!new.exists());
        assert_eq!(texts(), ["of the copy".to_owned()].into());
        back.join().unwrap().unwrap();
    });
    write("of tomorrow");
    let late = s.app.bring_saves_back(&p.id, &copy).unwrap_err();
    assert_eq!(late.code, Code::Cancelled);
    assert_eq!(texts(), ["of tomorrow".to_owned()].into());
}

#[test]
fn a_copy_is_refused_where_it_would_not_be_safe() {
    let s = Service::new();
    let p = played(&s);
    let l = s.layout().clone();
    let place = l.home.join("My Backups");
    fs::create_dir_all(&place).unwrap();
    let link = l.home.join("Short Way");
    std::os::unix::fs::symlink(&l.files, &link).unwrap();
    for ours in [&l.files, &l.support, &link, &PathBuf::from(&p.files_path)] {
        let e = s.app.save_copy(&p.id, ours.to_str().unwrap()).unwrap_err();
        assert_eq!(e.code, Code::SettingRefused, "{}", ours.display());
    }
    // Neither the files of the program itself nor any other folder.
    for wrong in [&PathBuf::from(&p.files_path), &place] {
        let e = s.app.bring_saves_back(&p.id, wrong.to_str().unwrap()).unwrap_err();
        assert_eq!(e.code, Code::SettingRefused);
    }
    assert_eq!(s.app.saves_copy(place.to_str().unwrap()).unwrap(), None);
    let mut running = s.session(&p);
    let place = place.to_str().unwrap();
    assert_eq!(s.app.save_copy(&p.id, place).unwrap_err().code, Code::BottleBusy);
    running.ends(Outcome::Ended);
    // What cannot be finished leaves nothing that looks like a copy.
    fs::set_permissions(place, fs::Permissions::from_mode(0o500)).unwrap();
    s.app.save_copy(&p.id, place).unwrap_err();
    fs::set_permissions(place, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(fs::read_dir(place).unwrap().count(), 0);
}

#[test]
fn a_person_finds_every_place() {
    let s = Service::new();
    let p = played(&s);
    let places = s.app.places(&p.id).unwrap();
    let found: Vec<_> = places.iter().map(|p| (p.kind, p.title.as_str())).collect();
    assert_eq!(
        found,
        [
            (PlaceKind::Files, "Fx"),
            (PlaceKind::OwnFolder, "Fx"),
            (PlaceKind::AppData, "Fx")
        ]
    );
    assert_eq!(places[2].bytes, 3);
    assert!(places.iter().all(|p| Path::new(&p.path).is_dir()));
    assert_eq!(s.app.places("nobody").unwrap_err().code, Code::NotFound);
}
