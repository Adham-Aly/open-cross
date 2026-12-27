//! The service itself: what every part of it shares, and its beginning and end.

use crate::{
    background::Background,
    bell::Bell,
    changes::Changes,
    disk::mark,
    engines,
    failure::{io_error, named},
    jobs::Jobs,
    library::Cache,
    logging, look,
    nap::{EnginePreference, NapPreference},
    opening,
    outside::Outside,
    own_programs, place, removal,
    steam::{Missing, steam_app},
    sync::{Watched, lock},
    tools::Commands,
    views::Events,
};
use oc_bottles::Store;
use oc_engine::paths::to_mac;
use oc_install::Services;
use oc_model::*;
use std::{
    fs::{File, TryLockError},
    path::{Path, PathBuf},
    str::FromStr,
    sync::{Arc, Mutex, PoisonError, RwLock},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// How long the end of the app waits for work it has cancelled, and then for changes that somebody has begun. What still runs
/// after that is put right at the next start.
const CLOSING: Duration = Duration::from_secs(10);
/// How long it then waits for its own threads, which may be measuring a big folder or telling a busy interface something.
const LAST_WORK: Duration = Duration::from_secs(3);

/// Gives the engine for a layout, and gets it ready.
pub trait EngineSource: Send + Sync {
    fn engine(&self, l: &Layout) -> Arc<dyn Engine>;
    /// May be called again after any interruption.
    fn set_up(
        &self,
        l: &Layout,
        f: &dyn Fetcher,
        local: Option<&Path>,
        p: &dyn Progress,
        c: &CancelToken,
    ) -> Result<()>;
}

/// The engine this version of the app was made for.
struct Official;
impl EngineSource for Official {
    fn engine(&self, l: &Layout) -> Arc<dyn Engine> {
        Arc::new(oc_engine::Mach9::new(
            l.clone(),
            oc_engine::setup::in_use(l),
            oc_engine::server_base(),
        ))
    }
    fn set_up(
        &self,
        l: &Layout,
        f: &dyn Fetcher,
        local: Option<&Path>,
        p: &dyn Progress,
        c: &CancelToken,
    ) -> Result<()> {
        oc_engine::setup::set_up(l, f, local, p, c)
    }
}

/// Opens a launcher with these arguments.
pub type Opener = Box<dyn Fn(&Path, &[String]) -> Result<()> + Send + Sync>;

/// What the service works with. Tests and `ocx` replace parts of it.
pub struct Options {
    /// The standard folders; `settings.toml` may name others.
    pub layout: Layout,
    /// Holds our helper, launcher stub and Windows runner.
    pub originals: PathBuf,
    pub engine: Box<dyn EngineSource>,
    pub fetcher: Arc<dyn Fetcher>,
    pub opener: Opener,
    /// Where macOS is told not to slow programs down. None outside the standard places: that belongs to the whole account.
    pub nap: Option<Box<dyn NapPreference>>,
    /// What macOS keeps for the app outside of our folders. None in everything but the real app.
    pub outside: Option<Outside>,
}
impl Options {
    /// `support_dir`: everything inside this folder. Without it `OPENCROSS_HOME`, without that the standard places.
    pub fn standard(support_dir: Option<&Path>) -> Result<Self> {
        let (layout, is_standard) = place::choose(support_dir)?;
        Ok(Self {
            fetcher: Arc::new(oc_fetch::Archive::new(&layout)),
            outside: is_standard.then(|| Outside::of_this_app(&layout.home)).flatten(),
            layout,
            originals: own_programs::originals()?,
            engine: Box::new(Official),
            opener: Box::new(|launcher, arguments| opening::open_launcher(launcher, arguments, false)),
            nap: is_standard.then(|| Box::new(EnginePreference) as _),
        })
    }
}

/// The service behind the interface. Every function may be called from any thread, also while others run.
pub struct App {
    pub(crate) core: Arc<Core>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

pub(crate) struct Core {
    /// The folders before the settings named others.
    pub given: Layout,
    pub place: RwLock<Place>,
    /// One for the whole process, whatever happens to `place`: its clones share a lock.
    pub store: Store,
    pub source: Box<dyn EngineSource>,
    pub fetcher: Arc<dyn Fetcher>,
    pub opener: Opener,
    pub originals: PathBuf,
    pub nap: Option<Box<dyn NapPreference>>,
    pub outside: Option<Outside>,
    pub changes: Changes,
    /// Held by a removal of everything.
    pub removing: Mutex<removal::Stage>,
    /// Why a removal that an earlier run began could not be finished.
    pub not_removed: Mutex<Option<OcError>>,
    pub bell: Bell,
    pub cache: Cache,
    pub jobs: Jobs,
    pub background: Background,
    pub commands: Commands,
    /// True once the app ends.
    pub closing: Watched<bool>,
    /// Held while a bottle's rules or launchers are written.
    pub rules: Mutex<()>,
    pub launchers: Mutex<()>,
    /// What was looked at last while it was held over the window.
    pub looks: Mutex<look::Last>,
    /// Held while Steam's games are compared with the library.
    pub steam: Mutex<Missing>,
    /// Held as long as anything of this service works.
    _lock: File,
}

/// Changes when the person chooses another folder for Steam games.
#[derive(Clone)]
pub(crate) struct Place {
    pub layout: Arc<Layout>,
    pub engine: Arc<dyn Engine>,
}

impl App {
    /// Takes the lock that keeps a second copy out (`already-running`). Then call `startup`.
    pub fn open(support_dir: Option<&Path>, events: Arc<dyn Events>) -> Result<Self> {
        let app = Self::with(Options::standard(support_dir)?, events)?;
        app.watch()?;
        Ok(app)
    }

    /// Without `watch`, what programs do is noticed only by the calls that ask for it.
    pub fn with(options: Options, events: Arc<dyn Events>) -> Result<Self> {
        let Options {
            mut layout,
            originals,
            engine,
            fetcher,
            opener,
            nap,
            outside,
        } = options;
        let given = layout.clone();
        layout.support = place::made(&layout.support)?;
        // First, so that no other copy reads or writes the settings now.
        let lock = lock_folders(&layout)?;
        let not_removed = removal::go_on(&layout, &*engine, nap.as_deref(), outside.as_ref()).err();
        let layout = place::settle(layout)?;
        logging::start(&layout)?;
        let core = Arc::new(Core {
            given,
            place: RwLock::new(Place {
                engine: engine.engine(&layout),
                layout: Arc::new(layout.clone()),
            }),
            store: Store::new(layout),
            source: engine,
            fetcher,
            opener,
            originals,
            nap,
            outside,
            changes: Changes::default(),
            removing: Mutex::default(),
            not_removed: Mutex::new(not_removed),
            bell: Bell::default(),
            cache: Cache::default(),
            jobs: Jobs::default(),
            background: Background::default(),
            commands: Commands::default(),
            closing: Watched::default(),
            rules: Mutex::default(),
            launchers: Mutex::default(),
            looks: Mutex::default(),
            steam: Mutex::default(),
            _lock: lock,
        });
        let app = Self {
            core: core.clone(),
            threads: Mutex::default(),
        };
        app.thread("events", move || core.bell.ring(&*events, &|id| core.jobs.view(id)))?;
        Ok(app)
    }

    /// Follows sessions, problems and Steam from now on, and measures programs in the background.
    pub fn watch(&self) -> Result<()> {
        let core = self.core.clone();
        self.thread("watcher", move || core.watch())?;
        let core = self.core.clone();
        self.thread("background", move || core.work_in_background())
    }

    fn thread(&self, name: &str, body: impl FnOnce() + Send + 'static) -> Result<()> {
        lock(&self.threads).push(spawn(name, body)?);
        Ok(())
    }

    /// Before the process ends. Cancels jobs and the commands of `run_command`, and waits a while for changes that somebody has
    /// begun. Programs that are open stay open.
    pub fn close(&self) -> Result<()> {
        if self.core.closing.change(|c| std::mem::replace(c, true)) {
            return Ok(());
        }
        let until = Instant::now() + CLOSING;
        self.core.end_commands(until);
        self.core.end_jobs(until);
        // Such as an exchange of saves. The next start can finish it as well, but nobody would be told.
        self.core.changes.end();
        if !self.core.changes.have_ended(CLOSING) {
            tracing::warn!("ending while something is still being changed");
        }
        self.core.background.close();
        self.core.bell.close();
        if !self.has_ended(LAST_WORK) {
            tracing::warn!("ending while something still works");
        }
        Ok(())
    }

    /// After `close`: false when a thread of ours still works after this time.
    pub(crate) fn has_ended(&self, limit: Duration) -> bool {
        let until = Instant::now() + limit;
        loop {
            // An event may have let go of the last reference to this service: its own thread cannot wait for itself.
            let is_done = |t: &JoinHandle<()>| t.is_finished() || t.thread().id() == thread::current().id();
            if lock(&self.threads).iter().all(is_done) {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}
impl Drop for App {
    fn drop(&mut self) {
        let _ = self.close();
    }
}
#[cfg(test)]
impl App {
    /// Everything inside this folder, without an engine. Nobody listens, and it watches nothing.
    pub(crate) fn in_folder(folder: &Path) -> Self {
        struct Nobody;
        impl Events for Nobody {
            fn event(&self, _: crate::Event) {}
        }
        let options = Options {
            originals: folder.into(),
            ..Options::standard(Some(folder)).unwrap()
        };
        Self::with(options, Arc::new(Nobody)).unwrap()
    }
}

/// Starts a thread, which can fail on a Mac that is short of memory.
pub(crate) fn spawn(name: &str, body: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>> {
    let thread = thread::Builder::new().name(name.into()).spawn(body);
    thread.map_err(|e| OcError::new(Code::Internal, format!("could not start the {name} thread")).caused_by(e))
}

fn lock_folders(l: &Layout) -> Result<File> {
    let path = l.app_lock();
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| io_error("open", &path, e))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            Err(OcError::new(Code::AlreadyRunning, "another copy holds app.lock").with("name", brand::NAME))
        }
        Err(TryLockError::Error(e)) => Err(io_error("lock", &path, e)),
    }
}

impl Core {
    pub fn place(&self) -> Place {
        self.place.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
    pub fn layout(&self) -> Arc<Layout> {
        self.place().layout
    }

    pub fn services<'a>(&'a self, p: &'a Place, fetcher: &'a dyn Fetcher) -> Services<'a> {
        Services {
            layout: &p.layout,
            store: &self.store,
            engine: &*p.engine,
            fetcher,
        }
    }

    pub fn is_closing(&self) -> bool {
        *self.closing.lock()
    }
    /// Sleeps. True when the app ends before the time is over.
    pub fn pause(&self, time: Duration) -> bool {
        *self
            .closing
            .wait_while_until(Instant::now() + time, |closing| !*closing)
    }

    /// Does something with a program and its bottle. An error gets the program's name for its message.
    pub fn with<T>(&self, program: &str, work: impl FnOnce(&BottleFile, &ProgramEntry) -> Result<T>) -> Result<T> {
        let _change = self.changes.begin()?;
        let (bottle, at) = self.store.find(id(program)?)?;
        engines::require_ours(&bottle)?;
        let program = &bottle.programs[at];
        work(&bottle, program).map_err(|e| named(e, &program.name))
    }

    /// Also for a program that this Mac can only show, report on and delete.
    pub fn with_any<T>(&self, program: &str, work: impl FnOnce(&BottleFile, &ProgramEntry) -> Result<T>) -> Result<T> {
        let _change = self.changes.begin()?;
        let (bottle, at) = self.store.find(id(program)?)?;
        let program = &bottle.programs[at];
        work(&bottle, program).map_err(|e| named(e, &program.name))
    }

    /// Where a Windows path of the bottle's live tree is on this Mac.
    pub fn to_mac(&self, b: &BottleFile, windows: &str) -> Option<PathBuf> {
        to_mac(b, &self.layout(), b.live_tree, windows)
    }
    /// The program's own file. None for a game, which only Steam knows.
    pub fn file_of(&self, b: &BottleFile, p: &ProgramEntry) -> Option<PathBuf> {
        match &p.target {
            Target::Windows { path } => self.to_mac(b, path),
            Target::SteamGame { .. } => None,
        }
    }

    /// Changes a bottle file and the engine's rules with it. Nothing is written when the engine would not take them.
    pub fn change(&self, bottle: BottleId, change: &mut dyn FnMut(&mut BottleFile) -> Result<()>) -> Result<()> {
        self.write_change(bottle, change)?;
        self.reread(bottle);
        Ok(())
    }

    /// The same, for whoever looks at the bottle afterwards.
    pub fn write_change(&self, bottle: BottleId, change: &mut dyn FnMut(&mut BottleFile) -> Result<()>) -> Result<()> {
        let p = self.place();
        let mut for_next_start = false;
        self.store.update(bottle, &mut |b| {
            self.require_fitting(b)?;
            let before = b.clone();
            change(b)?;
            for_next_start = !starts_alike(&before, b);
            p.engine.rules_text(b).map(drop)
        })?;
        self.write_rules(bottle)?;
        if for_next_start {
            // Only tells the person to start again, if anything runs.
            mark(&p.layout.restart(bottle), "note a change for the next start");
        }
        Ok(())
    }

    /// Writes `rules.txt` from what the bottle file says now, with what is being tried.
    pub fn write_rules(&self, bottle: BottleId) -> Result<()> {
        let p = self.place();
        // Read again under this lock: of two changes at the same time, the later text has to stay.
        let _one = lock(&self.rules);
        let b = self.store.load(bottle)?;
        self.require_fitting(&b)?;
        let text = p.engine.rules_text(&self.starts().effective(&b))?;
        let path = p.layout.rules(bottle);
        // The file's age tells nothing, but a program that starts at this moment should not find it replaced for nothing.
        if std::fs::read_to_string(&path).is_ok_and(|now| now == text) {
            return Ok(());
        }
        oc_bottles::files::write_text(&path, &text)
    }
}

/// Would programs start in the same way with both? Games do not count: Steam starts them one by one, each with its settings
/// of that moment. Neither does a program that is only in one of them.
fn starts_alike(a: &BottleFile, b: &BottleFile) -> bool {
    let alike =
        |x: &ProgramEntry, y: &ProgramEntry| (&x.args, &x.work_dir, &x.settings) == (&y.args, &y.work_dir, &y.settings);
    let mut programs = a.programs.iter().filter(|p| steam_app(p).is_none());
    (a.high_resolution, a.fast_sync, &a.language, &a.folders)
        == (b.high_resolution, b.fast_sync, &b.language, &b.folders)
        && programs.all(|x| b.programs.iter().filter(|y| y.id == x.id).all(|y| alike(x, y)))
}

/// Reads an ID that the interface got from us.
pub(crate) fn id<T: FromStr>(text: &str) -> Result<T> {
    text.parse()
        .map_err(|_| OcError::new(Code::NotFound, format!("{text:?} is not an ID of ours")))
}
