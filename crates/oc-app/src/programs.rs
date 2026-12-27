//! Stop, duplicate, undo and remove. All but Stop end the program first; the interface has asked before.

use crate::{
    App, Core,
    background::Task,
    disk::{mark, micros_now},
    failure::{Logged, refused},
    logging,
    steam::{games_folders, steam_app},
    sync::lock,
    views::path_text,
};
use oc_bottles::{Shared, safe_fs};
use oc_install::steam_folder;
use oc_model::*;
use std::time::Duration;

/// How long Windows programs get to end by themselves.
pub(crate) const STOP_LIMIT: Duration = Duration::from_secs(20);
/// The same when the engine has the registry to write, which a busy Mac takes longer for.
pub(crate) const SAVE_LIMIT: Duration = Duration::from_secs(60);
/// For watchers to write down how their programs ended.
const WATCHER_WAIT: Duration = Duration::from_secs(5);
/// For work that is done in a moment: tidying up after a program, or another start.
const MOMENT: Duration = Duration::from_secs(5);
/// While a bottle moves to the newest engine, which takes some seconds, and longer on a busy Mac.
const MOVE_WAIT: Duration = Duration::from_secs(120);

pub(crate) fn not_saved() -> OcError {
    OcError::new(
        Code::SettingsNotSaved,
        "the engine had to be killed before it saved the registry",
    )
}

impl App {
    /// Ends every program of the bottle. For Steam that includes its games.
    pub fn stop(&self, program: &str) -> Result<()> {
        self.core.with(program, |b, _| self.core.stop(b))
    }

    /// An independent copy with its own bottle, files and Mac apps.
    pub fn duplicate(&self, program: &str) -> Result<()> {
        let core = &self.core;
        core.with(program, |b, _| {
            if b.kind == BottleKind::Steam {
                return Err(refused(
                    "Steam cannot be duplicated, because both would use the same games folder.",
                ));
            }
            // Nobody expects that a copy ends the original.
            if core.is_in_use(b) {
                return Err(OcError::new(
                    Code::BottleBusy,
                    "a program runs in the bottle to be copied",
                ));
            }
            core.alone(b, |b| core.clone_bottle(b))
        })?;
        core.look();
        core.look_for_launchers();
        Ok(())
    }

    /// Back to what the bottle was before its last install.
    pub fn undo_install(&self, program: &str) -> Result<()> {
        let core = &self.core;
        core.with(program, |b, _| {
            if b.previous_tree.is_none() {
                return Err(refused("There is no installation that could be undone."));
            }
            // Before anything is stopped.
            core.require_fitting(b)?;
            let undone = core
                .not_changing(b)
                .and_then(|()| core.stop_and_save(b))
                .and_then(|()| {
                    let p = core.place();
                    oc_install::undo(&core.services(&p, &*core.fetcher), b.id)
                });
            core.reread(b.id);
            core.look_for_launchers();
            core.background.add(Task::Measure(b.id));
            undone
        })
    }

    /// Deletes the whole bottle with all its programs and everything that was made with them, for good. A game is removed by
    /// Steam itself, which asks for that.
    pub fn remove(&self, program: &str) -> Result<()> {
        let core = &self.core;
        core.with_any(program, |b, p| match steam_app(p) {
            Some(game) => core.uninstall_game(b, game),
            None => core.remove(b),
        })
    }
}

impl Core {
    /// Ends every process of the bottle's live tree. When this returns, its watchers have written down the end.
    ///
    /// Also ends what is only starting. Nothing is to be seen of that yet, so the mark comes first: it counts for every
    /// program that was asked for before now. The helper looks at it before it starts one, and the watcher afterwards.
    pub fn stop(&self, b: &BottleFile) -> Result<()> {
        self.stop_within(b, STOP_LIMIT).map(drop)
    }

    /// The same before the bottle is copied. The engine writes the registry when it goes, and a copy must have all of it.
    pub fn stop_and_save(&self, b: &BottleFile) -> Result<()> {
        match self.stop_within(b, SAVE_LIMIT)? {
            true => Ok(()),
            false => Err(not_saved().with("name", &b.name)),
        }
    }

