//! Whole launches with the fake engine: the helper in its place, its sandbox, its watcher, and what they leave behind.
//! Nothing here opens a window or a web page.

mod closed;
mod family;
mod starts;
mod steam;
mod steam_start;
mod window;

use family::{parent, watchers_in};
use oc_bottles::{Store, files};
use oc_engine::Mach9;
use oc_model::*;
use oc_testkit::{Behaviour, TestHome, behaviour::Spawn, processes_in, wait_until, write_program};
use std::{
    fs,
    io::Read,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant, SystemTime},
};

/// Long, because this Mac may have a lot of other work.
const SOON: Duration = Duration::from_secs(60);

struct Bottle {
    home: TestHome,
    store: Store,
    engine: Mach9,
    id: BottleId,
    program: ProgramId,
}

/// What the watchers saw tells why a test failed, also one that fails only on a busy Mac.
impl Drop for Bottle {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let log = self.layout().own_logs().join("helper.log");
            eprintln!("---- helper.log\n{}", fs::read_to_string(log).unwrap_or_default());
        }
    }
}

/// A bottle with one program that does this. It is a console program: those need no window.
fn bottle(behaviour: Behaviour) -> Bottle {
    bottle_of(ProgramClass::Console, behaviour)
}

fn bottle_of(class: ProgramClass, behaviour: Behaviour) -> Bottle {
    let home = TestHome::new();
    home.with_fake_engine();
    let l = &home.layout;
    fs::copy(env!("CARGO_BIN_EXE_opencross-helper"), l.helper()).unwrap();
    // The stand-in knows it by its name.
    fs::write(l.runner(), oc_testkit::pe::Pe::new(Arch::X64).build()).unwrap();
    let settings = Settings {
        schema: 1,
        files_dir: l.files.clone(),
        launchers_dir: l.launchers.clone(),
        steam_dir: l.steam.clone(),
        engine: oc_testkit::engine_id(),
    };
    files::write(&l.settings(), &settings).unwrap();
    let store = Store::new(l.clone());
    let engine = Mach9::new(l.clone(), oc_testkit::engine_id(), oc_engine::server_base());

    let mut bottle = oc_testkit::bottle("Fixture");
    let mut program = oc_testkit::program("Fixture", r"C:\Program Files\Fixture\fixture.exe");
    program.class = class;
    let ids = (bottle.id, program.id);
    bottle.programs.push(program);
    fs::create_dir_all(l.bottle(bottle.id)).unwrap();
    store.save(&bottle).unwrap();
    fs::write(l.rules(bottle.id), engine.rules_text(&bottle).unwrap()).unwrap();
    home.tree(bottle.id, 1);
    fs::create_dir_all(l.program_files(&bottle.files_folder)).unwrap();
    store.link_user_folders(&bottle, 1).unwrap();
    let b = Bottle {
        store,
        engine,
        id: ids.0,
        program: ids.1,
        home,
    };
    write_program(&b.fixture(), &behaviour);
    b
}

