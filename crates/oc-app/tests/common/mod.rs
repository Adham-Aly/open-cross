//! The whole service on the mock engine. Mac apps are really built, but nothing is ever opened: the tests get the request.

#![allow(dead_code, reason = "not every test file uses everything")]

use oc_app::{App, EngineSource, Event, Events, JobPhase, JobView, Nap, NapPreference, Options, Outside, ProgramView};
use oc_engine::setup::{in_use, is_ready_as};
use oc_model::*;
use oc_testkit::{Behaviour, MockEngine, MockFetcher, Pe, TestHome, behaviour::Write, wait_until, write_program};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

/// As in `--asked`.
pub fn micros_now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.unwrap().as_micros() as u64
}

pub const LONG: Duration = Duration::from_secs(60);

type Listener = Box<dyn Fn(&Event) + Send + Sync>;
/// Launchers that were to be opened, with their arguments.
type Opened = Arc<Mutex<Vec<(PathBuf, Vec<String>)>>>;

#[derive(Default)]
pub struct Heard {
    events: Mutex<Vec<Event>>,
    listener: Mutex<Option<Arc<Listener>>>,
}
impl Events for Heard {
    fn event(&self, event: Event) {
        let listener = self.listener.lock().unwrap().clone();
        if let Some(listener) = listener {
            listener(&event);
        }
        self.events.lock().unwrap().push(event);
    }
}
impl Heard {
    pub fn all(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }
    pub fn clear(&self) {
        self.events.lock().unwrap().clear();
    }
    pub fn listen(&self, listener: impl Fn(&Event) + Send + Sync + 'static) {
        *self.listener.lock().unwrap() = Some(Arc::new(Box::new(listener)));
    }
    pub fn phases(&self, job: &str) -> Vec<JobPhase> {
        let mut phases: Vec<_> = self
            .all()
            .into_iter()
            .filter_map(|e| match e {
                Event::Job(j) if j.id == job => Some(j.phase),
                _ => None,
            })
            .collect();
        phases.dedup();
        phases
    }
}

/// Gives the mock engine. Setting it up waits for as long as `hold` is locked.
struct Source {
    engine: Arc<MockEngine>,
    hold: Arc<Mutex<()>>,
}
/// Lets one mock serve several runs of the service, and stand for each release that a home has.
struct Shared(Arc<MockEngine>, EngineId);
impl Engine for Shared {
    fn id(&self) -> &EngineId {
        &self.1
    }
    fn check(&self) -> Result<()> {
        self.0.check()
    }
    fn create_template(&self, dest: &Path, p: &dyn Progress) -> Result<()> {
        self.0.create_template(dest, p)
    }
    fn rules_text(&self, b: &BottleFile) -> Result<String> {
        self.0.rules_text(b)
    }
    fn has_visual_cpp(&self) -> bool {
        self.0.has_visual_cpp()
    }
    fn plan_program(&self, r: &LaunchRequest<'_>) -> Result<LaunchPlan> {
        self.0.plan_program(r)
    }
    fn plan_command(&self, b: &BottleFile, tree: u32, c: &[String], read: &[PathBuf]) -> Result<LaunchPlan> {
        self.0.plan_command(b, tree, c, read)
    }
    fn run_until(&self, plan: &LaunchPlan, limit: Option<Duration>, c: &CancelToken) -> Result<RunOutput> {
        self.0.run_until(plan, limit, c)
    }
    fn apply_settings(&self, b: &BottleFile, tree: u32) -> Result<()> {
        self.0.apply_settings(b, tree)
    }
    fn session(&self, tree: &Path) -> Result<Option<Session>> {
        self.0.session(tree)
    }
    fn stop_and_confirm(&self, tree: &Path, limit: Duration) -> Result<()> {
        self.0.stop_and_confirm(tree, limit)
    }
    fn stop_and_save(&self, tree: &Path, limit: Duration) -> Result<bool> {
        self.0.stop_and_save(tree, limit)
    }
}
impl EngineSource for Source {
    fn engine(&self, l: &Layout) -> Arc<dyn Engine> {
        let id = if by_release(l) {
            in_use(l)
        } else {
            self.engine.id().clone()
        };
        Arc::new(Shared(self.engine.clone(), id))
    }
    fn set_up(
        &self,
        l: &Layout,
        _: &dyn Fetcher,
        local: Option<&Path>,
        p: &dyn Progress,
        c: &CancelToken,
    ) -> Result<()> {
        if local.is_some_and(|l| !l.exists()) {
            return Err(OcError::new(Code::EngineDownload, "the test has no such file"));
        }
        if no_internet(l).exists() {
            return Err(OcError::new(Code::EngineDownload, "the test has no internet"));
        }
        p.report(Step::Downloading, 120_000_000, Some(294_848_608));
        while self.hold.try_lock().is_err() {
            c.check()?;
            std::thread::sleep(Duration::from_millis(5));
        }
        mark_ready(l);
        Ok(())
    }
}

