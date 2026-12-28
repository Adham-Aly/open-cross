//! Set-up files that came with a program, and programs without their files.

mod common;

use common::*;
use oc_app::DropLook;
use oc_model::*;
use oc_testkit::{Behaviour, Pe, wait_until, write_program};
use std::fs;

#[test]
fn set_up_files_run_together_and_then_the_program_opens() {
    let s = Service::new();
    let folder = s.layout().home.join("Downloads/Rocket");
    write_program(&folder.join("Rocket.exe"), &Behaviour::hangs());
    write_program(&folder.join("redist/oalinst.exe"), &Behaviour::default());
    let broken = Behaviour {
        exit: 5,
        ..Behaviour::default()
    };
    write_program(&folder.join("redist/PhysX_setup.exe"), &broken);
    let job = s.app.install(folder.to_str().unwrap(), None, false).unwrap();
    let asked = s.wait_job(&job, "ask or end", |j| !j.choices.is_empty() || j.phase.has_ended());
    if let Some(main) = asked.choices.iter().find(|c| c.name == "Rocket.exe") {
        s.app.choose_programs(&job, std::slice::from_ref(&main.path)).unwrap();
    }
    let p = s.program(&s.done(&job).added[0]);

    s.session(&p).ends(Outcome::NoWindow);
    wait_until("the set-up files", LONG, || {
        let p = s.program(&p.id);
        p.setup_files == 2 && p.problem.is_some()
    });
    let problem = s.program(&p.id).problem.unwrap();
    assert!(problem.actions.contains(&Action::RunSetupFiles), "{problem:?}");
    let last = [Action::CopyReport, Action::ShowLog];
    assert!(problem.actions.ends_with(&last), "{problem:?}");

    let files = s.app.setup_files(&p.id).unwrap();
    let names: Vec<_> = files.iter().map(|f| (f.description.as_str(), f.was_run)).collect();
    assert_eq!(
        names,
        [("PhysX_setup.exe · redist", false), ("oalinst.exe · redist", false)]
    );
    s.opened.lock().unwrap().clear();
    let paths: Vec<String> = files.into_iter().map(|f| f.path).collect();
    let done = s.done(&s.app.run_setup_files(&p.id, &paths).unwrap());
    let note = done.message.unwrap();
    assert_eq!(note.code, "setup-incomplete");
    assert!(
        note.body.starts_with("“PhysX_setup.exe” reported a problem."),
        "{note:?}"
    );
    assert_eq!(s.opened.lock().unwrap().len(), 1, "it opens by itself");
    let run: Vec<bool> = s.app.setup_files(&p.id).unwrap().iter().map(|f| f.was_run).collect();
    assert_eq!(run, [false, true]);

    // Whoever helps sees what was tried, also when the first one worked and a later one did not.
    s.session(&p).ends(Outcome::Crashed);
    wait_until("the end", LONG, || s.program(&p.id).problem.is_some());
    let failed = s.ended(&s.app.run_setup_files(&p.id, &paths[..1]).unwrap());
    let message = failed.message.unwrap();
    assert_eq!(message.title, "PhysX_setup.exe was not installed");
    assert!(
        message
            .body
            .ends_with("Rocket may work without it, so you can open it all the same."),
        "{message:?}"
    );
    let report = s.app.report(&p.id).unwrap();
    let installs = report.split("\nInstalls:\n").nth(1).unwrap();
    let installs = installs.split("\n\n").next().unwrap();
    for wanted in [
        "  Rocket from Rocket\n",
        "PhysX_setup.exe: InstallerFailed: ",
        "oalinst.exe",
        "ended: exit code 5",
    ] {
        assert!(installs.contains(wanted), "{wanted:?} is missing in\n{report}");
    }
    assert!(!report.contains(s.home.path().to_str().unwrap()), "{report}");
}

