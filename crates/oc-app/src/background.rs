//! What takes time and nobody waits for: sizes, notices, and tidying up after programs.

use crate::{
    App, Core,
    disk::{files_size, micros_now},
    engines,
    failure::Logged,
    offer::store_notice,
    sync::Watched,
    views::UiMessage,
};
use oc_model::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub(crate) struct Background(Watched<Queue>);
#[derive(Default)]
struct Queue {
    tasks: BTreeSet<Task>,
    closed: bool,
}
/// The most urgent first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Task {
    CheckEngine,
    /// To the newest engine.
    Move(BottleId),
    /// Its rules and Mac apps, which a new version of this app may make differently.
    Repair(BottleId),
    /// After the last program of the bottle has ended.
    Tidy(BottleId),
    Measure(BottleId),
    DropEngines,
}

impl Background {
    pub fn add(&self, task: Task) {
        self.0.change(|q| q.tasks.insert(task));
    }
    pub fn close(&self) {
        self.0.change(|q| q.closed = true);
    }
    fn next(&self) -> Option<Task> {
        let mut queue = self.0.wait_while(|q| q.tasks.is_empty() && !q.closed);
        if queue.closed { None } else { queue.tasks.pop_first() }
    }
}

impl App {
    /// For a process that does not `watch`: puts the programs in order now, which `startup` leaves for the background.
    pub fn finish_startup(&self) {
        let puts_in_order = |t: &Task| matches!(t, Task::Move(_) | Task::Repair(_) | Task::Tidy(_) | Task::DropEngines);
        let tasks: Vec<_> = {
            let mut queue = self.core.background.0.lock();
            queue.tasks.extract_if(.., puts_in_order).collect()
        };
        for task in tasks {
            self.core.carry_out_task(task);
        }
    }
}

impl Core {
    /// One task after the other until the app ends.
    pub fn work_in_background(&self) {
        while let Some(task) = self.background.next() {
            self.carry_out_task(task);
        }
    }

    fn carry_out_task(&self, task: Task) {
        if let Task::Move(id) | Task::Repair(id) | Task::Tidy(id) = task
            && self.store.load(id).is_ok_and(|b| self.require_fitting(&b).is_err())
        {
            return;
        }
        match task {
            Task::CheckEngine => self.check_engine(),
            Task::Move(id) => match self.bring_forward(id) {
                Err(e) if e.code == Code::BottleBusy => {}
                done => {
                    done.logged("move a bottle to the newest engine");
                }
            },
            Task::DropEngines => {
                self.drop_engines().logged("look for earlier engines");
            }
            Task::Repair(id) => {
                self.write_rules(id).logged("write the rules of a bottle");
                self.repair_launchers(id).logged("repair Mac apps");
            }
            Task::Measure(id) => {
                self.measure(id).logged("measure a program");
            }
            Task::Tidy(id) => {
                self.tidy(id).logged("tidy up after a program");
            }
        }
    }

    /// Finds out whether macOS still accepts the engine, before a program fails to start.
    fn check_engine(&self) {
        let p = self.place();
        if engines::is_ready(&p) {
            let fault = p.engine.check().err().inspect(|e| tracing::error!("the engine: {e}"));
            // On a full disk, for example, the question stays open. The library is of use all the same.
            let is_its_own = |e: &OcError| {
                use Code::*;
                matches!(e.code, EngineMissing | EngineDamaged | EngineBlocked)
            };
            self.set_engine_fault(fault.filter(is_its_own).map(|e| UiMessage::from(&e)));
        }
    }

    /// Takes a second for each that has to be made again. One at a time, so that nobody who opens a program waits for all.
    fn repair_launchers(&self, id: BottleId) -> Result<()> {
        for p in self.store.load(id)?.programs {
            self.build_launcher(p.id).logged("repair a Mac app");
        }
        Ok(())
    }

    pub(crate) fn measure(&self, id: BottleId) -> Result<()> {
        let b = self.store.load(id)?;
        let size = self.store.own_size(id)?;
        self.note(id, |n| n.size = Some(size));
        let files = self.files_size(&b).logged("measure the files of a program").flatten();
        let notice = |p: &ProgramEntry| {
            let path = self.file_of(&b, p)?;
            let known = oc_inspect::inspect(&path).ok().and_then(|f| oc_help::notice_for(&f));
            let store = || match b.kind {
                BottleKind::Program => oc_archive::store_beside(&path).map(store_notice),
                BottleKind::Steam => None,
            };
            Some((p.id, known.map(|n| n.text).or_else(store)?))
        };
        let notices = b.programs.iter().filter_map(notice).collect();
        let choices = b
            .programs
            .iter()
            .filter_map(|p| Some((p.id, self.other_choice(&b, p)?)));
        let choices = choices.collect();
        let setups = b
            .programs
            .iter()
            .filter_map(|p| Some((p.id, self.count_setups(&b, p)?)));
        let setups = setups.collect();
        self.note(id, |n| {
            (n.files_size, n.notices) = (files, notices);
            (n.choices, n.setups) = (choices, setups);
        });
        Ok(())
    }

    /// What goes when the person removes the program with its files, wherever it lies. None while Steam cannot be asked.
    fn files_size(&self, b: &BottleFile) -> Result<Option<u64>> {
        let games = match b.kind {
            BottleKind::Program => Some(0),
            BottleKind::Steam => self.games().map(|games| games.iter().map(|g| g.size).sum()),
        };
        let files = files_size(&self.layout().program_files(&b.files_folder))? + self.store.size_in_bottle(b.id)?;
        Ok(games.map(|games: u64| games + files))
    }

    /// Nothing here is urgent: when the bottle is in use again, it is left for the next time.
    fn tidy(&self, id: BottleId) -> Result<()> {
        let p = self.place();
        let b = self.store.load(id)?;
        if self.store.delete_settled_previous(id)? {
            tracing::info!("the tree before the last install of {} is gone", b.id);
            self.reread(id);
        }
        if self.store.drop_outlived_saves(id, micros_now() / 1_000_000)? {
            tracing::info!("nobody needs the earlier saves of {} any more", b.id);
            self.reread(id);
            self.background.add(Task::Measure(id));
        }
        // A file added with Open may have been an installer. Then what it installed takes its place.
        let portable = b.kind == BottleKind::Program && self.has_portable(&b)?;
        if portable && !self.jobs.has_bottle(id) {
            match oc_install::adopt(&self.services(&p, &*self.fetcher), id) {
                Ok(new) if new.is_empty() => {}
                Ok(new) => {
                    tracing::info!("{} has installed {} programs", b.id, new.len());
                    self.reread(id);
                    self.look_for_launchers();
                }
                Err(e) if e.code == Code::BottleBusy => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn has_portable(&self, b: &BottleFile) -> Result<bool> {
        for p in b.programs.iter().filter(|p| p.shown) {
            if self.store.receipt(b.id, p.id)?.is_some_and(|r| r.exit_code.is_none()) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