/// Stands for the preference of the account, which no test writes.
#[derive(Clone)]
pub struct Preference(Arc<Mutex<Nap>>);
impl Preference {
    pub fn set(&self, value: Nap) {
        *self.0.lock().unwrap() = value;
    }
    pub fn value(&self) -> Nap {
        self.read()
    }
}
impl NapPreference for Preference {
    fn read(&self) -> Nap {
        *self.0.lock().unwrap()
    }
    fn turn_off(&self) -> Result<()> {
        self.set(Nap::Off);
        Ok(())
    }
    fn forget(&self) -> Result<()> {
        self.set(Nap::Unset);
        Ok(())
    }
}

/// The version of macOS that this process sees. None: the real one.
pub fn pretend_macos(version: Option<&str>) {
    let name = oc_proc::mac::TEST_MAC;
    // SAFETY: the service is closed whenever this is called, and nothing else there reads or writes the environment.
    unsafe {
        match version {
            Some(version) => std::env::set_var(name, format!("{version} arm64 yes")),
            None => std::env::remove_var(name),
        }
    }
}

/// While this file is there, no set-up gets anything.
pub fn no_internet(l: &Layout) -> PathBuf {
    l.support.join("no-internet")
}

/// Has the home a release of the engine, and not the mock with its own ID?
fn by_release(l: &Layout) -> bool {
    is_ready_as(l, &in_use(l)) && !l.engine_ready(&oc_testkit::engine_id()).exists()
}

/// Puts there what the service takes for a complete engine. The mock itself needs none of it.
fn mark_ready(l: &Layout) {
    let mocks = (!by_release(l)).then(oc_testkit::engine_id);
    mark_as_ready(l, [oc_engine::engine_id()].into_iter().chain(mocks));
}

