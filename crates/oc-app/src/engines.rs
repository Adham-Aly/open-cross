//! One engine after another: after an update of macOS or of the app the newer one is fetched by itself, and every bottle moves to
//! it once nothing runs in it. Until then everything goes on with the one that is there.

use crate::{
    App, Core,
    app::Place,
    background::Task,
    disk::{entries, toml_files},
    failure::{Logged, named},
    views::UiMessage,
};
use oc_bottles::safe_fs;
use oc_engine::{engine_id, is_newer, release, setup};
use oc_model::*;
use std::{
    sync::{Arc, PoisonError},
    time::Duration,
};

/// Is an engine there that this Mac runs?
pub(crate) fn is_ready(p: &Place) -> bool {
    setup::is_ready(&p.layout) || setup::is_ready_as(&p.layout, p.engine.id())
}

/// Do we work with one from before an update of macOS or of the app?
pub(crate) fn has_earlier(p: &Place) -> bool {
    is_ready(p) && *p.engine.id() != engine_id()
}

/// Only shown, copied and deleted: a bottle whose engine this Mac does not run.
pub(crate) fn require_ours(b: &BottleFile) -> Result<()> {
    if !oc_recover::is_from_newer(b) {
        return Ok(());
    }
    let error = OcError::new(Code::FromNewer, format!("the engine {} does not run here", b.engine.0));
    Err(match b.programs.first() {
        Some(p) => named(error, &p.name),
        None => error,
    })
}

/// Why the program still has its earlier engine, although the newer one is there.
pub(crate) fn notice(l: &Layout, b: &BottleFile, name: &str) -> Option<UiMessage> {
    let failed = b.failed_move.as_ref()?;
    let is_open = oc_recover::next_engine(l, b).as_ref() == Some(&failed.to);
    is_open.then(|| UiMessage::stays_behind(failed, name))
}

impl App {
    /// Tries once more what `ProgramView::engine_notice` tells of. Stops the program first.
    pub fn move_to_newest_engine(&self, program: &str) -> Result<()> {
        let core = &self.core;
        core.with(program, |b, _| {
            core.not_changing(b)?;
            core.stop_and_save(b)?;
            core.bring_forward(b.id)
        })
    }
}

impl Core {
    /// Nothing may write to a bottle that has been used with a newer engine than ours, on another Mac or on this one.
    pub fn require_fitting(&self, b: &BottleFile) -> Result<()> {
        let fits = oc_install::require_fitting(self.place().engine.id(), b);
        fits.map_err(|e| match b.programs.first() {
            Some(p) => named(e, &p.name),
            None => e,
        })
    }

    /// After a set-up: works with the engine it has brought, and moves the bottles to it.
    pub fn use_newest_engine(&self) {
        {
            let mut place = self.place.write().unwrap_or_else(PoisonError::into_inner);
            let engine = self.source.engine(&place.layout);
            *place = Place {
                layout: Arc::clone(&place.layout),
                engine,
            };
        }
        self.move_bottles();
    }

    /// Those that are open move when their last program has ended, or when they are opened the next time.
    pub fn move_bottles(&self) {
        let l = self.layout();
        for b in self.known_bottles() {
            if oc_recover::next_engine(&l, &b).is_some() {
                self.background.add(Task::Move(b.id));
            }
        }
        self.background.add(Task::DropEngines);
    }

    /// Moves a bottle to the engine we work with. Does nothing when it is there already.
    pub fn bring_forward(&self, bottle: BottleId) -> Result<()> {
        let p = self.place();
        let b = self.store.load(bottle)?;
        if oc_recover::next_engine(&p.layout, &b).as_ref() != Some(p.engine.id()) {
            return Ok(());
        }
        // A program that is being repaired starts again at any moment, and then its helper moves the bottle.
        let is_repaired = |p: &ProgramEntry| self.starts().stored(bottle, p.id).is_some_and(|s| s.trial.is_some());
        if self.is_in_use(&b) || b.programs.iter().any(is_repaired) {
            return Err(OcError::new(
                Code::BottleBusy,
                "a program still runs with the earlier engine",
            ));
        }
        let moved = {
            let _lock = self.store.lock_exclusive(bottle, Duration::ZERO)?;
            // Read with the lock: it may have moved until then, also further than this.
            let b = self.store.load(bottle)?;
            if oc_recover::next_engine(&p.layout, &b).as_ref() != Some(p.engine.id()) {
                return Ok(());
            }
            oc_recover::move_to(&self.store, &p.layout, &b, &*p.engine)
        };
        let moved = moved.and_then(|_| self.write_rules(bottle));
        // Also after a failure, which the person is to see.
        self.reread(bottle);
        moved
    }

    /// Deletes engines that no bottle needs any more. A newer one may belong to another Mac that uses the same folder.
    pub fn drop_engines(&self) -> Result<()> {
        let l = self.layout();
        let newest = engine_id();
        let bottles = self.known_bottles();
        // Not in the list are a damaged bottle, which may come back, and one that is being made. Another Mac can be about to
        // make one.
        let knows_all = self.store.ids()?.len() == bottles.len() && toml_files(&l.jobs()).next().is_none();
        if !setup::is_ready(&l) || !knows_all {
            return Ok(());
        }
        for folder in entries(&l.support.join("engines"))? {
            let id = EngineId(folder.file_name().to_string_lossy().into_owned());
            let is_old = release(&id).is_some() && is_newer(&newest, &id);
            if is_old && bottles.iter().all(|b| b.engine != id) {
                tracing::info!("nothing needs {} any more", id.0);
                safe_fs::remove_tree(&l.engine(&id)).logged("delete an earlier engine");
                for d in setup::outdated_downloads(&id) {
                    safe_fs::remove_tree(&l.downloads().join(&d.sha256))
                        .logged("delete the download of an earlier engine");
                }
            }
        }
        Ok(())
    }
}
