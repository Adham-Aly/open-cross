//! Many bottles go together, and what programs have saved in them stays: all of it is copied before any of them goes.

mod common;

use common::*;
use oc_bottles::{OLDER_COPIES, OTHER_SAVED_DATA, SET_ASIDE};
use oc_model::*;
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const SAVE: &str = "users/user/AppData/Roaming/Game/a.sav";

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}
fn drive(shop: &Shop, b: &BottleFile, tree: u32) -> PathBuf {
    shop.layout.tree(b.id, tree).join("drive_c")
}
fn kept(shop: &Shop, folder: &str) -> PathBuf {
    shop.layout.program_files(folder).join(OTHER_SAVED_DATA)
}
fn in_files(shop: &Shop) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(shop.layout.program_files(""))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Somebody gives up, or another bottle's saves cannot be copied.
#[test]
fn copies_that_are_dropped_leave_nothing() {
    let shop = Shop::new();
    let b = shop.bottle("Game");
    write(&drive(&shop, &b, 1).join(SAVE), "level 9");
    write(&kept(&shop, "Game").join(SAVE), "level 1");
    let files = snapshot(&shop.layout.files);
    let tree = snapshot(&shop.layout.tree(b.id, 1));
    for _ in 0..2 {
        shop.store.keep_saves(b.id).unwrap();
        assert_eq!(in_files(&shop), [format!(".leaving-{}", b.id), "Game".into()]);
    }
    // At a start.
    shop.store.remove_abandoned_files(&|_| true).unwrap();
    assert_eq!(snapshot(&shop.layout.files), files);
    assert_eq!(snapshot(&shop.layout.tree(b.id, 1)), tree);
    assert_eq!(shop.store.load(b.id).unwrap(), b);

    // It was played since.
    write(&drive(&shop, &b, 1).join(SAVE), "level 10");
    shop.store.keep_saves(b.id).unwrap();
    shop.store.delete_kept(b.id).unwrap();
    assert_eq!(read(&kept(&shop, "Game").join(SAVE)), "level 10");
    assert_eq!(in_files(&shop), ["Game"]);
    assert!(!shop.layout.bottle(b.id).exists());
}

/// A kill can come between any two steps of putting the copies in their place.
#[test]
fn an_interruption_is_finished() {
    for steps in 0..5 {
        let shop = Shop::new();
        let b = shop.bottle("Game");
        write(&kept(&shop, "Game").join(SAVE), "level 1");
        write(&kept(&shop, "Game").join("other.sav"), "of an earlier copy");
        write(&drive(&shop, &b, 1).join(SAVE), "level 9");
        shop.store.keep_saves(b.id).unwrap();
        let from = shop.layout.program_files(&format!(".leaving-{}", b.id));
        let place = kept(&shop, "Game");
        let done: [&dyn Fn(); 4] = [
            &|| fs::rename(&place, from.join("replaced")).unwrap(),
            &|| fs::rename(from.join("files").join(OTHER_SAVED_DATA), &place).unwrap(),
            &|| fs::remove_file(shop.layout.bottle_file(b.id)).unwrap(),
            &|| fs::remove_dir_all(&from).unwrap(),
        ];
        done[..steps].iter().for_each(|step| step());
        shop.store.delete_kept(b.id).unwrap();
        assert_eq!(read(&place.join(SAVE)), "level 9", "after {steps} steps");
        assert_eq!(read(&place.join("other.sav")), "of an earlier copy");
        assert!(!shop.layout.bottle(b.id).exists());
        assert_eq!(in_files(&shop), ["Game"]);
    }
}

/// After a power failure the copies can be all there is.
#[test]
fn the_only_copy_of_saves_is_never_dropped() {
    let shop = Shop::new();
    let b = shop.bottle("Game");
    write(&kept(&shop, "Game").join("other.sav"), "of an earlier copy");
    write(&drive(&shop, &b, 1).join(SAVE), "level 9");
    shop.store.keep_saves(b.id).unwrap();
    fs::remove_dir_all(shop.layout.bottle(b.id)).unwrap();
    shop.store.remove_abandoned_files(&|_| true).unwrap();
    assert_eq!(read(&kept(&shop, "Game").join(SAVE)), "level 9");
    assert_eq!(read(&kept(&shop, "Game").join("other.sav")), "of an earlier copy");
    assert_eq!(in_files(&shop), ["Game"]);

    // Another program has the folder by now.
    let b = shop.bottle("Second");
    write(&drive(&shop, &b, 1).join(SAVE), "level 9");
    shop.store.keep_saves(b.id).unwrap();
    fs::remove_dir_all(shop.layout.bottle(b.id)).unwrap();
    let new = shop.bottle("Third");
    let take = &mut |b: &mut BottleFile| {
        // The same folder on the disk.
        b.files_folder = "second".into();
        Ok(())
    };
    shop.store.update(new.id, take).unwrap();
    write(&kept(&shop, "Second").join(SAVE), "level 1");
    shop.store.remove_abandoned_files(&|_| true).unwrap();
    assert_eq!(read(&kept(&shop, "Second").join(SAVE)), "level 1");
    assert_eq!(read(&kept(&shop, "Recovered").join(SAVE)), "level 9");
}

