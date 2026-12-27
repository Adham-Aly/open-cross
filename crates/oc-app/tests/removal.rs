//! Removing everything: only what is ours goes, whatever is in the way, and an interruption does no harm.

mod common;

use common::*;
use oc_app::{EngineView, Nap, Outside, Preferences, ProgramView, RemovalItem, RemovalKind};
use oc_model::*;
use oc_testkit::{Behaviour, Operation};
use std::{
    ffi::OsStr,
    fs,
    io::Write,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

#[track_caller]
fn failure<T>(done: Result<T>) -> (Code, String) {
    let e = done.err().expect("an error");
    (e.code, e.params.get("hint").cloned().unwrap_or_default())
}
fn paths(items: &[RemovalItem]) -> Vec<PathBuf> {
    items
        .iter()
        .filter_map(|i| i.path.as_ref().map(PathBuf::from))
        .collect()
}
/// The items of one kind.
fn of(items: &[RemovalItem], kind: RemovalKind) -> Vec<RemovalItem> {
    items.iter().filter(|i| i.kind == kind).cloned().collect()
}
fn write(path: PathBuf, text: &str) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}
fn note(p: &ProgramView) -> PathBuf {
    write(Path::new(&p.files_path).join("Documents/note.txt"), "mine")
}
/// Everything below a folder, by name.
fn tree(folder: &Path) -> Vec<String> {
    fn walk(top: &Path, folder: &Path, found: &mut Vec<String>) {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            found.push(path.strip_prefix(top).unwrap().to_str().unwrap().into());
            if entry.file_type().unwrap().is_dir() {
                walk(top, &path, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(folder, folder, &mut found);
    found.sort();
    found
}
fn save_settings(given: &Layout, used: &Layout) {
    let settings = Settings {
        schema: 1,
        files_dir: used.files.clone(),
        launchers_dir: used.launchers.clone(),
        steam_dir: used.steam.clone(),
        engine: oc_testkit::engine_id(),
    };
    oc_bottles::files::write(&given.settings(), &settings).unwrap();
}
/// The settings name folders of the person's, with things of their own in them.
fn with_own_folders() -> (Service, PathBuf) {
    let s = Service::in_folders(|given| {
        let own = given.home.join("Disk");
        for name in ["files", "apps", "games"] {
            write(own.join(name).join("mine.txt"), "mine");
        }
        let used = Layout {
            files: own.join("files"),
            launchers: own.join("apps"),
            steam: own.join("games"),
            ..given.clone()
        };
        save_settings(given, &used);
        used
    });
    let own = s.layout().home.join("Disk");
    (s, own)
}

#[test]
fn everything_goes_but_the_persons_files() {
    let s = Service::new();
    let l = s.layout().clone();
    assert_eq!(s.nap.value(), Nap::Off);
    let (a, b) = (s.installed("Aa"), s.installed("Bb"));
    let (note, mut before) = (note(&a), tree(&l.files));
    // Nothing is in the folder for games.
    before.retain(|name| !name.starts_with("Games"));
    // Somebody has copied one in Finder.
    let app = |name: &str| l.launchers.join(name).into_os_string();
    run("/bin/cp", &["-R".into(), app("Aa.app"), app("Aa copy.app")]);
    let mut running = s.session(&b);
    let view = s.app.removal().unwrap();
    let programs = of(&view.goes, RemovalKind::Program);
    let names: Vec<_> = programs.iter().map(|p| p.names.join(",")).collect();
    assert!(names.contains(&"Aa".into()) && names.contains(&"Bb".into()) && names.len() == 2);
    assert_eq!(of(&view.goes, RemovalKind::Launchers)[0].count, 3);
    assert_eq!(view.running, ["Bb"]);
    assert_eq!(
        (view.with_files.len(), view.with_files_bytes),
        (2, 4),
        "{:?}",
        view.with_files
    );
    assert!(view.goes_bytes > 0 && view.stays.is_empty(), "{:?}", view.stays);
    let sum: u64 = view.goes.iter().filter_map(|i| i.bytes).sum();
    assert_eq!(sum, view.goes_bytes, "every byte counts once");

    // Its watcher writes down the end.
    running.ends(Outcome::Stopped);
    assert_eq!(
        paths(&s.app.remove_everything(false, None).unwrap()),
        Vec::<PathBuf>::new()
    );
    assert!(!l.support.exists() && !l.launchers.exists());
    // Without a file of somebody's there is nothing to find again.
    let list = |of: &str| l.files.join(format!("Files/{of}/Other Saved Data/programs.toml"));
    assert!(list("Aa").is_file() && !list("Bb").exists());
    fs::remove_dir_all(l.files.join("Files/Aa/Other Saved Data")).unwrap();
    assert_eq!(tree(&l.files), before);
    assert_eq!(fs::read(note).unwrap(), b"mine");
    assert_eq!(s.nap.value(), Nap::Unset);

    // Nothing that is still done brings anything back.
    assert!(s.app.remove_everything(false, None).unwrap().is_empty());
    assert!(s.app.open_program(&a.id).is_err() && s.app.duplicate(&a.id).is_err());
    assert!(s.app.set_up_engine(None).is_err() && s.app.delete_downloads().is_err());
    let _ = (s.app.library(), s.app.storage(), s.app.removal(), s.app.close());
    thread::sleep(Duration::from_millis(1500));
    assert!(!l.support.exists() && !l.launchers.exists());

    // The next start is a first one.
    let s = s.restarted();
    assert!(s.programs().is_empty());
    assert!(matches!(s.app.library().unwrap().engine, EngineView::Missing { .. }));
}

#[test]
fn the_persons_files_go_when_they_want_that() {
    let s = Service::new();
    let l = s.layout().clone();
    let steam = with_steam(&s);
    add_game(&s, "Half");
    // One that was removed earlier without its files.
    let old = s.installed("Old");
    note(&old);
    s.leave_only_files(&old);
    for folder in ["Documents", "Downloads", "Saved Games"] {
        write(l.files.join("Files/By a test version").join(folder).join("a.txt"), "x");
    }
    let p = s.installed("Fx");
    note(&p);
    // Finder has been there.
    write(l.files.join(".DS_Store"), "x");
    write(l.files.join("Files/.DS_Store"), "x");
    write(l.launchers.join(".DS_Store"), "x");
    let view = s.app.removal().unwrap();
    let games = of(&view.with_files, RemovalKind::SteamGames);
    assert_eq!(paths(&games), [l.files.join("Games/Steam/Steam")]);
    let left = of(&view.with_files, RemovalKind::LeftFiles);
    let names: Vec<_> = left.iter().map(|i| i.names.join(",")).collect();
    assert_eq!(names, ["By a test version", "Old"]);
    assert!(view.with_files_bytes > 8 && s.program(&steam.id).is_main);
    assert_eq!(
        paths(&s.app.remove_everything(true, None).unwrap()),
        Vec::<PathBuf>::new()
    );
    assert!(!l.support.exists() && !l.launchers.exists());
    assert!(!l.files.exists(), "{:?}", tree(&l.files));
}

#[test]
fn what_is_not_ours_stays() {
    let s = Service::new();
    let l = s.layout().clone();
    let elsewhere = l.home.join("Elsewhere");
    let treasure = write(elsewhere.join("treasure.txt"), "gold");
    note(&s.installed("Fx"));
    let theirs = [
        write(l.launchers.join("read me.txt"), "mine"),
        write(l.launchers.join("Mine.app/Contents/Info.plist"), "mine"),
        // Made by another data folder.
        write(
            l.launchers.join("Other.app/Contents/Resources/launcher.toml"),
            &toml(&LauncherFile {
                schema: 1,
                helper: "/Users/other/support/bin/opencross-helper".into(),
                bottle: BottleId::new(),
                program: ProgramId::new(),
                stub_version: "1".into(),
            }),
        ),
        write(l.files.join("letter.txt"), "mine"),
        write(l.files.join("Files/Photos/Documents/a.png"), "mine"),
        // The folder of a Windows user has more than ours.
        write(l.files.join("Files/me/Desktop/a.txt"), "mine"),
        write(l.files.join("Files/me/Documents/a.txt"), "mine"),
        write(l.files.join("Files/me/Downloads/a.txt"), "mine"),
        write(l.files.join("Files/me/Saved Games/a.txt"), "mine"),
        write(l.files.join("Games/chess.txt"), "mine"),
    ];
    // Links to it, wherever we delete.
    let p = &s.programs()[0];
    for link in [
        l.support.join("link"),
        l.support.join("bottles/link"),
        l.own_logs().join("link"),
        l.tree(p.bottle.parse().unwrap(), 1).join("drive_c/link"),
        Path::new(&p.files_path).join("Documents/link"),
        l.launchers.join("Link.app"),
        l.files.join("Files/link"),
    ] {
        symlink(&elsewhere, link).unwrap();
    }
    let named = s.app.removal().unwrap().stays;
    let stays = s.app.remove_everything(true, None).unwrap();
    assert_eq!(stays, named);
    assert!(
        stays
            .iter()
            .all(|i| i.kind == RemovalKind::Unknown && i.names.len() == 1)
    );
    let expected = [
        l.support.join("bottles/link"),
        l.support.join("link"),
        l.launchers.join("Link.app"),
        l.launchers.join("Mine.app"),
        l.launchers.join("Other.app"),
        l.launchers.join("read me.txt"),
        l.files.join("Files/Photos"),
        l.files.join("Files/link"),
        l.files.join("Files/me"),
        l.files.join("Games/chess.txt"),
        l.files.join("letter.txt"),
    ];
    let mut there = paths(&stays);
    there.sort();
    let mut expected = expected.to_vec();
    expected.sort();
    assert_eq!(there, expected);
    // Only what is not ours is left in the data folder.
    assert_eq!(tree(&l.support), ["bottles", "bottles/link", "link"]);
    assert!(!Path::new(&p.files_path).exists());
    for file in theirs {
        assert!(file.is_file(), "{}", file.display());
    }
    assert_eq!(fs::read(treasure).unwrap(), b"gold");
    let left = fs::read_dir(&l.launchers).unwrap().count();
    assert_eq!(left, 4, "ours is gone: {:?}", tree(&l.launchers));
}

fn toml(file: &LauncherFile) -> String {
    let dir = tempfile::tempdir().unwrap();
    oc_bottles::files::write(&dir.path().join("x"), file).unwrap();
    fs::read_to_string(dir.path().join("x")).unwrap()
}

#[test]
fn folders_the_person_chose_lose_only_what_we_made() {
    for files_too in [false, true] {
        let (s, own) = with_own_folders();
        with_steam(&s);
        let p = s.installed("Fx");
        let note = note(&p);
        assert!(note.starts_with(own.join("files/Files/Fx")));
        // It looks like one of ours, but here nothing tells whose it is. So does a Steam that is not the one in use.
        let theirs = write(own.join("files/Files/Backup/Documents/a.txt"), "mine");
        for folder in ["Downloads", "Saved Games"] {
            fs::create_dir(own.join("files/Files/Backup").join(folder)).unwrap();
        }
        let steam = write(own.join("files/Games/Steam/Steam/steam.exe"), "mine");
        let game = write(own.join("games/Steam/steamapps/common/x"), "game");
        let view = s.app.removal().unwrap();
        assert_eq!(
            paths(&of(&view.with_files, RemovalKind::SteamGames)),
            [own.join("games/Steam")]
        );
        assert!(view.stays.is_empty(), "{:?}", view.stays);

        assert_eq!(
            paths(&s.app.remove_everything(files_too, None).unwrap()),
            Vec::<PathBuf>::new()
        );
        assert!(!s.layout().support.exists());
        assert_eq!((note.exists(), game.exists()), (!files_too, !files_too));
        assert_eq!(tree(&own.join("apps")), ["mine.txt"]);
        assert!(theirs.is_file() && steam.is_file());
        for name in ["files", "apps", "games"] {
            assert!(own.join(name).join("mine.txt").is_file());
        }
        if files_too {
            assert_eq!(tree(&own.join("games")), ["mine.txt"]);
        }
    }
}

/// Somebody moved our folders to another place and left links.
fn behind_links(given: &Layout, disk: &Path) -> Layout {
    fs::create_dir_all(disk).unwrap();
    for (folder, name) in [
        (&given.support, "support"),
        (&given.files, "files"),
        (&given.launchers, "apps"),
    ] {
        run("/bin/mv", &[folder, &disk.join(name)]);
        symlink(disk.join(name), folder).unwrap();
    }
    Layout {
        support: disk.join("support"),
        files: disk.join("files"),
        launchers: disk.join("apps"),
        steam: disk.join("files/Games/Steam"),
        home: given.home.clone(),
    }
}
/// Returns what it printed.
fn run(tool: &str, words: &[impl AsRef<OsStr>]) -> String {
    let done = Command::new(tool).args(words).output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    String::from_utf8(done.stdout).unwrap()
}

#[test]
fn a_link_in_the_place_of_a_folder_of_ours_stays_with_its_empty_folder() {
    for is_interrupted in [false, true] {
        let s = Service::in_folders(|given| behind_links(given, &given.home.join("Disk")));
        let l = s.layout().clone();
        let disk = l.home.join("Disk");
        note(&s.installed("Fx"));
        let s = if is_interrupted {
            let s = s.restarted_after(|| fs::rename(l.settings(), l.removing(true)).unwrap());
            assert_eq!(tree(&disk.join("apps")), Vec::<String>::new());
            assert_eq!(tree(&disk.join("files")), ["Games", "Games/Steam"]);
            s
        } else {
            s.app.remove_everything(true, None).unwrap();
            assert_eq!(tree(&disk), ["apps", "files", "support"]);
            s.restarted()
        };
        // And the links still lead there.
        assert!(s.programs().is_empty() && l.settings().is_file());
    }
}

#[test]
fn refuses_while_it_cannot_be_done_and_then_nothing_has_changed() {
    let s = Service::new();
    let p = s.installed("Fx");
    let before = tree(&s.layout().launchers);
    let goes_on = || {
        assert_eq!(tree(&s.layout().launchers), before);
        assert!(!s.layout().removing(true).exists() && s.layout().settings().is_file());
        s.app.rename(&p.id, &p.name).unwrap();
    };

    let slow = Behaviour {
        sleep_ms: 600_000,
        ..Behaviour::installs("Slow", Behaviour::hangs())
    };
    let job = s.app.install(&s.file("Slow setup.exe", &slow), None, false).unwrap();
    let (code, hint) = failure(s.app.remove_everything(true, None));
    assert!(code == Code::SettingRefused && hint.contains("being installed"));
    goes_on();
    s.app.cancel(&job).unwrap();
    s.ended(&job);

    // A program that does not end.
    s.engine.fail_next(Operation::Stop, Code::DidNotStop);
    assert_eq!(failure(s.app.remove_everything(true, None)).0, Code::DidNotStop);
    goes_on();

    // Another copy of the app.
    let options = oc_app::Options::standard(Some(s.home.path())).unwrap();
    let second = oc_app::App::with(options, std::sync::Arc::new(Heard::default()));
    assert_eq!(second.err().unwrap().code, Code::AlreadyRunning);

    s.app.remove_everything(true, None).unwrap();
    assert!(!s.layout().support.exists());
}

#[test]
fn refuses_when_folders_are_out_of_reach_or_in_the_way() {
    let away = Path::new("/Volumes/OpenCross Test Not There/Games");
    let s = Service::new();
    with_steam(&s);
    let l = s.layout().clone();
    let set = |steam: &Path, launchers: &Path| {
        let used = Layout {
            steam: steam.into(),
            launchers: launchers.into(),
            ..l.clone()
        };
        save_settings(&l, &used);
    };
    let s = s.restarted_after(|| set(away, &l.launchers));
    let (code, hint) = failure(s.app.remove_everything(true, None));
    assert!(code == Code::SettingRefused && hint.contains("not connected"), "{hint}");
    assert_eq!(s.programs().len(), 1);

    // It would go with everything else.
    let s = s.restarted_after(|| set(&l.steam, &l.support.join("apps")));
    let (code, hint) = failure(s.app.remove_everything(false, None));
    assert!(code == Code::SettingRefused && hint.contains("own data"), "{hint}");

    // Without the games their disk is not needed.
    let s = s.restarted_after(|| {
        fs::remove_dir_all(l.support.join("apps")).unwrap();
        set(away, &l.launchers);
    });
    s.app.remove_everything(false, None).unwrap();
    assert!(!l.support.exists() && l.files.is_dir());
}

#[test]
fn says_what_is_left_and_can_go_on() {
    let s = Service::new();
    let l = s.layout().clone();
    let (a, b) = (s.installed("Aa"), s.installed("Bb"));
    note(&a);
    // First each program is stopped, and all goes well. Then one is opened in the last moment and does not end.
    let bottles = [&a, &b].map(|p| l.bottle(p.bottle.parse().unwrap()));
    let held = fs::File::open(bottles[0].join("lock")).unwrap();
    held.lock_shared().unwrap();
    let (code, hint) = failure(s.app.remove_everything(true, None));
    assert_eq!(code, Code::NotRemoved);
    assert!(hint.contains(bottles[0].to_str().unwrap()), "{hint}");
    assert!(bottles[0].join("bottle.toml").is_file() && !bottles[1].exists());
    assert!(l.files.join("Files/Aa/Documents/note.txt").is_file());

    drop(held);
    assert!(s.app.remove_everything(true, None).unwrap().is_empty());
    assert!(!l.support.exists() && !l.files.exists());
}

/// The process ended at any point of a removal: what is done then is any part of it.
#[test]
fn the_next_start_finishes_what_was_interrupted() {
    for done in 0..5 {
        for files_too in [false, true] {
            let s = Service::new();
            let l = s.layout().clone();
            let p = s.installed("Fx");
            let note = note(&p);
            let id: BottleId = p.bottle.parse().unwrap();
            let s = s.restarted_after(|| {
                fs::rename(l.settings(), l.removing(files_too)).unwrap();
                let parts: [&dyn Fn(); 4] = [
                    &|| fs::remove_dir_all(l.helper().parent().unwrap()).unwrap(),
                    &|| oc_launchers::remove(&l, p.id.parse().unwrap()).unwrap(),
                    // From one moment to the next it is no bottle any more, and its trees are still there.
                    &|| {
                        fs::remove_file(l.bottle_file(id)).unwrap();
                        if files_too {
                            fs::rename(&p.files_path, l.program_files(&format!(".removed-{id}"))).unwrap();
                        }
                    },
                    &|| fs::remove_dir_all(l.bottles()).unwrap(),
                ];
                parts[..done].iter().for_each(|part| part());
            });
            assert!(s.programs().is_empty());
            assert_eq!(note.exists(), !files_too, "after {done} steps");
            assert!(!l.bottle(id).exists() && !l.removing(files_too).exists());
            assert_eq!(tree(&l.launchers), Vec::<String>::new());
            assert!(l.settings().is_file() && l.helper().is_file());
        }
    }
}

/// Otherwise a later start could remove what was added since.
#[test]
fn a_start_that_cannot_finish_gives_everything_back() {
    let s = Service::new();
    let l = s.layout().clone();
    let (a, b) = (s.installed("Aa"), s.installed("Bb"));
    let held = fs::File::open(l.bottle_lock(a.bottle.parse().unwrap())).unwrap();
    let s = s.started_after(|| {
        held.lock_shared().unwrap();
        fs::rename(l.settings(), l.removing(true)).unwrap();
    });
    let e = s.startup.as_ref().unwrap_err();
    let (code, hint) = (e.code, &e.params["hint"]);
    assert!(code == Code::NotRemoved && hint.contains("Settings"), "{hint}");
    let left: Vec<_> = s.programs().into_iter().map(|p| p.id).collect();
    assert_eq!(left, std::slice::from_ref(&a.id));
    assert!(!l.removing(true).exists() && !left.contains(&b.id));
    drop(held);
    let s = s.restarted();
    assert_eq!(s.programs().len(), 1);
    // The helper that was gone is back.
    s.app.open_program(&a.id).unwrap();
}

/// A damaged file keeps nobody from removing the rest.
#[test]
fn damaged_files_go_too() {
    let s = Service::new();
    let l = s.layout().clone();
    let p = s.installed("Fx");
    let note = note(&p);
    fs::write(l.bottle_file(p.bottle.parse().unwrap()), "x = [").unwrap();
    fs::write(l.settings(), "x = [").unwrap();
    write(l.jobs().join("damaged.toml"), "x = [");
    s.app.remove_everything(true, None).unwrap();
    assert!(!l.support.exists() && !note.exists() && !l.files.exists());
}

#[test]
fn a_command_somebody_waits_for_is_ended() {
    let s = Service::new();
    let p = s.installed("Fx");
    let tree = s.layout().tree(p.bottle.parse().unwrap(), 1);
    thread::scope(|t| {
        let command = t.spawn(|| s.app.run_command(&p.id, r#""C:\Program Files\Fx\Fx.exe""#));
        s.engine.wait_for(&tree, "Fx.exe");
        s.app.remove_everything(false, None).unwrap();
        let _ = command.join().unwrap();
    });
    assert!(!s.layout().support.exists());
}

/// Somebody moved the games to another disk and left a link.
#[test]
fn empty_folders_behind_a_link_stay() {
    let s = Service::new();
    let l = s.layout().clone();
    note(&s.installed("Fx"));
    let disk = l.home.join("Disk");
    let s = s.restarted_after(|| {
        fs::remove_dir_all(l.files.join("Games")).unwrap();
        fs::create_dir_all(disk.join("Steam")).unwrap();
        symlink(&disk, l.files.join("Games")).unwrap();
    });
    let stays = s.app.remove_everything(true, None).unwrap();
    assert_eq!(paths(&stays), [l.files.join("Games")]);
    assert_eq!(tree(&disk), ["Steam"]);
    assert_eq!(fs::read_dir(&l.files).unwrap().count(), 1);
}

/// What is in there could not be shown to the person.
#[test]
fn a_launcher_folder_that_cannot_be_read_keeps_everything() {
    let s = Service::new();
    let l = s.layout().clone();
    s.installed("Fx");
    fs::set_permissions(&l.launchers, fs::Permissions::from_mode(0o000)).unwrap();
    let shown = s.app.removal().unwrap_err();
    let e = s.app.remove_everything(false, None).unwrap_err();
    fs::set_permissions(&l.launchers, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(e.code, shown.code);
    let told = message(e.code, &e.params);
    assert!(told.body.contains(l.launchers.to_str().unwrap()), "{e}: {told:?}");
    assert!(l.settings().is_file() && s.programs().len() == 1);
    s.app.remove_everything(false, None).unwrap();
    assert!(!l.support.exists() && !l.launchers.exists());
}

/// Many games save outside of Documents, in the part of Windows that goes.
#[test]
fn saves_inside_the_bottle_stay_with_the_files() {
    let s = Service::new();
    let l = s.layout().clone();
    let save = |p: &ProgramView, text: &str| {
        let user = l.tree(p.bottle.parse().unwrap(), 1).join("drive_c/users/user");
        write(user.join("AppData/LocalLow/Studio/Game/save.dat"), text)
    };
    let (fx, damaged) = (s.installed("Fx"), s.installed("Damaged"));
    save(&fx, "level 3");
    save(&damaged, "level 9");
    fs::write(l.bottle_file(damaged.bottle.parse().unwrap()), "x = [").unwrap();
    s.app.remove_everything(false, None).unwrap();
    let saves = || {
        let found = tree(&l.files).into_iter().filter(|f| f.ends_with("save.dat"));
        let mut texts: Vec<_> = found.map(|f| fs::read_to_string(l.files.join(f)).unwrap()).collect();
        texts.sort();
        texts
    };
    assert_eq!(saves(), ["level 3", "level 9"]);

    // Installed once more, the program goes on where it was. The next removal takes a newer save.
    let s = s.restarted();
    s.home.with_template();
    s.done(&s.app.set_up_engine(None).unwrap());
    let fx = s.installed("Fx");
    let there = l
        .tree(fx.bottle.parse().unwrap(), 1)
        .join("drive_c/users/user/AppData/LocalLow/Studio/Game/save.dat");
    assert_eq!(fs::read(&there).unwrap(), b"level 3");
    fs::write(&there, "level 4").unwrap();
    s.leave_only_files(&fx);
    assert_eq!(saves(), ["level 4", "level 9"]);

    // Of both programs only these folders are left, and they are known to be ours.
    s.app.remove_everything(true, None).unwrap();
    assert!(!l.files.exists(), "{:?}", tree(&l.files));
}

/// Somebody clicks twice, and in between another copy of the app has made a new library.
#[test]
fn what_came_after_a_removal_stays() {
    let s = Service::new();
    let l = s.layout().clone();
    write(l.launchers.join("read me.txt"), "mine");
    let stays = s.app.remove_everything(true, None).unwrap();
    save_settings(&l, &l);
    let new = write(l.support.join("bottles/new.txt"), "new");
    let document = write(l.files.join("Games/Steam/Steam/new.txt"), "new");
    assert_eq!(s.app.remove_everything(true, None).unwrap(), stays);
    assert!(new.is_file() && document.is_file() && l.settings().is_file());
}

#[test]
fn mac_apps_go_when_somebody_has_deleted_the_data_folder_in_finder() {
    let s = Service::new();
    let l = s.layout().clone();
    let note = note(&s.installed("Fx"));
    fs::remove_dir_all(&l.support).unwrap();
    s.app.remove_everything(false, None).unwrap();
    assert!(!l.launchers.exists() && !l.support.exists() && note.is_file());
}

/// Somebody has put the settings back from a copy of theirs.
#[test]
fn a_library_that_has_its_settings_again_is_not_removed() {
    let s = Service::new();
    let l = s.layout().clone();
    let note = note(&s.installed("Fx"));
    let s = s.restarted_after(|| {
        fs::rename(l.settings(), l.removing(true)).unwrap();
        save_settings(&l, &l);
    });
    assert_eq!(s.programs().len(), 1);
    assert!(note.is_file() && !l.removing(true).exists());
}

/// By then the service is closed, and the interface must not go on with it.
#[test]
fn every_failure_after_the_first_step_says_that_something_is_left() {
    let s = Service::new();
    let l = s.layout().clone();
    let p = s.installed("Fx");
    let held = fs::File::open(l.bottle_lock(p.bottle.parse().unwrap())).unwrap();
    held.lock_shared().unwrap();
    assert_eq!(failure(s.app.remove_everything(true, None)).0, Code::NotRemoved);
    fs::set_permissions(&l.support, fs::Permissions::from_mode(0o500)).unwrap();
    let (code, hint) = failure(s.app.remove_everything(false, None));
    fs::set_permissions(&l.support, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        code == Code::NotRemoved && hint.contains("opened again"),
        "{code}: {hint}"
    );
}

/// Removing is how people make room.
#[test]
fn a_full_disk_keeps_nothing_from_being_removed() {
    let mut disk = None;
    let s = Service::in_folders(|given| {
        let at = given.home.join("Disk");
        disk = Some(Disk::new(&at));
        behind_links(given, &at)
    });
    let at = s.layout().home.join("Disk");
    note(&s.installed("Aa"));
    s.installed("Bb");
    fs::create_dir_all(s.layout().downloads()).unwrap();
    fs::write(s.layout().downloads().join("engine"), vec![7; 100_000_000]).unwrap();
    // Smaller and smaller, so that no gap is left.
    let mut filler = fs::File::create(at.join("filler")).unwrap();
    for size in [1 << 20, 4096, 1] {
        while filler.write_all(&vec![7; size]).is_ok() {}
    }
    assert!(fs::write(at.join("more"), [7; 1 << 16]).is_err());
    s.app.remove_everything(true, None).unwrap();
    for name in ["support", "files", "apps"] {
        assert_eq!(tree(&at.join(name)), Vec::<String>::new());
    }
}

#[test]
fn a_single_program_can_be_deleted_from_a_full_disk_too() {
    let mut disk = None;
    let s = Service::in_folders(|given| {
        let at = given.home.join("Disk");
        disk = Some(Disk::new(&at));
        behind_links(given, &at)
    });
    let at = s.layout().home.join("Disk");
    let (a, b) = (s.installed("Aa"), s.installed("Bb"));
    let (gone, stays) = (note(&a), note(&b));
    let mut filler = fs::File::create(at.join("filler")).unwrap();
    for size in [1 << 20, 4096, 1] {
        while filler.write_all(&vec![7; size]).is_ok() {}
    }
    s.app.remove(&a.id).unwrap();
    assert!(!gone.exists() && stays.is_file() && s.programs().len() == 1);
    assert!(!s.layout().bottle(a.bottle.parse().unwrap()).exists());
}

/// A disk of its own, which Finder does not show. Takes only the space that is written, and goes when dropped.
struct Disk(PathBuf);
impl Disk {
    fn new(at: &Path) -> Self {
        fs::create_dir_all(at).unwrap();
        let image = at.with_extension("sparseimage");
        let kind = "create -size 1200m -type SPARSE -fs APFS -volname OCTEST".split(' ');
        run(
            "/usr/bin/hdiutil",
            &kind.map(Path::new).chain([&*image]).collect::<Vec<_>>(),
        );
        let attach = "attach -nobrowse -mountpoint".split(' ');
        run(
            "/usr/bin/hdiutil",
            &attach.map(Path::new).chain([at, &image]).collect::<Vec<_>>(),
        );
        Self(at.into())
    }
}
impl Drop for Disk {
    fn drop(&mut self) {
        let _ = Command::new("/usr/bin/hdiutil")
            .args(["detach", "-quiet", "-force"])
            .arg(&self.0)
            .status();
    }
}

/// Notes whether the preferences were forgotten.
struct Noted(PathBuf);
impl Preferences for Noted {
    fn clear(&self) -> Result<bool> {
        fs::write(&self.0, "").unwrap();
        Ok(false)
    }
}
/// As in the real app, with a library of the person's inside the home of the test.
fn outside(home: &Path) -> Outside {
    Outside {
        library: home.join("Library"),
        caches: home.join("Caches of macOS"),
        preferences: Box::new(Noted(home.join("forgotten"))),
        // Somebody has moved the first Mac app there.
        find_apps: {
            let moved = home.join("Desktop/My Fx.app");
            Box::new(move |_| Some(moved.clone()).into_iter().filter(|app| app.exists()).collect())
        },
        engine_runs: || false,
    }
}

#[test]
fn what_macos_keeps_for_the_app_is_named_and_goes() {
    for files_too in [false, true] {
        let s = Service::with_outside(outside);
        let l = s.layout().clone();
        let own = [
            write(l.home.join("Caches of macOS/local.opencross.app/x"), "own"),
            write(l.home.join("Library/Caches/local.opencross.app/x"), "own"),
            write(
                l.home.join("Library/Logs/DiagnosticReports/OpenCross-1.ips"),
                "{}\n{\"coalitionName\":\"local.opencross.app\"}",
            ),
        ];
        let theirs = write(l.home.join("Library/Caches/com.other/x"), "mine");
        let fx = s.installed("Fx");
        oc_testkit::wait_until("its Mac app", LONG, || s.program(&fx.id).launcher_path.is_some());
        let moved = l.home.join("Desktop/My Fx.app");
        fs::create_dir_all(l.home.join("Desktop")).unwrap();
        fs::rename(s.program(&fx.id).launcher_path.unwrap(), &moved).unwrap();
        let view = s.app.removal().unwrap();
        assert_eq!(
            paths(&of(&view.goes, RemovalKind::MovedLauncher)),
            std::slice::from_ref(&moved)
        );
        assert_eq!(of(&view.goes, RemovalKind::Caches)[0].count, 2);
        assert_eq!(of(&view.goes, RemovalKind::CrashReports)[0].count, 1);
        s.app.remove_everything(files_too, None).unwrap();
        assert!(own.iter().all(|f| !f.exists()) && theirs.is_file());
        assert!(!moved.exists() && l.home.join("Desktop").is_dir());
        assert!(l.home.join("forgotten").is_file());
    }
}

/// All of that belongs to the account. A copy for development neither looks at it nor touches it.
#[test]
fn a_copy_in_a_folder_of_its_own_leaves_the_rest_of_the_mac_alone() {
    let home = tempfile::tempdir().unwrap();
    let options = oc_app::Options::standard(Some(home.path())).unwrap();
    assert!(options.outside.is_none() && options.nap.is_none());

    let s = Service::new();
    let l = s.layout().clone();
    let theirs = write(l.home.join("Library/Caches/local.opencross.app/x"), "of the real app");
    s.installed("Fx");
    let view = s.app.removal().unwrap();
    let all = [&view.goes[..], &view.with_files, &view.stays].concat();
    let ours = [&l.support, &l.files, &l.launchers];
    for path in paths(&all) {
        assert!(ours.iter().any(|folder| path.starts_with(folder)), "{}", path.display());
    }
    assert!(of(&all, RemovalKind::Caches).is_empty() && of(&all, RemovalKind::CrashReports).is_empty());
    s.app.remove_everything(true, None).unwrap();
    assert!(theirs.is_file());
}

/// The library can be used while the window with the list is open.
#[test]
fn nothing_goes_that_was_not_shown() {
    let s = Service::new();
    let l = s.layout().clone();
    let a = s.installed("Aa");
    let shown = |s: &Service| {
        let view = s.app.removal().unwrap();
        [view.goes, view.with_files].concat()
    };
    let before = shown(&s);
    s.installed("Bb");
    let e = s.app.remove_everything(false, Some(&before)).unwrap_err();
    assert_eq!(e.code, Code::RemovalChanged);
    assert!(s.programs().len() == 2 && l.settings().is_file());
    s.app.rename(&a.id, "Other").unwrap();

    // Less than was shown, and other sizes, surprise nobody.
    let now = shown(&s);
    note(&a);
    s.app.remove(&a.id).unwrap();
    s.app.remove_everything(false, Some(&now)).unwrap();
    assert!(!l.support.exists());
}

/// Many games keep their progress in the registry only.
#[test]
fn saves_in_the_registry_stay_without_the_tick() {
    let s = Service::new();
    let l = s.layout().clone();
    let p = s.installed("Fx");
    let key = "WINE REGISTRY Version 2\n\n[Software\\\\Studio\\\\Game] 1900000000\n\"level\"=\"9\"\n";
    fs::write(l.tree(p.bottle.parse().unwrap(), 1).join("user.reg"), key).unwrap();
    s.app.remove_everything(false, None).unwrap();
    let kept = l.files.join("Files/Fx/Other Saved Data/user.reg");
    assert!(fs::read_to_string(kept).unwrap().contains(r#""level"="9""#));
}

/// All or nothing: one file that cannot be copied keeps all programs, with their Mac apps.
#[test]
fn a_save_that_cannot_be_copied_keeps_everything() {
    let s = Service::new();
    let l = s.layout().clone();
    let (a, b) = (s.installed("Aa"), s.installed("Bb"));
    for p in [&a, &b] {
        let user = l.tree(p.bottle.parse().unwrap(), 1).join("drive_c/users/user");
        write(user.join("AppData/LocalLow/Studio/Game/save.dat"), "level 9");
    }
    // Where the saves of the second go, a program has put a link.
    let (files, elsewhere) = (l.files.join("Files/Bb"), l.home.join("Elsewhere"));
    run("/bin/mv", &[&files, &elsewhere]);
    symlink(&elsewhere, &files).unwrap();
    let (launchers, there) = (tree(&l.launchers), tree(&l.files));
    let e = s.app.remove_everything(false, None).unwrap_err();
    assert_eq!((e.code, &e.params["name"][..]), (Code::SavesNotCopied, "Bb"));
    assert_eq!(e.params["file"], files.to_str().unwrap());
    let told = message(e.code, &e.params).body;
    assert!(
        told.starts_with("“Bb” in “") && told.contains("delete it, then try again. No program"),
        "{told}"
    );
    assert_eq!((tree(&l.launchers), tree(&l.files)), (launchers, there));
    assert!(l.settings().is_file() && s.programs().len() == 2);
    s.app.rename(&a.id, "Still here").unwrap();

    // With the files nothing is copied.
    s.app.remove_everything(true, None).unwrap();
    assert!(!l.support.exists() && elsewhere.is_dir());
}

/// Nobody can say whether it is ours or the person's, so it is named and stays.
#[test]
fn steam_without_a_mark_stays_even_in_our_own_place() {
    let s = Service::new();
    let l = s.layout().clone();
    with_steam(&s);
    add_game(&s, "Half");
    let folder = l.files.join("Games/Steam/Steam");
    run(
        "/usr/bin/xattr",
        &["-d", "app.opencross.steam", folder.to_str().unwrap()],
    );
    let before = tree(&folder);
    let view = s.app.removal().unwrap();
    assert_eq!(of(&view.with_files, RemovalKind::SteamGames), []);
    // Once, and not as something unknown too.
    assert_eq!(paths(&view.stays), std::slice::from_ref(&folder));
    assert_eq!(paths(&of(&view.stays, RemovalKind::SteamFolder)).len(), 1);
    let stays = s.app.remove_everything(true, None).unwrap();
    assert_eq!(paths(&stays), std::slice::from_ref(&folder));
    assert_eq!(tree(&folder), before);
}

/// The engine writes the registry when it ends. One that had to be killed has not, and then the copy would lack what was set
/// last. Nobody knows the damaged one as a program that could run.
#[test]
fn a_registry_that_was_not_written_keeps_everything() {
    for is_damaged in [false, true] {
        let s = Service::new();
        let l = s.layout().clone();
        let p = s.installed("Fx");
        let id: BottleId = p.bottle.parse().unwrap();
        let command = [r"C:\Program Files\Fx\Fx.exe".to_owned()];
        let plan = s.engine.plan_command(&s.bottle(&p), 1, &command, &[]).unwrap();
        let (launchers, there) = (tree(&l.launchers), tree(&l.files));
        let e = thread::scope(|t| {
            t.spawn(|| s.engine.run(&plan, None));
            s.engine.wait_for(&l.tree(id, 1), "Fx.exe");
            if is_damaged {
                fs::write(l.bottle_file(id), "x = [").unwrap();
            }
            s.engine.kill_next_server();
            s.app.remove_everything(false, None).unwrap_err()
        });
        assert_eq!(e.code, Code::SettingsNotSaved, "{e}");
        let name = if is_damaged { "This program" } else { "Fx" };
        assert_eq!(
            message(e.code, &e.params).title,
            format!("{name} had to be closed by force")
        );
        assert_eq!((tree(&l.launchers), tree(&l.files)), (launchers, there));
        assert!(l.settings().is_file() && l.bottle(id).is_dir());
        s.app.remove_everything(false, None).unwrap();
        assert!(!l.support.exists());
    }
}

/// Copies from an earlier try are not the present saves.
#[test]
fn who_keeps_the_files_after_all_gets_the_present_saves() {
    let s = Service::new();
    let l = s.layout().clone();
    let p = s.installed("Fx");
    let id: BottleId = p.bottle.parse().unwrap();
    let save = "users/user/AppData/LocalLow/Studio/Game/save.dat";
    write(l.tree(id, 1).join("drive_c").join(save), "level 9");
    let earlier = l.files.join(format!("Files/.leaving-{id}"));
    write(earlier.join("files/Other Saved Data").join(save), "level 3");
    write(earlier.join("about.toml"), "schema = 1\nfolder = \"Fx\"\n");
    // It cannot go the first time.
    fs::set_permissions(l.bottle(id), fs::Permissions::from_mode(0o500)).unwrap();
    let e = failure(s.app.remove_everything(true, None));
    fs::set_permissions(l.bottle(id), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(e.0, Code::NotRemoved);
    s.app.remove_everything(false, None).unwrap();
    let found = tree(&l.files).into_iter().find(|f| f.ends_with("save.dat")).unwrap();
    assert_eq!(fs::read_to_string(l.files.join(found)).unwrap(), "level 9");
}

/// Somebody has deleted the data folder in Finder while something was unfinished.
#[test]
fn hidden_folders_of_bottles_that_are_gone_are_named() {
    let names = || [".back-", ".copy-", ".removed-"].map(|start| format!("{start}{}", BottleId::new()));
    let fill = |files: &Path| {
        let mut made = names().map(|name| files.join("Files").join(name));
        made.iter().for_each(|f| drop(write(f.join("files/a.txt"), "x")));
        made.sort();
        made
    };
    for files_too in [false, true] {
        let s = Service::new();
        s.installed("Fx");
        let folders = fill(&s.layout().files);
        let left = of(&s.app.removal().unwrap().with_files, RemovalKind::LeftFiles);
        assert_eq!(paths(&left), folders);
        assert!(
            left.iter()
                .all(|i| i.names.is_empty() && i.bytes.is_some_and(|b| b > 0))
        );
        assert_eq!(s.app.remove_everything(files_too, None).unwrap(), []);
        assert!(folders.iter().all(|f| f.exists() != files_too));

        // In a folder that the person has chosen, another Mac may still need them.
        let (s, own) = with_own_folders();
        let folders = fill(&own.join("files"));
        let stays = s.app.remove_everything(files_too, None).unwrap();
        assert_eq!(paths(&stays), folders);
        assert!(folders.iter().all(|f| f.exists()));
    }
}
