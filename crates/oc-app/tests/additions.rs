//! What people drop on a program, and which file of it is the main one.

mod common;

use common::*;
use oc_app::{DropResult, JobPhase, JobQuestion, JobWork, ProgramView, RetryWith, UiJobKind, UiMessage};
use oc_model::*;
use oc_testkit::{Behaviour, Pe, write_program};
use std::{fs, path::PathBuf};

fn text(path: &std::path::Path) -> String {
    path.to_str().unwrap().into()
}
fn downloads(s: &Service) -> PathBuf {
    s.layout().home.join("Downloads")
}
/// A game of two programs and some data, added as a folder.
fn added_folder(s: &Service) -> ProgramView {
    let folder = downloads(s).join("Rocket");
    write_program(&folder.join("Rocket.exe"), &Behaviour::hangs());
    write_program(&folder.join("RocketConfig.exe"), &Behaviour::hangs());
    fs::write(folder.join("level.dat"), "one").unwrap();
    let job = s.app.install(&text(&folder), None, false).unwrap();
    let asked = s.wait_job(&job, "ask or end", |j| !j.choices.is_empty() || j.phase.has_ended());
    if !asked.choices.is_empty() {
        let main = asked.choices.iter().find(|c| c.name == "Rocket.exe").unwrap();
        s.app.choose_programs(&job, std::slice::from_ref(&main.path)).unwrap();
    }
    let done = s.done(&job);
    assert!(done.copied);
    s.program(&done.added[0])
}
fn dll(arch: Arch) -> Vec<u8> {
    Pe::new(arch).dll().build()
}

