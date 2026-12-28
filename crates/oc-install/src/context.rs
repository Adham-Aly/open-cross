//! What every step of a job needs, and the few things of the Mac that tests replace.

use crate::{JobSink, Services, fault};
use oc_bottles::{Store, safe_fs::real_path};
use oc_model::*;
use oc_proc::Usage;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// How long the engine gets to end a session by itself before its processes are killed.
const STOP_LIMIT: Duration = Duration::from_secs(15);
/// The same when a new tree would be lost otherwise. A busy Mac needs longer than a person wants to wait for Stop.
const SAVE_LIMIT: Duration = Duration::from_secs(60);

pub(crate) struct Context<'a> {
    /// With real roots: links further up are the person's own, and our careful file functions accept none.
    pub layout: Layout,
    pub store: &'a Store,
    pub engine: &'a dyn Engine,
    pub fetcher: &'a dyn Fetcher,
    pub sink: &'a dyn JobSink,
    pub cancel: &'a CancelToken,
    pub host: &'a dyn Host,
}

impl<'a> Context<'a> {
    pub fn new(s: &Services<'a>, sink: &'a dyn JobSink, cancel: &'a CancelToken, host: &'a dyn Host) -> Self {
        let layout = Layout {
            support: real_path(&s.layout.support),
            files: real_path(&s.layout.files),
            launchers: real_path(&s.layout.launchers),
            steam: real_path(&s.layout.steam),
            home: s.layout.home.clone(),
        };
        Self {
            layout,
            store: s.store,
            engine: s.engine,
            fetcher: s.fetcher,
            sink,
            cancel,
            host,
        }
    }

    pub fn tree(&self, job: &JobFile) -> PathBuf {
        self.layout.tree(job.bottle, job.to_tree)
    }

    /// Returns only when no process of the tree is left. Fine when there is no such tree.
    pub fn stop(&self, tree: &Path) -> Result<()> {
        match oc_bottles::safe_fs::metadata(tree)? {
            Some(_) => self.engine.stop_and_confirm(tree, STOP_LIMIT),
            None => Ok(()),
        }
    }

    /// The same for a tree that is to be kept. Fails when what the installer wrote to the registry may be missing in it. `mark`
    /// is the last that `oc-runner.exe` has left there: how the server ended does not matter when the files hold it.
    pub fn stop_saved(&self, tree: &Path, mark: Option<&str>) -> Result<()> {
        let went = self.engine.stop_and_save(tree, SAVE_LIMIT)?;
        let is_saved = match mark {
            Some(mark) => oc_engine::has_saved(tree, mark)?,
            None => went,
        };
        if is_saved {
            return Ok(());
        }
        let detail = match went {
            true => "the engine's server ended without saving the registry",
            false => "the engine had to be killed before it saved the registry",
        };
        Err(OcError::new(Code::InstallNotSaved, detail))
    }
    /// The same for the live tree before anything is copied out of it.
    pub fn stop_live(&self, b: &BottleFile) -> Result<()> {
        let tree = self.layout.tree(b.id, b.live_tree);
        match oc_bottles::safe_fs::metadata(&tree)? {
            Some(_) => self.engine.stop_and_save(&tree, SAVE_LIMIT),
            None => Ok(true),
        }
        .and_then(|went| match went {
            true => Ok(()),
            false => Err(OcError::new(
                Code::SettingsNotSaved,
                "the engine had to be killed before it saved the registry",
            )),
        })
        .map_err(|e| e.with("name", &b.name))
    }

    /// The bottle, for a change to its trees. The caller holds its lock. Earlier saves that were just being brought back come first:
    /// after the change nobody could tell any more what was meant to be the live tree.
    pub fn sound_bottle(&self, id: BottleId) -> Result<BottleFile> {
        self.require_fitting(&self.store.load(id)?)?;
        self.store.settle_earlier_saves(id)?;
        self.store.load(id)
    }

    pub fn require_fitting(&self, b: &BottleFile) -> Result<()> {
        require_fitting(self.engine.id(), b)
    }
    /// The same, when there is such a bottle at all.
    pub fn is_for_another_engine(&self, id: BottleId) -> bool {
        self.store.load(id).is_ok_and(|b| self.require_fitting(&b).is_err())
    }