impl Bottle {
    fn layout(&self) -> &Layout {
        &self.home.layout
    }
    fn tree(&self) -> PathBuf {
        self.layout().tree(self.id, 1)
    }
    fn fixture(&self) -> PathBuf {
        self.tree().join("drive_c/Program Files/Fixture/fixture.exe")
    }
    fn command(&self, more: &[&str]) -> Command {
        let mut command = Command::new(self.layout().helper());
        command
            .args([
                "launch",
                "--bottle",
                &self.id.to_string(),
                "--program",
                &self.program.to_string(),
            ])
            .args(more)
            .env_clear()
            .stdin(Stdio::null());
        command
    }
    /// As if another engine had made it.
    fn made_with(&self, engine: &EngineId) {
        if !self.layout().engine(engine).exists() {
            add_engine(self.layout(), engine);
        }
        let change = &mut |b: &mut BottleFile| {
            b.engine = engine.clone();
            Ok(())
        };
        self.store.update(self.id, change).unwrap();
    }
    fn start(&self) -> Child {
        self.command(&[]).spawn().unwrap()
    }
    /// A document starts the program again, inside the session of the one that is open.
    fn start_second(&self) -> Child {
        let document = self.layout().program_files("Fixture").join("Documents/letter ä.txt");
        fs::write(&document, "").unwrap();
        let sessions = self.sessions().len();
        let launch = self.command(&["--file", document.to_str().unwrap()]).spawn().unwrap();
        // By its document and not by the number of programs: while the first one starts others, a copy of it can be there
        // for a moment.
        let has_document = |p: &EngineProcess| {
            let ps = Command::new("/bin/ps")
                .args(["-ww", "-o", "args=", "-p", &p.pid.to_string()])
                .output();
            String::from_utf8_lossy(&ps.unwrap().stdout).contains("letter ")
        };
        wait_until("the second program", SOON, || {
            self.sessions().len() > sessions && self.programs().iter().any(has_document)
        });
        launch
    }
    fn run(&self, more: &[&str]) -> ExitStatus {
        self.command(more).status().unwrap()
    }
    fn sessions(&self) -> Vec<SessionFile> {
        self.store.sessions(self.id).unwrap()
    }
    /// The newest session, once its watcher has closed it.
    #[track_caller]
    fn ended(&self) -> SessionFile {
        let end = Instant::now() + SOON;
        loop {
            if let Some(session) = self.sessions().into_iter().next().filter(|s| s.ended.is_some()) {
                return session;
            }
            assert!(Instant::now() < end, "the session does not end: {:?}", self.sessions());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    /// Waits until the program itself runs, not only its session.
    fn wait_for_program(&self) {
        wait_until("the program", SOON, || !self.programs().is_empty());
    }
    fn programs(&self) -> Vec<EngineProcess> {
        let session = self.engine.session(&self.tree()).unwrap();
        let mut found = session.map(|s| s.processes).unwrap_or_default();
        found.retain(|p| !p.system && p.image.contains("ixture"));
        found
    }
    /// Waits until the program, or a child of it, has printed this line.
    #[track_caller]
    fn wait_for_line(&self, line: &str) {
        let printed = |s: &SessionFile| self.log(s).lines().any(|l| l == line);
        wait_until(line, SOON, || self.sessions().first().is_some_and(printed));
    }
    fn log(&self, session: &SessionFile) -> String {
        String::from_utf8_lossy(&fs::read(&session.log).unwrap()).into_owned()
    }
    fn problems(&self) -> Vec<ProblemFile> {
        let entries = fs::read_dir(self.layout().problems()).into_iter().flatten();
        // One that is being written has another name until it is complete.
        let complete = |path: &PathBuf| !path.file_name().unwrap().as_encoded_bytes().starts_with(b".");
        entries
            .map(|e| e.unwrap().path())
            .filter(complete)
            .map(|path| files::read(&path).unwrap())
            .collect()
    }
    fn watchers(&self) -> Vec<i32> {
        watchers_in(&self.layout().support.join("bin"))
    }
    #[track_caller]
    fn watcher(&self) -> i32 {
        let found = self.watchers();
        let [watcher] = found[..] else { panic!("{found:?}") };
        watcher
    }
    /// No watcher, server or program may outlive a session for long.
    #[track_caller]
    fn wait_for_nobody(&self) {
        wait_until("every process to end", SOON, || {
            processes_in(&self.layout().support).is_empty()
        });
    }
}

fn micros_now() -> u64 {
    let now = SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.unwrap().as_micros() as u64
}

fn send(pid: i32, signal: i32) {
    // SAFETY: a plain system call, for a process this test started.
    let sent = unsafe { libc::kill(pid, signal) };
    assert_eq!(sent, 0, "{}", std::io::Error::last_os_error());
}

/// `Child::wait` with a limit.
#[track_caller]
fn wait_for_end(launch: &mut Child) -> ExitStatus {
    let mut status = None;
    wait_until("the program to end", SOON, || {
        status = launch.try_wait().unwrap();
        status.is_some()
    });
    status.unwrap()
}

fn sleeps(ms: u64) -> Behaviour {
    Behaviour {
        sleep_ms: ms,
        ..Behaviour::default()
    }
}

/// The stand-in under the name of a real release.
fn add_engine(l: &Layout, id: &EngineId) {
    oc_testkit::fake_engine(&l.engine(id)).unwrap();
    let template = l.template(id);
    oc_testkit::tree::create(&template).unwrap();
    fs::remove_file(template.join("dosdevices/z:")).unwrap();
    fs::write(l.engine_ready(id), "fake").unwrap();
}

#[test]
fn a_bottle_moves_to_the_newest_engine_when_nothing_runs_in_it() {
    let b = bottle(sleeps(600_000));
    let l = b.layout();
    let (old, new) = (EngineId("mach9-0.4.0".into()), oc_engine::engine_id());
    b.made_with(&old);
    let engine = || b.store.load(b.id).unwrap().engine;
    let trees = || b.store.trees(b.id).unwrap();
    let mut first = b.start();
    b.wait_for_program();
    add_engine(l, &new);

    // It joins the programs of the old one.
    let mut second = b.start_second();
    assert_eq!((b.programs().len(), engine()), (2, old.clone()));
    b.engine.stop_and_confirm(&b.tree(), SOON).unwrap();
    wait_for_end(&mut first);
    wait_for_end(&mut second);
    b.wait_for_nobody();

    // Without its Mono the new one cannot be used. Then nothing changes, and the program opens as before.
    write_program(&b.fixture(), &Behaviour::exits(7));
    let save = |tree| l.tree(b.id, tree).join("drive_c/save.dat");
    fs::write(save(1), "level 3").unwrap();
    let mono = fs::canonicalize(l.engine(&new).join("wine/share/wine/mono")).unwrap();
    let away = l.support.join("mono-away");
    fs::rename(&mono, &away).unwrap();
    assert_eq!(b.run(&[]).code(), Some(7));
    assert_eq!((engine(), trees()), (old.clone(), vec![1]));
    b.wait_for_nobody();
    // And nobody waits for that again each time.
    fs::rename(&away, &mono).unwrap();
    assert_eq!(b.run(&[]).code(), Some(7));
    assert_eq!((engine(), trees()), (old.clone(), vec![1]));
    b.wait_for_nobody();
    fs::rename(&mono, &away).unwrap();

    // Only when the old one is gone as well.
    fs::remove_file(l.engine_ready(&old)).unwrap();
    assert_ne!(b.run(&[]).code(), Some(7));
    assert_eq!((engine(), trees()), (old, vec![1]));
    assert_eq!(fs::read_to_string(save(1)).unwrap(), "level 3");

    fs::rename(&away, &mono).unwrap();
    assert_eq!(b.run(&[]).code(), Some(7));
    assert_eq!(engine(), new);
    let [live] = trees()[..] else { panic!("{:?}", trees()) };
    assert!(live > 1 && b.store.load(b.id).unwrap().live_tree == live);
    assert_eq!(fs::read_to_string(save(live)).unwrap(), "level 3");
    b.wait_for_nobody();
}

/// Tree and engine change in one step, so there is nothing in between that a program could start with.
#[test]
fn a_move_that_was_killed_leaves_a_whole_bottle() {
    let b = bottle(Behaviour::exits(7));
    let l = b.layout();
    let (old, new) = (EngineId("mach9-0.4.0".into()), oc_engine::engine_id());
    let live = || {
        let now = b.store.load(b.id).unwrap();
        (now.engine, l.tree(b.id, now.live_tree))
    };
    add_engine(l, &new);
    let mut usual = Duration::ZERO;
    for step in 0..=10 {
        // From the beginning each time, with a save of its own.
        b.made_with(&old);
        let save = format!("level {step}");
        fs::write(live().1.join("drive_c/save.dat"), &save).unwrap();
        let begun = Instant::now();
        let mut launch = b.start();
        // First until it has moved, which says how long that takes now, then after a part of that time.
        match step {
            0 => {
                wait_until("the move", SOON, || live().0 == new);
                usual = begun.elapsed();
            }
            _ => std::thread::sleep(usual * (10 - step) / 10),
        }
        let _ = launch.kill();
        let _ = launch.wait();
        let (engine, tree) = live();
        match step {
            0 => assert_eq!(engine, new),
            // Killed at once.
            10 => assert_eq!(engine, old),
            _ => assert!([&old, &new].contains(&&engine)),
        }
        assert_eq!(
            fs::read_to_string(tree.join("drive_c/save.dat")).unwrap(),
            save,
            "after {step}"
        );
        b.wait_for_nobody();
    }
    assert_eq!(b.run(&[]).code(), Some(7));
    assert_eq!(live().0, new);
}

/// The app was killed while it brought earlier saves back: the files folder has them already, and the tree is about to.
#[test]
fn nothing_opens_with_half_of_its_earlier_saves() {
    let b = bottle(Behaviour::exits(7));
    let l = b.layout();
    let save = |tree| l.tree(b.id, tree).join("drive_c/save.dat");
    fs::write(save(1), "level 7").unwrap();
    b.store.clone_for_engine(b.id, 1, 2).unwrap();
    fs::write(save(2), "level 1").unwrap();
    let journal = oc_testkit::half_brought_back(&l.bottle(b.id), &l.program_files("Fixture"), (1, 2));
    assert_eq!(b.run(&[]).code(), Some(7));
    assert_eq!(b.store.load(b.id).unwrap().live_tree, 2);
    assert_eq!(b.store.trees(b.id).unwrap(), [2]);
    assert_eq!(fs::read_to_string(save(2)).unwrap(), "level 1");
    assert!(!journal.exists());
    b.wait_for_nobody();
}

/// Its engine may even be there, in a folder that both Macs use.
#[test]
fn a_bottle_from_a_newer_mac_is_not_touched() {
    let b = bottle(Behaviour::exits(7));
    let l = b.layout();
    let later = EngineId("mach9-99.0".into());
    b.made_with(&later);
    let all = || {
        let mut found = files_below(&l.bottle(b.id));
        found.sort();
        found
    };
    let before = all();
    assert_ne!(b.run(&[]).code(), Some(7));
    assert_eq!(b.problems()[0].code, Code::FromNewer);
    assert_eq!(all(), before);
}

/// Every file with its time.
fn files_below(folder: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut found = vec![];
    for entry in fs::read_dir(folder).unwrap().map(|e| e.unwrap()) {
        let about = fs::symlink_metadata(entry.path()).unwrap();
        found.push((entry.path(), about.modified().unwrap()));
        if about.is_dir() {
            found.extend(files_below(&entry.path()));
        }
    }
    found
}

/// Another program of the bottle runs, so its silent end could also be that of a program that has handed its work over.
#[test]
fn a_program_the_engine_could_not_begin_is_a_problem() {
    let b = bottle(Behaviour {
        prints: Some("open\n".into()),
        ..sleeps(600_000)
    });
    let mut first = b.start();
    b.wait_for_line("open");
    let refused = Behaviour {
        prints: Some("wine: failed to load /nowhere/wine/ntdll.dll error c0000022\n".into()),
        ..Behaviour::exits(1)
    };
    write_program(&b.fixture(), &refused);
    let document = b.layout().program_files("Fixture").join("Documents/letter.txt");
    fs::write(&document, "").unwrap();
    b.run(&["--file", document.to_str().unwrap()]);
    wait_until("the problem", SOON, || !b.problems().is_empty());
    let problem = &b.problems()[0];
    assert_eq!(problem.code, Code::NoWindow);
    assert!(problem.detail.contains("c0000022"), "{problem:?}");
    assert_eq!(b.programs().len(), 1, "the other one goes on");
    b.engine.stop_and_confirm(&b.tree(), SOON).unwrap();
    wait_for_end(&mut first);
    b.wait_for_nobody();
}

#[test]
fn an_ordinary_end() {
    let b = bottle(Behaviour {
        prints: Some("hello\n".into()),
        exit: 7,
        ..sleeps(300)
    });
    assert_eq!(b.run(&[]).code(), Some(7));
    let session = b.ended();
    assert_eq!(
        (session.outcome, session.owns_session, session.window_seen),
        (Outcome::Ended, true, false)
    );
    assert_eq!(
        (session.program, session.tree, session.acknowledged),
        (Some(b.program), 1, false)
    );
    let log = b.log(&session);
    let header: Vec<_> = log.lines().take_while(|l| l.starts_with("# ")).collect();
    for (key, value) in [
        ("Engine", "fake-1"),
        ("Program", "Fixture ("),
        ("Tree", "1"),
        ("Arguments", "["),
        ("Rules", "exe=*"),
    ] {
        let start = format!("# {key}: {value}");
        assert!(
            header.iter().any(|l| l.starts_with(&start)),
            "{start} is missing in\n{log}"
        );
    }
    assert!(log.contains("\nhello\n"), "{log}");
    assert!(b.problems().is_empty());
    b.wait_for_nobody();
}

#[test]
fn a_program_that_never_shows_a_window() {
    let b = bottle_of(ProgramClass::App, sleeps(100));
    b.run(&[]);
    assert_eq!(b.ended().outcome, Outcome::NoWindow);
    b.wait_for_nobody();
}

#[test]
fn a_crash() {
    let b = bottle(Behaviour {
        crash: true,
        ..Behaviour::default()
    });
    b.run(&[]);
    let session = b.ended();
    assert_eq!(session.outcome, Outcome::Crashed, "{}", b.log(&session));
}

#[test]
fn stopped_by_the_app() {
    let b = bottle_of(ProgramClass::App, Behaviour::hangs());
    let mut launch = b.start();
    b.wait_for_program();
    fs::write(b.layout().stopping(b.id), "").unwrap();
    b.engine.stop_and_confirm(&b.tree(), Duration::from_secs(10)).unwrap();
    wait_for_end(&mut launch);
    assert_eq!(b.ended().outcome, Outcome::Stopped);
    // The app goes on with an install at once.
    drop(b.store.lock_exclusive(b.id, Duration::from_secs(5)).unwrap());
    b.wait_for_nobody();
}

#[test]
fn a_stop_that_came_too_early_is_made_up_for() {
    let b = bottle(Behaviour::hangs());
    let mut launch = b.start();
    wait_until("the watcher", SOON, || !b.sessions().is_empty());
    // Like an app that stopped the bottle when it had no server yet.
    fs::write(b.layout().stopping(b.id), "").unwrap();
    wait_for_end(&mut launch);
    assert_eq!(b.ended().outcome, Outcome::Stopped);
    b.wait_for_nobody();
}

#[test]
fn stopped_before_it_started() {
    let b = bottle(sleeps(100));
    // Another launch that takes its time.
    let turn = fs::File::open(b.layout().sessions(b.id)).unwrap();
    turn.lock().unwrap();
    let mut launch = b.start();
    std::thread::sleep(Duration::from_millis(300));
    assert!(launch.try_wait().unwrap().is_none());
    fs::write(b.layout().stopping(b.id), "").unwrap();
    drop(turn);
    assert!(wait_for_end(&mut launch).success());
    assert!(b.sessions().is_empty() && b.problems().is_empty());
    // What is left of that does not keep it from starting later.
    assert!(b.run(&[]).success());
    assert_eq!(b.ended().outcome, Outcome::Ended);
}

/// macOS may take long to start a Mac app. Its helper is then younger than the stop that is meant for it.
#[test]
fn stopped_before_the_helper_itself_began() {
    let b = bottle(sleeps(100));
    let asked = micros_now().to_string();
    std::thread::sleep(Duration::from_millis(20));
    fs::write(b.layout().stopping(b.id), "").unwrap();
    std::thread::sleep(Duration::from_millis(20));
    assert!(b.run(&["--asked", &asked]).success());
    assert!(b.sessions().is_empty() && b.problems().is_empty());
    assert!(b.run(&["--asked", &micros_now().to_string()]).success());
    assert_eq!(b.ended().outcome, Outcome::Ended);
}

/// The app removes a program that is only starting without waiting for it.
#[test]
fn a_program_removed_before_it_started_is_no_problem() {
    let b = bottle(sleeps(100));
    let gone = b.layout().support.join("work/gone");
    fs::rename(b.layout().bottle(b.id), &gone).unwrap();
    let asked = micros_now().to_string();
    assert!(b.run(&["--asked", &asked]).success());
    assert!(b.problems().is_empty() && !b.layout().bottle(b.id).exists());
    // Whoever opens a Mac app in Finder that outlived its program is told.
    assert_eq!(b.run(&[]).code(), Some(69));
    assert_eq!(b.problems().len(), 1);
}

#[test]
fn an_old_stop_does_not_count() {
    let b = bottle_of(ProgramClass::App, sleeps(100));
    fs::write(b.layout().stopping(b.id), "").unwrap();
    b.run(&[]);
    assert_eq!(b.ended().outcome, Outcome::NoWindow);
}

/// Children set the clock of their Mac forward to trick a game, and back again.
#[test]
fn a_stop_counts_whatever_happens_to_the_clock() {
    let b = bottle(Behaviour::hangs());
    let hour = Duration::from_secs(3600);
    let mark = fs::File::create(b.layout().stopping(b.id)).unwrap();
    // A stop from the time when the clock was ahead. Its time comes while the program runs, which starts late on a busy Mac.
    let start = |seconds| {
        let due = SystemTime::now() + Duration::from_secs(seconds);
        mark.set_modified(due).unwrap();
        let mut launch = b.start();
        // When its time has come before the program, it is a stop like any other, and nothing starts.
        wait_until("the program", SOON, || {
            !b.programs().is_empty() || launch.try_wait().unwrap().is_some()
        });
        if let Ok(left) = due.duration_since(SystemTime::now()) {
            return Some((launch, left));
        }
        let _ = launch.kill();
        wait_for_end(&mut launch);
        b.wait_for_nobody();
        None
    };
    let (mut launch, left) = [4, 50].into_iter().find_map(start).expect("a start within 50 s");
    std::thread::sleep(left + Duration::from_secs(4));
    assert!(launch.try_wait().unwrap().is_none(), "an old stop ended the program");
    // One that is meant for it, after the clock was set back.
    mark.set_modified(SystemTime::now() - hour).unwrap();
    wait_for_end(&mut launch);
    assert_eq!(b.ended().outcome, Outcome::Stopped);
    b.wait_for_nobody();
}

#[test]
fn a_watcher_that_is_asked_to_end_stops_its_session() {
    let b = bottle(Behaviour::hangs());
    let mut launch = b.start();
    b.wait_for_program();
    send(b.watcher(), libc::SIGTERM);
    wait_for_end(&mut launch);
    assert_eq!(b.ended().outcome, Outcome::Stopped);
    b.wait_for_nobody();
}

#[test]
fn a_force_quit_that_reaches_the_watcher_spares_other_programs() {
    let b = bottle_of(ProgramClass::App, Behaviour::hangs());
    let mut first = b.start();
    b.wait_for_program();
    let watcher = b.watcher();
    let mut second = b.start_second();
    // Halted, so that it notices both at once.
    send(watcher, libc::SIGSTOP);
    first.kill().unwrap();
    send(watcher, libc::SIGTERM);
    send(watcher, libc::SIGCONT);
    wait_for_end(&mut first);
    wait_until("the first session to end", SOON, || b.sessions()[1].ended.is_some());
    assert_eq!(b.sessions()[1].outcome, Outcome::Stopped);
    assert!(
        second.try_wait().unwrap().is_none(),
        "the other program was stopped too"
    );
    second.kill().unwrap();
    wait_for_end(&mut second);
    b.wait_for_nobody();
}

#[test]
fn a_watcher_that_is_asked_to_end_stays_with_a_program_that_joined() {
    let b = bottle_of(ProgramClass::App, Behaviour::hangs());
    let mut first = b.start();
    b.wait_for_program();
    let watcher = b.watcher();
    let mut second = b.start_second();
    let others: Vec<i32> = b.watchers().into_iter().filter(|w| *w != watcher).collect();
    let [other] = others[..] else { panic!("{others:?}") };
    // The session belongs to the first program, so this is no reason to stop it.
    send(other, libc::SIGTERM);
    send(parent(other), libc::SIGTERM);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(second.try_wait().unwrap().is_none());
    assert!(b.watchers().contains(&other));
    second.kill().unwrap();
    wait_for_end(&mut second);
    assert_eq!(b.ended().program, Some(b.program));
    first.kill().unwrap();
    wait_for_end(&mut first);
    b.wait_for_nobody();
}

/// Prints 25 MB when `after_ms` have passed.
fn prints_a_lot(b: &Bottle, after_ms: u64) -> Behaviour {
    let printer = Behaviour {
        prints: Some("x".repeat(1_000_000)),
        ..Behaviour::default()
    };
    write_program(&b.tree().join("drive_c/printer.exe"), &printer);
    let print = Spawn {
        path: Some(r"C:\printer.exe".into()),
        ..Spawn::default()
    };
    Behaviour {
        spawn: vec![print; 25],
        ..sleeps(after_ms)
    }
}

#[track_caller]
fn wait_until_cut(log: &Path) {
    let size = || fs::metadata(log).unwrap().len();
    assert!(size() < 1 << 20);
    wait_until("the log to be cut", SOON, || {
        let mut place = [0; 64];
        let read = std::os::unix::fs::FileExt::read_at(&fs::File::open(log).unwrap(), &mut place, 20 << 20);
        String::from_utf8_lossy(&place[..read.unwrap()]).contains("The log was full here")
    });
    assert!(size() < 22 << 20);
}

#[test]
fn the_log_of_an_ended_program_is_cut_while_others_print_into_it() {
    for its_watcher_is_killed in [false, true] {
        let b = bottle(Behaviour::hangs());
        let mut first = b.start();
        b.wait_for_program();
        let watcher = b.watcher();
        // Its child prints when it is gone itself.
        let launcher = Behaviour {
            spawn: vec![Spawn {
                behaviour: Some(prints_a_lot(&b, 3000)),
                ..Spawn::default()
            }],
            ..sleeps(500)
        };
        write_program(&b.fixture(), &launcher);
        let mut second = b.start_second();
        wait_for_end(&mut second);
        let session = b.ended();
        if its_watcher_is_killed {
            let others = b.watchers().into_iter().filter(|w| *w != watcher);
            others.for_each(|w| send(w, libc::SIGKILL));
        }
        wait_until_cut(&session.log);
        assert_eq!(b.sessions()[0], session);
        first.kill().unwrap();
        wait_for_end(&mut first);
        b.wait_for_nobody();
    }
}

#[test]
fn a_killed_watcher_is_replaced() {
    let b = bottle(Behaviour::hangs());
    let program = Behaviour {
        exit: 5,
        ..prints_a_lot(&b, 3000)
    };
    write_program(&b.fixture(), &program);
    let mut launch = b.start();
    b.wait_for_program();
    send(b.watcher(), libc::SIGKILL);
    wait_until_cut(&b.sessions()[0].log);
    assert_eq!(wait_for_end(&mut launch).code(), Some(5));
    let session = b.ended();
    assert_eq!(
        (session.outcome, session.owns_session, session.program),
        (Outcome::Ended, true, Some(b.program))
    );
    b.wait_for_nobody();
}

#[test]
fn what_a_killed_program_leaves_behind_is_stopped() {
    is_stopped_with_its_child(|_| ());
}

/// The app was ended in the middle of a stop.
#[test]
fn what_a_stop_leaves_behind_is_stopped() {
    is_stopped_with_its_child(|b| fs::write(b.layout().stopping(b.id), "").unwrap());
}

fn is_stopped_with_its_child(before: impl FnOnce(&Bottle)) {
    let b = bottle(Behaviour {
        spawn: vec![Spawn {
            at_start: true,
            behaviour: Some(Behaviour {
                prints: Some("child\n".into()),
                ..Behaviour::hangs()
            }),
            ..Spawn::default()
        }],
        ..Behaviour::hangs()
    });
    let mut launch = b.start();
    b.wait_for_line("child");
    before(&b);
    launch.kill().unwrap();
    wait_for_end(&mut launch);
    assert_eq!(b.ended().outcome, Outcome::Stopped);
    b.wait_for_nobody();
}

#[test]
fn the_program_outlives_a_killed_watcher() {
    let b = bottle(Behaviour {
        spawn: vec![Spawn {
            behaviour: Some(Behaviour {
                prints: Some("to nobody\n".repeat(20_000)),
                ..Behaviour::default()
            }),
            ..Spawn::default()
        }],
        exit: 5,
        ..sleeps(8000)
    });
    let mut launch = b.start();
    b.wait_for_program();
    let watcher = b.watcher();
    // Otherwise it starts another one.
    send(parent(watcher), libc::SIGKILL);
    send(watcher, libc::SIGKILL);
    wait_until("the watcher to end", SOON, || {
        processes_in(&b.layout().support.join("bin")).is_empty()
    });
    // It still counts as open, by its process.
    assert!(b.run(&[]).success());
    assert_eq!(b.sessions().len(), 1);
    assert_eq!(wait_for_end(&mut launch).code(), Some(5));
    let [left] = &b.sessions()[..] else { panic!() };
    assert_eq!((left.ended, left.outcome), (None, Outcome::Running));
    assert_eq!(oc_proc::start_time(left.main_pid), None);
    // And the next start is an ordinary one.
    assert_eq!(b.run(&[]).code(), Some(5));
    assert_eq!(b.ended().outcome, Outcome::Ended);
    b.wait_for_nobody();
}

#[test]
fn a_killed_server_ends_the_session() {
    let b = bottle(Behaviour {
        prints: Some("ready\n".into()),
        ..Behaviour::hangs()
    });
    let mut launch = b.start();
    // Before that, it may still start a new server.
    b.wait_for_line("ready");
    send(b.engine.session(&b.tree()).unwrap().unwrap().server_pid, libc::SIGKILL);
    wait_for_end(&mut launch);
    b.ended();
    b.wait_for_nobody();
}

#[test]
fn an_idle_session_that_does_not_end_is_stopped() {
    let b = bottle(sleeps(100));
    b.run(&[]);
    b.ended();
    let server = b.engine.session(&b.tree()).unwrap().unwrap().server_pid;
    // It answers nobody and never ends by itself, like one that waits for a program macOS did not start.
    send(server, libc::SIGSTOP);
    b.wait_for_nobody();
}

#[test]
fn opening_twice_starts_once() {
    let b = bottle(Behaviour::hangs());
    let mut launch = b.start();
    b.wait_for_program();
    assert!(b.run(&[]).success());
    assert_eq!((b.sessions().len(), b.programs().len()), (1, 1));
    launch.kill().unwrap();
    wait_for_end(&mut launch);
}

#[test]
fn two_launches_at_the_same_moment_start_once() {
    let b = bottle(Behaviour::hangs());
    let mut launches = [b.start(), b.start(), b.start()];
    wait_until("two of them to end", SOON, || {
        launches
            .iter_mut()
            .filter_map(|l| l.try_wait().unwrap())
            .filter(ExitStatus::success)
            .count()
            == 2
    });
    b.wait_for_program();
    assert_eq!((b.sessions().len(), b.programs().len()), (1, 1));
    assert!(b.problems().is_empty());
    for mut launch in launches {
        let _ = launch.kill();
        wait_for_end(&mut launch);
    }
}

#[test]
fn a_document_goes_to_a_second_program_of_the_session() {
    // On a busy Mac the second one takes long to come.
    let b = bottle(sleeps(6000));
    let mut launch = b.start();
    b.wait_for_program();
    assert!(wait_for_end(&mut b.start_second()).success());
    wait_for_end(&mut launch);
    wait_until("both sessions to end", SOON, || {
        b.sessions().iter().filter(|s| s.ended.is_some()).count() == 2
    });
    let [second, first] = &b.sessions()[..] else { panic!() };
    assert!(first.owns_session && !second.owns_session);
    assert!(
        b.log(second).contains(r"C:\\users\\user\\Documents\\letter ä.txt"),
        "{}",
        b.log(second)
    );
    assert_eq!((first.outcome, second.outcome), (Outcome::Ended, Outcome::Ended));
}

#[test]
fn a_document_the_program_cannot_see() {
    let b = bottle(sleeps(100));
    let outside = b.home.path().canonicalize().unwrap().join("outside.txt");
    fs::write(&outside, "").unwrap();
    assert_eq!(b.run(&["--file", outside.to_str().unwrap()]).code(), Some(71));
    assert_eq!(b.run(&["--file", "/nothing/here.txt"]).code(), Some(69));
    let mut codes: Vec<_> = b
        .problems()
        .into_iter()
        .map(|p| (p.code.to_string(), p.params["name"].clone()))
        .collect();
    codes.sort();
    assert_eq!(
        codes,
        [
            ("no-access".into(), "Fixture".to_owned()),
            ("not-found".into(), "here.txt".into())
        ]
    );
    assert!(b.sessions().is_empty());
}

#[test]
fn a_bottle_that_is_being_changed() {
    let b = bottle(sleeps(100));
    let lock = b.store.lock_exclusive(b.id, Duration::ZERO).unwrap();
    assert_eq!(b.run(&[]).code(), Some(71));
    let problems = b.problems();
    assert_eq!((problems.len(), problems[0].code), (1, Code::BottleChanging));
    assert_eq!(problems[0].params["name"], "Fixture");
    assert!(b.sessions().is_empty());
    drop(lock);
    assert!(b.run(&[]).success());
}

#[test]
fn a_program_can_be_opened_right_after_it_was_closed_and_gets_new_settings() {
    let b = bottle(sleeps(100));
    b.run(&[]);
    b.ended();
    let user = b.tree().join("user.reg");
    let pixels = |text: &str| text.contains("\"LogPixels\"=dword:000000c0");
    assert!(!pixels(&fs::read_to_string(&user).unwrap()));
    assert!(
        b.engine.session(&b.tree()).unwrap().is_some(),
        "the old session should still wait for its end"
    );
    b.store
        .update(b.id, &mut |bottle| {
            bottle.high_resolution = true;
            Ok(())
        })
        .unwrap();
    assert!(b.run(&[]).success());
    let session = b.ended();
    assert!(session.owns_session, "it joined the old session");
    assert!(pixels(&fs::read_to_string(&user).unwrap()));
    b.wait_for_nobody();
}

#[test]
fn a_deleted_files_folder_is_made_again() {
    let b = bottle(Behaviour {
        writes: vec![r"C:\users\user\Documents\letter.txt".into()],
        ..Behaviour::default()
    });
    let folder = b.layout().program_files("Fixture");
    fs::remove_dir_all(&folder).unwrap();
    assert!(b.run(&[]).success());
    let session = b.ended();
    assert!(folder.join("Documents/letter.txt").exists(), "{}", b.log(&session));
}

#[test]
fn a_link_request_reaches_the_watcher() {
    let b = bottle(Behaviour {
        open_url: Some("https://example.org/never-opened".into()),
        ..sleeps(500)
    });
    // The other answers would reach the person or the browser; they are tested without either.
    fs::write(b.layout().links(b.id), "never\n").unwrap();
    let requests = b.layout().requests(b.id);
    fs::create_dir_all(&requests).unwrap();
    fs::write(requests.join("old.txt"), "https://example.org/old").unwrap();
    assert!(b.run(&[]).success());
    let session = b.ended();
    b.wait_for_nobody();
    assert_eq!(fs::read_dir(&requests).unwrap().count(), 0);
    let log = b.log(&session);
    assert!(!log.contains("web link not opened"), "{log}");
}

#[test]
fn missing_and_damaged_parts() {
    let b = bottle(sleeps(100));
    let l = b.layout();
    let check = |exit: i32, code: Code| {
        assert_eq!(b.run(&[]).code(), Some(exit), "{code}");
        let problems = b.problems();
        assert_eq!(
            problems.iter().map(|p| p.code).collect::<Vec<_>>(),
            [code],
            "{problems:?}"
        );
        assert_eq!((problems[0].bottle, problems[0].program), (b.id, b.program));
        // Of the program, never of a file of ours.
        assert!(
            problems[0].params.get("name").is_none_or(|n| n == "Fixture"),
            "{problems:?}"
        );
        fs::remove_dir_all(l.problems()).unwrap();
        assert!(b.sessions().is_empty());
    };
    let aside = l.support.join("work/aside");
    for (part, exit, code) in [
        (b.fixture(), 69, Code::NotFound),
        (b.tree(), 69, Code::NotFound),
        (l.engine(&oc_testkit::engine_id()), 69, Code::EngineMissing),
        (l.bottle_file(b.id), 69, Code::NotFound),
    ] {
        fs::rename(&part, &aside).unwrap();
        check(exit, code);
        fs::rename(&aside, &part).unwrap();
    }
    let text = fs::read_to_string(l.bottle_file(b.id)).unwrap();
    fs::write(l.bottle_file(b.id), &text[..text.len() / 2]).unwrap();
    check(65, Code::BadData);
    fs::write(l.bottle_file(b.id), text.replace("live_tree = 1", "live_tree = 0")).unwrap();
    check(71, Code::BottleChanging);
    fs::write(l.bottle_file(b.id), text).unwrap();
    // This one is written before every start anyway.
    fs::remove_file(l.rules(b.id)).unwrap();
    assert!(b.run(&[]).success());
    assert!(l.rules(b.id).is_file());
}

/// A Mac app starts while OpenCross is closed, so nobody else has asked.
#[test]
fn a_mac_that_cannot_run_windows_programs() {
    let b = bottle(sleeps(100));
    let started = b
        .command(&[])
        .env(oc_proc::mac::TEST_MAC, "27.1 arm64 no")
        .status()
        .unwrap();
    assert!(!started.success());
    assert_eq!(b.problems()[0].code, Code::MacUnsuitable);
    assert!(b.sessions().is_empty());
}

#[test]
fn a_mac_app_that_outlived_its_program() {
    let b = bottle(sleeps(100));
    fs::remove_file(b.layout().bottle_file(b.id)).unwrap();
    assert_eq!(b.run(&["--launcher", "/Applications/My Game.app"]).code(), Some(69));
    let problem = &b.problems()[0];
    assert_eq!((problem.code, &*problem.params["name"]), (Code::NotFound, "My Game"));
}

#[test]
fn without_a_sandbox_nothing_starts() {
    let b = bottle(Behaviour {
        writes: vec![r"C:\started.txt".into()],
        ..Behaviour::default()
    });
    // The sandbox refuses a link, and only the launch itself is told about the Mac app: the watcher runs by then.
    let app = b.layout().launchers.join("Fixture.app");
    symlink("/nowhere", &app).unwrap();
    assert_eq!(b.run(&["--launcher", app.to_str().unwrap()]).code(), Some(72));
    let session = b.ended();
    assert_eq!((session.outcome, session.acknowledged), (Outcome::NoWindow, true));
    wait_until("the problem", SOON, || !b.problems().is_empty());
    assert_eq!(b.problems()[0].code, Code::SandboxFailed);
    assert!(!b.tree().join("drive_c/started.txt").exists());
    b.wait_for_nobody();
}

#[test]
fn files_opened_by_others_stay_outside() {
    let b = bottle(Behaviour::hangs());
    let (mut reader, writer) = std::io::pipe().unwrap();
    let mut command = b.command(&[]);
    let keep = std::os::fd::AsRawFd::as_raw_fd(&writer);
    // SAFETY: only a system call between `fork` and `exec`.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut command, move || match libc::fcntl(keep, libc::F_SETFD, 0) {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        })
    };
    let mut launch = command.spawn().unwrap();
    drop(writer);
    // Ends only when no process holds the other side any more, while the program still runs.
    let (done, end) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(reader.read(&mut [0]).unwrap()));
    assert_eq!(end.recv_timeout(SOON), Ok(0));
    b.wait_for_program();
    launch.kill().unwrap();
    wait_for_end(&mut launch);
}
