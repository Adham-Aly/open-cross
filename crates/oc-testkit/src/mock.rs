//! `Engine` and `Fetcher` without processes and without network, for tests of the code that uses them.
//!
//! Programs do what is written behind the end of their file, see [`Behaviour`](crate::Behaviour), as on the fake engine. Here
//! they are threads.

use crate::{
    machine::{Halt, Job, JobEvent, Look, Machine, Program, Run},
    programs,
    registry::{Answer, Registry, Request},
    tree,
};
use oc_model::*;
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// An idle session of the engine ends by itself after this time.
const LINGER: Duration = Duration::from_secs(4);
/// Exit code of `wine` when it cannot open the program.
const NOT_OPENED: u32 = 0xc000_0135;
/// What a shell reports for a process that was killed.
const KILLED: i32 = 137;

/// The functions of `Engine`, for `fail_next` and `die_next`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Check,
    CreateTemplate,
    RulesText,
    PlanProgram,
    PlanCommand,
    Run,
    ApplySettings,
    Session,
    Stop,
}

/// A call, with what matters of its parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub operation: Operation,
    /// The tree it was about; empty for `check` and `rules_text`.
    pub tree: PathBuf,
    /// The Windows command of `plan_command`, `plan_program` and `run`.
    pub command: Vec<String>,
}

pub struct MockEngine {
    id: EngineId,
    layout: Layout,
    shared: Arc<Shared>,
    /// True for an engine whose own Visual C++ runtime is not as good as Microsoft's.
    pub lacks_visual_cpp: AtomicBool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}
/// Does something to a tree.
type Spoil = Box<dyn FnOnce(&Path) + Send>;
#[derive(Default)]
struct State {
    calls: Vec<Call>,
    planned: Vec<(Operation, Plan)>,
    sessions: BTreeMap<PathBuf, MockSession>,
    last_pid: i32,
    /// By process ID. What was printed is not lost with its session.
    outputs: BTreeMap<i32, String>,
    after_settings: Option<Spoil>,
    kills_servers: u32,
}
#[derive(Clone, Copy)]
enum Plan {
    Fail(Code),
    Die,
}
struct MockSession {
    server: i32,
    registry: Registry,
    processes: Vec<MockProcess>,
    jobs: BTreeMap<u32, VecDeque<JobEvent>>,
    idle_since: Instant,
    stopped: bool,
}
struct MockProcess {
    pid: i32,
    image: String,
    killed: bool,
    /// None while it runs.
    code: Option<u32>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // `die_next` makes callers panic on purpose, but never while they hold the lock.
        self.state.lock().expect("a program of the mock engine panicked")
    }
}

impl State {
    fn new_pid(&mut self) -> i32 {
        self.last_pid += 1;
        100_000 + self.last_pid
    }
    /// The session of a tree, unless it has ended.
    fn session(&mut self, tree: &Path) -> Option<&mut MockSession> {
        let session = self.sessions.get(tree)?;
        let idle = session.processes.iter().all(|p| p.code.is_some());
        if !session.stopped && idle && session.idle_since.elapsed() > LINGER {
            let session = self.sessions.remove(tree)?;
            // The tree may be gone by now, as after a real session.
            let _ = session.registry.save(tree);
            return None;
        }
        self.sessions.get_mut(tree).filter(|s| !s.stopped)
    }
}

impl MockEngine {
    /// Its trees are those of `layout`; it needs no engine folder.
    pub fn new(layout: &Layout) -> Self {
        Self {
            id: crate::engine_id(),
            layout: layout.clone(),
            shared: Arc::default(),
            lacks_visual_cpp: AtomicBool::default(),
        }
    }

    /// Makes the next call of `operation` fail without doing anything. Several of these wait in a queue.
    pub fn fail_next(&self, operation: Operation, code: Code) {
        self.shared.lock().planned.push((operation, Plan::Fail(code)));
    }

    /// Makes the next call of `operation` panic, as if the app had been killed there: `run` first starts its program, which goes
    /// on without the caller. Catch it with `std::panic::catch_unwind`, then test the recovery with the same engine.
    pub fn die_next(&self, operation: Operation) {
        self.shared.lock().planned.push((operation, Plan::Die));
    }