    pub fn write_rules(&self, b: &BottleFile) -> Result<()> {
        fault::point()?;
        oc_bottles::files::write_text(&self.layout.rules(b.id), &self.engine.rules_text(b)?)
    }
}

/// Nothing may write to a bottle whose engine this Mac does not run, or that has been used with a newer engine than the one
/// at hand: that would damage its Windows.
pub fn require_fitting(engine: &EngineId, b: &BottleFile) -> Result<()> {
    let detail = || format!("{} was used with {}, and here is {}", b.id, b.engine.0, engine.0);
    if !oc_engine::runs_here(&b.engine) {
        return Err(OcError::new(Code::FromNewer, detail()));
    }
    if oc_engine::is_newer(&b.engine, engine) {
        // The app gets it again by itself.
        return Err(OcError::new(Code::EngineMissing, detail()).with("newer", "yes"));
    }
    Ok(())
}

pub(crate) trait Host: Sync {
    /// Time that never goes back.
    fn now(&self) -> Duration;
    fn sleep(&self, time: Duration);
    fn usage(&self, pids: &[i32]) -> Usage;
    fn build_launcher(&self, l: &Layout, b: &BottleFile, p: &ProgramEntry) -> Result<()>;
    fn remove_launcher(&self, l: &Layout, p: ProgramId) -> Result<()>;
}

pub(crate) struct Mac;
impl Host for Mac {
    fn now(&self) -> Duration {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        START.get_or_init(Instant::now).elapsed()
    }
    fn sleep(&self, time: Duration) {
        std::thread::sleep(time);
    }
    fn usage(&self, pids: &[i32]) -> Usage {
        oc_proc::usage(pids)
    }
    fn build_launcher(&self, l: &Layout, b: &BottleFile, p: &ProgramEntry) -> Result<()> {
        oc_launchers::build(l, b, p).map(drop)
    }
    fn remove_launcher(&self, l: &Layout, p: ProgramId) -> Result<()> {
        oc_launchers::remove(l, p)
    }
}

/// There is nobody to tell or to ask, as during recovery.
pub(crate) struct Nobody;
impl oc_archive::AskPassword for Nobody {
    fn password(&self, archive: &str, _: bool) -> Result<oc_archive::Password> {
        Err(OcError::new(Code::ArchiveLocked, format!("{archive} needs a password")))
    }
}
impl JobSink for Nobody {
    fn update(&self, _: JobState, _: Option<f64>, _: &str) {}
    fn quiet(&self, _: u32) {}
    /// The one that would be suggested. It can be changed later, and a whole install is not lost.
    fn ask(&self, choices: &[oc_archive::OwnProgram]) -> Result<Vec<PathBuf>> {
        let best = choices.iter().find(|c| c.is_best).map(|c| vec![c.path.clone()]);
        best.ok_or_else(|| OcError::new(Code::Cancelled, "nobody is there to choose"))
    }
}

/// Passes the progress of a part on, in words for people.
pub(crate) struct Report<'a> {
    pub sink: &'a dyn JobSink,
    pub state: JobState,
    /// Used instead of the name of the step.
    pub words: Option<String>,
}
impl Progress for Report<'_> {
    fn report(&self, step: Step, done: u64, total: Option<u64>) {
        let words = match step {
            Step::Downloading => "Downloading",
            Step::Checking => "Checking",
            Step::Unpacking => "Unpacking",
            Step::Preparing => "Preparing",
            Step::Copying => "Copying",
            Step::Installing => "Installing",
            Step::Finishing => "Finishing",
        };
        let fraction = total.filter(|t| *t > 0).map(|t| (done as f64 / t as f64).min(1.0));
        self.sink
            .update(self.state, fraction, self.words.as_deref().unwrap_or(words));
    }
}

/// Seconds since 1970.
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// A failed operation on one of our own files.
pub(crate) fn io_error(doing: &str, path: &Path, e: std::io::Error) -> OcError {
    use std::io::ErrorKind::{NotFound, QuotaExceeded, StorageFull};
    let code = match e.kind() {
        StorageFull | QuotaExceeded => Code::DiskFull,
        NotFound => Code::NotFound,
        _ => Code::Internal,
    };
    OcError::new(code, format!("could not {doing} {}: {e}", path.display())).caused_by(e)
}
