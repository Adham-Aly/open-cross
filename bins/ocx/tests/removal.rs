//! `remove-everything` with real processes: a program is open, and the removal itself is killed at any moment.

use oc_bottles::Store;
use oc_model::{Arch, Layout, SessionFile};
use oc_testkit::{Behaviour, Pe, built_program, fake_engine, processes_in, wait_until, write_program};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const LONG: Duration = Duration::from_secs(30);

struct Place {
    folder: TempDir,
    l: Layout,
    started: Vec<Child>,
}
impl Place {
    /// With one installed program that has saved a document.
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let bin = folder.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::copy(built_program("opencross-helper").unwrap(), bin.join("opencross-helper")).unwrap();
        fs::copy("/usr/bin/true", bin.join("opencross-launcher")).unwrap();
        fs::write(bin.join("oc-runner.exe"), Pe::new(Arch::X64).console().build()).unwrap();
        fake_engine(&folder.path().join("fake-engine")).unwrap();
        let home = folder.path().join("home");
        fs::create_dir(&home).unwrap();
        let l = Layout::inside(&home.canonicalize().unwrap());
        let place = Self {
            folder,
            l,
            started: Vec::new(),
        };
        let file = place.folder.path().join("Fx.exe");
        write_program(&file, &Behaviour::hangs());
        place.answer(&["setup"]);
        place.answer(&["install", file.to_str().unwrap()]);
        fs::write(place.document(), "mine").unwrap();
        place
    }
    fn document(&self) -> PathBuf {
        self.l.program_files("Fx").join("Documents/note.txt")
    }
    fn ocx(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(assert_cmd::cargo::cargo_bin("ocx"));
        command
            .env("OPENCROSS_HOME", self.folder.path().join("home"))
            .env("OPENCROSS_FAKE_ENGINE", self.folder.path().join("fake-engine"))
            .arg("--bin-dir")
            .arg(self.folder.path().join("bin"))
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        command
    }
    #[track_caller]
    fn answer(&self, arguments: &[&str]) -> Value {
        let done = self.ocx(arguments).output().unwrap();
        let words = String::from_utf8_lossy(&done.stdout);
        assert!(done.status.success(), "{arguments:?}: {words}");
        serde_json::from_str(&words).unwrap()
    }
    /// Opens the program as its Mac app would, but without macOS, so nothing can come to the front.
    fn open(&mut self) -> SessionFile {
        let store = Store::new(self.l.clone());
        let [bottle] = &store.list().unwrap()[..] else {
            panic!("one bottle")
        };
        let helper = Command::new(self.l.helper())
            .args(["launch", "--bottle", &bottle.id.to_string()])
            .args(["--program", &bottle.programs[0].id.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.started.push(helper);
        let engine = self.l.support.join("engines");
        let mut session = None;
        wait_until("the program", LONG, || {
            session = store
                .sessions(bottle.id)
                .unwrap()
                .into_iter()
                .find(|s| s.ended.is_none());
            session.is_some() && !processes_in(&engine).is_empty()
        });
        session.unwrap()
    }
    fn nothing_runs(&mut self) -> bool {
        // Somebody has to take note of its end.
        self.started.retain_mut(|c| c.try_wait().unwrap().is_none());
        processes_in(&self.l.support).is_empty()
    }
}
impl Drop for Place {
    /// What a failed test left running.
    fn drop(&mut self) {
        for pid in processes_in(&self.folder.path().canonicalize().unwrap()) {
            // SAFETY: only a number is passed; its program lies in this test's own folder.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        for child in &mut self.started {
            let _ = child.wait();
        }
    }
}

#[test]
fn an_open_program_ends_and_nothing_comes_back() {
    let mut place = Place::new();
    place.open();
    let view = place.answer(&["remove-everything", "--show"]);
    assert_eq!(
        (&view["running"][0], &view["with_files_bytes"]),
        (&"Fx".into(), &4.into())
    );
    assert_eq!(place.answer(&["remove-everything"]), Value::Array(Vec::new()));
    wait_until("everything to end", LONG, || place.nothing_runs());
    // A watcher that still wrote something would have done it by now.
    thread::sleep(Duration::from_secs(1));
    assert!(!place.l.support.exists() && !place.l.launchers.exists());
    assert_eq!(fs::read(place.document()).unwrap(), b"mine");
}

#[test]
fn a_removal_that_was_killed_is_finished_by_the_next_start() {
    const KILLS: u32 = 16;
    let mut place = Place::new();
    let home = place.l.support.parent().unwrap().to_path_buf();
    let saved = place.folder.path().join("saved");
    let copy = |from: &Path, to: &Path| {
        let done = Command::new("/bin/cp").arg("-cRp").arg(from).arg(to).status().unwrap();
        assert!(done.success());
    };
    copy(&home, &saved);
    let began = Instant::now();
    place.answer(&["remove-everything", "--files"]);
    let duration = began.elapsed();

    let mut finished_later = 0;
    for kill in 0..=KILLS {
        fs::remove_dir_all(&home).unwrap();
        copy(&saved, &home);
        if kill % 4 == 0 {
            place.open();
        }
        let mut removal = place.ocx(&["remove-everything", "--files"]).spawn().unwrap();
        thread::sleep(duration * kill / KILLS);
        removal.kill().unwrap();
        removal.wait().unwrap();

        let had_begun = place.l.removing(true).exists();
        finished_later += u32::from(had_begun);
        let had_ended = !place.l.settings().exists();
        let programs = place.answer(&["list"])["programs"].as_array().unwrap().len();
        assert!(!place.l.removing(true).exists());
        if had_begun || had_ended {
            assert_eq!((programs, place.document().exists()), (0, false), "kill {kill}");
            assert_eq!(fs::read_dir(place.l.bottles()).map_or(0, Iterator::count), 0);
            assert_eq!(fs::read_dir(&place.l.launchers).unwrap().count(), 0);
        } else {
            assert_eq!((programs, place.document().exists()), (1, true), "kill {kill}");
            place.answer(&["stop", "Fx"]);
        }
        wait_until("everything to end", LONG, || place.nothing_runs());
    }
    assert!(finished_later > 0, "no kill came in the middle");
}
