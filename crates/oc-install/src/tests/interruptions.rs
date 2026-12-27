//! The app dies, or the disk is full, before any single change on the disk. Whatever happened, `recover` leaves either the
//! old state or the new one.

use super::*;
use crate::How;
use crate::fault::testing::{Fault, Killed, passed, plan};
use oc_testkit::{Operation, behaviour::Write};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Something to interrupt: what is there before, and the job.
struct Case {
    name: &'static str,
    prepare: fn(&Bench) -> Option<BottleId>,
    request: fn(&Bench, Option<BottleId>) -> Request,
    /// Read somewhere in the library whenever the new state is live.
    brings: &'static str,
}

/// A newer version in another folder, so that everything about the program changes.
fn newer() -> Behaviour {
    Behaviour {
        writes: vec![Write::from(r"C:\Program Files\App 2\App.exe")],
        shortcut: vec![shortcut(DESKTOP, "App", r"C:\Program Files\App 2\App.exe")],
        ..Behaviour::default()
    }
}

fn an_old_bottle(bench: &Bench) -> Option<BottleId> {
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let b = bench.only_bottle();
    // In the tree, and in the files folder.
    fs::write(bench.tree(&b).join("drive_c/save.dat"), "level 7").unwrap();
    let documents = bench.layout().program_files(&b.files_folder).join("Documents");
    fs::write(documents.join("letter.txt"), "Dear reader").unwrap();
    // A second install, so that there is a previous tree to delete.
    bench.install_app(&app(), Some(id)).unwrap();
    Some(id)
}

fn vc2022(bench: &Bench) {
    for step in oc_help::runtime("vc2022").unwrap().steps {
        let mut file = Pe::new(Arch::X86).build();
        file.extend(Behaviour::default().trailer());
        bench.fetcher.serve(&step.file.file_name, file);
    }
}

const CASES: [Case; 9] = [
    Case {
        name: "a new bottle",
        brings: "",
        prepare: |_| None,
        request: |bench, _| bench.request(&app(), None),
    },
    Case {
        name: "an update",
        brings: "",
        prepare: an_old_bottle,
        request: |bench, id| bench.request(&newer(), id),
    },
    Case {
        name: "a portable program",
        brings: "",
        prepare: |_| None,
        request: |bench, _| {
            let folder = bench.layout().home.join("Downloads/Tool");
            write_program(&folder.join("tool.exe"), &Behaviour::default());
            fs::write(folder.join("tool.ini"), "x").unwrap();
            let kind = FileKind::Program(oc_testkit::pe_info());
            file_request(oc_testkit::inspection(&folder.join("tool.exe"), kind), None)
        },
    },
    Case {
        name: "a component",
        brings: "",
        prepare: |bench| {
            vc2022(bench);
            an_old_bottle(bench)
        },
        request: |_, id| Request {
            job: JobId::new(),
            what: What::Runtime {
                id: "vc2022".into(),
                by: AddedBy::Automatic,
            },
            bottle: id,
            visible: false,
        },
    },
    Case {
        name: "files for a program",
        brings: "",
        prepare: an_old_bottle,
        request: |bench, id| additions::request(bench, id.unwrap(), How::Files, &additions::a_mod(bench)),
    },
    Case {
        name: "a newer build",
        brings: "",
        prepare: |bench| {
            let b = additions::with_game(bench);
            additions::add(bench, b.id, How::Files, &additions::a_mod(bench)).unwrap();
            Some(b.id)
        },
        request: |bench, id| additions::request(bench, id.unwrap(), How::Build, &additions::build(bench, "2")),
    },
    Case {
        name: "files taken out",
        brings: "",
        prepare: |bench| {
            let id = an_old_bottle(bench)?;
            additions::add(bench, id, How::Files, &additions::a_mod(bench)).unwrap();
            Some(id)
        },
        request: |bench, id| {
            let b = bench.store.load(id.unwrap()).unwrap();
            let there = b.additions.iter().filter(|a| a.gone_in.is_none());
            Request {
                job: JobId::new(),
                what: What::TakeOut {
                    additions: there.map(|a| a.id).collect(),
                },
                bottle: id,
                visible: false,
            }
        },
    },
    Case {
        name: "set-up files",
        brings: "Visual C++ 2022 Component",
        prepare: |bench| Some(setups::game(bench).id),
        request: |bench, id| {
            let b = bench.store.load(id.unwrap()).unwrap();
            let kept = bench.tree(&b).join("drive_c/Programs/Cave/Extras");
            setups::request(&b, &["codec setup.exe", "vc.exe"].map(|name| kept.join(name)))
        },
    },
    Case {
        name: "a program that is added again",
        brings: "volume 3",
        prepare: |bench| {
            let b = additions::with_game(bench);
            additions::save(bench, "options.ini", "volume 3");
            bench.store.delete(b.id, false).unwrap();
            bench.host.remove_launcher(bench.layout(), b.programs[0].id).unwrap();
            None
        },
        request: |bench, _| file_request(oc_inspect::inspect(&additions::build(bench, "2")).unwrap(), None),
    },
];

