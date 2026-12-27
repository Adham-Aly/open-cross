//! What a person has reached with a program is worth more than the program.

mod common;

use common::*;
use oc_bottles::{Added, OTHER_SAVED_DATA, Store, USER_FOLDERS, safe_fs};
use oc_model::*;
use std::{
    fs::{self, File},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, UNIX_EPOCH},
};

/// The program was ready at this time. Its installer had begun ten seconds before.
const READY: u64 = 1_700_000_000;
const REGISTRY: &str = "WINE REGISTRY Version 2\n;; All keys relative to REGISTRY\\\\User\\\\S-1-5-21-0-0-0-1000\n";

/// A bottle whose program was installed and is there to be used.
struct Used {
    shop: Shop,
    b: BottleFile,
    drive: PathBuf,
}
impl Used {
    fn new() -> Self {
        Self::of(Shop::new())
    }
    fn of(shop: Shop) -> Self {
        let mut used = Self {
            b: shop.bottle("Game"),
            shop,
            drive: PathBuf::new(),
        };
        used.shop
            .store
            .save_receipt(used.b.id, &used.receipt(1, READY))
            .unwrap();
        used.drive = used.tree(1).join("drive_c");
        used.write("Program Files/Game/Game.exe", "MZ", READY - 5);
        used.write("Program Files/Game/data.pak", "data", READY - 5);
        used
    }
    fn tree(&self, tree: u32) -> PathBuf {
        self.shop.layout.tree(self.b.id, tree)
    }
    fn receipt(&self, tree: u32, ready: u64) -> Receipt {
        Receipt {
            schema: 1,
            program: self.b.programs[0].id,
            installed: ready - 10,
            ready,
            first_ready: 0,
            source_name: "setup.exe".into(),
            source_sha256: String::new(),
            family: None,
            silent: true,
            exit_code: Some(0),
            tree,
            engine: engine(),
            uninstall_command: String::new(),
        }
    }
    fn write(&self, path: &str, text: &str, at: u64) {
        write(&self.drive.join(path), text, at);
    }
    fn registry(&self, tree: u32, keys: &[(&str, &str, u64)]) {
        let key = |(name, value, at): &(&str, &str, u64)| format!("\n[{name}] {at}\n\"x\"=\"{value}\"\n");
        let text = REGISTRY.to_owned() + &keys.iter().map(key).collect::<String>();
        fs::write(self.tree(tree).join("user.reg"), text).unwrap();
    }
    fn kept(&self) -> PathBuf {
        self.shop
            .layout
            .program_files(&self.b.files_folder)
            .join(OTHER_SAVED_DATA)
    }
    /// A second tree that is live, after an update.
    fn update(&mut self, ready: u64) {
        self.shop.store.clone_tree((self.b.id, 1), (self.b.id, 2)).unwrap();
        self.drive = self.tree(2).join("drive_c");
        self.shop
            .store
            .save_receipt(self.b.id, &self.receipt(2, ready))
            .unwrap();
        let change = &mut |b: &mut BottleFile| {
            (b.live_tree, b.previous_tree) = (2, Some(1));
            Ok(())
        };
        self.b = self.shop.store.update(self.b.id, change).unwrap();
    }
}

