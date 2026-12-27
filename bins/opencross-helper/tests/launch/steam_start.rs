//! A Steam that does not get to its window. No app is open here: the watcher alone closes it and opens it again.

use crate::{Bottle, bottle};
use oc_model::*;
use oc_testkit::{Behaviour, behaviour::Spawn, wait_until, write_program};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// The stand-in counts as hanging after 12 seconds. The rest is for a Mac with a lot of other work.
const LONG: Duration = Duration::from_secs(240);
/// Longer than every limit there is for the stand-in. What must not happen gets the time to happen.
const WHILE: Duration = Duration::from_secs(40);
/// The program has begun, and knows what it is to do.
const HERE: &str = "waits for ever";
const LOST: &str =
    "01a4:err:virtual:virtual_setup_exception nested exception on signal stack addr 0x1 stack 0x2\nwaits for ever\n";
const FOLDER: &str = r"C:\Program Files\Fixture";

fn hangs() -> Behaviour {
    Behaviour {
        prints: Some(format!("{HERE}\n")),
        ..Behaviour::hangs()
    }
}

fn hangs_after_a_lost_thread() -> Behaviour {
    Behaviour {
        prints: Some(LOST.into()),
        ..Behaviour::hangs()
    }
}

/// Its window belongs to another program, as with the real one.
fn works() -> Behaviour {
    let window = Behaviour {
        window: true,
        ..Behaviour::hangs()
    };
    starts("steamwebhelper.exe", window)
}

fn starts(program: &str, behaviour: Behaviour) -> Behaviour {
    Behaviour {
        spawn: vec![Spawn {
            path: Some(format!("{FOLDER}\\{program}")),
            args: vec![],
            at_start: true,
            behaviour: Some(behaviour),
        }],
        ..Behaviour::hangs()
    }
}

struct Steam {
    b: Bottle,
}

impl Steam {
    fn new(behaviour: &Behaviour) -> Self {
        let b = bottle(Behaviour::hangs());
        let to_steam = &mut |bottle: &mut BottleFile| {
            bottle.kind = BottleKind::Steam;
            let p = &mut bottle.programs[0];
            p.class = ProgramClass::App;
            p.target = Target::Windows {
                path: format!("{FOLDER}\\steam.exe"),
            };
            Ok(())
        };
        b.store.update(b.id, to_steam).unwrap();
        let s = Self { b };
        s.becomes(behaviour);
        s
    }

    /// From the next start on.
    fn becomes(&self, behaviour: &Behaviour) {
        let file = self.b.fixture().with_file_name("steam.exe");
        let new = file.with_extension("new");
        write_program(&new, behaviour);
        fs::rename(new, file).unwrap();
    }

    /// The oldest first.
    fn sessions(&self) -> Vec<SessionFile> {
        let mut all = self.b.sessions();
        all.sort_by_key(|s| s.main_start);
        all
    }

    fn wait(&self, what: &str, is_so: impl Fn(&[SessionFile]) -> bool) -> Vec<SessionFile> {
        let mut all = self.sessions();
        let end = Instant::now() + LONG;
        while !is_so(&all) {
            assert!(Instant::now() < end, "waited for {what}: {all:#?}");
            thread::sleep(Duration::from_millis(20));
            all = self.sessions();
        }
        all
    }

    /// Looks for longer than any hanging Steam would stay.
    fn is_never_closed(&self) {
        let end = Instant::now() + WHILE;
        while Instant::now() < end {
            let all = self.sessions();
            let [s] = &all[..] else { panic!("{all:#?}") };
            assert!(s.ended.is_none() && !s.start.hung, "{s:#?}");
            thread::sleep(Duration::from_millis(200));
        }
    }

    fn stop(&self) {
        let b = &self.b;
        fs::write(b.layout().stopping(b.id), "").unwrap();
        b.engine.stop_and_confirm(&b.tree(), LONG).unwrap();
        wait_until("every process to end", LONG, || {
            oc_testkit::processes_in(&b.layout().support).is_empty()
        });
    }
}

