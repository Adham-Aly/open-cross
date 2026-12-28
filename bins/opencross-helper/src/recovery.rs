//! What the watcher does about a program that dies at its start: it finds out why, plans something that may help, and has the
//! program opened again. Nothing of this is in `bottle.toml` before the program has run with it.

use crate::{launch, mac, support};
use oc_bottles::Store;
use oc_engine::Mach9;
use oc_model::*;
use oc_recover::{Evidence, Starts, TRIALS, with_trial};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// For macOS to start a Mac app, and for the launch in it to wait for its turn.
const CLAIM_LIMIT: Duration = Duration::from_secs(60);

/// How the program was opened, to do it once more in the same way.
#[derive(clap::Args, Clone, Debug)]
pub struct Opening {
    /// When the person asked for it, in microseconds since 1970. The same for every start that follows from that.
    #[arg(long = "opening")]
    pub asked: u64,
    #[arg(long)]
    pub launcher: Option<PathBuf>,
    #[arg(long = "file")]
    pub files: Vec<PathBuf>,
    #[arg(long)]
    pub behind: bool,
    /// The number of a game that Steam starts.
    #[arg(long)]
    pub steam_app: Option<u32>,
}

pub struct Recovery {
    pub store: Store,
    pub starts: Starts,
    pub engine: Mach9,
    pub layout: Layout,
    pub bottle: BottleId,
    pub program: ProgramId,
    pub opening: Opening,
}

/// A start that went wrong, as the watcher saw it.
pub struct Failure<'a> {
    /// The engine's and, for a game made with Unity, its own.
    pub logs: &'a [&'a Path],
    /// What the program was started with, as in `StartNotes`.
    pub settings: &'a str,
    /// It broke down. Otherwise only a cause that is found makes this a failure.
    pub certain: bool,
    /// Its exit code says that a DLL was not there.
    pub not_loaded: bool,
    /// When the watcher itself has seen what was wrong.
    pub known: Option<Cause>,
}

fn plain(cause: Cause, logs: &[&Path]) -> StartFailure {
    StartFailure {
        exception: None,
        place: None,
        cause,
        said: oc_recover::said(logs),
    }
}

struct Case {
    bottle: BottleFile,
    program: ProgramEntry,
    evidence: Evidence,
    why: StartFailure,
}

/// What a failed start leads to.
pub struct Found {
    pub failure: StartFailure,
    pub missing: Vec<String>,
    pub next: Option<Next>,
}

/// What follows at once.
#[derive(Debug)]
pub enum Next {
    Try(Trial),
    /// As the person has it: that has worked, and what was tried for the sake of something smaller does not start. Or the program
    /// hung, and another start may go better.
    Again,
}

impl Recovery {
    fn load(&self) -> Result<(BottleFile, ProgramEntry)> {
        let b = self.store.load(self.bottle)?;
        let program = b.programs.iter().find(|p| p.id == self.program).cloned();
        let gone = || OcError::new(Code::NotFound, "the program was removed");
        Ok((b, program.ok_or_else(gone)?))
    }

    /// The trial that this start belongs to.
    fn own_trial(&self, known: &StartFile) -> Option<Trial> {
        known
            .trial
            .clone()
            .filter(|t| t.opening == self.opening.asked && t.step == TrialStep::Running)
    }

    /// The program runs normally. What was tried for that is kept from now on.
    pub fn keep(&self, settings: &str) -> Result<()> {
        let (b, p) = self.load()?;
        let known = self.starts.read(&b, &p);
        if let Some(trial) = self.own_trial(&known) {
            // First the bottle: when the power fails in between, this is only done twice.
            let with = self.store.update(b.id, &mut |b| {
                *b = with_trial(b, self.program, &known);
                Ok(())
            })?;
            let graphics = |b: &BottleFile| {
                let p = b.programs.iter().find(|p| p.id == self.program);
                p.map(|p| (p.settings.graphics, p.settings.hide_direct3d12))
            };
            let changed = graphics(&b) != graphics(&with);
            self.starts.update(&with, &p, |s| {
                s.trial = None;
                s.announce = graphics(&with).filter(|_| changed).map(|(set, _)| set);
            })?;
            tracing::info!("{} runs with {}, which is kept", p.id, trial.remedy.id);
        }
        if let Err(e) = self.store.count_good_start(b.id, p.id) {
            tracing::warn!("earlier saves stay longer: {}", support::describe(&e));
        }
        self.starts.note_proven(&b, &p, settings)
    }

