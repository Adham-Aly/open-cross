//! The helper on the real engine. Not part of `cargo test`: it needs a ready engine.
//!
//!     tools/slot.sh engine <target>/debug/examples/real_launch <folder> <folder with the x64 test programs>
//!
//! With `tools/slot.sh engine tools/slot.sh screen` it also opens two windows, behind everything else.
//!
//! `<folder>/support/engines` holds a ready engine and its template. The bottles it makes there are deleted at the end.

#[path = "../tests/launch/family.rs"]
mod family;

use family::{parent, watchers_in};
use oc_bottles::{Store, files};
use oc_engine::{Mach9, engine_id, server_base};
use oc_model::*;
use oc_testkit::{processes_in, wait_until};
use rustix::fs::{FlockOperation, flock};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(60);
const FIXTURES: [&str; 4] = ["fx-nowindow", "fx-crash", "fx-missing-dll", "fx-hello"];
/// These open one each.
const WINDOWS: [&str; 2] = ["a window", "a console program"];
const CMD: &str = r"C:\windows\system32\cmd.exe";

fn main() {
    let args: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [home, programs] = &args[..] else {
        eprintln!("usage: real_launch <folder with a ready engine> <folder with the x64 test programs>");
        std::process::exit(64);
    };
    let layout = Layout::inside(&fs::canonicalize(home).unwrap());
    for folder in ["bin", "work", "bottles"] {
        fs::create_dir_all(layout.support.join(folder)).unwrap();
    }
    fs::copy(oc_testkit::built_program("opencross-helper").unwrap(), layout.helper()).unwrap();
    let settings = Settings {
        schema: 1,
        files_dir: layout.files.clone(),
        launchers_dir: layout.launchers.clone(),
        steam_dir: layout.steam.clone(),
        engine: engine_id(),
    };
    files::write(&layout.settings(), &settings).unwrap();
    let b = Bottle::new(&layout, programs);

    let tests: &[(&str, Test)] = &[
        ("an ordinary end, with its exit code", ordinary_end),
        ("no window", no_window),
        (WINDOWS[0], window),
        (WINDOWS[1], console),
        ("a missing DLL", missing_dll),
        ("a crash", crash),
        ("opened twice", opened_twice),
        ("a program that leaves another one behind", program_left_behind),
        ("a link request", link_request),
        ("a Mac program", mac_program),
        ("stopped by the app", stopped_by_app),
        ("stopped while it starts", stopped_at_start),
        ("opened again at once, with new settings", opened_again),
        ("a killed watcher", killed_watcher),
        ("a killed program with a child", killed_program),
        ("a killed server", killed_server),
    ];
    let screen = env::var_os("OC_HOLDS_SCREEN").is_some();
    for (name, test) in tests.iter().filter(|(name, _)| screen || !WINDOWS.contains(name)) {
        let start = Instant::now();
        println!("{name}");
        test(&b);
        b.wait_for_nobody();
        assert!(fs::read_dir(layout.problems()).into_iter().flatten().next().is_none());
        println!("  {:.1} s", start.elapsed().as_secs_f64());
    }
    b.store.delete(b.file.id, true).unwrap();
    println!("all passed");
}

type Test = fn(&Bottle);

struct Bottle {
    layout: Layout,
    store: Store,
    engine: Mach9,
    file: BottleFile,
}

impl Drop for Bottle {
    fn drop(&mut self) {
        let _ = self.engine.stop_and_confirm(&self.tree(), Duration::from_secs(10));
    }
}

