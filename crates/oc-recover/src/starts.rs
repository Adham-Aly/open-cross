//! The file with what is known about the starts of a program.

use crate::digest;
use oc_bottles::files;
use oc_engine::paths::to_mac;
use oc_model::*;
use rustix::fs::{FlockOperation, flock};
use std::{
    fs::{self, File},
    io,
    path::Path,
};

/// Settings a program has run with. A person who goes back and forth between a few is asked nothing twice.
const PROVEN: usize = 8;
/// Fixes that a report still names.
const TRIED: usize = 20;

/// Reads and changes these files. The helper and the app do that at the same time.
#[derive(Clone)]
pub struct Starts {
    layout: Layout,
}

impl Starts {
    pub fn new(layout: Layout) -> Self {
        Self { layout }
    }

    fn files_of(&self, b: &BottleFile, p: &ProgramEntry) -> String {
        let program = match &p.target {
            Target::Windows { path } => to_mac(b, &self.layout, b.live_tree, path),
            Target::SteamGame { .. } => None,
        };
        digest::files(&b.engine, program.as_deref())
    }

    /// What counts for the program as it is now. Nothing is known about one that was never opened, and nothing any more after its
    /// files have changed.
    pub fn read(&self, b: &BottleFile, p: &ProgramEntry) -> StartFile {
        let files = self.files_of(b, p);
        let stored = self.stored(b.id, p.id);
        let old = match stored {
            Some(s) if s.files == files => return s,
            old => old,
        };
        // How a person likes to play a game does not change with an update, and what was tried has been tried.
        let (full_screen, keeps_full_screen, wrong, chosen_at, tried) = old
            .map(|s| (s.full_screen, s.keeps_full_screen, s.wrong, s.chosen_at, s.tried))
            .unwrap_or_default();
        StartFile {
            schema: 1,
            files,
            proven: Vec::new(),
            announce: None,
            trial: None,
            asked_for_picture: false,
            wish: None,
            failed: Vec::new(),
            declined: Vec::new(),
            full_screen,
            keeps_full_screen,
            wrong,
            chosen_at,
            tried,
            no_help: Vec::new(),
            used_up: String::new(),
        }
    }

    /// As it was written, whatever has become of the program since. A damaged file is as good as none.
    pub fn stored(&self, b: BottleId, p: ProgramId) -> Option<StartFile> {
        match files::read(&self.layout.start_file(b, p)) {
            Ok(file) => Some(file),
            Err(e) if e.code == Code::NotFound => None,
            Err(e) => {
                tracing::warn!("what is known about the starts of {p} is lost: {e}");
                None
            }
        }
    }

    /// Changes the file. Nobody else does so meanwhile.
    pub fn update<T>(&self, b: &BottleFile, p: &ProgramEntry, change: impl FnOnce(&mut StartFile) -> T) -> Result<T> {
        let path = self.layout.start_file(b.id, p.id);
        let folder = path.parent().unwrap_or(Path::new("/"));
        let failed =
            |e: io::Error| OcError::new(Code::Internal, format!("cannot use {}", folder.display())).caused_by(e);
        // Not the folder of the bottle: when that is gone, the bottle was removed and must not come back.
        match fs::create_dir(folder) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(failed(e)),
            _ => {}
        }
        // Closing it lets the next one in.
        let one = File::open(folder).map_err(failed)?;
        flock(&one, FlockOperation::LockExclusive).map_err(|e| failed(e.into()))?;
        let before = self.read(b, p);
        let mut file = before.clone();
        let done = change(&mut file);
        if file != before {
            files::write(&path, &file)?;
        }
        Ok(done)
    }

    /// The program has run normally with these settings, and is left alone from now on.
    pub fn note_proven(&self, b: &BottleFile, p: &ProgramEntry, settings: &str) -> Result<()> {
        self.update(b, p, |s| {
            if !s.proven.iter().any(|known| known == settings) {
                s.proven.insert(0, settings.into());
                s.proven.truncate(PROVEN);
            }
        })
    }

    /// The person tries something. `b` is the bottle with it.
    pub fn note_tried(&self, b: &BottleFile, p: &ProgramEntry, remedy: &Remedy, at: u64) -> Result<()> {
        self.update(b, p, |s| {
            s.tried.push(Tried {
                remedy: remedy.clone(),
                at,
                settings: digest::settings(b, p),
            });
            let too_many = s.tried.len().saturating_sub(TRIED);
            s.tried.drain(..too_many);
        })
    }

    /// The bottle as programs should start in it now: with the changes that are being tried. Everything that writes the
    /// engine's rules or settings starts from this, and nothing else does.
    pub fn effective(&self, b: &BottleFile) -> BottleFile {
        let mut all = b.clone();
        for p in &b.programs {
            if let Some(known) = self.stored(b.id, p.id) {
                all = with_trial(&all, p.id, &known);
            }
        }
        all
    }
}

