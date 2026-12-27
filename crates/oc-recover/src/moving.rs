//! A bottle goes on with the newest engine of this Mac: after an update of macOS that a newer engine needed, or of the app.
//! It never goes back.
//!
//! The engine changes Windows' own files, so it gets a copy of the tree. That one goes live only when it has shown that it
//! works, and until then the earlier tree stays as it was.

use oc_bottles::{EarlierKind, Store};
use oc_engine::{engine_id, is_newer, is_newest_of_its_macos, runs_here};
use oc_model::*;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const STOP_LIMIT: Duration = Duration::from_secs(10);
/// For a server that still has the registry to write. A busy Mac needs longer than a person wants to wait for Stop.
const SAVE_LIMIT: Duration = Duration::from_secs(60);

/// Was it made on a Mac with a newer macOS, or by a newer version of the app? Then nothing here may write to it: its engine
/// does not run on this Mac, and an earlier one would damage its Windows.
pub fn is_from_newer(b: &BottleFile) -> bool {
    !runs_here(&b.engine)
}

/// The engine it is to move to. None when it has the newest one, or that is not there yet.
pub fn next_engine(l: &Layout, b: &BottleFile) -> Option<EngineId> {
    let newest = engine_id();
    (is_newer(&newest, &b.engine) && l.engine_ready(&newest).exists()).then_some(newest)
}

/// The same, unless that move has failed already. It can take long and would fail again, so nobody who opens a program waits for
/// it again: the app tries it when it starts, before an install, and when the person asks for it. Without the earlier engine
/// there is no other way.
pub fn untried_engine(l: &Layout, b: &BottleFile) -> Option<EngineId> {
    let has_own = runs_here(&b.engine) && l.engine_ready(&b.engine).exists();
    next_engine(l, b).filter(|newest| b.failed_move.as_ref().is_none_or(|f| f.to != *newest) || !has_own)
}

/// To be called with the bottle's exclusive lock, while no program runs in it. Tree and engine change in one step, or nothing
/// has changed.
pub fn move_to(store: &Store, l: &Layout, b: &BottleFile, newest: &dyn Engine) -> Result<BottleFile> {
    let (id, old) = (b.id, b.live_tree);
    // The server writes the registry when it goes, which is some time after the last program. Without that the copy would lack
    // what the program has set last.
    if !newest.stop_and_save(&l.tree(id, old), SAVE_LIMIT)? {
        return Err(OcError::new(
            Code::SettingsNotSaved,
            "the engine had to be killed before it saved the registry; the bottle moves another time",
        )
        .with("name", &b.name));
    }
    let new = store.next_tree(id)?;
    let mut moved = b.clone();
    change(&mut moved, newest.id());
    let kind = match is_newest_of_its_macos(&b.engine) {
        true => EarlierKind::BeforeMacosUpdate,
        false => EarlierKind::BeforeAppUpdate,
    };
    // Whatever the newer engine does to them later, the person can have them back.
    let done = store
        .keep_earlier_saves(b, &moved, kind)
        .and_then(|()| make_live(store, b, newest, &moved, new));
    // An error after the write that makes it live changes nothing about that.
    let now = store.load(id).ok().filter(|now| now.live_tree == new);
    // One that stays is deleted after the next install.
    delete(store, l, id, if now.is_some() { old } else { new }, newest);
    if let Some(now) = now {
        tracing::info!("{id} goes on with {}", newest.id().0);
        return Ok(now);
    }
    if let Err(e) = store.settle_earlier_saves(id) {
        tracing::warn!("a copy of saves that nobody needs stays: {e}");
    }
    done.map_err(|e| {
        let noted = store.update(id, &mut |b| {
            b.failed_move = Some(FailedMove {
                to: newest.id().clone(),
                code: e.code,
                detail: e.to_string(),
                params: e.params.clone(),
            });
            Ok(())
        });
        if let Err(e) = noted {
            tracing::warn!("nobody will know that {id} did not move: {e}");
        }
        let what = "It could not go on with the newer part that runs Windows programs. Nothing in it was changed.";
        match e.params.contains_key("hint") {
            true => e,
            false => e.with("hint", what),
        }
    })
}

