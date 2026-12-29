//! Portable programs, archives, discs, components, Steam, undo, and programs that turned out to be installers.

use super::*;
use crate::portable;
use oc_testkit::behaviour::Write;

/// A program that says what it is called, as far as our own reader can tell without version information: by its file name.
pub(super) fn put(folder: &Path, name: &str) {
    write_program(&folder.join(name), &Behaviour::default());
}

/// An NSIS installer that the real inspection recognises.
fn nsis(behaviour: &Behaviour) -> Vec<u8> {
    let mut file = Pe::new(Arch::X86).build();
    file.extend([0, 0, 0, 0, 0xef, 0xbe, 0xad, 0xde]);
    file.extend(b"NullsoftInst");
    file.resize(file.len().next_multiple_of(512), 0);
    file.extend(behaviour.trailer());
    file
}

/// Stored, without compression.
pub(super) fn zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let crc = |bytes: &[u8]| {
        !bytes.iter().fold(!0_u32, |crc, b| {
            (0..8).fold(crc ^ u32::from(*b), |c, _| {
                if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }
            })
        })
    };
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, bytes) in files {
        let at = out.len() as u32;
        let mut common = Vec::new();
        for value in [20_u16, 0x800, 0, 0, 0x21] {
            common.extend(value.to_le_bytes());
        }
        for value in [crc(bytes), bytes.len() as u32, bytes.len() as u32] {
            common.extend(value.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend([0; 2]);
        out.extend(b"PK\x03\x04");
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(bytes);
        list.extend(b"PK\x01\x02\x14\0");
        list.extend(&common);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let (at, size, count) = (out.len() as u32, list.len() as u32, files.len() as u16);
    out.extend(list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([count.to_le_bytes(), count.to_le_bytes()].concat());
    out.extend([size.to_le_bytes(), at.to_le_bytes()].concat());
    out.extend([0; 2]);
    out
}

pub(super) fn inspected(path: &Path) -> Request {
    file_request(oc_inspect::inspect(path).unwrap(), None)
}

#[test]
fn lone_files_and_folders() {
    let bench = Bench::new();
    let downloads = bench.layout().home.join("Downloads");
    put(&downloads, "putty.exe");
    put(&downloads, "unrelated.exe");
    let installed = bench.install(&inspected(&downloads.join("putty.exe"))).unwrap();
    let (b, at) = bench.store.find(installed.programs[0]).unwrap();
    let place = target(&b.programs[at]).to_owned();
    assert!(
        place.starts_with(r"C:\Programs\") && place.ends_with(r"\putty.exe"),
        "{place}"
    );
    let folder = oc_engine::paths::to_mac(&b, bench.layout(), 1, &place).unwrap();
    assert_eq!(fs::read_dir(folder.parent().unwrap()).unwrap().count(), 1);
    assert!(downloads.join("putty.exe").exists());
    let receipt = bench.store.receipt(b.id, installed.programs[0]).unwrap().unwrap();
    assert_eq!((receipt.exit_code, receipt.family), (None, None));

    // A program in a folder of its own takes the folder along; a dropped folder is searched.
    let game = downloads.join("Great Game");
    put(&game, "bin/GreatGame.exe");
    put(&game, "bin/crashhandler.exe");
    fs::write(game.join("data.pak"), "x").unwrap();
    let installed = bench.install(&inspected(&game)).unwrap();
    let (b, at) = bench.store.find(installed.programs[0]).unwrap();
    assert_eq!(target(&b.programs[at]), r"C:\Programs\Great Game\bin\GreatGame.exe");
    assert!(bench.tree(&b).join("drive_c/Programs/Great Game/data.pak").exists());
    bench.assert_sound();

    // Nothing in it.
    fs::create_dir_all(downloads.join("Holiday")).unwrap();
    fs::write(downloads.join("Holiday/a.jpg"), "x").unwrap();
    let i = oc_testkit::inspection(&downloads.join("Holiday"), FileKind::Folder);
    let e = bench.install(&file_request(i, None)).unwrap_err();
    assert_eq!(e.code, Code::NotAWindowsFile);
    bench.assert_sound();
}

#[test]
fn archives() {
    let bench = Bench::new();
    let downloads = bench.layout().home.join("Downloads");
    let program = Pe::new(Arch::X64).build();
    let file = downloads.join("Tool-1.2.zip");
    fs::write(
        &file,
        zip(&[("Tool/tool.exe", program.clone()), ("Tool/read.txt", b"x".to_vec())]),
    )
    .unwrap();
    let installed = bench.install(&inspected(&file)).unwrap();
    let (b, at) = bench.store.find(installed.programs[0]).unwrap();
    assert!(target(&b.programs[at]).ends_with(r"\Tool\tool.exe"));

    // An installer in it runs from the unpacked folder.
    let file = downloads.join("package.zip");
    fs::write(&file, zip(&[("setup/App Setup.exe", nsis(&app()))])).unwrap();
    let installed = bench.install(&inspected(&file)).unwrap();
    let (b, at) = bench.store.find(installed.programs[0]).unwrap();
    assert_eq!(target(&b.programs[at]), r"C:\Program Files\App\App.exe");
    assert!(
        bench.logs().contains(r#"> "D:\setup\App Setup.exe" /S"#),
        "{}",
        bench.logs()
    );

    // Two that could be it.
    let file = downloads.join("both.zip");
    let two = zip(&[("alpha.exe", program.clone()), ("beta.exe", program)]);
    fs::write(&file, two).unwrap();
    assert_eq!(bench.install(&inspected(&file)).unwrap_err().code, Code::Cancelled);
    *bench.sink.answer.lock().unwrap() = Some(Box::new(|all| Ok(all[1..].iter().map(|p| p.path.clone()).collect())));
    let installed = bench.install(&inspected(&file)).unwrap();
    let (b, at) = bench.store.find(installed.programs[0]).unwrap();
    assert!(target(&b.programs[at]).ends_with(r"\beta.exe"));
    bench.assert_sound();
}

#[test]
fn a_disc() {
    let bench = Bench::new();
    let downloads = bench.layout().home.join("Downloads");
    let content = bench.home.path().join("content");
    fs::create_dir_all(&content).unwrap();
    fs::write(content.join("SETUP.EXE"), nsis(&app())).unwrap();
    fs::write(content.join("AUTORUN.INF"), "[autorun]\r\nopen=setup.exe\r\n").unwrap();
    let iso = downloads.join("Game.iso");
    let made = std::process::Command::new("/usr/bin/hdiutil")
        .args(["makehybrid", "-quiet", "-iso", "-joliet", "-o"])
        .args([&iso, &content])
        .status()
        .unwrap();
    assert!(made.success());
    let installed = bench.install(&inspected(&iso)).unwrap();
    assert_eq!(installed.programs.len(), 1);
    assert_eq!(
        target(&bench.only_bottle().programs[0]),
        r"C:\Program Files\App\App.exe"
    );
    bench.assert_sound();
    assert!(iso.exists());

    // A disc that a killed app left mounted.
    let job = JobId::new();
    let work = bench.layout().work(job);
    fs::create_dir_all(&work).unwrap();
    std::mem::forget(oc_archive::mount(&iso, &work.join("disc")).unwrap());
    assert!(work.join("disc").read_dir().unwrap().count() > 0);
    bench.recover();
    bench.assert_sound();
}

#[test]
fn components() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let request = |bottle| Request {
        job: JobId::new(),
        what: What::Runtime {
            id: "vc2022".into(),
            by: AddedBy::Person,
        },
        bottle,
        visible: false,
    };
    // Not downloaded: nothing has changed.
    let e = bench.install(&request(Some(id))).unwrap_err();
    assert_eq!(e.code, Code::DownloadFailed);
    assert_eq!(bench.only_bottle().live_tree, 1);

    let steps = oc_help::runtime("vc2022").unwrap().steps;
    let serve = |exit| {
        for step in &steps {
            let mut file = Pe::new(Arch::X86).build();
            file.extend(Behaviour::exits(exit).trailer());
            bench.fetcher.serve(&step.file.file_name, file);
        }
    };
    serve(5);
    let e = bench.install(&request(Some(id))).unwrap_err();
    assert_eq!((e.code, e.params["exit"].as_str()), (Code::InstallerFailed, "5"));
    assert_eq!(bench.only_bottle().live_tree, 1);

    // A newer one is there already: fine.
    serve(1638);
    let installed = bench.install(&request(Some(id))).unwrap();
    assert_eq!(installed.programs, []);
    let b = bench.only_bottle();
    assert_eq!((b.live_tree, b.runtimes.get("vc2022")), (2, Some(&2)));
    bench.assert_sound();
    assert_eq!(bench.install(&request(None)).unwrap_err().code, Code::Internal);

    // Undo takes it away again, and it is no longer something that was tried.
    let tried = |b: &mut BottleFile| {
        b.programs[0].fixes = vec![FixId::AddRuntime, FixId::UseDirect3d11];
        Ok(())
    };
    bench.store.update(id, &mut { tried }).unwrap();
    bench.undo(id).unwrap();
    let b = bench.only_bottle();
    assert!(b.runtimes.is_empty());
    assert_eq!(b.programs[0].fixes, [FixId::UseDirect3d11]);
    bench.assert_sound();
}

#[test]
fn a_component_that_a_program_cannot_do_without_comes_by_itself() {
    let runs = |present: &str| {
        let bench = Bench::new();
        let folder = bench.layout().home.join("Downloads/Old");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("old.exe"), Pe::new(Arch::X86).imports("mfc90u.dll").build()).unwrap();
        for step in oc_help::runtime("vc2008").unwrap().steps {
            bench.fetcher.serve(&step.file.file_name, Pe::new(Arch::X86).build());
        }
        match present {
            "beside" => fs::write(folder.join("MFC90U.DLL"), Pe::new(Arch::X86).dll().build()).unwrap(),
            // The engine's own stand-in is enough.
            "stand-in" => {
                let template = bench.layout().template(&oc_testkit::engine_id());
                let file = template.join("drive_c/windows/syswow64/mfc90u.dll");
                fs::write(file, Pe::new(Arch::X86).dll().builtin().build()).unwrap();
            }
            // Where an installer of the program itself has put it.
            "side by side" => {
                let template = bench.layout().template(&oc_testkit::engine_id());
                let package = "x86_microsoft.vc90.mfc_1fc8b3b9a1e18e3b_9.0.21022.8_none_deadbeef";
                let folder = template.join("drive_c/windows/winsxs").join(package);
                fs::create_dir_all(&folder).unwrap();
                fs::write(folder.join("mfc90u.dll"), Pe::new(Arch::X86).dll().build()).unwrap();
            }
            "offline" => {
                bench.fetcher.fail_next(Code::DownloadFailed);
            }
            _ => {}
        }
        let mut request = inspected(&folder.join("old.exe"));
        if let What::File(i) = &mut request.what {
            i.title = "Old".into();
        }
        let installed = bench.install(&request).unwrap();
        assert_eq!(installed.programs.len(), 1);
        bench.assert_sound();
        bench.only_bottle().runtimes.contains_key("vc2008")
    };
    assert!(runs("nowhere"));
    assert!(!runs("beside"));
    assert!(!runs("stand-in"));
    assert!(!runs("side by side"));
    // The program is there all the same.
    assert!(!runs("offline"));
}

#[test]
fn the_dotnet_of_a_program_comes_by_itself() {
    let runs = |config: Option<&str>, present: Option<&str>| {
        let bench = Bench::new();
        let folder = bench.layout().home.join("Downloads/New");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("New.exe"), Pe::new(Arch::X64).build()).unwrap();
        if let Some(config) = config {
            fs::write(folder.join("New.runtimeconfig.json"), config).unwrap();
        }
        let shared = "drive_c/Program Files/dotnet/x64/shared/Microsoft.NETCore.App";
        if let Some(version) = present {
            let template = bench.layout().template(&oc_testkit::engine_id());
            fs::create_dir_all(template.join(shared).join(version)).unwrap();
        }
        for step in oc_help::runtime("dotnet8-x64").unwrap().steps {
            let mut file = Pe::new(Arch::X86).build();
            // Some components unpack themselves here first.
            let behaviour = Behaviour {
                writes: vec![Write::from(r"C:\opencross\unpacked\setup.exe")],
                ..Behaviour::default()
            };
            file.extend(behaviour.trailer());
            bench.fetcher.serve(&step.file.file_name, file);
        }
        let installed = bench.install(&inspected(&folder.join("New.exe"))).unwrap();
        assert_eq!(installed.programs.len(), 1);
        bench.assert_sound();
        let b = bench.only_bottle();
        assert!(!bench.tree(&b).join("drive_c/opencross/unpacked").exists());
        b.runtimes.contains_key("dotnet8-x64")
    };
    let config = r#"{"runtimeOptions":{"framework":{"name":"Microsoft.NETCore.App","version":"8.0.0"}}}"#;
    assert!(runs(Some(config), None));
    assert!(runs(Some(config), Some("6.0.1")));
    assert!(!runs(Some(config), Some("8.0.1")));
    assert!(!runs(None, None));
    assert!(!runs(Some("not a settings file"), None));
}

#[test]
fn steam() {
    let bench = Bench::new();
    let setup = Behaviour {
        writes: vec![Write::from(r"G:\Steam 2\steam.exe")],
        shortcut: vec![shortcut(DESKTOP, "Steam", r"G:\Steam 2\steam.exe")],
        ..Behaviour::default()
    };
    let file = bench.home.path().join("SteamSetup.exe");
    fs::write(&file, nsis(&setup)).unwrap();
    let request = |local: Option<&Path>, bottle| Request {
        job: JobId::new(),
        what: What::Steam {
            local: local.map(Path::to_owned),
        },
        bottle,
        visible: false,
    };
    fs::write(bench.home.path().join("other.exe"), Pe::new(Arch::X64).build()).unwrap();
    let wrong = request(Some(&bench.home.path().join("other.exe")), None);
    assert_eq!(bench.install(&wrong).unwrap_err().code, Code::HashMismatch);

    let games = bench.layout().steam.clone();
    // One that the person had before is not ours, and stays as it is.
    let theirs = games.join("Steam/steamapps/common/Game/game.exe");
    fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    fs::write(&theirs, "x").unwrap();
    let installed = bench.install(&request(Some(&file), None)).unwrap();
    let b = bench.only_bottle();
    assert_eq!(
        (b.kind, b.name.as_str(), b.id),
        (BottleKind::Steam, "Steam", installed.bottle)
    );
    assert_eq!(target(&b.programs[0]), r"G:\Steam 2\steam.exe");
    assert!(
        bench.logs().contains("SteamSetup.exe\" /S /D=G:\\Steam 2\n"),
        "{}",
        bench.logs()
    );
    bench.assert_sound();

    let game = games.join("Steam 2/steamapps/common/Game/game.exe");
    fs::create_dir_all(game.parent().unwrap()).unwrap();
    fs::write(&game, "x").unwrap();
    // Again: the same bottle and folder, and the games stay.
    bench.fetcher.serve(&oc_steam::installer().file_name, nsis(&setup));
    let again = bench.install(&request(None, None)).unwrap();
    assert_eq!(again, installed);
    assert_eq!(bench.only_bottle().live_tree, 2);
    assert!(game.exists() && theirs.exists());
    assert_eq!(fs::read_dir(&games).unwrap().count(), 2);
    bench.assert_sound();

    // The disk with the games is not connected. Nothing on it is part of what is undone.
    let away = bench.home.path().join("away");
    fs::rename(&games, &away).unwrap();
    bench.undo(b.id).unwrap();
    fs::rename(&away, &games).unwrap();
    assert_eq!(bench.only_bottle(), b);
    bench.assert_sound();
}

#[test]
fn a_previous_tree_that_somebody_deleted_is_not_offered() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    for by_undo in [true, false] {
        bench.install_app(&app(), Some(id)).unwrap();
        let before = bench.only_bottle();
        fs::remove_dir_all(bench.layout().tree(id, before.previous_tree.unwrap())).unwrap();
        if by_undo {
            assert_eq!(bench.undo(id).unwrap_err().code, Code::SettingRefused);
        } else {
            assert_eq!(bench.recover(), []);
        }
        let expected = BottleFile {
            previous_tree: None,
            ..before
        };
        assert_eq!(bench.only_bottle(), expected);
        bench.assert_sound();
    }
}

#[test]
fn undo() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    assert_eq!(bench.undo(id).unwrap_err().code, Code::SettingRefused);
    let first = bench.only_bottle();
    assert!(first.high_resolution, "a new program starts with it");

    // The update moves the program and brings another one.
    let update = Behaviour {
        writes: vec![
            Write::from(r"C:\Program Files\App 2\App.exe"),
            Write::from(r"C:\Program Files\App 2\Extra.exe"),
        ],
        shortcut: vec![
            shortcut(DESKTOP, "App", r"C:\Program Files\App 2\App.exe"),
            shortcut(START_MENU, "Extra", r"C:\Program Files\App 2\Extra.exe"),
        ],
        ..Behaviour::default()
    };
    // The installer removes the old version, as many do.
    let old = bench.tree(&first).join("drive_c/Program Files/App");
    let kept = bench.home.path().join("kept");
    fs::rename(&old, &kept).unwrap();
    let installed = bench.install_app(&update, Some(id)).unwrap();
    fs::rename(&kept, &old).unwrap();
    assert_eq!(installed.programs[0], first.programs[0].id);
    assert_eq!(bench.only_bottle().programs.len(), 2);
    bench
        .store
        .update(id, &mut |b| {
            b.high_resolution = false;
            b.programs[0].settings.apple_opengl = true;
            Ok(())
        })
        .unwrap();

    bench.undo(id).unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    assert_eq!((b.live_tree, b.previous_tree, b.programs.len()), (1, None, 1));
    assert_eq!(
        (b.programs[0].id, target(&b.programs[0])),
        (first.programs[0].id, target(&first.programs[0]))
    );
    assert!(!b.high_resolution && b.programs[0].settings.apple_opengl);
    assert!(bench.store.receipt(id, installed.programs[1]).unwrap().is_none());
    assert_eq!(bench.undo(id).unwrap_err().code, Code::SettingRefused);

    // Not while it runs.
    bench.install_app(&app(), Some(id)).unwrap();
    let b = bench.only_bottle();
    assert_eq!(b.live_tree, 2);
    let lock = bench.store.lock_shared(id, Duration::ZERO).unwrap();
    assert_eq!(bench.undo(id).unwrap_err().code, Code::BottleBusy);
    drop(lock);
    bench.undo(id).unwrap();
    bench.assert_sound();
}

