//! Opening one program: brings it forward when it is open, otherwise becomes its engine process.

use crate::{engine_process, face, mac, output, sessions, sight, support};
use oc_bottles::{Store, files, safe_fs};
use oc_engine::Mach9;
use oc_model::*;
use oc_recover::Starts;
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{FlockOperation, flock},
};
use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{RecvTimeoutError, channel},
    thread::{self, sleep},
    time::{Duration, Instant},
};

/// For another launch in the same bottle, which may have to stop an old session and write settings first.
const TURN_LIMIT: Duration = Duration::from_secs(40);
/// For a watcher that is just finishing.
const SETTLE_WAIT: Duration = Duration::from_secs(2);
const LOCK_WAIT: Duration = Duration::from_secs(5);
/// While the app may be moving the bottle to the newest engine, which takes some seconds, and longer on a busy Mac.
const MOVE_WAIT: Duration = Duration::from_secs(120);
const WATCHER_WAIT: Duration = Duration::from_secs(5);
const STOP_LIMIT: Duration = Duration::from_secs(10);
/// The same before the bottle moves to a newer engine, which needs all that was written.
const SAVE_LIMIT: Duration = Duration::from_secs(60);
/// A program that shows nothing for so long is not starting any more, and opening it again starts it again.
const STARTING_SECONDS: u64 = 60;
/// Windows usually says within a second which windows there are. The person waits for it, and so do other launches.
const ANSWER_LIMIT: Duration = Duration::from_secs(15);
/// The next start of a program that is being repaired comes within this time.
const NEXT_START: Duration = Duration::from_secs(60);

#[derive(clap::Args)]
pub struct Args {
    #[arg(long)]
    pub bottle: BottleId,
    #[arg(long)]
    pub program: ProgramId,
    /// A document for the program: an absolute Mac path it can see.
    #[arg(long = "file")]
    pub files: Vec<PathBuf>,
    /// The number of a game that Steam starts.
    #[arg(long)]
    pub steam_app: Option<u32>,
    /// The Mac app that was opened.
    #[arg(long)]
    pub launcher: Option<PathBuf>,
    /// When the person asked for this, in microseconds since 1970: every stop after that is meant for it. Without it, the
    /// start of this process counts.
    #[arg(long)]
    pub asked: Option<u64>,
    /// Leave the app in front where it is when another Mac app has to be opened.
    #[arg(long)]
    pub behind: bool,
}

/// What it takes to become the program, after all checks.
struct Ready {
    plan: LaunchPlan,
    output: File,
    /// Lets the next launch in this bottle go on when `exec` closes it. By then this one has a session file.
    _turn: File,
}

/// Returns only when this process does not become the engine.
pub fn launch(support: &Path, args: &Args) -> Result<()> {
    // Now, because the watcher and the engine's tools must not get them either.
    engine_process::keep_only_standard_files()?;
    let ready = match prepare(support, args) {
        Ok(Some(ready)) => ready,
        Ok(None) => return Ok(()),
        // The app has only just shown it.
        Err(e)
            if e.code == Code::NotFound
                && args.asked.is_some()
                && !support::is_in_library(support, args.bottle, args.program) =>
        {
            tracing::info!("{} was removed before it started", args.program);
            return Ok(());
        }
        Err(mut e) => {
            // The name of its Mac app, when the program itself is not known any more.
            if let Some(name) = args.launcher.as_deref().and_then(Path::file_stem) {
                e.params
                    .entry("name".into())
                    .or_insert_with(|| name.to_string_lossy().into());
            }
            tracing::error!("cannot open {}: {}: {}", args.program, e.code, support::describe(&e));
            support::report(support, args.bottle, args.program, &e);
            return Err(e);
        }
    };
    // The watcher reads what this process prints from now on, and tells the person when it did not become the engine.
    use_as_output(&ready.output)
        .map_err(|e| OcError::new(Code::Internal, "cannot connect the program's log").caused_by(e))?;
    Err(engine_process::become_engine(&ready.plan))
}

/// None when nothing is left to do: the program is open already, Steam starts it, or it is not wanted any more.
fn prepare(support: &Path, args: &Args) -> Result<Option<Ready>> {
    oc_proc::mac::check()?;
    let layout = support::layout(support)?;
    let start = oc_proc::start_time(std::process::id() as i32)
        .ok_or_else(|| OcError::new(Code::Internal, "macOS does not tell when this process started"))?;
    let launch = Launch {
        args,
        store: Store::new(layout.clone()),
        starts: Starts::new(layout.clone()),
        layout,
        start,
        asked: args.asked.map_or(start, |asked| asked.min(start)),
    };
    let bottle = launch.store.load(args.bottle).map_err(|mut e| {
        // The person knows the program, not our file.
        if e.code == Code::NotFound {
            e.params.remove("name");
        }
        e
    })?;
    let program = find_program(&bottle, args.program)?;
    let done = match launch.prepare(&bottle, program) {
        // A stop also ends what writes the settings before a start.
        Err(_) if launch.is_stopped() => Ok(None),
        done => done.map_err(|mut e| {
            e.params.entry("name".into()).or_insert_with(|| program.name.clone());
            e
        }),
    };
    if !matches!(done, Ok(Some(_))) {
        launch.end_trial(&bottle, program);
    }
    done
}