    /// Reads the program's files and its log. None: nothing says that this was a failure.
    fn look_into(&self, f: &Failure<'_>) -> Result<Option<Case>> {
        let (bottle, program) = self.load()?;
        let evidence = Evidence::of(&self.layout, &bottle, &program);
        let why = match &f.known {
            Some(cause) => Some(plain(cause.clone(), f.logs)),
            None => oc_recover::cause(f.logs, &evidence, f.not_loaded),
        };
        let why = match why {
            Some(why) if f.certain || why.cause != Cause::Crash => why,
            None if f.certain => plain(Cause::Crash, f.logs),
            _ => return Ok(None),
        };
        Ok(Some(Case {
            bottle,
            program,
            evidence,
            why,
        }))
    }

    /// The next change to try after a failure. `trials`: how many there were in this opening.
    fn next(&self, case: &Case, known: &StartFile, f: &Failure<'_>, trials: u32) -> Option<Remedy> {
        // Steam's programs look after themselves, and its games are not started by us.
        let may_try = trials < TRIALS
            && case.bottle.kind == BottleKind::Program
            && !known.proven.iter().any(|proven| proven == f.settings);
        may_try
            .then(|| self.may_help((&case.bottle, &case.program), known, &case.why, &case.evidence, f.logs))
            .flatten()
    }

    fn may_help(
        &self,
        (b, p): (&BottleFile, &ProgramEntry),
        known: &StartFile,
        why: &StartFailure,
        e: &Evidence,
        logs: &[&Path],
    ) -> Option<Remedy> {
        let mut known = known.clone();
        // As if it was tried already.
        if !self.engine.has_graphics(Graphics::Alternative) {
            known.no_help.push(FixId::AlternativeGraphics);
        }
        oc_recover::next(b, p, &known, why, e, logs)
    }

    /// Is the program made to draw with the graphics chip?
    pub fn uses_graphics(&self) -> bool {
        self.load()
            .is_ok_and(|(b, p)| oc_recover::uses_graphics(&self.layout, &b, &p))
    }

    /// True once for each version of the program.
    pub fn may_ask_for_picture(&self) -> Result<bool> {
        let (b, p) = self.load()?;
        self.starts
            .update(&b, &p, |s| !std::mem::replace(&mut s.asked_for_picture, true))
    }

    /// Would another start try something new?
    pub fn has_more_to_try(&self, f: &Failure<'_>) -> bool {
        let look = || {
            let Some(case) = self.look_into(f)? else {
                return Ok(false);
            };
            let mut known = self.starts.read(&case.bottle, &case.program);
            let trials = self.fail_trial(&mut known);
            Ok(self.next(&case, &known, f, trials).is_some())
        };
        look().unwrap_or_else(|e: OcError| {
            tracing::warn!("cannot tell what may help: {}", support::describe(&e));
            false
        })
    }

    /// What was tried with this start did not help. Returns how many trials there were in this opening.
    fn fail_trial(&self, known: &mut StartFile) -> u32 {
        let trial = self.own_trial(known);
        known.trial = None;
        let Some(trial) = trial else { return 0 };
        if !known.failed.contains(&trial.remedy) {
            known.failed.push(trial.remedy);
        }
        trial.number
    }

    /// Finds out why the program did not start, and plans what is tried now. None when it was no failure after all.
    pub fn after(&self, f: &Failure<'_>) -> Result<Option<Found>> {
        let Some(case) = self.look_into(f)? else {
            self.give_up();
            return Ok(None);
        };
        let (trial, again) = self.starts.update(&case.bottle, &case.program, |known| {
            let trials = self.fail_trial(known);
            let own = oc_recover::settings_digest(&case.bottle, &case.program);
            if trials > 0 && known.proven.contains(&own) {
                return (None, true);
            }
            known.trial = self.next(&case, known, f, trials).map(|remedy| Trial {
                opening: self.opening.asked,
                number: trials + 1,
                step: match remedy.id {
                    FixId::AddRuntime => TrialStep::Installing,
                    _ => TrialStep::Planned,
                },
                since: support::now_micros(),
                remedy,
                files: self.opening.files.clone(),
            });
            (known.trial.clone(), false)
        })?;
        tracing::info!("{} did not start: {:?}; next: {trial:?}", case.program.id, case.why);
        if trial.is_none() {
            self.write_rules();
        }
        Ok(Some(Found {
            missing: case.evidence.files_of_its_own(case.program.arch),
            failure: case.why,
            next: trial.map(Next::Try).or(again.then_some(Next::Again)),
        }))
    }

