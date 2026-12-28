//! The Mach9 engine. The only crate that knows Wine's variables, paths and rules.

mod check;
mod language;
mod links;
pub mod output;
pub mod paths;
mod plan;
mod registry;
mod releases;
mod rules;
mod run;
mod session;
pub mod setup;
mod template;
pub mod visual_cpp;
mod window;

pub use registry::has_saved;
pub use releases::{
    IDENTITY, Release, engine_id, has_alternative_graphics, has_visual_cpp, is_newer, is_newest_of_its_macos, release,
    releases, runs_here,
};
pub use rules::env_name_allowed;
pub use window::{game_engine, has_window_option, window_options};

use oc_model::*;
use oc_steam::Game;
use std::{
    cell::LazyCell,
    collections::HashMap,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, SystemTime},
};

/// How long an ordinary stop may take. It takes a moment, but the Mac can be very busy.
const STOP_LIMIT: Duration = Duration::from_secs(20);
/// And one after which the registry is to be kept.
const SAVE_LIMIT: Duration = Duration::from_secs(60);

/// Where Wine keeps the sockets and locks of its servers: `/private/tmp/.wine-<uid>`.
pub fn server_base() -> PathBuf {
    format!("/private/tmp/.wine-{}", rustix::process::getuid().as_raw()).into()
}

pub struct Mach9 {
    layout: Layout,
    id: EngineId,
    release: &'static Release,
    server_base: PathBuf,
    /// The folder that holds `wine/`.
    folder: PathBuf,
    /// False for an engine given by a test.
    official: bool,
    arithmetic: Mutex<HashMap<PathBuf, Arithmetic>>,
}

/// What a program's file said. The rules are written often, and the file can be large.
struct Arithmetic {
    size: u64,
    changed: Option<SystemTime>,
    exact: bool,
}

impl Mach9 {
    /// `server_base` is [`server_base()`], except in tests.
    pub fn new(layout: Layout, id: EngineId, server_base: PathBuf) -> Self {
        let folder = layout.engine(&id);
        Self::at(layout, id, server_base, &folder, true)
    }

    /// For tests: an engine at `folder`, which holds `wine/`. Its signature is not checked, and a template is made without
    /// the Gecko packages when they are not in the archive. Everything else is the same.
    pub fn with_engine(layout: Layout, id: EngineId, server_base: PathBuf, folder: PathBuf) -> Self {
        Self::at(layout, id, server_base, &folder, false)
    }

    fn at(layout: Layout, id: EngineId, server_base: PathBuf, folder: &Path, official: bool) -> Self {
        Self {
            layout: paths::real_layout(&layout),
            // The tests' stand-in, and an engine of a later app, which `runs_here` keeps from being started.
            release: release(&id).unwrap_or(&releases()[0]),
            id,
            server_base,
            folder: oc_bottles::safe_fs::real_path(folder),
            official,
            arithmetic: Mutex::default(),
        }
    }

    fn wine_folder(&self) -> PathBuf {
        self.folder.join("wine")
    }
    /// This is a link into the engine's app. macOS looks for that app around the path a process was started with, and a loader
    /// that does not say itself which app it is needs to be found there.
    fn wine(&self) -> PathBuf {
        let link = self.folder.join("wine/bin/wine");
        match self.release.loader_is_app() {
            true => link,
            false => link.canonicalize().unwrap_or(link),
        }
    }
    fn wineserver(&self) -> PathBuf {
        self.folder.join("wine/bin/wineserver")
    }

    /// What has to lie as `Info.plist` beside the link that a program starts through, where the engine needs that.
    pub fn info_plist(&self) -> Option<PathBuf> {
        let app = self.wine_folder().join(&self.release.signed);
        (!self.release.loader_is_app()).then(|| app.join("Contents/Info.plist"))
    }

    /// Does the first process of a program stay until the last one that it started has ended?
    pub fn lingers(&self) -> bool {
        self.release.lingers
    }

    /// A program that cannot be read, or is not there, keeps the engine's fast arithmetic.
    fn needs_exact(&self, bottle: &BottleFile, windows: &str) -> bool {
        let found = paths::to_mac(bottle, &self.layout, bottle.live_tree, windows)
            .and_then(|file| Some((std::fs::symlink_metadata(&file).ok()?, file)));
        let Some((meta, file)) = found else {
            return false;
        };
        let (size, changed) = (meta.len(), meta.modified().ok());
        let mut known = self.arithmetic.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(said) = known.get(&file).filter(|k| (k.size, k.changed) == (size, changed)) {
            return said.exact;
        }
        let exact = oc_inspect::needs_exact_arithmetic(&file).unwrap_or_else(|e| {
            tracing::info!(%windows, "cannot tell what arithmetic it needs: {e}");
            false
        });
        known.insert(file, Arithmetic { size, changed, exact });
        exact
    }

    fn require_files(&self) -> Result<()> {
        for file in [self.wine(), self.wineserver()] {
            if !file.is_file() {
                return Err(OcError::new(
                    Code::EngineMissing,
                    format!("{} is missing", file.display()),
                ));
            }
        }
        Ok(())
    }
}

