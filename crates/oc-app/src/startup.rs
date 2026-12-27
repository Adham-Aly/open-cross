//! What the app puts in order before anything else.

use crate::{
    App, Core,
    background::Task,
    disk::{entries, problems},
    failure::{Logged, io_error},
    jobs::{Again, Order},
    nap, own_programs,
    sync::lock,
};
use oc_bottles::safe_fs;
use oc_model::*;
use std::{collections::HashSet, fs, io, os::unix::fs::FileExt, path::Path, time::Duration};

/// What a watcher leaves of a log. It lets one grow a little more, and then this must not come in between.
const LOG_LIMIT: u64 = 20 << 20;
const LOG_SLACK: u64 = 4 << 20;
const LOG_CUT: &[u8] = b"\n[The log was full here. Something was left out.]\n";
/// Logs of jobs older than this help nobody.
const JOB_LOG_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

impl App {
    /// Finishes or undoes what an earlier run left, refreshes our programs and reads the library. To be called once, before
    /// anything else. What takes longer is left for `watch` or `finish_startup`. When a part fails the others are still
    /// done; the first error that concerns all programs is returned. On a Mac that cannot run Windows programs it does nothing.
    pub fn startup(&self) -> Result<()> {
        oc_proc::mac::check()?;
        let core = &self.core;
        let mut first = None;
        let mut step = |name: &str, done: Result<()>| {
            if let Err(e) = done {
                tracing::error!("at the start, {name}: {e}");
                first.get_or_insert(e);
            }
        };
        if let Some(e) = lock(&core.not_removed).take() {
            step("the removal of everything", Err(e));
        }
        let p = core.place();
        if let Some(preference) = &core.nap {
            nap::prevent(&p.layout, &**preference).logged("keep macOS from slowing programs down");
        }
        step("our own programs", own_programs::prepare(&p.layout, &core.originals));
        let recovered = oc_install::recover(&core.services(&p, &*core.fetcher));
        step("unfinished jobs", recovered.map(|undone| core.show_undone(undone)));
        core.look();
        let bottles = core.known_bottles();
        trim_logs(&p.layout).logged("cut logs that are too large");
        core.prune(&p.layout, &bottles)
            .logged("delete what is left of old programs");
        core.look_for_launchers();
        core.look_for_games();
        core.move_bottles();
        if is_outdated(&p.layout) {
            core.start_job(Order::Setup { local: None }, Again::default())
                .logged("bring the engine up to date");
        }

        core.background.add(Task::CheckEngine);
        for b in &bottles {
            core.background.add(Task::Repair(b.id));
            core.background.add(Task::Tidy(b.id));
        }
        first.map_or(Ok(()), Err)
    }
}

/// Watchers keep the log of a program short. One can still be large, when somebody has ended the watcher by
/// force. A program that still prints appends after the cut.
fn trim_logs(l: &Layout) -> Result<()> {
    for folder in entries(&l.own_logs())? {
        let is_program = folder
            .file_name()
            .to_str()
            .is_some_and(|n| n.parse::<ProgramId>().is_ok());
        if !is_program || !folder.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        for log in entries(&folder.path())? {
            if log
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() > LOG_LIMIT + LOG_SLACK)
            {
                trim(&log.path()).map_err(|e| io_error("shorten", &log.path(), e))?;
            }
        }
    }
    Ok(())
}

fn trim(log: &Path) -> io::Result<()> {
    let file = fs::File::options().write(true).open(log)?;
    file.set_len(LOG_LIMIT)?;
    file.write_all_at(LOG_CUT, LOG_LIMIT)?;
    tracing::info!("{} was too large", log.display());
    Ok(())
}

/// Was the engine complete once, and is it no longer, because this version of the app needs more or something was deleted? Or
/// is it one from before an update of macOS?
fn is_outdated(l: &Layout) -> bool {
    if oc_engine::setup::in_use(l) != oc_engine::engine_id() {
        return true;
    }
    let id = oc_engine::engine_id();
    let was_ready = l.engine_ready(&id).is_file() && l.engine(&id).join("wine/bin/wine").is_file();
    was_ready && !oc_engine::setup::is_ready(l)
}

impl Core {
    /// Mac apps, logs and problems of programs that are gone, and logs of old jobs.
    fn prune(&self, l: &Layout, bottles: &[BottleFile]) -> Result<()> {
        // A damaged bottle is not in the list, and its programs may come back.
        if self.store.ids()?.len() != bottles.len() {
            return Ok(());
        }
        let programs: HashSet<ProgramId> = bottles.iter().flat_map(|b| &b.programs).map(|p| p.id).collect();
        // Somebody deleted a bottle in Finder, or a removal was interrupted.
        for program in oc_launchers::paths(l)?.into_keys().filter(|p| !programs.contains(p)) {
            oc_launchers::remove(l, program)?;
        }
        for entry in entries(&l.own_logs())? {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let old = || {
                let written = entry.metadata().and_then(|m| m.modified()).ok()?;
                Some(written.elapsed().ok()? > JOB_LOG_AGE)
            };
            let gone = name.parse().is_ok_and(|id| !programs.contains(&id));
            if gone || (name.starts_with("job-") && old() == Some(true)) {
                safe_fs::remove_tree(&entry.path())?;
            }
        }
        for (path, _) in problems(l).filter(|(_, p)| !programs.contains(&p.program)) {
            safe_fs::remove(&path)?;
        }
        Ok(())
    }
}
