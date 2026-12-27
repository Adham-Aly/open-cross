//! Files for a program that is there: added, replaced by a newer build, taken out and undone.

use super::{other_work::inspected, *};
use crate::{How, added_files};
use std::time::SystemTime;

/// Every way to add something is one of the person's here.
pub(super) fn request(bench: &Bench, id: BottleId, how: How, file: &Path) -> Request {
    let b = bench.store.load(id).unwrap();
    Request {
        job: JobId::new(),
        what: What::Add {
            files: vec![file.to_owned()],
            program: b.programs[0].id,
            how,
            by: AddedBy::Person,
            wanted: Vec::new(),
        },
        bottle: Some(id),
        visible: false,
    }
}
pub(super) fn add(bench: &Bench, id: BottleId, how: How, file: &Path) -> Result<Installed> {
    bench.install(&request(bench, id, how, file))
}
fn take_out(bench: &Bench, id: BottleId, additions: &[AdditionId]) -> Result<Installed> {
    bench.install(&Request {
        job: JobId::new(),
        what: What::TakeOut {
            additions: additions.to_vec(),
        },
        bottle: Some(id),
        visible: false,
    })
}

/// A folder with a DLL and a file of settings.
pub(super) fn a_mod(bench: &Bench) -> PathBuf {
    let folder = bench.layout().home.join("Downloads/Mod");
    fs::create_dir_all(folder.join("textures")).unwrap();
    fs::write(folder.join("fmod.dll"), dll(Arch::X64)).unwrap();
    fs::write(folder.join("textures/sky.png"), "sky").unwrap();
    folder
}
fn dll(arch: Arch) -> Vec<u8> {
    Pe::new(arch).dll().build()
}

/// One version of a game without an installer. Its folder has the same name every time.
pub(super) fn build(bench: &Bench, version: &str) -> PathBuf {
    let folder = bench.layout().home.join("Downloads").join(version).join("Cave");
    fs::create_dir_all(folder.join("data")).unwrap();
    let program = Pe::new(Arch::X64).imports("engine.dll").build();
    fs::write(folder.join("Cave.exe"), [program, version.into()].concat()).unwrap();
    fs::write(folder.join("engine.dll"), [dll(Arch::X64), version.into()].concat()).unwrap();
    fs::write(folder.join("options.ini"), format!("default {version}")).unwrap();
    fs::write(folder.join("data/level.pak"), format!("level {version}")).unwrap();
    folder
}
pub(super) fn with_game(bench: &Bench) -> BottleFile {
    let id = bench.install(&inspected(&build(bench, "1"))).unwrap().bottle;
    bench.store.load(id).unwrap()
}

const GAME: &str = "drive_c/Programs/Cave";
/// What the tests here look at, for the interruptions.
pub(super) fn files(bench: &Bench, b: &BottleFile) -> Vec<String> {
    let there = b.additions.iter().filter(|a| a.gone_in.is_none());
    let mut all: Vec<String> = there.map(|a| format!("{} {:?}", a.name, a.kind)).collect();
    for folder in [GAME, "drive_c/Program Files/App"] {
        for file in ["options.ini", "data/level.pak", "textures/sky.png"] {
            all.push(fs::read_to_string(bench.tree(b).join(folder).join(file)).unwrap_or_default());
        }
        all.push(format!("{}", bench.tree(b).join(folder).join("fmod.dll").exists()));
    }
    all
}

fn read(bench: &Bench, name: &str) -> Option<String> {
    let bytes = fs::read(bench.tree(&bench.only_bottle()).join(GAME).join(name)).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}
/// The program writes this, a while after the last install.
pub(super) fn save(bench: &Bench, name: &str, text: &str) {
    let path = bench.tree(&bench.only_bottle()).join(GAME).join(name);
    fs::write(&path, text).unwrap();
    let later = SystemTime::now() + Duration::from_secs(100);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(later).unwrap();
}

