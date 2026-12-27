//! Small services for a program that runs already, from inside its Windows session: `oc-runner.exe` does them.

use crate::{sight, support};
use oc_bottles::{Store, safe_fs};
use oc_engine::Mach9;
use oc_model::*;
use std::{
    path::Path,
    sync::mpsc::{Receiver, channel},
    thread,
    time::{Duration, Instant},
};

const FOLDER: &str = "drive_c/opencross";
const RUNNER: &str = r"C:\opencross\oc-runner.exe";
/// Far more than it needs. A game that loads may take a while to answer.
const LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    /// Asks the program that covers the screen to go into a window.
    ToWindow,
    /// Lets go of the keys that were held when the person turned to another app.
    LetGo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Done,
    /// It stays in full screen.
    Stays,
    /// There was nothing to do, or nobody can tell.
    Nothing,
}

/// A service on its way.
pub struct Errand {
    pub service: Service,
    since: Instant,
    cancel: CancelToken,
    answer: Receiver<Answer>,
}

impl Errand {
    pub fn send(service: Service, store: &Store, layout: &Layout, bottle: BottleId, tree: u32) -> Self {
        let (sender, answer) = channel();
        let cancel = CancelToken::default();
        let (store, layout, cancelled) = (store.clone(), layout.clone(), cancel.clone());
        thread::spawn(move || {
            let answer = run(service, &store, &layout, bottle, tree, &cancelled).unwrap_or_else(|e| {
                tracing::warn!("{service:?}: {}", support::describe(&e));
                Answer::Nothing
            });
            tracing::info!("{service:?}: {answer:?}");
            // Nobody waits any more when the program has ended.
            let _ = sender.send(answer);
        });
        Self {
            service,
            since: Instant::now(),
            cancel,
            answer,
        }
    }

    /// None while it goes on.
    pub fn look(&self) -> Option<Answer> {
        if self.since.elapsed() >= LIMIT {
            self.cancel.cancel();
        }
        self.answer.try_recv().ok()
    }

    /// Ends only this, also when it has just begun. The program goes on.
    pub fn end(self, engine: &Mach9, tree: &Path) {
        self.cancel.cancel();
        // It answers once it has ended.
        let _ = self.answer.recv();
        sight::end_programs(engine, tree, RUNNER);
    }
}

fn run(
    service: Service,
    store: &Store,
    layout: &Layout,
    bottle: BottleId,
    tree: u32,
    cancel: &CancelToken,
) -> Result<Answer> {
    let folder = layout.tree(bottle, tree).join(FOLDER);
    let ask = |command: &[String]| {
        // Windows programs can write there, so it is compared with ours each time.
        safe_fs::create_dir_all(&folder)?;
        support::true_copy(&layout.runner(), &folder.join("oc-runner.exe"))?;
        sight::ask_engine(store, layout, bottle, tree, command, cancel)
    };
    let service = match service {
        Service::ToWindow => "--to-window",
        Service::LetGo => "--let-go",
    };
    let done = ask(&[RUNNER.into(), service.into()])?;
    // The codes are those of `win/runner/in-session.h`.
    Ok(match done.exit {
        0 => Answer::Done,
        3 => Answer::Stays,
        4 => Answer::Nothing,
        exit => {
            return Err(OcError::new(
                Code::Internal,
                format!("{service} ended with {exit}: {}", done.output),
            ));
        }
    })
}