#[test]
fn undo_interrupted() {
    use crate::fault::testing::{Fault, passed, plan};
    let mut bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let mut both = Behaviour::installs("More", Behaviour::default());
    both.shortcut.extend(app().shortcut);
    bench.install_app(&both, Some(id)).unwrap();
    let saved = bench.save();
    for nth in 1.. {
        bench.restore(&saved);
        plan(Some((nth, Fault::Kill)));
        let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| bench.undo(id)));
        let changes = passed();
        plan(None);
        if changes < nth {
            died.unwrap().unwrap();
            assert!(nth > 5);
            return;
        }
        assert!(died.is_err());
        assert_eq!(bench.recover(), []);
        // What the app does at every start.
        let b = bench.only_bottle();
        bench.context().write_rules(&b).unwrap();
        for p in &b.programs {
            bench.host.build_launcher(bench.layout(), &b, p).unwrap();
        }
        bench.assert_sound();
        assert!([1, 2].contains(&b.live_tree));
        let receipt = bench.store.receipt(id, b.programs[0].id).unwrap().unwrap();
        assert_eq!(receipt.tree, b.live_tree);
    }
}

#[test]
fn a_program_that_was_an_installer() {
    let bench = Bench::new();
    let downloads = bench.layout().home.join("Downloads");
    put(&downloads, "strange.exe");
    let opened = bench.install(&inspected(&downloads.join("strange.exe"))).unwrap();
    let adopt = || portable::adopt(&bench.context(), opened.bottle);
    assert_eq!(adopt().unwrap(), []);

    // Its first session leaves a program behind.
    let b = bench.only_bottle();
    let tree = bench.tree(&b);
    write_program(&tree.join("drive_c/Program Files/Real/Real.exe"), &Behaviour::default());
    let link = oc_testkit::lnk::build(&shortcut(DESKTOP, "Real", r"C:\Program Files\Real\Real.exe"));
    fs::write(tree.join("drive_c/users/Public/Desktop/Real.lnk"), link).unwrap();

    let lock = bench.store.lock_shared(b.id, Duration::ZERO).unwrap();
    assert_eq!(adopt().unwrap_err().code, Code::BottleBusy);
    drop(lock);
    let new = adopt().unwrap();
    let b = bench.only_bottle();
    let shown: Vec<_> = b.programs.iter().filter(|p| p.shown).map(|p| p.id).collect();
    assert_eq!((b.programs.len(), shown), (2, new));
    bench.assert_sound();
    assert_eq!(adopt().unwrap(), []);
}

