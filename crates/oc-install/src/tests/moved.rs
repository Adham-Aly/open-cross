//! Bottles that have gone on with a newer engine since something was installed, and those of a Mac that has a newer one.

use super::*;
use crate::fault::testing::{Fault, passed, plan};
use oc_testkit::{
    Operation,
    behaviour::Write,
    registry::{Registry, Value},
};
use std::{
    collections::BTreeSet,
    panic::{AssertUnwindSafe, catch_unwind},
    thread::sleep,
    time::SystemTime,
};

const APP: &str = "drive_c/Program Files/App";
/// The dates of files count in seconds.
const A_SECOND: Duration = Duration::from_millis(1100);

impl Bench {
    /// What `oc_recover::move_to` does with a stopped tree.
    fn moves(&self, id: BottleId) -> BottleFile {
        let (old, new) = (
            self.store.load(id).unwrap().live_tree,
            self.store.next_tree(id).unwrap(),
        );
        self.store.clone_for_engine(id, old, new).unwrap();
        let at = oc_testkit::now();
        let go_on = &mut |b: &mut BottleFile| {
            b.go_on_with(new, old, at);
            Ok(())
        };
        let b = self.store.update(id, go_on).unwrap();
        self.store.delete_tree(id, old).unwrap();
        b
    }
    fn write(&self, name: &str, text: &str) {
        fs::write(self.tree(&self.only_bottle()).join(APP).join(name), text).unwrap();
    }
    fn read(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.tree(&self.only_bottle()).join(APP).join(name)).ok()
    }
}

/// Replaces `data.pak` and brings a file of its own.
fn second_version() -> Behaviour {
    let mut update = app();
    for name in ["data.pak", "new.dat"] {
        update
            .writes
            .push(Write::from(&*format!(r"C:\Program Files\App\{name}")));
    }
    update
}

/// Installed, updated, played and moved.
fn updated_and_moved(bench: &Bench) -> BottleId {
    let id = bench.install_app(&app(), None).unwrap().bottle;
    bench.write("data.pak", "first");
    sleep(A_SECOND);
    bench.install_app(&second_version(), Some(id)).unwrap();
    sleep(A_SECOND);
    bench.write("before.sav", "level 5");
    // Copied from another computer.
    bench.write("old.sav", "level 1");
    let file = bench.tree(&bench.only_bottle()).join(APP).join("old.sav");
    let file = fs::File::options().write(true).open(file).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000))
        .unwrap();
    sleep(A_SECOND);
    bench.moves(id);
    id
}

#[test]
fn undo_brings_the_earlier_program_and_all_saves() {
    let bench = Bench::new();
    let id = updated_and_moved(&bench);
    bench.assert_sound();
    sleep(A_SECOND);
    bench.write("after.sav", "level 6");

    bench.undo(id).unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    assert_eq!((b.live_tree, b.installs_of(4), b.previous_tree), (4, 1, None));
    assert_eq!(b.moved.len(), 1);
    assert_eq!(bench.read("data.pak").unwrap(), "first");
    assert_eq!(bench.read("new.dat"), None);
    let saves = ["old.sav", "before.sav", "after.sav"].map(|name| bench.read(name).unwrap());
    assert_eq!(saves, ["level 1", "level 5", "level 6"]);
    let receipt = bench.store.receipt(id, b.programs[0].id).unwrap().unwrap();
    assert_eq!(receipt.tree, 1);
    assert_eq!(bench.undo(id).unwrap_err().code, Code::SettingRefused);

    // From here on it is as after any install. The saves that came along are known as such.
    sleep(A_SECOND);
    bench.install_app(&second_version(), Some(id)).unwrap();
    assert_eq!(bench.only_bottle().live_tree, 5);
    bench.undo(id).unwrap();
    bench.assert_sound();
    assert_eq!(bench.only_bottle().live_tree, 4);
    assert_eq!(bench.read("data.pak").unwrap(), "first");
    let copy = saved_copy(&bench, id, "Copy");
    assert!(
        ["old.sav", "before.sav", "after.sav"].iter().all(|n| copy.contains(*n)),
        "{copy:?}"
    );
}