struct Launch<'a> {
    args: &'a Args,
    layout: Layout,
    store: Store,
    starts: Starts,
    /// When this process started.
    start: u64,
    /// When the person asked for the program. A stop from before that is not meant for it.
    asked: u64,
}

impl Launch<'_> {
    fn prepare(&self, bottle: &BottleFile, program: &ProgramEntry) -> Result<Option<Ready>> {
        self.check_parts(bottle)?;
        let turn = take_turn(&self.layout.sessions(bottle.id))?;
        if self.is_stopped() {
            return Ok(None);
        }
        let find_running = || sessions::running(&self.store, bottle.id, bottle.live_tree);
        let mut running = find_running()?;
        if self.args.files.is_empty() && self.args.steam_app.is_none() {
            if self.needs_no_start(bottle, program, &running)? {
                return Ok(None);
            }
            // To find that out can take seconds.
            running = find_running()?;
        }
        if !running.iter().any(|s| s.program == Some(program.id)) && !self.take_trial(bottle, program)? {
            return Ok(None);
        }
        safe_fs::create_dir_all(&self.layout.requests(bottle.id))?;
        if running.is_empty() {
            self.settle()?;
        }

        // An install may have changed the bottle until now. While this lock is held it cannot.
        let lock = self.store.lock_shared(bottle.id, self.patience(LOCK_WAIT)?)?;
        // While this waited, everything may have begun to be removed. Then nothing starts any more.
        support::layout(&self.layout.support)?;
        let bottle = &self.starts.effective(&self.store.load(bottle.id)?);
        let program = find_program(bottle, program.id)?;
        let session = self.session(bottle)?;
        // A program that has just been started may not have opened its session yet.
        let owns_session = session.is_none() && sessions::running(&self.store, bottle.id, bottle.live_tree)?.is_empty();
        // The sandbox names this file, so it has to be there.
        let rules = write_rules(&self.engine(bottle), &self.layout, bottle)?;
        let plan = self.plan(bottle, program, session.as_ref(), owns_session)?;

        // Until now there was nothing the app could have stopped. From here on the watcher looks for this.
        if self.is_stopped() {
            return Ok(None);
        }
        let trial = self.starts.stored(bottle.id, program.id).and_then(|s| s.trial);
        let header = log_header(bottle, program, trial.as_ref(), &plan.args, &rules);
        let log = start_program_log(&self.layout.logs(program.id), &header)?;
        let output = output::open_for_program(&log)
            .map_err(|e| OcError::new(Code::Internal, "cannot open the program's log").caused_by(e))?;
        self.start_watcher(bottle.live_tree, &log, owns_session)?;
        drop(lock);
        Ok(Some(Ready {
            plan,
            output,
            _turn: turn,
        }))
    }

    /// Is this the next start of a program that is being repaired? Then what is tried counts from now on. What is left of an
    /// earlier opening counts no more. False when the next start is about to come: the person has clicked in between.
    fn take_trial(&self, bottle: &BottleFile, program: &ProgramEntry) -> Result<bool> {
        let now = support::now_micros();
        let Some(known) = self.starts.stored(bottle.id, program.id) else {
            return Ok(true);
        };
        let Some(trial) = known.trial else {
            if known.wish.is_some() {
                self.start_wish(bottle, program, now)?;
            }
            return Ok(true);
        };
        if trial.step == TrialStep::Planned {
            let is_ours = trial.opening == self.asked;
            let is_fresh = Duration::from_micros(now.saturating_sub(trial.since)) < NEXT_START;
            if !is_ours && is_fresh {
                return Ok(false);
            }
            if is_ours {
                self.starts.update(bottle, program, |s| {
                    if let Some(trial) = &mut s.trial {
                        (trial.step, trial.since) = (TrialStep::Running, now);
                    }
                })?;
                return Ok(true);
            }
        }
        self.starts.update(bottle, program, |s| s.trial = None)?;
        Ok(true)
    }

    /// The last time showed what may help, but the program was not interrupted then.
    fn start_wish(&self, bottle: &BottleFile, program: &ProgramEntry, now: u64) -> Result<()> {
        self.starts.update(bottle, program, |s| {
            s.trial = s.wish.take().map(|remedy| Trial {
                opening: self.asked,
                number: 1,
                step: TrialStep::Running,
                since: now,
                remedy,
                files: self.args.files.clone(),
            });
        })
    }

    /// Nothing comes of the start that was to try something.
    fn end_trial(&self, bottle: &BottleFile, program: &ProgramEntry) {
        let is_ours = |t: &Trial| t.opening == self.asked;
        let stored = self.starts.stored(bottle.id, program.id).and_then(|s| s.trial);
        if stored.as_ref().is_some_and(is_ours)
            && let Err(e) = self.starts.update(bottle, program, |s| s.trial = None)
        {
            tracing::warn!("cannot end what was tried: {}", support::describe(&e));
        }
    }

    fn check_parts(&self, bottle: &BottleFile) -> Result<()> {
        if bottle.live_tree == 0 {
            return Err(OcError::new(Code::BottleChanging, "the first install is not finished"));
        }
        if oc_recover::is_from_newer(bottle) {
            let detail = format!("the engine {} does not run on this Mac", bottle.engine.0);
            return Err(OcError::new(Code::FromNewer, detail));
        }
        if !self.is_ready(&bottle.engine) && oc_recover::next_engine(&self.layout, bottle).is_none() {
            let detail = format!("the engine {} is not ready", bottle.engine.0);
            return Err(OcError::new(Code::EngineMissing, detail));
        }
        if !self.layout.tree(bottle.id, bottle.live_tree).is_dir() {
            let detail = format!("tree {} of bottle {} is gone", bottle.live_tree, bottle.id);
            return Err(OcError::new(Code::NotFound, detail));
        }
        Ok(())
    }

    /// Is the program open or about to open, or has its start been left to Steam?
    fn needs_no_start(&self, bottle: &BottleFile, program: &ProgramEntry, running: &[SessionFile]) -> Result<bool> {
        let session = self.session(bottle)?;
        if let Some(newest) = running.iter().find(|s| s.program == Some(program.id))
            && self.stays_alone(bottle, newest, running, session.as_ref())?
        {
            return Ok(true);
        }
        match program.target {
            Target::SteamGame { app_id } => self.start_through_steam(bottle, app_id, session.as_ref(), mac::open),
            Target::Windows { .. } => Ok(false),
        }
    }

    /// Brings an open program forward. True when it must not be started again: two copies of a game may write the same saves.
    /// Only one that has hidden all its windows, for example in the tray, or never showed any, shows one after a second start.
    fn stays_alone(
        &self,
        bottle: &BottleFile,
        newest: &SessionFile,
        running: &[SessionFile],
        session: Option<&Session>,
    ) -> Result<bool> {
        let pids = possible_owners(newest, running, session);
        if show_one(pids, oc_proc::window_owner, oc_proc::activate) || !is_hidden(newest, support::now()) {
            return Ok(true);
        }
        // macOS shows a hidden window in the same way as one that is minimised or on another Space.
        let found = self.ask_windows(bottle);
        tracing::info!(
            "{} is open and shows nothing; a window that is not hidden: {found:?}",
            self.args.program
        );
        if found == Some(false) {
            return Ok(false);
        }
        // It may have ended meanwhile, and then the person still wants it.
        let still = sessions::running(&self.store, bottle.id, bottle.live_tree)?;
        Ok(still.iter().any(|s| s.program == newest.program))
    }

    /// Does any program of the bottle have a window that is not hidden? None when nobody can tell in time.
    fn ask_windows(&self, bottle: &BottleFile) -> Option<bool> {
        let (sender, answer) = channel();
        let cancel = CancelToken::default();
        thread::scope(|scope| {
            scope.spawn(|| {
                let found = sight::ask(&self.store, &self.layout, bottle.id, bottle.live_tree, &cancel);
                // The receiver lives until this thread has ended.
                let _ = sender.send(found);
            });
            let end = Instant::now() + ANSWER_LIMIT;
            loop {
                match answer.recv_timeout(Duration::from_millis(100)) {
                    Ok(found) => return found,
                    Err(RecvTimeoutError::Timeout) if Instant::now() < end && !self.is_stopped() => {}
                    Err(_) => break,
                }
            }
            cancel.cancel();
            // It answers once it has ended.
            let _ = answer.recv();
            sight::end_asking(&self.engine(bottle), &self.layout.tree(bottle.id, bottle.live_tree));
            None
        })
    }

    /// The one that the bottle's tree was made ready for. While programs run in it since before an update of the app, others can
    /// only join them with the same engine.
    fn engine(&self, bottle: &BottleFile) -> Mach9 {
        self.engine_of(&bottle.engine)
    }

    fn engine_of(&self, id: &EngineId) -> Mach9 {
        Mach9::new(self.layout.clone(), id.clone(), oc_engine::server_base())
    }

    fn is_ready(&self, engine: &EngineId) -> bool {
        self.layout.engine_ready(engine).exists()
    }

    fn session(&self, bottle: &BottleFile) -> Result<Option<Session>> {
        self.engine(bottle)
            .session(&self.layout.tree(bottle.id, bottle.live_tree))
    }

    /// Has the app been told to stop the bottle since the person asked for this program?
    fn is_stopped(&self) -> bool {
        let last = sessions::last_stop(&self.layout, self.args.bottle);
        let stopped = last.is_some_and(|stop| sessions::is_meant_for(stop, self.asked));
        if stopped {
            tracing::info!("{} was stopped before it started", self.args.program);
        }
        stopped
    }

    /// Steam gets its own Mac app with its own name and icon, and is told which game to start. False when this process
    /// should start Steam itself: it runs already and only passes the game on, or its Mac app is missing.
    fn start_through_steam(
        &self,
        bottle: &BottleFile,
        game: u32,
        session: Option<&Session>,
        open: impl FnOnce(&[&str]) -> io::Result<()>,
    ) -> Result<bool> {
        let steam = |path: &str| {
            path.rsplit('\\')
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case("steam.exe"))
        };
        let entry = bottle
            .programs
            .iter()
            .find(|p| matches!(&p.target, Target::Windows { path } if steam(path)))
            .ok_or_else(|| OcError::new(Code::SteamNotInstalled, "this bottle has no steam.exe"))?;
        if session.is_some_and(|s| s.processes.iter().any(|p| steam(&p.image))) {
            return Ok(false);
        }
        let folders = [self.layout.launchers.clone(), self.layout.hidden_launchers(bottle.id)];
        let launcher = find_launcher(&folders, entry.id);
        let Some(path) = launcher.as_ref().and_then(|l| l.to_str()) else {
            return Ok(false);
        };
        let (game, asked) = (game.to_string(), self.asked.to_string());
        let mut command = vec!["-n", path, "--args", "--steam-app", &game, "--asked", &asked];
        if self.args.behind {
            command.insert(0, "-g");
            command.push("--behind");
        }
        if let Err(e) = open(&command) {
            tracing::warn!("cannot open Steam's Mac app: {e}");
            return Ok(false);
        }
        Ok(true)
    }

    /// Ends an old session that only waits for its end, writes settings changed since the last start, and forgets old link
    /// requests. Does nothing while anything else uses the bottle: a program, a tool or an install.
    fn settle(&self) -> Result<()> {
        let _lock = match self.store.lock_exclusive(self.args.bottle, self.patience(SETTLE_WAIT)?) {
            Err(e) if e.code == Code::BottleBusy => return Ok(()),
            lock => lock?,
        };
        // The app may have been killed while it brought some back, and only this knows which are the present ones.
        self.store.settle_earlier_saves(self.args.bottle)?;
        let bottle = self.starts.effective(&self.store.load(self.args.bottle)?);
        let mut newer = oc_recover::untried_engine(&self.layout, &bottle);
        if let Some(session) = self.session(&bottle)? {
            if session.processes.iter().any(|p| !p.system) {
                return Ok(());
            }
            // It writes the registry when it goes. A copy for another engine is only made of a tree that has all of it.
            let limit = if newer.is_some() { SAVE_LIMIT } else { STOP_LIMIT };
            let tree = self.layout.tree(bottle.id, bottle.live_tree);
            if !self.engine(&bottle).stop_and_save(&tree, limit)? {
                newer = None;
            }
        }
        // The person may have deleted the program's files folder. Without it the program still works, but cannot save there.
        if let Err(e) = self.store.link_user_folders(&bottle, bottle.live_tree) {
            tracing::warn!("cannot prepare the files folder: {}", support::describe(&e));
        }
        if let Err(e) = face::forget_removed(&self.layout, &bottle) {
            tracing::warn!("folders of removed programs stay: {}", support::describe(&e));
        }
        self.make_ready(&bottle, newer)?;
        let requests = self.layout.requests(bottle.id);
        for (name, _) in safe_fs::list(&requests)? {
            safe_fs::remove_tree(&requests.join(name))?;
        }
        Ok(())
    }

    /// How long to wait for the bottle. It moves only while nothing runs in it.
    fn patience(&self, usual: Duration) -> Result<Duration> {
        let bottle = self.store.load(self.args.bottle)?;
        let runs = |s: Session| s.processes.iter().any(|p| !p.system);
        let moves =
            oc_recover::next_engine(&self.layout, &bottle).is_some() && !self.session(&bottle)?.is_some_and(runs);
        Ok(if moves { MOVE_WAIT } else { usual })
    }

    /// Writes the settings, or moves the bottle to a newer engine. When that does not work, it goes on with the one it has.
    fn make_ready(&self, bottle: &BottleFile, newer: Option<EngineId>) -> Result<()> {
        if let Some(newest) = newer {
            // Without what is being tried: that was meant for the other engine.
            let stored = self.store.load(bottle.id)?;
            match oc_recover::move_to(&self.store, &self.layout, &stored, &self.engine_of(&newest)) {
                Err(e) if self.is_ready(&bottle.engine) => {
                    tracing::warn!("the bottle stays with its engine: {}", support::describe(&e));
                }
                done => return done.map(drop),
            }
        }
        self.engine(bottle).apply_settings(bottle, bottle.live_tree)
    }

    fn plan(
        &self,
        bottle: &BottleFile,
        program: &ProgramEntry,
        session: Option<&Session>,
        owns_session: bool,
    ) -> Result<LaunchPlan> {
        let mut extra_args = self.window_options(bottle, program);
        for file in &self.args.files {
            extra_args.push(windows_path(&self.layout, bottle, session, file)?);
        }
        if let Some(game) = self.args.steam_app {
            extra_args.extend(["-applaunch".into(), game.to_string()]);
        }
        let engine = self.engine(bottle);
        let mut plan = engine.plan_program(&LaunchRequest {
            bottle,
            program,
            extra_args,
            linger_pid: owns_session.then_some(std::process::id()),
        })?;
        plan.sandbox.launcher = self.args.launcher.clone();
        let server = session.map(|s| s.server_pid);
        match face::prepare(
            &self.layout,
            bottle.id,
            program.id,
            &program.name,
            &plan.program,
            engine.info_plist().as_deref(),
            server,
        ) {
            Ok(link) => {
                plan.sandbox.loader = Some(link.clone());
                plan.program = link;
                let launcher = self.args.launcher.as_deref();
                if let Err(e) = face::show_icon(&self.layout, bottle.id, program.id, launcher) {
                    tracing::warn!("Stage Manager shows no icon of the program: {}", support::describe(&e));
                }
            }
            // Only the name in the menu bar is wrong then.
            Err(e) => tracing::warn!("the program goes by the engine's name: {}", support::describe(&e)),
        }
        Ok(plan)
    }

    /// What makes a game open in a window. Nothing when the person wants full screen, or the game insists on it.
    fn window_options(&self, bottle: &BottleFile, program: &ProgramEntry) -> Vec<String> {
        let known = self.starts.read(bottle, program);
        let engine = oc_engine::game_engine(&self.layout, bottle, program);
        match engine.filter(|_| !known.keeps_full_screen) {
            Some(engine) => {
                let (width, height) = oc_proc::main_screen();
                // What Windows programs take for the size of the screen then.
                let scale = if bottle.high_resolution { 2.0 } else { 1.0 };
                let screen = ((width * scale) as u32, (height * scale) as u32);
                oc_engine::window_options(engine, &program.args, known.full_screen.is_none(), screen)
            }
            None => Vec::new(),
        }
    }

    /// Starts the watcher outside the sandbox and waits until it holds the bottle.
    fn start_watcher(&self, tree: u32, log: &Path, owns_session: bool) -> Result<()> {
        let failed = |e: io::Error| OcError::new(Code::Internal, "cannot start the watcher").caused_by(e);
        let (mut ready, signal) = io::pipe().map_err(failed)?;
        let mut watcher = Command::new(self.layout.helper());
        watcher
            .arg("guard")
            .args(["--bottle", &self.args.bottle.to_string()])
            .args(["--tree", &tree.to_string()])
            .args(["--program", &self.args.program.to_string()])
            .args(["--main", &std::process::id().to_string()])
            .args(["--main-start", &self.start.to_string()])
            .arg("--log")
            .arg(log)
            .args(owns_session.then_some("--owns-session"))
            .args(["--opening", &self.asked.to_string()])
            .args(self.args.behind.then_some("--behind"));
        if let Some(launcher) = &self.args.launcher {
            watcher.arg("--launcher").arg(launcher);
        }
        for file in &self.args.files {
            watcher.arg("--file").arg(file);
        }
        if let Some(game) = self.args.steam_app {
            watcher.args(["--steam-app", &game.to_string()]);
        }
        watcher
            .env_clear()
            .envs(offline())
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(signal)
            .stderr(Stdio::null());
        // SAFETY: macOS may have started threads of its own in this process by now, but `detach` only makes system calls.
        unsafe { watcher.pre_exec(detach) };
        let mut child = watcher.spawn().map_err(failed)?;
        // With its end of the pipe.
        drop(watcher);
        // Only the process in between, which has ended already.
        child.wait().map_err(failed)?;

        let limit = Timespec::try_from(WATCHER_WAIT).expect("a few seconds");
        let answered = poll(&mut [PollFd::new(&ready, PollFlags::IN)], Some(&limit)).map_err(|e| failed(e.into()))?;
        if answered == 0 || ready.read(&mut [0]).map_err(failed)? == 0 {
            return Err(
                OcError::new(Code::Internal, "the watcher did not start; see helper.log")
                    .with("hint", "The program could not be started safely."),
            );
        }
        Ok(())
    }
}

