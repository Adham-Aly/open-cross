//! Tells the interface what changed, from a thread of its own.
//!
//! Whoever changes something only leaves a note here. So nobody holds a lock while the interface is told, the interface
//! may call back in, and many changes of one job in a short time become one event with the latest state.

use crate::{
    sync::Watched,
    views::{Event, Events, JobView, UiMessage},
};
use oc_model::JobId;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    time::Duration,
};

/// The shortest time between two rounds of events.
const PAUSE: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(crate) struct Bell(Watched<Notes>);
#[derive(Default)]
struct Notes {
    library: bool,
    /// In the order they changed first.
    jobs: Vec<JobId>,
    problems: Vec<(String, UiMessage)>,
    closed: bool,
}
impl Notes {
    fn is_empty(&self) -> bool {
        !self.library && self.jobs.is_empty() && self.problems.is_empty() && !self.closed
    }
}

impl Bell {
    pub fn library(&self) {
        self.0.change(|n| n.library = true);
    }
    pub fn job(&self, id: JobId) {
        self.0.change(|n| {
            if !n.jobs.contains(&id) {
                n.jobs.push(id);
            }
        });
    }
    pub fn problem(&self, program: String, message: UiMessage) {
        self.0.change(|n| n.problems.push((program, message)));
    }
    /// Notes left until now are still told.
    pub fn close(&self) {
        self.0.change(|n| n.closed = true);
    }

    /// Runs until `close`. `view` gives a job's present state, or None when it is gone.
    pub fn ring(&self, events: &dyn Events, view: &dyn Fn(JobId) -> Option<JobView>) {
        let tell = |event| {
            // A fault in the interface's own code must not end the thread that tells it everything.
            if catch_unwind(AssertUnwindSafe(|| events.event(event))).is_err() {
                tracing::error!("the receiver of an event failed");
            }
        };
        loop {
            let now = {
                let mut notes = self.0.wait_while(|n| n.is_empty());
                let closed = notes.closed;
                std::mem::replace(
                    &mut *notes,
                    Notes {
                        closed,
                        ..Notes::default()
                    },
                )
            };
            // The library first: a job that is done names programs in it.
            if now.library {
                tell(Event::LibraryChanged);
            }
            for job in now.jobs.into_iter().filter_map(view) {
                tell(Event::Job(Box::new(job)));
            }
            for (program, message) in now.problems {
                tell(Event::Problem {
                    program,
                    message: Box::new(message),
                });
            }
            if now.closed {
                return;
            }
            std::thread::sleep(PAUSE);
        }
    }
}