    /// Nobody was interrupted, so what may help is tried when the person opens the program again. `cause` is what was seen.
    /// `tried`: the change that this start was to try, which was not enough.
    pub fn wish(&self, cause: Cause, tried: Option<&Remedy>, logs: &[&Path]) -> Result<()> {
        let (b, p) = self.load()?;
        if b.kind != BottleKind::Program {
            return Ok(());
        }
        let mut evidence = Evidence::of(&self.layout, &b, &p);
        // Only a setting: a component would have to be installed first.
        evidence.components.clear();
        self.starts.update(&b, &p, |s| {
            self.fail_trial(s);
            if let Some(tried) = tried.filter(|r| !s.failed.contains(r)) {
                s.failed.push(tried.clone());
            }
            s.wish = self.may_help((&b, &p), s, &plain(cause, logs), &evidence, logs);
            tracing::info!("{} is to try {:?} the next time", p.id, s.wish);
        })?;
        self.write_rules();
        Ok(())
    }

    /// Why the program did not start the first time in this opening.
    pub fn first_failure(&self) -> Option<(StartFailure, Vec<String>)> {
        let sessions = self.store.sessions(self.bottle).ok()?;
        let of_opening = |s: &SessionFile| s.program == Some(self.program) && s.start.opening == self.opening.asked;
        let first = sessions
            .into_iter()
            .filter(|s| of_opening(s) && s.start.remedy.is_none())
            .min_by_key(|s| s.main_start)?;
        Some((first.start.failure?, first.start.missing))
    }

    /// Nothing is tried any more in this opening. The bottle is as the person left it.
    pub fn give_up(&self) {
        let end = || {
            let (b, p) = self.load()?;
            let is_ours = |t: &Trial| t.opening == self.opening.asked;
            if self.starts.read(&b, &p).trial.as_ref().is_some_and(is_ours) {
                self.starts.update(&b, &p, |s| s.trial = None)?;
                self.write_rules();
            }
            Ok(())
        };
        if let Err(e) = end() {
            tracing::warn!("cannot end what was tried: {}", support::describe(&e));
        }
    }

    fn write_rules(&self) {
        let write = || {
            launch::write_rules(
                &self.engine,
                &self.layout,
                &self.starts.effective(&self.store.load(self.bottle)?),
            )
        };
        if let Err(e) = write() {
            tracing::warn!("cannot write the rules: {}", support::describe(&e));
        }
    }

    /// Opens the program once more, as the person did, or the app when that has to install something first. The bottle has to be
    /// free by now. False when nobody has taken this over: then the person has to hear of the failure.
    pub fn go_on(&self, support: &Path, next: &Next) -> bool {
        let trial = match next {
            Next::Try(trial) if trial.step == TrialStep::Installing => {
                support::show_app(support);
                trial
            }
            Next::Try(_) | Next::Again => {
                if let Err(e) = self.open() {
                    tracing::error!("cannot open the program again: {e}");
                    self.give_up();
                    return false;
                }
                let Next::Try(trial) = next else { return true };
                trial
            }
        };
        let end = Instant::now() + CLAIM_LIMIT;
        while Instant::now() < end {
            // A stop ends it as well.
            let stored = self.starts.stored(self.bottle, self.program);
            if stored.and_then(|s| s.trial).as_ref() != Some(trial) {
                return true;
            }
            thread::sleep(Duration::from_millis(200));
        }
        tracing::error!("nobody has gone on with {trial:?}");
        self.give_up();
        false
    }

    /// A new process each time, so that it gets its Dock icon like any other.
    fn open(&self) -> std::io::Result<()> {
        let mut arguments = vec!["--asked".to_owned(), self.opening.asked.to_string()];
        for file in &self.opening.files {
            arguments.extend(["--file".into(), file.to_string_lossy().into_owned()]);
        }
        if let Some(game) = self.opening.steam_app {
            arguments.extend(["--steam-app".into(), game.to_string()]);
        }
        if self.opening.behind {
            arguments.push("--behind".into());
        }
        if let Some(app) = self.opening.launcher.as_ref().and_then(|l| l.to_str()) {
            let mut command = vec!["-n", app, "--args"];
            if self.opening.behind {
                command.insert(0, "-g");
            }
            command.extend(arguments.iter().map(String::as_str));
            return mac::open(&command);
        }
        // Somebody started the helper without a Mac app.
        Command::new(self.layout.helper())
            .args(["launch", "--bottle", &self.bottle.to_string()])
            .args(["--program", &self.program.to_string()])
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(drop)
    }
}
