//! The whole transaction against the mock engine of `oc-testkit`, whose programs do what their files say.

mod additions;
mod brought;
mod installs;
mod interruptions;
mod moved;
mod other_work;
mod progress;
mod saves;
mod setups;
mod space;
mod updates;

use crate::{
    Installed, JobSink, Request, Services, What,
    context::{Context, Host},
    recovery, transaction, undo,
};
use oc_archive::OwnProgram;
use oc_bottles::{Store, safe_fs};
use oc_model::*;
use oc_proc::Usage;
use oc_testkit::{Behaviour, MockEngine, MockFetcher, Pe, TestHome, write_program};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, atomic::AtomicU64, atomic::Ordering::SeqCst},
    time::Duration,
};

/// OpenCross with a template, an empty library and a Downloads folder.
struct Bench {
    home: TestHome,
    store: Store,
    engine: MockEngine,
    fetcher: MockFetcher,
    host: TestHost,
    sink: Sink,
    cancel: CancelToken,
}

/// Time runs as fast as a test wants, and launchers are plain files.
struct TestHost {
    now_ms: AtomicU64,
    /// Milliseconds that pass with every look.
    step_ms: AtomicU64,
}
impl Host for TestHost {
    fn now(&self) -> Duration {
        Duration::from_millis(self.now_ms.load(SeqCst))
    }
    fn sleep(&self, _: Duration) {
        self.now_ms.fetch_add(self.step_ms.load(SeqCst), SeqCst);
        std::thread::sleep(Duration::from_millis(2));
    }
    fn usage(&self, _: &[i32]) -> Usage {
        Usage {
            cpu_ns: 0,
            disk_bytes: 0,
        }
    }
    fn build_launcher(&self, l: &Layout, b: &BottleFile, p: &ProgramEntry) -> Result<()> {
        fs::write(launcher(l, p.id), format!("{} {} {}", b.id, p.name, p.shown)).unwrap();
        Ok(())
    }
    fn remove_launcher(&self, l: &Layout, p: ProgramId) -> Result<()> {
        let _ = fs::remove_file(launcher(l, p));
        Ok(())
    }
}
fn launcher(l: &Layout, p: ProgramId) -> PathBuf {
    l.launchers.join(format!("{p}.app"))
}

type Answer = Box<dyn Fn(&[OwnProgram]) -> Result<Vec<PathBuf>> + Send>;
#[derive(Default)]
struct Sink {
    states: Mutex<Vec<JobState>>,
    quiet: Mutex<Vec<u32>>,
    asked: Mutex<Vec<Vec<OwnProgram>>>,
    answer: Mutex<Option<Answer>>,
    /// Cancelled when the installer has been quiet.
    stop_when_quiet: Mutex<Option<CancelToken>>,
}
impl oc_archive::AskPassword for Sink {
    fn password(&self, archive: &str, _: bool) -> Result<oc_archive::Password> {
        Err(OcError::new(Code::ArchiveLocked, format!("{archive} needs a password")))
    }
}
impl JobSink for Sink {
    fn update(&self, state: JobState, fraction: Option<f64>, _: &str) {
        assert!(fraction.is_none_or(|f| (0.0..=1.0).contains(&f)));
        let mut states = self.states.lock().unwrap();
        if states.last() != Some(&state) {
            states.push(state);
        }
    }
    fn quiet(&self, minutes: u32) {
        self.quiet.lock().unwrap().push(minutes);
        if let Some(cancel) = &*self.stop_when_quiet.lock().unwrap() {
            cancel.cancel();
        }
    }
    fn ask(&self, choices: &[OwnProgram]) -> Result<Vec<PathBuf>> {
        self.asked.lock().unwrap().push(choices.to_vec());
        match &*self.answer.lock().unwrap() {
            Some(answer) => answer(choices),
            // Like a person who takes what is suggested.
            None => match choices.iter().find(|c| c.is_best) {
                Some(best) => Ok(vec![best.path.clone()]),
                None => Err(OcError::new(Code::Cancelled, "the test does not choose")),
            },
        }
    }
}

