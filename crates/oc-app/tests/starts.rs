//! Programs that do not start: what the app does for them, and what it shows.

mod common;

use common::*;
use oc_app::{Event, GraphicsChooser, GraphicsSet, JobPhase, ProgramView, RunState};
use oc_model::*;
use oc_recover::Starts;
use oc_testkit::{Behaviour, Operation, wait_until};
use std::fs;

/// What the watcher would have written about a program.
struct Known {
    starts: Starts,
    b: BottleFile,
}
impl Known {
    fn of(s: &Service, p: &ProgramView) -> Self {
        Self {
            starts: Starts::new(s.layout().clone()),
            b: s.bottle(p),
        }
    }
    fn change(&self, change: impl FnOnce(&mut StartFile)) {
        self.starts.update(&self.b, &self.b.programs[0], change).unwrap();
    }
    fn read(&self) -> StartFile {
        self.starts.read(&self.b, &self.b.programs[0])
    }
}

fn trial(step: TrialStep, id: FixId, runtime: Option<&str>) -> Trial {
    Trial {
        opening: 7,
        number: 1,
        step,
        since: micros_now(),
        remedy: Remedy {
            id,
            runtime: runtime.map(str::to_owned),
        },
        files: vec!["/Users/me/a.txt".into()],
    }
}
fn missing(dll: &str) -> StartFailure {
    StartFailure {
        said: None,
        exception: None,
        place: None,
        cause: Cause::MissingDll {
            dll: dll.into(),
            needed_by: None,
            delayed: false,
        },
    }
}
fn rules(s: &Service, p: &ProgramView) -> String {
    fs::read_to_string(s.layout().rules(p.bottle.parse().unwrap())).unwrap()
}

#[test]
fn an_attempt_is_one_opening_for_the_person() {
    let s = Service::new();
    let p = s.installed("Fx");
    let known = Known::of(&s, &p);
    let mut first = s.session(&p);
    first.file.acknowledged = true;
    first.ends(Outcome::Crashed);
    known.change(|k| k.trial = Some(trial(TrialStep::Planned, FixId::CompatibleGraphics, None)));
    wait_until("the attempt to be shown", LONG, || s.program(&p.id).fixing);
    let now = s.program(&p.id);
    assert_eq!((now.state, now.problem), (RunState::Starting, None));
    // Nothing of it is a setting yet.
    assert_eq!(now.settings.graphics, "automatic");
    assert_eq!(s.bottle(&p).programs[0], known.b.programs[0]);

    // Stop ends it, whatever the watcher is about to do.
    s.app.stop(&p.id).unwrap();
    assert!(known.read().trial.is_none());
    let now = s.program(&p.id);
    assert!(!now.fixing && now.state == RunState::Idle, "{now:?}");
}

#[test]
fn an_attempt_that_nobody_goes_on_with_ends() {
    let s = Service::new();
    let p = s.installed("Fx");
    let known = Known::of(&s, &p);
    let old = Trial {
        since: micros_now() - 100_000_000,
        ..trial(TrialStep::Running, FixId::CompatibleGraphics, None)
    };
    known.change(|k| k.trial = Some(old));
    wait_until("the end of the attempt", LONG, || known.read().trial.is_none());
    assert!(!rules(&s, &p).contains("wined3d"));
    assert!(!s.program(&p.id).fixing);
}

#[test]
fn a_component_is_installed_and_the_program_opens() {
    let s = Service::new();
    let p = s.installed("Fx");
    let known = Known::of(&s, &p);
    let runtime = oc_help::component_for("vcruntime140.dll", Arch::X64)
        .and_then(oc_help::runtime)
        .unwrap();
    for step in &runtime.steps {
        s.fetcher
            .serve(&step.file.file_name, oc_testkit::Pe::new(Arch::X64).build());
    }
    s.opened.lock().unwrap().clear();
    known.change(|k| k.trial = Some(trial(TrialStep::Installing, FixId::AddRuntime, Some(&runtime.id))));
    wait_until("the program to be opened", LONG, || {
        !s.opened.lock().unwrap().is_empty()
    });
    let (_, arguments) = s.opened.lock().unwrap()[0].clone();
    // As the same opening, with the document it was opened for.
    assert_eq!(arguments, ["--file", "/Users/me/a.txt", "--asked", "7"]);
    let now = known.read().trial.unwrap();
    assert_eq!((now.step, now.opening), (TrialStep::Planned, 7));
    let b = s.bottle(&p);
    assert!(b.runtimes.contains_key(&runtime.id));
    // It is no step of Try a Fix.
    assert!(b.programs[0].fixes.is_empty());
}

