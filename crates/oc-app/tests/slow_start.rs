//! Stop during a start that takes longer than anybody waits: the real helper on the fake engine, without windows.

mod common;

use common::*;
use oc_app::{App, GivenEngine, Options, ProgramView, RunState};
use oc_model::*;
use oc_testkit::{Behaviour, MockFetcher, Pe, TestHome, built_program, processes_in, wait_until, write_program};
use rustix::fs::{FlockOperation, flock};
use std::{
    fs,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

struct Slow {
    app: App,
    /// The helpers that were started, which become the programs.
    started: Arc<Mutex<Vec<Child>>>,
    /// macOS takes as long to start a Mac app as this is held.
    macos: Arc<Mutex<()>>,
    /// Has macOS been asked for a Mac app?
    was_asked: Arc<AtomicBool>,
    home: TestHome,
}

impl Slow {
    /// With one program of this name.
    fn with(program: &str) -> Self {
        let home = TestHome::new();
        let folder = home.path().join("fake-engine");
        oc_testkit::fake_engine(&folder).unwrap();
        let originals = home.path().join("originals");
        fs::create_dir_all(&originals).unwrap();
        fs::copy(
            built_program("opencross-helper").unwrap(),
            originals.join("opencross-helper"),
        )
        .unwrap();
        fs::copy("/usr/bin/true", originals.join("opencross-launcher")).unwrap();
        fs::write(originals.join("oc-runner.exe"), Pe::new(Arch::X64).console().build()).unwrap();
        let (started, macos) = (Arc::<Mutex<Vec<Child>>>::default(), Arc::<Mutex<()>>::default());
        let was_asked = Arc::<AtomicBool>::default();
        let options = Options {
            layout: home.layout.clone(),
            originals,
            engine: Box::new(GivenEngine(folder)),
            fetcher: Arc::new(MockFetcher::new(&home.layout)),
            opener: Box::new({
                let (started, macos, helper) = (started.clone(), macos.clone(), home.layout.helper());
                let was_asked = was_asked.clone();
                move |launcher, arguments| {
                    was_asked.store(true, Ordering::SeqCst);
                    drop(macos.lock());
                    let file: LauncherFile =
                        oc_bottles::files::read(&launcher.join("Contents/Resources/launcher.toml")).unwrap();
                    let (bottle, program) = (file.bottle.to_string(), file.program.to_string());
                    let child = Command::new(&helper)
                        .args(["launch", "--bottle", &bottle, "--program", &program])
                        .args(arguments)
                        .stdin(Stdio::null())
                        .spawn()
                        .unwrap();
                    started.lock().unwrap().push(child);
                    Ok(())
                }
            }),
            nap: None,
            outside: None,
        };
        let app = App::with(options, Arc::new(Heard::default())).unwrap();
        app.startup().unwrap();
        app.watch().unwrap();
        let s = Self {
            app,
            started,
            macos,
            was_asked,
            home,
        };
        s.done(&s.app.set_up_engine(None).unwrap());
        let file = s.home.path().join("Downloads").join(program);
        write_program(&file, &Behaviour::hangs());
        s.done(&s.app.install(file.to_str().unwrap(), None, false).unwrap());
        s
    }
    #[track_caller]
    fn done(&self, job: &str) {
        wait_until("the job to end", LONG, || {
            let jobs = self.app.library().unwrap().jobs;
            let job = jobs.iter().find(|j| j.id == job).unwrap();
            assert!(job.message.is_none(), "{job:?}");
            job.phase.has_ended()
        });
    }
    fn program(&self) -> ProgramView {
        let [program] = &self.app.library().unwrap().programs[..] else {
            panic!("one program was installed")
        };
        program.clone()
    }
    /// Keeps the helper waiting for its turn, as another start in the same bottle does.
    fn busy(&self, bottle: &str) -> fs::File {
        let sessions = fs::File::open(self.home.layout.sessions(bottle.parse().unwrap())).unwrap();
        flock(&sessions, FlockOperation::LockExclusive).unwrap();
        sessions
    }
    /// Nothing of the program comes up, and nothing is told about it.
    #[track_caller]
    fn stays_away(&self, id: &str) {
        let ended = || self.started.lock().unwrap()[0].try_wait().unwrap().is_some();
        wait_until("the start to be given up", LONG, ended);
        assert!(self.app.sessions(id).unwrap().is_empty(), "the program was started");
        // The app itself looks once a second.
        thread::sleep(Duration::from_millis(1500));
        for program in self.app.library().unwrap().programs {
            assert_eq!((program.state, program.problem), (RunState::Idle, None));
        }
        let engine = self.home.layout.engine(&oc_engine::engine_id());
        assert!(processes_in(&fs::canonicalize(engine).unwrap()).is_empty());
    }
}
impl Drop for Slow {
    fn drop(&mut self) {
        // After a failure as well: a second panic would hide the first one.
        for child in &mut *self.started.lock().unwrap_or_else(PoisonError::into_inner) {
            let _ = child.kill();
            let _ = child.wait();
        }
        for program in oc_launchers::paths(&self.home.layout).unwrap_or_default().into_keys() {
            let _ = oc_launchers::remove(&self.home.layout, program);
        }
    }
}

/// Another start in the same bottle, or an old session that takes long to end, keeps the helper waiting.
#[test]
fn a_stop_is_remembered_by_a_helper_that_waits() {
    let s = Slow::with("Fx.exe");
    let p = s.program();
    let busy = s.busy(&p.bottle);
    s.app.open_program(&p.id).unwrap();
    s.app.stop(&p.id).unwrap();
    assert_eq!(s.program().state, RunState::Idle);
    drop(busy);
    s.stays_away(&p.id);

    // It counts for that start only.
    s.app.open_program(&p.id).unwrap();
    wait_until("the program", LONG, || !s.app.sessions(&p.id).unwrap().is_empty());
    s.app.stop(&p.id).unwrap();
    assert_eq!(s.program().state, RunState::Idle);
}

/// The start of a game first opens Steam's own Mac app, whose process would be younger than the stop.
#[test]
fn a_game_that_was_stopped_does_not_open_steam() {
    let s = Slow::with("steam.exe");
    let steam = s.program();
    let game = ProgramEntry {
        target: Target::SteamGame { app_id: 70 },
        ..oc_testkit::program("Half", "")
    };
    let id = game.id.to_string();
    let store = oc_bottles::Store::new(s.home.layout.clone());
    let to_steam = &mut |b: &mut BottleFile| {
        b.kind = BottleKind::Steam;
        b.programs.push(game.clone());
        Ok(())
    };
    store.update(steam.bottle.parse().unwrap(), to_steam).unwrap();
    s.app.refresh();

    let busy = s.busy(&steam.bottle);
    s.app.open_program(&id).unwrap();
    s.app.stop(&id).unwrap();
    drop(busy);
    s.stays_away(&id);
    // It says so only when it has not handed the game to Steam.
    let log = fs::read_to_string(s.home.layout.own_logs().join("helper.log")).unwrap();
    assert!(log.contains(&format!("{id} was stopped before it started")), "{log}");
}

/// On a busy Mac the helper itself may only begin after the person has given up.
#[test]
fn a_stop_is_remembered_until_macos_has_started_the_helper() {
    let s = Slow::with("Fx.exe");
    let p = s.program();
    let busy = s.macos.lock().unwrap();
    thread::scope(|t| {
        let open = t.spawn(|| s.app.open_program(&p.id));
        // A stop from before that keeps macOS from being asked at all.
        wait_until("the start", LONG, || s.was_asked.load(Ordering::SeqCst));
        assert_eq!(s.program().state, RunState::Starting);
        s.app.stop(&p.id).unwrap();
        assert_eq!(s.program().state, RunState::Idle);
        drop(busy);
        open.join().unwrap().unwrap();
    });
    s.stays_away(&p.id);
}
