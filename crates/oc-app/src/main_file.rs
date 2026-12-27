//! Which file of a program starts it. We choose when it is added, and the person may know better.

use crate::{
    App, Core,
    background::Task,
    disk::{micros_now, save_picture},
    drops::Place,
    failure::{Logged, cannot_open, refused},
    library::main_program,
    views::{FoundProgram, path_text},
};
use oc_archive::OwnProgram;
use oc_engine::paths::to_windows;
use oc_model::*;
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

const CHOICE_ICON: u32 = 128;
const OWN_ICON: u32 = 256;

/// Rows of a list from which the person picks a program. `pictures`: where their icons go.
pub(crate) fn rows(programs: &[OwnProgram], pictures: &Path) -> Vec<FoundProgram> {
    let icon = |o: &OwnProgram| {
        let png = oc_shell::program_icon(&o.path, CHOICE_ICON)
            .logged("read an icon")
            .flatten()?;
        // By its path, which can be longer than a file name: two files of a program often have one name.
        let mut hash = DefaultHasher::new();
        o.path.hash(&mut hash);
        let picture = pictures.join(format!("{:016x}.png", hash.finish()));
        save_picture(&picture, &png).logged("save an icon")?;
        Some(path_text(&picture))
    };
    let row = |o: &OwnProgram| FoundProgram {
        path: path_text(&o.path),
        name: o.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        description: o.description.clone(),
        folder: o.place.clone(),
        icon_path: o.has_icon.then(|| icon(o)).flatten(),
        is_best: o.is_best,
        is_likely: o.is_likely,
    };
    programs.iter().map(row).collect()
}

impl App {
    /// The program's own files that could start it, the likely ones first.
    pub fn start_files(&self, program: &str) -> Result<Vec<FoundProgram>> {
        let core = &self.core;
        core.with(program, |b, p| {
            let place = Place::of(core, b, p)?;
            let mut found = oc_archive::own_programs(&place.whole, &p.name)?;
            core.recommend(b, p, &place.file, &mut found)?;
            // Emptied at the next start of the app, like all that lies there.
            let pictures = core.layout().work(JobId(p.id.0));
            Ok(rows(&found, &pictures))
        })
    }

    /// From now on this file starts the program, and gives it its icon. Its name, settings and saved files stay.
    pub fn set_start_file(&self, program: &str, path: &str) -> Result<()> {
        let core = &self.core;
        let _change = core.changes.begin()?;
        core.with(program, |b, p| {
            if core.is_in_use(b) {
                return Err(OcError::new(Code::BottleBusy, "a program runs in the bottle"));
            }
            let start = core.start_of(b, p, Path::new(path))?;
            let was_wrong = core.did_not_start(b, p)?;
            core.change_program(program, &mut |b, at| {
                if b.programs[at].fixed_by_itself {
                    // That was about the other file.
                    let id = b.programs[at].id;
                    oc_help::undo_all(b, id);
                    b.programs[at].fixed_by_itself = false;
                }
                let p = &mut b.programs[at];
                p.target = Target::Windows {
                    path: start.path.clone(),
                };
                p.work_dir.clone_from(&start.work_dir);
                (p.arch, p.class) = (start.arch, start.class);
                Ok(())
            })?;
            core.with(program, |b, new| {
                core.starts().update(b, new, |s| {
                    if let (true, Target::Windows { path }) = (was_wrong, &p.target) {
                        s.wrong.push(path.clone());
                    }
                    s.wrong.retain(|file| !file.eq_ignore_ascii_case(&start.path));
                    s.chosen_at = micros_now();
                })
            })?;
            core.renew_icon(b, p.id, &start.file)
                .logged("take the icon of the new main program");
            core.build_launcher(p.id)?;
            core.reread(b.id);
            core.background.add(Task::Measure(b.id));
            Ok(())
        })
    }

    /// Makes an entry of its own for another file of a program, for "More from this program". Returns the one that is there
    /// when there is one.
    pub fn add_start_file(&self, program: &str, path: &str) -> Result<String> {
        let core = &self.core;
        let _change = core.changes.begin()?;
        core.with(program, |b, p| {
            let start = core.start_of(b, p, Path::new(path))?;
            let is_it = |e: &&ProgramEntry| matches!(&e.target, Target::Windows { path } if path.eq_ignore_ascii_case(&start.path));
            if let Some(known) = b.programs.iter().find(is_it) {
                return Ok(known.id.to_string());
            }
            let place = Place::of(core, b, p)?;
            let about = oc_archive::about_program(&start.file, &place.whole, &p.name)?;
            let new = ProgramEntry {
                id: ProgramId::new(),
                name: about.title,
                target: Target::Windows { path: start.path },
                args: Vec::new(),
                work_dir: start.work_dir,
                arch: start.arch,
                class: start.class,
                shown: false,
                settings: ProgramSettings::default(),
                fixes: Vec::new(),
                fixed_by_itself: false,
                set_by_fix: None,
            };
            core.change(b.id, &mut |b| {
                b.programs.push(new.clone());
                Ok(())
            })?;
            core.renew_icon(b, new.id, &start.file).logged("take the icon of a program");
            core.reread(b.id);
            Ok(new.id.to_string())
        })
    }
}