fn find_program(bottle: &BottleFile, id: ProgramId) -> Result<&ProgramEntry> {
    let missing = || OcError::new(Code::NotFound, format!("{id} is not in bottle {}", bottle.id));
    bottle.programs.iter().find(|p| p.id == id).ok_or_else(missing)
}

/// One launch at a time in each bottle: two at once would both find no session, and both open the program.
fn take_turn(sessions: &Path) -> Result<File> {
    let failed = |e: io::Error| OcError::new(Code::Internal, "cannot wait for other launches").caused_by(e);
    safe_fs::create_dir_all(sessions)?;
    let folder = File::open(sessions).map_err(failed)?;
    let end = Instant::now() + TURN_LIMIT;
    loop {
        match flock(&folder, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(folder),
            Err(rustix::io::Errno::WOULDBLOCK) if Instant::now() < end => sleep(Duration::from_millis(50)),
            Err(rustix::io::Errno::WOULDBLOCK) => {
                return Err(OcError::new(
                    Code::BottleBusy,
                    "another launch in this bottle does not finish",
                ));
            }
            Err(e) => return Err(failed(e.into())),
        }
    }
}

/// The processes that may have the program's window: its own first, then those it may have started. Other programs that were
/// opened by themselves are not meant.
fn possible_owners(newest: &SessionFile, running: &[SessionFile], session: Option<&Session>) -> Vec<i32> {
    let other = |pid: i32| running.iter().any(|s| s.main_pid == pid && s.program != newest.program);
    let started = session.into_iter().flat_map(|s| &s.processes);
    let started = started.filter(|p| !p.system && p.pid != newest.main_pid && !other(p.pid));
    std::iter::once(newest.main_pid).chain(started.map(|p| p.pid)).collect()
}

