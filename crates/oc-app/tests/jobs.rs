//! Installs and the engine's set-up, as the interface sees them.

mod common;

use common::*;
use oc_app::{Event, JobPhase, JobQuestion, Password, RetryWith, UiJobKind};
use oc_model::*;
use oc_testkit::{Behaviour, Operation, wait_until, write_program};
use std::{
    fs,
    path::Path,
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

fn slow(name: &str, ms: u64) -> Behaviour {
    Behaviour {
        sleep_ms: ms,
        ..Behaviour::installs(name, Behaviour::hangs())
    }
}
fn code(job: &oc_app::JobView) -> &str {
    job.message.as_ref().map_or("", |m| &m.code)
}

#[test]
fn an_install_becomes_a_program() {
    let s = Service::new();
    let file = s.file("Fx Setup.exe", &Behaviour::installs("Fx", Behaviour::hangs()));
    let id = s.app.install(&file, None, false).unwrap();
    assert!(s.job(&id).is_some(), "the job is there at once");
    let job = s.done(&id);
    assert_eq!(
        (job.kind, job.can_cancel, job.icon_path),
        (UiJobKind::Install, false, None)
    );

    let p = s.program(&job.added[0]);
    assert_eq!((p.name.as_str(), p.shown, p.can_undo_install), ("Fx", true, false));
    assert!(
        p.launcher_path
            .as_deref()
            .is_some_and(|l| l.ends_with("launchers/Fx.app"))
    );
    wait_until("the end to be told", LONG, || {
        s.heard.phases(&id).last() == Some(&JobPhase::Done)
    });
    let phases = s.heard.phases(&id);
    assert!(phases.contains(&JobPhase::Installing), "{phases:?}");
    assert!(s.heard.all().contains(&Event::LibraryChanged));
    assert_eq!(s.jobs_left(), 0);

    // Sizes come later, without being asked for again.
    wait_until("the sizes", LONG, || s.program(&p.id).size_bytes.is_some_and(|n| n > 0));
}

/// Otherwise the person sees it twice for a moment, and the new one cannot be opened yet.
#[test]
fn a_new_program_and_the_end_of_its_job_come_together() {
    let s = Arc::new(Service::new());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let look = {
        let (weak, seen) = (Arc::downgrade(&s), seen.clone());
        move || {
            let Some(s) = weak.upgrade() else { return };
            // The watcher may look at the files at any moment.
            s.app.refresh();
            let library = s.app.library().unwrap();
            let done = library.jobs.iter().filter(|j| j.phase == JobPhase::Done).count();
            seen.lock().unwrap().push((library.programs.len(), done));
        }
    };
    s.heard.listen({
        let look = look.clone();
        move |_| look()
    });
    for file in [
        s.file("Fx setup.exe", &slow("Fx", 100)),
        s.file("Tool.exe", &Behaviour::hangs()),
    ] {
        let id = s.app.install(&file, None, false).unwrap();
        while !s.job(&id).unwrap().phase.has_ended() {
            look();
        }
        s.done(&id);
        look();
    }
    s.heard.listen(|_| {});
    for (programs, done) in seen.lock().unwrap().iter() {
        assert_eq!(programs, done, "programs and finished jobs");
    }
    assert_eq!(s.programs().len(), 2);
}

#[test]
fn two_work_and_the_others_wait() {
    let s = Service::new();
    let files: Vec<_> = (0..4)
        .map(|n| s.file(&format!("a{n} setup.exe"), &slow(&format!("P{n}"), 700)))
        .collect();
    let ids: Vec<_> = files.iter().map(|f| s.app.install(f, None, false).unwrap()).collect();
    let mut most = 0;
    wait_until("all four", LONG, || {
        let jobs = s.app.library().unwrap().jobs;
        let works = jobs
            .iter()
            .filter(|j| !j.phase.has_ended() && j.phase != JobPhase::Waiting)
            .count();
        most = most.max(works);
        ids.iter()
            .all(|id| jobs.iter().any(|j| j.id == *id && j.phase == JobPhase::Done))
    });
    assert_eq!(most, 2);
    assert_eq!(s.programs().len(), 4);
}

#[test]
fn jobs_of_one_bottle_follow_each_other() {
    let s = Service::new();
    let p = s.installed("Base");
    let one = s
        .app
        .install(&s.file("one setup.exe", &slow("One", 500)), Some(&p.bottle), false)
        .unwrap();
    let two = s
        .app
        .install(&s.file("two setup.exe", &slow("Two", 0)), Some(&p.bottle), false)
        .unwrap();
    // Another bottle does not wait for them.
    let other = s
        .app
        .install(&s.file("three setup.exe", &slow("Three", 0)), None, false)
        .unwrap();
    s.wait_job(&one, "work", |j| j.phase == JobPhase::Installing);
    assert_eq!(s.job(&two).unwrap().phase, JobPhase::Waiting);
    for id in [&other, &one, &two] {
        s.done(id);
    }
    let names: Vec<_> = s.bottle(&p).programs.into_iter().map(|p| p.name).collect();
    assert_eq!(names, ["Base", "One", "Two"]);
}

#[test]
fn cancelled_jobs_leave_nothing() {
    let s = Service::new();
    let hanging = s.file("hanging setup.exe", &Behaviour::hangs());
    let ids: Vec<_> = (0..3).map(|_| s.app.install(&hanging, None, false).unwrap()).collect();
    s.wait_job(&ids[1], "work", |j| j.phase == JobPhase::Installing && j.can_cancel);
    assert_eq!(s.job(&ids[2]).unwrap().phase, JobPhase::Waiting);

    // One that waits, then two that work.
    for id in ids.iter().rev() {
        s.app.cancel(id).unwrap();
        assert_eq!(s.ended(id).phase, JobPhase::Cancelled);
        s.app.cancel(id).unwrap();
    }
    assert_eq!(fs::read_dir(s.layout().bottles()).unwrap().count(), 0);
    assert_eq!(s.jobs_left(), 0);
    assert!(s.programs().is_empty());
}

/// Wherever the cancellation hits, the job ends as cancelled with nothing left, or it was too late and everything is there.
#[test]
fn cancelling_at_any_moment_is_all_or_nothing() {
    let s = Service::new();
    let file = s.file("Fx setup.exe", &slow("Fx", 60));
    // One in full tells how long it takes on this Mac now. The moments are close together at the beginning.
    let begin = Instant::now();
    let whole = s.done(&s.app.install(&file, None, false).unwrap());
    let time = begin.elapsed();
    s.app.remove(&whole.added[0]).unwrap();
    let mut results = [0, 0];
    for step in 0..=13_u32 {
        let id = s.app.install(&file, None, false).unwrap();
        thread::sleep(time * step.pow(2) / 144);
        if step == 13 {
            s.ended(&id);
        }
        s.app.cancel(&id).unwrap();
        let job = s.ended(&id);
        assert_eq!(s.jobs_left(), 0);
        if job.phase == JobPhase::Done {
            results[1] += 1;
            s.app.remove(&job.added[0]).unwrap();
        } else {
            assert_eq!(job.phase, JobPhase::Cancelled, "{:?}", job.message);
            results[0] += 1;
        }
        assert!(s.programs().is_empty());
        assert_eq!(fs::read_dir(s.layout().bottles()).unwrap().count(), 0);
    }
    assert!(results[0] > 0 && results[1] > 0, "the test needs both: {results:?}");
}

#[test]
fn a_failed_job_can_be_tried_again() {
    let s = Service::new();
    let file = s.file("Fx setup.exe", &Behaviour::exits(5));
    let id = s.app.install(&file, None, false).unwrap();
    let job = s.ended(&id);
    assert_eq!((job.phase, code(&job)), (JobPhase::Failed, "installer-failed"));
    let message = job.message.unwrap();
    assert!(message.body.contains("error 5"), "{}", message.body);
    // What is opened for the person can be handed on: the log itself names their home folder.
    let read = |log: &str| fs::read_to_string(log).unwrap();
    let home = s.home.path().to_str().unwrap();
    let shown = s.app.log_path(&id).unwrap().unwrap();
    assert!(read(&message.log_path.unwrap()).contains(home));
    assert!(
        read(&shown).contains("\nended: exit code 5") && !read(&shown).contains(home),
        "{shown}"
    );
    let report = s.app.report(&id).unwrap();
    assert!(
        report.contains("installer-failed") && !report.contains(s.home.path().to_str().unwrap()),
        "{report}"
    );

    for wanted in ["\nEngine: ", "\nmacOS: 2", "\nSteps:\n  > ", "\n  ended: "] {
        assert!(report.contains(wanted), "{wanted:?} is missing in\n{report}");
    }

    // The person has got a better file at the same place.
    write_program(file.as_ref(), &Behaviour::installs("Fx", Behaviour::hangs()));
    let again = s.app.retry(&id, RetryWith::Same).unwrap();
    assert!(s.job(&id).is_none(), "the new job takes its place");
    s.done(&again);
    s.app.dismiss_job(&again).unwrap();
    assert!(s.app.library().unwrap().jobs.is_empty());
    assert_eq!(s.app.dismiss_job(&again).unwrap_err().code, Code::NotFound);
}

#[test]
fn show_the_installer_cancels_first() {
    let s = Service::new();
    let id = s
        .app
        .install(&s.file("x setup.exe", &Behaviour::hangs()), None, false)
        .unwrap();
    s.wait_job(&id, "work", |j| j.phase == JobPhase::Installing);
    let again = s.app.retry(&id, RetryWith::ShowInstaller).unwrap();
    let job = s.wait_job(&again, "work", |j| j.phase == JobPhase::Installing);
    assert!(job.installer_visible);
    wait_until("the old job to go", LONG, || s.job(&id).is_none());
    s.app.cancel(&again).unwrap();
    s.ended(&again);
}

#[test]
fn a_busy_bottle_is_stopped_when_asked() {
    let s = Service::new();
    let p = s.installed("Base");
    let tree = s.layout().tree(p.bottle.parse().unwrap(), 1);
    let (engine, bottle) = (s.engine.clone(), s.bottle(&p));
    let running = thread::spawn({
        let shared = oc_bottles::Store::new(s.layout().clone())
            .lock_shared(bottle.id, Duration::ZERO)
            .unwrap();
        move || {
            let command = [r"C:\Program Files\Base\Base.exe".to_owned()];
            let plan = engine.plan_command(&bottle, 1, &command, &[]).unwrap();
            let done = engine.run(&plan, None);
            drop(shared);
            done
        }
    });
    s.engine.wait_for(&tree, "Base.exe");
    let file = s.file("Add setup.exe", &Behaviour::installs("Add", Behaviour::hangs()));
    let id = s.app.install(&file, Some(&p.bottle), false).unwrap();
    let job = s.ended(&id);
    assert_eq!(code(&job), "bottle-busy");
    let again = s.app.retry(&id, RetryWith::StopFirst).unwrap();
    s.done(&again);
    running.join().unwrap().unwrap();
    assert!(s.engine.running(&tree).is_empty());
}

#[test]
fn asks_which_program_and_takes_the_answer() {
    let s = Service::new();
    for name in ["Alpha.exe", "Beta.exe"] {
        s.file(&format!("Game/{name}"), &Behaviour::hangs());
    }
    let folder = s.layout().home.join("Downloads/Game");
    let folder = folder.to_str().unwrap();
    let asks = || {
        let id = s.app.install(folder, None, false).unwrap();
        let job = s.wait_job(&id, "ask", |j| !j.choices.is_empty());
        assert!(job.can_cancel && !job.phase.has_ended());
        (id, job.choices)
    };
    let (id, choices) = asks();
    let names: Vec<_> = choices.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Alpha.exe", "Beta.exe"]);
    assert!(s.app.choose_programs(&id, &["/etc/passwd".into()]).is_err());
    assert!(s.app.choose_programs(&id, &[]).is_err());
    s.app
        .choose_programs(&id, std::slice::from_ref(&choices[1].path))
        .unwrap();
    let job = s.done(&id);
    let target = s.bottle(&s.program(&job.added[0])).programs[0].target.clone();
    assert!(matches!(target, Target::Windows { path } if path.ends_with(r"\Beta.exe")));
    // The other one of the folder is listed, but not shown.
    let library = || s.programs().into_iter().map(|p| (p.name, p.shown)).collect::<Vec<_>>();
    let both = [("Alpha".to_owned(), false), ("Beta".to_owned(), true)];
    assert_eq!(library(), both);

    // "Remove" in the message is `dismiss_job`; it puts everything back.
    let (id, _) = asks();
    s.app.dismiss_job(&id).unwrap();
    wait_until("the job to go", LONG, || s.job(&id).is_none() && s.jobs_left() == 0);
    assert_eq!(library(), both);
}

/// No file below `folder`, by its content or its name, tells `secret`.
fn assert_unknown(secret: &str, folder: &Path) {
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        assert!(!entry.file_name().to_string_lossy().contains(secret), "{entry:?}");
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            assert_unknown(secret, &entry.path());
        } else if kind.is_file() {
            let content = fs::read(entry.path()).unwrap();
            let mut parts = content.windows(secret.len());
            assert!(!parts.any(|part| part == secret.as_bytes()), "{entry:?}");
        }
    }
}

