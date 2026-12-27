//! The public functions through the real adapter, helper, sandbox and launchers. Only the engine's programs are fake.

use oc_bottles::Store;
use oc_engine::Mach9;
use oc_install::{Installed, JobSink, Request, Services, What, install, recover, undo};
use oc_model::*;
use oc_testkit::{Behaviour, MockFetcher, Pe, TestHome, behaviour::Spawn, built_program, processes_in, write_program};
use std::{fs, path::PathBuf, sync::Mutex, thread, time::Duration};

struct Bench {
    store: Store,
    engine: Mach9,
    fetcher: MockFetcher,
    cancel: CancelToken,
    home: TestHome,
}

#[derive(Default)]
struct Sink(Mutex<Option<JobState>>);
impl oc_archive::AskPassword for Sink {
    fn password(&self, archive: &str, _: bool) -> Result<oc_archive::Password> {
        Err(OcError::new(Code::ArchiveLocked, format!("{archive} needs a password")))
    }
}
impl JobSink for Sink {
    fn update(&self, state: JobState, _: Option<f64>, _: &str) {
        *self.0.lock().unwrap() = Some(state);
    }
    fn quiet(&self, _: u32) {}
    fn ask(&self, _: &[oc_archive::OwnProgram]) -> Result<Vec<PathBuf>> {
        Err(OcError::new(Code::Cancelled, "nobody is there"))
    }
}

impl Bench {
    fn new() -> Self {
        let home = TestHome::new();
        let folder = home.with_fake_engine();
        home.with_helper();
        let l = &home.layout;
        fs::copy(built_program("opencross-launcher").unwrap(), l.stub()).unwrap();
        fs::write(l.runner(), Pe::new(Arch::X64).console().build()).unwrap();
        fs::create_dir_all(l.home.join("Downloads")).unwrap();
        Self {
            store: Store::new(l.clone()),
            engine: Mach9::with_engine(l.clone(), oc_testkit::engine_id(), oc_engine::server_base(), folder),
            fetcher: MockFetcher::new(l),
            cancel: CancelToken::default(),
            home,
        }
    }
    fn services(&self) -> Services<'_> {
        Services {
            layout: &self.home.layout,
            store: &self.store,
            engine: &self.engine,
            fetcher: &self.fetcher,
        }
    }
    fn install(&self, behaviour: &Behaviour, bottle: Option<BottleId>, sink: &Sink) -> Result<Installed> {
        let file = self.home.layout.home.join("Downloads/App.exe");
        write_program(&file, behaviour);
        let request = Request {
            job: JobId::new(),
            what: What::File(Box::new(oc_testkit::installer(&file, InstallerFamily::Nsis))),
            bottle,
            visible: false,
        };
        install(&self.services(), &request, sink, &self.cancel)
    }
    #[track_caller]
    fn assert_nothing_runs(&self) {
        assert_eq!(processes_in(self.home.path()).len(), 0);
    }
}

/// So that macOS forgets the test's launchers.
impl Drop for Bench {
    fn drop(&mut self) {
        for p in self.store.list().unwrap_or_default().iter().flat_map(|b| &b.programs) {
            let _ = oc_launchers::remove(&self.home.layout, p.id);
        }
    }
}

#[test]
fn install_update_and_undo() {
    let bench = Bench::new();
    let sink = Sink::default();
    let setup = Behaviour {
        exit: 3010,
        ..Behaviour::installs("App", Behaviour::default())
    };
    let installed = bench.install(&setup, None, &sink).unwrap();
    assert_eq!(*sink.0.lock().unwrap(), Some(JobState::Finished));
    let b = bench.store.load(installed.bottle).unwrap();
    assert_eq!((b.live_tree, b.programs.len()), (1, 1));
    let launcher = bench.home.layout.launchers.join("App.app");
    assert!(launcher.join("Contents/Resources/launcher.toml").is_file());
    let receipt = bench.store.receipt(b.id, b.programs[0].id).unwrap().unwrap();
    assert_eq!(receipt.exit_code, Some(3010));

    let more = Behaviour::installs("More", Behaviour::default());
    bench.install(&more, Some(b.id), &sink).unwrap();
    assert_eq!(bench.store.load(b.id).unwrap().programs.len(), 2);
    assert!(bench.home.layout.launchers.join("More.app").exists());
    undo(&bench.services(), b.id).unwrap();
    assert_eq!(bench.store.load(b.id).unwrap().programs, b.programs);
    assert!(!bench.home.layout.launchers.join("More.app").exists());
    assert_eq!(bench.store.trees(b.id).unwrap(), [1]);
    assert_eq!(recover(&bench.services()).unwrap(), []);
    bench.assert_nothing_runs();
}

#[test]
fn launch_now() {
    let bench = Bench::new();
    let mut setup = Behaviour::installs("App", Behaviour::hangs());
    setup.spawn = vec![Spawn {
        path: Some(r"C:\Program Files\App\App.exe".into()),
        ..Spawn::default()
    }];
    let installed = bench.install(&setup, None, &Sink::default()).unwrap();
    assert_eq!(installed.launch, Some(installed.programs[0]));
    bench.assert_nothing_runs();
}

#[test]
fn cancel_ends_every_process() {
    let bench = Bench::new();
    let mut setup = Behaviour::hangs();
    // One that does not go when asked.
    setup.spawn = vec![Spawn {
        at_start: true,
        behaviour: Some(Behaviour {
            ignore_term: true,
            ..Behaviour::hangs()
        }),
        ..Spawn::default()
    }];
    thread::scope(|scope| {
        let job = scope.spawn(|| bench.install(&setup, None, &Sink::default()));
        // The runner, the installer, its child, and the server.
        oc_testkit::wait_until("the installer", Duration::from_secs(20), || {
            processes_in(bench.home.path()).len() >= 4
        });
        bench.cancel.cancel();
        assert_eq!(job.join().unwrap().unwrap_err().code, Code::Cancelled);
    });
    bench.assert_nothing_runs();
    assert_eq!(bench.store.ids().unwrap(), []);
    assert_eq!(fs::read_dir(bench.home.layout.jobs()).unwrap().count(), 0);
}

#[test]
fn an_installer_that_is_stopped_from_outside() {
    // The session is stopped while the installer works: that is no success, whatever code the processes end with.
    let bench = Bench::new();
    let setup = Behaviour {
        sleep_ms: 600_000,
        ..Behaviour::installs("App", Behaviour::default())
    };
    thread::scope(|scope| {
        let job = scope.spawn(|| bench.install(&setup, None, &Sink::default()));
        let tree = || Some(bench.home.layout.tree(*bench.store.ids().unwrap().first()?, 1));
        oc_testkit::wait_until("the installer", Duration::from_secs(20), || {
            let session = tree().and_then(|tree| bench.engine.session(&tree).ok()?);
            session.is_some_and(|s| s.processes.iter().any(|p| p.image.ends_with("App.exe")))
        });
        let tree = tree().unwrap();
        bench.engine.stop_and_confirm(&tree, Duration::from_secs(20)).unwrap();
        assert_eq!(job.join().unwrap().unwrap_err().code, Code::InstallerFailed);
    });
    assert_eq!(bench.store.ids().unwrap(), []);
    bench.assert_nothing_runs();
}