/// What a person has: their programs, by name and where they start, components, and saved files.
fn library(bench: &Bench) -> Vec<String> {
    let mut all = Vec::new();
    for b in bench.bottles() {
        let programs: Vec<_> = b.programs.iter().map(|p| (&p.name, target(p), p.shown)).collect();
        all.push(format!("{} {programs:?} {:?}", b.name, b.runtimes.keys()));
        all.extend(additions::files(bench, &b));
        let documents = bench.layout().program_files(&b.files_folder).join("Documents");
        for file in [bench.tree(&b).join("drive_c/save.dat"), documents.join("letter.txt")] {
            all.push(fs::read_to_string(file).unwrap_or_default());
        }
    }
    all
}

/// Runs the case with a fault at the `nth` change. None when there are fewer changes.
fn interrupted(case: &Case, bench: &Bench, bottle: Option<BottleId>, nth: u32, fault: Fault) -> Option<()> {
    let what = format!("{}, {fault:?} at change {nth}", case.name);
    let request = (case.request)(bench, bottle);
    let old = library(bench);

    plan(Some((nth, fault)));
    let result = catch_unwind(AssertUnwindSafe(|| bench.install(&request)));
    let changes = passed();
    plan(None);
    if changes < nth {
        result.unwrap().unwrap();
        bench.assert_sound();
        return None;
    }
    let new_is_live = library(bench) != old;
    let undone = match (result, fault) {
        (Err(panic), Fault::Kill) => {
            assert!(panic.is::<Killed>(), "{what}");
            bench.recover()
        }
        (Ok(Ok(_)), Fault::DiskFull) => {
            assert!(new_is_live, "{what}");
            bench.recover()
        }
        (Ok(Err(e)), Fault::DiskFull) => {
            assert_eq!(e.code, Code::DiskFull, "{what}");
            assert!(!new_is_live, "{what}");
            bench.recover();
            Vec::new()
        }
        _ => panic!("{what}: unexpected end"),
    };
    let after = library(bench);
    bench.assert_sound();
    assert!(
        after == old || after.concat().contains(case.brings),
        "{what}: {after:?}"
    );
    // What was live before the recovery stays; an install that had ended may be completed.
    assert!(!new_is_live || after != old, "{what}: the commit was lost");
    assert!(undone.len() <= 1, "{what}");
    if let [job] = undone.as_slice() {
        assert_eq!((job.id, &after), (request.job, &old), "{what}");
    }

    // A second recovery changes nothing.
    let once = snapshot(bench.home.path());
    assert_eq!(bench.recover(), [], "{what}");
    assert_eq!(snapshot(bench.home.path()), once, "{what}");

    if fault == Fault::DiskFull {
        return Some(());
    }
    // The bottle still works: the same can be done again.
    let bottles = bench.bottles().into_iter().map(|b| b.id).next();
    if after == old {
        bench.install(&(case.request)(bench, bottle)).unwrap();
        assert_ne!(library(bench), old, "{what}");
    } else if let Some(id) = bottles {
        bench.install_app(&app(), Some(id)).unwrap();
    }
    bench.assert_sound();
    Some(())
}

fn at_every_change(case: &Case, fault: Fault) {
    let mut bench = Bench::new();
    plan(None);
    let bottle = (case.prepare)(&bench);
    let saved = bench.save();
    let mut goes_on = |nth: &u32| {
        bench.restore(&saved);
        interrupted(case, &bench, bottle, *nth, fault).is_some()
    };
    let changes = (1..).take_while(&mut goes_on).count();
    assert!(changes >= 15, "only {changes} places to fail in {}", case.name);
}

/// One test for each, so that they run side by side.
macro_rules! at_every_change {
    ($($name:ident: $case:literal, $fault:ident;)*) => { $(
        #[test]
        fn $name() {
            at_every_change(&CASES[$case], Fault::$fault);
        }
    )* };
}
at_every_change! {
    killed_in_a_new_bottle: 0, Kill;
    killed_in_an_update: 1, Kill;
    killed_while_adding_a_portable_program: 2, Kill;
    killed_while_adding_a_component: 3, Kill;
    killed_while_adding_files: 4, Kill;
    killed_while_putting_a_newer_build_in: 5, Kill;
    killed_while_taking_files_out: 6, Kill;
    killed_while_running_set_up_files: 7, Kill;
    killed_while_adding_a_program_again: 8, Kill;
    disk_full_in_a_new_bottle: 0, DiskFull;
    disk_full_in_an_update: 1, DiskFull;
    disk_full_while_adding_a_portable_program: 2, DiskFull;
    disk_full_while_adding_a_component: 3, DiskFull;
    disk_full_while_adding_files: 4, DiskFull;
    disk_full_while_putting_a_newer_build_in: 5, DiskFull;
    disk_full_while_taking_files_out: 6, DiskFull;
    disk_full_while_running_set_up_files: 7, DiskFull;
    disk_full_while_adding_a_program_again: 8, DiskFull;
}

