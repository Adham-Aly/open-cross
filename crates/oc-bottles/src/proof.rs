//! A tree that a newer engine has made its own has to show that it works before a bottle depends on it: an engine can report
//! success although a part is missing.

use crate::{
    Store, registry,
    safe_fs::{self, Kind},
};
use oc_model::*;
use std::{path::Path, time::Duration};

/// They come with the engine: one that reads the registry, and a 32-bit one. With the exit code of a good run.
const PROGRAMS: [(&[&str], i32); 2] = [
    (
        &[
            r"C:\windows\system32\reg.exe",
            "query",
            r"HKLM\Software\Microsoft\Windows NT\CurrentVersion",
        ],
        0,
    ),
    (&[r"C:\windows\syswow64\cmd.exe", "/c", "exit 3"], 3),
];
/// For each of them. It takes a second, but the Mac can be very busy.
const RUN_LIMIT: Duration = Duration::from_secs(60);
/// The server has the registry to write.
const SAVE_LIMIT: Duration = Duration::from_secs(60);
const REGISTRY_LIMIT: u64 = 256 << 20;
const FOLDERS: [&str; 2] = ["drive_c/windows/system32", "drive_c/windows/syswow64"];

impl Store {
    /// Runs two programs of Windows in `tree`, a stopped copy of the tree `from` that `engine` has made its own, and looks
    /// whether everything is there. It has stopped again after that.
    pub fn prove(&self, engine: &dyn Engine, b: &BottleFile, from: u32, tree: u32) -> Result<()> {
        self.prove_within(engine, b, from, tree, RUN_LIMIT)
    }

    fn prove_within(&self, engine: &dyn Engine, b: &BottleFile, from: u32, tree: u32, limit: Duration) -> Result<()> {
        let [from, new] = [from, tree].map(|tree| self.layout().tree(b.id, tree));
        // Before anything runs in it: the engine mends a file that was cut off, without what it has lost.
        for name in registry::FILES {
            read(&new, name)?;
        }
        for (command, good) in PROGRAMS {
            let command: Vec<String> = command.iter().map(|word| (*word).to_owned()).collect();
            let plan = engine.plan_command(b, tree, &command, &[])?;
            let done = engine.run(&plan, Some(limit)).map_err(|e| match e.code {
                // Not a program of the person that somebody has to stop.
                Code::DidNotStop => unfit(format!("{} did not end: {}", command[0], e.detail)).caused_by(e),
                _ => e,
            })?;
            if done.exit != good {
                return Err(unfit(format!(
                    "{} ended with {} and not {good}: {}",
                    command[0], done.exit, done.output
                )));
            }
        }
        if !engine.stop_and_save(&new, SAVE_LIMIT)? {
            return Err(unfit("the engine had to be killed before it saved the registry".into()));
        }
        let template = self.layout().template(engine.id());
        for folder in FOLDERS {
            require_files(&template.join(folder), &new.join(folder))?;
        }
        let engines = self.engines_names(engine.id());
        for name in registry::FILES {
            let new = read(&new, name)?;
            // What was damaged before is no fault of this tree.
            let old = safe_fs::read(&from.join(name), REGISTRY_LIMIT).unwrap_or_default();
            if let Some(key) = registry::lost_key(&old, &new, &read(&template, name)?, &engines) {
                return Err(unfit(format!("{name} has lost {key}")));
            }
        }
        Ok(())
    }
}

/// Every file that the engine puts there.
fn require_files(template: &Path, folder: &Path) -> Result<()> {
    for (name, _) in safe_fs::list(template)?.iter().filter(|(_, kind)| *kind == Kind::File) {
        let file = folder.join(name);
        // An empty one is what an interrupted copy leaves.
        if safe_fs::metadata(&file)?.is_none_or(|m| m.size == 0) {
            return Err(unfit(format!("{} is missing", file.display())));
        }
    }
    Ok(())
}

fn read(tree: &Path, name: &str) -> Result<Vec<u8>> {
    let text = safe_fs::read(&tree.join(name), REGISTRY_LIMIT)?;
    match registry::is_whole(&text) {
        true => Ok(text),
        false => Err(unfit(format!("{name} is not complete"))),
    }
}

