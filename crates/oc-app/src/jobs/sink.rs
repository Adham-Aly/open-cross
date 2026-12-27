//! How the parts that do the work report, translated to what the interface shows of a job.

use super::{Answer, CLOSED, Job};
use crate::{
    Core, amount,
    failure::{Logged, refused},
    main_file,
    views::{JobPhase, JobQuestion},
};
use oc_archive::{AskPassword, Password};
use oc_install::JobSink;
use oc_model::*;
use std::path::{Path, PathBuf};

/// One running job.
pub(super) struct Report<'a> {
    pub core: &'a Core,
    pub id: JobId,
    pub cancel: CancelToken,
    /// Where its pictures are.
    pub pictures: JobId,
}

impl Report<'_> {
    /// None when the job is gone, which it never is while it runs.
    pub fn change<T>(&self, change: impl FnOnce(&mut Job) -> T) -> Option<T> {
        let done = self.core.jobs.change(self.id, change).ok();
        self.core.bell.job(self.id);
        done
    }
    pub fn show(&self, phase: JobPhase, fraction: Option<f64>, detail: &str) {
        self.change(|j| {
            j.view.phase = phase;
            j.view.fraction = fraction;
            // Until everything is put back, that it is being cancelled is what counts.
            if j.cancel.check().is_ok() {
                j.view.detail = detail.into();
            }
        });
    }
}

impl JobSink for Report<'_> {
    fn update(&self, state: JobState, fraction: Option<f64>, detail: &str) {
        let phase = match state {
            JobState::Planned | JobState::Copying => JobPhase::Preparing,
            JobState::Installing => JobPhase::Installing,
            JobState::Installed | JobState::Committed | JobState::Finished => JobPhase::Finishing,
        };
        if state == JobState::Copying {
            self.note_new_bottle();
        }
        self.show(phase, fraction, detail);
        let in_time = state <= JobState::Installing;
        self.change(|j| j.view.can_cancel = in_time && j.cancel.check().is_ok());
    }

    fn quiet(&self, minutes: u32) {
        self.change(|j| j.view.quiet_minutes = minutes);
    }

    fn ask(&self, choices: &[oc_archive::OwnProgram]) -> Result<Vec<PathBuf>> {
        let shown = main_file::rows(choices, &self.core.layout().work(self.pictures));
        let files = choices.iter().map(|c| c.path.clone()).collect();
        let answer = self.wait_for_answer(|j| (j.asked, j.view.choices) = (files, shown))?;
        match answer {
            Answer::Programs(chosen) => Ok(chosen),
            _ => Err(refused(CLOSED)),
        }
    }
}

impl Report<'_> {
    /// `ask` puts the question into the view.
    pub fn wait_for_answer(&self, ask: impl FnOnce(&mut Job)) -> Result<Answer> {
        let could_cancel = self.change(|j| {
            j.answer = None;
            ask(j);
            std::mem::replace(&mut j.view.can_cancel, j.cancel.check().is_ok())
        });
        drop(self.core.jobs.0.wait_while(|list| {
            let job = list.iter().find(|j| j.id == self.id);
            job.is_some_and(|j| j.answer.is_none() && j.cancel.check().is_ok())
        }));
        let answer = self.change(|j| {
            j.asked.clear();
            j.view.choices.clear();
            j.view.question = None;
            // It is too late again when everything else was done before the question.
            j.view.can_cancel &= could_cancel == Some(true);
            j.answer.take()
        });
        self.cancel.check()?;
        answer
            .flatten()
            .ok_or_else(|| OcError::new(Code::Cancelled, "nothing was chosen"))
    }
}

impl AskPassword for Report<'_> {
    /// The answer goes straight to whoever opens the archive, and is written nowhere.
    fn password(&self, archive: &str, again: bool) -> Result<Password> {
        let question = JobQuestion::Password {
            archive: archive.into(),
            wrong: again,
        };
        match self.wait_for_answer(|j| j.view.question = Some(question))? {
            Answer::Password(password) => Ok(password),
            _ => Err(refused(CLOSED)),
        }
    }
}

impl Report<'_> {
    /// From here on the bottle is on the disk, and from the commit on it looks like any other.
    fn note_new_bottle(&self) {
        let file = self.core.layout().job_file(self.id);
        let job = oc_bottles::files::read::<JobFile>(&file).logged("read a job");
        self.change(|j| j.makes = job.filter(|f| f.new_bottle).map(|f| f.bottle));
    }
}

/// For the set-up of the engine.
impl Progress for Report<'_> {
    fn report(&self, step: Step, done: u64, total: Option<u64>) {
        let fraction = total.filter(|t| *t > 0).map(|t| (done as f64 / t as f64).min(1.0));
        let (phase, detail) = match step {
            Step::Downloading => (JobPhase::Downloading, amount::progress(done, total)),
            Step::Checking => (JobPhase::Preparing, "Checking".into()),
            Step::Unpacking => (JobPhase::Preparing, "Unpacking".into()),
            Step::Preparing | Step::Copying | Step::Installing => (JobPhase::Preparing, "Preparing".into()),
            Step::Finishing => (JobPhase::Finishing, "Finishing".into()),
        };
        self.show(phase, fraction, &detail);
    }
}

/// Shows downloads of an install as such. Whoever asked for one hears nothing of its progress, or both would be shown.
pub(super) struct Fetching<'a> {
    pub inner: &'a dyn Fetcher,
    pub report: &'a Report<'a>,
}
impl Fetcher for Fetching<'_> {
    fn fetch(&self, d: &Download, _: &dyn Progress, cancel: &CancelToken) -> Result<PathBuf> {
        let before = self.report.change(|j| j.view.phase);
        let done = self.inner.fetch(d, self.report, cancel);
        self.report.show(before.unwrap_or(JobPhase::Preparing), None, "");
        done
    }
    fn import(&self, d: &Download, file: &Path) -> Result<PathBuf> {
        self.inner.import(d, file)
    }
}