#[test]
fn killed_while_the_installer_runs() {
    for existing in [false, true] {
        let bench = Bench::new();
        let id = existing.then(|| an_old_bottle(&bench).unwrap());
        let old = library(&bench);
        let mut setup = Behaviour::hangs();
        setup.writes = app().writes;
        bench.engine.die_next(Operation::Run);
        let request = bench.request(&setup, id);
        let died = catch_unwind(AssertUnwindSafe(|| bench.install(&request)));
        assert!(died.is_err());
        let b = bench.store.ids().unwrap()[0];
        let tree = bench.layout().tree(b, if existing { 3 } else { 1 });
        // It goes on without us.
        bench.engine.wait_for(&tree, "App.exe");
        let undone = bench.recover();
        assert_eq!(undone.len(), 1);
        assert_eq!((undone[0].id, undone[0].state), (request.job, JobState::Installing));
        assert_eq!(library(&bench), old);
        bench.assert_sound();
    }
}

#[test]
fn a_process_that_does_not_end_keeps_the_job() {
    let bench = Bench::new();
    let id = an_old_bottle(&bench).unwrap();
    let old = library(&bench);
    let request = bench.request(&newer(), Some(id));
    let stop_fails = || bench.engine.fail_next(Operation::Stop, Code::DidNotStop);
    // The first stop is that of the old tree.
    stop_fails();
    assert_eq!(bench.install(&request).unwrap_err().code, Code::DidNotStop);
    assert_eq!(library(&bench), old);

    // Undoing cannot stop it either: the job stays, and nothing is deleted under a running program.
    let request = bench.request(&newer(), Some(id));
    plan(Some((8, Fault::Kill)));
    let died = catch_unwind(AssertUnwindSafe(|| bench.install(&request)));
    plan(None);
    assert!(died.is_err());
    stop_fails();
    assert_eq!(bench.recover(), []);
    assert!(bench.layout().job_file(request.job).exists());
    assert_eq!(library(&bench), old);
    assert_eq!(bench.recover().len(), 1);
    assert_eq!(library(&bench), old);
    bench.assert_sound();
}

/// Kills the job in `installed`, when the installer has ended.
fn dies_when_installed(bench: &Bench, id: BottleId) -> JobFile {
    let request = bench.request(&newer(), Some(id));
    for nth in 1.. {
        plan(Some((nth, Fault::Kill)));
        let died = catch_unwind(AssertUnwindSafe(|| bench.install(&request)));
        plan(None);
        assert!(died.is_err());
        let job: Result<JobFile> = oc_bottles::files::read(&bench.layout().job_file(request.job));
        match job {
            Ok(job) if job.state == JobState::Installed => return job,
            _ => {
                bench.recover();
            }
        }
    }
    unreachable!()
}

#[test]
fn saves_made_after_the_crash_are_not_lost() {
    // The person starts the program from the Dock and plays on in the old tree.
    let bench = Bench::new();
    let id = an_old_bottle(&bench).unwrap();
    let job = dies_when_installed(&bench, id);
    let b = bench.only_bottle();
    fs::write(bench.tree(&b).join("drive_c/save.dat"), "level 8").unwrap();
    let session = SessionFile {
        schema: 1,
        program: Some(b.programs[0].id),
        tree: b.live_tree,
        main_pid: 1,
        main_start: 1,
        owns_session: true,
        started: job.started + 1,
        ended: Some(job.started + 2),
        window_seen: true,
        outcome: Outcome::Ended,
        acknowledged: false,
        start: Default::default(),
        log: PathBuf::new(),
    };
    bench.store.save_session(id, &session).unwrap();
    assert_eq!(bench.recover().len(), 1);
    assert!(library(&bench).contains(&"level 8".to_string()));
    bench.assert_sound();

    // While it still runs.
    dies_when_installed(&bench, id);
    let lock = bench.store.lock_shared(id, Duration::ZERO).unwrap();
    assert_eq!(bench.recover().len(), 1);
    assert_eq!(bench.only_bottle().live_tree, 2);
    drop(lock);
    bench.assert_sound();
}

#[test]
fn an_install_that_had_ended_is_completed() {
    let bench = Bench::new();
    let id = an_old_bottle(&bench).unwrap();
    dies_when_installed(&bench, id);
    assert_eq!(bench.recover(), []);
    let b = bench.only_bottle();
    assert_eq!(b.previous_tree, Some(2));
    assert!(library(&bench).contains(&"level 7".to_string()));
    bench.assert_sound();
}

