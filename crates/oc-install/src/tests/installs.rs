//! What can become of an installer: what it leaves behind, and what its exit code means.

use super::*;
use crate::discovery::Place;
use oc_testkit::behaviour::{RegistryValue, Spawn, TextOrNumber, Write};
use std::thread;

#[test]
fn a_silent_install_into_a_new_bottle() {
    let bench = Bench::new();
    let program = Behaviour {
        writes: vec![Write::from(r"C:\Program Files\App\Uninstall.exe")],
        shortcut: vec![
            shortcut(START_MENU, r"App\Uninstall App", r"C:\Program Files\App\Uninstall.exe"),
            shortcut(START_MENU, r"App\App", r"C:\Program Files\App\App.exe"),
            shortcut(START_MENU, r"App\App Tool", r"C:\Program Files\App\App.exe"),
            shortcut(START_MENU, r"App\Command Line", r"C:\windows\system32\cmd.exe"),
        ],
        ..app()
    };
    let mut program = program;
    program.writes.extend(app().writes);
    program.shortcut.extend(app().shortcut);
    program.shortcut[2].args = "--tool".into();
    let request = bench.request(&program, None);
    let installed = bench.install(&request).unwrap();
    bench.assert_sound();

    let b = bench.only_bottle();
    assert_eq!((b.live_tree, b.previous_tree), (1, None));
    assert_eq!((b.name.as_str(), b.files_folder.as_str()), ("App", "App"));
    let shown: Vec<_> = b.programs.iter().map(|p| (p.name.as_str(), p.shown)).collect();
    assert_eq!(shown, [("App", true), ("App Tool", false)]);
    assert_eq!(target(&b.programs[0]), r"C:\Program Files\App\App.exe");
    assert_eq!(b.programs[1].args, ["--tool"]);
    let ids: Vec<_> = b.programs.iter().map(|p| p.id).collect();
    assert_eq!(
        installed,
        Installed {
            bottle: b.id,
            programs: ids.clone(),
            note: None,
            launch: None,
            added: Vec::new(),
            kept: Vec::new(),
            failed: Vec::new(),
        }
    );
    let receipt = bench.store.receipt(b.id, ids[0]).unwrap().unwrap();
    assert_eq!((receipt.exit_code, receipt.tree, receipt.silent), (Some(0), 1, true));
    assert_eq!(
        (receipt.source_name.as_str(), receipt.source_sha256.len()),
        ("App.exe", 64)
    );
    assert_eq!(receipt.uninstall_command, r#""C:\Program Files\App\uninstall.exe""#);
    let states = [
        JobState::Planned,
        JobState::Copying,
        JobState::Installing,
        JobState::Installed,
        JobState::Committed,
        JobState::Finished,
    ];
    assert_eq!(*bench.sink.states.lock().unwrap(), states);
    assert!(bench.logs().contains(r#"> "D:\App.exe" /S"#), "{}", bench.logs());
}

#[test]
fn only_inno_setup_is_told_that_windows_is_x64() {
    use InstallerFamily::{Burn, Inno, Nsis};
    for (family, visible) in [(Inno, false), (Inno, true), (Nsis, false), (Burn, false)] {
        let bench = Bench::new();
        let file = bench.download("App.exe", &app());
        let request = Request {
            visible,
            ..file_request(oc_testkit::installer(&file, family), None)
        };
        bench.install(&request).unwrap();
        let told = bench.logs().contains("told that Windows is x64");
        assert_eq!(told, family == Inno, "{family:?}");
    }
}

#[test]
fn a_shortcut_to_a_batch_file() {
    let batch = r"C:\Program Files\App\app.bat";
    let program = Behaviour {
        writes: vec![
            Write::from(batch),
            Write::from(r"C:\Program Files\App\bin\Renderer.exe"),
            Write::from(r"C:\Program Files\App\bin\Launcher.exe"),
        ],
        shortcut: vec![shortcut(START_MENU, "App 1.0", batch)],
        ..Behaviour::default()
    };
    let bench = Bench::new();
    bench.install(&bench.request(&program, None)).unwrap();
    bench.assert_sound();
    let old = bench.only_bottle();
    let [entry] = old.programs.as_slice() else {
        panic!("{:?}", old.programs);
    };
    // The file names no program, so it is a script.
    assert_eq!((target(entry), entry.class), (batch, ProgramClass::Console));
    assert!(entry.shown);

    // A new version keeps the ID.
    bench.install(&bench.request(&program, Some(old.id))).unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    assert_eq!((b.live_tree, b.programs.len()), (2, 1));
    assert_eq!(b.programs[0].id, entry.id);

    // It starts a program: that one decides.
    let folder = bench.tree(&b).join("drive_c/Program Files/App");
    let text = "@echo off\r\ncd %~dp0/bin\r\nstart LAUNCHER.exe -config x.xml\r\n";
    fs::write(folder.join("app.bat"), text).unwrap();
    fs::write(
        folder.join("bin/Launcher.exe"),
        Pe::new(Arch::X86).imports("d3d9.dll").build(),
    )
    .unwrap();
    let cx = bench.context();
    let found = Place::new(&cx, &b, b.live_tree, None, "App").announced();
    let [found] = found.as_slice() else {
        panic!("{found:?}");
    };
    let launcher = r"C:\Program Files\App\bin\Launcher.exe";
    assert_eq!((found.target.as_str(), found.exe.as_str()), (batch, launcher));
    assert_eq!((found.arch, found.class), (Arch::X86, ProgramClass::Game));
    assert_eq!(found.icon, Some((launcher.into(), 0)));
}

#[test]
fn the_source_folder_is_shown_only_when_it_belongs_to_the_installer() {
    // It starts a second file beside it, by itself or not at all.
    let starts_other = Behaviour {
        spawn: vec![Spawn {
            path: Some(r"D:\other.exe".into()),
            ..Spawn::default()
        }],
        ..Behaviour::default()
    };
    for (folder, travels, works) in [
        ("Downloads/App", false, true),
        ("Downloads", false, false),
        ("Downloads", true, true),
    ] {
        let bench = Bench::new();
        let folder = bench.layout().home.join(folder);
        write_program(&folder.join("setup.exe"), &starts_other);
        write_program(&folder.join("other.exe"), &app());
        let mut i = oc_testkit::installer(&folder.join("setup.exe"), InstallerFamily::Nsis);
        i.title = "App".into();
        if travels {
            i.companions = vec![folder.join("other.exe")];
        }
        let before = snapshot(&folder);
        let result = bench.install(&file_request(i, None));
        assert_eq!(result.is_ok(), works, "{result:?} {}", bench.logs());
        assert_eq!(snapshot(&folder), before);
        bench.assert_sound();
    }
}

#[test]
fn launch_now() {
    let bench = Bench::new();
    let mut setup = Behaviour::installs("App", Behaviour::hangs());
    setup.spawn = vec![Spawn {
        path: Some(r"C:\Program Files\App\App.exe".into()),
        ..Spawn::default()
    }];
    let installed = bench.install_app(&setup, None).unwrap();
    bench.assert_sound();
    assert_eq!(installed.launch, Some(installed.programs[0]));
    assert_eq!(installed.note, None);
    let end = "\nended: exit code 0, it had started C:\\Program Files\\App\\App.exe\n";
    assert!(bench.logs().contains(end), "{}", bench.logs());

    // Without a program it is only the code.
    bench.install_app(&Behaviour::exits(5), None).unwrap_err();
    assert!(bench.logs().contains("\nended: exit code 5\n"), "{}", bench.logs());
}

#[test]
fn launch_now_through_the_desktop() {
    // To give up an administrator's rights, installers ask the desktop to start the program, and end before it has.
    let explorer = r"C:\windows\system32\explorer.exe";
    let desktop = Behaviour {
        sleep_ms: 1_500,
        spawn: vec![Spawn {
            path: Some(r"C:\Program Files\App\App.exe".into()),
            ..Spawn::default()
        }],
        ..Behaviour::default()
    };
    let mut setup = Behaviour::installs("App", Behaviour::hangs());
    setup.writes.push(Write::Program {
        path: explorer.into(),
        program: Box::new(desktop),
    });
    setup.spawn = vec![Spawn {
        path: Some(explorer.into()),
        ..Spawn::default()
    }];
    let bench = Bench::new();
    let mut request = bench.request(&setup, None);
    request.visible = true;
    let installed = bench.install(&request).unwrap();
    bench.assert_sound();
    assert_eq!(installed.launch, Some(installed.programs[0]), "{}", bench.logs());
}

#[test]
fn a_quiet_installer() {
    let bench = Bench::new();
    bench.host.step_ms.store(20_000, SeqCst);
    *bench.sink.stop_when_quiet.lock().unwrap() = Some(bench.cancel.clone());
    let e = bench.install_app(&Behaviour::hangs(), None).unwrap_err();
    assert_eq!(e.code, Code::Cancelled);
    assert_eq!(*bench.sink.quiet.lock().unwrap(), [10]);
    assert!(bench.bottles().is_empty());
    bench.assert_sound();

    // A visible one waits for the person, so nothing is said.
    let bench = Bench::new();
    bench.host.step_ms.store(20_000, SeqCst);
    let mut request = bench.request(&Behaviour { sleep_ms: 500, ..app() }, None);
    request.visible = true;
    bench.install(&request).unwrap();
    assert!(bench.sink.quiet.lock().unwrap().is_empty());
    assert!(bench.logs().contains("> \"D:\\App.exe\"\n"), "{}", bench.logs());
}

#[test]
fn a_failure_puts_everything_back() {
    let bench = Bench::new();
    fs::create_dir_all(bench.layout().program_files("")).unwrap();
    let before = snapshot(&bench.layout().files);
    let writes = vec![Write::from(r"C:\Program Files\App\readme.txt")];
    let e = bench
        .install_app(
            &Behaviour {
                writes,
                ..Behaviour::exits(0x8007_0005)
            },
            None,
        )
        .unwrap_err();
    assert_eq!(e.code, Code::InstallerFailed);
    assert_eq!(
        (e.params["exit"].as_str(), e.params["name"].as_str()),
        ("0x80070005", "App")
    );
    assert!(bench.bottles().is_empty());
    assert_eq!(snapshot(&bench.layout().files), before);
    bench.assert_sound();

    // The same in a bottle that has something already.
    let old = bench.install_app(&app(), None).unwrap().bottle;
    let before = snapshot(&bench.layout().bottle(old));
    let mut changes = app();
    changes.exit = 5;
    let e = bench.install_app(&changes, Some(old)).unwrap_err();
    assert_eq!((e.code, e.params["exit"].as_str()), (Code::InstallerFailed, "5"));
    assert_eq!(snapshot(&bench.layout().bottle(old)), before);
    bench.assert_sound();
}

#[test]
fn an_error_with_a_program_is_kept_with_a_note() {
    let bench = Bench::new();
    let installed = bench.install_app(&Behaviour { exit: 5, ..app() }, None).unwrap();
    assert_eq!(installed.note, Some(Code::InstallerFailed));
    // Without shortcut or entry, a program folder is enough.
    let bare = Behaviour {
        writes: vec![Write::from(r"C:\Program Files\Other\Other.exe")],
        ..Behaviour::exits(1638)
    };
    let installed = bench.install_app(&bare, None).unwrap();
    assert_eq!(installed.note, None);
    let (b, at) = bench.store.find(installed.programs[0]).unwrap();
    assert_eq!(target(&b.programs[at]), r"C:\Program Files\Other\Other.exe");
    bench.assert_sound();
}

#[test]
fn nothing_installed() {
    let bench = Bench::new();
    let e = bench.install_app(&Behaviour::default(), None).unwrap_err();
    assert_eq!(e.code, Code::NothingInstalled);
    assert!(bench.sink.asked.lock().unwrap().is_empty());
    bench.assert_sound();

    // Several programs and no hint: the person decides.
    let two = Behaviour {
        writes: vec![Write::from(r"C:\One\one.exe"), Write::from(r"C:\Two\two.exe")],
        ..Behaviour::default()
    };
    let e = bench.install_app(&two, None).unwrap_err();
    assert_eq!(e.code, Code::Cancelled);
    assert!(bench.bottles().is_empty());
    bench.assert_sound();

    *bench.sink.answer.lock().unwrap() = Some(Box::new(|all| {
        let all = all.iter().map(|p| p.path.clone());
        Ok(all.filter(|f| f.ends_with("two.exe")).collect())
    }));
    bench.install_app(&two, None).unwrap();
    assert_eq!(bench.sink.asked.lock().unwrap()[1].len(), 2);
    assert_eq!(target(&bench.only_bottle().programs[0]), r"C:\Two\two.exe");
    bench.assert_sound();

    // An answer that was not offered is no answer.
    *bench.sink.answer.lock().unwrap() = Some(Box::new(|_| Ok(vec!["/etc/passwd".into()])));
    assert_eq!(bench.install_app(&two, None).unwrap_err().code, Code::Cancelled);
}

#[test]
fn an_update_keeps_what_the_person_has() {
    let bench = Bench::new();
    let first = bench.install_app(&app(), None).unwrap();
    bench
        .store
        .update(first.bottle, &mut |b| {
            b.programs[0].name = "Mine".into();
            let p = &mut b.programs[0];
            p.settings.old_program_mode = true;
            p.fixes = vec![FixId::OldProgramMode];
            Ok(())
        })
        .unwrap();

    // Nothing new appears.
    let second = bench.install_app(&app(), Some(first.bottle)).unwrap();
    assert_eq!(second.programs, first.programs);
    let b = bench.only_bottle();
    assert_eq!((b.live_tree, b.previous_tree), (2, Some(1)));

    // The program moves, and the person renames it while that happens.
    let moves = Behaviour {
        sleep_ms: 300,
        writes: vec![Write::from(r"C:\Program Files\App 2\App.exe")],
        shortcut: vec![shortcut(DESKTOP, "App 2.0", r"C:\Program Files\App 2\App.exe")],
        ..Behaviour::default()
    };
    let old = bench.tree(&b).join("drive_c/Program Files/App");
    fs::remove_dir_all(old).unwrap();
    let id = first.programs[0];
    thread::scope(|scope| {
        let update = scope.spawn(|| bench.install_app(&moves, Some(first.bottle)));
        bench.engine.wait_for(&bench.layout().tree(b.id, 3), "App.exe");
        bench
            .store
            .update(first.bottle, &mut |b| {
                b.programs[0].name = "Renamed".into();
                Ok(())
            })
            .unwrap();
        assert_eq!(update.join().unwrap().unwrap().programs, [id]);
    });
    let b = bench.only_bottle();
    assert_eq!((b.live_tree, b.previous_tree, b.programs.len()), (3, Some(2), 1));
    let p = &b.programs[0];
    assert_eq!(
        (p.id, p.name.as_str(), target(p)),
        (id, "Renamed", r"C:\Program Files\App 2\App.exe")
    );
    assert!(p.settings.old_program_mode);
    assert_eq!(p.fixes, [FixId::OldProgramMode]);
}

#[test]
fn drivers() {
    let bench = Bench::new();
    let driver = |more: Behaviour| Behaviour {
        registry: vec![RegistryValue {
            key: r"HKLM\System\CurrentControlSet\Services\fxdriver".into(),
            name: "Type".into(),
            value: TextOrNumber::Number(1),
        }],
        ..more
    };
    let e = bench.install_app(&driver(Behaviour::default()), None).unwrap_err();
    assert_eq!(e.code, Code::NeedsDriver);
    let installed = bench.install_app(&driver(app()), None).unwrap();
    assert_eq!(installed.note, Some(Code::NeedsDriver));
    bench.assert_sound();
}

#[test]
fn cancelling() {
    // In the installer, also when it had put something there.
    let bench = Bench::new();
    for code in [1602, 1223] {
        let e = bench.install_app(&Behaviour { exit: code, ..app() }, None).unwrap_err();
        assert_eq!(e.code, Code::InstallerCancelled);
    }
    let mut request = bench.request(&Behaviour::exits(1), None);
    request.visible = true;
    assert_eq!(bench.install(&request).unwrap_err().code, Code::InstallerCancelled);

    // In our window, while it runs and has a child.
    let mut busy = Behaviour::hangs();
    busy.writes = app().writes;
    busy.spawn = vec![Spawn {
        at_start: true,
        behaviour: Some(Behaviour::hangs()),
        ..Spawn::default()
    }];
    thread::scope(|scope| {
        let job = scope.spawn(|| bench.install_app(&busy, None));
        oc_testkit::wait_until("the installer", Duration::from_secs(10), || {
            let ids = bench.store.ids().unwrap();
            ids.iter()
                .any(|id| !bench.engine.running(&bench.layout().tree(*id, 1)).is_empty())
        });
        bench.cancel.cancel();
        assert_eq!(job.join().unwrap().unwrap_err().code, Code::Cancelled);
    });
    assert!(bench.bottles().is_empty());
    bench.assert_sound();
    // Before anything.
    assert_eq!(bench.install_app(&app(), None).unwrap_err().code, Code::Cancelled);
    bench.assert_sound();
}

#[test]
fn a_restart_of_windows() {
    for code in [3010, 1641] {
        let bench = Bench::new();
        let installed = bench.install_app(&Behaviour { exit: code, ..app() }, None).unwrap();
        assert_eq!(installed.note, None);
        let restarts = bench.engine.calls();
        let restarts = restarts
            .iter()
            .filter(|c| c.operation == oc_testkit::Operation::Run && c.command == ["wineboot", "-r"]);
        assert_eq!(restarts.count(), 1);
        bench.assert_sound();
    }
}

#[test]
fn a_running_program_is_not_disturbed() {
    let bench = Bench::new();
    let first = bench.install_app(&app(), None).unwrap();
    let lock = bench.store.lock_shared(first.bottle, Duration::ZERO).unwrap();
    let before = snapshot(&bench.layout().bottle(first.bottle));
    let e = bench.install_app(&app(), Some(first.bottle)).unwrap_err();
    assert_eq!((e.code, e.params["name"].as_str()), (Code::BottleBusy, "App"));
    assert_eq!(snapshot(&bench.layout().bottle(first.bottle)), before);

    // Just stopped: its watcher still has a moment.
    fs::write(bench.layout().stopping(first.bottle), "").unwrap();
    thread::scope(|scope| {
        let update = scope.spawn(|| bench.install_app(&app(), Some(first.bottle)));
        thread::sleep(Duration::from_millis(300));
        drop(lock);
        update.join().unwrap().unwrap();
    });
    bench.assert_sound();
    let gone = bench.install_app(&app(), Some(BottleId::new())).unwrap_err();
    assert_eq!(gone.code, Code::NotFound);
    bench.assert_sound();
}

#[test]
fn three_of_the_same_name_at_once() {
    let bench = Bench::new();
    let setup = Behaviour { sleep_ms: 100, ..app() };
    let request = || bench.request(&setup, None);
    let requests = [request(), request(), request()];
    thread::scope(|scope| {
        let jobs: Vec<_> = requests.iter().map(|r| scope.spawn(|| bench.install(r))).collect();
        for job in jobs {
            job.join().unwrap().unwrap();
        }
    });
    let mut folders: Vec<_> = bench.bottles().into_iter().map(|b| b.files_folder).collect();
    folders.sort();
    assert_eq!(folders, ["App", "App 2", "App 3"]);
    bench.assert_sound();
}

#[test]
fn a_planted_link_leads_nowhere() {
    // The first installer replaces our folder in the tree by a link to the person's documents.
    let bench = Bench::new();
    let first = bench.install_app(&app(), None).unwrap();
    let outside = bench.layout().home.join("Documents");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("job.txt"), "letter").unwrap();
    let own = bench.tree(&bench.only_bottle()).join("drive_c/opencross");
    fs::remove_dir_all(&own).unwrap();
    std::os::unix::fs::symlink(&outside, &own).unwrap();
    let e = bench.install_app(&app(), Some(first.bottle)).unwrap_err();
    assert_eq!(e.code, Code::BadData);
    assert_eq!(fs::read_to_string(outside.join("job.txt")).unwrap(), "letter");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    assert_eq!(bench.only_bottle().live_tree, 1);
}
