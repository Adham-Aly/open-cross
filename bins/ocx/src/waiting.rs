//! Waiting: for jobs and commands, which Ctrl-C ends, and for programs, which it leaves alone.

use crate::{Sort, Until};
use oc_app::{App, JobPhase, JobQuestion, JobView, Password, ProgramView, UiMessage};
use oc_model::*;
use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{RecvTimeoutError, channel},
    },
    thread,
    time::{Duration, Instant},
};

const PAUSE: Duration = Duration::from_millis(50);
/// The helper may have to stop an old session first.
const OPEN_LIMIT: Duration = Duration::from_secs(50);
/// A program without a window that runs for so long is there. Some never have one.
const SETTLED: Duration = Duration::from_secs(5);
/// One that dies right after its first window has not opened.
const STAYS: Duration = Duration::from_millis(2500);
/// For one step of an attempt to repair a program, which may download a component.
const REPAIR_LIMIT: Duration = Duration::from_secs(300);

/// True once this process was interrupted. To be made before the first thread, so that no other one gets the signal. A
/// second interruption ends the process at once.
pub struct Interrupted(Arc<AtomicBool>);

impl Interrupted {
    pub fn listen() -> Result<Self> {
        // SAFETY: an empty set is a valid value, and the calls only fill it in.
        let signals = unsafe {
            let mut signals: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut signals);
            libc::sigaddset(&mut signals, libc::SIGINT);
            signals
        };
        // SAFETY: `signals` is initialised, and the old mask is not wanted.
        if unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, &signals, std::ptr::null_mut()) } != 0 {
            return Err(OcError::new(Code::Internal, "cannot listen for Ctrl-C"));
        }
        let flag = Arc::new(AtomicBool::new(false));
        let seen = flag.clone();
        thread::spawn(move || {
            loop {
                let mut signal = 0;
                // SAFETY: both places are valid for the whole call.
                if unsafe { libc::sigwait(&signals, &mut signal) } == 0 && seen.swap(true, Ordering::SeqCst) {
                    std::process::exit(130);
                }
            }
        });
        Ok(Self(flag))
    }
    fn yet(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    fn check(&self) -> Result<()> {
        if self.yet() {
            return Err(OcError::new(Code::Cancelled, "interrupted"));
        }
        Ok(())
    }
}

/// What a job may ask.
#[derive(Default)]
pub struct Answers {
    /// The program that is meant, by its name or path.
    pub choose: Option<String>,
    pub sort: Option<Sort>,
    pub password: Option<String>,
}

/// Waits for the end of all jobs and returns them in this order. A question without an answer cancels its job.
pub fn jobs(app: &App, ids: &[String], answers: &Answers, interrupted: &Interrupted) -> Result<Vec<JobView>> {
    let mut cancelled = false;
    loop {
        if interrupted.yet() && !cancelled {
            cancelled = true;
            for id in ids {
                app.cancel(id)?;
            }
        }
        let all = app.library()?.jobs;
        let mine: Vec<_> = ids
            .iter()
            .filter_map(|id| all.iter().find(|j| j.id == *id).cloned())
            .collect();
        for job in &mine {
            let Some(question) = &job.question else { continue };
            // It may have been cancelled at this moment, or be about to take the answer.
            let answered = match (question, answers.sort, &answers.password) {
                (JobQuestion::Password { wrong: false, .. }, _, Some(password)) => {
                    app.answer_password(&job.id, Password::new(password.clone()))
                }
                (JobQuestion::Unclear { .. } | JobQuestion::NewProgram { .. }, Some(sort), _) => {
                    app.answer_drop(&job.id, !matches!(sort, Sort::Program))
                }
                _ => {
                    app.cancel(&job.id)?;
                    let code = match question {
                        JobQuestion::Password { .. } => Code::ArchiveLocked,
                        _ => Code::NothingInstalled,
                    };
                    return Err(OcError::new(code, format!("the job asks: {question:?}")));
                }
            };
            let _ = answered;
        }
        for job in mine.iter().filter(|j| !j.choices.is_empty()) {
            let found = answers.choose.as_deref().and_then(|name| {
                let is = |c: &&oc_app::FoundProgram| {
                    let is_named = c.name.eq_ignore_ascii_case(name) || c.path == name;
                    is_named || (name == "suggested" && c.is_best)
                };
                job.choices.iter().find(is)
            });
            if let Some(found) = found {
                // It may have been cancelled at this moment.
                let _ = app.choose_programs(&job.id, std::slice::from_ref(&found.path));
            } else {
                let names: Vec<_> = job.choices.iter().map(|c| c.name.as_str()).collect();
                let detail = format!("say --choose with one of: {}", names.join(", "));
                app.cancel(&job.id)?;
                jobs(app, std::slice::from_ref(&job.id), answers, interrupted)?;
                let rows = serde_json::to_string(&job.choices).unwrap_or_default();
                return Err(OcError::new(Code::NothingInstalled, detail).with("rows", rows));
            }
        }
        if mine.iter().all(|j| j.phase.has_ended()) {
            return Ok(mine);
        }
        thread::sleep(PAUSE);
    }
}