/// The person chose a launcher that ends at once.
#[test]
fn another_file_of_the_folder_is_offered() {
    let s = Service::new();
    let folder = s.layout().home.join("Downloads/Iron Tide");
    write_program(&folder.join("IronTide.exe"), &Behaviour::default());
    write_program(&folder.join("bin/tide_client.exe"), &Behaviour::hangs());
    let job = s.app.install(folder.to_str().unwrap(), None, false).unwrap();
    let asked = s.wait_job(&job, "ask", |j| !j.choices.is_empty());
    let chosen = asked.choices.iter().find(|c| c.name == "IronTide.exe").unwrap();
    s.app.choose_programs(&job, std::slice::from_ref(&chosen.path)).unwrap();
    let p = s.program(&s.done(&job).added[0]);
    s.session(&p).ends(Outcome::NoWindow);
    s.app.look_closely(&p.id).unwrap();
    s.app.refresh();
    let problem = s.program(&p.id).problem.unwrap();
    assert_eq!(problem.actions[0], Action::ChooseProgram, "{problem:?}");
}

/// Each file that did not start is left out of the advice, until none is left.
#[test]
fn a_main_file_that_did_not_start_is_not_recommended_again() {
    let s = Service::new();
    let folder = s.layout().home.join("Downloads/Iron Tide");
    write_program(&folder.join("IronTide.exe"), &Behaviour::default());
    write_program(&folder.join("bin/tide_client.exe"), &Behaviour::hangs());
    write_program(&folder.join("old/tide_classic.exe"), &Behaviour::hangs());
    let job = s.app.install(folder.to_str().unwrap(), None, false).unwrap();
    let asked = s.wait_job(&job, "ask", |j| !j.choices.is_empty());
    let chosen = asked.choices.iter().find(|c| c.name == "IronTide.exe").unwrap();
    assert!(chosen.is_best, "{:?}", asked.choices);
    s.app.choose_programs(&job, std::slice::from_ref(&chosen.path)).unwrap();
    let id = s.program(&s.done(&job).added[0]).id;
    let best = || {
        let files = s.app.start_files(&id).unwrap();
        files.into_iter().find(|f| f.is_best)
    };
    assert_eq!(best().unwrap().name, "IronTide.exe");

    let mut failed = vec!["IronTide.exe".to_owned()];
    for _ in 0..2 {
        s.session(&s.program(&id)).ends(Outcome::NoWindow);
        s.app.look_closely(&id).unwrap();
        s.app.refresh();
        let now = s.program(&id);
        assert!(now.ways.contains(&Action::ChooseProgram), "{failed:?}: {:?}", now.ways);
        // Whoever closes the message finds the way there all the same.
        s.app.acknowledge(&id).unwrap();
        let next = best().unwrap();
        assert!(!failed.contains(&next.name), "{failed:?}: {next:?}");
        s.app.set_start_file(&id, &next.path).unwrap();
        let now = s.program(&id);
        assert!(
            now.problem.is_none(),
            "that was about the other file: {:?}",
            now.problem
        );
        assert_eq!(best().map(|f| f.name), Some(next.name.clone()), "it has not failed yet");
        failed.push(next.name);
    }
    s.session(&s.program(&id)).ends(Outcome::NoWindow);
    s.app.look_closely(&id).unwrap();
    s.app.refresh();
    let now = s.program(&id);
    assert!(best().is_none(), "{:?}", best());
    assert!(!now.ways.contains(&Action::ChooseProgram), "{:?}", now.ways);
    let problem = now.problem.unwrap();
    assert!(!problem.actions.contains(&Action::ChooseProgram), "{problem:?}");

    // Who takes one of them all the same may well know why.
    let first = s.app.start_files(&id).unwrap();
    let first = first.iter().find(|f| f.name == "IronTide.exe").unwrap();
    s.app.set_start_file(&id, &first.path).unwrap();
    assert_eq!(best().unwrap().name, "IronTide.exe");
}

/// A program that was taken out of its folder is told so, and can be added all the same.
#[test]
fn a_program_without_its_files() {
    let s = Service::new();
    let file = s.layout().home.join("Downloads/Rocket.exe");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, Pe::new(Arch::X64).imports("engine.dll").build()).unwrap();
    let path = file.to_str().unwrap();
    let offer = s.app.inspect(path).unwrap();
    assert_eq!((offer.missing, offer.blocked), (vec!["engine.dll".to_owned()], false));
    assert_eq!(s.app.look(&[path.into()]), DropLook::App);
    let done = s.done(&s.app.install(path, None, false).unwrap());
    assert_eq!(done.added.len(), 1);
}