#[test]
fn a_damaged_bottle_file_is_left_alone() {
    let bench = Bench::new();
    let id = an_old_bottle(&bench).unwrap();
    let job = dies_when_installed(&bench, id);
    fs::write(bench.layout().bottle_file(id), "schema = 1\nnonsense").unwrap();
    let before = snapshot(&bench.layout().bottle(id));
    assert_eq!(bench.recover(), []);
    assert_eq!(snapshot(&bench.layout().bottle(id)), before);
    assert!(bench.layout().job_file(job.id).exists());
}

#[test]
fn leftovers_go() {
    let bench = Bench::new();
    let b = bench.install_app(&app(), None).unwrap().bottle;
    let l = bench.layout();
    bench.home.tree(b, 7);
    fs::create_dir_all(l.bottle(BottleId::new())).unwrap();
    let mut unfinished = oc_testkit::bottle("Never");
    unfinished.live_tree = 0;
    bench.store.save(&unfinished).unwrap();
    bench.home.tree(unfinished.id, 1);
    fs::create_dir_all(l.work(JobId::new()).join("files")).unwrap();
    fs::write(l.support.join("work/plan-x.json"), "{}").unwrap();
    fs::write(l.job_file(JobId::new()), "damaged").unwrap();
    // A copy of the bottle, killed when its files were cloned.
    fs::create_dir_all(l.program_files("App/Documents")).unwrap();
    let copy = bench.store.clone_files("App", "App", BottleId::new()).unwrap();
    // What a killed writer left beside the file it was about to write.
    let half = l
        .job_file(JobId::new())
        .with_file_name(".x.toml.0123456789abcdef0123456789abcdef.tmp");
    let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    fs::File::create(half).unwrap().set_modified(hour_ago).unwrap();
    // Something of ours, but not a bottle.
    fs::create_dir_all(l.bottles().join("notes")).unwrap();
    assert_eq!(bench.recover(), []);
    bench.assert_sound();
    assert_eq!(bench.only_bottle().id, b);
    assert!(l.bottles().join("notes").exists());
    assert_eq!((copy.as_str(), bench.store.copies().unwrap()), ("App 2", Vec::new()));
}

#[test]
fn an_unfinished_bottle_leaves_the_files_of_an_earlier_one() {
    // The person removed "App" and kept its files. Reinstalling fails.
    let bench = Bench::new();
    let letter = bench.layout().program_files("App").join("Documents/letter.txt");
    fs::create_dir_all(letter.parent().unwrap()).unwrap();
    fs::write(&letter, "x").unwrap();
    bench.install_app(&Behaviour::exits(9), None).unwrap_err();
    assert!(letter.exists());
    let id = bench.install_app(&app(), None).unwrap().bottle;
    assert_eq!(bench.store.load(id).unwrap().files_folder, "App");
    assert!(letter.exists());
}

#[test]
fn a_job_that_was_followed_by_another_is_not_undone() {
    // The disk was full for the last note of the first one: its file still says that the commit is to come.
    let mut bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let saved = bench.save();
    let noted = |bench: &Bench| {
        let jobs = recovery::job_files(&bench.context()).unwrap();
        jobs.first().map(|j| j.state)
    };
    for nth in 1.. {
        bench.restore(&saved);
        plan(Some((nth, Fault::DiskFull)));
        let done = bench.install_app(&newer(), Some(id));
        plan(None);
        if done.is_ok() && noted(&bench) == Some(JobState::Committed) {
            break;
        }
        assert!(nth < 100);
    }
    bench.install_app(&app(), Some(id)).unwrap();
    let b = bench.only_bottle();
    assert_eq!((b.live_tree, b.previous_tree), (3, Some(2)));
    assert_eq!(bench.recover(), []);
    assert_eq!(bench.only_bottle(), b);
    bench.assert_sound();
}

#[test]
fn jobs_that_end_meanwhile_are_no_failure() {
    let bench = Bench::new();
    let other = JobFile {
        schema: 1,
        id: JobId::new(),
        kind: JobKind::Install,
        state: JobState::Planned,
        bottle: BottleId::new(),
        new_bottle: true,
        title: "Other".into(),
        source: "/other.exe".into(),
        silent: true,
        from_tree: None,
        to_tree: 1,
        started: 1,
        with: Vec::new(),
    };
    let file = bench.layout().job_file(other.id);
    let over = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !over.load(SeqCst) {
                oc_bottles::files::write(&file, &other).unwrap();
                fs::remove_file(&file).unwrap();
            }
        });
        let cx = bench.context();
        let failed = (0..3_000).find_map(|_| recovery::job_files(&cx).err());
        over.store(true, SeqCst);
        assert!(failed.is_none(), "{failed:?}");
    });
}
