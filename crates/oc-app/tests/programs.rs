//! Everything a person does with a program that is there.

mod common;

use common::*;
use oc_app::{Event, ProgramView, RunState, SettingsView, SteamStep, WindowsTool};
use oc_model::*;
use oc_testkit::{Behaviour, Operation, Pe, wait_until};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn tree(s: &Service, p: &ProgramView) -> PathBuf {
    let b = s.bottle(p);
    s.layout().tree(b.id, b.live_tree)
}
/// The names of the Mac apps.
fn launchers(s: &Service) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(&s.layout().launchers)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".app"))
        .collect();
    names.sort();
    names
}
#[track_caller]
fn refusal<T>(done: Result<T>) -> String {
    let e = done.err().expect("a refusal");
    assert_eq!(e.code, Code::SettingRefused, "{e:?}");
    e.params["hint"].clone()
}
#[track_caller]
fn code<T>(done: Result<T>) -> Code {
    done.err().expect("an error").code
}

#[test]
fn a_new_name_is_everywhere() {
    let s = Service::new();
    let p = s.installed("Fx");
    s.heard.clear();
    s.app.rename(&p.id, "  My: Game/2 ").unwrap();
    let new = s.program(&p.id);
    assert_eq!(
        (new.name.as_str(), new.bottle_name.as_str()),
        ("My: Game/2", "My: Game/2")
    );
    let launcher = new.launcher_path.unwrap();
    assert!(Path::new(&launcher).is_dir());
    assert_eq!(launchers(&s).len(), 1, "the app with the old name is gone");
    wait_until("the change to be told", LONG, || {
        s.heard.all().contains(&Event::LibraryChanged)
    });

    for bad in ["", "   ", "two\nlines", &"x".repeat(101)] {
        refusal(s.app.rename(&p.id, bad));
    }
    assert_eq!(s.program(&p.id).name, "My: Game/2");
    assert_eq!(code(s.app.rename(&ProgramId::new().to_string(), "A")), Code::NotFound);
    assert_eq!(code(s.app.rename("nonsense", "A")), Code::NotFound);
}

#[test]
fn the_last_program_stays_in_the_library() {
    let s = Service::new();
    let first = s.installed("Fx");
    refusal(s.app.set_shown(&first.id, false));

    let file = s.file("Two.exe", &Behaviour::installs("Two", Behaviour::hangs()));
    let job = s.done(&s.app.install(&file, Some(&first.bottle), false).unwrap());
    s.app.set_shown(&first.id, false).unwrap();
    assert!(!s.program(&first.id).shown);
    refusal(s.app.set_shown(&job.added[0], false));
    s.app.set_shown(&first.id, true).unwrap();
    assert!(s.program(&first.id).shown);
}

#[test]
fn settings_are_checked_and_kept() {
    let s = Service::new();
    let p = s.installed("Fx");
    let good = SettingsView {
        arguments: r#"-w "C:\My Games\a b""#.into(),
        environment: vec!["DXVK_HUD=fps".into()],
        high_resolution: !p.settings.high_resolution,
        language: "ja_JP".into(),
        old_program_mode: true,
        ..p.settings.clone()
    };
    s.app.save_settings(&p.id, good.clone()).unwrap();
    assert_eq!(s.program(&p.id).settings, good);
    let b = s.bottle(&p);
    assert_eq!(b.programs[0].args, ["-w", r"C:\My Games\a b"]);

    let bad = SettingsView {
        environment: vec!["WINEPREFIX=/".into()],
        fast_sync: !good.fast_sync,
        ..good.clone()
    };
    assert!(refusal(s.app.save_settings(&p.id, bad)).contains("WINEPREFIX"));
    assert_eq!(s.program(&p.id).settings, good, "a refusal changes nothing");
}

#[test]
fn a_change_during_a_session_waits_for_the_next_start() {
    let s = Service::new();
    let p = s.installed("Fx");
    let folder = s.layout().home.join("Pictures");
    fs::create_dir_all(&folder).unwrap();
    s.app.add_folder(&p.id, folder.to_str().unwrap(), false).unwrap();
    assert!(!s.program(&p.id).restart_needed, "nothing runs");

    let mut running = s.session(&p);
    running.shows_window();
    wait_until("the program to run", LONG, || {
        s.program(&p.id).state == RunState::Running
    });
    assert!(!s.program(&p.id).restart_needed);
    s.app.add_folder(&p.id, folder.to_str().unwrap(), true).unwrap();
    let now = s.program(&p.id);
    assert!(now.restart_needed);
    assert_eq!(now.folders.len(), 1, "the same folder is not there twice");
    assert_eq!((now.folders[0].letter.as_str(), now.folders[0].writable), ("M", true));
    running.ends(Outcome::Ended);
    wait_until("the end", LONG, || {
        let p = s.program(&p.id);
        p.state == RunState::Idle && !p.restart_needed
    });

    s.app.remove_folder(&p.id, "m").unwrap();
    assert!(s.program(&p.id).folders.is_empty());
    assert_eq!(code(s.app.remove_folder(&p.id, "m")), Code::SettingRefused);
}

#[test]
fn folders_that_hold_too_much_are_refused() {
    let s = Service::new();
    let p = s.installed("Fx");
    let l = s.layout();
    for folder in [Path::new("/"), &l.home, &l.support, Path::new("/Volumes")] {
        assert_eq!(
            code(s.app.add_folder(&p.id, folder.to_str().unwrap(), false)),
            Code::FolderRefused,
            "{}",
            folder.display()
        );
    }
    assert!(s.app.add_folder(&p.id, "/nowhere/at all", false).is_err());
    assert!(s.program(&p.id).folders.is_empty());
}