    /// Does this to the tree of the next `apply_settings`, which reports success all the same.
    pub fn after_next_settings(&self, spoil: impl FnOnce(&Path) + Send + 'static) {
        self.shared.lock().after_settings = Some(Box::new(spoil));
    }

    /// At the next `stop_and_save` of a session its server has to be killed: what programs have set is lost.
    pub fn kill_next_server(&self) {
        self.kill_next_servers(1);
    }
    /// The same at so many of them.
    pub fn kill_next_servers(&self, count: u32) {
        self.shared.lock().kills_servers = count;
    }

    pub fn calls(&self) -> Vec<Call> {
        self.shared.lock().calls.clone()
    }

    /// Images of all programs that run in the tree.
    pub fn running(&self, tree: &Path) -> Vec<String> {
        let mut state = self.shared.lock();
        let session = state.session(tree);
        session.map_or(Vec::new(), |s| {
            s.processes
                .iter()
                .filter(|p| p.code.is_none())
                .map(|p| p.image.clone())
                .collect()
        })
    }

    /// Waits until a program with this file name runs in the tree. Panics after ten seconds.
    pub fn wait_for(&self, tree: &Path, file_name: &str) {
        crate::wait_until(&format!("{file_name} to run"), Duration::from_secs(10), || {
            self.running(tree)
                .iter()
                .any(|image| tree::file_name(image).eq_ignore_ascii_case(file_name))
        });
    }

    /// Notes the call and says whether it should die.
    fn call(&self, operation: Operation, tree: &Path, command: &[String]) -> Result<bool> {
        let mut state = self.shared.lock();
        state.calls.push(Call {
            operation,
            tree: tree.into(),
            command: command.to_vec(),
        });
        let Some(at) = state.planned.iter().position(|(o, _)| *o == operation) else {
            return Ok(false);
        };
        let plan = state.planned.remove(at).1;
        drop(state);
        match plan {
            Plan::Fail(code) => Err(OcError::new(code, format!("the test makes {operation:?} fail"))),
            Plan::Die if operation == Operation::Run => Ok(true),
            Plan::Die => panic!("the test ends the app in {operation:?}"),
        }
    }

    fn plan(&self, bottle: &BottleFile, tree: u32, args: Vec<String>, read_only: &[PathBuf]) -> LaunchPlan {
        let engine = self.layout.engine(&self.id);
        let tree = self.layout.tree(bottle.id, tree);
        let folders = |writable| {
            bottle
                .folders
                .iter()
                .filter(move |f| f.writable == writable)
                .map(|f| f.path.clone())
        };
        LaunchPlan {
            program: engine.join("wine/bin/wine"),
            args,
            env: BTreeMap::from([("WINEPREFIX".into(), tree.to_string_lossy().into())]),
            cwd: tree.join("drive_c"),
            sandbox: SandboxSpec {
                engine,
                tree,
                rules: self.layout.rules(bottle.id),
                helper: self.layout.helper(),
                requests: self.layout.requests(bottle.id),
                read_only: read_only.iter().cloned().chain(folders(false)).collect(),
                read_write: [self.layout.program_files(&bottle.files_folder)]
                    .into_iter()
                    .chain(folders(true))
                    .collect(),
                launcher: None,
                faces: None,
                loader: None,
            },
        }
    }

    fn registry_error(e: std::io::Error) -> OcError {
        OcError::new(Code::BadData, "the registry of the tree").caused_by(e)
    }
}

/// Everything that runs is stopped, so that no thread touches the folders of a test that is over.
impl Drop for MockEngine {
    fn drop(&mut self) {
        let trees: Vec<_> = match self.shared.state.lock() {
            Ok(state) => state.sessions.keys().cloned().collect(),
            Err(_) => return,
        };
        for tree in trees {
            stop(&self.shared, &tree, Duration::from_secs(10));
        }
    }
}

/// False when something still runs at the end of `limit`.
fn stop(shared: &Shared, tree: &Path, limit: Duration) -> bool {
    end(shared, tree, limit, true)
}