impl Bench {
    fn new() -> Self {
        let home = TestHome::new();
        home.with_template();
        let l = &home.layout;
        fs::write(l.engine_ready(&oc_testkit::engine_id()), "fake").unwrap();
        fs::write(l.runner(), Pe::new(Arch::X64).console().build()).unwrap();
        fs::create_dir_all(l.home.join("Downloads")).unwrap();
        Self {
            store: Store::new(l.clone()),
            engine: MockEngine::new(l),
            fetcher: MockFetcher::new(l),
            host: TestHost {
                now_ms: AtomicU64::new(0),
                step_ms: AtomicU64::new(100),
            },
            sink: Sink::default(),
            cancel: CancelToken::default(),
            home,
        }
    }

    /// Everything on the disk as it is now, to go back to.
    fn save(&self) -> tempfile::TempDir {
        let saved = tempfile::tempdir().unwrap();
        copy_into(self.home.path(), saved.path());
        saved
    }
    /// The app starts anew, in the state that was saved.
    fn restore(&mut self, saved: &tempfile::TempDir) {
        // First, because it ends what still runs.
        self.engine = MockEngine::new(self.layout());
        for entry in fs::read_dir(self.home.path()).unwrap() {
            safe_fs::remove_tree(
                &self
                    .home
                    .path()
                    .canonicalize()
                    .unwrap()
                    .join(entry.unwrap().file_name()),
            )
            .unwrap();
        }
        copy_into(saved.path(), self.home.path());
        self.store = Store::new(self.layout().clone());
        self.sink = Sink::default();
        self.cancel = CancelToken::default();
    }

    fn layout(&self) -> &Layout {
        &self.home.layout
    }
    fn services(&self) -> Services<'_> {
        Services {
            layout: &self.home.layout,
            store: &self.store,
            engine: &self.engine,
            fetcher: &self.fetcher,
        }
    }
    fn context(&self) -> Context<'_> {
        Context::new(&self.services(), &self.sink, &self.cancel, &self.host)
    }

    /// A file in the Downloads folder that does this when it runs.
    fn download(&self, name: &str, behaviour: &Behaviour) -> PathBuf {
        let path = self.layout().home.join("Downloads").join(name);
        write_program(&path, behaviour);
        path
    }

    fn install(&self, r: &Request) -> Result<Installed> {
        transaction::install(&self.context(), r)
    }
    /// Runs this as a silent installer called `App`.
    fn install_app(&self, behaviour: &Behaviour, bottle: Option<BottleId>) -> Result<Installed> {
        self.install(&self.request(behaviour, bottle))
    }
    fn request(&self, behaviour: &Behaviour, bottle: Option<BottleId>) -> Request {
        let file = self.download("App.exe", behaviour);
        file_request(oc_testkit::installer(&file, InstallerFamily::Nsis), bottle)
    }
    fn recover(&self) -> Vec<JobFile> {
        recovery::recover(&self.context()).unwrap()
    }
    fn undo(&self, id: BottleId) -> Result<()> {
        undo::undo(&self.context(), id)
    }

    fn bottles(&self) -> Vec<BottleFile> {
        self.store.list().unwrap()
    }
    fn only_bottle(&self) -> BottleFile {
        let mut all = self.bottles();
        assert_eq!(all.len(), 1);
        all.remove(0)
    }
    fn tree(&self, b: &BottleFile) -> PathBuf {
        self.layout().tree(b.id, b.live_tree)
    }
    /// All job logs together.
    fn logs(&self) -> String {
        let files = fs::read_dir(self.layout().own_logs()).into_iter().flatten().flatten();
        files.filter_map(|f| fs::read_to_string(f.path()).ok()).collect()
    }

    /// What holds whenever no job runs, whatever happened before.
    #[track_caller]
    fn assert_sound(&self) {
        let l = self.layout();
        let names = |folder: &Path| -> Vec<String> {
            let entries = fs::read_dir(folder).into_iter().flatten().flatten();
            entries.map(|e| e.file_name().into_string().unwrap()).collect()
        };
        assert_eq!(names(&l.jobs()), Vec::<String>::new(), "job files");
        assert_eq!(names(&l.support.join("work")), Vec::<String>::new(), "work");
        let bottles = self.bottles();
        assert_eq!(self.store.ids().unwrap().len(), bottles.len(), "bottle folders");
        let mut launchers = Vec::new();
        for b in &bottles {
            let mut trees: Vec<u32> = b.previous_tree.into_iter().chain([b.live_tree]).collect();
            trees.sort();
            assert_eq!(self.store.trees(b.id).unwrap(), trees);
            for n in trees {
                let tree = l.tree(b.id, n);
                assert_eq!(self.engine.running(&tree), Vec::<String>::new());
                assert_eq!(names(&tree.join("drive_c/opencross")), ["home"]);
                assert!(!names(&tree.join("dosdevices")).contains(&"d:".to_string()));
            }
            assert!(b.programs.iter().any(|p| p.shown), "nothing is shown");
            for p in &b.programs {
                let receipt = self.store.receipt(b.id, p.id).unwrap();
                assert!(
                    receipt.is_none_or(|r| r.tree <= b.live_tree),
                    "a receipt of a later install"
                );
                let Target::Windows { path } = &p.target else {
                    continue;
                };
                let file = oc_engine::paths::to_mac(b, l, b.live_tree, path).unwrap();
                assert!(safe_fs::exists(&file), "{path} is missing");
                launchers.push(format!("{}.app", p.id));
            }
            assert!(b.runtimes.values().all(|t| *t <= b.live_tree));
            for a in &b.additions {
                assert!(
                    a.tree <= b.live_tree && a.gone_in.is_none_or(|t| t <= b.live_tree),
                    "{a:?}"
                );
            }
            let listed = b.additions.iter().filter(|a| a.gone_in.is_none());
            let listed: Vec<String> = listed.map(|a| a.id.to_string()).collect();
            for list in names(&self.tree(b).join("additions")) {
                assert!(listed.contains(&list), "nobody knows the addition {list}");
            }
            let rules = fs::read_to_string(l.rules(b.id)).unwrap();
            assert_eq!(rules, self.engine.rules_text(b).unwrap());
            for folder in ["Documents", "Downloads", "Saved Games"] {
                let files = l.program_files(&b.files_folder).join(folder);
                let link = self.tree(b).join("drive_c/users/user").join(folder);
                assert_eq!(link.canonicalize().unwrap(), files.canonicalize().unwrap());
            }
        }
        let mut there = names(&l.launchers);
        there.sort();
        launchers.sort();
        assert_eq!(there, launchers, "launchers");
    }
}