#[test]
fn asks_for_the_password_of_an_archive_and_keeps_it_nowhere() {
    const SECRET: &str = "correct horse battery";
    let s = Service::new();
    s.file("Cave/Cave.exe", &Behaviour::hangs());
    let downloads = s.layout().home.join("Downloads");
    let zipped = Command::new("/usr/bin/zip")
        .args(["-qr", "-P", SECRET, "Cave.zip", "Cave"])
        .current_dir(&downloads)
        .status();
    assert!(zipped.unwrap().success());
    let archive = downloads.join("Cave.zip");
    let question = |wrong| {
        let archive = "Cave.zip".into();
        Some(JobQuestion::Password { archive, wrong })
    };
    let asks = || {
        let id = s.app.install(archive.to_str().unwrap(), None, false).unwrap();
        let job = s.wait_job(&id, "ask", |j| j.question.is_some() || j.phase.has_ended());
        assert!(job.can_cancel && job.question == question(false), "{job:?}");
        id
    };
    let answer = |id: &str, word: &str| s.app.answer_password(id, Password::new(word.into()));

    let id = asks();
    answer(&id, "wrong battery").unwrap();
    s.wait_job(&id, "ask again", |j| j.question == question(true));
    answer(&id, SECRET).unwrap();
    let job = s.done(&id);
    assert_eq!(s.program(&job.added[0]).name, "Cave");
    assert!(answer(&id, SECRET).is_err(), "nobody asks any more");
    for secret in [SECRET, "wrong battery"] {
        assert_unknown(secret, s.home.path());
        assert!(!format!("{:?}{:?}", s.heard.all(), s.job(&id)).contains(secret));
    }

    let id = asks();
    s.app.cancel(&id).unwrap();
    assert_eq!(s.ended(&id).phase, JobPhase::Cancelled);
    wait_until("nothing to be left", LONG, || s.jobs_left() == 0);
    assert_eq!(s.programs().len(), 1);
}