/// The names of the files that Save a Copy takes.
fn saved_copy(bench: &Bench, id: BottleId, name: &str) -> BTreeSet<String> {
    let copy = bench.layout().home.join(name);
    bench.store.save_copy(id, &copy).unwrap();
    let (mut names, mut open) = (BTreeSet::new(), vec![copy]);
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
            match entry.file_type().unwrap().is_dir() {
                true => open.push(entry.path()),
                false => _ = names.insert(entry.file_name().into_string().unwrap()),
            }
        }
    }
    names
}

#[test]
fn what_is_the_persons_is_the_same_after_a_move() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    sleep(A_SECOND);
    bench.write("new.sav", "level 5");
    bench.write("old.sav", "level 1");
    let file = bench.tree(&bench.only_bottle()).join(APP).join("old.sav");
    let file = fs::File::options().write(true).open(file).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000))
        .unwrap();
    let look = |name: &str| {
        let goes = bench.store.what_goes(id).unwrap();
        let tree = bench.tree(&bench.only_bottle());
        let saves: Vec<_> = goes
            .saves
            .iter()
            .map(|s| (s.path.strip_prefix(&tree).unwrap().to_owned(), s.bytes))
            .collect();
        (saved_copy(&bench, id, name), saves, goes.documents, goes.left_out)
    };
    let before = look("Before");
    assert!(
        before.0.contains("old.sav") && before.0.contains("new.sav"),
        "{before:?}"
    );
    for name in ["First", "Second"] {
        sleep(A_SECOND);
        bench.moves(id);
        assert_eq!(look(name), before, "{name}");
    }
}

/// The person has chosen them, so they are the ones that stay, although they are older than what the earlier tree has.
#[test]
fn undo_takes_the_saves_along_that_were_brought_back() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let level = |level: &str| {
        bench.write("slot.sav", level);
        bench.write("scores.dat", level);
        let tree = bench.tree(&bench.only_bottle());
        let mut registry = Registry::load(&tree).unwrap();
        registry.user.set(r"Software\App", "level", Value::Text(level.into()));
        registry.save(&tree).unwrap();
        sleep(A_SECOND);
    };
    sleep(A_SECOND);
    level("1");
    let b = bench.only_bottle();
    let kind = oc_bottles::EarlierKind::BeforeMacosUpdate;
    bench.store.keep_earlier_saves(&b, &b, kind).unwrap();
    bench.moves(id);
    level("5");
    bench.install_app(&second_version(), Some(id)).unwrap();
    sleep(A_SECOND);
    level("7");
    let now = || {
        let tree = bench.tree(&bench.only_bottle());
        let set = oc_testkit::registry::value(&tree, r"HKCU\Software\App", "level");
        (bench.read("slot.sav").unwrap(), set)
    };
    let one = ("1".to_owned(), Some(Value::Text("1".into())));
    let copy = bench.store.earlier_saves(&bench.only_bottle()).unwrap().remove(0);
    bench.store.bring_earlier_saves_back(id, &copy.id).unwrap();
    assert_eq!(now(), one);
    assert_eq!(bench.recover(), []);
    bench.assert_sound();
    bench.undo(id).unwrap();
    assert_eq!(now(), one);
    bench.assert_sound();
}

/// The app was killed when the files folder had its place already. The tree that nobody names yet is the one that belongs to it.
/// Returns its number and the note about it.
fn half_brought_back(bench: &Bench, id: BottleId) -> (u32, PathBuf) {
    let b = bench.only_bottle();
    let (old, new) = (b.live_tree, bench.store.next_tree(id).unwrap());
    bench.write("slot.sav", "7");
    bench.store.clone_for_engine(id, old, new).unwrap();
    let slot = bench.layout().tree(id, new).join(APP).join("slot.sav");
    fs::write(slot, "1").unwrap();
    let files = bench.layout().program_files(&b.files_folder);
    let journal = oc_testkit::half_brought_back(&bench.layout().bottle(id), &files, (old, new));
    (new, journal)
}

#[test]
fn the_next_start_finishes_what_was_brought_back() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let (new, journal) = half_brought_back(&bench, id);
    assert_eq!(bench.recover(), []);
    assert_eq!(bench.read("slot.sav").unwrap(), "1");
    assert_eq!(bench.store.trees(id).unwrap(), [new]);
    assert!(!journal.exists());
    bench.assert_sound();
}

