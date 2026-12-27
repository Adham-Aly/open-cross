//! What follows when a program does not start. Its watcher finds out why and tries settings by itself, also without this app.
//! The app installs the component that it asks for, and ends what nobody goes on with.

use crate::{
    App, Core,
    disk::micros_now,
    failure::Logged,
    jobs::{Again, Order},
    views::path_text,
};
use oc_model::*;
use oc_recover::Starts;
use std::sync::Arc;

/// For the next step of an attempt to begin: macOS starts a Mac app, or this app begins its job.
const NEXT_STEP_US: u64 = 90 * 1_000_000;

/// Is somebody about to go on with it? `runs`: a start of the program that belongs to it has not ended.
pub(crate) fn is_alive(trial: &Trial, runs: bool) -> bool {
    runs || micros_now().saturating_sub(trial.since) < NEXT_STEP_US
}

/// Something that is being tried, and whether anybody still works on it.
pub(crate) struct Attempt {
    pub bottle: BottleId,
    pub program: ProgramId,
    pub trial: Trial,
    pub alive: bool,
}

impl App {
    /// The person has read `news`.
    pub fn seen_news(&self, program: &str) -> Result<()> {
        let core = &self.core;
        core.with(program, |b, p| {
            core.starts().update(b, p, |s| s.announce = None)?;
            core.reread(b.id);
            Ok(())
        })
    }
}

impl Core {
    pub fn starts(&self) -> Starts {
        Starts::new((*self.layout()).clone())
    }

    /// Goes on with what watchers have left to this app. To be called now and then.
    pub fn follow_attempts(self: &Arc<Self>) {
        for a in self.attempts() {
            if self.jobs.repairs(a.program) {
                continue;
            }
            let wants_job = a.trial.step == TrialStep::Installing && a.alive;
            let done = match (wants_job, a.trial.remedy.runtime.clone()) {
                (true, Some(component)) => self.install_for(&a, component),
                _ if a.alive => Ok(()),
                _ => self.end_attempts(a.bottle, Some(a.program)),
            };
            done.logged("go on with a program that did not start");
        }
    }

    fn install_for(self: &Arc<Self>, a: &Attempt, component: String) -> Result<()> {
        let _change = self.changes.begin()?;
        // The watcher waits for a sign that somebody does it.
        if !self.move_on(a.bottle, a.program, a.trial.opening, TrialStep::Installing)? {
            return Ok(());
        }
        let order = Order::Component {
            bottle: a.bottle,
            program: a.program,
            component,
            local: None,
            opening: Some(a.trial.opening),
        };
        self.start_job(order, Again::default()).map(drop)
    }

    /// Notes the step of an attempt. False when it is over, because the person has stopped it or did something else.
    fn move_on(&self, bottle: BottleId, program: ProgramId, opening: u64, step: TrialStep) -> Result<bool> {
        let (b, at) = self.store.find(program)?;
        debug_assert_eq!(b.id, bottle);
        self.starts().update(&b, &b.programs[at], |s| match &mut s.trial {
            Some(t) if t.opening == opening => {
                (t.step, t.since) = (step, micros_now());
                true
            }
            _ => false,
        })
    }

    /// The component that a program lacked is there: it is opened, as the person had asked for. One that the person has stopped
    /// meanwhile stays closed.
    pub fn open_repaired(&self, bottle: BottleId, program: ProgramId, opening: u64) -> Result<()> {
        if opening == 0 {
            let (b, at) = self.store.find(program)?;
            return self.open(&b, &b.programs[at], micros_now(), &[]);
        }
        if !self.move_on(bottle, program, opening, TrialStep::Planned)? {
            return Ok(());
        }
        let (b, at) = self.store.find(program)?;
        let trial = self.starts().stored(bottle, program).and_then(|s| s.trial);
        let files = trial.map(|t| t.files).unwrap_or_default();
        let files: Vec<String> = files.iter().flat_map(|f| ["--file".to_owned(), path_text(f)]).collect();
        self.open(&b, &b.programs[at], opening, &files).inspect_err(|_| {
            self.end_attempts(bottle, Some(program)).logged("end an attempt");
        })
    }

    /// The person has chosen the graphics: what was learnt before is about something else now.
    pub fn forget_attempts(&self, program: &str) -> Result<()> {
        self.with(program, |b, p| {
            self.starts().update(b, p, |s| {
                s.failed.clear();
                s.declined.clear();
                s.no_help.clear();
                (s.announce, s.trial, s.wish) = (None, None, None);
            })?;
            self.write_rules(b.id)
        })
    }

    /// Its component could not be had. The job says why and can be tried again, and the start that has led to it counts as a
    /// failed one again, unless the person has cancelled this.
    pub fn give_up_repair(&self, job: JobId, why: &OcError) {
        let Some((bottle, program)) = self.jobs.repair(job) else {
            return;
        };
        let opening = self
            .starts()
            .stored(bottle, program)
            .and_then(|s| s.trial)
            .map(|t| t.opening);
        self.end_attempts(bottle, Some(program)).logged("end an attempt");
        if let Some(opening) = opening.filter(|_| why.code != Code::Cancelled) {
            self.tell_failure(bottle, program, opening, why)
                .logged("tell of a failed start");
        }
    }

    fn tell_failure(&self, bottle: BottleId, program: ProgramId, opening: u64, why: &OcError) -> Result<()> {
        let mut sessions = self.store.sessions(bottle)?;
        sessions.retain(|s| s.program == Some(program));
        let last = sessions.into_iter().max_by_key(|s| s.main_start);
        if let Some(mut last) = last.filter(|s| s.start.opening == opening && s.acknowledged) {
            last.acknowledged = false;
            last.start.not_added = Some(NotAdded {
                code: why.code,
                params: why.params.clone(),
            });
            self.store.save_session(bottle, &last)?;
            self.reread(bottle);
        }
        Ok(())
    }

    /// Nothing more is tried for this program, or for any of the bottle. The settings are those of the person again.
    pub fn end_attempts(&self, bottle: BottleId, only: Option<ProgramId>) -> Result<()> {
        let b = self.store.load(bottle)?;
        let starts = self.starts();
        let mut ended = false;
        for p in b.programs.iter().filter(|p| only.is_none_or(|only| only == p.id)) {
            if starts.stored(b.id, p.id).is_some_and(|s| s.trial.is_some()) {
                starts.update(&b, p, |s| s.trial = None)?;
                ended = true;
            }
        }
        if ended {
            self.write_rules(bottle)?;
            self.reread(bottle);
        }
        Ok(())
    }
}