/// The job, or its failure as an error.
pub fn success(job: JobView) -> Result<JobView> {
    match (job.phase, &job.message) {
        (JobPhase::Done, _) => Ok(job),
        (_, Some(m)) => Err(error_of(m)),
        (_, None) => Err(OcError::new(Code::Internal, "the job ended without a word")),
    }
}

fn error_of(m: &UiMessage) -> OcError {
    OcError {
        params: m.params.clone(),
        ..OcError::new(m.code.parse().unwrap_or(Code::Internal), &m.detail)
    }
}

/// Runs a Windows command and returns what it printed.
pub fn command(app: &Arc<App>, program: &str, line: &str, interrupted: &Interrupted) -> Result<String> {
    let (tell, told) = channel();
    let (service, program, line) = (app.clone(), program.to_owned(), line.to_owned());
    // A thread nobody has to wait for: the command goes on when a program is open beside it.
    thread::spawn(move || {
        let said = service.run_command(&program, &line);
        // Before the answer, so that the end of `ocx` is the end of the service.
        drop(service);
        let _ = tell.send(said);
    });
    loop {
        match told.recv_timeout(PAUSE) {
            Ok(said) => return said,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(OcError::new(
                    Code::Internal,
                    "the command's thread ended without a word",
                ));
            }
        }
        if let Err(e) = interrupted.check() {
            app.close()?;
            return Err(e);
        }
    }
}

/// Runs `open` and waits until the program shows a window, has run for some seconds, or was brought forward. Fails when it did
/// not start, after everything was tried. One that crashes and of which nothing more is known is left to `session`.
pub fn opened(
    app: &App,
    program: &ProgramView,
    with_file: bool,
    interrupted: &Interrupted,
    open: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let sessions = || -> Result<Vec<SessionFile>> { app.sessions(&program.id) };
    let key = |s: &SessionFile| (s.main_pid, s.main_start);
    let before = sessions()?;
    let known: HashSet<_> = before.iter().map(key).collect();
    let was_open = before.iter().any(|s| s.ended.is_none()) && program.state != oc_app::RunState::Idle;
    open()?;
    let mut end = Instant::now() + OPEN_LIMIT;
    let (mut begun, mut shown): (Option<Instant>, Option<Instant>) = (None, None);
    loop {
        // Also goes on with an attempt that needs a component.
        app.refresh();
        if let Some(s) = sessions()?.into_iter().find(|s| !known.contains(&key(s))) {
            let programs = app.library()?.programs;
            let fixing = programs.iter().any(|p| p.id == program.id && p.fixing);
            if s.ended.is_some() && !fixing {
                return fail_with_problem(app, &program.id);
            }
            let since = *begun.get_or_insert_with(Instant::now);
            if s.window_seen {
                shown.get_or_insert_with(Instant::now);
            }
            if s.ended.is_none() && (since.elapsed() > SETTLED || shown.is_some_and(|w| w.elapsed() > STAYS)) {
                return Ok(());
            }
            if fixing {
                (begun, shown) = (None, None);
                end = Instant::now() + REPAIR_LIMIT;
            }
        } else {
            fail_with_problem(app, &program.id)?;
        }
        if was_open && !with_file {
            return Ok(());
        }
        if Instant::now() > end {
            return Err(OcError::new(Code::Internal, "no session appeared"));
        }
        interrupted.check()?;
        thread::sleep(PAUSE);
    }
}

/// Why the helper could not start the program, if it could not.
fn fail_with_problem(app: &App, program: &str) -> Result<()> {
    app.refresh();
    app.look_closely(program)?;
    let programs = app.library()?.programs;
    let problem = programs.into_iter().find(|p| p.id == program).and_then(|p| p.problem);
    match problem.map(|m| error_of(&m)) {
        Some(e) if !matches!(e.code, Code::Crashed | Code::NoWindow) => Err(e),
        _ => Ok(()),
    }
}

/// Waits until this holds for the newest session, and returns that.
pub fn session(
    app: &App,
    program: &str,
    until: Until,
    limit: Duration,
    interrupted: &Interrupted,
) -> Result<SessionFile> {
    let end = Instant::now() + limit;
    loop {
        if let Some(s) = app.sessions(program)?.into_iter().next() {
            let holds = match until {
                Until::Running => s.ended.is_none(),
                Until::Window => s.window_seen,
                Until::Ended => s.ended.is_some(),
            };
            if holds {
                return Ok(s);
            }
            if s.ended.is_some() {
                let code = if s.outcome == Outcome::Crashed {
                    Code::Crashed
                } else {
                    Code::NoWindow
                };
                return Err(OcError::new(code, format!("the program has ended: {:?}", s.outcome)));
            }
        }
        fail_with_problem(app, program)?;
        if Instant::now() > end {
            return Err(OcError::new(Code::Internal, format!("waited {limit:?} in vain")));
        }
        interrupted.check()?;
        thread::sleep(PAUSE);
    }
}