/// Some take minutes to install, and more to download.
#[test]
fn a_component_that_takes_long_is_waited_for() {
    let s = Service::new();
    let p = s.installed("Fx");
    let known = Known::of(&s, &p);
    let id = oc_help::component_for("vcruntime140.dll", Arch::X64).unwrap();
    let slow = Behaviour {
        sleep_ms: 4000,
        ..Behaviour::default()
    };
    let installer = fs::read(s.file("slow.exe", &slow)).unwrap();
    for step in &oc_help::runtime(id).unwrap().steps {
        s.fetcher.serve(&step.file.file_name, installer.clone());
    }
    s.opened.lock().unwrap().clear();
    known.change(|k| k.trial = Some(trial(TrialStep::Installing, FixId::AddRuntime, Some(id))));
    let works = || {
        s.app
            .library()
            .unwrap()
            .jobs
            .iter()
            .any(|j| j.phase == JobPhase::Installing)
    };
    wait_until("the installer to run", LONG, works);
    known.change(|k| k.trial.as_mut().unwrap().since -= 100_000_000);
    s.app.refresh();
    wait_until("the end of the installer", LONG, || {
        let now = s.program(&p.id);
        let still = works();
        assert!(!still || (now.fixing && now.state == RunState::Starting), "{now:?}");
        !still
    });
    wait_until("the program to be opened", LONG, || {
        !s.opened.lock().unwrap().is_empty()
    });
}

#[test]
fn a_component_that_cannot_be_had_says_so_and_can_be_tried_again() {
    let s = Service::new();
    let p = s.installed("Fx");
    let known = Known::of(&s, &p);
    let id = oc_help::component_for("vcruntime140.dll", Arch::X64).unwrap();
    let mut first = s.session(&p);
    first.file.start = StartNotes {
        opening: 7,
        failure: Some(missing("vcruntime140.dll")),
        ..StartNotes::default()
    };
    first.file.acknowledged = true;
    first.ends(Outcome::Crashed);
    s.opened.lock().unwrap().clear();
    known.change(|k| k.trial = Some(trial(TrialStep::Installing, FixId::AddRuntime, Some(id))));
    let failed = || {
        let jobs = s.app.library().unwrap().jobs;
        jobs.into_iter().find(|j| j.phase == JobPhase::Failed)
    };
    wait_until("the job to fail", LONG, || failed().is_some());
    let job = failed().unwrap();
    assert_eq!(job.program, Some(p.id.clone()));
    let title = job.message.unwrap().title;
    assert!(
        title.starts_with("Visual C++ ") && title.ends_with(" could not be downloaded"),
        "{title}"
    );
    assert!(known.read().trial.is_none() && !s.program(&p.id).fixing);
    // Whoever looks at the program hears of it as well.
    let problem = s.program(&p.id).problem.unwrap();
    assert_eq!(problem.code, "needs-component");
    assert_eq!(problem.actions[..2], [Action::Retry, Action::AddFile]);
    assert!(problem.title.contains("Visual C++"), "{problem:?}");

    for step in &oc_help::runtime(id).unwrap().steps {
        s.fetcher
            .serve(&step.file.file_name, oc_testkit::Pe::new(Arch::X64).build());
    }
    s.done(&s.app.retry(&job.id, oc_app::RetryWith::Same).unwrap());
    assert_eq!(s.opened.lock().unwrap().len(), 1, "the person waits for the program");
}

