use crate::*;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub trait Engine: Send + Sync {
    fn id(&self) -> &EngineId;
    /// Files present, seal intact, expected team, version command answers.
    fn check(&self) -> Result<()>;
    /// Build a clean, stopped tree at `dest`.
    fn create_template(&self, dest: &Path, progress: &dyn Progress) -> Result<()>;
    fn rules_text(&self, bottle: &BottleFile) -> Result<String>;
    /// Not every engine has the alternative graphics.
    fn has_graphics(&self, _set: Graphics) -> bool {
        true
    }
    /// Is its own Visual C++ runtime as good as Microsoft's?
    fn has_visual_cpp(&self) -> bool {
        true
    }
    fn plan_program(&self, req: &LaunchRequest<'_>) -> Result<LaunchPlan>;
    /// A Windows command line in `tree`, for installers and Wine's own tools.
    fn plan_command(
        &self,
        bottle: &BottleFile,
        tree: u32,
        command: &[String],
        read_only: &[PathBuf],
    ) -> Result<LaunchPlan>;
    /// Run a plan through the helper and wait. `cancel` ends the command, and this returns only when it has ended.
    fn run_until(&self, plan: &LaunchPlan, limit: Option<Duration>, cancel: &CancelToken) -> Result<RunOutput>;
    fn run(&self, plan: &LaunchPlan, limit: Option<Duration>) -> Result<RunOutput> {
        self.run_until(plan, limit, &CancelToken::default())
    }
    /// Write drive letters, high resolution, crash dialog and web-link settings into a tree. It must be stopped.
    fn apply_settings(&self, bottle: &BottleFile, tree: u32) -> Result<()>;
    fn session(&self, tree: &Path) -> Result<Option<Session>>;
    /// Returns Ok only when no process of the tree is left. The registry is saved, unless the server had to be killed.
    fn stop_and_confirm(&self, tree: &Path, limit: Duration) -> Result<()>;
    /// The same, for whoever needs what was written: false when the server had to be killed, so that the last changes of
    /// the registry may be missing.
    fn stop_and_save(&self, tree: &Path, limit: Duration) -> Result<bool> {
        self.stop_and_confirm(tree, limit).map(|()| true)
    }
}
pub trait Progress: Send + Sync {
    fn report(&self, step: Step, done: u64, total: Option<u64>);
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Downloading,
    Checking,
    Unpacking,
    Preparing,
    Copying,
    Installing,
    Finishing,
}
#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);
impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst)
    }
    pub fn check(&self) -> Result<()> {
        if self.0.load(Ordering::SeqCst) {
            Err(OcError::new(Code::Cancelled, "cancelled"))
        } else {
            Ok(())
        }
    }
}
/// An empty `sha256` means unknown: always fetched anew and stored under its own hash. A `size` of 0 means unknown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Download {
    pub url: String,
    pub file_name: String,
    pub sha256: String,
    pub size: u64,
}
/// Fails with `download-failed`, `hash-mismatch`, `disk-full`, `cancelled`, `not-found` or `internal`.
pub trait Fetcher: Send + Sync {
    /// Path in the archive. Returns at once when a verified copy is already there.
    fn fetch(&self, d: &Download, progress: &dyn Progress, cancel: &CancelToken) -> Result<PathBuf>;
    /// Take a file the user picked, if its hash is right.
    fn import(&self, d: &Download, file: &Path) -> Result<PathBuf>;
}