/// `saves`: the registry, as a server does that is not killed.
fn end(shared: &Shared, tree: &Path, limit: Duration, saves: bool) -> bool {
    let mut state = shared.lock();
    let Some(session) = state.session(tree) else {
        return true;
    };
    session.stopped = true;
    shared.changed.notify_all();
    let busy = |state: &mut State| {
        state
            .sessions
            .get(tree)
            .is_some_and(|s| s.processes.iter().any(|p| p.code.is_none()))
    };
    let (mut state, waited) = shared
        .changed
        .wait_timeout_while(state, limit, busy)
        .expect("a program of the mock engine panicked");
    if waited.timed_out() {
        return false;
    }
    if let Some(session) = state.sessions.remove(tree).filter(|_| saves) {
        // The tree may be gone by now, as after a real session.
        let _ = session.registry.save(tree);
    }
    shared.changed.notify_all();
    true
}

impl Engine for MockEngine {
    fn id(&self) -> &EngineId {
        &self.id
    }

    fn check(&self) -> Result<()> {
        self.call(Operation::Check, Path::new(""), &[]).map(|_| ())
    }

    fn create_template(&self, dest: &Path, progress: &dyn Progress) -> Result<()> {
        self.call(Operation::CreateTemplate, dest, &[])?;
        progress.report(Step::Preparing, 0, Some(1));
        tree::create(dest)
            .and_then(|()| fs::remove_file(dest.join("dosdevices/z:")))
            .map_err(Self::registry_error)?;
        progress.report(Step::Preparing, 1, Some(1));
        Ok(())
    }

    fn rules_text(&self, bottle: &BottleFile) -> Result<String> {
        self.call(Operation::RulesText, Path::new(""), &[])?;
        let programs = bottle
            .programs
            .iter()
            .map(|p| format!("{}: {:?} {:?}\n", p.name, p.target, p.settings));
        Ok(format!("rules of {}\n{}", bottle.name, programs.collect::<String>()))
    }

    fn has_visual_cpp(&self) -> bool {
        !self.lacks_visual_cpp.load(Ordering::Relaxed)
    }

    fn plan_program(&self, req: &LaunchRequest<'_>) -> Result<LaunchPlan> {
        let mut command = match &req.program.target {
            Target::Windows { path } => vec![path.clone()],
            Target::SteamGame { app_id } => {
                vec!["G:\\Steam\\steam.exe".into(), "-applaunch".into(), app_id.to_string()]
            }
        };
        command.extend(req.program.args.iter().chain(&req.extra_args).cloned());
        let tree = self.layout.tree(req.bottle.id, req.bottle.live_tree);
        self.call(Operation::PlanProgram, &tree, &command)?;
        Ok(self.plan(req.bottle, req.bottle.live_tree, command, &[]))
    }

    fn plan_command(
        &self,
        bottle: &BottleFile,
        tree: u32,
        command: &[String],
        read_only: &[PathBuf],
    ) -> Result<LaunchPlan> {
        self.call(Operation::PlanCommand, &self.layout.tree(bottle.id, tree), command)?;
        Ok(self.plan(bottle, tree, command.to_vec(), read_only))
    }