/// Tries one window after the other, those of the first process before all others: a launcher whose game runs has hidden its
/// own. False when none of them can be shown.
fn show_one(
    mut pids: Vec<i32>,
    window_owner: impl Fn(&[i32]) -> Option<i32>,
    mut activate: impl FnMut(i32) -> bool,
) -> bool {
    let mut next = window_owner(&pids[..1]).or_else(|| window_owner(&pids));
    while let Some(pid) = next {
        if activate(pid) {
            return true;
        }
        pids.retain(|p| *p != pid);
        next = window_owner(&pids);
    }
    false
}

/// May the program have closed its window and stayed, or never have shown one? One that has only just begun has not.
fn is_hidden(s: &SessionFile, now: u64) -> bool {
    s.window_seen || now.saturating_sub(s.started) > STARTING_SECONDS
}

/// The person may have renamed it, so what counts is the program its `launcher.toml` names.
fn find_launcher(folders: &[PathBuf], program: ProgramId) -> Option<PathBuf> {
    let entries = folders.iter().filter_map(|f| fs::read_dir(f).ok()).flatten();
    entries.filter_map(|e| Some(e.ok()?.path())).find(|app| {
        let file = app.join("Contents/Resources/launcher.toml");
        app.extension().is_some_and(|e| e == "app")
            && files::read::<LauncherFile>(&file).is_ok_and(|l| l.program == program)
    })
}