#[test]
fn a_steam_that_hangs_is_opened_again_as_it_was() {
    let s = Steam::new(&hangs());
    let mut first = s.b.command(&["--steam-app", "70"]).spawn().unwrap();
    s.b.wait_for_line(HERE);
    s.becomes(&works());
    let all = s.wait("the second start", |all| all.len() == 2 && all[1].window_seen);
    let (old, new) = (&all[0], &all[1]);
    assert!(old.start.hung && !old.start.again, "{old:#?}");
    assert_eq!(
        (old.outcome, old.acknowledged),
        (Outcome::NoWindow, true),
        "nobody is told"
    );
    assert!(
        new.start.again && !new.start.hung && new.start.opening == old.start.opening,
        "{new:#?}"
    );
    assert!(s.b.log(new).contains(r#""-applaunch", "70""#), "{}", s.b.log(new));
    first.wait().unwrap();
    // It stays, for all that it does nothing any more.
    thread::sleep(WHILE);
    let all = s.sessions();
    assert!(
        all.len() == 2 && all[1].ended.is_none() && all[1].start.stalled.is_none(),
        "{all:#?}"
    );
    s.stop();
    assert_eq!(s.sessions()[1].outcome, Outcome::Stopped);
}

#[test]
fn after_a_second_hang_the_person_decides() {
    let s = Steam::new(&hangs_after_a_lost_thread());
    let mut first = s.b.start();
    let asked = |all: &[SessionFile]| all.len() == 2 && all[1].start.stalled == Some(Stall::Quiet);
    s.wait("the question", asked);
    first.wait().unwrap();
    let end = Instant::now() + WHILE;
    while Instant::now() < end {
        let all = s.sessions();
        assert!(asked(&all) && all[1].ended.is_none(), "{all:#?}");
        thread::sleep(Duration::from_millis(200));
    }
    s.stop();
    let all = s.sessions();
    assert_eq!((all.len(), all[1].outcome), (2, Outcome::Stopped));
    assert_eq!(all[1].start.stalled, None);

    // The person opens it again. That is a new beginning, with one more try.
    s.becomes(&hangs_after_a_lost_thread());
    let mut third = s.b.start();
    s.wait("the fourth start", |all| all.len() == 4 && all[2].start.hung);
    third.wait().unwrap();
    s.stop();
}

/// One of Steam's own logs, which grows for as long as `moves` says.
struct Log {
    moves: Arc<AtomicBool>,
    ends: Arc<AtomicBool>,
    writer: Option<thread::JoinHandle<()>>,
}
impl Log {
    /// `line` is the first one, and all that follow say it with a number.
    fn new(s: &Steam, name: &str, line: &'static str) -> Self {
        let logs = s.b.fixture().with_file_name("logs");
        fs::create_dir_all(&logs).unwrap();
        let mut log = fs::File::create(logs.join(name)).unwrap();
        writeln!(log, "[2026-12-26 14:24:04] {line}").unwrap();
        let (moves, ends) = (Arc::new(AtomicBool::new(true)), Arc::<AtomicBool>::default());
        let writer = thread::spawn({
            let (moves, ends) = (moves.clone(), ends.clone());
            move || {
                let mut kb = 0;
                while !ends.load(Ordering::SeqCst) {
                    if moves.load(Ordering::SeqCst) {
                        kb += 12;
                        writeln!(log, "[2026-12-26 14:24:04] {line} ({kb} of 256,733 KB)").unwrap();
                    }
                    thread::sleep(Duration::from_millis(300));
                }
            }
        });
        Self {
            moves,
            ends,
            writer: Some(writer),
        }
    }
    fn moves(&self, moves: bool) {
        self.moves.store(moves, Ordering::SeqCst);
    }
}
impl Drop for Log {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::SeqCst);
        let _ = self.writer.take().map(thread::JoinHandle::join);
    }
}

/// A slow connection. Even a lost thread changes nothing about that.
#[test]
fn an_update_is_never_closed() {
    let s = Steam::new(&hangs_after_a_lost_thread());
    let update = Log::new(&s, "bootstrap_log.txt", "Downloading update");
    let mut launch = s.b.start();
    s.b.wait_for_line(HERE);
    s.is_never_closed();
    s.wait("no question", |all| all[0].start.stalled.is_none());
    update.moves(false);
    s.wait("the question", |all| all[0].start.stalled == Some(Stall::Updating));
    s.is_never_closed();
    // The connection is back.
    update.moves(true);
    s.wait("the question to go", |all| all[0].start.stalled.is_none());
    s.stop();
    launch.wait().unwrap();
    assert_eq!(s.sessions().len(), 1);
}

/// Steam is through with its update and goes on working, but the part of it that draws its window does not.
#[test]
fn a_window_that_is_overdue_is_not_waited_for() {
    let s = Steam::new(&starts("steamwebhelper.exe", hangs()));
    let _work = Log::new(&s, "bootstrap_log.txt", "Verification complete");
    let mut first = s.b.start();
    s.b.wait_for_line(HERE);
    s.becomes(&works());
    let all = s.wait("the second start", |all| all.len() == 2 && all[1].window_seen);
    assert!(all[0].start.hung && all[1].start.again, "{all:#?}");
    first.wait().unwrap();
    s.stop();
}

