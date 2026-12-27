//! Runs real processes: copies of the example `stand_in` in a folder laid out like the engine, in sandboxes like ours.

use oc_model::*;
use oc_proc::End;
use std::{
    fs,
    io::{BufRead, BufReader},
    os::unix::{fs::symlink, process::ExitStatusExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(10);

const SERVICES: &str = "C:\\windows\\system32\\services.exe";
const GAME: &str = "C:\\Program Files\\Größe & Co\\game.exe";
const PROFILE: &str = r#"(version 1)(allow default)
(deny file-read* (subpath (param "TREES")) (subpath "/private/tmp"))
(allow file-read* (subpath (param "TREE")))"#;

/// An engine folder and two trees.
struct World {
    folder: tempfile::TempDir,
}

/// Ends with the test, whatever happens.
struct Running(Child);
impl Running {
    fn pid(&self) -> i32 {
        self.0.id() as i32
    }
    fn end(&mut self) {
        drop(self.0.stdin.take());
        self.0.wait().unwrap();
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn stand_in() -> PathBuf {
    let tests = std::env::current_exe().unwrap();
    tests.parent().unwrap().parent().unwrap().join("examples/stand_in")
}

impl World {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let world = Self { folder };
        fs::create_dir_all(world.engine().join("wine/bin")).unwrap();
        for name in ["wine", "wineserver"] {
            fs::copy(stand_in(), world.engine().join("wine/bin").join(name)).unwrap();
        }
        for n in [1, 2] {
            fs::create_dir_all(world.tree(n)).unwrap();
        }
        world
    }
    fn engine(&self) -> PathBuf {
        self.folder.path().join("engine")
    }
    fn tree(&self, n: u32) -> PathBuf {
        self.folder.path().join(format!("trees/{n}"))
    }
    fn program(&self, name: &str) -> PathBuf {
        self.engine().join("wine/bin").join(name)
    }
    /// Runs a program of the engine in the sandbox of a tree.
    fn run(&self, tree: u32, program: &str, arguments: &[&str]) -> Running {
        start(self.command(tree, program, arguments))
    }
    fn command(&self, tree: u32, program: &str, arguments: &[&str]) -> Command {
        let real = |path: PathBuf| path.canonicalize().unwrap().to_str().unwrap().to_owned();
        let mut command = Command::new("/usr/bin/sandbox-exec");
        command.args(["-D", &format!("TREES={}", real(self.folder.path().join("trees")))]);
        command.args(["-D", &format!("TREE={}", real(self.tree(tree)))]);
        command.args(["-p", PROFILE]).arg(self.program(program)).args(arguments);
        command
    }
    fn list(&self, tree: u32) -> Vec<EngineProcess> {
        let mut list = oc_proc::processes_of(&self.engine(), &self.tree(tree)).unwrap();
        list.sort_by_key(|p| p.pid);
        list
    }
}

/// Returns once the process runs the program itself, not its wrapper.
fn start(mut command: Command) -> Running {
    let mut child = Running(command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap());
    let mut line = String::new();
    BufReader::new(child.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line, "ready\n");
    child
}

fn entry(process: &Running, image: &str, system: bool) -> EngineProcess {
    let pid = process.pid();
    EngineProcess {
        pid,
        start: oc_proc::start_time(pid).unwrap(),
        image: image.into(),
        system,
    }
}

#[test]
fn lists_the_processes_of_one_tree() {
    let world = World::new();
    let server = world.run(1, "wineserver", &[]);
    let services = world.run(1, "wine", &["--as", SERVICES]);
    let desktop = world.run(1, "wine", &["--as", "C:\\windows\\explorer.exe", "/desktop"]);
    let game = world.run(1, "wine", &["--as", GAME, "/x"]);
    let starting = world.run(1, "wine", &[GAME]);
    let other = world.run(2, "wine", &["--as", SERVICES]);

    let mut expected = [
        entry(&server, "wineserver", true),
        entry(&services, SERVICES, true),
        entry(&desktop, "C:\\windows\\explorer.exe", true),
        entry(&game, GAME, false),
        entry(&starting, GAME, false),
    ];
    expected.sort_by_key(|p| p.pid);
    assert_eq!(world.list(1), expected);
    assert_eq!(world.list(2), [entry(&other, SERVICES, true)]);
}

#[test]
fn leaves_out_processes_without_sandbox_and_other_programs() {
    let world = World::new();
    let _unboxed = start(Command::new(world.program("wineserver")));
    // A name that only begins like the engine's.
    let neighbour = world.folder.path().join("engine 2");
    fs::create_dir(&neighbour).unwrap();
    fs::copy(stand_in(), neighbour.join("wine")).unwrap();
    let _neighbour = world.run(1, "../../../engine 2/wine", &[]);
    assert_eq!(world.list(1), []);
}

#[test]
fn a_folder_reached_through_a_link_is_found_but_a_linked_tree_is_refused() {
    let world = World::new();
    let game = world.run(1, "wine", &[GAME]);
    let link = world.folder.path().join("link");
    symlink(world.folder.path(), &link).unwrap();
    let list = oc_proc::processes_of(&link.join("engine"), &link.join("trees/1")).unwrap();
    assert_eq!(list, [entry(&game, GAME, false)]);

    let linked = world.folder.path().join("trees/3");
    symlink(world.tree(1), &linked).unwrap();
    let code = |engine: &Path, tree: &Path| oc_proc::processes_of(engine, tree).unwrap_err().code;
    assert_eq!(code(&world.engine(), &linked), Code::BadData);
    assert_eq!(code(&world.engine(), &world.tree(9)), Code::NotFound);
    assert_eq!(code(&link, &world.tree(1)), Code::BadData);
}

/// Repeats `check` for two seconds, while three threads repeat `work`.
fn while_others<T>(work: &(dyn Fn() -> T + Sync), check: impl Fn()) {
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    work();
                }
            });
        }
        let end = Instant::now() + Duration::from_secs(2);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            while Instant::now() < end {
                check();
            }
        }));
        stop.store(true, Ordering::Relaxed);
        result.unwrap();
    });
}