/// What GOG's installers leave beside a game for DOS: an emulator starts it.
fn dos_game(folder: &Path, arguments: &str) {
    put(folder, "DOSBOX/dosbox.exe");
    fs::write(folder.join("dosbox.conf"), "x").unwrap();
    let arguments = arguments.replace('"', "\\\"");
    let note = format!(
        r#"{{"name": "Old Game", "playTasks": [{{"isPrimary": true, "path": "DOSBOX/dosbox.exe", "workingDir": ".", "arguments": "{arguments}"}}]}}"#
    );
    fs::write(folder.join("goggame-1.info"), note).unwrap();
}

#[test]
fn a_note_beside_a_game_says_how_it_starts() {
    let bench = Bench::new();
    let game = bench.layout().home.join("Downloads/Old Game");
    dos_game(&game, r#"-conf "dosbox.conf" -exit"#);
    let installed = bench.install(&inspected(&game)).unwrap();
    let (b, at) = bench.store.find(installed.programs[0]).unwrap();
    let p = &b.programs[at];
    assert_eq!(target(p), r"C:\Programs\Old Game\DOSBOX\dosbox.exe");
    assert_eq!(p.args, ["-conf", "dosbox.conf", "-exit"]);
    assert_eq!(p.work_dir, r"C:\Programs\Old Game");

    // A newer copy starts as its own note says.
    let again = |arguments: &str| {
        dos_game(&game, arguments);
        let request = file_request(oc_inspect::inspect(&game).unwrap(), Some(b.id));
        assert_eq!(bench.install(&request).unwrap().programs, installed.programs);
        bench.store.load(b.id).unwrap().programs[at].args.clone()
    };
    assert_eq!(again("-new"), ["-new"]);
    // But arguments that the person has set stay.
    let own = &mut |b: &mut BottleFile| {
        b.programs[at].args = vec!["-mine".into()];
        Ok(())
    };
    bench.store.update(b.id, own).unwrap();
    assert_eq!(again("-newer"), ["-mine"]);
    bench.assert_sound();
}

#[test]
fn a_batch_file_that_starts_the_program_of_a_folder() {
    let bench = Bench::new();
    let folder = bench.layout().home.join("Downloads/Valley");
    put(&folder, "bin/browser_x64.exe");
    fs::write(folder.join("valley.bat"), "@bin\\browser_x64.exe -config a.xml\r\n").unwrap();
    let installed = bench.install(&inspected(&folder)).unwrap();
    let (b, at) = bench.store.find(installed.programs[0]).unwrap();
    assert_eq!(target(&b.programs[at]), r"C:\Programs\Valley\valley.bat");
    assert_eq!(b.programs[at].class, ProgramClass::App);
    bench.assert_sound();
}

#[test]
fn a_game_whose_engine_is_in_a_library() {
    let bench = Bench::new();
    let folder = bench.layout().home.join("Downloads/Cool Game");
    let program = Pe::new(Arch::X64).imports("engine.dll").build();
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("CoolGame.exe"), program).unwrap();
    let engine = Pe::new(Arch::X64).dll().imports("d3d11.dll").build();
    fs::write(folder.join("engine.dll"), engine).unwrap();
    let installed = bench.install(&inspected(&folder)).unwrap();
    let (b, at) = bench.store.find(installed.programs[0]).unwrap();
    assert_eq!(b.programs[at].class, ProgramClass::Game);
    bench.assert_sound();
}

#[test]
fn a_folder_on_the_same_disk_needs_no_second_place() {
    let bench = Bench::new();
    let game = bench.layout().home.join("Downloads/Big Game");
    put(&game, "BigGame.exe");
    let mut i = oc_inspect::inspect(&game).unwrap();
    // More than any Mac has.
    i.size = 1 << 60;
    bench.install(&file_request(i, None)).unwrap();
    bench.assert_sound();
}