impl Bottle {
    fn new(layout: &Layout, programs: &Path) -> Self {
        let store = Store::new(layout.clone());
        let engine = Mach9::new(layout.clone(), engine_id(), server_base());
        let mut file = oc_testkit::bottle("Real");
        file.engine = engine_id();
        let entry = |name: &str, path: &str, class, args: &[&str]| {
            let mut program = oc_testkit::program(name, path);
            program.class = class;
            program.args = args.iter().map(|a| a.to_string()).collect();
            program
        };
        // Without a window of their own, so that what they print comes here.
        let class = ProgramClass::App;
        file.programs = vec![
            entry("exits", CMD, class, &["/c", "echo hello& exit 7"]),
            entry("hangs", CMD, class, &["/c", "echo begins& ping -n 600 127.0.0.1 >nul"]),
            entry(
                "counts",
                CMD,
                class,
                &[
                    "/c",
                    "for /l %i in (1,1,6) do @(echo begins %i& ping -n 2 127.0.0.1 >nul)",
                ],
            ),
            entry(
                "parent",
                CMD,
                class,
                &[
                    "/c",
                    "echo begins& start /b ping -n 600 127.0.0.1& ping -n 600 127.0.0.1 >nul",
                ],
            ),
            entry(
                "leaves",
                CMD,
                class,
                &["/c", "echo begins& start /b ping -n 10 127.0.0.1"],
            ),
            entry("console", CMD, ProgramClass::Console, &["/c", "ping -n 3 127.0.0.1"]),
            entry("mac", CMD, class, &["/c", "start /unix /usr/bin/true"]),
            entry(
                "link",
                CMD,
                class,
                &[
                    "/c",
                    "echo begins& start https://example.org/never-opened& ping -n 4 127.0.0.1 >nul",
                ],
            ),
        ];
        for name in FIXTURES {
            let args: &[&str] = if name == "fx-hello" {
                &["--close-after", "3000"]
            } else {
                &[]
            };
            file.programs
                .push(entry(name, &format!(r"C:\{name}.exe"), ProgramClass::App, args));
        }
        let _lock = store.lock_exclusive(file.id, Duration::ZERO).unwrap();
        store.clone_template(&engine_id(), (file.id, 1)).unwrap();
        fs::create_dir_all(layout.program_files(&file.files_folder)).unwrap();
        store.link_user_folders(&file, 1).unwrap();
        store.save(&file).unwrap();
        fs::write(layout.rules(file.id), engine.rules_text(&file).unwrap()).unwrap();
        let b = Self {
            layout: layout.clone(),
            store,
            engine,
            file,
        };
        for name in FIXTURES {
            let name = format!("{name}.exe");
            fs::copy(programs.join(&name), b.tree().join("drive_c").join(&name)).unwrap();
        }
        b
    }
    fn tree(&self) -> PathBuf {
        self.layout.tree(self.file.id, 1)
    }
    fn command(&self, name: &str) -> Command {
        let program = self.file.programs.iter().find(|p| p.name == name).unwrap();
        let mut command = Command::new(self.layout.helper());
        command
            .args([
                "launch",
                "--bottle",
                &self.file.id.to_string(),
                "--program",
                &program.id.to_string(),
            ])
            .stdin(Stdio::null());
        command
    }
    fn run(&self, name: &str) -> ExitStatus {
        wait_for_end(&mut self.command(name).spawn().unwrap())
    }
    /// Starts a program and waits for its first line.
    fn start(&self, name: &str) -> Child {
        let old = self.sessions().first().map(|s| s.main_start);
        let child = self.command(name).spawn().unwrap();
        wait_until("the program's output", LIMIT, || {
            let new = self.sessions().into_iter().next().filter(|s| Some(s.main_start) != old);
            new.is_some_and(|s| self.log(&s).contains("\nbegins"))
        });
        child
    }
    fn sessions(&self) -> Vec<SessionFile> {
        self.store.sessions(self.file.id).unwrap()
    }
    #[track_caller]
    fn ended(&self) -> SessionFile {
        wait_until("the end of the session", LIMIT, || {
            self.sessions().first().is_some_and(|s| s.ended.is_some())
        });
        self.sessions().remove(0)
    }
    fn log(&self, s: &SessionFile) -> String {
        String::from_utf8_lossy(&fs::read(&s.log).unwrap_or_default()).into_owned()
    }
    fn running(&self, image: &str) -> usize {
        let session = self.engine.session(&self.tree()).unwrap();
        session.map_or(0, |s| s.processes.iter().filter(|p| p.image.contains(image)).count())
    }
    fn watchers(&self) -> Vec<i32> {
        watchers_in(&self.layout.support.join("bin"))
    }
    fn watcher(&self) -> i32 {
        let found = self.watchers();
        assert_eq!(found.len(), 1, "{found:?}");
        found[0]
    }
    fn wait_for_nobody(&self) {
        wait_until("every process to end", LIMIT, || {
            self.engine.session(&self.tree()).unwrap().is_none()
                && processes_in(&self.layout.support.join("bin")).is_empty()
        });
    }
}