#[test]
fn a_missing_file_is_added_listed_and_taken_out() {
    let bench = Bench::new();
    let before = with_game(&bench);
    let installed = add(&bench, before.id, How::Files, &a_mod(&bench)).unwrap();
    bench.assert_sound();
    assert_eq!((installed.programs.len(), installed.kept.len()), (0, 0));

    let b = bench.only_bottle();
    assert_eq!(
        (b.live_tree, b.previous_tree, &b.programs),
        (2, Some(1), &before.programs)
    );
    let [a] = b.additions.as_slice() else { panic!("{b:?}") };
    assert_eq!((installed.added.as_slice(), a.name.as_str()), (&[a.id][..], "Mod"));
    assert_eq!(
        (a.kind, a.by, a.program),
        (AdditionKind::Files, AddedBy::Person, Some(b.programs[0].id))
    );
    assert_eq!((a.files, a.size), (2, dll(Arch::X64).len() as u64 + 3));
    assert_eq!(
        (a.tree, a.gone_in, a.dlls.as_slice()),
        (2, None, &["fmod.dll".to_string()][..])
    );
    assert!(a.date > 0);
    let listed = added_files(bench.layout(), &b, a.id).unwrap();
    assert_eq!(
        listed,
        [r"C:\Programs\Cave\fmod.dll", r"C:\Programs\Cave\textures\sky.png"]
    );
    assert_eq!(read(&bench, "textures/sky.png").as_deref(), Some("sky"));
    let untouched = ["programs/cave/fmod.dll", "programs/cave/textures/sky.png"].map(String::from);
    assert_eq!(oc_bottles::as_added(&bench.tree(&b)).unwrap(), untouched.into());

    // The same once more is nothing new, and says so.
    let again = add(&bench, b.id, How::Files, &a_mod(&bench)).unwrap_err();
    assert_eq!((again.code, again.changed_nothing()), (Code::NothingNew, true));
    bench.assert_sound();
    assert_eq!(bench.only_bottle(), b);

    // The person plays, and takes it out again. The game's own files and saves stay.
    save(&bench, "save.dat", "level 9");
    let gone = take_out(&bench, b.id, &installed.added).unwrap();
    bench.assert_sound();
    assert_eq!(gone.programs, []);
    assert_eq!(
        (read(&bench, "fmod.dll"), read(&bench, "textures/sky.png")),
        (None, None)
    );
    assert_eq!(read(&bench, "save.dat").as_deref(), Some("level 9"));
    assert_eq!(bench.only_bottle().additions[0].gone_in, Some(3));
    let again = take_out(&bench, b.id, &installed.added).unwrap_err();
    assert_eq!(again.code, Code::NotFound);

    // Undo brings them back, and what was saved meanwhile stays.
    save(&bench, "save.dat", "level 10");
    bench.undo(b.id).unwrap();
    bench.assert_sound();
    assert_eq!(bench.only_bottle().additions[0].gone_in, None);
    assert_eq!(read(&bench, "textures/sky.png").as_deref(), Some("sky"));
    assert_eq!(read(&bench, "save.dat").as_deref(), Some("level 10"));
}

#[test]
fn undoing_an_addition_takes_only_the_progress_along() {
    let bench = Bench::new();
    let b = with_game(&bench);
    let folder = a_mod(&bench);
    // Newer than the game: only its place in the list tells it from a saved file.
    let later = SystemTime::now() + Duration::from_secs(3);
    fs::File::open(folder.join("textures/sky.png"))
        .unwrap()
        .set_modified(later)
        .unwrap();
    add(&bench, b.id, How::Files, &folder).unwrap();
    save(&bench, "save.dat", "level 9");
    bench.undo(b.id).unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    assert_eq!((b.live_tree, b.additions.len()), (1, 0));
    assert_eq!(
        (read(&bench, "fmod.dll"), read(&bench, "textures/sky.png")),
        (None, None)
    );
    assert_eq!(read(&bench, "save.dat").as_deref(), Some("level 9"));
}

