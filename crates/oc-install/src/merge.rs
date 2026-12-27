//! Fitting what was found to the programs a bottle has. An update keeps their IDs, and with them settings and launchers.

use crate::{discovery::Found, naming};
use oc_model::*;
use serde::{Deserialize, Serialize};

/// What a bottle has before a change.
pub(crate) struct Known<'a> {
    pub programs: &'a [ProgramEntry],
    /// Is the program's file in the tree that will be live?
    pub is_there: &'a dyn Fn(&ProgramEntry) -> bool,
    /// Shortcuts in the tree that the programs are from. What differs from them was set by the person.
    pub links: Vec<Link>,
    /// The program that a newer copy of itself has just replaced.
    pub replaced: Option<ProgramId>,
}
/// What an installer called a program, and how it starts it.
pub(crate) struct Link {
    pub name: String,
    pub target: String,
    pub args: Vec<String>,
}
impl Known<'_> {
    pub fn gone(&self) -> impl Iterator<Item = &ProgramEntry> {
        self.programs.iter().filter(|e| !(self.is_there)(e))
    }
    /// Neither of these is the person's own when an installer's shortcut says the same.
    fn has_own_name(&self, e: &ProgramEntry) -> bool {
        !self.links.iter().any(|l| l.name == e.name && starts(e, &l.target))
    }
    fn has_own_args(&self, e: &ProgramEntry) -> bool {
        !e.args.is_empty() && !self.links.iter().any(|l| l.args == e.args && starts(e, &l.target))
    }
}

/// Changes to the programs of a bottle.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Changes {
    /// New programs, the shown one first.
    pub added: Vec<ProgramEntry>,
    /// Programs that are known already.
    pub moved: Vec<Moved>,
    /// Extra programs whose file is gone.
    pub dropped: Vec<ProgramId>,
    /// The program this was all about.
    pub main: Option<ProgramId>,
}
/// A known program before and after.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Moved {
    pub from: ProgramEntry,
    pub to: ProgramEntry,
}

impl Changes {
    /// `found` has the main program first. Also returns the ID of each.
    pub fn new(known: &Known<'_>, found: &[Found]) -> (Self, Vec<ProgramId>) {
        let same = matches(known, found);
        let mut changes = Self::default();
        let mut ids = Vec::new();
        for (program, old) in found.iter().zip(&same) {
            let Some(old) = *old else {
                let id = ProgramId::new();
                ids.push(id);
                changes.added.push(program.entry(id, false));
                continue;
            };
            ids.push(old.id);
            // Everything that is not listed here is the person's.
            let new = program.entry(old.id, old.shown);
            let mut to = ProgramEntry {
                name: new.name,
                target: new.target,
                args: new.args,
                work_dir: new.work_dir,
                arch: new.arch,
                class: new.class,
                ..old.clone()
            };
            // "App 1" becomes "App 2", but nobody's own name or arguments change.
            if known.has_own_name(old) || !naming::same_product(&old.name, &to.name) {
                to.name.clone_from(&old.name);
            }
            if known.has_own_args(old) {
                to.args.clone_from(&old.args);
            }
            changes.moved.push(Moved { from: old.clone(), to });
        }
        changes.main = ids.first().copied();
        // One new tile at most, and none when an installed program was updated.
        if !same.iter().flatten().any(|e| e.shown)
            && let Some(main) = changes.added.iter_mut().find(|e| Some(e.id) == changes.main)
        {
            main.shown = true;
        }
        changes.dropped = known
            .gone()
            .filter(|e| !e.shown && !ids.contains(&e.id))
            .map(|e| e.id)
            .collect();
        (changes, ids)
    }

    /// `b` can have changed since `new`: a person may rename a program while its update runs.
    pub fn apply(&self, b: &mut BottleFile) {
        b.programs.retain(|p| !self.dropped.contains(&p.id));
        for Moved { from, to } in &self.moved {
            let Some(p) = b.programs.iter_mut().find(|p| p.id == to.id) else {
                continue;
            };
            if p.name == from.name {
                // The bottle is called like its main program, for as long as that has the name.
                if b.name == from.name {
                    b.name.clone_from(&to.name);
                }
                p.name.clone_from(&to.name);
            }
            if p.args == from.args {
                p.args.clone_from(&to.args);
            }
            p.target = to.target.clone();
            p.work_dir = to.work_dir.clone();
            (p.arch, p.class) = (to.arch, to.class);
        }
        for new in &self.added {
            if !b.programs.iter().any(|p| p.id == new.id) {
                b.programs.push(new.clone());
            }
        }
    }

    /// A new program, or one that starts from another file than before?
    pub fn brings_something(&self) -> bool {
        !self.added.is_empty() || self.moved.iter().any(|m| m.from.target != m.to.target)
    }

    /// Everything that was found, the main program first.
    pub fn touched(&self) -> Vec<ProgramId> {
        let mut ids: Vec<ProgramId> = self.main.into_iter().collect();
        for entry in self.added.iter().chain(self.moved.iter().map(|m| &m.to)) {
            if !ids.contains(&entry.id) {
                ids.push(entry.id);
            }
        }
        ids
    }
}