/// The programs of a bottle as they lie on the disk.
struct Files<'a> {
    engine: &'a Mach9,
    bottle: &'a BottleFile,
    /// Read when a rule first asks for them.
    steam: LazyCell<Vec<Game>, Box<dyn Fn() -> Vec<Game> + 'a>>,
}
impl<'a> Files<'a> {
    fn of(engine: &'a Mach9, bottle: &'a BottleFile) -> Self {
        let read = || {
            let place = |windows| paths::to_mac(bottle, &engine.layout, bottle.live_tree, windows);
            let steam = plan::steam(bottle).and_then(|(_, path)| Some(place(path)?.parent()?.to_owned()));
            let library = oc_steam::library(&engine.layout.steam, steam.as_deref(), place(r"C:\").as_deref());
            library.map(|l| l.games).unwrap_or_else(|e| {
                tracing::info!("cannot tell what Steam's games need: {e}");
                Vec::new()
            })
        };
        let steam = LazyCell::new(Box::new(read) as Box<dyn Fn() -> _>);
        Self { engine, bottle, steam }
    }
}
impl rules::Evidence for Files<'_> {
    fn has_afp(&self) -> bool {
        oc_proc::mac::has_afp()
    }
    fn needs_exact(&self, path: &str) -> bool {
        self.engine.needs_exact(self.bottle, path)
    }
    fn uses_rgss3(&self, target: &Target) -> bool {
        match target {
            Target::Windows { path } => {
                let file = paths::to_mac(self.bottle, &self.engine.layout, self.bottle.live_tree, path);
                file.is_some_and(|file| oc_inspect::uses_rgss3(&file))
            }
            Target::SteamGame { app_id } => {
                let mut games = self.steam.iter().filter(|g| g.app_id == *app_id && g.installed);
                games.any(|g| oc_inspect::holds_rgss3(&g.folder))
            }
        }
    }
    fn wants_microsofts_runtime(&self) -> bool {
        let (b, l) = (self.bottle, &self.engine.layout);
        let is_dotnet = |p: &ProgramEntry| match &p.target {
            Target::Windows { path } => {
                paths::to_mac(b, l, b.live_tree, path).is_some_and(|file| visual_cpp::is_dotnet(&file))
            }
            Target::SteamGame { .. } => false,
        };
        visual_cpp::microsofts_share(&l.tree(b.id, b.live_tree)) == visual_cpp::Share::All
            && !b.programs.iter().any(is_dotnet)
    }
}

impl Engine for Mach9 {
    fn id(&self) -> &EngineId {
        &self.id
    }
    fn check(&self) -> Result<()> {
        self.check_engine()
    }
    fn create_template(&self, dest: &Path, progress: &dyn Progress) -> Result<()> {
        self.build_template(dest, progress, &CancelToken::default())
    }
    fn rules_text(&self, bottle: &BottleFile) -> Result<String> {
        rules::text(bottle, self.release, &Files::of(self, bottle))
    }
    fn has_graphics(&self, set: Graphics) -> bool {
        set != Graphics::Alternative || self.release.mullion
    }
    fn has_visual_cpp(&self) -> bool {
        self.release.visual_cpp
    }
    fn plan_program(&self, req: &LaunchRequest<'_>) -> Result<LaunchPlan> {
        self.program_plan(req)
    }
    fn plan_command(
        &self,
        bottle: &BottleFile,
        tree: u32,
        command: &[String],
        read_only: &[PathBuf],
    ) -> Result<LaunchPlan> {
        self.command_plan(bottle, tree, command, read_only)
    }
    fn run_until(&self, plan: &LaunchPlan, limit: Option<Duration>, c: &CancelToken) -> Result<RunOutput> {
        self.run_plan(plan, limit, c)
    }
    fn apply_settings(&self, bottle: &BottleFile, tree: u32) -> Result<()> {
        self.settle(bottle, tree)
    }
    fn session(&self, tree: &Path) -> Result<Option<Session>> {
        self.find_session(tree)
    }
    fn stop_and_confirm(&self, tree: &Path, limit: Duration) -> Result<()> {
        self.stop(tree, limit).map(drop)
    }
    fn stop_and_save(&self, tree: &Path, limit: Duration) -> Result<bool> {
        self.stop(tree, limit)
    }
}

/// True for Wine's own stand-in DLLs: they carry one of two marks right after the DOS header.
pub fn is_builtin(dll: &Path) -> bool {
    let mut head = Vec::new();
    let read = oc_bottles::safe_fs::open_read(dll).and_then(|file| {
        file.take(0x60)
            .read_to_end(&mut head)
            .map_err(|e| io_error("reading a DLL", e))
    });
    read.is_ok()
        && head
            .get(0x40..)
            .is_some_and(|mark| mark.starts_with(b"Wine builtin DLL") || mark.starts_with(b"Wine placeholder DLL"))
}

fn io_error(what: &str, e: io::Error) -> OcError {
    let code = match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Code::DiskFull,
        _ => Code::Internal,
    };
    OcError::new(code, format!("{what}: {e}")).caused_by(e)
}

fn text(path: &Path) -> Result<String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| OcError::new(Code::BadData, format!("{} is not valid text", path.display())))
}

/// Our own temporary files. Windows programs cannot reach this folder.
fn work_folder(layout: &Layout) -> Result<PathBuf> {
    let work = layout.support.join("work");
    std::fs::create_dir_all(&work).map_err(|e| io_error("creating the work folder", e))?;
    Ok(work)
}

#[cfg(test)]
mod tests;