pub fn mark_as_ready(l: &Layout, ids: impl IntoIterator<Item = EngineId>) {
    for id in ids {
        let bin = l.engine(&id).join("wine/bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("wine"), "").unwrap();
        let template = l.template(&id);
        if !template.exists() {
            let mocks = l.template(&oc_testkit::engine_id());
            let copied = Command::new("/bin/cp")
                .arg("-R")
                .args([mocks, template])
                .status()
                .unwrap();
            assert!(copied.success());
        }
        fs::write(l.engine_ready(&id), oc_engine::setup::ready_mark()).unwrap();
    }
}

pub struct Service {
    pub app: App,
    pub heard: Arc<Heard>,
    pub opened: Opened,
    pub engine: Arc<MockEngine>,
    pub fetcher: Arc<MockFetcher>,
    pub setup_hold: Arc<Mutex<()>>,
    pub home: Arc<TestHome>,
    pub nap: Preference,
    /// How the start went.
    pub startup: Result<()>,
    /// The next run takes over the Mac apps.
    goes_on: bool,
}

impl Service {
    /// With the engine set up, started, and watching.
    pub fn new() -> Self {
        let home = Self::home();
        mark_ready(&home.layout);
        let engine = Arc::new(MockEngine::new(&home.layout));
        Self::start(home, engine, Preference(Arc::new(Mutex::new(Nap::Unset))), true).sound()
    }
    /// Like `new`, with other folders. `move_folders` gets the standard ones and says which are used in the end.
    pub fn in_folders(move_folders: impl FnOnce(&Layout) -> Layout) -> Self {
        let home = Self::home();
        mark_ready(&home.layout);
        let engine = Arc::new(MockEngine::new(&move_folders(&home.layout)));
        Self::start(home, engine, Preference(Arc::new(Mutex::new(Nap::Unset))), true).sound()
    }
    /// Like the real app, which also removes what macOS keeps for it: `outside` says where, in the home of the test.
    pub fn with_outside(outside: fn(&Path) -> Outside) -> Self {
        let home = Self::home();
        mark_ready(&home.layout);
        let engine = Arc::new(MockEngine::new(&home.layout));
        let nap = Preference(Arc::new(Mutex::new(Nap::Unset)));
        Self::start_with(home, engine, nap, true, Some(outside)).sound()
    }
    /// With this Mac's own release in place of the mock's ID.
    pub fn with_release() -> Self {
        let home = Self::home();
        mark_as_ready(&home.layout, [oc_engine::engine_id()]);
        let engine = Arc::new(MockEngine::new(&home.layout));
        Self::start(home, engine, Preference(Arc::new(Mutex::new(Nap::Unset))), true).sound()
    }
    pub fn without_engine() -> Self {
        let home = Self::home();
        let engine = Arc::new(MockEngine::new(&home.layout));
        Self::start(home, engine, Preference(Arc::new(Mutex::new(Nap::Unset))), true).sound()
    }
    #[track_caller]
    fn sound(self) -> Self {
        assert!(self.startup.is_ok(), "{:?}", self.startup);
        self
    }
    fn home() -> Arc<TestHome> {
        let home = TestHome::new();
        home.with_template();
        Arc::new(home)
    }
    fn start(home: Arc<TestHome>, engine: Arc<MockEngine>, nap: Preference, watches: bool) -> Self {
        Self::start_with(home, engine, nap, watches, None)
    }
    fn start_with(
        home: Arc<TestHome>,
        engine: Arc<MockEngine>,
        nap: Preference,
        watches: bool,
        outside: Option<fn(&Path) -> Outside>,
    ) -> Self {
        // Else the log of the first test in this process, for all of them, would come back into its deleted folder.
        let _ = tracing::subscriber::set_global_default(tracing::subscriber::NoSubscriber::new());
        let l = &home.layout;
        let originals = home.path().join("originals");
        fs::create_dir_all(&originals).unwrap();
        // Nothing starts them here.
        for name in ["opencross-helper", "opencross-launcher"] {
            fs::write(originals.join(name), fs::read("/usr/bin/true").unwrap()).unwrap();
            fs::set_permissions(originals.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        }
        // The mock knows the runner by its name, as long as the file says nothing else.
        fs::write(originals.join("oc-runner.exe"), Pe::new(Arch::X64).console().build()).unwrap();
        let (heard, setup_hold, fetcher) = (Arc::<Heard>::default(), Arc::default(), Arc::new(MockFetcher::new(l)));
        let opened = Opened::default();
        let options = Options {
            layout: l.clone(),
            originals,
            engine: Box::new(Source {
                engine: engine.clone(),
                hold: Arc::clone(&setup_hold),
            }),
            fetcher: fetcher.clone(),
            opener: Box::new({
                let opened = opened.clone();
                move |launcher, arguments| {
                    assert!(launcher.join("Contents/Resources/launcher.toml").is_file());
                    opened.lock().unwrap().push((launcher.into(), arguments.to_vec()));
                    Ok(())
                }
            }),
            nap: Some(Box::new(nap.clone())),
            outside: outside.map(|make| make(&l.home)),
        };
        let app = App::with(options, heard.clone()).unwrap();
        let startup = app.startup();
        if watches {
            app.watch().unwrap();
        } else {
            app.finish_startup();
        }
        Self {
            app,
            heard,
            opened,
            engine,
            fetcher,
            setup_hold,
            home,
            nap,
            startup,
            goes_on: false,
        }
    }
    /// The program is gone and its files are still there, as after a removal of everything but those.
    pub fn leave_only_files(&self, p: &ProgramView) {
        let store = oc_bottles::Store::new(self.layout().clone());
        store.delete(p.bottle.parse().unwrap(), false).unwrap();
        self.app.refresh();
    }
    /// The app ends and starts again, on the same folders and the same engine.
    pub fn restarted(self) -> Self {
        self.restarted_after(|| {})
    }
    /// The same, with something that happens while the app is closed.
    pub fn restarted_after(self, meanwhile: impl FnOnce()) -> Self {
        self.started_after(meanwhile).sound()
    }
    /// The same when the start may go wrong: see `startup`.
    pub fn started_after(self, meanwhile: impl FnOnce()) -> Self {
        let nap = self.nap.clone();
        let (home, engine) = self.closed();
        meanwhile();
        Self::start(home, engine, nap, true)
    }
    /// The same for a process like `ocx`, which only does what it was called for.
    pub fn called_after(self, meanwhile: impl FnOnce()) -> Self {
        let nap = self.nap.clone();
        let (home, engine) = self.closed();
        meanwhile();
        Self::start(home, engine, nap, false).sound()
    }
    fn closed(mut self) -> (Arc<TestHome>, Arc<MockEngine>) {
        let (home, engine) = (self.home.clone(), self.engine.clone());
        self.app.close().unwrap();
        self.goes_on = true;
        drop(self);
        // Gone when everything was removed.
        if let Ok(lock) = fs::File::open(home.layout.app_lock()) {
            wait_until("the threads of the old service to end", LONG, || {
                lock.try_lock().is_ok()
            });
        }
        (home, engine)
    }

    pub fn layout(&self) -> &Layout {
        &self.home.layout
    }

    /// Writes a program into the person's folder.
    pub fn file(&self, name: &str, behaviour: &Behaviour) -> String {
        let path = self.layout().home.join("Downloads").join(name);
        write_program(&path, behaviour);
        path.to_str().unwrap().into()
    }

    pub fn job(&self, id: &str) -> Option<JobView> {
        self.app.library().unwrap().jobs.into_iter().find(|j| j.id == id)
    }
    /// Waits for the end of a job.
    #[track_caller]
    pub fn ended(&self, id: &str) -> JobView {
        self.wait_job(id, "end", |j| j.phase.has_ended())
    }
    #[track_caller]
    pub fn wait_job(&self, id: &str, what: &str, holds: impl Fn(&JobView) -> bool) -> JobView {
        let mut last = None;
        wait_until(&format!("the job to {what}"), LONG, || {
            last = self.job(id);
            last.as_ref().is_some_and(&holds)
        });
        last.unwrap()
    }
    #[track_caller]
    pub fn done(&self, id: &str) -> JobView {
        let job = self.ended(id);
        assert_eq!(job.phase, JobPhase::Done, "{:?}", job.message);
        job
    }

    /// Installs a program and returns it.
    #[track_caller]
    pub fn installed(&self, name: &str) -> ProgramView {
        let file = self.file(
            &format!("{name} setup.exe"),
            &Behaviour::installs(name, Behaviour::hangs()),
        );
        let job = self.done(&self.app.install(&file, None, false).unwrap());
        self.program(&job.added[0])
    }
    pub fn programs(&self) -> Vec<ProgramView> {
        self.app.library().unwrap().programs
    }
    #[track_caller]
    pub fn program(&self, id: &str) -> ProgramView {
        self.programs()
            .into_iter()
            .find(|p| p.id == id)
            .expect("the program is in the library")
    }
    pub fn bottle(&self, p: &ProgramView) -> BottleFile {
        oc_bottles::files::read(&self.layout().bottle_file(p.bottle.parse().unwrap())).unwrap()
    }
    pub fn jobs_left(&self) -> usize {
        fs::read_dir(self.layout().jobs()).map_or(0, Iterator::count)
    }

    /// Pretends that a program was opened: a real process stands for it, and the session file a watcher would write.
    pub fn session(&self, p: &ProgramView) -> Running {
        let child = Command::new("/bin/sleep")
            .arg("600")
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        let bottle = self.bottle(p);
        let log = self.layout().logs(p.id.parse().unwrap()).join("1.log");
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        fs::write(&log, "# Program: x\n").unwrap();
        let file = SessionFile {
            schema: 1,
            program: Some(p.id.parse().unwrap()),
            tree: bottle.live_tree,
            main_pid: pid,
            main_start: oc_proc::start_time(pid).unwrap(),
            owns_session: true,
            started: oc_testkit::now(),
            ended: None,
            window_seen: false,
            outcome: Outcome::Running,
            acknowledged: false,
            start: Default::default(),
            log,
        };
        let running = Running {
            child,
            file,
            store: oc_bottles::Store::new(self.layout().clone()),
            bottle: bottle.id,
        };
        running.write();
        running
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if self.goes_on {
            return;
        }
        // Makes macOS forget the apps that were built here.
        for program in oc_launchers::paths(self.layout()).unwrap_or_default().into_keys() {
            let _ = oc_launchers::remove(self.layout(), program);
        }
    }
}

/// A process that stands for an open program.
pub struct Running {
    child: Child,
    pub file: SessionFile,
    store: oc_bottles::Store,
    bottle: BottleId,
}
impl Running {
    pub fn write(&self) {
        self.store.save_session(self.bottle, &self.file).unwrap();
    }
    pub fn shows_window(&mut self) {
        self.file.window_seen = true;
        self.write();
    }
    pub fn ends(&mut self, outcome: Outcome) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        (self.file.ended, self.file.outcome) = (Some(oc_testkit::now()), outcome);
        self.write();
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Steam's installer, which does `also` besides leaving Steam in its folder.
pub fn serve_steam(s: &Service, also: Behaviour) {
    serve_steam_into(s, r"G:\Steam", also);
}
pub fn serve_steam_into(s: &Service, folder: &str, also: Behaviour) {
    let steam = Behaviour {
        writes: vec![Write::Program {
            path: format!(r"{folder}\steam.exe"),
            program: Box::new(Behaviour::hangs()),
        }],
        ..also
    };
    let mut file = Pe::new(Arch::X86).build();
    // What NSIS leaves in its installers.
    file.extend([0, 0, 0, 0, 0xef, 0xbe, 0xad, 0xde]);
    file.extend(b"NullsoftInst");
    file.resize(file.len().next_multiple_of(512), 0);
    file.extend(steam.trailer());
    s.fetcher.serve(&oc_steam::installer().file_name, file);
}
pub fn with_steam(s: &Service) -> ProgramView {
    serve_steam(s, Behaviour::default());
    let job = s.done(&s.app.add_steam(None).unwrap());
    let steam = s.program(&job.added[0]);
    assert!(steam.is_steam && steam.steam_app.is_none());
    steam
}
/// Puts a game where Steam would, and returns its manifest.
pub fn add_game(s: &Service, name: &str) -> PathBuf {
    let apps = s.layout().steam.join("Steam/steamapps");
    fs::create_dir_all(apps.join("common/Half")).unwrap();
    let list = "\"libraryfolders\"\n{\n\"0\"\n{\n\"path\" \"G:\\\\Steam\"\n}\n}\n";
    fs::write(apps.join("libraryfolders.vdf"), list).unwrap();
    let file = apps.join("appmanifest_70.acf");
    let text = format!(
        "\"AppState\"\n{{\n\"appid\" \"70\"\n\"name\" \"{name}\"\n\"StateFlags\" \"4\"\n\"installdir\" \"Half\"\n}}\n"
    );
    fs::write(&file, text).unwrap();
    file
}
pub fn game(s: &Service) -> Option<ProgramView> {
    s.programs().into_iter().find(|p| p.steam_app == Some(70))
}