#[track_caller]
fn working(done: DropResult) -> String {
    match done {
        DropResult::Working { job } => job,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_library_goes_beside_the_program_and_out_again() {
    let s = Service::new();
    let p = added_folder(&s);
    let file = downloads(&s).join("fmod.dll");
    fs::write(&file, dll(Arch::X64)).unwrap();
    let job = working(s.app.drop_on(&p.id, &[text(&file)]).unwrap());
    let done = s.done(&job);
    assert_eq!((done.kind, done.work), (UiJobKind::Addition, JobWork::Adding));
    assert_eq!(done.program, Some(p.id.clone()));
    let now = s.program(&p.id);
    let [added] = &now.additions[..] else { panic!("{now:?}") };
    assert_eq!((added.title.as_str(), added.files), ("fmod.dll", 1));
    let beside = PathBuf::from(now.main_file.unwrap()).with_file_name("fmod.dll");
    assert!(beside.is_file());

    // A copy has its own.
    s.app.duplicate(&p.id).unwrap();
    let copy = s.programs().into_iter().find(|c| c.name == "Rocket copy").unwrap();
    let [copied] = &copy.additions[..] else {
        panic!("{copy:?}")
    };
    s.app
        .remove_additions(&copy.id, std::slice::from_ref(&copied.id))
        .unwrap();
    assert_eq!(s.program(&p.id).additions, now.additions);

    let open = s.session(&p);
    let e = s
        .app
        .remove_additions(&p.id, std::slice::from_ref(&added.id))
        .unwrap_err();
    assert_eq!(e.code, Code::BottleBusy);
    drop(open);
    s.app.refresh();
    s.app.remove_additions(&p.id, std::slice::from_ref(&added.id)).unwrap();
    let now = s.program(&p.id);
    assert!(now.additions.is_empty());
    assert!(
        !PathBuf::from(now.main_file.unwrap())
            .with_file_name("fmod.dll")
            .exists()
    );
}

#[test]
fn a_file_that_does_not_help_a_program_that_lacks_another() {
    let s = Service::new();
    let p = added_folder(&s);
    let mut failed = s.session(&p);
    failed.file.start = StartNotes {
        opening: 7,
        failure: Some(StartFailure {
            said: None,
            exception: None,
            place: None,
            cause: Cause::MissingDll {
                dll: "fmod.dll".into(),
                needed_by: None,
                delayed: false,
            },
        }),
        missing: vec!["fmod.dll".into()],
        ..StartNotes::default()
    };
    failed.ends(Outcome::Crashed);
    s.opened.lock().unwrap().clear();
    let [other, right, wrong] = [
        ("other.dll", Arch::X64),
        ("fmod.dll", Arch::X64),
        ("x/fmod.dll", Arch::X86),
    ]
    .map(|(name, arch)| {
        let file = downloads(&s).join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, dll(arch)).unwrap();
        text(&file)
    });
    let notes = downloads(&s).join("read me.txt");
    fs::write(&notes, "hello").unwrap();
    let before = s.bottle(&p);
    // Only notes, by somebody who is sure: the program still lacks the same.
    let job = s.ended(&s.app.add_to(&p.id, &[text(&notes)]).unwrap());
    assert_eq!(job.message.unwrap().title, "“fmod.dll” is not in it");
    for (file, code) in [(other, "not-in-it"), (wrong, "wrong-kind-of-file")] {
        let job = s.ended(&working(s.app.drop_on(&p.id, &[file]).unwrap()));
        assert_eq!(job.message.unwrap().code, code);
        assert_eq!(s.bottle(&p), before);
    }
    assert!(s.opened.lock().unwrap().is_empty());
    s.done(&s.app.add_to(&p.id, &[right]).unwrap());
    assert_eq!(s.opened.lock().unwrap().len(), 1, "it opens by itself now");
}

#[test]
fn nobody_stops_a_program_for_a_file_of_no_use() {
    let s = Service::new();
    let p = added_folder(&s);
    let files = [
        ("Sky.zip", b"PK\x03\x04 and then nothing".to_vec()),
        ("level.dat", b"somebody else's".to_vec()),
        ("x/fmod.dll", dll(Arch::X86)),
        ("fmod.dll", dll(Arch::X64)),
    ];
    let [damaged, own, unfit, good] = files.map(|(name, bytes)| {
        let file = downloads(&s).join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, bytes).unwrap();
        text(&file)
    });
    let mut open = s.session(&p);
    s.app.refresh();
    let fails = |file: &String| {
        let message = |job: Result<String>| match job {
            Ok(job) => s.ended(&job).message.unwrap(),
            Err(e) => UiMessage::from(&e),
        };
        let dropped = message(s.app.drop_on(&p.id, std::slice::from_ref(file)).map(working));
        let sure = message(s.app.add_to(&p.id, std::slice::from_ref(file)));
        assert_eq!((&dropped.code, &dropped.title), (&sure.code, &sure.title));
        dropped
    };
    assert_eq!(fails(&damaged).title, "“Sky.zip” is damaged");
    // By itself it could be something to open with the program.
    let own = s.ended(&s.app.add_to(&p.id, &[own]).unwrap()).message.unwrap();
    assert_eq!(own.body, "Rocket has its own “level.dat”, which stays.");
    assert_eq!(fails(&unfit).title, "“fmod.dll” does not fit Rocket");
    let busy = fails(&good);
    assert_eq!(
        (busy.code.as_str(), busy.title.as_str(), busy.body.as_str()),
        (
            "bottle-busy",
            "Rocket is running",
            "“fmod.dll” can be added once it has stopped. Unsaved work in it will be lost."
        )
    );

    // An archive is opened first, and then it goes on as with a file.
    let zip = downloads(&s).join("Music.zip");
    let made = std::process::Command::new("/usr/bin/ditto")
        .args(["-c", "-k", "--norsrc"])
        .args([&good, &text(&zip)])
        .status()
        .unwrap();
    assert!(made.success());
    let job = s.ended(&working(s.app.drop_on(&p.id, &[text(&zip)]).unwrap()));
    let message = job.message.unwrap();
    assert!(message.body.starts_with("“Music.zip” can be added once"), "{message:?}");
    open.ends(Outcome::Stopped);
    s.app.refresh();
    s.done(&s.app.retry(&job.id, RetryWith::StopFirst).unwrap());
    let now = s.program(&p.id);
    assert!(
        PathBuf::from(now.main_file.unwrap())
            .with_file_name("fmod.dll")
            .is_file()
    );

    // The same goes for an installer.
    let patch = s.file("Fx patch setup.exe", &Behaviour::installs("Extra", Behaviour::hangs()));
    let _open = s.session(&p);
    s.app.refresh();
    let e = s.app.drop_on(&p.id, &[patch]).unwrap_err();
    assert_eq!(
        (e.code, e.params["file"].as_str()),
        (Code::BottleBusy, "Fx patch setup.exe")
    );
}

