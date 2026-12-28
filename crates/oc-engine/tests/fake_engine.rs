//! The adapter with the fake engine: real processes in the real sandbox, started by the real helper.

use oc_engine::{Mach9, server_base, setup};
use oc_model::*;
use oc_testkit::{
    Behaviour, TestHome,
    behaviour::{Spawn, Write},
    wait_until, write_program,
};
use std::{
    collections::BTreeSet,
    fs,
    io::Write as _,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(20);
/// For commands that the test itself ends: without it, a failed assertion would wait for them for ever.
const PATIENCE: Option<Duration> = Some(Duration::from_secs(90));

/// The file that the server of this tree keeps locked.
fn lock_of(tree: &Path) -> PathBuf {
    let meta = fs::metadata(tree).unwrap();
    server_base().join(format!("server-{:x}-{:x}/lock", meta.dev(), meta.ino()))
}

struct Quiet;
impl Progress for Quiet {
    fn report(&self, _: Step, _: u64, _: Option<u64>) {}
}

struct Fake {
    home: TestHome,
    engine: Mach9,
}

impl Fake {
    fn new() -> Self {
        let home = TestHome::new();
        home.with_helper();
        let folder = home.with_fake_engine();
        let engine = Mach9::with_engine(home.layout.clone(), oc_testkit::engine_id(), server_base(), folder);
        Self { home, engine }
    }
    fn bottle(&self, name: &str) -> (BottleFile, PathBuf) {
        let b = oc_testkit::bottle(name);
        let l = &self.home.layout;
        let tree = self.home.tree(b.id, 1);
        fs::create_dir_all(l.requests(b.id)).unwrap();
        fs::create_dir_all(l.program_files(&b.files_folder)).unwrap();
        fs::write(l.rules(b.id), self.engine.rules_text(&b).unwrap()).unwrap();
        (b, tree)
    }
    fn plan(&self, b: &BottleFile, name: &str, behaviour: &Behaviour) -> LaunchPlan {
        write_program(&self.home.layout.tree(b.id, 1).join("drive_c").join(name), behaviour);
        self.engine.plan_command(b, 1, &[format!("C:\\{name}")], &[]).unwrap()
    }
    fn wait_for(&self, tree: &Path, name: &str) -> Session {
        let mut found = None;
        wait_until(name, LIMIT, || {
            found = self.engine.session(tree).unwrap();
            found
                .as_ref()
                .is_some_and(|s| s.processes.iter().any(|p| p.image.ends_with(name)))
        });
        found.unwrap()
    }
    fn set_up(&self) {
        setup::set_up_given(&self.engine, &Quiet, &CancelToken::default()).unwrap();
    }
    fn is_empty(&self, tree: &Path) -> bool {
        self.engine.session(tree).unwrap().is_none() && self.no_process(tree)
    }
    fn no_process(&self, tree: &Path) -> bool {
        let engine = self.home.layout.engine(self.engine.id());
        oc_proc::processes_of(&engine, tree).unwrap().is_empty()
    }
}

#[test]
fn exit_code_and_output() {
    let f = Fake::new();
    let (b, tree) = f.bottle("One");
    let behaviour = Behaviour {
        prints: Some("héllo\n".into()),
        exit: 3010,
        ..Behaviour::default()
    };
    let done = f.engine.run(&f.plan(&b, "a.exe", &behaviour), Some(LIMIT)).unwrap();
    assert_eq!(done.exit, 3010 & 0xff);
    assert!(done.output.contains("héllo"), "{}", done.output);
    f.engine.stop_and_confirm(&tree, LIMIT).unwrap();
    assert!(f.is_empty(&tree));
    // Neither plans nor anything else stays behind.
    assert_eq!(fs::read_dir(f.home.layout.support.join("work")).unwrap().count(), 0);
}

#[test]
fn a_support_folder_behind_a_link() {
    let mut f = Fake::new();
    let link = f.home.layout.home.join("link");
    std::os::unix::fs::symlink(f.home.layout.support.parent().unwrap(), &link).unwrap();
    let layout = Layout::inside(&link);
    let folder = layout.engine(f.engine.id());
    f.engine = Mach9::with_engine(layout, f.engine.id().clone(), server_base(), folder);
    let (b, tree) = f.bottle("One");
    f.engine.apply_settings(&b, 1).unwrap();
    let done = f
        .engine
        .run(&f.plan(&b, "a.exe", &Behaviour::exits(7)), PATIENCE)
        .unwrap();
    assert_eq!(done.exit, 7);
    f.engine.stop_and_confirm(&tree, LIMIT).unwrap();
    assert!(f.is_empty(&tree));
}

#[test]
fn settings_are_written_once() {
    let f = Fake::new();
    let (mut b, tree) = f.bottle("One");
    f.engine.apply_settings(&b, 1).unwrap();
    let reg = || fs::read_to_string(tree.join("user.reg")).unwrap();
    for value in [
        "\"RetinaMode\"=\"N\"",
        "\"LogPixels\"=dword:00000060",
        "\"ShowCrashDialog\"=dword:00000000",
        "open-url\"",
    ] {
        assert!(reg().contains(value), "{value} in {}", reg());
    }
    assert!(f.is_empty(&tree));

    // Without the helper nothing can start, so nothing did.
    fs::rename(f.home.layout.helper(), f.home.layout.support.join("bin/away")).unwrap();
    let shared = f.home.layout.home.join("Music");
    fs::create_dir_all(&shared).unwrap();
    b.folders.push(SharedFolder {
        letter: 'D',
        path: shared.clone(),
        writable: false,
    });
    f.engine.apply_settings(&b, 1).unwrap();
    assert_eq!(fs::read_link(tree.join("dosdevices/d:")).unwrap(), shared);
    b.folders.clear();
    f.engine.apply_settings(&b, 1).unwrap();
    assert!(fs::symlink_metadata(tree.join("dosdevices/d:")).is_err());
    b.high_resolution = true;
    assert_eq!(f.engine.apply_settings(&b, 1).unwrap_err().code, Code::HelperMissing);

    fs::rename(f.home.layout.support.join("bin/away"), f.home.layout.helper()).unwrap();
    f.engine.apply_settings(&b, 1).unwrap();
    assert!(reg().contains("\"RetinaMode\"=\"Y\"") && reg().contains("\"LogPixels\"=dword:000000c0"));
    assert!(f.is_empty(&tree));
}

#[test]
fn a_running_bottle_keeps_its_settings_and_its_neighbour() {
    let f = Fake::new();
    let ((a, tree_a), (b, tree_b)) = (f.bottle("One"), f.bottle("Two"));
    let (plan_a, plan_b) = (
        f.plan(&a, "a.exe", &Behaviour::hangs()),
        f.plan(&b, "b.exe", &Behaviour::hangs()),
    );
    thread::scope(|s| {
        let first = s.spawn(|| f.engine.run(&plan_a, PATIENCE));
        let second = s.spawn(|| f.engine.run(&plan_b, PATIENCE));
        let session = f.wait_for(&tree_a, "a.exe");
        f.wait_for(&tree_b, "b.exe");
        assert!(
            session
                .processes
                .iter()
                .any(|p| p.pid == session.server_pid && p.system)
        );
        assert!(!session.processes.iter().any(|p| p.image.ends_with("b.exe")));
        assert_eq!(f.engine.apply_settings(&a, 1).unwrap_err().code, Code::BottleBusy);
        f.engine.stop_and_confirm(&tree_a, LIMIT).unwrap();
        // Ended from outside: that is no error of the engine.
        assert_ne!(first.join().unwrap().unwrap().exit, 0);
        assert!(f.is_empty(&tree_a));
        f.wait_for(&tree_b, "b.exe");
        f.engine.stop_and_confirm(&tree_b, LIMIT).unwrap();
        second.join().unwrap().unwrap();
    });
}

#[test]
fn a_stubborn_program_is_killed() {
    let f = Fake::new();
    let (b, tree) = f.bottle("One");
    let plan = f.plan(
        &b,
        "a.exe",
        &Behaviour {
            ignore_term: true,
            spawn: vec![Spawn {
                at_start: true,
                behaviour: Some(Behaviour {
                    // Until then `a.exe` waits for this program to have started.
                    sleep_ms: 300,
                    writes: vec![Write::from(r"C:\ready.txt")],
                    ..Behaviour::default()
                }),
                ..Spawn::default()
            }],
            ..Behaviour::hangs()
        },
    );
    thread::scope(|s| {
        let running = s.spawn(|| f.engine.run(&plan, PATIENCE));
        // Before that it is not stubborn yet.
        wait_until("the program's file", LIMIT, || tree.join("drive_c/ready.txt").exists());
        f.engine.stop_and_confirm(&tree, LIMIT).unwrap();
        assert!(f.is_empty(&tree));
        assert_eq!(running.join().unwrap().unwrap().exit, 128 + 9);
    });
}

#[test]
fn a_stop_tells_whether_the_registry_was_saved() {
    let f = Fake::new();
    let (b, tree) = f.bottle("One");
    let plan = f.plan(&b, "a.exe", &Behaviour::hangs());
    let run = |stop: &dyn Fn() -> bool| {
        thread::scope(|s| {
            let running = s.spawn(|| f.engine.run(&plan, PATIENCE));
            f.wait_for(&tree, "a.exe");
            let saved = stop();
            assert!(f.is_empty(&tree));
            let _ = running.join().unwrap();
            saved
        })
    };
    // A server that never gets to the end of it: nobody reads what it writes there first.
    let stuck = || {
        let pipe = tree.join("system.reg.tmp");
        let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
        // SAFETY: a plain system call with a valid string.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let saved = f.engine.stop_and_save(&tree, Duration::from_secs(1)).unwrap();
        fs::remove_file(pipe).unwrap();
        saved
    };
    assert!(!run(&stuck));
    assert!(f.engine.stop_and_save(&tree, LIMIT).unwrap(), "nothing runs");

    let saves = || {
        // A clean-up took parts of the engine while a program runs, and a program its lock.
        fs::remove_file(lock_of(&tree)).unwrap();
        fs::remove_file(f.home.layout.engine(f.engine.id()).join("wine/bin/wineserver")).unwrap();
        f.engine.stop_and_save(&tree, LIMIT).unwrap()
    };
    assert!(run(&saves));
}

/// Does `work` in a thread like those of the app's queues: macOS gives them with most signals blocked, and every process that
/// is started from one inherits that.
fn as_the_app<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    let work = || {
        let mut blocked = 0;
        // SAFETY: plain system calls on a local value.
        unsafe {
            libc::sigfillset(&mut blocked);
            assert_eq!(
                libc::pthread_sigmask(libc::SIG_BLOCK, &blocked, std::ptr::null_mut()),
                0
            );
        }
        work()
    };
    thread::scope(|s| s.spawn(work).join().unwrap())
}