/// How the program sees a file of the Mac. Fails when it does not see it.
fn windows_path(layout: &Layout, bottle: &BottleFile, session: Option<&Session>, file: &Path) -> Result<String> {
    if !file.is_absolute() || !file.exists() {
        let shown = file.file_name().unwrap_or(file.as_os_str()).to_string_lossy();
        return Err(OcError::new(Code::NotFound, format!("{} does not exist", file.display())).with("name", shown));
    }
    let Some(path) = oc_engine::paths::to_windows(bottle, layout, bottle.live_tree, file) else {
        let folder = file.parent().unwrap_or(file).display().to_string();
        return Err(
            OcError::new(Code::NoAccess, format!("no drive leads to {}", file.display())).with("folder", folder),
        );
    };
    // Folders added since the session began reach it only after a restart.
    if session.is_some_and(|s| !oc_sandbox::may_read(s.server_pid, file)) {
        let detail = format!("the running session may not read {}", file.display());
        return Err(OcError::new(Code::BottleBusy, detail));
    }
    Ok(path)
}

/// The engine's rules for the bottle as it is now, and puts them into its file. A program that starts at this moment should not
/// find that replaced for nothing.
pub fn write_rules(engine: &Mach9, layout: &Layout, bottle: &BottleFile) -> Result<String> {
    let text = engine.rules_text(bottle)?;
    let path = layout.rules(bottle.id);
    if !fs::read_to_string(&path).is_ok_and(|now| now == text) {
        files::write_text(&path, &text)?;
    }
    Ok(text)
}