#[test]
fn a_newer_build_keeps_saves_settings_and_additions() {
    let bench = Bench::new();
    let old = with_game(&bench);
    let added = add(&bench, old.id, How::Files, &a_mod(&bench)).unwrap().added;
    let named = |b: &mut BottleFile| {
        b.programs[0].args = vec!["-mine".into()];
        b.programs[0].settings.apple_opengl = true;
        Ok(())
    };
    let old = bench.store.update(old.id, &mut { named }).unwrap();
    save(&bench, "options.ini", "volume 3");
    save(&bench, "save.dat", "level 9");

    let folder = build(&bench, "2");
    let updated = add(&bench, old.id, How::Build, &folder).unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    assert_eq!(
        (updated.programs, &b.programs),
        (vec![old.programs[0].id], &old.programs)
    );
    assert_eq!(updated.kept, [r"C:\Programs\Cave\options.ini"]);
    assert_eq!(b.additions.len(), 2);
    let newer = &b.additions[1];
    assert_eq!(
        (newer.kind, newer.files, &newer.kept),
        (AdditionKind::Build, 3, &updated.kept)
    );
    for (name, text) in [
        ("data/level.pak", "level 2"),
        ("options.ini", "volume 3"),
        ("save.dat", "level 9"),
        ("textures/sky.png", "sky"),
    ] {
        assert_eq!(read(&bench, name).as_deref(), Some(text), "{name}");
    }
    assert!(read(&bench, "Cave.exe").unwrap().ends_with('2'));

    // The next one as well. Only the last build is listed.
    add(&bench, b.id, How::Build, &build(&bench, "3")).unwrap();
    bench.assert_sound();
    assert_eq!(read(&bench, "options.ini").as_deref(), Some("volume 3"));
    assert_eq!(read(&bench, "data/level.pak").as_deref(), Some("level 3"));
    let builds = |b: &BottleFile| {
        let there = b.additions.iter().filter(|a| a.gone_in.is_none());
        there.filter(|a| a.kind == AdditionKind::Build).count()
    };
    assert_eq!(builds(&bench.only_bottle()), 1);

    // An addition can still go, and Undo leads back to the build before.
    take_out(&bench, b.id, &added).unwrap();
    bench.undo(b.id).unwrap();
    bench.assert_sound();
    assert_eq!(read(&bench, "data/level.pak").as_deref(), Some("level 3"));
    assert_eq!(read(&bench, "textures/sky.png").as_deref(), Some("sky"));
}

#[test]
fn a_newer_copy_through_the_window_keeps_the_same() {
    let bench = Bench::new();
    let old = with_game(&bench);
    save(&bench, "options.ini", "volume 3");
    let request = file_request(oc_inspect::inspect(&build(&bench, "2")).unwrap(), Some(old.id));
    let updated = bench.install(&request).unwrap();
    bench.assert_sound();
    assert_eq!(updated.programs, [old.programs[0].id]);
    assert_eq!(read(&bench, "options.ini").as_deref(), Some("volume 3"));
    assert_eq!(read(&bench, "data/level.pak").as_deref(), Some("level 2"));
    bench.undo(old.id).unwrap();
    assert_eq!(read(&bench, "data/level.pak").as_deref(), Some("level 1"));
    assert_eq!(read(&bench, "options.ini").as_deref(), Some("volume 3"));
}

