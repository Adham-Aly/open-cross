//! The library as the interface shows it, kept in memory. Files are read again only when they have changed.
//!
//! This file reads them and says when something is new; `state` turns what is known into what is shown.

mod state;

use crate::{
    App, Core,
    app::Place,
    background::Task,
    disk::{problems, toml_files, written},
    engines,
    failure::Logged,
    starts::Attempt,
    storage::engine_download,
    sync::lock,
    views::*,
};
use oc_bottles::{files, safe_fs};
use oc_model::*;
use oc_recover::Starts;
use state::{Known, Problem, Seen, State, is_live};
pub(crate) use state::{NoFixLeft, Notes, chooser, ended_badly, main_program};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    os::unix::fs::MetadataExt,
    path::Path,
    sync::{Mutex, MutexGuard},
    time::Instant,
};

#[derive(Default)]
pub(crate) struct Cache {
    state: Mutex<State>,
    /// Held while files are read, so that what was read later is also stored later.
    reading: Mutex<()>,
}

/// Tells whether a file or folder may have changed. All our files are replaced, never written into, so their folder
/// changes with them.
type Stamp = Option<(i64, i64, u64, u64)>;

fn stamp(path: &Path) -> Stamp {
    fs::metadata(path)
        .ok()
        .map(|m| (m.mtime(), m.mtime_nsec(), m.ino(), m.size()))
}

impl App {
    pub fn library(&self) -> Result<Library> {
        let core = &self.core;
        if !core.cache.state().looked {
            core.look();
        }
        // First, so that the programs of a job that is done are always there.
        let (jobs, work) = core.jobs.views();
        let p = core.place();
        let (engine, programs) = {
            let mut state = core.cache.state();
            let now = state.compose(&p, &work);
            state.announced = Some(now.clone());
            now
        };
        Ok(Library { engine, programs, jobs })
    }

    /// Hides the problem of a program for good.
    pub fn acknowledge(&self, program: &str) -> Result<()> {
        let core = &self.core;
        core.with(program, |b, p| {
            core.forget_problem(p.id)?;
            for mut session in core.store.sessions(b.id)? {
                if session.program == Some(p.id) && ended_badly(&session).is_some() {
                    session.acknowledged = true;
                    core.store.save_session(b.id, &session)?;
                }
            }
            core.reread(b.id);
            Ok(())
        })
    }
}

impl Cache {
    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }
}

impl Core {
    /// Looks at everything that may have changed. Costs one question to the disk for each file that has not.
    pub fn look(&self) {
        let p = self.place();
        {
            let _reading = lock(&self.cache.reading);
            // Without the list nothing is known to be gone.
            let ids = self.store.ids().logged("list bottles");
            if let Some(ids) = &ids {
                self.cache.state().bottles.retain(|id, _| ids.contains(id));
            }
            for id in ids.unwrap_or_default() {
                self.look_at(&p, id, false);
            }
            self.look_at_problems(&p);
            let ready = engines::is_ready(&p);
            let download = if ready { 0 } else { engine_download(&p.layout) };
            let mut state = self.cache.state();
            (state.engine_ready, state.engine_download) = (ready, download);
        }
        // People move, rename and delete the Mac apps in Finder.
        if stamp(&p.layout.launchers) != self.cache.state().launchers_stamp {
            self.look_for_launchers();
        } else {
            self.announce();
        }
    }

    /// After a change to one bottle.
    pub fn reread(&self, id: BottleId) {
        {
            let _reading = lock(&self.cache.reading);
            let p = self.place();
            self.look_at(&p, id, true);
            self.look_at_problems(&p);
        }
        self.announce();
    }