    fn run_until(&self, plan: &LaunchPlan, limit: Option<Duration>, cancel: &CancelToken) -> Result<RunOutput> {
        let tree = &plan.sandbox.tree;
        let dies = self.call(Operation::Run, tree, &plan.args)?;
        let not_there = || OcError::new(Code::NotFound, format!("no tree at {}", tree.display()));
        if !tree.join("drive_c").is_dir() {
            return Err(not_there());
        }
        let name = plan.args.first().map_or("", String::as_str);
        let Some(program) = programs::find(tree, &plan.cwd, name) else {
            return Ok(RunOutput {
                exit: (NOT_OPENED & 0xff) as i32,
                output: format!("wine: failed to open {name:?}\n"),
            });
        };
        let pid = {
            // As with a real server: as long as one goes, there is no other.
            let is_going = |state: &mut State| state.sessions.get(tree).is_some_and(|s| s.stopped);
            let (mut state, _) = self
                .shared
                .changed
                .wait_timeout_while(self.shared.lock(), Duration::from_secs(20), is_going)
                .expect("a program of the mock engine panicked");
            if state.session(tree).is_none() {
                let registry = Registry::load(tree).map_err(Self::registry_error)?;
                let server = state.new_pid();
                let session = MockSession {
                    server,
                    registry,
                    processes: Vec::new(),
                    jobs: BTreeMap::new(),
                    idle_since: Instant::now(),
                    stopped: false,
                };
                state.sessions.insert(tree.clone(), session);
            }
            let machine = MockMachine {
                shared: self.shared.clone(),
                tree: tree.clone(),
                folder: plan.cwd.clone(),
                pid: 0,
                main: 0,
                job: None,
            };
            machine
                .spawn(&mut state, &program, &plan.args[1..], &plan.cwd, None)
                .ok_or_else(not_there)?
        };
        if dies {
            panic!("the test ends the app while {name} runs");
        }

        let mut state = self.shared.lock();
        let end = limit.map(|limit| Instant::now() + limit);
        let mut result = None;
        loop {
            // Gone with its session, or ended.
            let session = state.sessions.get_mut(tree);
            let Some((stopped, main)) =
                session.and_then(|s| Some((s.stopped, s.processes.iter_mut().find(|p| p.pid == pid)?)))
            else {
                let output = state.outputs.remove(&pid).unwrap_or_default();
                return result.unwrap_or(Ok(RunOutput { exit: KILLED, output }));
            };
            if let Some(code) = main.code {
                let exit = if stopped { KILLED } else { (code & 0xff) as i32 };
                let output = state.outputs.remove(&pid).unwrap_or_default();
                return result.unwrap_or(Ok(RunOutput { exit, output }));
            }
            // Only this process ends. Those it has started go on until the session is stopped.
            if result.is_none() {
                result = match cancel.check() {
                    Err(e) => Some(Err(e)),
                    Ok(()) if end.is_some_and(|end| Instant::now() >= end) => {
                        Some(Err(OcError::new(Code::DidNotStop, format!("{name} took too long"))))
                    }
                    Ok(()) => None,
                };
                if result.is_some() {
                    main.killed = true;
                    self.shared.changed.notify_all();
                }
            }
            let look_again = Duration::from_millis(20);
            state = self
                .shared
                .changed
                .wait_timeout(state, look_again)
                .expect("a program of the mock engine panicked")
                .0;
        }
    }

    fn apply_settings(&self, bottle: &BottleFile, number: u32) -> Result<()> {
        let tree = self.layout.tree(bottle.id, number);
        self.call(Operation::ApplySettings, &tree, &[])?;
        if self.shared.lock().session(&tree).is_some() {
            return Err(OcError::new(Code::BottleBusy, "the tree is in use"));
        }
        let steam = (bottle.kind == BottleKind::Steam).then_some(('G', &self.layout.steam));
        let folders = bottle.folders.iter().map(|f| (f.letter, &f.path)).chain(steam);
        let drives: Vec<_> = folders.filter(|(_, path)| path.is_dir()).collect();
        tree::set_drives(&tree, &drives).map_err(|e| OcError::new(Code::Internal, "drive letters").caused_by(e))?;
        let spoil = self.shared.lock().after_settings.take();
        if let Some(spoil) = spoil {
            spoil(&tree);
        }
        Ok(())
    }

    fn session(&self, tree: &Path) -> Result<Option<Session>> {
        self.call(Operation::Session, tree, &[])?;
        let mut state = self.shared.lock();
        Ok(state.session(tree).map(|session| {
            let process = |pid, image: &str, system| EngineProcess {
                pid,
                start: 1,
                image: image.into(),
                system,
            };
            let running = session.processes.iter().filter(|p| p.code.is_none());
            let programs = running.map(|p| process(p.pid, &p.image, tree::is_system(&p.image, &[])));
            Session {
                server_pid: session.server,
                processes: [process(session.server, "wineserver", true)]
                    .into_iter()
                    .chain(programs)
                    .collect(),
            }
        }))
    }

    fn stop_and_confirm(&self, tree: &Path, limit: Duration) -> Result<()> {
        self.call(Operation::Stop, tree, &[])?;
        match stop(&self.shared, tree, limit) {
            true => Ok(()),
            false => Err(OcError::new(Code::DidNotStop, "programs still run")),
        }
    }