/// Nobody is sent to look at the internet when the disk is full.
#[test]
fn why_a_component_could_not_be_added_is_told_as_it_is() {
    let s = Service::new();
    let p = s.installed("Fx");
    let known = Known::of(&s, &p);
    let id = oc_help::component_for("vcruntime140.dll", Arch::X64).unwrap();
    let mut first = s.session(&p);
    first.file.start = StartNotes {
        opening: 7,
        failure: Some(missing("vcruntime140.dll")),
        ..StartNotes::default()
    };
    first.file.acknowledged = true;
    first.ends(Outcome::Crashed);
    s.engine.fail_next(Operation::PlanCommand, Code::DiskFull);
    for step in &oc_help::runtime(id).unwrap().steps {
        s.fetcher
            .serve(&step.file.file_name, oc_testkit::Pe::new(Arch::X64).build());
    }
    known.change(|k| k.trial = Some(trial(TrialStep::Installing, FixId::AddRuntime, Some(id))));
    wait_until("the problem", LONG, || s.program(&p.id).problem.is_some());
    let problem = s.program(&p.id).problem.unwrap();
    assert_eq!(problem.code, "disk-full", "{problem:?}");
    assert_eq!(problem.title, "There is not enough space");
    assert!(!problem.body.contains("internet"), "{problem:?}");
    let ways = [Action::Retry, Action::AddFile, Action::CopyReport, Action::ShowLog];
    assert_eq!(problem.actions, ways);
}

#[test]
fn what_a_program_lacks_is_named() {
    let s = Service::new();
    let p = s.installed("Fx");
    let mut first = s.session(&p);
    first.file.start = StartNotes {
        opening: 7,
        failure: Some(missing("fmod.dll")),
        missing: vec!["fmod.dll".into(), "bink.dll".into()],
        ..StartNotes::default()
    };
    first.ends(Outcome::Crashed);
    s.app.refresh();
    let problem = s.program(&p.id).problem.unwrap();
    assert_eq!(problem.code, "missing-file");
    assert_eq!(problem.missing, ["fmod.dll", "bink.dll"]);
    assert!(
        problem
            .body
            .starts_with("“fmod.dll” and “bink.dll” did not come with it."),
        "{problem:?}"
    );
    assert_eq!(problem.actions[0], Action::AddFile);
    s.app.acknowledge(&p.id).unwrap();
    assert!(s.program(&p.id).problem.is_none());
}

#[test]
fn a_program_that_hangs_is_shown_until_it_goes_on() {
    let s = Service::new();
    let p = s.installed("Fx");
    let mut open = s.session(&p);
    open.shows_window();
    for stuck in [true, false] {
        open.file.start.stuck = stuck;
        open.write();
        s.app.refresh();
        let now = s.program(&p.id);
        assert_eq!(now.state, RunState::Running);
        assert_eq!(
            now.not_responding.map(|m| m.code),
            stuck.then(|| "not-responding".into())
        );
        assert!(now.problem.is_none());
    }
    // Its window was closed. That is only said: it may be at work.
    open.file.start.no_window = true;
    open.write();
    s.app.refresh();
    let now = s.program(&p.id);
    assert_eq!(now.state, RunState::Running);
    let note = now.not_responding.unwrap();
    assert_eq!(
        (note.code.as_str(), &note.actions[..]),
        ("open-without-window", &[Action::Stop, Action::CopyReport][..])
    );
    open.file.start.no_window = false;
    open.file.start.no_picture = true;
    open.write();
    s.app.refresh();
    let question = s.program(&p.id).not_responding.unwrap();
    assert_eq!(
        (question.code.as_str(), question.actions[0]),
        ("no-picture", Action::TryFix)
    );
}