/// The next start could not finish it, and the person installs something before the one after that.
#[test]
fn an_install_and_an_undo_finish_first_what_was_brought_back() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let (_, journal) = half_brought_back(&bench, id);
    bench.install_app(&second_version(), Some(id)).unwrap();
    assert!(!journal.exists());
    let updated = bench.only_bottle();
    assert_eq!(bench.recover(), []);
    assert_eq!(bench.only_bottle(), updated);
    assert_eq!(bench.read("slot.sav").unwrap(), "1");
    bench.assert_sound();

    let (_, journal) = half_brought_back(&bench, id);
    bench.write("slot.sav", "7");
    bench.undo(id).unwrap();
    assert!(!journal.exists());
    assert_eq!(bench.read("slot.sav").unwrap(), "1");
    assert_eq!(bench.recover(), []);
    bench.assert_sound();
}

/// The engine's server had not written everything yet and had to be killed: a copy of that would go live without it.
#[test]
fn a_live_tree_that_was_not_saved_is_not_copied() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    bench.install_app(&second_version(), Some(id)).unwrap();
    let before = bench.only_bottle();
    let fails = |work: &dyn Fn() -> Result<()>| {
        let b = bench.only_bottle();
        write_program(&bench.tree(&b).join("drive_c/ran.exe"), &Behaviour::default());
        let run = [r"C:\ran.exe".to_owned()];
        let plan = bench.engine.plan_command(&b, b.live_tree, &run, &[]).unwrap();
        bench.engine.run(&plan, None).unwrap();
        bench.engine.kill_next_server();
        assert_eq!(work().unwrap_err().code, Code::SettingsNotSaved);
        assert_eq!(bench.only_bottle(), before);
        bench.assert_sound();
    };
    fails(&|| bench.install_app(&second_version(), Some(id)).map(drop));
    fails(&|| bench.undo(id));
}

#[test]
fn undo_that_cannot_make_the_copy_changes_nothing() {
    let bench = Bench::new();
    let id = updated_and_moved(&bench);
    let before = bench.only_bottle();
    let stays = || {
        assert_eq!(bench.only_bottle(), before);
        assert_eq!(bench.read("before.sav").unwrap(), "level 5");
        bench.assert_sound();
    };
    bench.engine.after_next_settings(|tree| {
        fs::remove_file(tree.join("drive_c/windows/system32/user32.dll")).unwrap();
    });
    let e = bench.undo(id).unwrap_err();
    assert!(e.params["hint"].contains("Nothing was changed"), "{e:?}");
    stays();
    for operation in [Operation::ApplySettings, Operation::Run] {
        bench.engine.fail_next(operation, Code::DiskFull);
        assert_eq!(bench.undo(id).unwrap_err().code, Code::DiskFull);
        stays();
    }
    bench.undo(id).unwrap();
}

#[test]
fn undo_interrupted() {
    let mut bench = Bench::new();
    let id = updated_and_moved(&bench);
    let saved = bench.save();
    for nth in 1.. {
        for fault in [Fault::Kill, Fault::DiskFull] {
            bench.restore(&saved);
            plan(Some((nth, fault)));
            let done = catch_unwind(AssertUnwindSafe(|| bench.undo(id)));
            let changes = passed();
            plan(None);
            if changes < nth {
                done.unwrap().unwrap();
                assert!(nth > 8);
                return;
            }
            assert_eq!(done.is_err(), fault == Fault::Kill);
            assert_eq!(bench.recover(), []);
            // What the app does at every start.
            let b = bench.only_bottle();
            bench.context().write_rules(&b).unwrap();
            for p in &b.programs {
                bench.host.build_launcher(bench.layout(), &b, p).unwrap();
            }
            bench.assert_sound();
            let data = if b.live_tree == 3 {
                r"C:\Program Files\App\data.pak"
            } else {
                "first"
            };
            assert_eq!(bench.read("data.pak").unwrap(), data, "{fault:?} at {nth}");
            assert_eq!(bench.read("before.sav").unwrap(), "level 5");
            let receipt = bench.store.receipt(id, b.programs[0].id).unwrap().unwrap();
            assert_eq!(receipt.tree, b.installs_of(b.live_tree));
        }
    }
}

