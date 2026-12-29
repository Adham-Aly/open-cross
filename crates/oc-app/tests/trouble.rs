//! What happens when something is in the way: a crash, a full or locked disk, a hasty person, somebody who tidied up in Finder.

mod common;

use common::*;
use oc_app::{
    App, EngineView, Event, JobPhase, Options, ProgramView, RetryWith, RunState, SettingsView, UiJobKind, UiMessage,
};
use oc_model::*;
use oc_testkit::{Behaviour, Operation, Pe, TestHome, behaviour::Write, wait_until};
use std::{
    collections::HashSet,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    sync::{Arc, Barrier, Mutex},
    thread,
    time::{Duration, Instant},
};

fn store(s: &Service) -> oc_bottles::Store {
    oc_bottles::Store::new(s.layout().clone())
}
fn bottle_id(p: &ProgramView) -> BottleId {
    p.bottle.parse().unwrap()
}
#[track_caller]
fn code<T>(done: Result<T>) -> Code {
    done.err().expect("an error").code
}
fn problems(s: &Service) -> Vec<(String, String)> {
    let told = s.heard.all().into_iter().filter_map(|e| match e {
        Event::Problem { program, message } => Some((program, message.code)),
        _ => None,
    });
    told.collect()
}
fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

// ---- the end of a program ----

/// Whoever opens the app again within a few minutes has heard of it.
#[test]
fn a_problem_is_told_once_however_often_the_app_starts() {
    let s = Service::new();
    let p = s.installed("Fx");
    let mut running = s.session(&p);
    let s = s.restarted_after(|| running.ends(Outcome::Crashed));
    wait_until("the problem", LONG, || !problems(&s).is_empty());
    let s = s.restarted();
    s.app.refresh();
    assert_eq!(problems(&s), [], "the run before has told it");
    assert!(s.program(&p.id).problem.is_some(), "it is shown as before");
    // A process that nobody looks at tells nothing, so it notes nothing either.
    let told = s.layout().told();
    let s = s.called_after(|| fs::remove_file(told).unwrap());
    s.app.refresh();
    assert!(!s.layout().told().exists());
    let s = s.restarted();
    wait_until("the problem that nobody has heard of", LONG, || {
        !problems(&s).is_empty()
    });
    s.session(&p).ends(Outcome::NoWindow);
    wait_until("the next one", LONG, || {
        problems(&s).last() == Some(&(p.id.clone(), "no-window".into()))
    });
}

/// The watcher opens the app when a program has crashed. Often the program had run for hours.
#[test]
fn a_crash_after_a_long_time_is_told_by_an_app_that_was_opened_for_it() {
    let s = Service::new();
    let p = s.installed("Fx");
    let mut running = s.session(&p);
    // The file is named after its start.
    fs::remove_file(store(&s).session_file(bottle_id(&p), running.file.main_pid, running.file.main_start)).unwrap();
    running.file.main_start -= 3 * 60 * 60 * 1_000_000;
    running.file.started -= 3 * 60 * 60;
    let s = s.restarted_after(|| running.ends(Outcome::Crashed));
    wait_until("the problem", LONG, || !problems(&s).is_empty());
    assert_eq!(problems(&s), [(p.id.clone(), "crashed".into())]);

    // One that is old news is shown with the program, but does not bring up its page.
    let long_ago = oc_testkit::now() - 3 * 60 * 60;
    let s = s.restarted_after(|| {
        running.file.ended = Some(long_ago);
        running.write();
    });
    wait_until("the sizes", LONG, || s.program(&p.id).size_bytes.is_some());
    assert!(s.program(&p.id).problem.is_some());
    assert_eq!(problems(&s), []);
}