fn write(path: &Path, text: &str, at: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    let at = UNIX_EPOCH + Duration::from_secs(at);
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

/// Inside the bottle nobody would find them.
#[test]
fn pictures_music_and_films_move_out_of_the_bottle() {
    let used = Used::new();
    let user = used.drive.join("users/user");
    let files = used.shop.layout.program_files(&used.b.files_folder);
    for name in ["Music", "Pictures", "Videos"] {
        fs::remove_file(user.join(name)).unwrap();
    }
    fs::create_dir_all(user.join("Pictures/Screenshots")).unwrap();
    used.write("users/user/Music/a.ogg", "a", READY);
    used.write("users/user/Videos/film.mp4", "new", READY + 1);
    used.write("users/user/Videos/holidays/day 1.mp4", "day 1", READY);
    write(&files.join("Videos/film.mp4"), "old", READY);
    write(&files.join("Videos/holidays/day 2.mp4"), "day 2", READY);
    used.shop.store.clone_tree((used.b.id, 1), (used.b.id, 2)).unwrap();
    // A second tree has the same files once more.
    for tree in [1, 2, 2] {
        used.shop.store.link_user_folders(&used.b, tree).unwrap();
        let user = used.tree(tree).join("drive_c/users/user");
        for name in USER_FOLDERS {
            assert_eq!(fs::read_link(user.join(name)).unwrap(), files.join(name), "{name}");
        }
        let found = self::files(&files);
        let found: Vec<_> = found.iter().map(|(name, text)| (&name[..], &text[..])).collect();
        assert_eq!(
            found,
            [
                ("Music/a.ogg", "a"),
                ("Videos/film 2.mp4", "new"),
                ("Videos/film.mp4", "old"),
                ("Videos/holidays/day 1.mp4", "day 1"),
                ("Videos/holidays/day 2.mp4", "day 2"),
            ]
        );
    }
    assert_eq!(fs::read_dir(files.join("Pictures")).unwrap().count(), 0);
}

/// The same bottle is removed before it was opened once more.
#[test]
fn films_that_never_left_the_bottle_are_kept_too() {
    let used = Used::new();
    fs::remove_file(used.drive.join("users/user/Videos")).unwrap();
    used.write("users/user/Videos/film.mp4", "film", READY + 1);
    used.shop.store.delete(used.b.id, false).unwrap();
    assert_eq!(
        files(&used.kept()),
        [("users/user/Videos/film.mp4".into(), "film".into())]
    );
}

/// Every file below, with its text. Without our own list of the programs that were removed.
fn files(folder: &Path) -> Vec<(String, String)> {
    let mut all = Vec::new();
    if folder.exists() {
        for (path, _) in snapshot(folder) {
            if path.symlink_metadata().unwrap().is_file() && !path.ends_with("programs.toml") {
                let name = path.strip_prefix(folder).unwrap().to_str().unwrap().to_owned();
                all.push((name, fs::read_to_string(&path).unwrap()));
            }
        }
    }
    all
}
fn names(folder: &Path) -> Vec<String> {
    files(folder).into_iter().map(|(name, _)| name).collect()
}

#[test]
fn a_program_that_is_removed_leaves_what_was_reached_with_it() {
    let used = Used::new();
    let saved = [
        "Program Files/Game/saves/slot 1.sav",
        "ProgramData/Maker/profile",
        "users/Public/Documents/Maker/scores",
        "users/user/.game/options",
        "users/user/AppData/Local/Unreal/Saved/a.sav",
        "users/user/AppData/LocalLow/Maker/Game/Größe 総計.dat",
        "users/user/AppData/Roaming/Game/state.dat",
        "users/user/Desktop/note.txt",
        "users/user/Links/list",
    ];
    for path in saved {
        used.write(path, path, READY + 100);
    }
    used.write("ProgramData/Maker/by the installer", "", READY - 5);
    for path in [
        "Program Files/Common Files/x.dat",
        "Program Files/Game/mod.dll",
        "ProgramData/Microsoft/Windows/x.dat",
        "users/Default/AppData/Roaming/x.dat",
        "users/user/AppData/Local/Maker/ShaderCache/x",
        "users/user/AppData/Local/Maker/tool.EXE",
        "users/user/AppData/Local/Microsoft/Windows/x.dat",
        "users/user/AppData/Local/Temp/x.dat",
        "users/user/Desktop/Game.lnk",
        "windows/system32/x.dat",
    ] {
        used.write(path, "not a save", READY + 100);
    }
    let prefs = r"Software\\Maker\\Game";
    used.registry(
        1,
        &[
            (prefs, "level 7", READY + 50),
            (r"Software\\Microsoft\\Windows", "no", READY + 50),
        ],
    );
    used.shop.store.delete(used.b.id, false).unwrap();
    assert!(!used.shop.layout.bottle(used.b.id).exists());
    let kept = files(&used.kept());
    let (registry, others): (Vec<_>, Vec<_>) = kept.iter().partition(|(name, _)| name == "user.reg");
    assert_eq!(others.iter().map(|(name, _)| &name[..]).collect::<Vec<_>>(), saved);
    assert!(others.iter().all(|(name, text)| name == text));
    assert!(registry[0].1.contains("level 7") && !registry[0].1.contains("Microsoft"));

    // Added again, it goes on where it was, and whatever is new since counts at the next removal. What the person deleted
    // meanwhile comes back then: we cannot tell it from what was lost.
    let b = used.shop.bottle("Game");
    let tree = used.shop.layout.tree(b.id, 1);
    fs::write(
        tree.join("user.reg"),
        REGISTRY.to_owned() + "\n[Software\\\\Wine] 5\n\"y\"=\"ours\"\n",
    )
    .unwrap();
    used.shop.store.bring_progress_back(&b, 1).unwrap();
    let added = Added {
        program: &b.programs[0],
        main: true,
    };
    used.shop.store.bring_saves_beside(&b, 1, &[added]).unwrap();
    for path in saved {
        assert_eq!(fs::read_to_string(tree.join("drive_c").join(path)).unwrap(), path);
    }
    let registry = fs::read_to_string(tree.join("user.reg")).unwrap();
    assert!(registry.contains("level 7") && registry.contains("ours"));
    let (state, film) = ("users/user/AppData/Roaming/Game/state.dat", "users/user/Links/list");
    write(&tree.join("drive_c").join(state), "further", READY + 200);
    write(&tree.join("drive_c").join(film), "a damaged clock", READY + 10);
    used.shop.store.delete(b.id, false).unwrap();
    let text = |path| fs::read_to_string(used.kept().join(path)).unwrap();
    assert_eq!((text(state), text(film)), ("further".into(), film.into()));
    assert_eq!(files(&used.kept()).len(), kept.len());

    // Unless the files are to go as well.
    let b = used.shop.bottle("Game");
    used.shop.store.bring_progress_back(&b, 1).unwrap();
    used.shop.store.delete(b.id, true).unwrap();
    assert!(!used.shop.layout.program_files("Game").exists());
}

/// People decide by this number whether to keep it.
#[test]
fn the_size_of_what_would_be_kept_is_known_before() {
    let used = Used::new();
    let files = used.shop.layout.program_files(&used.b.files_folder);
    let size = |folder: &Path| safe_fs::folder_size(folder).unwrap();
    let in_bottle = || used.shop.store.size_in_bottle(used.b.id).unwrap();
    assert_eq!(in_bottle(), 0);
    let large = "x".repeat(50_000);
    used.write("users/user/AppData/LocalLow/Maker/Game/a.sav", &large, READY + 100);
    used.write("Program Files/Game/saves/b.sav", &large, READY + 100);
    used.write("ProgramData/Maker/c.sav", &large, READY + 100);
    used.write("users/user/AppData/Local/Temp/x", &large, READY + 100);
    used.registry(1, &[(r"Software\\Maker\\Game", &large, READY + 50)]);
    assert!(in_bottle() > 4 * 50_000, "{}", in_bottle());
    // Kept by an earlier removal: one is older than what is in the bottle, one the same, and one newer.
    write(
        &used.kept().join("users/user/AppData/LocalLow/Maker/Game/a.sav"),
        &large,
        READY,
    );
    write(&used.kept().join("Program Files/Game/saves/b.sav"), &large, READY + 100);
    write(&used.kept().join("ProgramData/Maker/c.sav"), "newer", READY + 200);

    let (before, tree) = (size(&files), snapshot(&used.tree(1)));
    let expected = before + in_bottle();
    assert_eq!(snapshot(&used.tree(1)), tree, "looking changes nothing");
    used.shop.store.delete(used.b.id, false).unwrap();
    let list = fs::metadata(used.kept().join("programs.toml")).unwrap().len();
    assert_eq!(size(&files) - list, expected);
}

#[test]
fn a_folder_that_a_program_has_closed_counts_too() {
    let used = Used::new();
    used.write("users/user/AppData/Roaming/closed/a.sav", "a", READY + 100);
    let closed = used.drive.join("users/user/AppData/Roaming/closed");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o0)).unwrap();
    assert_eq!(used.shop.store.size_in_bottle(used.b.id).unwrap(), 1);
    used.shop.store.delete(used.b.id, false).unwrap();
}