fn wait_for_end(child: &mut Child) -> ExitStatus {
    let mut status = None;
    wait_until("a process to end", LIMIT, || {
        status = child.try_wait().unwrap();
        status.is_some()
    });
    status.unwrap()
}

fn send(pid: i32, signal: i32) {
    // SAFETY: a plain system call, for a process this program started.
    assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
}

fn ordinary_end(b: &Bottle) {
    assert_eq!(b.run("exits").code(), Some(7));
    let session = b.ended();
    assert_eq!((session.outcome, session.owns_session), (Outcome::NoWindow, true));
    let log = b.log(&session);
    assert!(log.contains("\nhello"), "{log}");
}

fn no_window(b: &Bottle) {
    b.run("fx-nowindow");
    assert_eq!(b.ended().outcome, Outcome::NoWindow);
}

fn window(b: &Bottle) {
    b.run("fx-hello");
    let session = b.ended();
    assert_eq!(
        (session.outcome, session.window_seen),
        (Outcome::Ended, true),
        "{}",
        b.log(&session)
    );
    assert!(b.log(&session).contains("fx-hello: closed"));
}

fn console(b: &Bottle) {
    b.run("console");
    let start = Instant::now();
    let session = b.ended();
    assert_eq!(
        (session.outcome, session.window_seen),
        (Outcome::Ended, true),
        "{}",
        b.log(&session)
    );
    // Nothing of its window is left behind, or the watcher would have waited longer.
    assert!(start.elapsed() < Duration::from_secs(5));
}

fn missing_dll(b: &Bottle) {
    b.run("fx-missing-dll");
    let session = b.ended();
    let log = b.log(&session);
    assert_eq!(session.outcome, Outcome::NoWindow);
    assert!(log.lines().any(|l| oc_engine::output::missing_dll(l).is_some()));
}

fn crash(b: &Bottle) {
    b.run("fx-crash");
    let session = b.ended();
    assert_eq!(session.outcome, Outcome::Crashed, "{}", b.log(&session));
}

fn opened_twice(b: &Bottle) {
    let count = b.sessions().len();
    let mut first = b.start("hangs");
    assert!(b.run("hangs").success());
    assert_eq!((b.sessions().len(), b.running("ping")), (count + 1, 1));
    // As if it had been open without a window for a long time: then this process looks at the windows of the Mac first, and
    // has to become an engine process all the same.
    let mut session = b.sessions().remove(0);
    session.started -= 100;
    b.store.save_session(b.file.id, &session).unwrap();
    let mut second = b.command("hangs").spawn().unwrap();
    wait_until("a second program in the session", LIMIT, || b.running("ping") == 2);
    wait_until("its session", LIMIT, || b.sessions().len() == count + 2);
    assert!(
        b.sessions()
            .iter()
            .filter(|s| s.ended.is_none())
            .any(|s| !s.owns_session)
    );
    fs::write(b.layout.stopping(b.file.id), "").unwrap();
    b.engine.stop_and_confirm(&b.tree(), Duration::from_secs(20)).unwrap();
    wait_for_end(&mut first);
    wait_for_end(&mut second);
}

fn link_request(b: &Bottle) {
    fs::write(b.layout.links(b.file.id), "never").unwrap();
    let requests = b.layout.requests(b.file.id);
    let found = || -> Vec<String> {
        let entries = fs::read_dir(&requests).unwrap().map(|e| e.unwrap().path());
        entries.map(|p| fs::read_to_string(p).unwrap_or_default()).collect()
    };
    // While somebody else holds this lock, the watcher leaves the requests alone.
    let lock = fs::File::open(&requests).unwrap();
    flock(&lock, FlockOperation::NonBlockingLockExclusive).unwrap();
    let mut child = b.start("link");
    wait_until("the request", LIMIT, || found() == ["https://example.org/never-opened"]);
    drop(lock);
    wait_until("the watcher to take it", LIMIT, || found().is_empty());
    wait_for_end(&mut child);
    b.ended();
}

/// The sandbox refuses to start it. The server then waits for it for ever, and `start.exe` with it.
fn mac_program(b: &Bottle) {
    let mut child = b.command("mac").spawn().unwrap();
    wait_until("start.exe", LIMIT, || b.running("start.exe") == 1);
    std::thread::sleep(Duration::from_secs(1));
    let session = b.engine.session(&b.tree()).unwrap().unwrap();
    // The programs end, but not the session.
    for p in session
        .processes
        .iter()
        .filter(|p| ["cmd.exe", "start.exe"].iter().any(|n| p.image.contains(n)))
    {
        send(p.pid, libc::SIGKILL);
    }
    wait_for_end(&mut child);
    b.ended();
}