/// A program that was open already comes forward, and nothing new starts.
#[test]
fn a_program_that_came_forward_is_not_starting() {
    let s = Service::new();
    let p = s.installed("Fx");
    let mut first = s.session(&p);
    first.shows_window();
    // Opened again in the meantime, and that one has ended.
    let mut second = s.session(&p);
    second.file.started += 1;
    second.ends(Outcome::Ended);
    wait_until("the program to run", LONG, || {
        s.program(&p.id).state == RunState::Running
    });
    s.app.open_program(&p.id).unwrap();
    first.ends(Outcome::Ended);
    let end = Instant::now() + Duration::from_secs(4);
    while Instant::now() < end && s.program(&p.id).state != RunState::Idle {
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(s.program(&p.id).state, RunState::Idle);
}

/// The app looks once a second: a program may come and go in between, and what a person changes makes it look as well.
#[test]
fn no_end_is_missed() {
    for was_seen in [false, true] {
        let s = Service::new();
        let p = s.installed("Fx");
        let add = s.file("Two setup.exe", &Behaviour::installs("Two", Behaviour::hangs()));
        s.done(&s.app.install(&add, Some(&p.bottle), false).unwrap());
        assert!(s.program(&p.id).can_undo_install);
        // After three good ends the installation counts as settled, and its earlier state goes.
        for _ in 0..2 {
            s.session(&p).ends(Outcome::Ended);
        }
        let mut last = s.session(&p);
        if was_seen {
            last.shows_window();
            wait_until("the program to run", LONG, || {
                s.program(&p.id).state == RunState::Running
            });
        }
        last.ends(Outcome::Ended);
        s.app.rename(&p.id, "Other").unwrap();
        wait_until("the earlier state to go", LONG, || !s.program(&p.id).can_undo_install);
    }
}

// ---- stop ----

/// Nobody waits for macOS and the helper. What comes up later finds the mark.
#[test]
fn stop_reaches_a_program_that_is_only_starting() {
    let s = Service::new();
    let p = s.installed("Fx");
    let mut marks = Vec::new();
    // Also when there is a mark already.
    for _ in 0..2 {
        s.app.open_program(&p.id).unwrap();
        let asked: u64 = s.opened.lock().unwrap().last().unwrap().1[1].parse().unwrap();
        let began = Instant::now();
        s.app.stop(&p.id).unwrap();
        assert!(began.elapsed() < Duration::from_secs(3));
        assert_eq!(s.program(&p.id).state, RunState::Idle);
        let mark = fs::metadata(s.layout().stopping(bottle_id(&p)))
            .unwrap()
            .modified()
            .unwrap();
        let mark = mark.duration_since(std::time::UNIX_EPOCH).unwrap().as_micros() as u64;
        assert!(mark >= asked);
        marks.push(mark);
    }
    // The next start is not meant.
    assert!(marks[0] < marks[1] && marks[1] < micros_now());
}

/// A question of the watcher to the engine, for example: it becomes a process of the engine a moment after nothing was left.
#[test]
fn stop_ends_what_began_while_it_stopped() {
    let s = Service::new();
    let p = s.installed("Fx");
    let tree = s.layout().tree(bottle_id(&p), 1);
    let store = oc_bottles::Store::new(s.layout().clone());
    let b = store.load(bottle_id(&p)).unwrap();
    let command = [r"C:\Program Files\Fx\Fx.exe".to_owned()];
    let plan = s.engine.plan_command(&b, 1, &command, &[]).unwrap();
    thread::scope(|t| {
        t.spawn(|| s.engine.run(&plan, None));
        s.engine.wait_for(&tree, "Fx.exe");
        let watcher = store.lock_shared(b.id, Duration::ZERO).unwrap();
        t.spawn(|| {
            let _watcher = watcher;
            wait_until("the stop", LONG, || s.engine.running(&tree).is_empty());
            t.spawn(|| s.engine.run(&plan, None));
            s.engine.wait_for(&tree, "Fx.exe");
        });
        let stopped = s.app.stop(&p.id);
        let left = s.engine.running(&tree);
        // So that the command ends in any case.
        s.app.stop(&p.id).unwrap();
        stopped.unwrap();
        assert!(left.is_empty(), "{left:?}");
    });
}

/// On a full disk not even an empty file can be written. That is when people have to be able to remove things.
#[test]
fn stop_needs_no_room_on_the_disk() {
    let s = Service::new();
    let p = s.installed("Fx");
    let _running = s.session(&p);
    fs::create_dir(s.layout().stopping(bottle_id(&p))).unwrap();
    s.app.stop(&p.id).unwrap();
}

/// Programs can write beside the lock of their server and break it.
#[test]
fn stop_does_not_depend_on_what_the_programs_left() {
    let s = Service::new();
    let p = s.installed("Fx");
    let tree = s.layout().tree(bottle_id(&p), 1);
    thread::scope(|t| {
        t.spawn(|| s.app.run_command(&p.id, r#""C:\Program Files\Fx\Fx.exe""#));
        s.engine.wait_for(&tree, "Fx.exe");
        s.engine.fail_next(Operation::Session, Code::BadData);
        let stopped = s.app.stop(&p.id);
        let left = s.engine.running(&tree);
        // So that the command ends in any case.
        s.app.stop(&p.id).unwrap();
        stopped.unwrap();
        assert!(left.is_empty(), "{left:?}");
    });
}

#[test]
fn a_program_in_use_is_not_stopped_for_a_copy_of_it() {
    let s = Service::new();
    let p = s.installed("Fx");
    let mut running = s.session(&p);
    assert_eq!(code(s.app.duplicate(&p.id)), Code::BottleBusy);
    assert!(!s.layout().stopping(bottle_id(&p)).exists());
    running.ends(Outcome::Ended);
    s.app.duplicate(&p.id).unwrap();
    assert_eq!(s.programs().len(), 2);
}

// ---- two things at once ----

/// The app tidies up after every program, and the helper writes settings before a start. Neither is an installation.
#[test]
fn a_moment_of_work_on_a_bottle_is_waited_for() {
    let s = Service::new();
    let p = s.installed("Fx");
    let add = s.file("Add setup.exe", &Behaviour::installs("Add", Behaviour::hangs()));
    let calls: [&(dyn Fn() + Sync); 3] = [
        &|| s.app.open_program(&p.id).unwrap(),
        &|| assert_eq!(s.app.run_command(&p.id, "cmd /c echo hello").unwrap().trim(), "hello"),
        &|| drop(s.done(&s.app.install(&add, Some(&p.bottle), false).unwrap())),
    ];
    for call in calls {
        let lock = store(&s).lock_exclusive(bottle_id(&p), LONG).unwrap();
        thread::scope(|t| {
            t.spawn(call);
            thread::sleep(Duration::from_millis(600));
            drop(lock);
        });
    }
    // A real installation is not waited for.
    let slow = Behaviour {
        sleep_ms: 600_000,
        ..Behaviour::default()
    };
    let id = s
        .app
        .install(&s.file("x setup.exe", &slow), Some(&p.bottle), false)
        .unwrap();
    s.wait_job(&id, "work", |j| j.phase == JobPhase::Installing);
    let began = Instant::now();
    assert_eq!(code(s.app.open_program(&p.id)), Code::BottleChanging);
    assert!(began.elapsed() < Duration::from_secs(1));
    s.app.cancel(&id).unwrap();
    s.ended(&id);
}

/// Two clicks install a component once.
#[test]
fn a_component_that_is_being_added_is_not_added_again() {
    let s = Service::new();
    let p = s.installed("Fx");
    let folder = s.layout().tree(bottle_id(&p), 1).join("drive_c/Program Files/Fx");
    let config = r#"{"runtimeOptions":{"framework":{"name":"Microsoft.WindowsDesktop.App","version":"8.0.0"}}}"#;
    fs::write(folder.join("Fx.runtimeconfig.json"), config).unwrap();
    let setup = Behaviour {
        sleep_ms: 500,
        ..Behaviour::default()
    };
    for step in oc_help::runtime("dotnet8-x64").unwrap().steps {
        let file = [Pe::new(Arch::X64).build(), setup.trailer()].concat();
        s.fetcher.serve(&step.file.file_name, file);
    }
    let fix = s.app.next_fix(&p.id).unwrap().unwrap().id;
    let job = s.app.apply_fix(&p.id, &fix).unwrap().unwrap();
    assert_eq!(s.app.apply_fix(&p.id, &fix).unwrap(), Some(job.clone()));
    let done = s.done(&job);
    assert_eq!(done.program, Some(p.id.clone()));
    assert_eq!(s.program(&p.id).fixes.len(), 1);
    // The same for a new try that came too late.
    assert_eq!(code(s.app.retry(&job, RetryWith::Same)), Code::SettingRefused);
}

/// Somebody clicks twice, or two calls come at the same moment.
#[test]
fn two_clicks_are_one_job() {
    let s = Service::new();
    serve_steam(&s, Behaviour::hangs());
    let together = Barrier::new(8);
    let ids: HashSet<_> = thread::scope(|t| {
        let click = || {
            together.wait();
            s.app.add_steam(None).unwrap()
        };
        let clicks: Vec<_> = (0..8).map(|_| t.spawn(click)).collect();
        clicks.into_iter().map(|c| c.join().unwrap()).collect()
    });
    assert_eq!(ids.len(), 1);

    // A new try of one that still runs, and of one that has failed.
    let runs = s
        .app
        .install(&s.file("x setup.exe", &Behaviour::hangs()), None, false)
        .unwrap();
    s.wait_job(&runs, "work", |j| j.phase == JobPhase::Installing);
    let failed = s
        .app
        .install(&s.file("y setup.exe", &Behaviour::exits(5)), None, false)
        .unwrap();
    for id in ids.iter().chain([&runs]) {
        let again = s.app.retry(id, RetryWith::ShowInstaller).unwrap();
        assert_eq!(s.app.retry(id, RetryWith::ShowInstaller).unwrap(), again);
        s.app.dismiss_job(&again).unwrap();
    }
    assert_eq!(s.ended(&failed).phase, JobPhase::Failed);
    fs::remove_file(s.layout().home.join("Downloads/y setup.exe")).unwrap();
    let slow = s.file("y setup.exe", &Behaviour::hangs());
    let again = s.app.retry(&failed, RetryWith::LocalFile { path: slow }).unwrap();
    assert_eq!(s.app.retry(&failed, RetryWith::Same).unwrap(), again);
    s.app.dismiss_job(&again).unwrap();
    wait_until("all jobs to go", LONG, || s.app.library().unwrap().jobs.is_empty());
}

/// The person has changed their mind, and the first one is still putting everything back.
#[test]
fn what_is_being_cancelled_can_be_started_again() {
    let s = Service::new();
    serve_steam(&s, Behaviour::hangs());
    let first = s.app.add_steam(None).unwrap();
    s.wait_job(&first, "work", |j| j.phase == JobPhase::Installing);
    s.app.cancel(&first).unwrap();
    let second = s.app.add_steam(None).unwrap();
    assert_ne!(first, second);
    s.wait_job(&second, "work", |j| j.phase == JobPhase::Installing);
    assert!(s.job(&first).is_none(), "the new one takes its place");
    s.app.cancel(&second).unwrap();
    s.ended(&second);
}

/// When the choice was made, everything else is only finishing. Cancel would do nothing then.
#[test]
fn after_the_choice_it_is_too_late_to_cancel() {
    let s = Service::new();
    let two = Behaviour {
        writes: vec![Write::from(r"C:\One\one.exe"), Write::from(r"C:\Two\two.exe")],
        ..Behaviour::default()
    };
    let id = s.app.install(&s.file("x setup.exe", &two), None, false).unwrap();
    let job = s.wait_job(&id, "ask", |j| !j.choices.is_empty());
    assert!(job.can_cancel);
    s.app
        .choose_programs(&id, std::slice::from_ref(&job.choices[0].path))
        .unwrap();
    let could = AtomicBool::new(false);
    let job = s.wait_job(&id, "end", |j| {
        could.fetch_or(j.choices.is_empty() && j.can_cancel, Ordering::SeqCst);
        j.phase.has_ended()
    });
    assert_eq!((job.phase, could.into_inner()), (JobPhase::Done, false));
}

/// The interface may be busy, for example with a question to the person.
#[test]
fn the_end_of_the_app_does_not_wait_for_ever() {
    let s = Service::new();
    let hold = Arc::new(Mutex::new(()));
    let held = hold.lock().unwrap();
    s.heard.listen({
        let hold = hold.clone();
        move |_| drop(hold.lock())
    });
    let p = s.installed("Fx");
    s.app.rename(&p.id, "Other").unwrap();
    let (tell, told) = std::sync::mpsc::channel();
    thread::scope(|t| {
        t.spawn(|| tell.send(s.app.close()));
        let ended = told.recv_timeout(Duration::from_secs(15));
        drop(held);
        ended.expect("the service has ended").unwrap();
    });
}

// ---- what an install says ----

#[test]
fn an_install_with_a_problem_does_not_say_that_nothing_was_installed() {
    let s = Service::new();
    let setup = Behaviour {
        exit: 5,
        ..Behaviour::installs("Fx", Behaviour::hangs())
    };
    let job = s.done(&s.app.install(&s.file("Fx setup.exe", &setup), None, false).unwrap());
    let note = job.message.unwrap();
    assert_eq!(note.code, "installer-failed");
    assert!(!note.title.contains("not installed"), "{note:?}");
    assert!(!note.body.contains("Nothing was changed"), "{note:?}");
    assert!(!note.actions.contains(&Action::Retry), "{note:?}");
}

#[test]
fn a_command_answers_with_its_own_words_and_whether_it_failed() {
    let s = Service::new();
    let p = s.installed("Fx");
    let ask = Behaviour {
        prints: Some("compatdb: 3 rules\nmsync: up and running\nhello".into()),
        exit: 5,
        ..Behaviour::default()
    };
    let file = s.layout().tree(bottle_id(&p), 1).join("drive_c/ask.exe");
    oc_testkit::write_program(&file, &ask);
    assert_eq!(
        s.app.run_command(&p.id, r"C:\ask.exe").unwrap(),
        "hello\nEnded with code 5.\n"
    );
}

// ---- Steam ----

#[test]
fn the_games_folder_stays_while_steam_is_installed_into_it() {
    let s = Service::new();
    serve_steam(&s, Behaviour::hangs());
    let id = s.app.add_steam(None).unwrap();
    s.wait_job(&id, "work", |j| j.phase == JobPhase::Installing);
    let folder = s.layout().home.join("Games");
    fs::create_dir_all(&folder).unwrap();
    let before = s.app.storage().unwrap().steam_dir;
    assert_eq!(
        code(s.app.set_steam_dir(folder.to_str().unwrap())),
        Code::BottleChanging
    );
    assert_eq!(s.app.storage().unwrap().steam_dir, before);
    s.app.cancel(&id).unwrap();
    s.ended(&id);
    s.app.set_steam_dir(folder.to_str().unwrap()).unwrap();
}

#[test]
fn games_need_a_folder_that_can_be_written_and_stays_on_this_mac() {
    let s = Service::new();
    let locked = s.layout().home.join("Locked");
    let cloud = s
        .layout()
        .home
        .join("Library/Mobile Documents/com~apple~CloudDocs/Games");
    for folder in [&locked, &cloud] {
        fs::create_dir_all(folder).unwrap();
    }
    set_mode(&locked, 0o555);
    for folder in [&locked, &cloud] {
        assert_eq!(
            code(s.app.set_steam_dir(folder.to_str().unwrap())),
            Code::SettingRefused,
            "{}",
            folder.display()
        );
    }
    set_mode(&locked, 0o755);
}

/// Otherwise nothing would offer to delete the rest of the games again.
#[test]
fn steam_stays_until_its_games_are_deleted() {
    let s = Service::new();
    let steam = with_steam(&s);
    let folder = s.layout().steam.clone();
    let moved = folder.with_file_name("Moved");
    // A link in the way is refused by everything that deletes.
    fs::rename(&folder, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &folder).unwrap();
    assert!(s.app.remove(&steam.id).is_err());
    let still = s.program(&steam.id);
    assert!(still.launcher_path.is_some_and(|l| Path::new(&l).is_dir()));

    fs::remove_file(&folder).unwrap();
    fs::rename(&moved, &folder).unwrap();
    s.app.remove(&steam.id).unwrap();
    assert!(s.programs().is_empty() && !folder.join("Steam").exists() && folder.is_dir());
}

/// Steam can be on drive C. Then a Steam in the folder for its games is another one, which the person had before.
#[test]
fn a_steam_that_is_not_the_one_in_the_library_stays() {
    let s = Service::new();
    let steam = with_steam(&s);
    let file = s.layout().steam.join("Steam/steam.exe");
    store(&s)
        .update(bottle_id(&steam), &mut |b| {
            b.programs[0].target = Target::Windows {
                path: r"C:\Program Files (x86)\Steam\steam.exe".into(),
            };
            Ok(())
        })
        .unwrap();
    s.app.remove(&steam.id).unwrap();
    assert!(s.programs().is_empty() && file.is_file());
}

/// They would stay for ever, and nothing would lead to them any more.
#[test]
fn games_on_a_disk_that_is_not_connected_are_not_forgotten() {
    let s = Service::new();
    let steam = with_steam(&s);
    let folder = s.layout().steam.clone();
    let unplugged = folder.with_file_name("Unplugged");
    fs::rename(&folder, &unplugged).unwrap();
    let e = s.app.remove(&steam.id).unwrap_err();
    let message = UiMessage::from(&e);
    assert_eq!(message.code, "setting-refused");
    assert!(message.body.contains(folder.to_str().unwrap()), "{message:?}");
    assert_eq!(s.programs().len(), 1);

    fs::rename(&unplugged, &folder).unwrap();
    s.app.remove(&steam.id).unwrap();
    assert!(s.programs().is_empty() && !folder.join("Steam").exists());

    // Their disk may never come back.
    let steam = with_steam(&s);
    fs::rename(&folder, &unplugged).unwrap();
    let another = folder.with_file_name("Another");
    fs::create_dir(&another).unwrap();
    s.app.set_steam_dir(another.to_str().unwrap()).unwrap();
    s.app.remove(&steam.id).unwrap();
    assert!(s.programs().is_empty() && unplugged.join("Steam").is_dir());
}

/// Steam reads a game's rules when it starts the game.
#[test]
fn a_games_settings_need_no_new_start_of_steam() {
    let s = Service::new();
    let steam = with_steam(&s);
    let long = "Long name ".repeat(5_000);
    add_game(&s, &long);
    let _running = s.session(&steam);
    wait_until("the game", LONG, || game(&s).is_some());
    let name = game(&s).unwrap().name;
    assert!(
        name.chars().count() <= 100 && long.starts_with(&name),
        "{} characters",
        name.len()
    );

    let settings = SettingsView {
        performance_overlay: true,
        ..game(&s).unwrap().settings
    };
    s.app.save_settings(&game(&s).unwrap().id, settings).unwrap();
    assert!(!s.program(&steam.id).restart_needed);
    let settings = SettingsView {
        high_resolution: !steam.settings.high_resolution,
        ..steam.settings.clone()
    };
    s.app.save_settings(&steam.id, settings).unwrap();
    assert!(s.program(&steam.id).restart_needed);
}

/// Steam is started for this and asks the person. It is not a session that a launcher began.
#[test]
fn a_game_that_steam_deletes_leaves_the_library() {
    let s = Service::new();
    let steam = with_steam(&s);
    let manifest = add_game(&s, "Half");
    let mut running = s.session(&steam);
    wait_until("the game", LONG, || game(&s).is_some());
    running.ends(Outcome::Ended);
    wait_until("the end of Steam", LONG, || {
        s.program(&steam.id).state == RunState::Idle
    });

    s.app.remove(&game(&s).unwrap().id).unwrap();
    s.engine.wait_for(&s.layout().tree(bottle_id(&steam), 1), "steam.exe");
    fs::remove_file(manifest).unwrap();
    wait_until("the game to go", LONG, || game(&s).is_none());
}

/// Making their Mac apps takes a while. Until then the app must not miss what happens to other programs.
#[test]
fn many_new_games_do_not_hold_up_the_app() {
    const GAMES: usize = 25;
    let s = Service::new();
    let steam = with_steam(&s);
    let mut running = s.session(&steam);
    running.shows_window();
    wait_until("Steam to run", LONG, || s.program(&steam.id).state == RunState::Running);
    let apps = add_game(&s, "Half").with_file_name("");
    for n in 100..100 + GAMES {
        fs::create_dir_all(apps.join(format!("common/{n}"))).unwrap();
        let manifest = format!(
            "\"AppState\"\n{{\n\"appid\" \"{n}\"\n\"name\" \"Game {n}\"\n\"StateFlags\" \"4\"\n\"installdir\" \"{n}\"\n}}\n"
        );
        fs::write(apps.join(format!("appmanifest_{n}.acf")), manifest).unwrap();
    }
    wait_until("the games", LONG, || s.programs().len() > GAMES);
    running.ends(Outcome::Ended);
    wait_until("the end of Steam", LONG, || {
        s.program(&steam.id).state == RunState::Idle
    });
    let made = || s.programs().iter().filter(|p| p.launcher_path.is_some()).count();
    assert!(made() < GAMES, "the end was only seen after all Mac apps were made");
    wait_until("their Mac apps", LONG, || made() == GAMES + 2);
}

/// Two Macs can use the same folder. What the one with the newer engine has written there is not changed by this one.
#[test]
fn what_a_newer_mac_has_used_is_only_shown() {
    let s = Service::new();
    let (p, steam) = (s.installed("Fx"), with_steam(&s));
    let l = s.layout().clone();
    let store = oc_bottles::Store::new(l.clone());
    let s = s.started_after(|| {
        for id in store.ids().unwrap() {
            let change = &mut |b: &mut BottleFile| {
                b.engine = EngineId("mach9-99.0".into());
                Ok(())
            };
            store.update(id, change).unwrap();
            fs::write(l.rules(id), "of the other Mac").unwrap();
        }
    });
    let before = [&p, &steam].map(|p| s.bottle(p));
    add_game(&s, "Half");
    for _ in 0..3 {
        s.app.refresh();
        thread::sleep(Duration::from_millis(200));
    }
    assert!(game(&s).is_none());
    for program in [&p, &steam] {
        let refused = [
            s.app.rename(&program.id, "New").unwrap_err(),
            s.app.save_settings(&program.id, program.settings.clone()).unwrap_err(),
            s.app.set_shown(&program.id, true).unwrap_err(),
        ];
        assert_eq!(refused.map(|e| e.code), [Code::FromNewer; 3]);
    }
    assert_eq!([&p, &steam].map(|p| s.bottle(p)), before);
    for b in &before {
        assert_eq!(fs::read_to_string(l.rules(b.id)).unwrap(), "of the other Mac");
    }
}

// ---- the disk ----

#[test]
fn a_copy_that_cannot_be_made_leaves_nothing() {
    let s = Service::new();
    let p = s.installed("Fx");
    let folders = || fs::read_dir(s.layout().files.join("Files")).unwrap().count();
    let before = folders();
    set_mode(&s.layout().bottles(), 0o555);
    let failed = s.app.duplicate(&p.id);
    set_mode(&s.layout().bottles(), 0o755);
    assert!(failed.is_err());
    assert_eq!(folders(), before);
    s.app.duplicate(&p.id).unwrap();
}

/// A window that only says "Something went wrong" helps nobody.
#[test]
fn a_first_start_that_cannot_write_says_so() {
    let home = tempfile::tempdir().unwrap();
    set_mode(home.path(), 0o555);
    let options = Options::standard(Some(home.path())).unwrap();
    let e = App::with(options, Arc::new(Heard::default())).err().unwrap();
    set_mode(home.path(), 0o755);
    let message = UiMessage::from(&e);
    assert!(message.body.contains("support"), "{message:?}");
}

// ---- Finder ----

#[test]
fn a_mac_app_that_was_deleted_is_made_again() {
    let s = Service::new();
    let p = s.installed("Fx");
    let launcher = PathBuf::from(p.launcher_path.clone().unwrap());
    fs::remove_dir_all(&launcher).unwrap();
    wait_until("it to be missed", LONG, || s.program(&p.id).launcher_path.is_none());
    // With the folder it was in.
    fs::remove_dir_all(&s.layout().launchers).unwrap();
    s.app.open_program(&p.id).unwrap();
    assert!(launcher.is_dir());
    assert_eq!(s.program(&p.id).launcher_path, p.launcher_path);
}

/// The window is there at once, also after an update that makes every Mac app anew.
#[test]
fn mac_apps_are_put_in_order_after_the_start() {
    let s = Service::new();
    let p = s.installed("Fx");
    let launcher = PathBuf::from(p.launcher_path.clone().unwrap());
    let delete = || fs::remove_dir_all(&launcher).unwrap();
    let s = s.restarted_after(delete);
    wait_until("the Mac app", LONG, || s.program(&p.id).launcher_path.is_some());
    assert!(launcher.is_dir());
    let s = s.called_after(delete);
    assert_eq!(s.program(&p.id).launcher_path, p.launcher_path);
}

/// A Mac app without its program only opens OpenCross, which then has nothing to say.
#[test]
fn the_mac_app_of_a_bottle_that_was_deleted_goes_too() {
    let s = Service::new();
    let (gone, damaged) = (s.installed("Gone"), s.installed("Damaged"));
    let there = |p: &ProgramView| Path::new(p.launcher_path.as_ref().unwrap()).is_dir();
    fs::remove_dir_all(s.layout().bottle(bottle_id(&gone))).unwrap();
    wait_until("the program to go", LONG, || s.programs().len() == 1);

    // Nothing is certain while a bottle cannot be read.
    let file = s.layout().bottle_file(bottle_id(&damaged));
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, "schema = [").unwrap();
    let s = s.restarted();
    assert!(there(&gone) && there(&damaged));
    fs::write(&file, text).unwrap();
    let s = s.restarted();
    assert!(!there(&gone) && there(&damaged));
    assert_eq!(s.programs().len(), 1);
}

// ---- the engine ----

/// Only a fault of the engine itself takes the library away.
#[test]
fn a_check_that_could_not_be_made_says_nothing_about_the_engine() {
    let s = Service::new();
    let p = s.installed("Fx");
    let checked = |s: &Service| {
        wait_until("the background to finish", LONG, || {
            s.programs().iter().all(|p| p.size_bytes.is_some())
        });
        s.app.library().unwrap().engine
    };
    s.engine.fail_next(Operation::Check, Code::DiskFull);
    let s = s.restarted();
    let engine = checked(&s);
    assert!(matches!(engine, EngineView::Ready { .. }), "{engine:?}");
    s.engine.fail_next(Operation::Check, Code::EngineBlocked);
    let s = s.restarted();
    assert!(matches!(checked(&s), EngineView::Broken { message } if message.code == "engine-blocked"));
    drop(p);
}

/// A new version of the app may need another template. The person has nothing to decide, and what is there still opens.
#[test]
fn an_engine_from_before_an_update_is_brought_up_to_date() {
    let s = Service::new();
    let p = s.installed("Fx");
    let mark = s.layout().engine_ready(&oc_engine::engine_id());
    let s = s.restarted_after(|| fs::write(&mark, "of an older version").unwrap());
    let jobs = s.app.library().unwrap().jobs;
    assert_eq!((jobs.len(), jobs[0].kind), (1, UiJobKind::Setup));
    assert_eq!(s.programs()[0].id, p.id);
    s.done(&jobs[0].id);
    assert!(matches!(s.app.library().unwrap().engine, EngineView::Ready { .. }));

    // One that was never complete waits for the person, who may have cancelled it.
    let s = s.restarted_after(|| fs::remove_file(&mark).unwrap());
    assert!(s.app.library().unwrap().jobs.is_empty());
}

// ---- documents ----

#[test]
fn a_document_with_a_name_windows_cannot_write_is_opened_as_a_copy() {
    let s = Service::new();
    let p = s.installed("Fx");
    let folder = s.layout().home.join("Letters");
    fs::create_dir_all(&folder).unwrap();
    let letter = folder.join("What? 10:30.txt");
    fs::write(&letter, "Hello").unwrap();
    s.app.open_file(&p.id, letter.to_str().unwrap(), true).unwrap();
    let opened = s.opened.lock().unwrap().last().cloned().unwrap().1;
    let name = Path::new(&opened[1]).file_name().unwrap().to_str().unwrap().to_owned();
    assert_eq!(name, "What- 10-30.txt");
    assert_eq!(fs::read_to_string(&opened[1]).unwrap(), "Hello");

    // A folder is no document. The answer must not offer the same again.
    let refused = s.app.open_file(&p.id, folder.to_str().unwrap(), true);
    assert_eq!(code(refused), Code::SettingRefused);
}

/// "It may have been moved or deleted", with an offer to remove the program, is wrong for a file that is there.
#[test]
fn a_document_that_macos_keeps_closed_is_not_gone() {
    let s = Service::new();
    let p = s.installed("Fx");
    let folder = s.layout().home.join("Closed");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("a.txt"), "").unwrap();
    set_mode(&folder, 0o000);
    let e = s.app.open_file(&p.id, folder.join("a.txt").to_str().unwrap(), false);
    set_mode(&folder, 0o755);
    let message = UiMessage::from(&e.unwrap_err());
    assert_eq!(message.code, "internal");
    assert!(
        message.body.contains("a.txt") && message.body.contains("macOS does not allow it"),
        "{message:?}"
    );
}

#[test]
fn a_folder_that_is_not_shared_is_not_a_program_that_is_gone() {
    let s = Service::new();
    let p = s.installed("Fx");
    let e = s.app.remove_folder(&p.id, "Q").unwrap_err();
    let message = UiMessage::from(&e);
    assert!(!message.actions.contains(&Action::RemoveProgram), "{message:?}");
}

/// An engine that was damaged is unpacked again from what was downloaded once.
#[test]
fn only_what_is_missing_counts_as_a_download() {
    let s = Service::without_engine();
    let l = s.layout();
    let numbers = || match s.app.library().unwrap().engine {
        EngineView::Missing {
            download_bytes,
            disk_bytes,
        } => (download_bytes, disk_bytes),
        other => panic!("{other:?}"),
    };
    let all = oc_engine::setup::downloads();
    let mut left: u64 = all.iter().map(|d| d.size).sum();
    let (_, disk) = numbers();
    assert_eq!(numbers().0, left);
    for d in &all {
        let file = l.archive(&d.sha256, &d.file_name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "").unwrap();
        left -= d.size;
        s.app.refresh();
        assert_eq!(numbers().0, left);
    }
    assert_eq!((left, disk - numbers().1), (0, all.iter().map(|d| d.size).sum()));

    // Cancelled: what is there stays there, and the page says the same as before.
    let hold = s.setup_hold.lock().unwrap();
    let job = s.app.set_up_engine(None).unwrap();
    s.wait_job(&job, "work", |j| j.phase == JobPhase::Downloading);
    s.app.cancel(&job).unwrap();
    assert_eq!(s.ended(&job).phase, JobPhase::Cancelled);
    drop(hold);
    assert_eq!(numbers().0, 0);
    let refused = s.ended(&s.app.install("/x.exe", None, false).unwrap());
    assert_eq!(refused.message.unwrap().body, "");
}

/// Its watcher was ended by force, and the program went on printing while the app was closed.
#[test]
fn a_log_that_grew_without_limit_is_cut_at_the_start() {
    const LIMIT: u64 = 20 << 20;
    let s = Service::new();
    let p = s.installed("Fx");
    let logs = s.layout().logs(p.id.parse().unwrap());
    let elsewhere = s.layout().home.join("film.log");
    let write = |path: &Path, size: u64| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "# Program: Fx\n").unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(size)
            .unwrap();
    };
    write(&logs.join("1.log"), 1 << 40);
    write(&logs.join("2.log"), LIMIT + (1 << 20));
    write(&elsewhere, LIMIT * 2);
    std::os::unix::fs::symlink(&elsewhere, logs.join("3.log")).unwrap();
    let mut program = fs::File::options().append(true).open(logs.join("1.log")).unwrap();
    let s = s.restarted();
    let size = |path: &Path| fs::metadata(path).unwrap().len();
    assert_eq!(size(&logs.join("2.log")), LIMIT + (1 << 20));
    assert_eq!(size(&elsewhere), LIMIT * 2);
    std::io::Write::write_all(&mut program, b"still here").unwrap();
    let text = fs::read(logs.join("1.log")).unwrap();
    assert!(text.starts_with(b"# Program: Fx\n") && text.ends_with(b"left out.]\nstill here"));
    assert!(size(&logs.join("1.log")) < LIMIT + 100);
    drop(s);
}