/// Killed when what an earlier copy of the program has left had just given way. The next start is not told to finish that.
#[test]
fn what_had_given_way_comes_back_with_the_bottle() {
    let shop = Shop::new();
    let b = shop.bottle("Game");
    write(&kept(&shop, "Game").join("other.sav"), "of an earlier copy");
    write(&drive(&shop, &b, 1).join(SAVE), "level 9");
    let files = snapshot(&shop.layout.files);
    shop.store.keep_saves(b.id).unwrap();
    let from = shop.layout.program_files(&format!(".leaving-{}", b.id));
    fs::rename(kept(&shop, "Game"), from.join("replaced")).unwrap();
    shop.store.remove_abandoned_files(&|_| true).unwrap();
    assert_eq!(snapshot(&shop.layout.files), files);

    // Or that start could not do it, and the person removes the program once more.
    shop.store.keep_saves(b.id).unwrap();
    fs::rename(kept(&shop, "Game"), from.join("replaced")).unwrap();
    shop.store.delete(b.id, false).unwrap();
    assert_eq!(read(&kept(&shop, "Game").join("other.sav")), "of an earlier copy");
    assert_eq!(read(&kept(&shop, "Game").join(SAVE)), "level 9");
}

/// Somebody has deleted the data folder in Finder meanwhile.
#[test]
fn deleting_files_is_finished_without_the_bottle_too() {
    let shop = Shop::new();
    let (b, gone) = (shop.bottle("Game"), BottleId::new());
    let begun = [b.id, gone].map(|id| shop.layout.program_files(&format!(".removed-{id}")));
    begun.iter().for_each(|f| write(&f.join("a.txt"), "x"));
    shop.store.remove_abandoned_files(&|_| true).unwrap();
    // That of the other one goes with its bottle.
    assert_eq!(begun.map(|f| f.exists()), [true, false]);
}

#[test]
fn saves_that_were_deleted_do_not_come_back() {
    let shop = Shop::new();
    let b = shop.bottle("Game");
    write(&drive(&shop, &b, 1).join(SAVE), "level 9");
    shop.store.keep_saves(b.id).unwrap();
    shop.store.delete_with_games(b.id, &[]).unwrap();
    shop.store.remove_abandoned_files(&|_| true).unwrap();
    assert_eq!(in_files(&shop), Vec::<String>::new());
}

#[test]
fn a_single_file_that_cannot_be_copied_keeps_the_bottle() {
    let shop = Shop::new();
    let b = shop.bottle("Game");
    write(&drive(&shop, &b, 1).join(SAVE), "level 9");
    // The folder of the person's files was replaced by a link, which is not followed.
    let elsewhere = shop.place.root.join("elsewhere");
    let files = shop.layout.program_files("Game");
    fs::rename(&files, &elsewhere).unwrap();
    symlink(&elsewhere, &files).unwrap();
    let before = snapshot(&shop.place.root);
    let e = shop.store.keep_saves(b.id).unwrap_err();
    assert_eq!(
        (e.code, &e.params["path"][..]),
        (Code::BadData, files.to_str().unwrap())
    );
    shop.store.delete(b.id, false).unwrap_err();
    assert_eq!(snapshot(&shop.place.root), before);
}

/// Which of its trees was in use, nobody can say. The copies from before an update may be the better saves.
#[test]
fn a_damaged_bottle_keeps_its_older_copies_as_well() {
    let shop = Shop::new();
    let b = shop.bottle("Game");
    write(&drive(&shop, &b, 1).join(SAVE), "level 9");
    // Old programs save anywhere.
    write(&drive(&shop, &b, 1).join("Game Data/own.ini"), "level 9");
    write(&drive(&shop, &b, 1).join("Program Files/Game/scores.dat"), "level 9");
    let earlier = shop.layout.bottle(b.id).join("earlier");
    write(&earlier.join("1/drive_c").join(SAVE), "level 8");
    write(&earlier.join("1/about.toml"), "schema = 1");
    write(&earlier.join(".unfinished/drive_c").join(SAVE), "half");
    let interrupted = shop.layout.program_files(&format!(".back-{}", b.id)).join("files");
    write(&interrupted.join("Documents/letter.txt"), "Dear reader");
    fs::write(shop.layout.bottle_file(b.id), "x = [").unwrap();
    shop.store.keep_saves(b.id).unwrap();
    shop.store.delete_kept(b.id).unwrap();
    let recovered = shop.layout.program_files("Recovered");
    for place in [SAVE, "Game Data/own.ini", "Program Files/Game/scores.dat"] {
        assert_eq!(read(&recovered.join(OTHER_SAVED_DATA).join(place)), "level 9");
    }
    let copies = recovered.join(OLDER_COPIES);
    assert_eq!(read(&copies.join("1/drive_c").join(SAVE)), "level 8");
    assert_eq!(read(&copies.join("Files/Documents/letter.txt")), "Dear reader");
    assert_eq!(fs::read_dir(&copies).unwrap().count(), 2);
    assert!(!interrupted.parent().unwrap().exists());
    assert!(!shop.layout.bottle(b.id).exists());
}

