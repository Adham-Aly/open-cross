//! The watcher: outside the sandbox, it follows one program from its start to its end.
//!
//! It reads what the program prints, looks for its first window, serves link requests, and writes down how it ended.

use crate::{
    cover::{Cover, Press},
    engine_process,
    guard::BROKEN,
    health::{Health, Look, Watch},
    in_session::{Errand, Service},
    links::Links,
    mac::Mac,
    outcome::{CRASH_BEFORE_END, Facts, outcome},
    output::Output,
    recovery::{Failure, Next, Opening, Recovery},
    sessions,
    sight::{self, Sight},
    steam::{self, SteamStart, Verdict},
    support,
};
use oc_bottles::Store;
use oc_engine::Mach9;
use oc_model::*;
use oc_proc::End;
use oc_recover::{Starts, UnityLog};
use std::{
    fs::{self, File},
    io::{self, Write},
    panic,
    path::{Path, PathBuf},
    process,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

const TICK: Duration = Duration::from_millis(500);
/// How long the programs a first process leaves behind may take to end by themselves.
const GRACE: Duration = Duration::from_secs(10);
/// The same after a crash, for what is not ours to stop.
const AFTERMATH: Duration = Duration::from_secs(5);
/// After this time a window is looked for only now and then.
const EARLY: Duration = Duration::from_secs(60);
const LATE_TICKS: u32 = 10;
/// How long the app may take to stop a bottle before the watcher does it.
const STOP_PATIENCE: Duration = Duration::from_secs(2);
const STOP_LIMIT: Duration = Duration::from_secs(10);
/// The same when the program is opened again after that, and needs all that was written.
const SAVE_LIMIT: Duration = Duration::from_secs(60);
/// How long the engine may take to end a session without programs. It needs about four seconds.
const IDLE_LIMIT: Duration = Duration::from_secs(8);
/// A program works that has shown a window for so long without a crash.
const WORKS: Duration = Duration::from_secs(30);
/// Or, when the window is small, as that of an error message, or a part of it has crashed, for so long.
const WORKS_AFTER_ALL: Duration = Duration::from_secs(120);
/// A window that is no message. In points.
const REAL_WINDOW: (f64, f64) = (480.0, 360.0);
/// A person who closes an empty window after this time has waited for a picture.
const WAITED: Duration = Duration::from_secs(15);
/// How often Unity's log is looked at, in ticks.
const FILM_TICKS: u32 = 10;
/// How long the engine may take to list its windows. It needs less than a second, more on a busy Mac. A program that ends
/// meanwhile stays open until then: the first one of a session waits for all others.
const ANSWER_LIMIT: Duration = Duration::from_secs(20);
/// How often it is looked whether a game covers the screen and is in front, in ticks. At first it is done at each.
const SCREEN_TICKS: u32 = 2;
/// A press so long ago may have caused what is seen now.
const JUST_NOW: Duration = Duration::from_secs(3);
/// How often a session is looked at whose first program has ended.
const LATE_LOOK: Duration = Duration::from_secs(5);

#[derive(clap::Args)]
pub struct Args {
    #[arg(long)]
    pub bottle: BottleId,
    #[arg(long)]
    pub tree: u32,
    #[arg(long)]
    pub program: Option<ProgramId>,
    /// Process ID of the program.
    #[arg(long)]
    pub main: i32,
    #[arg(long)]
    pub main_start: u64,
    /// Where the program prints.
    #[arg(long)]
    pub log: PathBuf,
    #[arg(long)]
    pub owns_session: bool,
    #[command(flatten)]
    pub opening: Opening,
}

/// Prints one byte once the bottle is held and the program may start.
///
/// `again`: an earlier watcher of this program was killed, and this one goes on with its session.
pub fn watch(support: &Path, args: Args, again: bool) -> Result<()> {
    let failed = |what: &str, e: io::Error| OcError::new(Code::Internal, what).caused_by(e);
    notice_termination().map_err(|e| failed("cannot handle signals", e))?;
    // One that has only lost a thread would leave the log to grow. The guard starts another one instead.
    panic::set_hook(Box::new(|fault| {
        tracing::error!("{fault}");
        process::exit(BROKEN);
    }));

    let layout = support::layout(support)?;
    let store = Store::new(layout.clone());
    let lock = store.lock_shared(args.bottle, Duration::from_secs(5))?;
    let starts = Starts::new(layout.clone());
    let bottle = starts.effective(&store.load(args.bottle)?);
    let program = bottle.programs.iter().find(|p| Some(p.id) == args.program);
    let trial = args.program.and_then(|p| starts.stored(args.bottle, p)?.trial);
    let new = SessionFile {
        schema: 1,
        program: args.program,
        tree: args.tree,
        main_pid: args.main,
        main_start: args.main_start,
        owns_session: args.owns_session,
        started: support::now(),
        ended: None,
        window_seen: false,
        outcome: Outcome::Running,
        acknowledged: false,
        start: StartNotes {
            opening: args.opening.asked,
            settings: program.map_or_else(String::new, |p| oc_recover::settings_digest(&bottle, p)),
            remedy: trial.filter(|t| t.opening == args.opening.asked).map(|t| t.remedy),
            ..StartNotes::default()
        },
        log: args.log,
    };
    let session = if again {
        let is_it = |s: &SessionFile| (s.main_pid, s.main_start) == (new.main_pid, new.main_start);
        let Some(session) = store.sessions(args.bottle)?.into_iter().find(is_it) else {
            // The launch was not told to go on, and has given up.
            return Ok(());
        };
        session
    } else {
        new
    };
    let output = File::options()
        .read(true)
        .write(true)
        .open(&session.log)
        .and_then(Output::new)
        .map_err(|e| failed("cannot open the program's log", e))?;

    let (requests, setting) = (layout.requests(args.bottle), layout.links(args.bottle));
    let is_game = program.is_some_and(|p| p.class == ProgramClass::Game);
    let mut watcher = Watcher {
        main: End::of(session.main_pid, session.main_start)?,
        begun: began(session.started),
        again,
        console: program.is_some_and(|p| p.class == ProgramClass::Console),
        engine: Mach9::new(layout.clone(), bottle.engine.clone(), oc_engine::server_base()),
        tree: layout.tree(args.bottle, args.tree),
        output: Arc::new(output),
        crash_seen: None,
        closed_before_crash: false,
        old_stop: sessions::last_stop(&layout, args.bottle)
            .filter(|stop| !sessions::is_meant_for(*stop, session.main_start)),
        stop_seen: None,
        window_since: None,
        real_window: None,
        health: Watch::new(is_game),
        drawing: is_game.then(Drawing::default),
        // Steam starts games of all kinds, and what a person chooses in one is not meant for the others.
        cover: program
            .filter(|p| p.class == ProgramClass::Game || oc_engine::game_engine(&layout, &bottle, p).is_some())
            .filter(|p| bottle.kind != BottleKind::Steam && !oc_engine::has_window_option(&p.args))
            .map(|p| Cover::new(starts.read(&bottle, p).keeps_full_screen)),
        keys: is_game || bottle.kind == BottleKind::Steam,
        in_front: false,
        let_go: false,
        to_window: false,
        errand: None,
        // Steam works without a window for hours, and has a card of its own.
        sight: program
            .filter(|p| p.class != ProgramClass::Console && bottle.kind != BottleKind::Steam)
            .map(|_| Sight::default()),
        windows: None,
        steam: program
            .filter(|_| session.owns_session)
            .and_then(|p| SteamStart::of(&layout, &bottle, p, session.started)),
        support: support.to_owned(),
        unity: program.and_then(|p| UnityLog::of(&layout, &bottle, p, session.started)),
        unity_read: 0,
        trouble: None,
        ended_by_us: None,
        proven: false,
        recovery: args.program.map(|program| Recovery {
            store: store.clone(),
            starts,
            engine: Mach9::new(layout.clone(), bottle.engine.clone(), oc_engine::server_base()),
            layout: layout.clone(),
            bottle: args.bottle,
            program,
            opening: args.opening,
        }),
        session,
        bottle: args.bottle,
        layout,
        store,
    };
    if !again {
        watcher.session.start.again =
            watcher.steam.is_some() && steam::is_again(&watcher.store, args.bottle, &watcher.session);
        watcher.write()?;
        let mut launch = io::stdout();
        // From here on the program may start. When nobody waits any more, it never will.
        if let Err(e) = launch.write_all(b"!").and_then(|()| launch.flush()) {
            let _ = fs::remove_file(watcher.session_path());
            return Err(failed("the launch was given up", e));
        }
    }

    let output = watcher.output.clone();
    thread::spawn(move || panic!("cannot follow the program's log: {}", output.follow()));
    let finished = Arc::new(AtomicBool::new(false));
    let links = thread::spawn({
        let finished = finished.clone();
        let name = program.map_or(&bottle.name, |p| &p.name).clone();
        let mut links = Links::new(requests, setting, name, Mac);
        move || links.serve(&finished)
    });

    let was_open = watcher.session.ended.is_none();
    let mut next = None;
    if was_open {
        next = watcher.follow();
        if let Err(e) = watcher.store.prune_sessions(args.bottle) {
            tracing::warn!("cannot delete old sessions: {}", support::describe(&e));
        }
    } else if watcher.is_left_closed() {
        next = Some(Next::Again);
    }
    // The rest may take long, and the bottle is free meanwhile.
    drop(lock);
    if let (Some(next), Some(recovery)) = (&next, &watcher.recovery) {
        if !recovery.go_on(support, next) {
            watcher.session.acknowledged = false;
            watcher.write_or_log();
            watcher.tell(support);
        }
    } else if was_open {
        watcher.tell(support);
    }
    watcher.see_off();
    finished.store(true, Ordering::SeqCst);
    let _ = links.join();
    Ok(())
}

/// `started`, in seconds since 1970, on the clock that measures how long something takes.
fn began(started: u64) -> Instant {
    let now = Instant::now();
    let since = Duration::from_secs(support::now().saturating_sub(started));
    // That clock stands still while the Mac sleeps, so it may not reach back as far.
    now.checked_sub(since).unwrap_or(now)
}

/// Whether a game draws into its window. Any other program may show one that macOS or its processor fills.
#[derive(Default)]
struct Drawing {
    /// Is it made to use the graphics chip? None before anybody has looked.
    uses_chip: Option<bool>,
    /// Since when its window is known to be empty.
    empty: Option<Instant>,
    begun: bool,
    /// How long the chip has worked for it by the last look, and since when that has grown from one look to the next.
    work: Option<(u64, Instant)>,
}
impl Drawing {
    fn note(&mut self, time: u64, now: Instant) {
        let since = match self.work {
            Some((before, since)) if time > before => since,
            _ => now,
        };
        self.work = Some((time, since));
    }

    /// A message in place of the game stands still.
    fn goes_on_for(&self, time: Duration, now: Instant) -> bool {
        self.begun
            && self
                .work
                .is_some_and(|(_, since)| now.saturating_duration_since(since) >= time)
    }
}

/// What Windows was asked about its windows.
struct Question {
    since: Instant,
    cancel: CancelToken,
    answer: Receiver<Option<bool>>,
    /// A window has come to the screen since, so the answer is about an earlier one.
    is_old: bool,
}

struct Watcher {
    /// Of the program's first process.
    main: End,
    /// When the program began.
    begun: Instant,
    /// In place of a killed one: the program runs already, and what it printed until now was not looked at.
    again: bool,
    console: bool,
    engine: Mach9,
    tree: PathBuf,
    output: Arc<Output>,
    /// Start of the last crash report looked at.
    crash_seen: Option<Instant>,
    closed_before_crash: bool,
    /// The last stop from before this program was asked for. Any other is meant for it, whatever its time: the clock may be
    /// set at any moment.
    old_stop: Option<SystemTime>,
    stop_seen: Option<Instant>,
    /// When its first window was seen. None also in place of a killed watcher that has seen one.
    window_since: Option<Instant>,
    /// When a window was first seen that is no message. It counts from then on: Stage Manager makes the windows of a program that
    /// is not in front as small as stamps.
    real_window: Option<Instant>,
    health: Watch,
    /// None for what is no game.
    drawing: Option<Drawing>,
    /// None for what is no game, and for one whose window the person has set.
    cover: Option<Cover>,
    /// Is a key that stays held a nuisance there?
    keys: bool,
    in_front: bool,
    /// What is to be done in the program's session as soon as nothing else is.
    let_go: bool,
    to_window: bool,
    errand: Option<Errand>,
    /// None for what may do without a window.
    sight: Option<Sight>,
    /// Where Windows' answer comes: does the bottle have a window that is not hidden?
    windows: Option<Question>,
    /// None for all but Steam, and for one that joined others.
    steam: Option<SteamStart>,
    support: PathBuf,
    /// Unity's own log, and how long it was when it was read last.
    unity: Option<UnityLog>,
    unity_read: u64,
    /// What Unity's log has told.
    trouble: Option<Cause>,
    /// Why this process has ended it: it would have hung for ever, and never had a window.
    ended_by_us: Option<Cause>,
    /// It was noted that the program works.
    proven: bool,
    /// None for work that belongs to no program.
    recovery: Option<Recovery>,
    session: SessionFile,
    bottle: BottleId,
    layout: Layout,
    store: Store,
}

impl Watcher {
    /// Returns what is to be tried next when the program did not start.
    fn follow(&mut self) -> Option<Next> {
        let mut ticks = 0;
        // Whoever began the session stops it when asked to end. A program that joined it goes on, and so does its watcher.
        while !self.has_ended(TICK) && !(is_terminated() && self.session.owns_session) {
            ticks += 1;
            // The app cannot stop a program that is only starting: there is no server yet that could be told to end.
            if self.is_stop_asked() && self.stop_seen.get_or_insert_with(Instant::now).elapsed() > STOP_PATIENCE {
                self.stop();
            }
            if !self.session.window_seen
                && (self.begun.elapsed() < EARLY || ticks % LATE_TICKS == 0)
                && self.shows_window()
            {
                self.session.window_seen = true;
                self.window_since = Some(Instant::now());
                self.write_or_log();
            }
            self.look_at_crash();
            if self.window_since.is_some()
                && self.real_window.is_none()
                && (self.begun.elapsed() < EARLY || ticks % LATE_TICKS == 0)
            {
                self.look_at_size();
            }
            self.look_at_drawing(ticks);
            if ticks % FILM_TICKS == 0 {
                self.look_at_unity();
            }
            let is_early = self.window_since.is_some_and(|since| since.elapsed() < EARLY);
            if ticks % SCREEN_TICKS == 0 || is_early {
                self.look_at_screen();
            }
            self.run_errands();
            self.look_at_health();
            if ticks % LATE_TICKS == 0 {
                self.look_at_sight();
                self.look_at_steam();
            }
            self.look_at_success();
        }
        // The bottle must not look open because of our own question or errand.
        if (self.end_question() | self.end_errand()) && self.is_stop_asked() && !self.other_sessions() {
            // It may have begun a session of its own after the app had looked. The app waits for this watcher.
            self.stop();
        }
        let facts = self.end();
        if !facts.died_at_start() {
            self.keep_cover();
        }
        tracing::info!("{}: {facts:?}", self.session_path().display());
        self.session.outcome = outcome(&facts);
        let notes = &mut self.session.start;
        (notes.stuck, notes.no_window, notes.no_picture, notes.stalled) = (false, false, false, None);
        let next = self.recover(&facts);
        self.session.ended = Some(support::now());
        // A failed start is told as a problem, not as a bad end. What is tried again is told only when nothing has helped.
        self.session.acknowledged = facts.start_failed || next.is_some();
        self.write_or_log();
        next
    }

    fn recover(&mut self, facts: &Facts) -> Option<Next> {
        if self.session.start.hung {
            self.session.outcome = if facts.stopped {
                Outcome::Stopped
            } else {
                Outcome::NoWindow
            };
            return (!facts.stopped).then_some(Next::Again);
        }
        let recovery = self.recovery.as_ref()?;
        let settings = self.session.start.settings.clone();
        if facts.was_used() && !self.proven && !self.is_steam_starting() {
            keep(recovery, &settings);
        }
        let died = facts.died_at_start();
        if facts.empty && !died && facts.window_for.is_some_and(|time| time >= WAITED) {
            self.wish(Cause::ShowsNothing);
        }
        if !(died || facts.gave_up_at_start()) || self.other_sessions() {
            recovery.give_up();
            return None;
        }
        let failure = Failure {
            logs: &self.logs(),
            settings: &settings,
            certain: died,
            not_loaded: facts.is_not_loaded(),
            known: self
                .ended_by_us
                .clone()
                .filter(|cause| *cause != Cause::Crash)
                .or(self.had_no_graphics().then_some(Cause::ShowsNothing)),
        };
        let found = recovery.after(&failure).unwrap_or_else(|e| {
            tracing::error!("cannot find out why the program died: {}", support::describe(&e));
            recovery.give_up();
            None
        })?;
        let mut why = (found.failure, found.missing);
        if found.next.is_none() && self.session.start.remedy.is_some() {
            // The first one counts for the person: it happened with the person's own settings.
            why = recovery.first_failure().unwrap_or(why);
        }
        (self.session.start.failure, self.session.start.missing) = (Some(why.0), why.1);
        if self.session.outcome == Outcome::Ended {
            self.session.outcome = Outcome::NoWindow;
        }
        found.next
    }

    fn logs(&self) -> Vec<&Path> {
        let unity = self.unity.as_ref().and_then(UnityLog::path);
        [self.session.log.as_path()].into_iter().chain(unity).collect()
    }

    fn wish(&self, cause: Cause) {
        let tried = self.session.start.remedy.as_ref();
        if let Some(Err(e)) = self.recovery.as_ref().map(|r| r.wish(cause, tried, &self.logs())) {
            tracing::warn!("cannot note what may help: {}", support::describe(&e));
        }
    }

    /// Gathers the facts, and stops what must not stay.
    fn end(&mut self) -> Facts {
        let ended = Instant::now();
        // macOS asks this process to end when the person logs out; the program may have ended just before.
        let terminated = is_terminated() && !(self.main_ended(TICK * 2) && self.others().is_empty());
        let left_behind = !terminated && self.session.owns_session && self.others_stay();
        // After a force quit the program has gone already, and others that were opened on their own are spared.
        let session_ends =
            terminated && self.session.owns_session && !(self.main_ended(Duration::ZERO) && self.other_sessions());
        if left_behind || session_ends {
            self.stop();
        }
        self.output.catch_up();
        let crash = self.output.last_crash();
        // One that came with the end was not looked at. Nobody knows about its windows then.
        let looked_at = crash.is_some_and(|c| Some(c.began) == self.crash_seen);
        let crashed = self.ended_by_us.is_some()
            || self.had_no_graphics()
            || crash.is_some_and(|c| ended.saturating_duration_since(c.until) < CRASH_BEFORE_END);
        Facts {
            stopped: terminated || self.is_stop_asked(),
            start_failed: self.start_failure().is_some(),
            crashed,
            closed_before_crash: looked_at && self.closed_before_crash,
            left_behind,
            lived: ended - self.begun,
            window_seen: self.session.window_seen,
            empty: self.empty().is_some() || self.had_no_graphics(),
            no_sign: self.no_sign().is_some(),
            window_for: self.window_since.map(|since| ended.saturating_duration_since(since)),
            status: self.main.status(),
            others_run: self.others_run(crashed),
            console: self.console,
        }
    }

    /// While a crash is being reported, the program is held and its windows stay.
    fn look_at_crash(&mut self) {
        let Some(crash) = self.output.last_crash().filter(|c| Some(c.began) != self.crash_seen) else {
            return;
        };
        let closed = self.session.window_seen && !self.shows_window();
        if !self.main_ended(Duration::ZERO) {
            (self.crash_seen, self.closed_before_crash) = (Some(crash.began), closed);
        }
    }

    /// Is the game in front, and does it cover the screen? One that does so by itself is asked to go into a window. The person's own
    /// choice counts, and is kept.
    fn look_at_screen(&mut self) {
        if !self.session.window_seen || !(self.keys || self.cover.is_some()) {
            return;
        }
        let pids = self.own_programs();
        let in_front = oc_proc::is_in_front(&pids);
        let was_in_front = std::mem::replace(&mut self.in_front, in_front);
        // macOS tells only the app in front that a key was let go. For Windows it would be held until it is pressed again.
        self.let_go |= self.keys && was_in_front && oc_proc::since_key() < JUST_NOW;
        self.let_go &= !in_front;

        let Some(cover) = &mut self.cover else { return };
        // In place of a killed watcher nobody knows when the first window came.
        let open = self.window_since.unwrap_or(self.begun).elapsed();
        let Some(seen) = oc_proc::covers_screen(&pids) else {
            self.to_window |= cover.note_unseen(open);
            return;
        };
        // A press that has brought the game to the front was no wish of that kind.
        let pressed = || match () {
            () if !(was_in_front && in_front && oc_proc::since_press() < JUST_NOW) => Press::Nothing,
            () if oc_proc::since_modifier() < JUST_NOW => Press::Shortcut,
            () => Press::Any,
        };
        let kept = cover.keeps();
        self.to_window |= cover.note(seen, pressed, open, Instant::now());
        self.to_window &= seen;
        if cover.keeps() != kept {
            self.keep_cover();
        }
    }

    /// One after the other. Both are about what the person sees or does now, so nothing waits for long.
    fn run_errands(&mut self) {
        if let Some(answer) = self.errand.as_ref().and_then(Errand::look) {
            let done = self.errand.take().map(|e| e.service);
            if let (Some(Service::ToWindow), Some(cover)) = (done, &mut self.cover) {
                cover.answered(answer, Instant::now());
            }
        }
        if self.errand.is_some() || self.is_stop_asked() {
            return;
        }
        let service = if std::mem::take(&mut self.let_go) {
            Service::LetGo
        } else if std::mem::take(&mut self.to_window) {
            Service::ToWindow
        } else {
            return;
        };
        self.errand = Some(Errand::send(
            service,
            &self.store,
            &self.layout,
            self.bottle,
            self.session.tree,
        ));
    }

    /// The next start depends on it.
    fn keep_cover(&self) {
        let known = self.cover.as_ref().and_then(|c| Some((c.now()?, c.keeps())));
        let (Some(known), Some(recovery), None) = (known, &self.recovery, &self.ended_by_us) else {
            return;
        };
        let kept = self.store.load(self.bottle).and_then(|b| {
            let Some(p) = b.programs.iter().find(|p| p.id == recovery.program) else {
                return Ok(());
            };
            recovery.starts.update(&b, p, |s| {
                (s.full_screen, s.keeps_full_screen) = (Some(known.0), known.1);
            })
        });
        if let Err(e) = kept {
            tracing::warn!(
                "cannot note whether the game covers the screen: {}",
                support::describe(&e)
            );
        }
    }

    fn look_at_size(&mut self) {
        let (width, height) = REAL_WINDOW;
        self.real_window = oc_proc::has_window_of(&self.own_programs(), width, height).then(Instant::now);
    }

    /// The graphics chip knows whether a program has ever drawn anything.
    fn look_at_drawing(&mut self, ticks: u32) {
        let is_open = self.window_since.is_some() && !self.proven;
        if !is_open
            || self
                .drawing
                .as_ref()
                .is_none_or(|d| d.begun && !ticks.is_multiple_of(LATE_TICKS))
        {
            return;
        }
        let pids: Vec<i32> = self.programs().iter().map(|p| p.pid).collect();
        let time = oc_proc::graphics_time(&pids);
        let uses_chip = || self.recovery.as_ref().is_some_and(Recovery::uses_graphics) || self.unity.is_some();
        let known = self
            .drawing
            .as_ref()
            .and_then(|d| d.uses_chip)
            .unwrap_or_else(uses_chip);
        let Some(d) = &mut self.drawing else { return };
        d.uses_chip = Some(known);
        match time {
            Some(0) if self.real_window.is_some() => {
                d.empty.get_or_insert_with(Instant::now);
            }
            Some(0) => {}
            Some(time) => {
                (d.begun, d.empty) = (true, None);
                d.note(time, Instant::now());
            }
            // Nobody knows, or it has just ended.
            None => {}
        }
        if d.begun && std::mem::take(&mut self.session.start.no_picture) {
            self.write_or_log();
        }
    }

    fn empty(&self) -> Option<Duration> {
        self.drawing.as_ref()?.empty.map(|since| since.elapsed())
    }

    /// For how long a game has shown a window without a sign that it draws, although it is made to use the graphics chip.
    fn no_sign(&self) -> Option<Duration> {
        let d = self.drawing.as_ref()?;
        let since = self.real_window.filter(|_| !d.begun && d.uses_chip == Some(true))?;
        Some(since.elapsed())
    }

    /// A game made with Unity that gets no pictures: none of a film, whose end some games await for ever, or none at all, and
    /// then it shows a message. Right after the start another one is made. Later the program is left alone until the person
    /// opens it again.
    fn look_at_unity(&mut self) {
        let Some(log) = self.unity.as_ref().filter(|_| self.trouble.is_none()) else {
            return;
        };
        let Some(size) = log.size().filter(|size| *size != self.unity_read) else {
            return;
        };
        self.unity_read = size;
        let Some(cause) = log.trouble() else { return };
        self.trouble = Some(cause.clone());
        let is_start = !self.proven && self.window_since.is_none_or(|since| since.elapsed() < WORKS);
        if is_start && self.may_be_ended(Some(cause.clone())) {
            tracing::info!("{cause:?}: ending the program to try something else");
            self.end_for(cause);
        } else if cause == Cause::NoFilm {
            self.wish(cause);
        }
    }

    /// Could it never show anything? What a proven program says is about something else.
    fn had_no_graphics(&self) -> bool {
        self.trouble == Some(Cause::ShowsNothing) && !self.proven
    }

    fn end_for(&mut self, cause: Cause) {
        self.ended_by_us = Some(cause);
        self.stop();
    }

    /// Notes a program that stays without doing anything. One that has never shown a window is of no use to anybody, and is ended
    /// when there is something else to try.
    fn look_at_health(&mut self) {
        let report = self.output.last_crash().map(|c| c.until.elapsed());
        let at = self.begun.elapsed();
        let (empty, no_sign) = (self.empty(), self.no_sign());
        let undrawn = empty.is_some() || no_sign.is_some();
        if !self
            .health
            .is_worth_a_look(at, self.session.window_seen, undrawn, report)
        {
            return;
        }
        let pids: Vec<i32> = self.programs().iter().map(|p| p.pid).collect();
        let health = self.health.look(Look {
            at,
            cpu: Duration::from_nanos(oc_proc::usage(&pids).cpu_ns),
            window: self.shows_window(),
            empty,
            no_sign,
            report,
        });
        if health == Health::MayShowNothing {
            self.ask_for_picture();
        }
        let stuck = matches!(health, Health::BrokeDown | Health::ShowsNothing);
        if stuck == self.session.start.stuck {
            return;
        }
        self.session.start.stuck = stuck;
        let known = (health == Health::ShowsNothing).then_some(Cause::ShowsNothing);
        // Nothing of the person's can be open in a program that never had a window, or never drew into it.
        if stuck && (!self.session.window_seen || empty.is_some()) && self.may_be_ended(known.clone()) {
            tracing::info!("{health:?}: ending the program to try something else");
            self.end_for(known.unwrap_or(Cause::Crash));
            return;
        }
        self.write_or_log();
    }

    /// Notes a program that goes on after the person has closed its window. It is not ended: it may still save something, and
    /// nobody can tell from outside.
    fn look_at_sight(&mut self) {
        if !self.session.window_seen || self.sight.is_none() {
            return;
        }
        let on_screen = oc_proc::is_on_screen(&self.own_programs());
        if let Some(sight) = &mut self.sight
            && sight.note(on_screen, Instant::now())
        {
            self.windows = Some(self.ask_windows());
        }
        let mut none_left = false;
        if let Some(question) = &mut self.windows {
            question.is_old |= on_screen;
            let is_late = question.since.elapsed() >= ANSWER_LIMIT;
            match question.answer.try_recv() {
                Ok(found) => {
                    none_left = found == Some(false) && !question.is_old;
                    self.windows = None;
                }
                Err(_) if is_late => {
                    tracing::warn!("Windows does not say which windows it has");
                    self.end_question();
                }
                Err(_) => {}
            }
        }
        let no_window = !on_screen && (self.session.start.no_window || none_left);
        if no_window != self.session.start.no_window {
            self.session.start.no_window = no_window;
            self.write_or_log();
        }
    }

    /// Has Steam shown no window of its own yet? That of an update comes first, and tells nothing.
    fn is_steam_starting(&self) -> bool {
        self.steam.as_ref().is_some_and(|s| !s.is_up)
    }

    /// A Steam that hangs before its window came is closed and opened again, once. After that, and in doubt, the person decides.
    fn look_at_steam(&mut self) {
        if !self.is_steam_starting() || self.is_stop_asked() {
            return;
        }
        let (programs, at, lost) = (self.programs(), self.begun.elapsed(), self.output.has_lost_thread());
        let Some(steam) = &mut self.steam else { return };
        let verdict = steam.look(&programs, at, lost);
        // An earlier watcher was killed when it had begun with it.
        let hangs = verdict == Verdict::Hangs || (self.session.start.hung && !steam.is_up);
        let is_first = !self.session.start.again && self.recovery.is_some();
        if hangs && is_first && !self.other_sessions() && self.close_to_open_again() {
            return;
        }
        let stalled = match verdict {
            Verdict::GoesOn => None,
            Verdict::Hangs => Some(Stall::Quiet),
            Verdict::Doubt(stall) => Some(stall),
        };
        let notes = &mut self.session.start;
        if notes.stalled == stalled && !notes.hung {
            return;
        }
        let is_new = notes.stalled.is_none() && stalled.is_some();
        (notes.stalled, notes.hung) = (stalled, false);
        self.write_or_log();
        if is_new {
            tracing::info!("Steam does not go on: {verdict:?}");
            support::show_app(&self.support);
        }
    }

    /// False when it cannot be closed.
    fn close_to_open_again(&mut self) -> bool {
        tracing::info!("Steam hangs; closing it to open it again");
        // First, so that another watcher knows what to go on with.
        (self.session.start.hung, self.session.start.stalled) = (true, None);
        self.write_or_log();
        match self.engine.stop_and_save(&self.tree, SAVE_LIMIT) {
            Ok(is_saved) => {
                if !is_saved {
                    tracing::warn!("the engine had to be killed before it saved the registry");
                }
                true
            }
            Err(e) => {
                tracing::error!("cannot close Steam: {}", support::describe(&e));
                false
            }
        }
    }

    /// Was Steam closed to be opened again, and the watcher killed before it did that?
    fn is_left_closed(&self) -> bool {
        let is_later = |s: &SessionFile| s.program == self.session.program && s.main_start > self.session.main_start;
        self.session.start.hung
            && self.session.outcome == Outcome::NoWindow
            && !self.is_stop_asked()
            && self
                .store
                .sessions(self.bottle)
                .is_ok_and(|all| !all.iter().any(is_later))
    }

    /// Ends only the question, also one that has just begun. The program goes on. False when there was none.
    fn end_question(&mut self) -> bool {
        let Some(question) = self.windows.take() else {
            return false;
        };
        question.cancel.cancel();
        // It answers once it has ended.
        let _ = question.answer.recv();
        sight::end_asking(&self.engine, &self.tree);
        true
    }

    fn end_errand(&mut self) -> bool {
        let errand = self.errand.take();
        errand.map(|e| e.end(&self.engine, &self.tree)).is_some()
    }

    fn ask_windows(&self) -> Question {
        let (sender, answer) = channel();
        let cancel = CancelToken::default();
        let cancelled = cancel.clone();
        let (store, layout, bottle, tree) = (self.store.clone(), self.layout.clone(), self.bottle, self.session.tree);
        thread::spawn(move || {
            let found = sight::ask(&store, &layout, bottle, tree, &cancelled);
            tracing::info!("nothing of a program is on the screen; a window that is not hidden: {found:?}");
            // Nobody waits any more when the program has ended or has shown a window again.
            let _ = sender.send(found);
        });
        Question {
            since: Instant::now(),
            cancel,
            answer,
            is_old: false,
        }
    }

    /// It may be a start window that waits for a click. So nothing is stopped, and the person is asked once.
    fn ask_for_picture(&mut self) {
        let Some(recovery) = self.recovery.as_ref().filter(|_| !self.session.start.no_picture) else {
            return;
        };
        match recovery.may_ask_for_picture() {
            Ok(true) => {
                self.session.start.no_picture = true;
                self.write_or_log();
            }
            Ok(false) => {}
            Err(e) => tracing::warn!("cannot note a question: {}", support::describe(&e)),
        }
    }

    /// Is there something else to try, and nobody else in the way?
    fn may_be_ended(&self, known: Option<Cause>) -> bool {
        let failure = Failure {
            logs: &self.logs(),
            settings: &self.session.start.settings,
            certain: true,
            not_loaded: false,
            known,
        };
        !self.console
            && self.session.owns_session
            && !self.other_sessions()
            && self.recovery.as_ref().is_some_and(|r| r.has_more_to_try(&failure))
    }

    /// Notes once that the program works, as soon as that is certain: whatever happens later, it is not about the start.
    fn look_at_success(&mut self) {
        let (Some(recovery), Some(since), false) = (&self.recovery, self.window_since, self.proven) else {
            return;
        };
        if self.empty().is_some() || self.no_sign().is_some() || self.had_no_graphics() || self.is_steam_starting() {
            return;
        }
        let time = since.elapsed();
        if time < WORKS || (time < WORKS_AFTER_ALL && self.output.last_crash().is_some()) {
            return;
        }
        // A game with a small window may show no more than a message. When the person closes it in order, it has worked. Stage
        // Manager makes any window small that is behind others.
        let is_no_message = match &self.drawing {
            Some(d) => d.goes_on_for(WORKS_AFTER_ALL, Instant::now()),
            None => time >= WORKS_AFTER_ALL && self.shows_window(),
        };
        if self.real_window.is_some() || is_no_message {
            keep(recovery, &self.session.start.settings);
            self.proven = true;
        }
    }

    /// The first process stays while its programs run. When it is gone and they are not, somebody ended it by force. Programs
    /// that were started on their own have watchers of their own, and then nothing is stopped.
    fn others_stay(&self) -> bool {
        let since = Instant::now();
        while !self.others().is_empty() {
            if self.other_sessions() {
                return false;
            }
            // The app stops them, unless it has ended in the middle of that.
            let patience = if self.is_stop_asked() { STOP_PATIENCE } else { GRACE };
            if is_terminated() || since.elapsed() >= patience {
                return true;
            }
            thread::sleep(TICK);
        }
        false
    }

    /// Does another program of the bottle still run? What belongs to a crash, such as its report, may end a little later than
    /// the program, above all on a busy Mac.
    fn others_run(&self, crashed: bool) -> bool {
        let since = Instant::now();
        while !self.others().is_empty() {
            if !crashed || self.other_sessions() || since.elapsed() >= AFTERMATH {
                return true;
            }
            thread::sleep(TICK);
        }
        false
    }

    fn other_sessions(&self) -> bool {
        sessions::running(&self.store, self.bottle, self.session.tree)
            .unwrap_or_else(|e| {
                tracing::warn!("cannot list sessions: {e}");
                Vec::new()
            })
            .iter()
            .any(|s| (s.main_pid, s.main_start) != (self.session.main_pid, self.session.main_start))
    }

    /// Has the program ended? With an engine that does not linger, the first process may have ended by itself, as a launcher or
    /// a batch file does once it has started its game. Then those that go on are the program.
    fn has_ended(&self, limit: Duration) -> bool {
        if !self.main_ended(limit) {
            return false;
        }
        let by_itself = || self.main.status().is_some_and(|status| status.code().is_some());
        if self.engine.lingers() || !by_itself() || self.other_sessions() || self.others().is_empty() {
            return true;
        }
        thread::sleep(limit);
        false
    }

    fn main_ended(&self, limit: Duration) -> bool {
        self.main.wait(limit).unwrap_or_else(|e| {
            tracing::warn!("{e}");
            thread::sleep(limit);
            oc_proc::start_time(self.session.main_pid) != Some(self.session.main_start)
        })
    }

    /// The person's programs in this bottle, without the engine's own.
    fn programs(&self) -> Vec<EngineProcess> {
        let session = self.engine.session(&self.tree).unwrap_or_else(|e| {
            tracing::warn!("cannot list the bottle's programs: {}", support::describe(&e));
            None
        });
        let mut found = session.map(|s| s.processes).unwrap_or_default();
        found.retain(|p| !p.system);
        found
    }

    fn others(&self) -> Vec<EngineProcess> {
        let mut found = self.programs();
        found.retain(|p| p.pid != self.session.main_pid);
        found
    }

    /// Only of this program and what was started after it: others in the bottle may show windows already.
    fn shows_window(&self) -> bool {
        oc_proc::has_window(&self.own_programs())
    }

    fn own_programs(&self) -> Vec<i32> {
        let all = self.programs();
        let own = all.iter().filter(|p| p.start >= self.session.main_start);
        own.map(|p| p.pid).collect()
    }

    /// Programs that the ended one has started may go on without it. Their links are served and their log is kept short until
    /// the last of them has gone.
    fn see_off(&self) {
        loop {
            self.end_idle_session();
            let next = Instant::now() + LATE_LOOK;
            while Instant::now() < next {
                if !self.output.is_in_use() {
                    return;
                }
                thread::sleep(TICK);
            }
        }
    }

    /// An idle session ends by itself. When a program has tried to start a Mac program, which the sandbox refuses, the server
    /// sometimes stays for good.
    fn end_idle_session(&self) {
        let idle = || match self.engine.session(&self.tree) {
            Ok(session) => session.is_some_and(|s| s.processes.iter().all(|p| p.system)),
            Err(e) => {
                tracing::warn!("cannot look at the bottle: {}", support::describe(&e));
                false
            }
        };
        let end = Instant::now() + IDLE_LIMIT;
        while Instant::now() < end {
            if !idle() {
                return;
            }
            thread::sleep(TICK);
        }
        // Nobody can start anything while this is held. When somebody else has the bottle, it is not idle.
        if let Ok(_lock) = self.store.lock_exclusive(self.bottle, Duration::ZERO)
            && idle()
        {
            tracing::warn!("{} is idle and does not end; stopping it", self.tree.display());
            self.stop();
        }
    }

    fn stop(&self) {
        if let Err(e) = self.engine.stop_and_confirm(&self.tree, STOP_LIMIT) {
            tracing::error!("cannot stop {}: {e}", self.tree.display());
        }
    }

    /// Has the app been told to stop the bottle since this program was asked for?
    fn is_stop_asked(&self) -> bool {
        let last = sessions::last_stop(&self.layout, self.bottle);
        last.is_some() && last != self.old_stop
    }

    fn start_failure(&self) -> Option<OcError> {
        if self.again {
            return None;
        }
        if let Some(error) = self
            .output
            .first_line()
            .and_then(|line| engine_process::read_failure(&line))
        {
            return Some(error);
        }
        // Later it is about something that the program itself wanted to start.
        let line = self.output.not_begun().filter(|_| !self.session.window_seen)?;
        Some(OcError::new(Code::NoWindow, line))
    }

    /// Opens the app when there is something to tell.
    fn tell(&self, support: &Path) {
        match (self.start_failure(), self.session.program) {
            (Some(e), Some(program)) => support::report(support, self.bottle, program, &e),
            _ if matches!(self.session.outcome, Outcome::Crashed | Outcome::NoWindow) => support::show_app(support),
            _ => {}
        }
    }

    fn session_path(&self) -> PathBuf {
        self.store
            .session_file(self.bottle, self.session.main_pid, self.session.main_start)
    }

    fn write(&self) -> Result<()> {
        self.store.save_session(self.bottle, &self.session)
    }

    fn write_or_log(&self) {
        if let Err(e) = self.write() {
            tracing::error!("cannot write the session: {e}");
        }
    }
}

fn keep(recovery: &Recovery, settings: &str) {
    if let Err(e) = recovery.keep(settings) {
        tracing::warn!("cannot note that the program works: {}", support::describe(&e));
    }
}

static TERMINATED: AtomicBool = AtomicBool::new(false);

fn is_terminated() -> bool {
    TERMINATED.load(Ordering::SeqCst)
}

/// From now on a request to end only sets the flag.
fn notice_termination() -> io::Result<()> {
    extern "C" fn note(_signal: libc::c_int) {
        TERMINATED.store(true, Ordering::SeqCst);
    }
    // SAFETY: the handler has the right type, and all it does is to store a value.
    if unsafe { libc::signal(libc::SIGTERM, note as *const () as libc::sighandler_t) } == libc::SIG_ERR {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_picture_that_changes_all_the_time_is_no_message() {
        let begun = Instant::now();
        let after = |seconds| begun + Duration::from_secs(seconds);
        let goes_on = |looks: &[(u64, u64)]| {
            let mut d = Drawing {
                begun: true,
                ..Drawing::default()
            };
            for (at, time) in looks {
                d.note(*time, after(*at));
            }
            d.goes_on_for(WORKS_AFTER_ALL, after(looks.last().unwrap().0))
        };
        assert!(goes_on(&[(0, 5), (60, 9), (120, 20)]));
        assert!(!goes_on(&[(0, 5), (60, 9), (119, 20)]));
        // It drew, and then a message came.
        assert!(!goes_on(&[(0, 5), (60, 9), (120, 9), (180, 9)]));
        assert!(!goes_on(&[(0, 5), (60, 5), (120, 9)]));
    }
}