#[test]
fn a_stop_is_heard_whoever_has_started_the_engine() {
    let f = Fake::new();
    let (b, tree) = f.bottle("One");
    let plan = f.plan(&b, "a.exe", &Behaviour::hangs());
    thread::scope(|s| {
        let running = s.spawn(|| as_the_app(|| f.engine.run(&plan, PATIENCE)));
        f.wait_for(&tree, "a.exe");
        let begun = Instant::now();
        assert!(f.engine.stop_and_save(&tree, LIMIT).unwrap(), "the registry is lost");
        assert!(begun.elapsed() < Duration::from_secs(4), "it did not go at once");
        assert!(f.is_empty(&tree));
        let _ = running.join().unwrap();
    });
}

#[test]
fn a_server_that_hears_nothing_still_saves() {
    let f = Fake::new();
    let (b, tree) = f.bottle("One");
    let mut plan = f.plan(&b, "a.exe", &Behaviour::hangs());
    plan.env.insert("OC_FAKE_DEAF".into(), "1".into());
    thread::scope(|s| {
        let running = s.spawn(|| f.engine.run(&plan, PATIENCE));
        f.wait_for(&tree, "a.exe");
        assert!(f.engine.stop_and_save(&tree, LIMIT).unwrap(), "the registry is lost");
        assert!(f.is_empty(&tree));
        let _ = running.join().unwrap();
    });
}