#[test]
fn installs_wait_for_the_engine() {
    let s = Service::without_engine();
    let file = s.file("Fx setup.exe", &Behaviour::installs("Fx", Behaviour::hangs()));
    let early = s.app.install(&file, None, false).unwrap();
    let job = s.ended(&early);
    assert_eq!(code(&job), "engine-missing");
    assert!(job.message.unwrap().body.contains("295\u{a0}MB"));
    assert!(matches!(
        s.app.library().unwrap().engine,
        oc_app::EngineView::Missing { .. }
    ));

    let hold = s.setup_hold.clone();
    let hold = hold.lock().unwrap();
    let setup = s.app.set_up_engine(None).unwrap();
    assert_eq!(
        s.app.set_up_engine(None).unwrap(),
        setup,
        "there is one set-up at a time"
    );
    let job = s.wait_job(&setup, "download", |j| j.phase == JobPhase::Downloading);
    assert_eq!(
        (job.kind, job.detail.as_str()),
        (UiJobKind::Setup, "120 of 295\u{a0}MB")
    );
    let install = s.app.retry(&early, RetryWith::Same).unwrap();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(s.job(&install).unwrap().phase, JobPhase::Waiting);
    drop(hold);
    s.done(&setup);
    s.done(&install);
    let ready = oc_app::EngineView::Ready {
        version: "fake-1".into(),
    };
    wait_until("the engine to be ready", LONG, || {
        s.app.library().unwrap().engine == ready
    });
}

