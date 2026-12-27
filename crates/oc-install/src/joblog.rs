//! The log of a job: what was run, what it printed, how it ended. It stays when the job is undone.

use oc_model::{JobId, Layout};
use std::{
    fmt::Display,
    fs::{self, File, OpenOptions},
    io::Write,
};

/// Writing a log never makes an install fail.
pub(crate) struct JobLog(Option<File>);

impl JobLog {
    /// Goes on in the file of this job.
    pub fn open(layout: &Layout, job: JobId) -> Self {
        let path = layout.job_log(job);
        let file = fs::create_dir_all(layout.own_logs())
            .and_then(|()| OpenOptions::new().append(true).create(true).open(&path))
            .inspect_err(|e| tracing::warn!("no log at {}: {e}", path.display()))
            .ok();
        Self(file)
    }

    pub fn line(&mut self, text: impl Display) {
        if let Some(file) = &mut self.0
            && let Err(e) = writeln!(file, "{text}")
        {
            tracing::warn!("the job's log ends here: {e}");
            self.0 = None;
        }
    }

    /// Text from a program, with a title above it. Nothing when there is none.
    pub fn section(&mut self, title: &str, text: &str) {
        if !text.trim().is_empty() {
            self.line(format_args!("--- {title} ---\n{}", text.trim_end()));
        }
    }
}