/// The watcher closes a Steam that hangs and opens it again, also while this app is not there.
#[test]
fn a_start_that_hangs_is_told_from_one_that_waits_for_an_answer() {
    let s = Service::new();
    let p = s.installed("Fx");
    let look = || {
        s.app.refresh();
        let now = s.program(&p.id);
        (now.state, now.reopening, now.not_responding, now.problem.is_some())
    };
    let questions = || {
        let is_one = |e: &&Event| matches!(e, Event::Problem { message, .. } if message.code == "start-stalled");
        s.heard.all().iter().filter(is_one).count()
    };
    let mut first = s.session(&p);
    first.shows_window();
    first.file.start = StartNotes {
        opening: 7,
        hung: true,
        ..StartNotes::default()
    };
    first.write();
    assert_eq!(look(), (RunState::Starting, true, None, false), "it is being closed");
    first.file.acknowledged = true;
    first.ends(Outcome::NoWindow);
    assert_eq!(
        look(),
        (RunState::Starting, true, None, false),
        "nothing runs for a moment"
    );

    let mut second = s.session(&p);
    second.file.start = StartNotes {
        opening: 7,
        again: true,
        ..StartNotes::default()
    };
    second.write();
    assert_eq!(look(), (RunState::Starting, true, None, false));
    assert_eq!(questions(), 0);

    let mut stalls = |stalled| {
        second.file.start.stalled = stalled;
        second.write();
        look()
    };
    let (_, reopening, question, problem) = stalls(Some(Stall::Quiet));
    let question = question.unwrap();
    assert!(!reopening && !problem);
    assert!(
        question.body.contains("has already opened it again once"),
        "{question:?}"
    );
    let ways = [Action::KeepWaiting, Action::OpenAgain, Action::CopyReport];
    assert_eq!(question.actions, ways);
    look();
    wait_until("the question", LONG, || questions() > 0);
    s.app.keep_waiting(&p.id).unwrap();
    assert_eq!(look().2, None);
    // It has gone on for a while.
    assert_eq!(stalls(None).2, None);
    let question = stalls(Some(Stall::Updating)).2.unwrap();
    assert!(question.body.contains("best to keep waiting"), "{question:?}");
    wait_until("the second question", LONG, || questions() > 1);
    // Each was asked once.
    assert_eq!(questions(), 2);

    stalls(None);
    second.shows_window();
    assert_eq!(look(), (RunState::Running, false, None, false));
}

#[test]
fn open_again_is_a_new_opening() {
    let s = Service::new();
    let p = s.installed("Fx");
    let mut open = s.session(&p);
    open.file.start.stalled = Some(Stall::Quiet);
    open.write();
    s.app.refresh();
    let stopped = s.layout().stopping(p.bottle.parse().unwrap());
    let before = micros_now();
    s.app.open_again(&p.id).unwrap();
    assert!(stopped.exists());
    let opened = s.opened.lock().unwrap().clone();
    let [(_, arguments)] = &opened[..] else {
        panic!("{opened:?}")
    };
    let [name, asked] = &arguments[..] else {
        panic!("{arguments:?}")
    };
    assert!(name == "--asked" && asked.parse::<u64>().unwrap() > before);
}

/// The watcher keeps what has helped.
fn helped(s: &Service, p: &ProgramView) {
    let store = oc_bottles::Store::new(s.layout().clone());
    store
        .update(p.bottle.parse().unwrap(), &mut |b| {
            let id = b.programs[0].id;
            let remedy = Remedy {
                id: FixId::CompatibleGraphics,
                runtime: None,
            };
            oc_help::apply(&remedy, b, id, &[]);
            b.programs[0].fixed_by_itself = true;
            Ok(())
        })
        .unwrap();
    Known::of(s, p).change(|k| k.announce = Some(Graphics::Compatible));
    s.app.refresh();
}

/// Undoing what is left of the fixes does not touch what the person has chosen since, even when a fix had set the same before.
#[test]
fn a_choice_outlives_the_fixes_that_are_left() {
    let s = Service::new();
    let p = s.installed("Fx");
    let store = oc_bottles::Store::new(s.layout().clone());
    let change = |work: &dyn Fn(&mut BottleFile, ProgramId)| {
        let changed = &mut |b: &mut BottleFile| {
            let id = b.programs[0].id;
            work(b, id);
            Ok(())
        };
        store.update(p.bottle.parse().unwrap(), changed).unwrap();
        s.app.refresh();
    };
    change(&|b, program| {
        for id in [FixId::ExactMaths, FixId::CompatibleGraphics] {
            oc_help::apply(&Remedy { id, runtime: None }, b, program, &[]);
        }
    });
    for graphics in ["alternative", "compatible"] {
        let mut settings = s.program(&p.id).settings;
        settings.graphics = graphics.into();
        s.app.save_settings(&p.id, settings).unwrap();
    }
    s.app.undo_fixes(&p.id).unwrap();
    let program = &s.bottle(&p).programs[0];
    assert_eq!(program.settings.graphics, Graphics::Compatible);
    assert!(program.fixes.is_empty());
}