#[test]
fn a_local_file_replaces_the_download() {
    let s = Service::without_engine();
    let missing = s.app.set_up_engine(Some("/nowhere/engine.tar.xz")).unwrap();
    let failed = s.ended(&missing);
    assert_eq!(code(&failed), "engine-download");
    assert!(failed.message.unwrap().actions.contains(&Action::CopyReport));
    let report = s.app.report(&missing).unwrap();
    assert!(report.contains("engine-download"), "{report}");
    let file = s.file("engine.tar.xz", &Behaviour::default());
    s.done(&s.app.retry(&missing, RetryWith::LocalFile { path: file }).unwrap());
}

/// An event may call any function but `close`, and none of them may wait for the thread it runs on.
#[test]
fn events_may_call_back() {
    let s = Service::new();
    let app = Arc::new(s);
    let weak = Arc::downgrade(&app);
    let calls = Arc::new(Mutex::new(0));
    app.heard.listen({
        let calls = calls.clone();
        move |event| {
            let Some(s) = weak.upgrade() else { return };
            let library = s.app.library().unwrap();
            if let Event::Job(job) = event {
                s.app.cancel(&job.id).ok();
            }
            for p in library.programs {
                s.app.set_shown(&p.id, true).unwrap();
                s.app.stop(&p.id).unwrap();
            }
            s.app.storage().unwrap();
            *calls.lock().unwrap() += 1;
        }
    });
    let id = app
        .app
        .install(&app.file("x setup.exe", &Behaviour::hangs()), None, false)
        .unwrap();
    assert_eq!(app.ended(&id).phase, JobPhase::Cancelled);
    wait_until("events", LONG, || *calls.lock().unwrap() > 1);
    app.heard.listen(|_| {});
}