/// What a program is started with.
struct Start {
    file: PathBuf,
    /// The same for Windows.
    path: String,
    work_dir: String,
    arch: Arch,
    class: ProgramClass,
}

/// Not a file that is known to be for something else.
fn could_start(o: &OwnProgram) -> bool {
    o.is_likely || o.purpose.is_none()
}

impl Core {
    /// Could another file of its folder be the right one? Then the present one's name, when that is only a launcher or a helper.
    pub fn other_choice(&self, b: &BottleFile, p: &ProgramEntry) -> Option<Option<String>> {
        if b.kind != BottleKind::Program {
            return None;
        }
        let place = Place::of(self, b, p).ok()?;
        let found = oc_archive::own_programs(&place.whole, &p.name).logged("look for other programs")?;
        let wrong = self.wrong_files(b, p);
        let could_be = |o: &OwnProgram| o.path != place.file && could_start(o) && !wrong.contains(&o.path);
        found.iter().any(could_be).then(|| {
            let now = found.iter().find(|o| o.path == place.file)?;
            now.purpose?;
            Some(place.file.file_name()?.to_string_lossy().into_owned())
        })
    }

    /// Has its present main file failed the last time, and never worked?
    fn did_not_start(&self, b: &BottleFile, p: &ProgramEntry) -> Result<bool> {
        let known = self.starts().read(b, p);
        let sessions = self.store.sessions(b.id)?;
        let last = sessions.iter().find(|s| s.program == Some(p.id));
        let last = last.filter(|s| s.main_start >= known.chosen_at);
        let is_bad =
            |s: &SessionFile| s.start.failure.is_some() || matches!(s.outcome, Outcome::Crashed | Outcome::NoWindow);
        Ok(known.proven.is_empty() && last.is_some_and(is_bad))
    }

    /// Main files that were given up because the program did not start with them.
    fn wrong_files(&self, b: &BottleFile, p: &ProgramEntry) -> Vec<PathBuf> {
        let wrong = self.starts().read(b, p).wrong;
        wrong.iter().filter_map(|path| self.to_mac(b, path)).collect()
    }

    /// Never recommends a file that has just failed: then it is the next likely one, or none.
    fn recommend(&self, b: &BottleFile, p: &ProgramEntry, now: &Path, found: &mut [OwnProgram]) -> Result<()> {
        let mut wrong = self.wrong_files(b, p);
        if self.did_not_start(b, p)? {
            wrong.push(now.to_owned());
        }
        if !found.iter().any(|o| o.is_best && wrong.contains(&o.path)) {
            return Ok(());
        }
        found.iter_mut().for_each(|o| o.is_best = false);
        let mut left: Vec<_> = found
            .iter_mut()
            .filter(|o| could_start(o) && !wrong.contains(&o.path))
            .collect();
        left.sort_by_key(|o| !o.is_likely);
        if let Some(next) = left.first_mut() {
            next.is_best = true;
        }
        Ok(())
    }

    /// The program that a bottle is about.
    pub fn main_of(&self, bottle: BottleId) -> Result<ProgramId> {
        let b = self.store.load(bottle)?;
        let main = main_program(&b).map(|p| p.id);
        main.ok_or_else(|| OcError::new(Code::NotFound, "the bottle has no program"))
    }

    fn start_of(&self, b: &BottleFile, p: &ProgramEntry, chosen: &Path) -> Result<Start> {
        let place = Place::of(self, b, p)?;
        let real = |path: &Path| fs::canonicalize(path).map_err(|e| cannot_open(path, e));
        let (file, root) = (real(chosen)?, real(&place.whole)?);
        let below = file.strip_prefix(&root).map_err(|_| {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            refused(&format!(
                "“{name}” does not belong to this program. Choose a file in the program’s own folder."
            ))
        })?;
        let file = place.whole.join(below);
        let windows = |path: &Path| to_windows(b, &self.layout(), b.live_tree, path);
        let odd = || refused("Windows has no way to write the name of this file.");
        // A batch file is as the program that it starts.
        let runs = oc_inspect::started_by(&file).pop().unwrap_or_else(|| file.clone());
        let pe = oc_inspect::whole_info(&runs)?;
        if pe.is_dll {
            return Err(refused("This file is a part of a program and cannot be started."));
        }
        let development = oc_inspect::development(&runs)?.and_then(|d| d.work_dir);
        Ok(Start {
            path: windows(&file).ok_or_else(odd)?,
            work_dir: development.and_then(|folder| windows(&folder)).unwrap_or_default(),
            arch: pe.arch,
            class: oc_inspect::class_of(&pe),
            file,
        })
    }

    /// Keeps the old one when the file has none.
    fn renew_icon(&self, b: &BottleFile, program: ProgramId, file: &Path) -> Result<()> {
        let Some(png) = oc_shell::program_icon(file, OWN_ICON)? else {
            return Ok(());
        };
        save_picture(&self.layout().icons(b.id).join(format!("{program}.png")), &png)
    }
}
