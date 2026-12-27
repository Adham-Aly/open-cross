//! Installing: every change to a bottle's Windows files goes through one transaction.
//!
//! # The transaction
//!
//! A bottle has numbered trees. `bottle.toml` names the live one. Nothing here ever changes the live tree: work happens in a
//! new tree *m*, made from the live tree *n* or, for a new bottle, from the engine's template. The one atomic write of
//! `bottle.toml` that names *m* live is the commit. Before it the person has the old state, after it the new one, and
//! there is nothing in between.
//!
//! The job file says how far the work got. Its state is written before the work of that state starts.
//!
//! | State | Work | What `recover` does when it finds this state |
//! |---|---|---|
//! | `planned` | Get and stage the source, choose the program | Undo |
//! | `copying` | New bottle: `bottle.toml` with `live_tree = 0`. Clone *n* to *m*, settings | Undo |
//! | `installing` | Run commands, or move a portable program in | Undo |
//! | `installed` | Find what appeared, add components, clean *m* | Do it again; undo when that finds nothing |
//! | `committed` | Write `bottle.toml` | *m* is live: finish. *m* is the previous tree: only forget the job. *n* is live: as `installed` |
//! | `finished` | Icons, launchers, receipts, delete older trees | Finish again |
//!
//! *Undo* means: stop every process of *m* and make sure of it, delete *m* (a new bottle goes completely, except files a
//! person may want), delete `work/<job>`, and the job file last.
//!
//! # What always holds
//!
//! 1. **`bottle.toml` decides, not the job file.** When it names *m* live the job is committed, whatever the job file says.
//!    When it cannot be read, nothing in that bottle is deleted and the job file stays.
//! 2. A tree is deleted only when `bottle.toml` does not name it live and no process of it is left.
//! 3. A new tree has a higher number than every tree and session file there is, so "is *m* live?" has one meaning as long as
//!    a job names *m*. Undo forgets the jobs of the tree it leaves, because the next one may get its number. For a newer engine
//!    a bottle goes on in a copy of its live tree. `bottle.toml` says so, and the copy counts as *m* (`installs_of`).
//! 4. Every step of `installed` and `finished` can run any number of times with the same result. What they need to know is in
//!    `work/<job>`, written before the state that needs it.
//! 5. While the app was gone, a person may have used the live tree *n*. Then *m* lacks what they saved since, so `recover`
//!    undoes the job instead of committing it.
//! 6. After the commit nothing is reported as a failure. What could not be finished is logged and tried again by the next
//!    `recover`.
//! 7. The bottle's exclusive lock is held from `planned` to the end, so no program starts in a tree that is being replaced.
//! 8. A bottle that a newer engine has used is left alone while only an earlier one is there, and so are its jobs.
//!
//! Everything in a tree is untrusted, the runner's report included: it is opened without following links and with size
//! limits, and nothing in it can lead to a change outside the bottle.
//!
//! # Where things are
//!
//! `prepare` decides what to do with the request, `arrivals` when it is about a program that is there, `transaction` goes through the states, `conclude` does the work from
//! `installed` on for both `install` and `recover`. `runner` runs one Windows command and watches it, `discovery` finds
//! programs in a tree and `merge` fits them to the ones the bottle has. `additions` puts files into a program's folder and
//! takes them out again, `runtime` adds what Microsoft offers.

mod additions;
mod arrivals;
mod command;
mod conclude;
mod context;
mod discovery;
mod driver;
mod fault;
mod folders;
mod joblog;
mod merge;
mod naming;
mod portable;
mod prepare;
mod quiet;
mod recovery;
mod report;
mod runner;
mod runtime;
mod setups;
mod space;
mod steam;
#[cfg(test)]
mod tests;
mod transaction;
mod undo;

use oc_archive::OwnProgram;
use oc_bottles::Store;
use oc_model::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub use command::{join, split};
pub use context::require_fitting;
pub use setups::listed_as;
pub use space::needed_space;
pub use steam::folder_of as steam_folder;