/// Everything at once on the same bottles. The end has to be the same as one after the other.
#[test]
fn install_rename_and_stop_at_the_same_time() {
    let s = Service::new();
    let p = s.installed("Base");
    let extra = s.file("Extra setup.exe", &slow("Extra", 300));
    let new = s.file("New setup.exe", &slow("New", 100));
    let end = Instant::now() + Duration::from_millis(900);
    thread::scope(|t| {
        t.spawn(|| s.done(&s.app.install(&extra, Some(&p.bottle), false).unwrap()));
        t.spawn(|| s.done(&s.app.install(&new, None, false).unwrap()));
        t.spawn(|| {
            for n in 0.. {
                s.app.rename(&p.id, &format!("Name {n}")).unwrap();
                if Instant::now() > end {
                    return s.app.rename(&p.id, "Last").unwrap();
                }
            }
        });
        t.spawn(|| {
            while Instant::now() < end {
                s.app.stop(&p.id).unwrap();
                s.app.library().unwrap();
            }
        });
        t.spawn(|| {
            let mut settings = p.settings.clone();
            settings.high_resolution = false;
            while Instant::now() < end {
                s.app.save_settings(&p.id, settings.clone()).unwrap();
            }
        });
    });
    let b = s.bottle(&p);
    let names: Vec<_> = b.programs.iter().map(|p| p.name.as_str()).collect();
    assert_eq!((names, b.high_resolution), (vec!["Last", "Extra"], false));
    let rules = fs::read_to_string(s.layout().rules(b.id)).unwrap();
    assert!(rules.contains("Last:") && rules.contains("Extra:"), "{rules}");
    let launcher = s.program(&p.id).launcher_path.unwrap();
    assert!(
        launcher.ends_with("/Last.app") && fs::exists(&launcher).unwrap(),
        "{launcher}"
    );
}