fn unfit(detail: String) -> OcError {
    OcError::new(Code::Internal, detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oc_testkit::{
        Behaviour, MockEngine, TestHome,
        registry::{Registry, Value},
        write_program,
    };
    use std::fs;

    const KEY: &str = r"Software\Maker\Fx";

    /// Copies a tree in which a program has saved something, does this to the copy, and looks at it.
    fn after(spoil: impl Fn(&Path)) -> Result<()> {
        after_with(|_| {}, spoil)
    }

    fn after_with(plan: impl Fn(&MockEngine), spoil: impl Fn(&Path)) -> Result<()> {
        let home = TestHome::new();
        home.with_template();
        let (store, engine) = (Store::new(home.layout.clone()), MockEngine::new(&home.layout));
        let b = oc_testkit::bottle("Fx");
        store.save(&b).unwrap();
        let mut registry = Registry::load(&home.tree(b.id, 1)).unwrap();
        for name in ["level", "name"] {
            registry.user.set(KEY, name, Value::Text("3".into()));
        }
        registry
            .system
            .set(r"Software\Wow6432Node\Maker", "folder", Value::Text("Fx".into()));
        registry.save(&home.layout.tree(b.id, 1)).unwrap();
        store.clone_for_engine(b.id, 1, 2).unwrap();
        spoil(&home.layout.tree(b.id, 2));
        plan(&engine);
        let proven = store.prove_within(&engine, &b, 1, 2, Duration::from_millis(500));
        engine.stop_and_confirm(&home.layout.tree(b.id, 2), SAVE_LIMIT).unwrap();
        proven
    }

    fn change(tree: &Path, change: impl Fn(&mut Registry)) {
        let mut registry = Registry::load(tree).unwrap();
        change(&mut registry);
        registry.save(tree).unwrap();
    }

    #[test]
    fn a_whole_tree_passes() {
        after(|_| {}).unwrap();
        // The engine may change what is its own, and add to what programs have.
        after(|tree| {
            change(tree, |r| {
                r.user.set("Control Panel\\Desktop", "LogPixels", Value::Dword(192));
                r.user.set(KEY, "more", Value::Dword(1));
                r.system.set(r"Software\New", "x", Value::Dword(1));
            });
            fs::write(tree.join("drive_c/windows/system32/more.dll"), "").unwrap();
        })
        .unwrap();
    }

    #[test]
    fn a_file_that_was_left_out_is_found() {
        for name in ["system32/user32.dll", "syswow64/kernel32.dll"] {
            let path = Path::new("drive_c/windows").join(name);
            let gone = after(|tree| fs::remove_file(tree.join(&path)).unwrap()).unwrap_err();
            let empty = after(|tree| fs::write(tree.join(&path), "").unwrap()).unwrap_err();
            for e in [gone, empty] {
                assert!(e.detail.ends_with(&format!("{name} is missing")), "{e:?}");
            }
        }
    }

    #[test]
    fn a_registry_that_was_cut_off_is_found() {
        for name in registry::FILES {
            let cut = after(|tree| {
                let text = fs::read(tree.join(name)).unwrap();
                fs::write(tree.join(name), &text[..text.len() - 2]).unwrap();
            });
            let nothing = after(|tree| fs::write(tree.join(name), "").unwrap());
            for e in [cut.unwrap_err(), nothing.unwrap_err()] {
                assert_eq!(e.detail, format!("{name} is not complete"));
            }
        }
        // At the end of a line nothing can be seen in the file itself.
        type Loss = fn(&mut Registry);
        let losses: [(Loss, &str); 4] = [
            (|r| _ = r.user.delete_key(KEY), r"user.reg has lost software\maker\fx"),
            (
                |r| _ = r.user.delete_value(KEY, "name"),
                r"user.reg has lost software\maker\fx",
            ),
            (
                |r| _ = r.user.delete_key(r"Software\Wine"),
                r"user.reg has lost software\wine",
            ),
            (
                |r| _ = r.system.delete_key(r"Software\Wow6432Node\Maker"),
                r"system.reg has lost software\wow6432node\maker",
            ),
        ];
        for (loss, detail) in losses {
            assert_eq!(after(|tree| change(tree, loss)).unwrap_err().detail, detail);
        }
    }

    #[test]
    fn a_program_that_does_not_end_well_is_found() {
        let does = |behaviour: Behaviour| {
            after(|tree| write_program(&tree.join("drive_c/windows/system32/reg.exe"), &behaviour)).unwrap_err()
        };
        let forever = Behaviour {
            sleep_ms: 600_000,
            ..Behaviour::default()
        };
        assert!(does(forever).detail.contains("reg.exe did not end"));
        let crash = Behaviour {
            crash: true,
            ..Behaviour::default()
        };
        assert!(does(crash).detail.contains("reg.exe ended with"));
        let e = after_with(MockEngine::kill_next_server, |_| {}).unwrap_err();
        assert!(e.detail.contains("had to be killed"), "{e:?}");
    }
}