#[test]
fn nothing_saved_leaves_no_folder() {
    let used = Used::new();
    used.registry(1, &[(r"Software\\Wine", "x", READY + 50)]);
    used.shop.store.delete(used.b.id, false).unwrap();
    assert!(!used.kept().exists());
    let b = used.shop.bottle("Game");
    let before = snapshot(&used.shop.layout.tree(b.id, 1));
    used.shop.store.bring_progress_back(&b, 1).unwrap();
    assert_eq!(snapshot(&used.shop.layout.tree(b.id, 1)), before);
}

/// Some are installed into the folder that others only save in.
#[test]
fn a_program_in_the_folder_for_data_leaves_only_what_it_wrote() {
    let mut used = Used::new();
    let change = &mut |b: &mut BottleFile| {
        b.programs[0].target = Target::Windows {
            path: r"c:\Users\user\appdata\local\programs\Tool\bin\tool.exe".into(),
        };
        Ok(())
    };
    used.b = used.shop.store.update(used.b.id, change).unwrap();
    used.write(
        "users/user/AppData/Local/Programs/Tool/resources/app.asar",
        "",
        READY - 5,
    );
    used.write("users/user/AppData/Local/Programs/Tool/user.cfg", "", READY + 5);
    used.write("users/user/AppData/Local/Programs/Other/data", "", READY - 5);
    used.shop.store.delete(used.b.id, false).unwrap();
    let local = "users/user/AppData/Local/Programs";
    assert_eq!(
        names(&used.kept()),
        [format!("{local}/Other/data"), format!("{local}/Tool/user.cfg")]
    );
}