/// A shortcut is no document either. It has the words that it has when it is to be added.
#[test]
fn what_is_never_part_of_a_program_is_refused_on_it() {
    let s = Service::new();
    let p = added_folder(&s);
    for (name, code) in [
        ("Rocket.lnk", Code::Shortcut),
        ("Rocket.url", Code::Shortcut),
        ("Rocket.exe.crdownload", Code::Unfinished),
        ("Rocket.dmg", Code::MacApp),
    ] {
        let file = downloads(&s).join(name);
        fs::write(&file, "x").unwrap();
        let file = text(&file);
        let added = UiMessage::from(&s.app.inspect(&file).unwrap_err());
        for e in [
            s.app.drop_on(&p.id, std::slice::from_ref(&file)).unwrap_err(),
            s.app.add_to(&p.id, std::slice::from_ref(&file)).unwrap_err(),
        ] {
            assert_eq!(e.code, code, "{name}");
            let here = UiMessage::from(&e);
            assert_eq!((here.title, here.body), (added.title.clone(), added.body.clone()));
        }
    }
    assert!(s.opened.lock().unwrap().is_empty());
}

#[test]
fn an_installer_runs_in_the_bottle_of_the_program() {
    let s = Service::new();
    let p = s.installed("Fx");
    let patch = s.file(
        "Fx patch setup.exe",
        &Behaviour::installs("Fx Extra", Behaviour::hangs()),
    );
    let done = s.done(&working(s.app.drop_on(&p.id, &[patch]).unwrap()));
    assert_eq!((done.kind, done.work), (UiJobKind::Addition, JobWork::Installing));
    assert_eq!(s.program(&done.added[0]).bottle, p.bottle);
}

/// It never appears without them, and what was picked stays where it is.
#[test]
fn a_program_is_added_with_the_files_that_it_lacks() {
    let s = Service::new();
    let folder = downloads(&s).join("Lantern Valley");
    let mail = downloads(&s).join("Mail");
    fs::create_dir_all(folder.join("levels")).unwrap();
    fs::create_dir_all(&mail).unwrap();
    let game = Pe::new(Arch::X64).imports("lantern_core.dll").imports("bink.dll");
    fs::write(folder.join("Lantern Valley.exe"), game.build()).unwrap();
    fs::write(folder.join("levels/one.dat"), "one").unwrap();
    let [core, bink] = ["lantern_core.dll", "bink.dll"].map(|name| {
        fs::write(mail.join(name), dll(Arch::X64)).unwrap();
        text(&mail.join(name))
    });
    let notes = mail.join("read me.txt");
    fs::write(&notes, "hello").unwrap();
    let game = text(&folder);

    let missing = |with: &[&String]| {
        let with: Vec<_> = with.iter().map(|w| w.to_string()).collect();
        s.app.inspect_with(&game, &with).map(|offer| offer.missing)
    };
    let mut lacks = missing(&[]).unwrap();
    lacks.sort();
    assert_eq!(lacks, ["bink.dll", "lantern_core.dll"]);
    assert_eq!(missing(&[&core]).unwrap(), ["bink.dll"]);
    assert_eq!(missing(&[&text(&notes)]).unwrap_err().code, Code::NotInIt);
    assert!(missing(&[&core, &bink]).unwrap().is_empty());

    // The one that is needed has gone meanwhile. Once it is back, trying again still knows it.
    let away = mail.join("away");
    fs::rename(&core, &away).unwrap();
    let with = [core.clone(), bink];
    let failed = s.ended(&s.app.install_with(&game, None, false, &with).unwrap());
    assert_eq!(failed.phase, JobPhase::Failed);
    assert!(s.programs().is_empty());
    fs::rename(&away, &core).unwrap();
    let done = s.done(&s.app.retry(&failed.id, RetryWith::Same).unwrap());
    let main = PathBuf::from(s.program(&done.added[0]).main_file.unwrap());
    for name in ["lantern_core.dll", "bink.dll", "levels/one.dat"] {
        assert!(main.with_file_name(name).is_file(), "{name}");
    }
    assert!(!main.with_file_name("read me.txt").exists() && !folder.join("lantern_core.dll").exists());
    assert!(PathBuf::from(&core).is_file());
}