    /// Whoever finds that a bottle is new, or that nothing runs in it any more, is the only one who does: what follows from
    /// it is given to the background here.
    fn look_at(&self, p: &Place, id: BottleId, in_full: bool) {
        let l = &p.layout;
        // Before the files: a change in between is then found by the next look.
        let stamps = || {
            [
                stamp(&l.bottle_file(id)),
                stamp(&l.sessions(id)),
                stamp(&l.icons(id)),
                stamp(&l.starts(id)),
            ]
        };
        let mut now = stamps();
        let known = self.cache.state().bottles.get(&id).map(|k| k.stamps);
        let changed = |now: &[Stamp; 4], i: usize| in_full || known.is_none_or(|k| k[i] != now[i]);

        let concerns_fixes = [0, 1, 3].into_iter().any(|i| changed(&now, i));
        // Before anybody hears that a fix has not helped: it is said that the settings are back.
        if concerns_fixes && self.take_back_failed(id).logged("take back a fix that did not help") == Some(true) {
            now = stamps();
        }
        if changed(&now, 0) {
            // A bottle that is new or damaged is not shown; `Store` logs the damage.
            let file = self.store.load(id).ok().filter(|b| b.live_tree != 0);
            let own = |b: &BottleFile| {
                let file = |p: &ProgramEntry| Some((p.id, self.file_of(b, p)?));
                b.programs.iter().filter_map(file).collect::<HashMap<_, _>>()
            };
            let main_files = file.as_ref().map(own).unwrap_or_default();
            let mut state = self.cache.state();
            match (state.bottles.get_mut(&id), file) {
                (Some(known), Some(file)) => known.file = file,
                (None, Some(file)) => {
                    state.bottles.insert(id, Known::new(file));
                    self.background.add(Task::Measure(id));
                }
                (_, None) => {
                    state.bottles.remove(&id);
                    return;
                }
            }
            if let Some(known) = state.bottles.get_mut(&id) {
                known.main_files = main_files;
            }
        }
        // A program that has run may have brought itself to another version.
        if changed(&now, 0) || changed(&now, 1) {
            let file = self.cache.state().bottles.get(&id).map(|k| k.file.clone());
            let earlier = file.and_then(|b| self.store.earlier_saves(&b).logged("look for earlier saves"));
            if let Some(known) = self.cache.state().bottles.get_mut(&id) {
                known.earlier = earlier.unwrap_or_default();
            }
        }
        let sessions = changed(&now, 1)
            .then(|| self.store.sessions(id).logged("read sessions"))
            .flatten();
        let icons = changed(&now, 2).then(|| icons(&l.icons(id)));
        let starts = changed(&now, 3).then(|| starts(l, id));
        let beyond_fixes = concerns_fixes.then(|| self.beyond_fixes(id).logged("look for a fix that is left"));
        let restart = written(&l.restart(id));
        let mut state = self.cache.state();
        let Some(bottle) = state.bottles.get_mut(&id) else {
            return;
        };
        let mut has_ended = bottle.is_live();
        if let Some(sessions) = sessions {
            has_ended |= sessions.iter().any(|s| bottle.is_new_end(s));
            bottle.sessions = sessions.into_iter().map(|file| Seen { file, live: false }).collect();
        }
        for s in &mut bottle.sessions {
            s.live = is_live(&s.file);
        }
        if let Some(icons) = icons {
            bottle.icons = icons;
        }
        if let Some(starts) = starts {
            bottle.starts = starts;
        }
        if let Some(found) = beyond_fixes.flatten() {
            bottle.beyond_fixes = found;
        }
        bottle.changed = restart;
        bottle.stamps = now;
        if has_ended && !bottle.is_live() {
            bottle.notes.games.clear();
            bottle.notes.files_size = None;
            // What ended before the first look is left to `startup`.
            if known.is_some() {
                if oc_recover::untried_engine(l, &bottle.file).is_some() {
                    self.background.add(Task::Move(id));
                }
                self.background.add(Task::Tidy(id));
                self.background.add(Task::Measure(id));
                self.background.add(Task::DropEngines);
            }
        }
    }

    fn look_at_problems(&self, p: &Place) {
        let now = stamp(&p.layout.problems());
        if self.cache.state().problems_stamp == now {
            return;
        }
        let mut found: HashMap<ProgramId, Problem> = HashMap::new();
        for (path, file) in problems(&p.layout) {
            let Some(written) = written(&path) else { continue };
            // Of several, the newest.
            if found.get(&file.program).is_none_or(|p| p.written < written) {
                found.insert(file.program, Problem { file, written });
            }
        }
        let mut state = self.cache.state();
        state.problems = found;
        state.problems_stamp = now;
    }

    /// Tells the interface what is new since it last asked.
    pub fn announce(&self) {
        let p = self.place();
        let work = self.jobs.views().1;
        let mut state = self.cache.state();
        let lost = state.settle_starting();
        let new_stalls = state.new_stalls();
        let now = state.compose(&p, &work);
        let stalled = |v: &&ProgramView| new_stalls.iter().any(|p| p.to_string() == v.id);
        let questions: Vec<_> = (now.1.iter().filter(stalled))
            .filter_map(|v| Some((v.id.clone(), v.not_responding.clone()?)))
            .collect();
        let changed = state.announced.as_ref() != Some(&now);
        state.announced = Some(now);
        if !state.looked {
            state.told_until = noted(&p.layout);
        }
        let problems = state.new_problems(&p.layout, &work.unfinished);
        drop(state);
        if changed {
            self.bell.library();
        }
        for (program, message) in problems {
            self.bell.problem(program.to_string(), message);
        }
        for (program, message) in questions {
            self.bell.problem(program, message);
        }
        for program in lost {
            self.note_lost(program).logged("note that a program did not open");
        }
    }

    pub fn told_until(&self) -> u64 {
        self.cache.state().told_until
    }
    /// Notes up to when it was told what went wrong, or the next run would tell the same once more. Only for a process with
    /// somebody in front of it.
    pub fn note_told(&self, until: u64) {
        let l = self.layout();
        if until > noted(&l) {
            files::write(&l.told(), &ToldFile { schema: 1, until }).logged("note what was told");
        }
    }