#[test]
fn opening_goes_through_the_mac_app() {
    let s = Service::new();
    let p = s.installed("Fx");
    let before = micros_now();
    s.app.open_program(&p.id).unwrap();
    assert_eq!(s.program(&p.id).state, RunState::Starting, "at once");
    let launcher = PathBuf::from(p.launcher_path.clone().unwrap());
    let opened = s.opened.lock().unwrap().clone();
    let [(opened, arguments)] = &opened[..] else {
        panic!("{opened:?}")
    };
    assert_eq!((opened, &*arguments[0], arguments.len()), (&launcher, "--asked", 2));
    assert!((before..=micros_now()).contains(&arguments[1].parse().unwrap()));

    let mut running = s.session(&p);
    running.shows_window();
    wait_until("the window", LONG, || s.program(&p.id).state == RunState::Running);
    assert!(s.program(&p.id).last_opened.is_some());
    running.ends(Outcome::Ended);
    wait_until("the end", LONG, || s.program(&p.id).state == RunState::Idle);
    assert_eq!(s.program(&p.id).problem, None);
}

#[test]
fn a_mac_app_that_cannot_be_renewed_still_opens() {
    let s = Service::new();
    let p = s.installed("Fx");
    let launcher = PathBuf::from(p.launcher_path.clone().unwrap());
    let file = launcher.join("Contents/Resources/launcher.toml");
    let text = fs::read_to_string(&file).unwrap();
    // Of an older version.
    fs::write(&file, text.replace("stub_version = \"", "stub_version = \"older ")).unwrap();
    // As Locked in Finder's Get Info does.
    let lock = |flag| {
        let done = Command::new("/usr/bin/chflags")
            .arg(flag)
            .arg(&launcher)
            .status()
            .unwrap();
        assert!(done.success());
    };
    lock("uchg");
    let opened = s.app.open_program(&p.id);
    let renamed = s.app.rename(&p.id, "Other");
    lock("nouchg");
    opened.unwrap();
    assert_eq!(s.opened.lock().unwrap()[0].0, launcher);
    assert!(renamed.is_err(), "a new name that did not arrive is told");
}

#[test]
fn a_document_is_opened_where_the_program_can_see_it() {
    let s = Service::new();
    let p = s.installed("Fx");
    let folder = s.layout().home.join("Letters");
    fs::create_dir_all(&folder).unwrap();
    let letter = folder.join("Dear A.txt");
    fs::write(&letter, "Hello").unwrap();
    let text = letter.to_str().unwrap();
    let last = || s.opened.lock().unwrap().last().cloned().unwrap().1;

    assert_eq!(code(s.app.open_file(&p.id, text, false)), Code::NoAccess);
    assert!(s.opened.lock().unwrap().is_empty());

    s.app.open_file(&p.id, text, true).unwrap();
    let copy = Path::new(&p.files_path).join("Documents/Dear A.txt");
    assert_eq!(fs::read_to_string(&copy).unwrap(), "Hello");
    assert_eq!(last()[0], "--file");
    assert_eq!(fs::canonicalize(&last()[1]).unwrap(), fs::canonicalize(&copy).unwrap());

    s.app.add_folder(&p.id, folder.to_str().unwrap(), false).unwrap();
    s.app.open_file(&p.id, text, false).unwrap();
    assert_eq!(
        fs::canonicalize(&last()[1]).unwrap(),
        fs::canonicalize(&letter).unwrap()
    );

    // A link in a shared folder does not widen what the program may see.
    let secret = s.layout().home.join("secret.txt");
    fs::write(&secret, "").unwrap();
    std::os::unix::fs::symlink(&secret, folder.join("link.txt")).unwrap();
    let link = folder.join("link.txt");
    assert_eq!(
        code(s.app.open_file(&p.id, link.to_str().unwrap(), false)),
        Code::NoAccess
    );
    assert_eq!(code(s.app.open_file(&p.id, "/not/there.txt", false)), Code::NotFound);
}