/// The lines of ours a log starts with: `# Key: value`. No environment: it may hold secrets.
fn log_header(
    bottle: &BottleFile,
    program: &ProgramEntry,
    trial: Option<&Trial>,
    arguments: &[String],
    rules: &str,
) -> String {
    let target = match &program.target {
        Target::Windows { path } => path.clone(),
        Target::SteamGame { app_id } => format!("Steam game {app_id}"),
    };
    let mut lines = vec![
        ("Engine", bottle.engine.0.clone()),
        ("macOS", oc_proc::mac::version()),
        ("Program", format!("{} ({target})", program.name)),
        ("Tree", bottle.live_tree.to_string()),
        ("Arguments", format!("{arguments:?}")),
    ];
    lines.push(("Graphics", format!("{:?}", program.settings.graphics)));
    if let Some(t) = trial {
        let runtime = t.remedy.runtime.as_deref().unwrap_or_default();
        lines.push(("Attempt", format!("{}, {} {runtime}", t.number, t.remedy.id)));
    }
    lines.extend(rules.lines().map(|rule| ("Rules", rule.to_owned())));
    lines
        .iter()
        .map(|(key, value)| format!("# {key}: {}\n", value.replace(char::is_control, " ")))
        .collect()
}

/// Creates `<start time>.log`, or the next free number.
fn start_program_log(folder: &Path, header: &str) -> Result<PathBuf> {
    let failed = |e: io::Error| {
        let code = match e.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Code::DiskFull,
            _ => Code::Internal,
        };
        OcError::new(code, "cannot create the program's log").caused_by(e)
    };
    fs::create_dir_all(folder).map_err(failed)?;
    let mut number = support::now();
    loop {
        let path = folder.join(format!("{number}.log"));
        match File::create_new(&path) {
            Ok(mut file) => return file.write_all(header.as_bytes()).map(|()| path).map_err(failed),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => number += 1,
            Err(e) => return Err(failed(e)),
        }
    }
}