#[test]
fn survives_processes_that_come_and_go() {
    let world = World::new();
    let game = world.run(1, "wine", &["--as", GAME]);
    let expected = entry(&game, GAME, false);
    while_others(&|| world.run(1, "wine", &["--as", SERVICES]).end(), || {
        assert!(world.list(1).contains(&expected));
    });
    assert_eq!(world.list(1), [expected]);
}

#[test]
fn passes_over_processes_that_begin_to_run_as_somebody_else() {
    let world = World::new();
    let game = world.run(1, "wine", &["--as", GAME]);
    let expected = [entry(&game, GAME, false)];
    // This program of macOS runs as root for everybody.
    let own = std::process::id().to_string();
    let as_root = || {
        let mut command = Command::new("/bin/ps");
        command.args(["-o", "pid=", "-p", &own]).stdout(Stdio::null());
        command.status().unwrap()
    };
    while_others(&as_root, || assert_eq!(world.list(1), expected));
}

#[test]
fn does_not_miss_programs_that_start_the_next_one_and_end() {
    let world = World::new();
    let go_on = world.folder.path().join("go on");
    fs::write(&go_on, "").unwrap();
    let relay = ["--relay", go_on.to_str().unwrap(), "20000"];
    assert!(world.command(1, "wine", &relay).status().unwrap().success());

    let end = Instant::now() + Duration::from_secs(3);
    let mut missed = 0;
    while Instant::now() < end {
        missed += u32::from(world.list(1).is_empty());
    }
    fs::remove_file(&go_on).unwrap();
    // The last one may have started another just before.
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && !world.list(1).is_empty() {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!((missed, world.list(1)), (0, vec![]));
}

#[test]
fn finds_programs_whose_engine_was_deleted_or_moved() {
    type Loss = fn(&World);
    let losses: [Loss; 3] = [
        // What a repair of the engine does.
        |w| fs::remove_dir_all(w.engine().join("wine")).unwrap(),
        |w| fs::remove_dir_all(w.engine()).unwrap(),
        |w| fs::rename(w.engine(), w.folder.path().join("trash")).unwrap(),
    ];
    for loss in losses {
        let world = World::new();
        let game = world.run(1, "wine", &["--as", GAME]);
        let starting = world.run(2, "wine", &[GAME]);
        loss(&world);
        assert_eq!(world.list(1), [entry(&game, GAME, false)]);
        assert_eq!(world.list(2), [entry(&starting, GAME, false)]);
        drop((game, starting));
        assert_eq!((world.list(1), world.list(2)), (vec![], vec![]));
    }
}

#[test]
fn the_start_time_names_one_process_for_good() {
    let before = now();
    let mut waiting = Command::new("/bin/sh");
    // The process says `ready` as one program and goes on as another.
    waiting.args(["-c", "echo ready; read _; exec /bin/sleep 60"]);
    let mut process = start(waiting);
    let start = oc_proc::start_time(process.pid()).unwrap();
    assert!((before..=now()).contains(&start));

    drop(process.0.stdin.take());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(oc_proc::start_time(process.pid()), Some(start));

    let end = End::of(process.pid(), start).unwrap();
    process.0.kill().unwrap();
    assert!(end.wait(LIMIT).unwrap());
    assert_eq!(end.status().unwrap().signal(), Some(libc::SIGKILL));
    // Nobody has collected it yet.
    assert_eq!(oc_proc::start_time(process.pid()), None);
    process.0.wait().unwrap();
    assert_eq!(oc_proc::start_time(process.pid()), None);
    for none in [0, -1, i32::MIN, i32::MAX] {
        assert_eq!(oc_proc::start_time(none), None);
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_micros() as u64
}

#[test]
fn kills_only_the_process_with_the_right_start_time() {
    let mut process = start(Command::new(stand_in()));
    let right = entry(&process, "", false);
    let earlier = EngineProcess {
        start: right.start - 1,
        ..right.clone()
    };
    oc_proc::kill(&earlier, libc::SIGKILL).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(process.0.try_wait().unwrap().is_none());

    oc_proc::kill(&right, libc::SIGTERM).unwrap();
    let status = process.0.wait().unwrap();
    assert_eq!(status.signal(), Some(libc::SIGTERM));
    oc_proc::kill(&right, libc::SIGKILL).unwrap();
    // To the system these mean every process, or the whole group of this one.
    for pid in [-1, 0] {
        oc_proc::kill(&EngineProcess { pid, ..right.clone() }, libc::SIGKILL).unwrap();
    }
}

#[test]
fn kills_a_process_that_keeps_executing_programs() {
    for _ in 0..20 {
        let mut looping = Command::new("/bin/sh");
        looping.args([
            "-c",
            "echo ready; exec /bin/sh -c \"$0\" \"$0\"",
            "exec /bin/sh -c \"$0\" \"$0\"",
        ]);
        let mut process = start(looping);
        oc_proc::kill(&entry(&process, "", false), libc::SIGKILL).unwrap();
        let status = process.0.wait().unwrap();
        assert_eq!(status.signal(), Some(libc::SIGKILL));
    }
}

#[test]
fn waits_for_the_end_of_a_process_that_is_not_a_child() {
    let mut parent = Command::new("/bin/sh");
    // The shell answers with the ID of its child and lets it run on its own.
    parent.args(["-c", "/bin/sh -c 'sleep 3; exit 255' >/dev/null 2>&1 & echo $!"]);
    let output = parent.output().unwrap();
    let pid: i32 = String::from_utf8(output.stdout).unwrap().trim().parse().unwrap();
    let start = oc_proc::start_time(pid).unwrap();
    let end = End::of(pid, start).unwrap();
    let begin = Instant::now();
    assert!(!end.wait(Duration::from_millis(100)).unwrap());
    assert!(begin.elapsed() >= Duration::from_millis(100));
    // Another process that had this ID earlier.
    assert!(End::of(pid, start + 1).unwrap().wait(Duration::ZERO).unwrap());
    assert_eq!((oc_proc::start_time(pid), end.status()), (Some(start), None));
    assert!(end.wait(LIMIT).unwrap());
    assert_eq!(oc_proc::start_time(pid), None);
    assert_eq!(end.status().unwrap().code(), Some(255));
    assert!(end.wait(Duration::ZERO).unwrap());
    for gone in [pid, -1] {
        let end = End::of(gone, start).unwrap();
        assert!(end.wait(LIMIT).unwrap() && end.status().is_none());
    }
}

#[test]
fn names_the_holder_of_a_lock() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("lock");
    assert_eq!(oc_proc::lock_holder(&path).unwrap(), None);
    fs::write(&path, "").unwrap();
    assert_eq!(oc_proc::lock_holder(&path).unwrap(), None);

    let mut command = Command::new(stand_in());
    command.env("STAND_IN_LOCK", &path);
    let mut holder = start(command);
    assert_eq!(oc_proc::lock_holder(&path).unwrap(), Some(holder.pid()));
    holder.end();
    assert_eq!(oc_proc::lock_holder(&path).unwrap(), None);

    // A lock of the other kind has no process ID to report.
    let file = fs::File::open(&path).unwrap();
    file.lock().unwrap();
    assert_eq!(oc_proc::lock_holder(&path).unwrap_err().code, Code::Internal);

    let link = folder.path().join("link");
    symlink(&path, &link).unwrap();
    assert_eq!(oc_proc::lock_holder(&link).unwrap_err().code, Code::Internal);
}

#[test]
fn counts_processor_time_and_disk_traffic() {
    let own = [std::process::id() as i32];
    let before = oc_proc::usage(&own);
    let begin = Instant::now();
    let mut sum = 0u64;
    while begin.elapsed() < Duration::from_millis(300) {
        sum = std::hint::black_box(sum.wrapping_add(1));
    }
    let folder = tempfile::tempdir().unwrap();
    let mut file = fs::File::create(folder.path().join("data")).unwrap();
    std::io::Write::write_all(&mut file, &vec![7; 4 << 20]).unwrap();
    file.sync_all().unwrap();

    let after = oc_proc::usage(&own);
    let cpu = after.cpu_ns - before.cpu_ns;
    // In nanoseconds: on a busy machine less than the time that passed, but not by a factor of 40.
    assert!(cpu > 50_000_000, "{cpu}");
    assert!(after.disk_bytes - before.disk_bytes >= 4 << 20);
    assert_eq!(oc_proc::usage(&[-1, i32::MAX]), oc_proc::Usage::default());
}
