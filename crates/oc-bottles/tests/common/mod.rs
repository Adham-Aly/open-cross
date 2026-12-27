#![allow(dead_code, reason = "every test file uses its own part")]

use oc_bottles::Store;
use oc_model::*;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

/// Tells a copy of this test program that it is the second process, and what to work on.
const CHILD: &str = "OC_BOTTLES_TEST_CHILD";

/// The argument for the second process, when we are it.
pub fn as_child() -> Option<PathBuf> {
    std::env::var_os(CHILD).map(PathBuf::from)
}

/// Runs the test `name` of this test program in a process of its own, where `as_child` returns `argument`.
pub fn start_child(name: &str, argument: &Path) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, argument)
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

pub fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !ready() {
        assert!(Instant::now() < end, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A folder of its own, with its real path.
pub struct Place {
    _folder: tempfile::TempDir,
    pub root: PathBuf,
}
impl Place {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(folder.path()).unwrap();
        Self { _folder: folder, root }
    }
    /// A folder with a file in it that nothing may touch.
    pub fn victim(&self) -> Victim {
        let folder = self.root.join("victim");
        fs::create_dir_all(folder.join("inner")).unwrap();
        fs::write(folder.join("precious.txt"), "precious").unwrap();
        fs::write(folder.join("inner/deep.txt"), "deep").unwrap();
        let before = snapshot(&folder);
        Victim { folder, before }
    }
}

pub struct Victim {
    pub folder: PathBuf,
    before: BTreeMap<PathBuf, String>,
}
impl Victim {
    pub fn assert_untouched(&self) {
        assert_eq!(snapshot(&self.folder), self.before, "the victim was changed");
    }
}

/// Every entry with its kind, permissions, flags and contents.
pub fn snapshot(folder: &Path) -> BTreeMap<PathBuf, String> {
    use std::os::macos::fs::MetadataExt;
    let mut all = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            let contents = if meta.is_dir() {
                open.push(path.clone());
                String::new()
            } else if meta.is_symlink() {
                fs::read_link(&path).unwrap().display().to_string()
            } else {
                String::from_utf8_lossy(&fs::read(&path).unwrap_or_default()).into_owned()
            };
            all.insert(path, format!("{:o} {:x} {contents}", meta.st_mode(), meta.st_flags()));
        }
    }
    all
}

pub fn engine() -> EngineId {
    EngineId("engine-1".into())
}

pub fn program(name: &str) -> ProgramEntry {
    ProgramEntry {
        id: ProgramId::new(),
        name: name.into(),
        target: Target::Windows {
            path: format!(r"C:\Program Files\{name}\{name}.exe"),
        },
        args: vec!["-a b".into(), "\"quoted\"".into()],
        work_dir: String::new(),
        arch: Arch::X64,
        class: ProgramClass::App,
        shown: true,
        settings: ProgramSettings::default(),
        fixes: vec![],
        fixed_by_itself: false,
        set_by_fix: None,
    }
}

pub fn bottle(name: &str) -> BottleFile {
    BottleFile {
        schema: 1,
        id: BottleId::new(),
        name: name.into(),
        kind: BottleKind::Program,
        engine: engine(),
        live_tree: 1,
        previous_tree: None,
        files_folder: name.into(),
        high_resolution: false,
        fast_sync: true,
        language: String::new(),
        runtimes: BTreeMap::new(),
        folders: vec![],
        programs: vec![program(name)],
        additions: vec![],
        moved: Vec::new(),
        failed_move: None,
    }
}

/// A store with an engine whose template looks like a small bottle.
pub struct Shop {
    pub place: Place,
    pub layout: Layout,
    pub store: Store,
}
impl Shop {
    pub fn new() -> Self {
        let place = Place::new();
        let layout = Layout::inside(&place.root);
        let user = layout.template(&engine()).join("drive_c/users/user");
        for name in ["Documents", "Downloads", "Saved Games", "AppData/Roaming"] {
            fs::create_dir_all(user.join(name)).unwrap();
        }
        fs::write(layout.template(&engine()).join("system.reg"), "REGEDIT").unwrap();
        fs::write(layout.engine_ready(&engine()), "hash").unwrap();
        let store = Store::new(layout.clone());
        Self { place, layout, store }
    }
    /// A committed bottle with tree 1.
    pub fn bottle(&self, name: &str) -> BottleFile {
        let b = bottle(name);
        self.store.save(&b).unwrap();
        self.store.clone_template(&engine(), (b.id, 1)).unwrap();
        self.store.link_user_folders(&b, 1).unwrap();
        b
    }
    pub fn session(&self, b: &BottleFile, start: u64, tree: u32, outcome: Outcome) -> SessionFile {
        let program = b.programs[0].id;
        let session = SessionFile {
            schema: 1,
            program: Some(program),
            tree,
            main_pid: 4_000_000,
            main_start: start,
            owns_session: true,
            started: start,
            ended: (outcome != Outcome::Running).then_some(start + 1),
            window_seen: true,
            outcome,
            acknowledged: false,
            start: Default::default(),
            log: self.layout.logs(program).join(format!("{start}.log")),
        };
        fs::create_dir_all(self.layout.logs(program)).unwrap();
        fs::write(&session.log, "log").unwrap();
        self.store.save_session(b.id, &session).unwrap();
        session
    }
}

pub fn code<T>(result: Result<T>) -> Code {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(e) => e.code,
    }
}

/// So many small files.
pub fn fill(folder: &Path, files: usize) {
    for number in 0..files {
        fs::write(folder.join(format!("file {number}")), "x").unwrap();
    }
}

pub fn chflags(flag: &str, path: &Path) {
    run(Command::new("/usr/bin/chflags").args(["-h", flag]).arg(path));
}

/// Returns what it printed.
pub fn run(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

/// A small disk of its own, without a window. Goes when dropped.
pub struct Disk {
    device: String,
}
impl Disk {
    pub fn new(place: &Place, kind: &str, at: &Path) -> Self {
        Self::sized(place, kind, at, "40m")
    }
    pub fn sized(place: &Place, kind: &str, at: &Path, size: &str) -> Self {
        let image = place.root.join(format!("{}.dmg", BottleId::new()));
        let hdiutil = || Command::new("/usr/bin/hdiutil");
        let mut create = hdiutil();
        create
            .args(["create", "-size", size, "-volname", "OCTEST", "-fs", kind])
            .arg(&image);
        // Refused with "Resource busy" when several disks are made at once.
        let mut left = 100;
        while !create.output().unwrap().status.success() {
            left -= 1;
            assert!(left > 0, "no new disk could be made");
            std::thread::sleep(Duration::from_millis(500));
        }
        let output = run(hdiutil()
            .args(["attach", "-nobrowse", "-mountpoint"])
            .args([at, &image]));
        // The first line names the whole disk. Its folder may have been moved until the end.
        let device = output.split_whitespace().next().unwrap().to_owned();
        assert!(device.starts_with("/dev/disk"), "{output}");
        Self { device }
    }
}
impl Drop for Disk {
    fn drop(&mut self) {
        // Refused as long as the system still looks at the new disk.
        for _ in 0..100 {
            let mut detach = Command::new("/usr/bin/hdiutil");
            let detached = detach.args(["detach", "-quiet", "-force", &self.device]).status();
            if detached.is_ok_and(|s| s.success()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("{} is still there", self.device);
    }
}