/// The app was killed while earlier saves were brought back: the files folder is the earlier one already, and its tree has not got
/// its place yet.
#[test]
fn saves_that_were_just_brought_back_are_the_present_ones() {
    let shop = Shop::new();
    let b = shop.bottle("Game");
    write(&drive(&shop, &b, 1).join(SAVE), "level 7");
    shop.store.clone_tree((b.id, 1), (b.id, 2)).unwrap();
    write(&drive(&shop, &b, 2).join(SAVE), "level 1");
    let files = shop.layout.program_files("Game");
    let replaced = shop.layout.program_files(&format!(".back-{}", b.id)).join("files");
    write(&files.join("Documents/letter.txt"), "Dear reader");
    write(&replaced.join("Documents/letter.txt"), "Dear reader");
    oc_testkit::half_brought_back(&shop.layout.bottle(b.id), &files, (1, 2));
    shop.store.keep_saves(b.id).unwrap();
    shop.store.delete_kept(b.id).unwrap();
    assert_eq!(read(&kept(&shop, "Game").join(SAVE)), "level 1");
    assert_eq!(read(&files.join("Documents/letter.txt")), "Dear reader");
    assert_eq!(in_files(&shop), ["Game"]);
}

/// Somebody has put an old save back, with its old date. The later one that it takes the place of is set aside once, however often
/// it was tried.
#[test]
fn what_is_set_aside_is_there_once() {
    let shop = Shop::new();
    let b = shop.bottle("Game");
    let place = kept(&shop, "Game").join(SAVE);
    write(&place, "level 2 of today");
    // The tree has to be older than its receipt, and the save is put there after that. Both count in whole seconds.
    write(&drive(&shop, &b, 1).join("windows/explorer.exe"), "MZ");
    let ready = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    thread::sleep(Duration::from_millis(1100));
    let save = drive(&shop, &b, 1).join(SAVE);
    write(&save, "level 9 of yesterday");
    let file = fs::File::options().write(true).open(&save).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(86_400))
        .unwrap();
    let receipt = Receipt {
        schema: 1,
        program: b.programs[0].id,
        installed: ready,
        ready,
        first_ready: 0,
        source_name: "setup.exe".into(),
        source_sha256: String::new(),
        family: None,
        silent: true,
        exit_code: Some(0),
        tree: 1,
        engine: engine(),
        uninstall_command: String::new(),
    };
    shop.store.save_receipt(b.id, &receipt).unwrap();
    for _ in 0..3 {
        shop.store.keep_saves(b.id).unwrap();
    }
    shop.store.delete_kept(b.id).unwrap();
    assert_eq!(read(&place), "level 9 of yesterday");
    let aside = fs::read_dir(shop.layout.program_files("Game").join(SET_ASIDE)).unwrap();
    let aside: Vec<_> = aside.map(|day| read(&day.unwrap().path().join(SAVE))).collect();
    assert_eq!(aside, ["level 2 of today"]);
}

/// The engine's server leaves a folder for each tree, and only the tree tells which.
#[test]
fn what_servers_left_goes_with_the_trees() {
    use std::os::unix::fs::MetadataExt;
    let shop = Shop::new();
    let b = shop.bottle("Game");
    shop.store.clone_tree((b.id, 1), (b.id, 2)).unwrap();
    let left = |tree: u32| {
        let about = fs::metadata(shop.layout.tree(b.id, tree)).unwrap();
        let folder = format!("server-{:x}-{:x}", about.dev(), about.ino());
        let base = format!("/private/tmp/.wine-{}", about.uid());
        let folder = Path::new(&base).join(folder);
        write(&folder.join("lock"), "");
        folder
    };
    let (one, two) = (left(1), left(2));
    shop.store.delete_tree(b.id, 2).unwrap();
    assert!(!two.exists() && one.exists());
    shop.store.delete(b.id, true).unwrap();
    assert!(!one.exists());
}