#[test]
fn a_broken_lock_does_not_protect_a_program() {
    let f = Fake::new();
    let (b, tree) = f.bottle("One");
    let plan = f.plan(&b, "a.exe", &Behaviour::hangs());
    let lock = lock_of(&tree);
    thread::scope(|s| {
        let running = s.spawn(|| f.engine.run(&plan, PATIENCE));
        f.wait_for(&tree, "a.exe");
        fs::remove_file(&lock).unwrap();
        let planted = fs::File::create(&lock).unwrap();
        rustix::fs::flock(&planted, rustix::fs::FlockOperation::LockExclusive).unwrap();
        let e = f.engine.stop_and_confirm(&tree, LIMIT).unwrap_err();
        assert_eq!(e.code, Code::DidNotStop);
        running.join().unwrap().unwrap();
        assert!(f.no_process(&tree));
        drop(planted);
        f.engine.stop_and_confirm(&tree, LIMIT).unwrap();
    });
}

#[test]
fn time_limit_and_cancel_end_the_command() {
    let f = Fake::new();
    let (b, tree) = f.bottle("One");
    let plan = f.plan(&b, "a.exe", &Behaviour::hangs());
    let start = Instant::now();
    let e = f.engine.run(&plan, Some(Duration::from_secs(1))).unwrap_err();
    assert!(e.detail.contains("took too long"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(15));
    assert!(f.is_empty(&tree));

    let cancel = CancelToken::default();
    thread::scope(|s| {
        let running = s.spawn(|| f.engine.run_until(&plan, PATIENCE, &cancel));
        f.wait_for(&tree, "a.exe");
        cancel.cancel();
        assert_eq!(running.join().unwrap().unwrap_err().code, Code::Cancelled);
    });
    assert!(f.is_empty(&tree));
    assert_eq!(
        f.engine.run_until(&plan, PATIENCE, &cancel).unwrap_err().code,
        Code::Cancelled
    );
}

#[test]
fn a_program_left_running_does_not_hold_the_output() {
    let f = Fake::new();
    let (b, tree) = f.bottle("One");
    let parent = Behaviour {
        spawn: vec![Spawn {
            behaviour: Some(Behaviour::hangs()),
            ..Spawn::default()
        }],
        ..Behaviour::default()
    };
    let start = Instant::now();
    f.engine.run(&f.plan(&b, "a.exe", &parent), Some(LIMIT)).unwrap();
    assert!(start.elapsed() < Duration::from_secs(10));
    f.engine.stop_and_confirm(&tree, LIMIT).unwrap();
}

#[test]
fn without_its_sandbox_nothing_starts() {
    let f = Fake::new();
    let (b, tree) = f.bottle("One");
    let plan = f.plan(
        &b,
        "a.exe",
        &Behaviour {
            writes: vec![Write::from(r"C:\ran.txt")],
            ..Behaviour::default()
        },
    );
    fs::remove_dir(f.home.layout.requests(b.id)).unwrap();
    assert_eq!(f.engine.run(&plan, Some(LIMIT)).unwrap_err().code, Code::SandboxFailed);
    assert!(!tree.join("drive_c/ran.txt").exists());
}

#[test]
fn check_and_stop_without_a_tree() {
    let f = Fake::new();
    f.engine.check().unwrap();
    f.engine
        .stop_and_confirm(Path::new("/nonexistent/tree"), LIMIT)
        .unwrap();
    assert!(f.engine.session(Path::new("/nonexistent/tree")).unwrap().is_none());
    fs::remove_dir_all(
        f.home
            .layout
            .engine(f.engine.id())
            .join("wine/wine.app/Contents/SharedSupport/wine/share/wine/mono"),
    )
    .unwrap();
    assert_eq!(f.engine.check().unwrap_err().code, Code::EngineDamaged);
    fs::remove_file(f.home.layout.engine(f.engine.id()).join("wine/bin")).unwrap();
    assert_eq!(f.engine.check().unwrap_err().code, Code::EngineMissing);
}

#[test]
fn a_template_is_complete_and_stopped() {
    let f = Fake::new();
    let l = &f.home.layout;
    let template = l.template(f.engine.id());
    fs::remove_dir_all(&template).unwrap();
    fs::remove_file(l.engine_ready(f.engine.id())).unwrap();

    // What an interrupted call leaves: a folder, and programs that still run in it.
    let left = l.support.join("work").join(format!("template-{}", f.engine.id().0));
    let (b, _) = f.bottle("One");
    let tree = left.join("tree");
    oc_testkit::tree::create(&tree).unwrap();
    fs::create_dir_all(left.join("requests")).unwrap();
    fs::write(left.join("rules.txt"), "").unwrap();
    write_program(&tree.join("drive_c/old.exe"), &Behaviour::hangs());
    let mut plan = f.engine.plan_command(&b, 1, &[r"C:\old.exe".into()], &[]).unwrap();
    let old = l.tree(b.id, 1).to_str().unwrap().to_owned();
    for value in plan.env.values_mut() {
        *value = value.replace(&old, tree.to_str().unwrap());
    }
    plan.cwd = tree.join("drive_c");
    plan.sandbox.tree = tree.clone();
    plan.sandbox.rules = left.join("rules.txt");
    plan.sandbox.requests = left.join("requests");
    plan.sandbox.read_write.clear();
    plan.env.insert(
        "WINE_COMPATDB_FILE".into(),
        left.join("rules.txt").to_str().unwrap().into(),
    );
    thread::scope(|s| {
        let running = s.spawn(|| f.engine.run(&plan, PATIENCE));
        f.wait_for(&tree, "old.exe");
        f.set_up();
        running.join().unwrap().unwrap();
    });

    assert!(l.engine_ready(f.engine.id()).is_file());
    assert!(f.is_empty(&template));
    assert!(!oc_testkit::tree::server_folder(&template).unwrap().exists());
    assert!(!left.exists());
    assert!(!template.join("drive_c/old.exe").exists());
    let links: BTreeSet<_> = fs::read_dir(template.join("dosdevices"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(links, ["c:", "y:"].map(Into::into).into());
    assert!(template.join("drive_c/windows/mono/mono-2.0/version").is_file());
    assert_eq!(
        f.engine.create_template(&template, &Quiet).unwrap_err().code,
        Code::Internal
    );

    // A new bottle needs nothing written.
    let (b, tree) = f.bottle("Two");
    fs::remove_dir_all(&tree).unwrap();
    fs::rename(&template, &tree).unwrap();
    fs::remove_file(l.helper()).unwrap();
    f.engine.apply_settings(&b, 1).unwrap();
}

#[test]
fn a_damaged_template_is_built_again() {
    let f = Fake::new();
    f.set_up();
    let cmd = f
        .home
        .layout
        .template(f.engine.id())
        .join("drive_c/windows/syswow64/cmd.exe");
    fs::remove_file(&cmd).unwrap();
    f.set_up();
    assert!(cmd.is_file());
}

#[test]
fn an_older_template_is_built_again() {
    let f = Fake::new();
    let l = &f.home.layout;
    let ready = l.engine_ready(f.engine.id());
    f.set_up();
    assert_eq!(fs::read_to_string(&ready).unwrap(), setup::ready_mark());
    let old = l.template(f.engine.id()).join("drive_c/old.txt");
    fs::write(&old, "").unwrap();
    f.set_up();
    assert!(old.exists(), "a template of this version stays");
    // Before templates had numbers.
    fs::write(&ready, &setup::downloads()[0].sha256).unwrap();
    f.set_up();
    assert!(!old.exists());
    assert_eq!(fs::read_to_string(&ready).unwrap(), setup::ready_mark());
}

#[test]
fn a_cancelled_template_leaves_nothing() {
    let f = Fake::new();
    let l = &f.home.layout;
    let template = l.template(f.engine.id());
    fs::remove_dir_all(&template).unwrap();
    let cancel = CancelToken::default();
    struct AtStep<'a>(&'a CancelToken);
    impl Progress for AtStep<'_> {
        fn report(&self, _: Step, done: u64, _: Option<u64>) {
            if done == 5 {
                self.0.cancel();
            }
        }
    }
    let e = setup::set_up_given(&f.engine, &AtStep(&cancel), &cancel).unwrap_err();
    assert_eq!(e.code, Code::Cancelled);
    assert!(!template.exists());
    assert_eq!(fs::read_dir(l.support.join("work")).unwrap().count(), 0);
}

/// Programs in Windows do not say that the disk is full.
#[test]
fn a_template_that_the_disk_has_no_room_for_says_so() {
    let f = Fake::new();
    let l = &f.home.layout;
    fs::remove_dir_all(l.template(f.engine.id())).unwrap();
    let disk = SmallDisk::at(&l.support.join("work"));
    struct FillsUp<'a>(&'a Path);
    impl Progress for FillsUp<'_> {
        fn report(&self, _: Step, done: u64, _: Option<u64>) {
            if done == 0 {
                fill(self.0);
            }
        }
    }
    let e = setup::set_up_given(&f.engine, &FillsUp(&disk.0), &CancelToken::default()).unwrap_err();
    assert_eq!(
        (e.code, e.params["need"].as_str()),
        (Code::DiskFull, "1\u{a0}GB"),
        "{e}"
    );
    assert!(e.params.contains_key("free"));
    assert!(!l.template(f.engine.id()).exists());
}