    fn stop_and_save(&self, tree: &Path, limit: Duration) -> Result<bool> {
        let is_killed = {
            let mut state = self.shared.lock();
            let is_killed = state.session(tree).is_some() && state.kills_servers > 0;
            state.kills_servers -= u32::from(is_killed);
            is_killed
        };
        if !is_killed {
            return self.stop_and_confirm(tree, limit).map(|()| true);
        }
        self.call(Operation::Stop, tree, &[])?;
        match end(&self.shared, tree, limit, false) {
            true => Ok(false),
            false => Err(OcError::new(Code::DidNotStop, "programs still run")),
        }
    }
}

/// One running program.
struct MockMachine {
    shared: Arc<Shared>,
    tree: PathBuf,
    folder: PathBuf,
    pid: i32,
    /// The process whose caller waits for the output: this one or an ancestor.
    main: i32,
    job: Option<u32>,
}

impl MockMachine {
    /// Adds a process to the session and lets it run. None when the session is over.
    fn spawn(
        &self,
        state: &mut State,
        program: &Program,
        args: &[String],
        folder: &Path,
        job: Option<u32>,
    ) -> Option<i32> {
        let pid = state.new_pid();
        let session = state.session(&self.tree)?;
        let job = job.or(self.job);
        session.processes.push(MockProcess {
            pid,
            image: program.image.clone(),
            killed: false,
            code: None,
        });
        if let Some(events) = job.and_then(|job| session.jobs.get_mut(&job)) {
            events.push_back(JobEvent::Started {
                pid: windows_pid(pid),
                image: program.image.clone(),
            });
        }
        let machine = Self {
            shared: self.shared.clone(),
            tree: self.tree.clone(),
            folder: folder.into(),
            pid,
            main: if self.main == 0 { pid } else { self.main },
            job,
        };
        let (program, args) = (program.clone(), args.to_vec());
        thread::spawn(move || machine.live(&program, &args));
        Some(pid)
    }

    fn live(&self, program: &Program, args: &[String]) {
        let code = match programs::run(self, program, args) {
            Ok(code) => code,
            Err(Halt::Stopped) => 1,
            Err(Halt::Failed(why)) => {
                // The session may be over; then nobody reads this.
                let _ = self.log(&format!("mock engine: {}: {why}", program.image));
                1
            }
        };
        let mut state = self.shared.lock();
        if let Some(session) = state.sessions.get_mut(&self.tree) {
            if let Some(process) = session.processes.iter_mut().find(|p| p.pid == self.pid) {
                process.code = Some(code);
            }
            session.idle_since = Instant::now();
            if let Some(events) = self.job.and_then(|job| session.jobs.get_mut(&job)) {
                events.push_back(JobEvent::Ended {
                    pid: windows_pid(self.pid),
                    code,
                });
            }
        }
        self.shared.changed.notify_all();
    }

    /// Its session, unless this process was ended.
    fn session<'a>(&self, state: &'a mut State) -> Run<&'a mut MockSession> {
        let session = state.session(&self.tree).ok_or(Halt::Stopped)?;
        match session.processes.iter().any(|p| p.pid == self.pid && p.killed) {
            true => Err(Halt::Stopped),
            false => Ok(session),
        }
    }
}

fn windows_pid(pid: i32) -> u32 {
    (pid as u32 - 100_000) * 4 + 0x20
}

impl Machine for MockMachine {
    fn tree(&self) -> &Path {
        &self.tree
    }
    fn folder(&self) -> &Path {
        &self.folder
    }
    fn print(&self, text: &str) -> Run<()> {
        let mut state = self.shared.lock();
        self.session(&mut state)?;
        *state.outputs.entry(self.main).or_default() += &format!("{text}\n");
        Ok(())
    }
    fn log(&self, text: &str) -> Run<()> {
        self.print(text)
    }
    fn window(&self, _: Look) -> Run<()> {
        Ok(())
    }
    fn sleep(&self, time: Duration) -> Run<()> {
        let state = self.shared.lock();
        let running = |state: &mut State| self.session(state).is_ok();
        let waited = self.shared.changed.wait_timeout_while(state, time, running);
        match waited.expect("a program of the mock engine panicked").1.timed_out() {
            true => Ok(()),
            false => Err(Halt::Stopped),
        }
    }
    fn registry(&self, request: Request) -> Run<Answer> {
        let mut state = self.shared.lock();
        Ok(self.session(&mut state)?.registry.answer(&request))
    }
    fn start(&self, program: &Program, args: &[String], folder: &Path) -> Run<()> {
        let mut state = self.shared.lock();
        self.spawn(&mut state, program, args, folder, None)
            .map(|_| ())
            .ok_or(Halt::Stopped)
    }
    fn start_job(&self, program: &Program, args: &[String], folder: &Path) -> Run<Box<dyn Job + '_>> {
        let mut state = self.shared.lock();
        let id = windows_pid(self.pid);
        self.session(&mut state)?.jobs.insert(id, VecDeque::new());
        self.spawn(&mut state, program, args, folder, Some(id))
            .ok_or(Halt::Stopped)?;
        Ok(Box::new(MockJob { machine: self, id }))
    }
    fn run_on_mac(&self, _: &[String]) -> Run<()> {
        Ok(())
    }
}