#[test]
fn whatever_a_program_puts_in_the_way_it_can_be_removed_and_nothing_outside_is_touched() {
    let used = Used::new();
    let victim = used.shop.place.victim();
    let roaming = used.drive.join("users/user/AppData/Roaming");
    let kept = used.kept().join("users/user/AppData/Roaming");
    let save = |name: &str| write(&roaming.join(name), "new", READY + 100);
    for name in [
        "locked",
        "secret/unreadable",
        "closed/inside",
        "was a file/x",
        "through a link/x",
        "link",
        "was a folder",
    ] {
        save(name);
    }
    chflags("uchg", &roaming.join("locked"));
    let forbid = |name: &str| fs::set_permissions(roaming.join(name), fs::Permissions::from_mode(0o0)).unwrap();
    forbid("secret/unreadable");
    forbid("closed");
    symlink(&victim.folder, roaming.join("a link")).unwrap();
    symlink(victim.folder.join("precious.txt"), roaming.join("another link")).unwrap();
    run(Command::new("/usr/bin/mkfifo").arg(roaming.join("pipe")));
    // Deeper than any path may be.
    let deep = Command::new("/bin/sh")
        .args([
            "-c",
            "cd \"$0\" && for i in 1 2 3 4 5 6; do mkdir $1 && cd $1; done && echo x > deep",
        ])
        .arg(&roaming)
        .arg("d".repeat(200))
        .status();
    assert!(deep.unwrap().success());

    // What an earlier bottle has left, and what somebody made of it.
    write(&kept.join("was a file"), "old", READY);
    write(&kept.join("was a folder/x"), "old", READY);
    symlink(&victim.folder, kept.join("through a link")).unwrap();
    symlink(victim.folder.join("precious.txt"), kept.join("link")).unwrap();
    write(&kept.join(".opencross-unfinished"), "from a killed process", READY);

    // This one nobody can copy, so nothing goes as long as it is there.
    let before = snapshot(&kept);
    assert_eq!(code(used.shop.store.delete(used.b.id, false)), Code::BadData);
    assert_eq!(snapshot(&kept), before);
    assert_eq!(used.shop.store.load(used.b.id).unwrap(), used.b);
    run(Command::new("/bin/rm").arg("-rf").arg(roaming.join("d".repeat(200))));

    used.shop.store.delete(used.b.id, false).unwrap();
    victim.assert_untouched();
    let found = files(&kept);
    let new = |name: &str| (name.to_owned(), "new".to_owned());
    assert_eq!(
        found,
        [
            new("closed/inside"),
            new("link"),
            new("locked"),
            new("secret/unreadable"),
            new("through a link/x"),
            new("was a file/x"),
            ("was a folder/x".into(), "old".into()),
        ]
    );
    assert!(!fs::symlink_metadata(kept.join("link")).unwrap().is_symlink());
}