/// In the new process, before it becomes the watcher: leaves the program's session, so that nothing sent to the program
/// reaches the watcher, and goes on in a grandchild. The engine then has no child it does not know of.
fn detach() -> io::Result<()> {
    // SAFETY: plain system calls. The parent of the second `fork` ends at once, without running any cleanup twice.
    unsafe {
        if libc::setsid() < 0 {
            return Err(io::Error::last_os_error());
        }
        match libc::fork() {
            0 => Ok(()),
            -1 => Err(io::Error::last_os_error()),
            _ => libc::_exit(0),
        }
    }
}

/// From now on this process prints to its log and has no input.
fn use_as_output(log: &File) -> io::Result<()> {
    rustix::stdio::dup2_stdin(File::open("/dev/null")?)?;
    rustix::stdio::dup2_stdout(log)?;
    rustix::stdio::dup2_stderr(log)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(window_seen: bool, started: u64) -> SessionFile {
        SessionFile {
            schema: 1,
            program: None,
            tree: 1,
            main_pid: 1,
            main_start: 1,
            owns_session: true,
            started,
            ended: None,
            window_seen,
            outcome: Outcome::Running,
            acknowledged: false,
            start: Default::default(),
            log: PathBuf::new(),
        }
    }

    #[test]
    fn a_window_of_the_program_is_looked_for_in_all_its_processes() {
        let program = Some(ProgramId::new());
        let running = |main_pid, program| SessionFile {
            main_pid,
            program,
            ..session(true, 1000)
        };
        let process = |pid, system| EngineProcess {
            pid,
            start: 1,
            image: String::new(),
            system,
        };
        // 4 was opened by itself, 3 is the same program opened once more, with a document.
        let running = [
            running(2, program),
            running(4, Some(ProgramId::new())),
            running(3, program),
        ];
        let session = Session {
            server_pid: 9,
            processes: [(9, true), (1, false), (2, false), (3, false), (4, false)]
                .map(|(pid, system)| process(pid, system))
                .into(),
        };
        assert_eq!(possible_owners(&running[0], &running, Some(&session)), [2, 1, 3]);
        assert_eq!(possible_owners(&running[0], &running, None), [2]);
    }

    #[test]
    fn every_window_is_tried_until_one_shows() {
        // `front` lists the owners of windows from front to back. Those in `hidden` do not show theirs.
        let tried = |pids: &[i32], front: &[i32], hidden: &[i32]| {
            let mut tried = Vec::new();
            let owner = |pids: &[i32]| front.iter().copied().find(|w| pids.contains(w));
            let shown = show_one(pids.into(), owner, |pid| {
                tried.push(pid);
                !hidden.contains(&pid)
            });
            (shown, tried)
        };
        assert_eq!(tried(&[1, 2, 3], &[3, 2, 1], &[]), (true, vec![1]));
        assert_eq!(tried(&[1, 2, 3], &[3, 2], &[]), (true, vec![3]));
        // A hidden launcher and a helper with a hidden window, in front of the game.
        assert_eq!(tried(&[1, 2, 3], &[1, 3, 2], &[1, 3]), (true, vec![1, 3, 2]));
        assert_eq!(tried(&[1, 2, 3], &[2, 1, 4], &[1, 2]), (false, vec![1, 2]));
        assert_eq!(tried(&[1], &[], &[]), (false, vec![]));
    }

    #[test]
    fn a_program_without_a_window_is_started_again_after_a_while() {
        assert!(!is_hidden(&session(false, 1000), 1000));
        assert!(!is_hidden(&session(false, 1000), 1060));
        assert!(is_hidden(&session(false, 1000), 1061));
        assert!(is_hidden(&session(true, 1000), 1001));
        // The clock was set back.
        assert!(!is_hidden(&session(false, 1000), 900));
    }

    #[test]
    fn logs_get_different_names() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("logs/x");
        let first = start_program_log(&folder, "# a\n").unwrap();
        let second = start_program_log(&folder, "# b\n").unwrap();
        assert_ne!(first, second);
        assert_eq!(fs::read_to_string(second).unwrap(), "# b\n");
    }

    fn make_launcher(app: &Path, program: ProgramId) {
        let file = LauncherFile {
            schema: 1,
            helper: "/helper".into(),
            bottle: BottleId::new(),
            program,
            stub_version: "1".into(),
        };
        let folder = app.join("Contents/Resources");
        fs::create_dir_all(&folder).unwrap();
        files::write(&folder.join("launcher.toml"), &file).unwrap();
    }

    #[test]
    fn a_launcher_is_found_by_its_program() {
        let dir = tempfile::tempdir().unwrap();
        let (steam, other) = (ProgramId::new(), ProgramId::new());
        for (app, program) in [("Other.app", other), ("Renamed.app", steam), ("Steam.backup", steam)] {
            make_launcher(&dir.path().join(app), program);
        }
        fs::create_dir_all(dir.path().join("Empty.app")).unwrap();
        let folders = [dir.path().join("missing"), dir.path().into()];
        assert_eq!(find_launcher(&folders, steam), Some(dir.path().join("Renamed.app")));
        assert_eq!(find_launcher(&folders, ProgramId::new()), None);
    }

    /// Its own process is younger than a stop that comes meanwhile, and would take it for an old one.
    #[test]
    fn steam_learns_when_its_game_was_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::inside(dir.path());
        let mut bottle = oc_testkit::bottle("Steam");
        let steam = oc_testkit::program("Steam", r"G:\Steam\Steam.exe");
        let app = layout.launchers.join("Steam.app");
        make_launcher(&app, steam.id);
        bottle.programs.push(steam);
        let opened = |behind| {
            let args = Args {
                bottle: bottle.id,
                program: ProgramId::new(),
                files: vec![],
                steam_app: None,
                launcher: None,
                asked: None,
                behind,
            };
            let launch = Launch {
                args: &args,
                store: Store::new(layout.clone()),
                starts: Starts::new(layout.clone()),
                layout: layout.clone(),
                start: 1002,
                asked: 1001,
            };
            let mut command = String::new();
            let open = |args: &[&str]| {
                command = args.join(" ");
                Ok(())
            };
            assert!(launch.start_through_steam(&bottle, 70, None, open).unwrap());
            command
        };
        let app = app.display();
        assert_eq!(opened(false), format!("-n {app} --args --steam-app 70 --asked 1001"));
        assert_eq!(
            opened(true),
            format!("-g -n {app} --args --steam-app 70 --asked 1001 --behind")
        );
    }

    #[test]
    fn macos_tells_its_version() {
        assert!(oc_proc::mac::version().split('.').all(|n| n.parse::<u32>().is_ok()));
    }
}