/// The bottle with the change that is being tried for this program, if there is one. A component is in the tree already.
///
/// Like Try a Fix it begins with the settings from before, and knows what did not help: some changes depend on that.
pub fn with_trial(b: &BottleFile, p: ProgramId, known: &StartFile) -> BottleFile {
    let mut b = b.clone();
    let Some(trial) = known.trial.as_ref().filter(|t| t.step != TrialStep::Installing) else {
        return b;
    };
    if trial.remedy.id == FixId::AddRuntime {
        return b;
    }
    apply(&mut b, p, known, &trial.remedy, true);
    b
}

/// Sets a fix. `by_itself`: it is the app that tries it, not the person.
pub fn apply(b: &mut BottleFile, p: ProgramId, known: &StartFile, remedy: &Remedy, by_itself: bool) {
    if let Some(program) = b.programs.iter_mut().find(|e| e.id == p) {
        program.fixed_by_itself = by_itself;
    }
    oc_help::apply(remedy, b, p, &tried(known));
}

/// What is known not to help the program, whoever has tried it. There are many components, so none is among them.
pub fn tried(known: &StartFile) -> Vec<FixId> {
    let failed = known.failed.iter().map(|r| r.id).chain(known.no_help.iter().copied());
    failed.filter(|id| *id != FixId::AddRuntime).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Case {
        _dir: tempfile::TempDir,
        starts: Starts,
        b: BottleFile,
    }
    fn case() -> Case {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::inside(dir.path());
        let mut b = oc_testkit::bottle("Fx");
        b.programs.push(oc_testkit::program("Fx", r"C:\Fx\fx.exe"));
        let folder = layout.tree(b.id, b.live_tree).join("drive_c/Fx");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("fx.exe"), "one").unwrap();
        Case {
            _dir: dir,
            starts: Starts::new(layout),
            b,
        }
    }
    fn trial(id: FixId) -> Trial {
        Trial {
            opening: 1,
            number: 1,
            step: TrialStep::Running,
            since: 1,
            remedy: Remedy { id, runtime: None },
            files: Vec::new(),
        }
    }

    #[test]
    fn what_is_known_ends_with_the_files_it_is_about() {
        let c = case();
        let p = &c.b.programs[0];
        c.starts.note_proven(&c.b, p, "x").unwrap();
        c.starts.note_proven(&c.b, p, "x").unwrap();
        let tried = Tried {
            remedy: trial(FixId::ExactMaths).remedy,
            at: 5,
            settings: "x".into(),
        };
        let change = |s: &mut StartFile| {
            (s.full_screen, s.keeps_full_screen) = (Some(true), true);
            s.wrong = vec![r"C:\Fx\setup.exe".into()];
            s.tried = vec![tried.clone()];
            (s.chosen_at, s.used_up) = (4, "x".into());
        };
        c.starts.update(&c.b, p, change).unwrap();
        assert_eq!(c.starts.read(&c.b, p).proven, ["x"]);
        let file = to_mac(&c.b, &c.starts.layout, c.b.live_tree, r"C:\Fx\fx.exe").unwrap();
        fs::write(file, "a new version").unwrap();
        let known = c.starts.read(&c.b, p);
        assert!(known.proven.is_empty());
        assert_eq!((known.full_screen, known.keeps_full_screen), (Some(true), true));
        assert_eq!((known.wrong.len(), known.chosen_at), (1, 4));
        // What was tried with the old files is worth telling, but new ones may well be helped by it.
        assert_eq!((known.tried, known.used_up.as_str()), (vec![tried], ""));
    }

    /// No fix sets these, so none may take them away, whatever was tried before it: by the person, or by the app itself.
    #[test]
    fn what_no_fix_sets_stays_the_persons() {
        let mut c = case();
        let chosen = ProgramSettings {
            apple_opengl: true,
            performance_overlay: true,
            env: [("A".to_owned(), "b".to_owned())].into(),
            ..ProgramSettings::default()
        };
        c.b.programs[0].settings = chosen.clone();
        let p = c.b.programs[0].id;
        let keeps = |b: &BottleFile, what: &str| {
            let s = &b.programs[0].settings;
            let now = (s.apple_opengl, s.performance_overlay, &s.env);
            assert_eq!(now, (true, true, &chosen.env), "{what}");
        };
        for before in oc_help::setting_fixes() {
            for next in oc_help::setting_fixes() {
                let what = format!("{before}, then {next}");
                let mut by_person = c.starts.read(&c.b, &c.b.programs[0]);
                let mut by_itself = by_person.clone();
                by_person.no_help = vec![before];
                by_itself.failed = vec![trial(before).remedy];
                by_itself.trial = Some(trial(next));
                for known in [&by_person, &by_itself] {
                    let mut b = c.b.clone();
                    apply(&mut b, p, known, &trial(next).remedy, false);
                    keeps(&b, &what);
                    oc_help::undo_all(&mut b, p);
                    assert_eq!(b.programs[0].settings, chosen, "{what}");
                }
                keeps(&with_trial(&c.b, p, &by_itself), &what);
            }
        }
    }

    #[test]
    fn a_damaged_file_is_as_good_as_none() {
        let c = case();
        let p = &c.b.programs[0];
        c.starts.note_proven(&c.b, p, "x").unwrap();
        fs::write(c.starts.layout.start_file(c.b.id, p.id), "schema = ").unwrap();
        assert!(c.starts.read(&c.b, p).proven.is_empty());
        c.starts.note_proven(&c.b, p, "y").unwrap();
        assert_eq!(c.starts.read(&c.b, p).proven, ["y"]);
    }

    #[test]
    fn a_removed_bottle_does_not_come_back() {
        let c = case();
        fs::remove_dir_all(c.starts.layout.bottle(c.b.id)).unwrap();
        assert!(c.starts.note_proven(&c.b, &c.b.programs[0], "x").is_err());
        assert!(!c.starts.layout.bottle(c.b.id).exists());
    }

    #[test]
    fn a_trial_changes_a_copy_and_ends_without_a_trace() {
        let mut c = case();
        c.b.programs[0].settings.performance_overlay = true;
        let p = c.b.programs[0].clone();
        assert_eq!(c.starts.effective(&c.b), c.b);
        c.starts
            .update(&c.b, &p, |s| {
                s.failed = vec![Remedy {
                    id: FixId::UseDirect3d11,
                    runtime: None,
                }];
                s.trial = Some(trial(FixId::CompatibleGraphics));
            })
            .unwrap();
        let now = c.starts.effective(&c.b);
        let s = &now.programs[0].settings;
        // Compatible graphics have no Direct3D 12, so it stays hidden, as with Try a Fix.
        assert!(s.graphics == Graphics::Compatible && s.hide_direct3d12 && s.performance_overlay);
        assert_eq!(now.programs[0].fixes, [FixId::CompatibleGraphics]);
        c.starts.update(&c.b, &p, |s| s.trial = None).unwrap();
        assert_eq!(c.starts.effective(&c.b), c.b);
    }

    /// Goes over the table of fixes. Until one has helped, `bottle.toml` knows nothing of it: whatever ends the attempt, a fault
    /// of the program, of the app or of the Mac, only this file can be left.
    #[test]
    fn every_trial_ends_without_a_trace() {
        let c = case();
        let p = &c.b.programs[0];
        for id in oc_help::setting_fixes() {
            c.starts.update(&c.b, p, |s| s.trial = Some(trial(id))).unwrap();
            assert_ne!(c.starts.effective(&c.b), c.b, "{id} changes nothing");
            c.starts
                .update(&c.b, p, |s| {
                    s.failed.extend(s.trial.take().map(|t| t.remedy));
                })
                .unwrap();
            assert_eq!(c.starts.effective(&c.b), c.b, "{id}");
        }
    }

    #[test]
    fn a_component_is_no_setting() {
        let c = case();
        let known = StartFile {
            trial: Some(trial(FixId::AddRuntime)),
            ..c.starts.read(&c.b, &c.b.programs[0])
        };
        assert_eq!(with_trial(&c.b, c.b.programs[0].id, &known), c.b);
    }
}