/// Nothing is wrong and nothing has changed: a calm line says which of the two dropped names is meant.
#[test]
fn what_adds_nothing_ends_well_and_says_why() {
    let s = Service::new();
    let p = added_folder(&s);
    let notes = downloads(&s).join("Notes");
    fs::create_dir_all(&notes).unwrap();
    fs::write(notes.join("read me.txt"), "hello").unwrap();
    let zip = downloads(&s).join("Sky mod.zip");
    let made = std::process::Command::new("/usr/bin/ditto")
        .args(["-c", "-k", "--norsrc"])
        .args([&notes, &zip])
        .status()
        .unwrap();
    assert!(made.success());
    let library = downloads(&s).join("fmod.dll");
    fs::write(&library, dll(Arch::X64)).unwrap();
    s.done(&s.app.add_to(&p.id, &[text(&library)]).unwrap());
    let own = downloads(&s).join("level.dat");
    fs::write(&own, "somebody else's").unwrap();

    let before = s.bottle(&p);
    s.opened.lock().unwrap().clear();
    for (file, code, body) in [
        (
            &notes,
            "nothing-for-it",
            "There is nothing in “Notes” that belongs to Rocket.",
        ),
        (
            &zip,
            "nothing-for-it",
            "There is nothing in “Sky mod.zip” that belongs to Rocket.",
        ),
        (
            &library,
            "nothing-new",
            "Rocket already has these files. Nothing was changed.",
        ),
        (&own, "kept-its-own", "Rocket has its own “level.dat”, which stays."),
    ] {
        let id = s.app.add_to(&p.id, &[text(file)]).unwrap();
        let done = s.done(&id);
        let told = done.message.unwrap();
        assert_eq!((told.code.as_str(), told.body.as_str()), (code, body));
        assert_eq!(told.actions, [Action::CopyReport, Action::Dismiss]);
        assert!(done.added.is_empty());
        assert!(s.app.report(&id).unwrap().contains(code));
        s.app.dismiss_job(&id).unwrap();
        assert_eq!(s.bottle(&p), before);
    }
    assert!(s.opened.lock().unwrap().is_empty());
}

/// Whoever has got the installer that a program lacks waits for the program, not for the installer.
/// Whoever drops three things must hear which of them is of no use.
#[test]
fn a_damaged_file_is_named() {
    let s = Service::new();
    let p = s.installed("Fx");
    let file = s.layout().home.join("Downloads/Frost.zip");
    fs::write(&file, b"PK\x03\x04 and no more than that").unwrap();
    let path = file.to_str().unwrap().to_owned();
    let says = |m: &UiMessage| {
        assert_eq!(m.title, "“Frost.zip” is damaged", "{m:?}");
        assert!(!m.body.contains("Frost"), "{m:?}");
    };
    let new = s.ended(&s.app.install(&path, None, false).unwrap());
    says(new.message.as_ref().unwrap());
    let added = s.ended(&s.app.add_to(&p.id, std::slice::from_ref(&path)).unwrap());
    assert_eq!(added.program, Some(p.id.clone()));
    says(added.message.as_ref().unwrap());
    // The program itself has nothing to do with it.
    assert!(s.program(&p.id).problem.is_none());
    if let Err(e) = s.app.inspect(&path) {
        says(&UiMessage::from(&e));
    }
}

#[test]
fn an_installer_for_a_program_that_lacks_something_opens_it() {
    let s = Service::new();
    let p = s.installed("Fx");
    let codec = s.file("codec setup.exe", &Behaviour::default());
    let drop = || {
        s.opened.lock().unwrap().clear();
        s.ended(&working(s.app.drop_on(&p.id, std::slice::from_ref(&codec)).unwrap()));
        s.opened.lock().unwrap().len()
    };
    assert_eq!(drop(), 0, "nobody waits for a program that has not failed");

    let mut failed = s.session(&p);
    failed.file.start.failure = Some(StartFailure {
        said: None,
        exception: None,
        place: None,
        cause: Cause::MissingDll {
            dll: "vcruntime140.dll".into(),
            needed_by: None,
            delayed: false,
        },
    });
    failed.ends(Outcome::Crashed);
    assert_eq!(drop(), 1);
}