/// A disk of its own in the place of a folder.
struct SmallDisk(PathBuf);
impl SmallDisk {
    fn at(folder: &Path) -> Self {
        let image = folder.with_extension("dmg");
        let hdiutil = |arguments: &[&str], last: &[&Path]| {
            let mut command = Command::new("/usr/bin/hdiutil");
            command.args(arguments).args(last).output().unwrap().status.success()
        };
        // Refused with "Resource busy" when several disks are made at once.
        let create = ["create", "-size", "40m", "-volname", "OCTEST", "-fs", "APFS"];
        wait_until("a new disk", PATIENCE.unwrap(), || hdiutil(&create, &[&image]));
        assert!(hdiutil(&["attach", "-nobrowse", "-mountpoint"], &[folder, &image]));
        Self(folder.into())
    }
}
impl Drop for SmallDisk {
    fn drop(&mut self) {
        let detach = ["detach", "-quiet", "-force"];
        let _ = Command::new("/usr/bin/hdiutil").args(detach).arg(&self.0).status();
    }
}
/// Until nothing more fits.
fn fill(disk: &Path) {
    let mut file = fs::File::create(disk.join("filler")).unwrap();
    for size in [1 << 20, 1 << 12] {
        while file.write_all(&vec![1; size]).is_ok() {}
    }
}