struct MockJob<'a> {
    machine: &'a MockMachine,
    id: u32,
}

impl Job for MockJob<'_> {
    fn next(&mut self, wait: Duration) -> Run<Option<JobEvent>> {
        let shared = &self.machine.shared;
        let nothing = |state: &mut State| {
            self.machine
                .session(state)
                .is_ok_and(|s| s.jobs.get(&self.id).is_none_or(VecDeque::is_empty))
        };
        let waited = shared.changed.wait_timeout_while(shared.lock(), wait, nothing);
        let mut state = waited.expect("a program of the mock engine panicked").0;
        let session = self.machine.session(&mut state)?;
        Ok(session.jobs.get_mut(&self.id).and_then(VecDeque::pop_front))
    }
}

/// A `Fetcher` that has only what a test gives it. It does not compare hashes: the content is never the real one.
pub struct MockFetcher {
    layout: Layout,
    state: Mutex<FetcherState>,
}
#[derive(Default)]
struct FetcherState {
    files: BTreeMap<String, Vec<u8>>,
    failures: VecDeque<Code>,
}

impl MockFetcher {
    pub fn new(layout: &Layout) -> Self {
        Self {
            layout: layout.clone(),
            state: Mutex::default(),
        }
    }
    /// Every download with this file name gets this content.
    pub fn serve(&self, file_name: &str, content: Vec<u8>) {
        self.lock().files.insert(file_name.into(), content);
    }
    pub fn fail_next(&self, code: Code) {
        self.lock().failures.push_back(code);
    }
    fn lock(&self) -> MutexGuard<'_, FetcherState> {
        self.state.lock().expect("no code panics while it holds this lock")
    }
    fn store(&self, d: &Download, content: &[u8]) -> Result<PathBuf> {
        let folder = if d.sha256.is_empty() { "unknown" } else { &d.sha256 };
        let file = self.layout.archive(folder, &d.file_name);
        let write = || {
            fs::create_dir_all(file.parent().unwrap_or(&file))?;
            fs::write(&file, content)
        };
        write().map_err(|e| OcError::new(Code::Internal, file.display().to_string()).caused_by(e))?;
        Ok(file)
    }
}

impl Fetcher for MockFetcher {
    fn fetch(&self, d: &Download, progress: &dyn Progress, cancel: &CancelToken) -> Result<PathBuf> {
        cancel.check()?;
        let content = {
            let mut state = self.lock();
            if let Some(code) = state.failures.pop_front() {
                return Err(OcError::new(code, format!("the test makes {} fail", d.file_name)));
            }
            state.files.get(&d.file_name).cloned()
        };
        let missing = || OcError::new(Code::DownloadFailed, format!("the test does not serve {}", d.file_name));
        let content = content.ok_or_else(missing)?;
        let size = content.len() as u64;
        progress.report(Step::Downloading, size, Some(size));
        self.store(d, &content)
    }

    fn import(&self, d: &Download, file: &Path) -> Result<PathBuf> {
        if let Some(code) = self.lock().failures.pop_front() {
            return Err(OcError::new(code, format!("the test makes {} fail", d.file_name)));
        }
        let content =
            fs::read(file).map_err(|e| OcError::new(Code::NotFound, file.display().to_string()).caused_by(e))?;
        self.store(d, &content)
    }
}