#[test]
fn what_has_helped_is_automatic_and_told_once() {
    let s = Service::new();
    let p = s.installed("Fx");
    helped(&s, &p);
    let now = s.program(&p.id);
    let used = now.graphics_in_use.unwrap();
    assert_eq!(
        (used.set, used.chosen_by),
        (GraphicsSet::Compatible, GraphicsChooser::AfterFailedStart)
    );
    assert_eq!(now.settings.graphics, "automatic");
    assert!(now.news.is_some());
    s.app.seen_news(&p.id).unwrap();
    assert!(s.program(&p.id).news.is_none());

    // Whoever changes something else has not chosen the graphics.
    let mut settings = now.settings.clone();
    settings.performance_overlay = true;
    s.app.save_settings(&p.id, settings.clone()).unwrap();
    let b = s.bottle(&p);
    assert_eq!(b.programs[0].settings.graphics, Graphics::Compatible);
    assert!(b.programs[0].fixed_by_itself);

    settings.graphics = "alternative".into();
    s.app.save_settings(&p.id, settings).unwrap();
    let used = s.program(&p.id).graphics_in_use.unwrap();
    assert_eq!(
        (used.set, used.chosen_by),
        (GraphicsSet::Alternative, GraphicsChooser::Person)
    );
}

/// The setting stays, and holds again when the program gets a newer engine.
#[test]
fn only_an_engine_that_has_the_alternative_graphics_offers_them() {
    let s = Service::new();
    let p = s.installed("Fx");
    let mut settings = p.settings.clone();
    settings.graphics = "alternative".into();
    s.app.save_settings(&p.id, settings).unwrap();
    let store = oc_bottles::Store::new(s.layout().clone());
    let bottle = s.bottle(&p).id;
    for (engine, has, set, by) in [
        (
            "mach9-0.9.0-rc.1",
            true,
            GraphicsSet::Alternative,
            GraphicsChooser::Person,
        ),
        ("mach9-0.4.0", false, GraphicsSet::Usual, GraphicsChooser::Automatic),
        (
            "mach9-0.9.0-rc.1",
            true,
            GraphicsSet::Alternative,
            GraphicsChooser::Person,
        ),
    ] {
        let change = &mut |b: &mut BottleFile| {
            b.engine = EngineId(engine.into());
            Ok(())
        };
        store.update(bottle, change).unwrap();
        s.app.refresh();
        let now = s.program(&p.id);
        let used = now.graphics_in_use.unwrap();
        assert_eq!(
            (now.has_alternative_graphics, used.set, used.chosen_by),
            (has, set, by),
            "{engine}"
        );
        assert_eq!(now.settings.graphics, "alternative", "{engine}");
    }
}

#[test]
fn what_is_taken_back_is_not_tried_again() {
    let s = Service::new();
    let p = s.installed("Fx");
    let before = s.bottle(&p).programs[0].clone();
    helped(&s, &p);
    s.app.undo_fixes(&p.id).unwrap();
    assert_eq!(s.bottle(&p).programs[0], before);
    let known = Known::of(&s, &p).read();
    assert_eq!(known.declined.len(), 1);
    assert!(known.announce.is_none());
}

#[test]
fn a_restart_is_wanted_only_while_something_differs() {
    let s = Service::new();
    let p = s.installed("Fx");
    let b = s.bottle(&p);
    let mut open = s.session(&p);
    open.file.start.settings = oc_recover::settings_digest(&b, &b.programs[0]);
    open.shows_window();
    let overlay = |on| {
        let mut settings = s.program(&p.id).settings;
        settings.performance_overlay = on;
        s.app.save_settings(&p.id, settings).unwrap();
        s.app.refresh();
        s.program(&p.id).restart_needed
    };
    assert!(overlay(true));
    assert!(!overlay(false));
}