/// Its links lead into the earlier engine's folder, where the sandbox lets no program read.
#[test]
fn a_tree_goes_on_with_another_version_of_the_engine() {
    use std::os::unix::fs::MetadataExt;

    let mut f = Fake::new();
    let (b, tree) = f.bottle("One");
    f.engine.apply_settings(&b, 1).unwrap();
    let mono = || fs::read_link(tree.join("drive_c/windows/mono/mono-2.0")).unwrap();
    let begun = tree.join(".opencross-refresh");
    let layout = &f.home.layout;
    let old = layout.engine(f.engine.id());
    assert!(mono().starts_with(&old));

    let id = EngineId("fake-2".into());
    let new = layout.engine(&id);
    fs::rename(&old, &new).unwrap();
    // Without its date Wine finds nothing to refresh, and neither do we.
    fs::write(new.join("wine/share/wine/wine.inf"), "").unwrap();
    assert!(fs::read_dir(mono()).is_err());
    f.engine = Mach9::with_engine(layout.clone(), id, server_base(), new.clone());
    f.engine.apply_settings(&b, 1).unwrap();
    assert!(mono().starts_with(&new) && fs::read_dir(mono()).is_ok());
    assert!(!begun.exists() && f.is_empty(&tree));

    // Interrupted: Wine has written the new date at the beginning and would never look again.
    let date = fs::metadata(new.join("wine/share/wine/wine.inf")).unwrap().mtime();
    fs::write(tree.join(".update-timestamp"), date.to_string()).unwrap();
    fs::write(&begun, "").unwrap();
    f.engine.apply_settings(&b, 1).unwrap();
    assert!(!begun.exists() && !tree.join(".update-timestamp").exists());
}