/// Steam starts a game while it shows nothing of its own.
#[test]
fn a_steam_with_a_game_is_left_alone() {
    let s = Steam::new(&Behaviour {
        prints: Some(LOST.into()),
        ..starts(r"steamapps\common\Half\half.exe", Behaviour::hangs())
    });
    let mut launch = s.b.start();
    s.b.wait_for_line(HERE);
    s.is_never_closed();
    assert_eq!(s.sessions()[0].start.stalled, None);
    s.stop();
    launch.wait().unwrap();
}

/// Whatever the watcher was doing at that moment: Steam is opened again, and only once.
#[test]
fn a_killed_watcher_changes_nothing() {
    for wait in [0, 60, 250, 1000] {
        let s = Steam::new(&hangs_after_a_lost_thread());
        let mut first = s.b.start();
        s.b.wait_for_line(HERE);
        s.becomes(&works());
        s.wait("the hang", |all| all.first().is_some_and(|s| s.start.hung));
        thread::sleep(Duration::from_millis(wait));
        for watcher in s.b.watchers() {
            // SAFETY: a plain system call, for a process of this test. It may have ended by now.
            unsafe { libc::kill(watcher, libc::SIGKILL) };
        }
        let up = |all: &[SessionFile]| all.len() == 2 && all[1].window_seen && all[0].ended.is_some();
        let all = s.wait("the second start", up);
        assert!(all[1].ended.is_none() && all[1].start.again, "after {wait}: {all:#?}");
        first.wait().unwrap();
        s.stop();
        assert_eq!(s.sessions().len(), 2, "after {wait}");
    }
}

/// The first watcher was killed when it had written down how this start ended, and before it opened Steam again.
#[test]
fn another_watcher_opens_what_was_left_closed() {
    let s = Steam::new(&hangs());
    let mut first = s.b.start();
    s.b.wait_for_line(HERE);
    s.stop();
    first.wait().unwrap();
    s.b.wait_for_nobody();
    let mut old = s.sessions().remove(0);
    old.start.hung = true;
    (old.outcome, old.acknowledged) = (Outcome::NoWindow, true);
    s.b.store.save_session(s.b.id, &old).unwrap();
    fs::remove_file(s.b.layout().stopping(s.b.id)).unwrap();
    s.becomes(&works());
    let watch = || {
        let mut command = Command::new(s.b.layout().helper());
        command.env_clear().stdin(Stdio::null()).stdout(Stdio::null());
        command.args(["watch", "--again", "--owns-session", "--tree", "1"]);
        for (name, value) in [
            ("--bottle", s.b.id.to_string()),
            ("--program", s.b.program.to_string()),
            ("--main", old.main_pid.to_string()),
            ("--main-start", old.main_start.to_string()),
            ("--opening", old.start.opening.to_string()),
            ("--log", old.log.display().to_string()),
        ] {
            command.args([name, &value]);
        }
        assert!(command.status().unwrap().success());
    };
    watch();
    let all = s.wait("the second start", |all| all.len() == 2 && all[1].window_seen);
    assert!(
        all[1].start.again && all[1].start.opening == old.start.opening,
        "{all:#?}"
    );
    // One that comes later finds that it is done.
    watch();
    assert_eq!(s.sessions().len(), 2);
    s.stop();
}

/// The person has had enough while Steam is being closed or opened again.
#[test]
fn a_stop_ends_it() {
    for wait in [0, 60, 250, 1000] {
        let s = Steam::new(&hangs_after_a_lost_thread());
        let mut first = s.b.start();
        s.wait("the hang", |all| all.first().is_some_and(|s| s.start.hung));
        thread::sleep(Duration::from_millis(wait));
        s.stop();
        first.wait().unwrap();
        // Nobody is left who could open anything.
        let all = s.sessions();
        assert!(
            all.len() <= 2 && all.iter().all(|s| s.ended.is_some()),
            "after {wait}: {all:#?}"
        );
    }
}

/// It shows nothing on purpose.
#[test]
fn a_silent_steam_is_left_alone() {
    let s = Steam::new(&hangs_after_a_lost_thread());
    let silent = &mut |b: &mut BottleFile| {
        b.programs[0].args = vec!["-silent".into()];
        Ok(())
    };
    s.b.store.update(s.b.id, silent).unwrap();
    let mut launch = s.b.start();
    s.b.wait_for_line(HERE);
    s.is_never_closed();
    assert_eq!(s.sessions()[0].start.stalled, None);
    s.stop();
    launch.wait().unwrap();
}