/// The app itself is not whole, for a moment or for good. That is no matter of a program that somebody wants to open.
#[test]
fn an_app_that_lacks_a_part_of_itself() {
    let home = TestHome::new();
    let (originals, aside) = (home.path().join("originals"), home.path().join("aside"));
    fs::create_dir_all(&aside).unwrap();
    for name in ["opencross-helper", "opencross-launcher", "oc-runner.exe"] {
        fs::write(aside.join(name), name).unwrap();
    }
    let options = Options {
        originals: originals.clone(),
        ..Options::standard(Some(home.path())).unwrap()
    };
    let app = App::with(options, Arc::new(Heard::default())).unwrap();
    let e = app.startup().unwrap_err();
    assert_eq!(e.code, Code::AppIncomplete, "{e}");
    let told = UiMessage::of_failed_call(&e);
    assert_eq!(told.title, "OpenCross is not complete");
    assert_eq!(told.actions[..2], [Action::Retry, Action::CopyReport]);

    // macOS has nearly finished copying the app.
    let copying = thread::spawn(move || {
        thread::sleep(Duration::from_millis(700));
        fs::rename(aside, &originals).unwrap();
        originals
    });
    app.startup().unwrap();
    let originals = copying.join().unwrap();

    // This version is in place already, so programs can start.
    fs::remove_dir_all(originals).unwrap();
    app.startup().unwrap();
    app.close().unwrap();
}