#[test]
fn what_was_undone_at_the_start_can_be_tried_again() {
    let s = Service::new();
    s.engine.die_next(Operation::Run);
    let file = s.file("Fx setup.exe", &Behaviour::installs("Fx", Behaviour::hangs()));
    let id = s.app.install(&file, None, false).unwrap();
    // A fault of ours also ends the job, so that nobody waits for it for ever.
    assert_eq!(code(&s.ended(&id)), "internal");
    assert_eq!(s.jobs_left(), 1);

    let s = s.restarted();
    let jobs = s.app.library().unwrap().jobs;
    assert_eq!(
        (jobs.len(), jobs[0].phase, code(&jobs[0])),
        (1, JobPhase::Failed, "installer-cancelled")
    );
    assert_eq!(s.jobs_left(), 0);
    s.done(&s.app.retry(&jobs[0].id, RetryWith::Same).unwrap());
    assert_eq!(s.programs().len(), 1);
}

#[test]
fn the_end_of_the_app_cancels_jobs() {
    let s = Service::new();
    let id = s
        .app
        .install(&s.file("x setup.exe", &Behaviour::hangs()), None, false)
        .unwrap();
    s.wait_job(&id, "work", |j| j.phase == JobPhase::Installing);
    let began = Instant::now();
    s.app.close().unwrap();
    assert!(began.elapsed() < Duration::from_secs(8), "{:?}", began.elapsed());
    assert_eq!(s.jobs_left(), 0);
    assert_eq!(fs::read_dir(s.layout().support.join("work")).unwrap().count(), 0);
    assert_eq!(s.app.install("/x.exe", None, false).unwrap_err().code, Code::Cancelled);
    s.app.close().unwrap();
}

#[test]
fn launch_now_opens_the_program() {
    let s = Service::new();
    let program = r"C:\Program Files\Fx\Fx.exe";
    let mut setup = Behaviour::installs("Fx", Behaviour::hangs());
    setup.spawn = serde_json::from_value(serde_json::json!([{ "path": program }])).unwrap();
    let job = s.done(&s.app.install(&s.file("Fx setup.exe", &setup), None, false).unwrap());
    let opened = s.opened.lock().unwrap().clone();
    let opened: Vec<_> = opened.into_iter().map(|(launcher, _)| launcher).collect();
    assert_eq!(
        opened,
        [std::path::PathBuf::from(
            s.program(&job.added[0]).launcher_path.unwrap()
        )]
    );
}

#[test]
fn a_second_copy_is_kept_out() {
    let s = Service::new();
    let options = oc_app::Options::standard(Some(s.home.path())).unwrap();
    let e = oc_app::App::with(options, Arc::new(Heard::default())).err().unwrap();
    assert_eq!(e.code, Code::AlreadyRunning);
}