#[test]
fn an_update_that_is_undone_takes_the_progress_along_and_nothing_of_the_update() {
    let mut used = Used::new();
    used.write("users/user/AppData/Roaming/Game/a.sav", "level 1", READY + 100);
    used.write("Program Files/Game/score", "10", READY + 100);
    used.registry(
        1,
        &[
            (r"Software\\Game", "level 1", READY + 100),
            (r"Software\\Other", "first", READY + 100),
        ],
    );
    used.update(READY + 1000);
    // By the installer.
    used.write("Program Files/Game/data.pak", "data 2", READY + 995);
    used.write("users/user/AppData/Roaming/Game/version", "2", READY + 995);
    // By the person.
    used.write("users/user/AppData/Roaming/Game/a.sav", "level 9", READY + 2000);
    used.write("Program Files/Game/score", "90", READY + 2000);
    used.registry(
        2,
        &[
            (r"Software\\Game", "level 9", READY + 2000),
            (r"Software\\Other", "second", READY + 990),
        ],
    );

    for _ in 0..2 {
        used.shop.store.take_progress_along(&used.b, 1).unwrap();
        let read = |path: &str| fs::read_to_string(used.tree(1).join(path)).unwrap_or_default();
        assert_eq!(read("drive_c/users/user/AppData/Roaming/Game/a.sav"), "level 9");
        assert_eq!(read("drive_c/Program Files/Game/score"), "90");
        assert_eq!(read("drive_c/Program Files/Game/data.pak"), "data");
        assert_eq!(read("drive_c/users/user/AppData/Roaming/Game/version"), "");
        let registry = read("user.reg");
        assert!(
            registry.contains("level 9") && !registry.contains("level 1"),
            "{registry}"
        );
        assert!(registry.contains("first") && !registry.contains("second"), "{registry}");
    }
}

/// Files that were written between two installs are the person's as well.
#[test]
fn receipts_remember_the_first_install() {
    let mut used = Used::new();
    let (id, program) = (used.b.id, used.b.programs[0].id);
    let times = |used: &Used| {
        let receipt = used.shop.store.receipt(id, program).unwrap().unwrap();
        (receipt.ready, receipt.first_ready)
    };
    assert_eq!(times(&used), (READY, READY));
    used.write("Program Files/Game/score", "10", READY + 100);
    used.update(READY + 1000);
    assert_eq!(times(&used), (READY + 1000, READY));
    // The same install, noted once more after an interruption.
    used.shop
        .store
        .save_receipt(id, &used.receipt(2, READY + 5000))
        .unwrap();
    assert_eq!(times(&used), (READY + 1000, READY));
    used.shop.store.delete(id, false).unwrap();
    assert_eq!(names(&used.kept()), ["Program Files/Game/score"]);
}

#[test]
fn a_bottle_nobody_can_read_leaves_its_saves_in_a_folder_of_their_own() {
    let mut used = Used::new();
    used.update(READY + 1000);
    used.write("users/user/AppData/Roaming/Game/a.sav", "level 9", READY + 2000);
    let shop = &used.shop;
    fs::write(shop.layout.bottle_file(used.b.id), "schema = 1\nname").unwrap();
    assert_eq!(code(shop.store.delete(used.b.id, false)), Code::BadData);
    fs::create_dir_all(shop.layout.program_files("Recovered")).unwrap();
    shop.store.keep_saves(used.b.id).unwrap();
    shop.store.delete_kept(used.b.id).unwrap();
    assert!(!shop.layout.bottle(used.b.id).exists());
    let recovered = shop.layout.program_files("Recovered 2").join(OTHER_SAVED_DATA);
    assert_eq!(names(&recovered), ["users/user/AppData/Roaming/Game/a.sav"]);

    let b = shop.bottle("Other");
    shop.store.delete_damaged(b.id).unwrap();
    assert!(!shop.layout.bottle(b.id).exists());
    assert!(!shop.layout.program_files("Recovered 3").exists());
}