#[test]
fn what_does_not_belong_is_refused_and_changes_nothing() {
    let bench = Bench::new();
    let b = with_game(&bench);
    let downloads = bench.layout().home.join("Downloads");
    let unchanged = || {
        bench.assert_sound();
        assert_eq!(bench.only_bottle(), b);
    };

    let file = downloads.join("fmod.dll");
    fs::write(&file, dll(Arch::X86)).unwrap();
    let e = add(&bench, b.id, How::Files, &file).unwrap_err();
    assert_eq!(e.code, Code::WrongKindOfFile);
    let param = |name: &str| e.params[name].as_str();
    assert_eq!((param("file"), param("is"), param("wants")), ("fmod.dll", "x86", "x64"));
    unchanged();

    // Only a note about something, and nothing of it.
    let notes = downloads.join("Notes");
    fs::create_dir_all(&notes).unwrap();
    fs::write(notes.join("read me.txt"), "hello").unwrap();
    let e = add(&bench, b.id, How::Build, &notes).unwrap_err();
    assert_eq!((e.code, e.params["file"].as_str()), (Code::NothingForIt, "Notes"));
    assert!(e.changed_nothing());
    unchanged();

    // Its own files stay.
    fs::write(downloads.join("engine.dll"), dll(Arch::X64)).unwrap();
    let e = add(&bench, b.id, How::Files, &downloads.join("engine.dll")).unwrap_err();
    assert_eq!((e.code, e.params["file"].as_str()), (Code::KeptItsOwn, "engine.dll"));
    assert!(e.changed_nothing());
    unchanged();

    // Something else than the program lacks.
    fs::write(&file, dll(Arch::X64)).unwrap();
    let mut other = request(&bench, b.id, How::Files, &file);
    if let What::Add { wanted, .. } = &mut other.what {
        *wanted = vec!["steam_api64.dll".into()];
    }
    let e = bench.install(&other).unwrap_err();
    assert_eq!((e.code, e.params["file"].as_str()), (Code::NotInIt, "steam_api64.dll"));
    unchanged();

    // Not while the program runs.
    let lock = bench.store.lock_shared(b.id, Duration::ZERO).unwrap();
    assert_eq!(add(&bench, b.id, How::Files, &file).unwrap_err().code, Code::BottleBusy);
    drop(lock);
    unchanged();
}

#[test]
fn an_archive_is_like_its_folder_wherever_it_was_opened() {
    let bench = Bench::new();
    let b = with_game(&bench);
    let archive = bench.layout().home.join("Downloads/Mod.zip");
    let content = [
        ("Mod/fmod.dll", dll(Arch::X64)),
        ("Mod/textures/sky.png", b"sky".to_vec()),
    ];
    fs::write(&archive, other_work::zip(&content)).unwrap();
    let added = add(&bench, b.id, How::Files, &archive).unwrap().added;
    assert_eq!(read(&bench, "textures/sky.png").as_deref(), Some("sky"));
    take_out(&bench, b.id, &added).unwrap();

    // The app has unpacked it, to ask what it is.
    let mut again = request(&bench, b.id, How::Files, &archive);
    let given = bench.layout().work(again.job).join("given");
    fs::create_dir_all(given.join("Mod/textures")).unwrap();
    for (name, bytes) in content {
        fs::write(given.join(name), bytes).unwrap();
    }
    if let What::Add { files, .. } = &mut again.what {
        *files = vec![given];
    }
    bench.install(&again).unwrap();
    bench.assert_sound();
    assert_eq!(read(&bench, "textures/sky.png").as_deref(), Some("sky"));
}

#[test]
fn an_installer_for_a_program_is_noted() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let extension = Behaviour {
        writes: vec![oc_testkit::behaviour::Write::from(r"C:\Program Files\App\level2.pak")],
        ..Behaviour::default()
    };
    let file = oc_testkit::installer(&bench.download("Level2.exe", &extension), InstallerFamily::Nsis);
    let title = "App: Second Level".into();
    bench
        .install(&file_request(Inspection { title, ..file }, Some(id)))
        .unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    assert_eq!(b.additions.len(), 1);
    assert_eq!(b.additions[0].name, "App: Second Level");
    assert_eq!(b.additions[0].kind, AdditionKind::Installer);
    // Only files go one by one. For an installer there is Undo.
    assert_eq!(
        take_out(&bench, id, &[b.additions[0].id]).unwrap_err().code,
        Code::NotFound
    );
    bench.undo(id).unwrap();
    assert_eq!(bench.only_bottle().additions, []);
}