pub struct Services<'a> {
    pub layout: &'a Layout,
    pub store: &'a Store,
    pub engine: &'a dyn Engine,
    pub fetcher: &'a dyn Fetcher,
}
pub enum What {
    File(Box<Inspection>),
    /// A program, or a folder with one, and what it lacks: files and folders to be copied beside it, as
    /// [`oc_archive::complete`] has found them.
    Program {
        file: Box<Inspection>,
        parts: Vec<PathBuf>,
    },
    /// A Windows component, into an existing bottle.
    Runtime {
        id: String,
        by: AddedBy,
    },
    Steam {
        local: Option<PathBuf>,
    },
    /// Files for a program that is there.
    Add {
        /// Files, folders and archives, wherever they lie. What lies in the job's own work folder is moved.
        files: Vec<PathBuf>,
        program: ProgramId,
        how: How,
        by: AddedBy,
        /// Names of files that the program lacks. When there are some and none is among these files, nothing is added:
        /// `not-in-it`.
        wanted: Vec<String>,
    },
    /// What the program lacks and Microsoft has: from the installers that came with it, else downloaded. `nothing-installed`
    /// when it lacks nothing, or nothing could be had.
    Complete {
        program: ProgramId,
        by: AddedBy,
    },
    /// Installers of Microsoft's components: a folder of them, an archive, or one. Those that this program needs run; when it
    /// needs none, those that are for programs like it.
    Components {
        file: PathBuf,
        program: ProgramId,
        by: AddedBy,
    },
    /// Set-up files that the person has picked because the program does not start: Mac paths in the live tree or anywhere
    /// else. They run one after another. When some of them work, the others are in [`Installed::failed`].
    SetUp {
        files: Vec<PathBuf>,
        program: ProgramId,
    },
    /// Takes files out that were added, and gives back what they had replaced.
    TakeOut {
        additions: Vec<AdditionId>,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// Beside what the program has. Its own files are never replaced.
    Files,
    /// Another build of the program. Replaces its files, but nothing that the program or the person has changed or added.
    Build,
}
pub struct Request {
    pub job: JobId,
    pub what: What,
    /// None: a new one.
    pub bottle: Option<BottleId>,
    /// Show the installer's windows.
    pub visible: bool,
}
/// Whoever watches a job, and answers its questions. That includes the passwords of locked archives.
pub trait JobSink: Send + oc_archive::AskPassword {
    /// `detail` is a finished phrase for people, or empty.
    fn update(&self, state: JobState, fraction: Option<f64>, detail: &str);
    /// Minutes without any activity, for "Still working…". 0 means active again.
    fn quiet(&self, minutes: u32);
    /// Which program is it? Blocks until the person has chosen, or fails with `cancelled`. `choices` are never empty, in the
    /// order in which they are shown; the answer is the path of one of them, or of several.
    fn ask(&self, choices: &[OwnProgram]) -> Result<Vec<PathBuf>>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub bottle: BottleId,
    /// The main program first. None after adding a component.
    pub programs: Vec<ProgramId>,
    pub note: Option<Code>,
    /// The installer had started this program ("Launch now"): the caller opens it through its launcher.
    pub launch: Option<ProgramId>,
    /// What came into the bottle beside programs.
    pub added: Vec<AdditionId>,
    /// Windows paths of files that were there and have stayed, although there was another one to put there or to take away.
    pub kept: Vec<String>,
    /// Of several set-up files those that did not work.
    pub failed: Vec<Failed>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failed {
    /// Of the file.
    pub name: String,
    pub code: Code,
}

/// Puts a program, a component or Steam into a bottle. On failure everything is as before.
pub fn install(s: &Services<'_>, r: &Request, sink: &dyn JobSink, c: &CancelToken) -> Result<Installed> {
    transaction::install(&context::Context::new(s, sink, c, &context::Mac), r)
}

/// Why nothing of what a program was given can be added to it, so that nobody has to stop the program to hear that. Changes
/// nothing, and says nothing about an archive or a disc: those are to be opened first.
pub fn check(s: &Services<'_>, r: &Request) -> Result<()> {
    unattended(s, |cx| arrivals::check(cx, r))
}

/// Finishes or undoes every job file and deletes unknown trees. Returns the jobs it undid.
///
/// To be called before the first job of this run of the app, because everything in `work/` is taken for leftovers. A job
/// that cannot be settled now, for example because a process does not end, stays for the next time.
pub fn recover(s: &Services<'_>) -> Result<Vec<JobFile>> {
    unattended(s, recovery::recover)
}

/// For programs added with Open that turned out to install something. Adds the programs they have made shortcuts or uninstall
/// entries for, hides the portable one, and makes icons and launchers. Returns the new ones, the shown one first. `bottle-busy` while a program of the bottle runs.
pub fn adopt(s: &Services<'_>, id: BottleId) -> Result<Vec<ProgramId>> {
    unattended(s, |cx| portable::adopt(cx, id))
}

/// Back to the previous tree. The caller has stopped the bottle's programs. `setting-refused` when there is no previous tree.
pub fn undo(s: &Services<'_>, id: BottleId) -> Result<()> {
    unattended(s, |cx| undo::undo(cx, id))
}

/// The Windows paths of the files of an addition. None of it is there for a component or a build.
pub fn added_files(l: &Layout, b: &BottleFile, id: AdditionId) -> Result<Vec<String>> {
    additions::files_of(&oc_bottles::safe_fs::real_path(&l.tree(b.id, b.live_tree)), id)
}

/// Work without a job: there is nobody to tell, to ask or to cancel it.
fn unattended<T>(s: &Services<'_>, work: impl FnOnce(&context::Context<'_>) -> Result<T>) -> Result<T> {
    let never = CancelToken::default();
    work(&context::Context::new(s, &context::Nobody, &never, &context::Mac))
}