#[test]
fn another_program_is_none_of_its_business() {
    let s = Service::new();
    let p = added_folder(&s);
    let other = downloads(&s).join("Tractor");
    write_program(&other.join("Tractor.exe"), &Behaviour::hangs());
    fs::write(other.join("field.dat"), "").unwrap();
    let sorted = s.app.drop_on(&p.id, &[text(&other)]).unwrap();
    assert!(
        matches!(sorted, DropResult::NewProgram | DropResult::Unclear),
        "{sorted:?}"
    );
}

/// Only known once the archive is open: then the job asks, and goes on either way.
#[test]
fn an_archive_with_another_program_asks() {
    let s = Service::new();
    let p = added_folder(&s);
    let folder = downloads(&s).join("zip/Tractor");
    write_program(&folder.join("Tractor.exe"), &Behaviour::hangs());
    fs::write(folder.join("field.dat"), "").unwrap();
    let zip = downloads(&s).join("Tractor.zip");
    let made = std::process::Command::new("/usr/bin/ditto")
        .args(["-c", "-k", "--keepParent", "--norsrc"])
        .args([&folder, &zip])
        .status()
        .unwrap();
    assert!(made.success());
    let job = working(s.app.drop_on(&p.id, &[text(&zip)]).unwrap());
    let asks = s.wait_job(&job, "ask", |j| j.question.is_some() || j.phase.has_ended());
    match asks.question {
        Some(JobQuestion::NewProgram { name } | JobQuestion::Unclear { name }) => assert_eq!(name, "Tractor.zip"),
        other => panic!("{other:?}"),
    }
    s.app.answer_drop(&job, false).unwrap();
    let done = s.done(&job);
    assert_eq!((done.kind, done.program), (UiJobKind::Install, None));
    let new = s.program(&done.added[0]);
    assert!(new.bottle != p.bottle && new.name.contains("Tractor"), "{new:?}");
    assert!(s.app.answer_drop(&job, true).is_err());
}

/// Not after the folder in which it was unpacked.
#[test]
fn what_comes_from_an_archive_has_its_name() {
    let s = Service::new();
    let p = added_folder(&s);
    let folder = downloads(&s).join("zip");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("garden.dat"), "more").unwrap();
    fs::write(folder.join("fmod.dll"), dll(Arch::X64)).unwrap();
    let zip = downloads(&s).join("Moss Garden.zip");
    let made = std::process::Command::new("/usr/bin/ditto")
        .args(["-c", "-k", "--norsrc"])
        .args([&folder, &zip])
        .status()
        .unwrap();
    assert!(made.success());
    let job = working(s.app.drop_on(&p.id, &[text(&zip)]).unwrap());
    let asks = s.wait_job(&job, "ask or end", |j| j.question.is_some() || j.phase.has_ended());
    if asks.question.is_some() {
        s.app.answer_drop(&job, true).unwrap();
    }
    s.done(&job);
    let titles: Vec<_> = s.program(&p.id).additions.into_iter().map(|a| a.title).collect();
    assert_eq!(titles, ["Moss Garden"]);
}

#[test]
fn another_main_program() {
    let s = Service::new();
    let p = added_folder(&s);
    let files = s.app.start_files(&p.id).unwrap();
    let current = p.main_file.clone().unwrap();
    assert!(files.iter().any(|f| f.path == current), "{current}: {files:?}");
    let config = files.iter().find(|f| f.name == "RocketConfig.exe").unwrap();

    let before = s.bottle(&p);
    s.app.set_start_file(&p.id, &config.path).unwrap();
    let now = s.program(&p.id);
    assert_eq!(now.main_file.as_ref(), Some(&config.path));
    let b = s.bottle(&p);
    assert_eq!(b.programs[0].settings, before.programs[0].settings);
    assert_eq!(b.programs[0].name, before.programs[0].name);
    let outside = s.file("Else.exe", &Behaviour::hangs());
    assert_eq!(
        s.app.set_start_file(&p.id, &outside).unwrap_err().code,
        Code::SettingRefused
    );
    let extra = s.app.add_start_file(&p.id, &current).unwrap();
    assert!(!s.program(&extra).shown);
    assert_eq!(s.app.add_start_file(&p.id, &current).unwrap(), extra);
}