fn file_request(i: Inspection, bottle: Option<BottleId>) -> Request {
    Request {
        job: JobId::new(),
        what: What::File(Box::new(i)),
        bottle,
        visible: false,
    }
}

fn target(p: &ProgramEntry) -> &str {
    match &p.target {
        Target::Windows { path } => path,
        Target::SteamGame { .. } => "",
    }
}

fn shortcut(place: &str, name: &str, target: &str) -> oc_testkit::behaviour::Shortcut {
    oc_testkit::behaviour::Shortcut {
        path: format!("{place}\\{name}.lnk"),
        target: target.into(),
        ..Default::default()
    }
}
const DESKTOP: &str = r"C:\users\Public\Desktop";
const START_MENU: &str = r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs";

/// An installer that ends well after making `C:\Program Files\App\App.exe` and its shortcut.
fn app() -> Behaviour {
    Behaviour::installs("App", Behaviour::default())
}

/// Clones what is in `from`, which takes much less time than making it again.
fn copy_into(from: &Path, to: &Path) {
    let inside = fs::read_dir(from).unwrap().map(|e| e.unwrap().path());
    let done = std::process::Command::new("/bin/cp")
        .arg("-cRp")
        .args(inside)
        .arg(to)
        .status();
    assert!(done.unwrap().success());
}

/// Every file below a folder with its contents, links as what they point to. Logs and lock files are left out.
fn snapshot(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            let (path, kind) = (entry.path(), entry.file_type().unwrap());
            if kind.is_symlink() {
                let to = fs::read_link(&path).unwrap();
                all.insert(path, to.into_os_string().into_encoded_bytes());
            } else if kind.is_dir() {
                if entry.file_name() != "logs" {
                    open.push(path.clone());
                    all.insert(path, Vec::new());
                }
            } else {
                all.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }
    all
}