/// In the session of another program. Its watcher stays for the log until the last program that prints into it has ended.
fn program_left_behind(b: &Bottle) {
    let mut first = b.start("hangs");
    let mut second = b.start("leaves");
    wait_for_end(&mut second);
    assert!(!b.ended().owns_session);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!((b.running("ping"), b.watchers().len()), (2, 2));
    wait_until("the last program", LIMIT, || b.running("ping") == 1);
    wait_until("the second watcher to end", Duration::from_secs(10), || {
        b.watchers().len() == 1
    });
    fs::write(b.layout.stopping(b.file.id), "").unwrap();
    b.engine.stop_and_confirm(&b.tree(), Duration::from_secs(20)).unwrap();
    wait_for_end(&mut first);
}

fn stopped_by_app(b: &Bottle) {
    let mut child = b.start("hangs");
    fs::write(b.layout.stopping(b.file.id), "").unwrap();
    let start = Instant::now();
    b.engine.stop_and_confirm(&b.tree(), Duration::from_secs(20)).unwrap();
    let stopped = start.elapsed();
    drop(b.store.lock_exclusive(b.file.id, Duration::from_secs(5)).unwrap());
    println!("  stopped after {stopped:?}, free after {:?}", start.elapsed());
    wait_for_end(&mut child);
    assert_eq!(b.ended().outcome, Outcome::Stopped);
}

fn stopped_at_start(b: &Bottle) {
    let count = b.sessions().len();
    let mut child = b.command("hangs").spawn().unwrap();
    wait_until("the watcher", LIMIT, || b.sessions().len() > count);
    // There is no server yet that could be told to end.
    fs::write(b.layout.stopping(b.file.id), "").unwrap();
    b.engine.stop_and_confirm(&b.tree(), Duration::from_secs(20)).unwrap();
    wait_for_end(&mut child);
    assert_eq!(b.ended().outcome, Outcome::Stopped);
}

fn opened_again(b: &Bottle) {
    b.run("exits");
    b.ended();
    b.store
        .update(b.file.id, &mut |file| {
            file.high_resolution = !file.high_resolution;
            Ok(())
        })
        .unwrap();
    assert!(
        b.engine.session(&b.tree()).unwrap().is_some(),
        "the old session should still wait"
    );
    let start = Instant::now();
    assert_eq!(b.run("exits").code(), Some(7));
    println!("  second start and end: {:?}", start.elapsed());
    assert!(b.ended().owns_session);
    b.wait_for_nobody();
    let registry = fs::read_to_string(b.tree().join("user.reg")).unwrap();
    assert!(registry.contains("\"LogPixels\"=dword:000000c0"));
}

fn killed_watcher(b: &Bottle) {
    let mut child = b.start("counts");
    let watcher = b.watcher();
    send(watcher, libc::SIGKILL);
    wait_until("another watcher", LIMIT, || b.watchers().iter().any(|w| *w != watcher));
    wait_for_end(&mut child);
    assert_ne!(b.ended().outcome, Outcome::Running);
    b.wait_for_nobody();

    let mut child = b.start("counts");
    let watcher = b.watcher();
    for pid in [parent(watcher), watcher] {
        send(pid, libc::SIGKILL);
    }
    // It prints several more lines, which nobody reads.
    let status = wait_for_end(&mut child);
    assert_eq!(
        status.code(),
        Some(0),
        "the program did not survive its watcher: {status}"
    );
    let session = b.sessions().remove(0);
    assert_eq!((session.ended, session.outcome), (None, Outcome::Running));
}

fn killed_program(b: &Bottle) {
    let mut child = b.start("parent");
    wait_until("its children", LIMIT, || b.running("ping") == 2);
    child.kill().unwrap();
    wait_for_end(&mut child);
    assert_eq!(b.ended().outcome, Outcome::Stopped);
}

fn killed_server(b: &Bottle) {
    let mut child = b.start("hangs");
    send(b.engine.session(&b.tree()).unwrap().unwrap().server_pid, libc::SIGKILL);
    println!("  {}", wait_for_end(&mut child));
    println!("  {:?}", b.ended().outcome);
}