    /// True when nothing had to be killed.
    fn stop_within(&self, b: &BottleFile, limit: Duration) -> Result<bool> {
        let p = self.place();
        // Nothing more is tried for a program that the person has stopped.
        self.jobs.cancel_repairs(b.id);
        self.end_attempts(b.id, None).logged("end what was tried");
        // Without it, on a full disk, watchers report a program that ended badly.
        mark(&p.layout.stopping(b.id), "announce a stop");
        let saved = p.engine.stop_and_save(&p.layout.tree(b.id, b.live_tree), limit)?;
        self.forget_starting(b.id);
        // Watchers hold the bottle until they are done.
        match self.store.lock_exclusive(b.id, WATCHER_WAIT) {
            // What only began when the engine was asked to go was no process of it yet, and may have started it again. Nothing
            // can begin while this is held.
            Ok(_lock) if self.session(b).map_or(true, |s| s.is_some()) => {
                tracing::info!("something of {} began during the stop; stopping it too", b.id);
                p.engine.stop_and_confirm(&p.layout.tree(b.id, b.live_tree), limit)?;
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("a watcher of {} takes long to finish: {e}", b.id),
        }
        self.reread(b.id);
        Ok(saved)
    }

    /// Does a program run in the bottle, or is one about to? Yes, when that cannot be told.
    pub fn is_in_use(&self, b: &BottleFile) -> bool {
        self.is_launching(b.id)
            || self.is_open(b.id).unwrap_or(true)
            || self.session(b).map_or(true, |s| s.is_some_and(|s| runs_programs(&s)))
    }

    pub fn session(&self, b: &BottleFile) -> Result<Option<Session>> {
        let p = self.place();
        p.engine.session(&p.layout.tree(b.id, b.live_tree))
    }

    /// Gives work that is done in a moment the time for it, before a job wants the bottle for itself.
    pub fn wait_for_quiet(&self, bottle: BottleId) {
        if self.store.load(bottle).is_ok() && self.is_open(bottle).is_ok_and(|open| !open) {
            // Whoever holds it longer is reported by the job.
            let _ = self.store.lock_exclusive(bottle, MOMENT);
        }
    }

    /// Keeps the bottle as it is while a program is started in it. A job is not waited for: that can take minutes.
    pub fn hold(&self, bottle: BottleId) -> Result<Shared> {
        let wait = if self.jobs.works_on(bottle) {
            Duration::ZERO
        } else if oc_recover::next_engine(&self.layout(), &self.store.load(bottle)?).is_some() {
            MOVE_WAIT
        } else {
            MOMENT
        };
        self.store.lock_shared(bottle, wait)
    }

    /// Fails while a job changes the bottle.
    pub fn not_changing(&self, b: &BottleFile) -> Result<()> {
        if self.jobs.has_bottle(b.id) {
            return Err(OcError::new(Code::BottleChanging, "a job works on this bottle"));
        }
        Ok(())
    }

    /// Stops the bottle and runs `work` while nothing can start in it. All that was saved is in it then, the registry too.
    pub fn alone<T>(&self, b: &BottleFile, work: impl FnOnce(&BottleFile) -> Result<T>) -> Result<T> {
        self.not_changing(b)?;
        self.stop_and_save(b)?;
        let _lock = self.store.lock_exclusive(b.id, WATCHER_WAIT)?;
        self.store.settle_earlier_saves(b.id)?;
        work(&self.store.load(b.id)?)
    }

    fn remove(&self, b: &BottleFile) -> Result<()> {
        let l = &self.layout();
        if steam_folder(l, b).is_some() && !safe_fs::exists(&l.steam) {
            return Err(refused(&format!(
                "The games are in “{}”, which is not there now. Connect the disk it is on, then try again. If it is \
                 gone for good, choose another folder for Steam’s games in Settings first.",
                path_text(&l.steam)
            )));
        }
        // Whatever it had to save, and whatever was begun with it, goes as well.
        let stopped = self.not_changing(b).and_then(|()| self.stop(b));
        let removed = stopped.and_then(|()| {
            let _lock = self.store.lock_exclusive(b.id, WATCHER_WAIT)?;
            let b = &self.store.load(b.id)?;
            let words = self.words_of(b);
            // First, because nobody knows the words any more after an interruption.
            logging::forget(l, &words).logged("clean the logs");
            let removed = self.store.delete_with_games(b.id, &games_folders(&self.store, l, b)?);
            if self.store.load(b.id).is_ok() {
                return removed;
            }
            // It has gone from the library, also when something of it is left for the next start.
            // Nobody makes a Mac app of what was read before this.
            let _one = lock(&self.launchers);
            for p in &b.programs {
                // What stays now goes at the next start.
                oc_launchers::remove(l, p.id).logged("remove a Mac app");
                self.forget_problem(p.id).logged("forget a problem");
            }
            self.jobs.forget(b.id);
            self.clear_jobs();
            logging::forget(l, &words).logged("clean the logs");
            removed
        });
        self.look();
        self.look_for_launchers();
        removed
    }

    /// What lines about a bottle and its programs are known by in the logs that all share.
    fn words_of(&self, b: &BottleFile) -> Vec<String> {
        let mut words = vec![b.id.to_string(), b.name.clone(), b.files_folder.clone()];
        for p in &b.programs {
            words.extend([p.id.to_string(), p.name.clone()]);
            let receipt = self.store.receipt(b.id, p.id).logged("read a receipt").flatten();
            words.extend(receipt.map(|r| r.source_name));
            if let Target::Windows { path } = &p.target {
                words.extend(path.rsplit('\\').next().map(str::to_owned));
            }
        }
        words
    }

    /// The original is stopped and locked.
    fn clone_bottle(&self, from: &BottleFile) -> Result<()> {
        let id = BottleId::new();
        let made = self.fill_copy(from, id);
        // Removes everything when it was not made. The next start does the same after an interruption.
        self.store.finish_copy(id).logged("finish a copy");
        for program in made? {
            // The copy is there. When it is opened its Mac app is made again.
            self.build_launcher(program).logged("make a Mac app");
        }
        Ok(())
    }

    /// Makes the bottle `id` from another one and returns its programs.
    fn fill_copy(&self, from: &BottleFile, id: BottleId) -> Result<Vec<ProgramId>> {
        let l = &self.layout();
        let mut new = from.clone();
        new.id = id;
        new.name = self.free_name(&from.name)?;
        (new.previous_tree, new.moved) = (None, Vec::new());
        // Until everything is there it is not a bottle yet.
        new.live_tree = 0;
        new.runtimes.values_mut().for_each(|tree| *tree = 1);
        // One that was taken out can only come back in the original.
        new.additions.retain(|a| a.gone_in.is_none());
        new.additions.iter_mut().for_each(|a| a.tree = 1);
        for e in &mut new.programs {
            let (old, id) = (e.id, ProgramId::new());
            let of_it = new.additions.iter_mut().filter(|a| a.program == Some(old));
            of_it.for_each(|a| a.program = Some(id));
            e.id = id;
            e.name = self.free_name(&e.name)?;
        }
        new.files_folder = self.store.clone_files(&from.files_folder, &new.name, id)?;
        self.store.save(&new)?;
        self.store.place_copied_files(&new)?;
        self.store.clone_tree((from.id, from.live_tree), (id, 1))?;
        self.store.link_user_folders(&new, 1)?;
        for (old, entry) in from.programs.iter().zip(&new.programs) {
            let picture = l.icons(from.id).join(format!("{}.png", old.id));
            if picture.is_file() {
                safe_fs::create_dir_all(&l.icons(id))?;
                safe_fs::copy_in(&picture, &l.icons(id).join(format!("{}.png", entry.id)))?;
            }
            if let Some(mut receipt) = self.store.receipt(from.id, old.id)? {
                // Its files have another date from now on: what is older than that came with the copy.
                (receipt.program, receipt.tree, receipt.ready) = (entry.id, 1, micros_now() / 1_000_000);
                self.store.save_receipt(id, &receipt)?;
            }
        }
        self.write_rules(id)?;
        self.store.flush_disk()?;
        self.store.update(id, &mut |b| {
            b.live_tree = 1;
            Ok(())
        })?;
        new.live_tree = 1;
        // What was learnt about its starts holds for the copy as well.
        let starts = self.starts();
        for (old, entry) in from.programs.iter().zip(&new.programs) {
            let known = starts.read(from, old);
            let copy = |s: &mut StartFile| {
                (s.proven, s.failed, s.declined) = (known.proven, known.failed, known.declined);
                s.no_help = known.no_help;
            };
            starts
                .update(&new, entry, copy)
                .logged("copy what is known about a program");
        }
        Ok(new.programs.iter().map(|p| p.id).collect())
    }

    /// `Name copy`, `Name copy 2` and so on, as Finder does it: the first that no program or bottle has.
    fn free_name(&self, name: &str) -> Result<String> {
        let bottles = self.store.list()?;
        let taken = |name: &str| {
            let is = |n: &String| n.to_lowercase() == name.to_lowercase();
            bottles
                .iter()
                .any(|b| is(&b.name) || b.programs.iter().any(|p| is(&p.name)))
        };
        let stem = match name.rsplit_once(" copy") {
            Some((stem, "")) => stem,
            Some((stem, rest)) if rest.trim_start().parse::<u32>().is_ok() => stem,
            _ => name,
        };
        let numbered = (2..10_000_u32).map(|n| format!("{stem} copy {n}"));
        std::iter::once(format!("{stem} copy"))
            .chain(numbered)
            .find(|n| !taken(n))
            .ok_or_else(|| OcError::new(Code::Internal, format!("no free name for {name:?}")))
    }
}

/// Is there more than what Windows starts by itself?
pub(crate) fn runs_programs(session: &Session) -> bool {
    session.processes.iter().any(|p| !p.system)
}