/// The person may have put the files folder on a disk that cannot clone, and that is nearly full.
#[test]
fn onto_another_disk() {
    let shop = Shop::new();
    let at = shop.place.root.join("disk");
    fs::create_dir(&at).unwrap();
    let _disk = Disk::new(&shop.place, "ExFAT", &at);
    let layout = Layout {
        files: at.join("OpenCross"),
        ..shop.layout.clone()
    };
    let used = Used::of(Shop {
        store: Store::new(layout.clone()),
        layout,
        place: shop.place,
    });
    let state = "users/user/AppData/Roaming/Game/state.dat";
    used.write(state, "level 9", READY + 100);
    used.registry(1, &[(r"Software\\Game", "level 9", READY + 100)]);
    let big = used.drive.join("users/user/AppData/Roaming/Game/big");
    write(&big, "x", READY + 100);
    File::options()
        .write(true)
        .open(&big)
        .unwrap()
        .set_len(60_000_000)
        .unwrap();
    let e = used.shop.store.delete(used.b.id, false).unwrap_err();
    assert_eq!(e.code, Code::DiskFull);
    assert!(e.params.contains_key("need"));
    assert_eq!(used.shop.store.load(used.b.id).unwrap(), used.b);
    assert!(!used.kept().exists() && big.exists());

    fs::remove_file(&big).unwrap();
    used.shop.store.delete(used.b.id, false).unwrap();
    let kept = used.kept().join(state);
    assert_eq!(fs::read_to_string(&kept).unwrap(), "level 9");
    let changed = fs::metadata(&kept).unwrap().modified().unwrap();
    assert_eq!(changed, UNIX_EPOCH + Duration::from_secs(READY + 100));
    assert!(used.kept().join("user.reg").exists());
}

/// At any moment, everything is still in the bottle or everything is kept.
#[test]
fn killed_while_removing() {
    const FILES: usize = 400;
    if let Some(root) = as_child() {
        let store = Store::new(Layout::inside(&root));
        store.delete(store.list().unwrap()[0].id, false).unwrap();
        return;
    }
    let mut removed = 0;
    for round in 0..12 {
        let used = Used::new();
        let folder = "users/user/AppData/Roaming/Game";
        for number in 0..FILES {
            used.write(&format!("{folder}/{number}"), "new", READY + 100);
            if number % 2 == 0 {
                write(&used.kept().join(format!("{folder}/{number}")), "old", READY);
            }
        }
        let mut child = start_child("killed_while_removing", &used.shop.place.root);
        let copied = used.shop.layout.program_files(&format!(".leaving-{}", used.b.id));
        wait_for("the first file", || {
            copied.join("files").exists() || !used.shop.layout.bottle(used.b.id).exists()
        });
        std::thread::sleep(Duration::from_millis(round * 4));
        child.kill().unwrap();
        child.wait().unwrap();

        let store = &used.shop.store;
        let is_whole = |folder: &Path| files(folder).iter().filter(|(_, text)| text == "new").count() == FILES;
        let kept = used.kept().join(folder);
        if store.list().unwrap().is_empty() {
            removed += 1;
            assert!(is_whole(&kept), "round {round}: gone from the bottle and not kept");
        } else {
            assert!(
                is_whole(&used.drive.join(folder)),
                "round {round}: the bottle has lost some"
            );
            assert!(files(&kept).iter().all(|(_, text)| text == "new" || text == "old"));
        }
        store.delete(used.b.id, false).unwrap();
        assert!(is_whole(&kept) && !used.shop.layout.bottle(used.b.id).exists() && !copied.exists());
        assert!(!safe_fs::exists(&kept.join(".opencross-unfinished")));
    }
    assert!(removed < 12, "none was killed in time");
}

/// So many would be thousands of shapes and saves of a long game.
#[test]
fn a_hundred_thousand_files() {
    let used = Used::new();
    let folder = used.drive.join("users/user/AppData/LocalLow/Maker");
    for part in 0..50 {
        let part = folder.join(part.to_string());
        fs::create_dir_all(&part).unwrap();
        fill(&part, 2_000);
    }
    used.shop.store.delete(used.b.id, false).unwrap();
    let kept = used.kept().join("users/user/AppData/LocalLow/Maker");
    let count = |part: usize| fs::read_dir(kept.join(part.to_string())).unwrap().count();
    assert_eq!((0..50).map(count).sum::<usize>(), 100_000);
}
