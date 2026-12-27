use crate::{BottleFile, ProgramEntry};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

/// Set in the environment, it takes the internet away from everything we start, so that tests can show what works without.
/// It can only forbid.
pub const OFFLINE: &str = "OPENCROSS_OFFLINE";

/// For the environment of a process that is started without ours.
pub fn offline() -> Option<(&'static str, &'static str)> {
    std::env::var_os(OFFLINE).map(|_| (OFFLINE, "1"))
}

/// The same for `/usr/bin/open`: apps get no environment from whoever opens them.
pub fn offline_to_open() -> Vec<String> {
    let flags = offline().map(|(name, value)| ["--env".to_owned(), format!("{name}={value}")]);
    flags.into_iter().flatten().collect()
}

/// Everything needed to start one engine process. Pure data; serialised to JSON for `opencross-helper run`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchPlan {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The complete environment. Nothing is inherited.
    pub env: BTreeMap<String, String>,
    pub cwd: PathBuf,
    pub sandbox: SandboxSpec,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxSpec {
    pub engine: PathBuf,
    pub tree: PathBuf,
    pub rules: PathBuf,
    pub helper: PathBuf,
    pub requests: PathBuf,
    pub read_only: Vec<PathBuf>,
    pub read_write: Vec<PathBuf>,
    /// The Mac app this process was started from. macOS needs to read its attributes to name the program and bring it forward.
    pub launcher: Option<PathBuf>,
    /// The folder from which macOS takes the names of the bottle's programs for the menu bar. The whole session needs all of it,
    /// also for programs that join later: the engine's server opens their files.
    pub faces: Option<PathBuf>,
    /// The engine's loader, or a link to it, inside `faces`: what starts the programs that this one starts.
    pub loader: Option<PathBuf>,
}
#[derive(Clone, Debug)]
pub struct LaunchRequest<'a> {
    pub bottle: &'a BottleFile,
    pub program: &'a ProgramEntry,
    /// Windows paths or `-applaunch`, `<id>`; already checked.
    pub extra_args: Vec<String>,
    /// Set only when this process becomes the engine and no session runs yet.
    pub linger_pid: Option<u32>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub server_pid: i32,
    pub processes: Vec<EngineProcess>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineProcess {
    pub pid: i32,
    pub start: u64,
    /// `C:\…\name.exe`, or `wineserver`.
    pub image: String,
    /// services.exe, explorer.exe /desktop and the like.
    pub system: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOutput {
    /// Low 8 bits only.
    pub exit: i32,
    pub output: String,
}