#[test]
fn a_bad_end_is_told_once_and_can_be_hidden() {
    let s = Service::new();
    let p = s.installed("Fx");
    s.heard.clear();
    let mut running = s.session(&p);
    running.shows_window();
    wait_until("the program to run", LONG, || {
        s.program(&p.id).state == RunState::Running
    });
    running.ends(Outcome::Crashed);
    let told = || {
        let all = s.heard.all();
        all.into_iter()
            .filter_map(|e| match e {
                Event::Problem { program, message } => Some((program, message.code)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    wait_until("the problem", LONG, || !told().is_empty());
    let shown = s.program(&p.id).problem.unwrap();
    assert_eq!(shown.code, "crashed");
    assert!(shown.title.contains("Fx") || shown.body.contains("Fx"), "{shown:?}");
    assert!(shown.log_path.is_some());

    s.app.acknowledge(&p.id).unwrap();
    assert_eq!(s.program(&p.id).problem, None);
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(told(), [(p.id.clone(), "crashed".into())]);

    // A start the helper refused, told through a file.
    let l = s.layout();
    let problem = ProblemFile {
        schema: 1,
        bottle: p.bottle.parse().unwrap(),
        program: p.id.parse().unwrap(),
        code: Code::HelperMissing,
        params: Default::default(),
        detail: "gone".into(),
    };
    fs::create_dir_all(l.problems()).unwrap();
    oc_bottles::files::write(&l.problems().join("1.toml"), &problem).unwrap();
    wait_until("the second problem", LONG, || told().len() == 2);
    assert_eq!(s.program(&p.id).problem.unwrap().code, Code::HelperMissing.to_string());
    let report = s.app.report(&p.id).unwrap();
    for wanted in ["\nmacOS: ", "\nMetal: ", "\nCould not start: helper-missing: gone\n"] {
        assert!(report.contains(wanted), "{wanted:?} is missing in\n{report}");
    }
    s.app.open_program(&p.id).unwrap();
    assert!(!l.problems().join("1.toml").exists(), "a new start forgets it");
}

#[test]
fn stop_ends_everything_in_the_bottle() {
    let s = Service::new();
    let p = s.installed("Fx");
    let tree = tree(&s, &p);
    let target = r"C:\Program Files\Fx\Fx.exe";
    thread::scope(|t| {
        let command = t.spawn(|| s.app.run_command(&p.id, &format!("\"{target}\"")));
        s.engine.wait_for(&tree, "Fx.exe");
        s.app.stop(&p.id).unwrap();
        assert!(s.engine.running(&tree).is_empty());
        let _ = command.join().unwrap();
    });
    assert!(s.layout().stopping(p.bottle.parse().unwrap()).exists());
    // Again, with nothing left to stop.
    s.app.stop(&p.id).unwrap();
}

/// The interface says that a program opens as soon as the person wants it, and offers Stop.
#[test]
fn a_stop_that_overtakes_the_opening_counts_for_it() {
    let s = Service::new();
    let p = s.installed("Fx");
    let store = oc_bottles::Store::new(s.layout().clone());
    let busy = store.lock_exclusive(p.bottle.parse().unwrap(), LONG).unwrap();
    thread::scope(|scope| {
        let opening = scope.spawn(|| s.app.open_program(&p.id));
        thread::sleep(Duration::from_millis(200));
        let stopping = scope.spawn(|| s.app.stop(&p.id));
        thread::sleep(Duration::from_millis(500));
        drop(busy);
        opening.join().unwrap().unwrap();
        stopping.join().unwrap().unwrap();
    });
    assert_eq!(s.program(&p.id).state, RunState::Idle);
    assert!(s.opened.lock().unwrap().is_empty());

    s.app.open_program(&p.id).unwrap();
    assert_eq!(s.program(&p.id).state, RunState::Starting, "wanted after the stop");
}

#[test]
fn a_copy_is_independent() {
    let s = Service::new();
    let p = s.installed("Fx");
    let note = Path::new(&p.files_path).join("Documents/note.txt");
    fs::create_dir_all(note.parent().unwrap()).unwrap();
    fs::write(&note, "mine").unwrap();
    s.app.duplicate(&p.id).unwrap();
    s.app.duplicate(&p.id).unwrap();
    let mut names: Vec<_> = s.programs().into_iter().map(|p| p.name).collect();
    names.sort();
    assert_eq!(names, ["Fx", "Fx copy", "Fx copy 2"]);
    assert_eq!(launchers(&s), ["Fx copy 2.app", "Fx copy.app", "Fx.app"]);

    let copy = s.programs().into_iter().find(|p| p.name == "Fx copy").unwrap();
    assert_ne!(
        (&copy.id, &copy.bottle, &copy.files_path),
        (&p.id, &p.bottle, &p.files_path)
    );
    let its_note = Path::new(&copy.files_path).join("Documents/note.txt");
    assert_eq!(fs::read_to_string(&its_note).unwrap(), "mine");
    fs::write(&its_note, "changed").unwrap();
    s.app.remove(&p.id).unwrap();
    assert_eq!(fs::read_to_string(&its_note).unwrap(), "changed");
    assert!(tree(&s, &copy).join("drive_c/Program Files/Fx/Fx.exe").is_file());
    wait_until("its sizes", LONG, || s.program(&copy.id).files_bytes.is_some());
}

#[test]
fn an_install_can_be_undone() {
    let s = Service::new();
    let p = s.installed("Fx");
    refusal(s.app.undo_install(&p.id));
    let file = s.file("Two.exe", &Behaviour::installs("Two", Behaviour::hangs()));
    s.done(&s.app.install(&file, Some(&p.bottle), false).unwrap());
    assert_eq!(s.programs().len(), 2);
    assert!(s.program(&p.id).can_undo_install);
    s.app.undo_install(&p.id).unwrap();
    assert_eq!(s.programs().len(), 1);
    assert_eq!(launchers(&s), ["Fx.app"]);
    assert!(!s.program(&p.id).can_undo_install);
}

/// Most games save where nobody finds it: inside the bottle.
#[test]
fn saves_inside_the_bottle_count_as_files_and_go_with_them() {
    let s = Service::new();
    let p = s.installed("Fx");
    let bytes = || s.program(&p.id).files_bytes;
    let save = |p: &ProgramView| tree(&s, p).join("drive_c/users/user/AppData/LocalLow/Maker/Fx/a.sav");
    wait_until("the size", LONG, || bytes().is_some());
    let before = bytes().unwrap();
    let mut running = s.session(&p);
    wait_until("the program", LONG, || s.program(&p.id).state != RunState::Idle);
    fs::create_dir_all(save(&p).parent().unwrap()).unwrap();
    fs::write(save(&p), "x".repeat(50_000)).unwrap();
    assert_eq!(bytes(), None, "it changes at any moment");
    running.ends(Outcome::Ended);
    wait_until("the size with the save", LONG, || {
        bytes().is_some_and(|n| n >= before + 50_000)
    });
    assert_eq!(s.app.removal().unwrap().with_files_bytes, bytes().unwrap());

    // Nothing of it stays or comes back.
    s.app.remove(&p.id).unwrap();
    thread::sleep(Duration::from_millis(1500));
    assert!(!Path::new(&p.files_path).exists());
    let again = s.installed("Fx");
    assert_eq!(again.files_path, p.files_path);
    assert!(!save(&again).exists());
    wait_until("the size", LONG, || s.program(&again.id).files_bytes == Some(before));
}

#[test]
fn fixes_are_tried_one_after_the_other_and_taken_back() {
    let s = Service::new();
    let p = s.installed("Fx");
    let drawing = Pe::new(Arch::X64).imports("d3d11.dll").build();
    fs::write(tree(&s, &p).join("drive_c/Program Files/Fx/Fx.exe"), drawing).unwrap();
    // The person's own choice, which one of the steps also makes.
    let mut settings = p.settings.clone();
    settings.apple_opengl = true;
    s.app.save_settings(&p.id, settings).unwrap();
    let before = s.bottle(&p).programs[0].settings.clone();
    let (mut ids, mut titles) = (Vec::new(), Vec::new());
    while let Some(fix) = s.app.next_fix(&p.id).unwrap() {
        assert!(!fix.title.is_empty() && !fix.explanation.is_empty());
        assert!(!titles.contains(&fix.title), "{} is offered twice", fix.title);
        assert_eq!(
            s.app.apply_fix(&p.id, &fix.id).unwrap(),
            None,
            "nothing is missing here"
        );
        ids.push(fix.id);
        titles.push(fix.title);
        assert_eq!(s.program(&p.id).fixes, titles);
    }
    assert!(ids.contains(&FixId::CompatibleGraphics.to_string()), "{ids:?}");
    // None has helped: everything is as before, and the next time it begins again.
    assert!(s.program(&p.id).fixes.is_empty());
    assert_eq!(s.bottle(&p).programs[0].settings, before);
    assert_eq!(s.app.next_fix(&p.id).unwrap().unwrap().id, ids[0]);

    s.app.apply_fix(&p.id, &ids[0]).unwrap();
    s.app.undo_fixes(&p.id).unwrap();
    assert!(s.program(&p.id).fixes.is_empty());
    assert_eq!(s.bottle(&p).programs[0].settings, before);
    assert_eq!(code(s.app.apply_fix(&p.id, "magic")), Code::NotFound);
}

/// Nobody is sent round in circles, and whoever helps reads what was tried, also after it was taken back.
#[test]
fn a_program_that_no_fix_helped_says_so() {
    let s = Service::new();
    let p = s.installed("Fx");
    let drawing = Pe::new(Arch::X64).imports("d3d11.dll").build();
    fs::write(tree(&s, &p).join("drive_c/Program Files/Fx/Fx.exe"), drawing).unwrap();
    let crash = |remedy: Option<Remedy>| {
        let b = s.bottle(&p);
        let mut open = s.session(&p);
        open.file.start.settings = oc_recover::settings_digest(&b, &b.programs[0]);
        open.file.start.remedy = remedy;
        open.ends(Outcome::Crashed);
        s.app.refresh();
    };
    crash(None);
    crash(Some(Remedy {
        id: FixId::ExactMaths,
        runtime: None,
    }));
    let now = s.program(&p.id);
    assert!(now.can_fix && now.problem.unwrap().actions.contains(&Action::TryFix));
    let before = s.bottle(&p);
    let (mut ids, mut titles) = (Vec::new(), Vec::new());
    while s.program(&p.id).can_fix {
        if let Some(last) = titles.last() {
            let problem = s.program(&p.id).problem.unwrap();
            let says = format!("{last} did not help, and your settings are as they were. What to try next:");
            assert_eq!((problem.body, problem.actions[0]), (says, Action::TryFix));
        }
        assert_eq!(s.bottle(&p), before);
        let fix = s.app.next_fix(&p.id).unwrap().unwrap();
        s.app.apply_fix(&p.id, &fix.id).unwrap();
        ids.push(fix.id);
        titles.push(fix.title);
        crash(None);
    }
    // It is said at that moment, and it is true.
    assert!(ids.contains(&FixId::StandardSync.to_string()), "{ids:?}");
    assert_eq!(s.bottle(&p), before);
    let now = s.program(&p.id);
    assert!(now.fixes.is_empty() && now.settings.fast_sync);
    let problem = now.problem.unwrap();
    assert_eq!(
        (problem.code.as_str(), problem.body.as_str(), &problem.actions[..]),
        (
            "no-fix-helped",
            "Every fix was tried, and none of them helped. Your settings are as they were. What you can still do:",
            &[Action::CopyReport, Action::ShowLog][..]
        )
    );
    crash(None);
    let again = s.program(&p.id);
    assert_eq!((again.can_fix, again.problem.unwrap().code), (false, problem.code));

    let report = s.app.report(&p.id).unwrap();
    let tried = report.split("Fixes tried:").nth(1).unwrap();
    let lines: Vec<_> = tried.lines().skip(1).take_while(|l| l.starts_with("  ")).collect();
    assert_eq!(lines.len(), 1 + ids.len(), "{report}");
    assert!(
        lines[0].starts_with("  exact-maths, by the app: crashed after "),
        "{report}"
    );
    for (line, id) in lines[1..].iter().zip(&ids) {
        assert!(
            line.starts_with(&format!("  {id}, by the user: crashed after ")),
            "{line}"
        );
    }

    // With another setting everything is open again.
    let mut settings = now.settings;
    settings.performance_overlay = true;
    s.app.save_settings(&p.id, settings).unwrap();
    assert!(s.program(&p.id).can_fix);
}

/// Goes over the table of fixes, so that a new one cannot be forgotten.
#[test]
fn every_fix_that_fails_leaves_everything_as_it_was() {
    let s = Service::new();
    let p = s.installed("Fx");
    let program = p.id.parse().unwrap();
    // What a person has set stays, whatever is tried.
    let mut settings = p.settings.clone();
    (settings.performance_overlay, settings.high_resolution) = (true, false);
    s.app.save_settings(&p.id, settings).unwrap();
    let l = s.layout();
    let bottle: BottleId = p.bottle.parse().unwrap();
    let files = [l.bottle_file(bottle), l.rules(bottle), l.start_file(bottle, program)];
    let read = || files.clone().map(|f| fs::read_to_string(f).unwrap_or_default());
    let crash = |remedy: Option<Remedy>| {
        let b = s.bottle(&p);
        let mut open = s.session(&p);
        open.file.start.settings = oc_recover::settings_digest(&b, &b.programs[0]);
        open.file.start.remedy = remedy;
        open.ends(Outcome::Crashed);
    };
    crash(None);
    s.app.refresh();
    let [bottle_before, rules_before, _] = read();
    let same = |now: [String; 3], when: &str| assert_eq!([&now[0], &now[1]], [&bottle_before, &rules_before], "{when}");
    for id in oc_help::setting_fixes() {
        s.app.apply_fix(&p.id, &id.to_string()).unwrap();
        let with = read();
        assert_ne!(with[0], bottle_before, "{id} changes nothing");
        // Opened, but the end is not known yet.
        s.app.refresh();
        assert_eq!(read(), with, "{id} before it was opened");
        crash(None);
        s.app.refresh();
        same(read(), &format!("{id} after it has failed"));
        assert!(s.program(&p.id).fixes.is_empty());

        // The power fails after the first of the files, and after none. The bottle comes last: the app looks at any time.
        for (file, text) in files.iter().zip(&with).take(2).rev() {
            fs::write(file, text).unwrap();
        }
        s.app.refresh();
        same(read(), &format!("{id} with the settings not yet back"));
        for (file, text) in files.iter().zip(&with).rev() {
            fs::write(file, text).unwrap();
        }
        s.app.refresh();
        same(read(), &format!("{id} with nothing done yet"));

        // With it the app tried something else by itself in the same opening, which did not help either.
        s.app.apply_fix(&p.id, &id.to_string()).unwrap();
        crash(None);
        crash(Some(Remedy { id, runtime: None }));
        s.app.refresh();
        same(read(), &format!("{id} after further attempts"));
    }
}

/// The same table: what a failed fix had set is chosen by the person later. Another fix that fails does not take it away.
#[test]
fn a_choice_that_looks_like_a_failed_fix_stays() {
    let s = Service::new();
    let p = s.installed("Fx");
    let fails = |fix: FixId| {
        s.app.apply_fix(&p.id, &fix.to_string()).unwrap();
        let b = s.bottle(&p);
        let mut open = s.session(&p);
        open.file.start.settings = oc_recover::settings_digest(&b, &b.programs[0]);
        open.ends(Outcome::Crashed);
        s.app.refresh();
    };
    for id in oc_help::setting_fixes() {
        s.app.save_settings(&p.id, p.settings.clone()).unwrap();
        s.app.apply_fix(&p.id, &id.to_string()).unwrap();
        let chosen = s.program(&p.id).settings;
        assert_ne!(chosen, p.settings);
        s.app.undo_fixes(&p.id).unwrap();
        fails(id);
        assert_eq!(s.program(&p.id).settings, p.settings);

        s.app.save_settings(&p.id, chosen.clone()).unwrap();
        for next in oc_help::setting_fixes() {
            fails(next);
            assert_eq!(s.program(&p.id).settings, chosen, "{id}, then {next}");
        }
    }
}

/// What has helped once is no failure, however the program ends later.
#[test]
fn a_fix_that_has_helped_stays() {
    let s = Service::new();
    let p = s.installed("Fx");
    let crash = || {
        let b = s.bottle(&p);
        let mut open = s.session(&p);
        open.file.start.settings = oc_recover::settings_digest(&b, &b.programs[0]);
        open.ends(Outcome::Crashed);
        s.app.refresh();
    };
    crash();
    let fix = s.app.next_fix(&p.id).unwrap().unwrap();
    assert_eq!(fix.id, FixId::StandardSync.to_string(), "the only one here");
    s.app.apply_fix(&p.id, &fix.id).unwrap();
    // Not opened with it so far.
    s.app.refresh();
    assert_eq!(s.program(&p.id).fixes, std::slice::from_ref(&fix.title));
    let b = s.bottle(&p);
    let settings = oc_recover::settings_digest(&b, &b.programs[0]);
    let starts = oc_recover::Starts::new(s.layout().clone());
    starts.note_proven(&b, &b.programs[0], &settings).unwrap();
    crash();
    let now = s.program(&p.id);
    assert_eq!((now.fixes, now.can_fix), (vec![fix.title], false));
    assert_eq!(now.problem.unwrap().code, "crashed");
}

#[test]
fn an_older_direct3d_is_not_offered_to_a_program_that_uses_it_already() {
    let s = Service::new();
    let p = s.installed("Fx");
    let both = Pe::new(Arch::X64).imports("d3d11.dll").imports("d3d12.dll").build();
    fs::write(tree(&s, &p).join("drive_c/Program Files/Fx/Fx.exe"), both).unwrap();
    let first = || s.app.next_fix(&p.id).unwrap().unwrap().id;
    assert_eq!(first(), FixId::UseDirect3d11.to_string());

    let mut running = s.session(&p);
    let line = "info:  Using feature level D3D_FEATURE_LEVEL_11_0\n";
    fs::write(&running.file.log, line).unwrap();
    running.ends(Outcome::Crashed);
    assert_eq!(first(), FixId::AlternativeGraphics.to_string());
}

#[test]
fn a_program_without_its_dotnet_is_offered_that_first() {
    let s = Service::new();
    let p = s.installed("Fx");
    let program = tree(&s, &p).join("drive_c/Program Files/Fx");
    let config = r#"{"runtimeOptions":{"framework":{"name":"Microsoft.WindowsDesktop.App","version":"8.0.0"}}}"#;
    fs::write(program.join("Fx.runtimeconfig.json"), config).unwrap();
    let fix = s.app.next_fix(&p.id).unwrap().unwrap();
    assert_eq!(fix.id, FixId::AddRuntime.to_string());
    assert!(format!("{fix:?}").contains(".NET 8"), "{fix:?}");

    let dotnet = tree(&s, &p).join("drive_c/Program Files/dotnet/x64/shared/Microsoft.WindowsDesktop.App/8.0.11");
    fs::create_dir_all(dotnet).unwrap();
    let fix = s.app.next_fix(&p.id).unwrap().unwrap();
    assert_ne!(fix.id, FixId::AddRuntime.to_string());
}

/// Installers of Visual C++ 2005 and 2008 put their files side by side with those of other versions.
#[test]
fn a_component_that_an_installer_brought_is_not_offered() {
    let s = Service::new();
    let p = s.installed("Fx");
    let c = tree(&s, &p).join("drive_c");
    let program = Pe::new(Arch::X64).imports("mfc90u.dll").build();
    fs::write(c.join("Program Files/Fx/Fx.exe"), program).unwrap();
    let offers = || s.app.next_fix(&p.id).unwrap().unwrap().id == FixId::AddRuntime.to_string();
    assert!(offers());

    let package = c.join("windows/winsxs/amd64_microsoft.vc90.mfc_1fc8b3b9a1e18e3b_9.0.21022.8_none_deadbeef");
    fs::create_dir_all(&package).unwrap();
    // The engine's stand-in may be the trouble.
    fs::write(package.join("mfc90u.dll"), Pe::new(Arch::X64).dll().builtin().build()).unwrap();
    assert!(offers());
    fs::write(package.join("mfc90u.dll"), Pe::new(Arch::X64).dll().build()).unwrap();
    assert!(!offers());
}

#[test]
fn microsofts_visual_cpp_is_offered_where_the_engine_needs_it() {
    let s = Service::new();
    let p = s.installed("Fx");
    let program = Pe::new(Arch::X64).imports("msvcp140.dll").build();
    fs::write(tree(&s, &p).join("drive_c/Program Files/Fx/Fx.exe"), program).unwrap();
    let first = || s.app.next_fix(&p.id).unwrap().map(|fix| fix.id);
    let runtime = Some(FixId::AddRuntime.to_string());
    assert_ne!(first(), runtime);
    // It stays with this one, whatever the newest engine has.
    let older = &mut |b: &mut BottleFile| {
        b.engine = EngineId("mach9-0.4.0".into());
        Ok(())
    };
    oc_bottles::Store::new(s.layout().clone())
        .update(s.bottle(&p).id, older)
        .unwrap();
    assert_eq!(first(), runtime);
}

#[test]
fn commands_and_tools_run_in_the_bottle() {
    let s = Service::new();
    let p = s.installed("Fx");
    assert_eq!(s.app.run_command(&p.id, "cmd /c echo hello").unwrap().trim(), "hello");
    refusal(s.app.run_command(&p.id, "  "));
    assert!(Path::new(&s.app.c_drive(&p.id).unwrap()).join("windows").is_dir());

    let long = "ä".repeat(700_000);
    fs::write(tree(&s, &p).join("drive_c/long.txt"), &long).unwrap();
    let said = s.app.run_command(&p.id, r"cmd /c type C:\long.txt").unwrap();
    assert!(said.len() <= 1 << 20 && long.starts_with(&said), "{} bytes", said.len());
    assert!(said.len() > 1_000_000, "{} bytes", said.len());

    s.app.run_tool(&p.id, WindowsTool::Settings).unwrap();
    s.engine.wait_for(&tree(&s, &p), "winecfg.exe");
    s.engine.fail_next(Operation::PlanCommand, Code::EngineDamaged);
    assert_eq!(code(s.app.run_tool(&p.id, WindowsTool::Registry)), Code::EngineDamaged);
    s.app.run_tool(&p.id, WindowsTool::Restart).unwrap();
    assert!(!s.engine.running(&tree(&s, &p)).iter().any(|i| i.contains("winecfg")));
}

#[test]
fn the_end_of_the_app_ends_a_command() {
    let s = Service::new();
    let p = s.installed("Fx");
    thread::scope(|t| {
        let command = t.spawn(|| s.app.run_command(&p.id, r#""C:\Program Files\Fx\Fx.exe""#));
        s.engine.wait_for(&tree(&s, &p), "Fx.exe");
        let start = Instant::now();
        s.app.close().unwrap();
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
        assert!(command.join().unwrap().is_err());
    });
    assert_eq!(code(s.app.install("/x.exe", None, false)), Code::Cancelled);
}

#[test]
fn downloads_go_but_not_those_of_the_engine() {
    let s = Service::new();
    let l = s.layout();
    let engine = l.downloads().join(&oc_engine::setup::downloads()[0].sha256);
    let other = l.downloads().join("ab".repeat(32));
    for folder in [&engine, &other] {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join("file"), vec![1; 100_000]).unwrap();
    }
    let view = s.app.storage().unwrap();
    assert!(
        view.downloads_bytes >= 100_000 && view.engine_bytes >= 100_000,
        "{view:?}"
    );
    s.app.delete_downloads().unwrap();
    assert!(engine.is_dir() && !other.exists());
    assert_eq!(s.app.storage().unwrap().downloads_bytes, 0);
}

#[test]
fn games_follow_steam() {
    let s = Service::new();
    let folder = s.layout().home.join("Game Disk");
    fs::create_dir_all(&folder).unwrap();
    s.app.set_steam_dir(folder.to_str().unwrap()).unwrap();
    let steam_dir = PathBuf::from(s.app.storage().unwrap().steam_dir);
    assert_eq!(steam_dir, fs::canonicalize(&folder).unwrap());
    assert_eq!(code(s.app.set_steam_dir("/")), Code::FolderRefused);

    // A bottle as the install of Steam leaves it.
    let p = s.installed("Fx");
    s.app.stop(&p.id).unwrap();
    let store = oc_bottles::Store::new(s.layout().clone());
    store
        .update(p.bottle.parse().unwrap(), &mut |b| {
            b.kind = BottleKind::Steam;
            b.programs[0].target = Target::Windows {
                path: r"G:\Steam\steam.exe".into(),
            };
            Ok(())
        })
        .unwrap();
    let apps = steam_dir.join("Steam/steamapps");
    fs::create_dir_all(apps.join("common/Half")).unwrap();
    let list = format!(
        "\"libraryfolders\"\n{{\n\"0\"\n{{\n\"path\" \"{}\"\n}}\n}}\n",
        r"G:\\Steam"
    );
    fs::write(apps.join("libraryfolders.vdf"), list).unwrap();
    let manifest = "\"AppState\"\n{\n\"appid\" \"70\"\n\"name\" \"Half\"\n\"StateFlags\" \"4\"\n\"installdir\" \"Half\"\n\"SizeOnDisk\" \"5\"\n}\n";
    let file = apps.join("appmanifest_70.acf");
    fs::write(&file, manifest).unwrap();

    let save = tree(&s, &p).join("drive_c/users/user/AppData/Roaming/Half");
    fs::create_dir_all(&save).unwrap();
    fs::write(save.join("a.sav"), "x".repeat(50_000)).unwrap();

    let game = || s.programs().into_iter().find(|p| p.steam_app == Some(70));
    let running = s.session(&s.program(&p.id));
    wait_until("the game", LONG, || game().is_some());
    // Its save goes with the games.
    wait_until("the size", LONG, || {
        s.program(&p.id).files_bytes.is_some_and(|n| n >= 50_005)
    });
    assert_eq!(game().unwrap().name, "Half");
    wait_until("its Mac app", LONG, || launchers(&s).contains(&"Half.app".into()));
    assert_eq!(code(s.app.duplicate(&p.id)), Code::SettingRefused);
    let settings = SettingsView {
        performance_overlay: true,
        ..game().unwrap().settings
    };
    s.app.save_settings(&game().unwrap().id, settings.clone()).unwrap();

    // For a moment the file is not there, as when Steam replaces it.
    let id = game().unwrap().id;
    fs::remove_file(&file).unwrap();
    thread::sleep(Duration::from_millis(500));
    fs::write(&file, manifest).unwrap();
    thread::sleep(Duration::from_secs(6));
    assert_eq!(game().map(|g| (g.id, g.settings)), Some((id, settings)));

    fs::remove_file(&file).unwrap();
    wait_until("the game to go", LONG, || game().is_none());
    wait_until("its Mac app to go", LONG, || {
        !launchers(&s).contains(&"Half.app".into())
    });
    drop(running);
}

#[test]
fn every_bottle_has_one_main_program() {
    let s = Service::new();
    let main = |bottle: &str| {
        let programs = s.programs().into_iter().filter(|p| p.is_main && p.bottle == bottle);
        let [main] = &programs.collect::<Vec<_>>()[..] else {
            panic!("not one")
        };
        main.id.clone()
    };
    let p = s.installed("Fx");
    let more = s.file("Bonus setup.exe", &Behaviour::installs("Bonus", Behaviour::hangs()));
    let bonus = s.done(&s.app.install(&more, Some(&p.bottle), false).unwrap()).added[0].clone();
    assert_eq!(main(&p.bottle), p.id);
    // The person wants to see only the other one.
    s.app.set_shown(&bonus, true).unwrap();
    s.app.set_shown(&p.id, false).unwrap();
    assert_eq!(main(&p.bottle), bonus);

    let steam = with_steam(&s);
    add_game(&s, "Half");
    let s = &s.restarted();
    let main: Vec<_> = s
        .programs()
        .into_iter()
        .filter(|p| p.is_main && p.is_steam)
        .map(|p| p.id)
        .collect();
    assert_eq!(main, std::slice::from_ref(&steam.id));
    let game = game(s).unwrap();
    assert!(game.is_game && !game.is_main && !s.program(&steam.id).is_game);
}

#[test]
fn a_game_that_belongs_to_steam_is_offered_through_steam() {
    let s = Service::new();
    let copy = s.file("Half/Half.exe", &Behaviour::hangs());
    let beside = |name: &str, text: &str| fs::write(Path::new(&copy).with_file_name(name), text).unwrap();
    let offer = || s.app.inspect(&copy).unwrap();
    let step = || offer().steam.map(|o| o.step);
    assert_eq!((step(), offer().notice), (None, None));
    // It may well run without Steam.
    beside("steam_appid.txt", "70");
    assert_eq!(step(), None);
    assert!(offer().notice.unwrap().contains("If it does not open"));

    let mut program = fs::read(&copy).unwrap();
    let section = program.windows(8).position(|b| b == b".text\0\0\0").unwrap();
    program[section..][..8].copy_from_slice(b".bind\0\0\0");
    fs::write(&copy, program).unwrap();
    assert_eq!((step(), offer().notice), (Some(SteamStep::Add), None));
    assert_eq!(code(s.app.open_steam(Some(70))), Code::SteamNotInstalled);

    let steam = with_steam(&s);
    assert_eq!(step(), Some(SteamStep::Install { app: Some(70) }));
    s.app.open_steam(Some(70)).unwrap();
    wait_until("Steam to be asked", LONG, || {
        let calls = s.engine.calls();
        let mut runs = calls.iter().filter(|c| c.operation == Operation::Run);
        runs.any(|c| matches!(&c.command[..], [.., steam, address] if steam.ends_with("steam.exe") && address == "steam://install/70"))
    });
    s.app.open_steam(None).unwrap();
    assert_eq!(s.opened.lock().unwrap().len(), 1);
    // The number of Valve's example says nothing about the game.
    beside("steam_appid.txt", "480");
    assert_eq!(step(), Some(SteamStep::Install { app: None }));

    beside("steam_appid.txt", "70");
    add_game(&s, "Half");
    wait_until("the game", LONG, || game(&s).is_some());
    assert_eq!(
        step(),
        Some(SteamStep::Open {
            program: game(&s).unwrap().id
        })
    );
    assert!(s.program(&steam.id).notice.is_none());

    // Tried all the same, it says why it may not open.
    let tried = s.done(&s.app.install(&copy, None, false).unwrap()).added[0].clone();
    wait_until("the notice", LONG, || {
        s.program(&tried).notice.is_some_and(|n| n.contains("Steam"))
    });
}

/// A new version of the app may write them differently.
#[test]
fn old_rules_are_written_again_at_the_start_and_before_a_program_opens() {
    let s = Service::new();
    let p = s.installed("Fx");
    let file = s.layout().rules(s.bottle(&p).id);
    let right = fs::read_to_string(&file).unwrap();
    let s = s.restarted_after(|| fs::write(&file, "old").unwrap());
    wait_until("the rules", LONG, || fs::read_to_string(&file).unwrap() == right);
    fs::write(&file, "old").unwrap();
    s.app.open_program(&p.id).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), right);
}

#[test]
fn an_offer_says_how_much_room_it_needs() {
    let s = Service::new();
    let program = s.file("Fx/Fx.exe", &Behaviour::hangs());
    let setup = s.file("Fx setup.exe", &Behaviour::installs("Fx", Behaviour::hangs()));
    let program = s.app.inspect(&program).unwrap();
    // Copies on the same disk share their space: only what Windows writes counts, and what has to stay free.
    assert_eq!(program.needed_bytes, 310_000_000);
    let setup = s.app.inspect(&setup).unwrap();
    assert_eq!(setup.needed_bytes, 310_000_000 + 2 * setup.size_bytes);
}

/// These are the examples of the format, with only the folder of the log changed.
#[test]
fn a_library_of_an_earlier_version_opens_unchanged() {
    macro_rules! example {
        ($name:literal) => {
            include_str!(concat!("../../oc-model/tests/examples/", $name))
        };
    }
    let s = Service::new();
    let l = s.layout().clone();
    let id: BottleId = "0b6f6d0e-52b1-4c0f-9d0e-7a3f1f0a9c11".parse().unwrap();
    let program = "5d1c7a52-0d0a-4a53-8d6f-2f7f3f0b6b1e";
    let session = l.sessions(id).join("65516-1798163486123456.toml");
    let files = [
        (l.bottle_file(id), example!("bottle.toml")),
        (l.receipts(id).join(format!("{program}.toml")), example!("receipt.toml")),
        (session.clone(), example!("session.toml")),
    ];
    let s = s.restarted_after(|| {
        for tree in [1, 2] {
            fs::create_dir_all(l.tree(id, tree).join("drive_c")).unwrap();
        }
        for (path, text) in &files {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    });
    let p = s.program(program);
    assert_eq!((&*p.name, &*p.bottle_name, p.is_main), ("Notepad++", "Notepad++", true));
    assert_eq!(
        (p.last_opened, p.can_undo_install, p.state),
        (Some(1798163486), true, RunState::Idle)
    );
    assert_eq!((&*p.folders[0].letter, &*p.settings.graphics), ("M", "automatic"));
    wait_until("its Mac app", LONG, || s.program(program).launcher_path.is_some());
    for (path, text) in &files {
        assert_eq!(&fs::read_to_string(path).unwrap(), text, "{}", path.display());
    }
    // And it can be changed.
    s.app.rename(program, "Editor").unwrap();
    let after = s.bottle(&p);
    assert_eq!(
        (&*after.name, after.live_tree, after.previous_tree),
        ("Editor", 2, Some(1))
    );
}