fn make_live(store: &Store, b: &BottleFile, newest: &dyn Engine, moved: &BottleFile, new: u32) -> Result<BottleFile> {
    let (id, old) = (b.id, b.live_tree);
    store.clone_for_engine(id, old, new)?;
    newest.apply_settings(moved, new)?;
    store.prove(newest, moved, old, new)?;
    let at = now();
    // The earlier tree goes right after this, and a Mac that loses its power must not be left with half of the new one.
    store.flush_disk()?;
    store.update(id, &mut |b| {
        change(b, newest.id());
        b.go_on_with(new, old, at);
        Ok(())
    })
}

fn delete(store: &Store, l: &Layout, id: BottleId, tree: u32, engine: &dyn Engine) {
    let deleted = engine
        .stop_and_confirm(&l.tree(id, tree), STOP_LIMIT)
        .and_then(|()| store.delete_tree(id, tree));
    if let Err(e) = deleted {
        tracing::warn!("a tree of {id} that nobody uses stays: {e}");
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// What was found out by itself helped on the other engine and may do harm on this one, so it is found out again. What the person
/// has chosen stays.
fn change(b: &mut BottleFile, engine: &EngineId) {
    (b.engine, b.failed_move) = (engine.clone(), None);
    let found: Vec<ProgramId> = b.programs.iter().filter(|p| p.fixed_by_itself).map(|p| p.id).collect();
    for program in found {
        oc_help::undo_all(b, program);
    }
    for p in &mut b.programs {
        p.fixed_by_itself = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oc_testkit::{
        Behaviour, MockEngine, Operation, TestHome,
        registry::{Registry, Value, value},
        wait_until, write_program,
    };
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        path::{Path, PathBuf},
    };

    const KEY: &str = r"HKCU\Software\Fx";

    /// A bottle that was made with an earlier engine, and the newest one.
    struct Mac {
        home: TestHome,
        engine: MockEngine,
        store: Store,
        b: BottleFile,
    }
    impl Mac {
        fn new() -> Self {
            let home = TestHome::new();
            home.with_template();
            let (engine, store) = (MockEngine::new(&home.layout), Store::new(home.layout.clone()));
            let mut b = oc_testkit::bottle("Fx");
            b.engine = EngineId("mach9-0.4.0".into());
            store.save(&b).unwrap();
            let tree = home.tree(b.id, b.live_tree);
            fs::write(tree.join("drive_c/save.dat"), "level 3").unwrap();
            Self { home, engine, store, b }
        }
        fn tree(&self, number: u32) -> PathBuf {
            self.home.layout.tree(self.b.id, number)
        }
        fn moves(&self) -> Result<BottleFile> {
            let b = self.store.load(self.b.id).unwrap();
            move_to(&self.store, &self.home.layout, &b, &self.engine)
        }
        /// The program sets a value and quits. The server, which has it only in its memory, is still there.
        fn run_to_its_end(&self, level: &str) {
            let program = Behaviour {
                registry: vec![oc_testkit::behaviour::RegistryValue {
                    key: KEY.into(),
                    name: "level".into(),
                    value: oc_testkit::behaviour::TextOrNumber::Text(level.into()),
                }],
                ..Behaviour::default()
            };
            write_program(&self.tree(1).join("drive_c/fx.exe"), &program);
            let plan = self
                .engine
                .plan_command(&self.b, 1, &[r"C:\fx.exe".into()], &[])
                .unwrap();
            assert_eq!(self.engine.run(&plan, None).unwrap().exit, 0);
            assert!(self.engine.session(&self.tree(1)).unwrap().is_some());
            assert_eq!(value(&self.tree(1), KEY, "level"), None);
        }
        /// Nothing has happened but this.
        #[track_caller]
        fn stays(&self, failed: Option<Code>) {
            let now = self.store.load(self.b.id).unwrap();
            let noted = now.failed_move.as_ref().map(|f| (&f.to, f.code));
            assert_eq!(noted, failed.map(|code| (self.engine.id(), code)));
            assert_eq!(
                BottleFile {
                    failed_move: None,
                    ..now
                },
                self.b
            );
            assert_eq!(self.store.trees(self.b.id).unwrap(), [1]);
            assert!(!self.home.layout.bottle(self.b.id).join("earlier").exists());
            assert_eq!(
                fs::read_to_string(self.tree(1).join("drive_c/save.dat")).unwrap(),
                "level 3"
            );
        }
    }

    #[test]
    fn what_a_program_has_just_set_moves_along() {
        let mac = Mac::new();
        mac.run_to_its_end("7");
        let moved = mac.moves().unwrap();
        assert_eq!(
            value(&mac.tree(moved.live_tree), KEY, "level"),
            Some(Value::Text("7".into()))
        );
        assert_eq!((&moved.engine, moved.live_tree), (mac.engine.id(), 2));
        assert_eq!(
            moved.moved.iter().map(|m| (m.tree, m.installs_of)).collect::<Vec<_>>(),
            [(2, 1)]
        );
        assert_eq!(mac.store.load(mac.b.id).unwrap(), moved);
        assert_eq!(mac.store.trees(mac.b.id).unwrap(), [2]);
        assert_eq!(
            fs::read_to_string(mac.tree(2).join("drive_c/save.dat")).unwrap(),
            "level 3"
        );
        // It is in the copy as well.
        let copies = mac.store.earlier_saves(&moved).unwrap();
        assert_eq!(
            copies.iter().map(|c| c.kind).collect::<Vec<_>>(),
            [EarlierKind::BeforeMacosUpdate]
        );
        let copy = mac.home.layout.bottle(mac.b.id).join("earlier").join(&copies[0].id);
        assert!(
            fs::read_to_string(copy.join("user.reg"))
                .unwrap()
                .contains("\"level\"=\"7\"")
        );
        let settings: BottleFile = oc_bottles::files::read(&copy.join("settings.toml")).unwrap();
        assert_eq!((settings.id, settings.engine), (mac.b.id, moved.engine));
    }

    /// Without a copy the bottle stays where it is, and the person hears why.
    #[test]
    fn what_cannot_be_copied_does_not_move() {
        let mac = Mac::new();
        let files = mac.home.layout.program_files(&mac.b.files_folder);
        let elsewhere = mac.home.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::create_dir_all(files.parent().unwrap()).unwrap();
        let _ = fs::remove_dir_all(&files);
        std::os::unix::fs::symlink(&elsewhere, &files).unwrap();
        let e = mac.moves().unwrap_err();
        assert!(e.params["hint"].contains("replaced by a link"), "{e:?}");
        mac.stays(Some(Code::BadData));
        fs::remove_file(&files).unwrap();
        mac.moves().unwrap();
    }

    #[test]
    fn a_registry_that_was_not_saved_does_not_move() {
        let mac = Mac::new();
        mac.run_to_its_end("7");
        mac.engine.kill_next_server();
        assert_eq!(mac.moves().unwrap_err().code, Code::SettingsNotSaved);
        mac.stays(None);
        mac.moves().unwrap();
    }

    /// The disk is full, the new engine does not run, or the file cannot be written.
    #[test]
    fn a_move_that_fails_leaves_the_bottle_as_it_was() {
        let mac = Mac::new();
        let mode =
            |mode| fs::set_permissions(mac.home.layout.bottle(mac.b.id), fs::Permissions::from_mode(mode)).unwrap();
        mode(0o555);
        assert!(mac.moves().is_err());
        mode(0o755);
        mac.stays(None);
        for code in [Code::DiskFull, Code::Internal] {
            mac.engine.fail_next(Operation::ApplySettings, code);
            assert_eq!(mac.moves().unwrap_err().code, code);
            mac.stays(Some(code));
        }
        assert_eq!(mac.moves().unwrap().failed_move, None);
    }

    /// It has reported success.
    #[test]
    fn an_engine_that_leaves_something_out_does_not_get_the_bottle() {
        let mac = Mac::new();
        fn without_a_file(tree: &Path) {
            fs::remove_file(tree.join("drive_c/windows/syswow64/user32.dll")).unwrap();
        }
        fn cut_off(tree: &Path) {
            let text = fs::read(tree.join("system.reg")).unwrap();
            fs::write(tree.join("system.reg"), &text[..text.len() / 2]).unwrap();
        }
        fn without_a_key(tree: &Path) {
            let mut registry = Registry::load(tree).unwrap();
            registry.user.delete_key(r"Software\Fx");
            registry.save(tree).unwrap();
        }
        mac.run_to_its_end("7");
        for spoil in [without_a_file as fn(&Path), cut_off, without_a_key] {
            mac.engine.after_next_settings(spoil);
            let e = mac.moves().unwrap_err();
            assert_eq!(e.code, Code::Internal);
            assert!(e.params["hint"].contains("Nothing in it was changed"), "{e:?}");
            mac.stays(Some(Code::Internal));
            assert_eq!(value(&mac.tree(1), KEY, "level"), Some(Value::Text("7".into())));
        }
        // As one that is still running when its time is over.
        mac.engine.fail_next(Operation::Run, Code::DidNotStop);
        assert_eq!(mac.moves().unwrap_err().code, Code::Internal);
        mac.stays(Some(Code::Internal));
        mac.moves().unwrap();
    }

    /// Until the very last step a kill leaves a tree that nobody uses, and nothing else.
    #[test]
    fn the_earlier_tree_lives_until_the_new_one_is_proven() {
        for operation in [Operation::ApplySettings, Operation::Run] {
            let mac = Mac::new();
            mac.engine.die_next(operation);
            let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mac.moves()));
            assert!(killed.is_err());
            assert_eq!(mac.store.load(mac.b.id).unwrap(), mac.b);
            assert!(mac.tree(1).join("system.reg").exists());
            wait_until("the end of what ran", Duration::from_secs(20), || {
                mac.engine.running(&mac.tree(2)).is_empty()
            });
            assert_eq!(mac.moves().unwrap().live_tree, 3);
        }
    }

    #[test]
    fn a_failed_move_is_not_tried_at_every_start() {
        let mut mac = Mac::new();
        let (l, newest) = (&mac.home.layout, &engine_id());
        fs::create_dir_all(l.engine(newest)).unwrap();
        fs::write(l.engine_ready(newest), "").unwrap();
        assert_eq!(untried_engine(l, &mac.b).as_ref(), Some(newest));
        let failed = |to: &EngineId| {
            Some(FailedMove {
                to: to.clone(),
                code: Code::Internal,
                detail: String::new(),
                params: Default::default(),
            })
        };
        mac.b.failed_move = failed(newest);
        // Without the engine it has, there is no other way.
        assert_eq!(untried_engine(l, &mac.b).as_ref(), Some(newest));
        let own = l.engine_ready(&mac.b.engine);
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(own, "").unwrap();
        assert_eq!(untried_engine(l, &mac.b), None);
        assert_eq!(next_engine(l, &mac.b).as_ref(), Some(newest));
        // That was another one.
        mac.b.failed_move = failed(&EngineId("mach9-0.4.1".into()));
        assert_eq!(untried_engine(l, &mac.b).as_ref(), Some(newest));
    }

    #[test]
    fn only_what_was_found_by_itself_is_found_again() {
        let mut b = oc_testkit::bottle("Fx");
        for name in ["By Itself", "By Hand"] {
            b.programs.push(oc_testkit::program(name, r"C:\Fx\fx.exe"));
        }
        let remedy = Remedy {
            id: FixId::AlternativeGraphics,
            runtime: None,
        };
        for at in 0..2 {
            let id = b.programs[at].id;
            oc_help::apply(&remedy, &mut b, id, &[]);
        }
        b.programs[0].fixed_by_itself = true;
        let by_hand = b.programs[1].clone();
        b.failed_move = Some(FailedMove {
            to: EngineId("new".into()),
            code: Code::Internal,
            detail: String::new(),
            params: Default::default(),
        });
        change(&mut b, &EngineId("new".into()));
        assert_eq!((b.engine.0.as_str(), &b.failed_move), ("new", &None));
        let by_itself = &b.programs[0];
        assert_eq!(by_itself.settings.graphics, Graphics::Automatic);
        assert!(by_itself.fixes.is_empty() && !by_itself.fixed_by_itself);
        assert_eq!(b.programs[1], by_hand);
    }
}