    /// Leaves the problem that the helper would have left. The next look finds it.
    fn note_lost(&self, program: ProgramId) -> Result<()> {
        let (bottle, at) = self.store.find(program)?;
        let hint = format!("“{}” did not open. Try again.", bottle.programs[at].name);
        let problem = ProblemFile {
            schema: 1,
            bottle: bottle.id,
            program,
            code: Code::Internal,
            detail: "nothing was heard of the helper".into(),
            params: BTreeMap::from([("hint".into(), hint)]),
        };
        files::write(&self.layout().problem_file(program), &problem)
    }

    pub fn look_for_launchers(&self) {
        let l = &self.layout();
        // Before the look: a change in between is then found by the next one.
        let now = stamp(&l.launchers);
        let found = oc_launchers::paths(l).logged("look for launchers");
        self.know(|state| {
            if let Some(found) = found {
                (state.launchers, state.launchers_stamp) = (found, now);
            }
        });
    }

    /// Changes what is known, and tells the interface. `change` must be quick.
    fn know(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.cache.state());
        self.announce();
    }

    /// The person does not want to be asked about this start any more.
    pub fn keep_waiting(&self, program: ProgramId) {
        self.know(|state| state.keep_waiting(program));
    }

    /// Whether `program` is starting. `false` also forgets that it was.
    pub fn set_starting(&self, program: ProgramId, starting: bool) {
        self.know(|state| {
            if starting {
                state.starting.insert(program, Instant::now());
            } else {
                state.starting.remove(&program);
            }
        });
    }
    pub fn attempts(&self) -> Vec<Attempt> {
        self.cache.state().attempts()
    }
    pub fn is_launching(&self, bottle: BottleId) -> bool {
        self.cache.state().is_launching(bottle)
    }
    pub fn forget_starting(&self, bottle: BottleId) {
        self.know(|state| state.forget_starting(bottle));
    }

    /// Deletes what the helper wrote about a failed start.
    pub fn forget_problem(&self, program: ProgramId) -> Result<()> {
        let _reading = lock(&self.cache.reading);
        for (path, _) in problems(&self.layout()).filter(|(_, f)| f.program == program) {
            safe_fs::remove(&path)?;
        }
        self.cache.state().problems.remove(&program);
        Ok(())
    }

    /// Is a program of this bottle open, by its session files as they are now?
    pub fn is_open(&self, bottle: BottleId) -> Result<bool> {
        Ok(self.store.sessions(bottle)?.iter().any(is_live))
    }

    pub fn set_engine_fault(&self, fault: Option<UiMessage>) {
        self.know(|state| state.engine_fault = fault);
    }
    /// Changes what is known about a bottle beyond its files.
    pub fn note(&self, bottle: BottleId, change: impl FnOnce(&mut Notes)) {
        self.know(|state| {
            if let Some(known) = state.bottles.get_mut(&bottle) {
                change(&mut known.notes);
            }
        });
    }

    /// The bottles as last read.
    pub fn known_bottles(&self) -> Vec<BottleFile> {
        self.cache.state().bottles.values().map(|k| k.file.clone()).collect()
    }
}

fn noted(l: &Layout) -> u64 {
    files::read::<ToldFile>(&l.told()).map_or(0, |f| f.until)
}

fn starts(l: &Layout, id: BottleId) -> HashMap<ProgramId, StartFile> {
    let starts = Starts::new(l.clone());
    let programs = toml_files(&l.starts(id)).filter_map(|path| path.file_stem()?.to_str()?.parse().ok());
    programs.filter_map(|p| Some((p, starts.stored(id, p)?))).collect()
}

/// Programs that have a picture of their own.
fn icons(folder: &Path) -> HashSet<ProgramId> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let names = entries.filter_map(|e| e.file_name().into_string().ok());
    names.filter_map(|n| n.strip_suffix(".png")?.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Something else on the Mac ended the helper at once, or macOS never started it.
    #[test]
    fn a_program_of_which_nothing_is_heard_has_a_problem() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::in_folder(dir.path());
        let core = &app.core;
        let mut b = oc_testkit::bottle("Fx");
        let game = ProgramEntry {
            target: Target::SteamGame { app_id: 70 },
            ..oc_testkit::program("Half", "")
        };
        b.programs = vec![oc_testkit::program("Fx", r"C:\Fx.exe"), game];
        core.store.save(&b).unwrap();
        core.look();
        let long_ago = Instant::now().checked_sub(Duration::from_secs(61)).unwrap();
        for p in &b.programs {
            core.cache.state().starting.insert(p.id, long_ago);
        }
        core.announce();
        let find = |p: usize| {
            let programs = app.library().unwrap().programs;
            programs
                .into_iter()
                .find(|v| v.id == b.programs[p].id.to_string())
                .unwrap()
        };
        core.look();
        assert_eq!(find(0).problem.unwrap().body, "“Fx” did not open. Try again.");
        // Steam is asked to start a game, and may take as long as it likes.
        assert!(find(1).problem.is_none());
        assert!(find(0).state == RunState::Idle && find(1).state == RunState::Idle);
        app.acknowledge(&find(0).id).unwrap();
        assert!(find(0).problem.is_none());
    }
}
