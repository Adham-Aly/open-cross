//! The person's saves against those that another copy of the program brings along.

use super::{
    additions::{add, build},
    other_work::zip,
    *,
};
use crate::How;
use std::time::SystemTime;

const LARGE: u64 = 150_000_000;

fn date(path: &Path, seconds_from_now: i64) {
    let by = Duration::from_secs(seconds_from_now.unsigned_abs());
    let now = SystemTime::now();
    let at = if seconds_from_now < 0 { now - by } else { now + by };
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

/// One version of a game that brings saves to begin with. All of it is a day old.
fn game(bench: &Bench, version: &str) -> PathBuf {
    let folder = build(bench, version);
    fs::write(folder.join("world.dat"), "empty world").unwrap();
    fs::create_dir_all(folder.join("saves")).unwrap();
    fs::write(folder.join("saves/slot1.sav"), "level 1").unwrap();
    for file in crate::folders::files_below(&folder, usize::MAX, usize::MAX).unwrap() {
        date(&folder.join(file), -86_400);
    }
    folder
}
fn install(bench: &Bench, file: &Path) -> BottleFile {
    let id = bench
        .install(&file_request(oc_inspect::inspect(file).unwrap(), None))
        .unwrap()
        .bottle;
    bench.assert_sound();
    bench.store.load(id).unwrap()
}
/// The folder of the program that the bottle is about.
fn folder(bench: &Bench, b: &BottleFile) -> PathBuf {
    let file = oc_engine::paths::to_mac(b, bench.layout(), b.live_tree, target(&b.programs[0])).unwrap();
    file.parent().unwrap().to_owned()
}
/// The person plays a while after the install.
fn play(bench: &Bench, b: &BottleFile) {
    let folder = folder(bench, b);
    for (name, text) in [
        ("saves/slot1.sav", "level 9"),
        ("options.ini", "volume 3"),
        ("score", "90"),
    ] {
        fs::create_dir_all(folder.join(name).parent().unwrap()).unwrap();
        fs::write(folder.join(name), text).unwrap();
        date(&folder.join(name), 100);
    }
    // One says what it is, the other may as well be a download.
    for name in ["saves/world", "world.dat"] {
        let world = fs::File::create(folder.join(name)).unwrap();
        world.set_len(LARGE).unwrap();
        world
            .set_modified(SystemTime::now() + Duration::from_secs(100))
            .unwrap();
    }
}
fn size(bench: &Bench, b: &BottleFile, name: &str) -> u64 {
    fs::metadata(folder(bench, b).join(name)).map_or(0, |m| m.len())
}
#[track_caller]
fn assert_played(bench: &Bench, b: &BottleFile) {
    let folder = folder(bench, b);
    let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap_or_default();
    assert_eq!(
        (read("saves/slot1.sav"), read("options.ini"), read("score")),
        ("level 9".into(), "volume 3".into(), "90".into())
    );
    assert_eq!(size(bench, b, "saves/world"), LARGE);
}
/// Without its files.
fn remove(bench: &Bench, b: &BottleFile) {
    bench.store.delete(b.id, false).unwrap();
    for p in &b.programs {
        bench.host.remove_launcher(bench.layout(), p.id).unwrap();
    }
}

#[test]
fn a_newer_copy_leaves_saves_of_any_size() {
    let bench = Bench::new();
    let b = install(&bench, &game(&bench, "1"));
    play(&bench, &b);
    add(&bench, b.id, How::Build, &game(&bench, "2")).unwrap();
    let b = bench.only_bottle();
    assert_played(&bench, &b);
    assert_eq!(size(&bench, &b, "world.dat"), LARGE);
}

#[test]
fn added_again_it_goes_on_where_it_was() {
    let bench = Bench::new();
    let b = install(&bench, &game(&bench, "1"));
    play(&bench, &b);
    remove(&bench, &b);
    let b = install(&bench, &game(&bench, "2"));
    assert_played(&bench, &b);
    assert_eq!(size(&bench, &b, "world.dat"), LARGE);

    // The next copy as well, although these saves are older than the program by now.
    add(&bench, b.id, How::Build, &game(&bench, "3")).unwrap();
    assert_played(&bench, &bench.only_bottle());
    bench.undo(b.id).unwrap();
    assert_played(&bench, &bench.only_bottle());
}

/// Without anything large, so that only the conflict of small files decides.
#[test]
fn small_saves_win_over_those_of_the_new_copy() {
    let bench = Bench::new();
    let b = install(&bench, &game(&bench, "1"));
    play(&bench, &b);
    fs::remove_file(folder(&bench, &b).join("world.dat")).unwrap();
    remove(&bench, &b);
    let b = install(&bench, &game(&bench, "2"));
    let read = |name: &str| fs::read_to_string(folder(&bench, &b).join(name)).unwrap_or_default();
    assert_eq!(
        [read("score"), read("saves/slot1.sav"), read("options.ini")],
        ["90", "level 9", "volume 3"]
    );
}

#[test]
fn as_a_zip_too() {
    let bench = Bench::new();
    let b = install(&bench, &game(&bench, "1"));
    play(&bench, &b);
    remove(&bench, &b);
    let new = game(&bench, "2");
    let content: Vec<(String, Vec<u8>)> = crate::folders::files_below(&new, usize::MAX, usize::MAX)
        .unwrap()
        .into_iter()
        .map(|f| (format!("Cave/{}", f.display()), fs::read(new.join(&f)).unwrap()))
        .collect();
    let content: Vec<(&str, Vec<u8>)> = content.iter().map(|(n, t)| (n.as_str(), t.clone())).collect();
    let file = bench.layout().home.join("Downloads/Cave.zip");
    fs::write(&file, zip(&content)).unwrap();
    let b = install(&bench, &file);
    assert_played(&bench, &b);
}

/// First from its folder, then by an installer that puts it somewhere else.
#[test]
fn from_an_installer_too() {
    let bench = Bench::new();
    let b = install(&bench, &game(&bench, "1"));
    play(&bench, &b);
    remove(&bench, &b);
    let mut setup = Behaviour::installs("Cave", Behaviour::default());
    setup.writes.push(r"C:\Program Files\Cave\saves\slot1.sav".into());
    let file = bench.download("Cave setup.exe", &setup);
    let mut i = oc_testkit::installer(&file, InstallerFamily::Nsis);
    i.title = "Cave 2.0".into();
    bench.install(&file_request(i, None)).unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    assert!(target(&b.programs[0]).starts_with(r"C:\Program Files\Cave\"));
    assert_played(&bench, &b);
}

/// A copy that somebody has played already is added, removed without a start, and added again.
#[test]
fn saves_that_came_with_the_folder() {
    let bench = Bench::new();
    let slot = |b: &BottleFile| fs::read_to_string(folder(&bench, b).join("saves/slot1.sav")).unwrap();
    let b = install(&bench, &game(&bench, "1"));
    assert_eq!(slot(&b), "level 1");
    remove(&bench, &b);
    let new = game(&bench, "2");
    fs::remove_dir_all(new.join("saves")).unwrap();
    assert_eq!(slot(&install(&bench, &new)), "level 1");
}

/// What a file installed that nobody knew to be an installer.
#[test]
fn a_program_that_was_found_later_has_saves_too() {
    let bench = Bench::new();
    let strange = bench.layout().home.join("Downloads/strange.exe");
    fs::write(&strange, Pe::new(Arch::X64).build()).unwrap();
    let id = bench
        .install(&file_request(oc_inspect::inspect(&strange).unwrap(), None))
        .unwrap()
        .bottle;
    let tree = bench.tree(&bench.only_bottle());
    write_program(&tree.join("drive_c/Program Files/Real/Real.exe"), &Behaviour::default());
    let link = oc_testkit::lnk::build(&shortcut(DESKTOP, "Real", r"C:\Program Files\Real\Real.exe"));
    fs::write(tree.join("drive_c/users/Public/Desktop/Real.lnk"), link).unwrap();
    let new = crate::portable::adopt(&bench.context(), id).unwrap();
    assert_eq!(new.len(), 1);
    let receipt = bench.store.receipt(id, new[0]).unwrap().unwrap();
    let first = bench.only_bottle().programs[0].id;
    // An undo of what was added before is not to lose what was saved since.
    assert_eq!(receipt.ready, bench.store.receipt(id, first).unwrap().unwrap().ready);
    std::thread::sleep(Duration::from_millis(1100));
    fs::write(tree.join("drive_c/Program Files/Real/save.dat"), "level 9").unwrap();
    let copy = bench.layout().home.join("Copy");
    bench.store.save_copy(id, &copy).unwrap();
    let found = snapshot(&copy);
    let found: Vec<_> = found.keys().filter(|p| p.is_file()).collect();
    assert!(found.iter().any(|p| p.ends_with("Real/save.dat")), "{found:?}");
    assert_eq!(bench.store.what_goes(id).unwrap().saves.len(), 1);

    // And an update that is undone.
    bench.install_app(&app(), Some(id)).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    let live = bench.tree(&bench.only_bottle());
    fs::write(live.join("drive_c/Program Files/Real/save.dat"), "level 10").unwrap();
    bench.undo(id).unwrap();
    let after = fs::read_to_string(
        bench
            .tree(&bench.only_bottle())
            .join("drive_c/Program Files/Real/save.dat"),
    );
    assert_eq!(after.unwrap(), "level 10");
}

/// Many games keep older saves by giving them another name, which does not change their date.
#[test]
fn undo_keeps_a_save_that_was_renamed() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let folder = |bench: &Bench| {
        bench
            .tree(&bench.only_bottle())
            .join("drive_c/users/user/AppData/Local/App")
    };
    let saves = folder(&bench);
    fs::create_dir_all(&saves).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    fs::write(saves.join("auto1.sav"), "level 5").unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    let mut update = app();
    update
        .writes
        .push(oc_testkit::behaviour::Write::from(r"C:\Program Files\App\new.dat"));
    bench.install_app(&update, Some(id)).unwrap();
    std::thread::sleep(Duration::from_millis(2100));
    let saves = folder(&bench);
    fs::rename(saves.join("auto1.sav"), saves.join("auto2.sav")).unwrap();
    fs::write(saves.join("auto1.sav"), "level 6").unwrap();
    bench.undo(id).unwrap();
    let saves = folder(&bench);
    let there = ["auto1.sav", "auto2.sav"].map(|n| fs::read_to_string(saves.join(n)).ok());
    assert_eq!(there, [Some("level 6".into()), Some("level 5".into())]);
}

/// A newer copy packed on a Mac writes "ö" in two letters, and the program wrote its save with one.
#[test]
fn a_name_in_another_unicode_form() {
    let bench = Bench::new();
    let game = bench.layout().home.join("Downloads/Game");
    fs::create_dir_all(game.join("Spielstände")).unwrap();
    fs::write(game.join("Game.exe"), Pe::new(Arch::X64).build()).unwrap();
    let id = bench
        .install(&file_request(oc_inspect::inspect(&game).unwrap(), None))
        .unwrap()
        .bottle;
    std::thread::sleep(Duration::from_millis(1100));
    let save = |bench: &Bench| {
        bench
            .tree(&bench.only_bottle())
            .join("drive_c/Programs/Game/höchststand.dat")
    };
    fs::write(save(&bench), "mine").unwrap();
    let two_letters = "ho\u{308}chststand.dat";
    fs::write(game.join(two_letters), "empty").unwrap();
    bench
        .install(&file_request(oc_inspect::inspect(&game).unwrap(), Some(id)))
        .unwrap();
    assert_eq!(fs::read_to_string(save(&bench)).unwrap(), "mine");
}