/// Its file still says that the commit is to come, and the bottle has another tree by now.
#[test]
fn a_job_that_was_not_noted_as_done_is_not_undone_after_a_move() {
    let mut bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let saved = bench.save();
    for nth in 1.. {
        assert!(nth < 100);
        bench.restore(&saved);
        plan(Some((nth, Fault::DiskFull)));
        let done = bench.install_app(&second_version(), Some(id));
        plan(None);
        let jobs = recovery::job_files(&bench.context()).unwrap();
        if done.is_ok() && jobs.first().map(|j| j.state) == Some(JobState::Committed) {
            break;
        }
    }
    let b = bench.moves(id);
    assert_eq!((b.live_tree, b.previous_tree), (3, Some(1)));
    assert_eq!(bench.recover(), []);
    assert_eq!(bench.only_bottle(), b);
    assert!(bench.read("new.dat").is_some());
    bench.assert_sound();
}

/// Two Macs use the same folder, and the other one was interrupted.
#[test]
fn what_a_newer_mac_has_begun_is_left_to_it() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let own = bench.only_bottle().engine;
    bench.engine.die_next(Operation::Run);
    let request = bench.request(&second_version(), Some(id));
    assert!(catch_unwind(AssertUnwindSafe(|| bench.install(&request))).is_err());
    let tree = bench.layout().tree(id, 2);
    oc_testkit::wait_until("the installer's end", Duration::from_secs(20), || {
        bench.engine.running(&tree).is_empty()
    });
    bench.engine.stop_and_confirm(&tree, Duration::from_secs(20)).unwrap();
    let unreadable = bench.layout().job_file(JobId::new());
    fs::write(&unreadable, "schema = 9").unwrap();
    let made_with = |engine: &EngineId| {
        let change = &mut |b: &mut BottleFile| {
            b.engine = engine.clone();
            Ok(())
        };
        bench.store.update(id, change).unwrap();
    };
    made_with(&EngineId("mach9-99.0".into()));

    let everything = || {
        let list = std::process::Command::new("/usr/bin/find")
            .arg(bench.home.path())
            .output();
        let (list, bottle) = (list.unwrap().stdout, fs::read(bench.layout().bottle_file(id)).unwrap());
        (String::from_utf8(list).unwrap(), bottle)
    };
    let before = everything();
    assert_eq!(bench.recover(), []);
    assert_eq!(everything(), before);
    assert_eq!(bench.undo(id).unwrap_err().code, Code::FromNewer);
    let another = bench.request(&second_version(), Some(id));
    assert_eq!(bench.install(&another).unwrap_err().code, Code::FromNewer);
    assert_eq!(
        crate::portable::adopt(&bench.context(), id).unwrap_err().code,
        Code::FromNewer
    );
    assert_eq!(bench.store.trees(id).unwrap(), [1, 2]);

    // The other Mac comes back.
    made_with(&own);
    assert_eq!(bench.recover().len(), 1);
    assert!(!unreadable.exists());
    bench.assert_sound();
}

#[test]
fn an_earlier_engine_does_not_get_a_bottle_of_a_later_one() {
    let engines: Vec<_> = oc_engine::releases().iter().map(|r| &r.id).collect();
    let mut b = oc_testkit::bottle("Fx");
    for (at, engine) in engines.iter().enumerate() {
        for (of_bottle, id) in engines.iter().enumerate() {
            b.engine = (*id).clone();
            let refused = crate::require_fitting(engine, &b).err();
            let code = match (oc_engine::runs_here(id), of_bottle < at) {
                (false, _) => Some(Code::FromNewer),
                (true, true) => Some(Code::EngineMissing),
                (true, false) => None,
            };
            assert_eq!(refused.as_ref().map(|e| e.code), code, "{} with {}", id.0, engine.0);
            assert!(refused.is_none_or(|e| code != Some(Code::EngineMissing) || e.params.contains_key("newer")));
        }
    }
}