/// The known program that each found one is, if any: the surest sign first.
fn matches<'a>(known: &Known<'a>, found: &[Found]) -> Vec<Option<&'a ProgramEntry>> {
    let gone: Vec<ProgramId> = known.gone().map(|e| e.id).collect();
    let is_gone = |e: &ProgramEntry| gone.contains(&e.id);
    type Sign<'s> = &'s dyn Fn(&ProgramEntry, &Found) -> bool;
    let signs: [Sign<'_>; 5] = [
        &|e, _| known.replaced == Some(e.id),
        &|e, f| starts(e, &f.target) && e.args == f.args,
        &|e, f| starts(e, &f.target) && known.has_own_args(e),
        &|e, f| is_gone(e) && naming::same_product(&e.name, &f.name),
        &|e, f| is_gone(e) && has_same_file(e, f),
    ];
    let mut same: Vec<Option<&ProgramEntry>> = vec![None; found.len()];
    for sign in signs {
        for (at, program) in found.iter().enumerate() {
            if same[at].is_none() {
                let mut free = known
                    .programs
                    .iter()
                    .filter(|e| !same.iter().flatten().any(|s| s.id == e.id));
                let fits = free.find(|e| sign(e, program));
                same[at] = fits;
            }
        }
    }
    same
}

fn starts(entry: &ProgramEntry, target: &str) -> bool {
    matches!(&entry.target, Target::Windows { path } if naming::same_text(path, target))
}

fn has_same_file(entry: &ProgramEntry, found: &Found) -> bool {
    let file = naming::file_of(&found.target);
    matches!(&entry.target, Target::Windows { path } if naming::same_text(naming::file_of(path), file))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(name: &str, target: &str) -> Found {
        Found {
            name: name.into(),
            target: target.into(),
            args: Vec::new(),
            work_dir: String::new(),
            exe: target.into(),
            arch: Arch::X64,
            class: ProgramClass::App,
            icon: None,
            uninstall: String::new(),
            pe: PeInfo {
                arch: Arch::X64,
                gui: true,
                is_dll: false,
                dotnet: false,
                imports: Vec::new(),
                delay_imports: Vec::new(),
                version: VersionStrings::default(),
                wants_admin: false,
            },
        }
    }
    fn changes(old: &[ProgramEntry], found: &[Found], is_there: &dyn Fn(&ProgramEntry) -> bool) -> Changes {
        let known = Known {
            programs: old,
            is_there,
            links: Vec::new(),
            replaced: None,
        };
        Changes::new(&known, found).0
    }
    fn known(name: &str, target: &str, shown: bool) -> ProgramEntry {
        found(name, target).entry(ProgramId::new(), shown)
    }

    #[test]
    fn a_new_bottle_shows_one() {
        let c = changes(
            &[],
            &[found("App", r"C:\A\a.exe"), found("Tool", r"C:\A\t.exe")],
            &|_| true,
        );
        assert_eq!(c.added.iter().map(|e| e.shown).collect::<Vec<_>>(), [true, false]);
        assert_eq!(c.main, Some(c.added[0].id));
        assert_eq!(c.touched(), [c.added[0].id, c.added[1].id]);
    }

    #[test]
    fn updates_keep_ids() {
        let old = [
            known("My App", r"C:\App 1.0\app.exe", true),
            known("Old Tool", r"C:\App 1.0\tool.exe", false),
            known("Other", r"C:\Other\other.exe", true),
        ];
        let is_there = |e: &ProgramEntry| e.name == "Other";
        let c = changes(&old, &[found("My App 2.0", r"C:\App 2.0\app64.exe")], &is_there);
        assert_eq!((c.main, c.added.len()), (Some(old[0].id), 0));
        assert_eq!(c.dropped, [old[1].id]);

        // By the file's name when the shortcut is called something else.
        let c = changes(&old, &[found("Brand New Name", r"C:\App 2.0\APP.exe")], &is_there);
        assert_eq!(c.main, Some(old[0].id));

        // Renamed meanwhile: the name stays.
        let mut b = BottleFile {
            schema: 1,
            id: BottleId::new(),
            name: "x".into(),
            kind: BottleKind::Program,
            engine: EngineId("e".into()),
            live_tree: 1,
            previous_tree: None,
            files_folder: "x".into(),
            high_resolution: false,
            fast_sync: true,
            language: String::new(),
            runtimes: Default::default(),
            folders: Vec::new(),
            programs: old.to_vec(),
            additions: Vec::new(),
            moved: Vec::new(),
            failed_move: None,
        };
        b.programs[0].name = "Mine".into();
        c.apply(&mut b);
        c.apply(&mut b);
        assert_eq!(b.programs.len(), 2);
        assert_eq!(b.programs[0].name, "Mine");
        assert_eq!(
            b.programs[0].target,
            Target::Windows {
                path: r"C:\App 2.0\APP.exe".into()
            }
        );
    }

    #[test]
    fn an_added_program_gets_its_own_tile() {
        let old = [known("App", r"C:\A\a.exe", true)];
        let c = changes(&old, &[found("Game", r"C:\G\g.exe")], &|_| true);
        assert!(c.added[0].shown);
        // An update that brings something new along does not.
        let both = [found("Game", r"C:\G\g.exe"), found("App", r"c:\a\A.exe")];
        let c = changes(&old, &both, &|_| true);
        assert!(!c.added[0].shown);
        assert_eq!(c.moved[0].from.id, old[0].id);
    }
}
