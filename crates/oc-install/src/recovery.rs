//! Putting things right after a crash or power loss, and undoing a job, which is the same thing.

use crate::{conclude, context::Context, fault, prepare::disc_folder, transaction, undo};
use oc_bottles::{USER_FOLDERS, files, if_there, safe_fs};
use oc_model::*;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Settled {
    Undone,
    /// It cannot be undone any more.
    Committed,
}

pub(crate) fn recover(cx: &Context<'_>) -> Result<Vec<JobFile>> {
    let mut jobs = job_files(cx)?;
    jobs.sort_by_key(|j| (j.started, j.id));
    clear_work(cx, &jobs);
    // The rest waits for its engine, maybe on another Mac.
    jobs.retain(|j| !cx.is_for_another_engine(j.bottle));
    let mut undone = Vec::new();
    for mut job in jobs {
        match settle(cx, &mut job) {
            Ok(Settled::Undone) => undone.push(job),
            Ok(Settled::Committed) => {}
            Err(e) => tracing::error!(job = %job.id, "left for the next start: {e}"),
        }
    }
    finish_copies(cx);
    sweep(cx)?;
    cx.store.remove_abandoned_files(&|b| cx.require_fitting(b).is_ok())?;
    Ok(undone)
}

/// All jobs. A file that cannot be read is removed: `bottle.toml` alone decides what is live, so nothing is lost. Unless it may
/// come from a newer version of the app.
pub(crate) fn job_files(cx: &Context<'_>) -> Result<Vec<JobFile>> {
    let folder = cx.layout.jobs();
    let entries = if_there(safe_fs::list(&folder))?.unwrap_or_default();
    let mut jobs = Vec::new();
    // Also those that are still being made.
    let is_shared = || Ok::<_, OcError>(cx.store.ids()?.into_iter().any(|id| cx.is_for_another_engine(id)));
    for (name, _) in entries.iter().filter(|(name, _)| name.ends_with(".toml")) {
        let path = folder.join(name);
        match if_there(files::read::<JobFile>(&path)) {
            // Another job has just ended.
            Ok(None) => {}
            Ok(Some(job)) if format!("{}.toml", job.id) == *name => jobs.push(job),
            Ok(Some(_)) => remove_damaged(&path, "it has another job's name"),
            Err(e) if e.code == Code::BadData && is_shared()? => {
                tracing::warn!("{} is left for a newer version: {e}", path.display());
            }
            Err(e) if e.code == Code::BadData => remove_damaged(&path, &e.to_string()),
            Err(e) => return Err(e),
        }
    }
    Ok(jobs)
}

fn remove_damaged(path: &Path, why: &str) {
    tracing::warn!("removing the job file {}: {why}", path.display());
    if let Err(e) = safe_fs::remove_tree(path) {
        tracing::warn!("{e}");
    }
}

fn settle(cx: &Context<'_>, job: &mut JobFile) -> Result<Settled> {
    // When it cannot be read, nothing in this bottle is touched, and the job stays until somebody has repaired the file.
    let bottle = if_there(cx.store.load(job.bottle))?;
    let live = bottle.as_ref().map(|b| b.live_tree);
    tracing::info!(job = %job.id, state = ?job.state, ?live, to = job.to_tree, "a job was interrupted");
    let is_in = |tree: Option<u32>| {
        bottle
            .as_ref()
            .zip(tree)
            .is_some_and(|(b, t)| b.installs_of(t) == job.to_tree)
    };
    if is_in(live) {
        conclude::finish(cx, job)?;
        return Ok(Settled::Committed);
    }
    // Committed once, and since then undone or followed by another install. Only its files are left. The disk may have been
    // too full to note that it was finished, but a previous tree was live before.
    if job.state == JobState::Finished || is_in(bottle.as_ref().and_then(|b| b.previous_tree)) {
        remove_job(cx, job.id)?;
        return Ok(Settled::Committed);
    }
    if job.state >= JobState::Installed && live == Some(job.from_tree.unwrap_or(0)) {
        match go_on(cx, job) {
            Ok(()) => return Ok(Settled::Committed),
            // Worth another try: the program is installed.
            Err(e) if matches!(e.code, Code::DiskFull | Code::DidNotStop) => return Err(e),
            Err(e) => tracing::info!(job = %job.id, "cannot be completed: {e}"),
        }
    }
    undo_job(cx, job)
}

/// Completes a job whose installer had ended.
fn go_on(cx: &Context<'_>, job: &mut JobFile) -> Result<()> {
    let facts = files::read(&conclude::facts_file(&cx.layout, job.id))?;
    // Fails when a program of the bottle runs.
    let _lock = cx.store.lock_exclusive(job.bottle, Duration::ZERO)?;
    // What a person saved in the old tree after it was cloned is not in the new one.
    let used = |s: &SessionFile| Some(s.tree) == job.from_tree && s.started >= job.started;
    if cx.store.sessions(job.bottle)?.iter().any(used) {
        return Err(OcError::new(
            Code::BottleBusy,
            "the old tree was used after the interruption",
        ));
    }
    conclude::conclude(cx, job, &facts).map(drop)
}

/// Puts everything back as it was before the job. Changes nothing when `bottle.toml` names the new tree live, or cannot be
/// read. The caller holds the lock, or knows that only the live tree is in use.
pub(crate) fn undo_job(cx: &Context<'_>, job: &JobFile) -> Result<Settled> {
    let bottle = if_there(cx.store.load(job.bottle))?;
    if bottle
        .as_ref()
        .is_some_and(|b| b.installs_of(b.live_tree) == job.to_tree)
    {
        return Ok(Settled::Committed);
    }
    if job.to_tree != 0 {
        cx.stop(&cx.tree(job))?;
    }
    if job.new_bottle && bottle.as_ref().is_none_or(|b| b.live_tree == 0) {
        delete_unfinished(cx, job.bottle, bottle.as_ref())?;
    } else if job.to_tree != 0 && bottle.is_some() {
        fault::point()?;
        cx.store.delete_tree(job.bottle, job.to_tree)?;
    }
    remove_job(cx, job.id)?;
    Ok(Settled::Undone)
}

/// Deletes a bottle whose first install was never committed, and what Steam's installer had put into the folder for games. Its trees are stopped. Its files folder goes only when it is
/// empty: it can hold what an earlier bottle of that name left for the person.
fn delete_unfinished(cx: &Context<'_>, id: BottleId, bottle: Option<&BottleFile>) -> Result<()> {
    if let Some(b) = bottle {
        fault::point()?;
        let folder = cx.layout.program_files(&b.files_folder);
        for name in USER_FOLDERS {
            safe_fs::remove_empty_folder(&folder.join(name))?;
        }
        safe_fs::remove_empty_folder(&folder)?;
    }
    fault::point()?;
    cx.store.delete_unfinished(id)
}

/// Removes `work/<job>` and the job file, that one last.
pub(crate) fn remove_job(cx: &Context<'_>, id: JobId) -> Result<()> {
    fault::point()?;
    remove_work(&cx.layout.work(id))?;
    fault::point()?;
    safe_fs::remove(&cx.layout.job_file(id))
}

fn remove_work(folder: &Path) -> Result<()> {
    if safe_fs::metadata(folder)?.is_none() {
        return Ok(());
    }
    // A killed app leaves its disc mounted.
    oc_archive::unmount(&disc_folder(folder))?;
    safe_fs::remove_tree(folder)
}

/// Removes everything in `work/` that belongs to no job.
fn clear_work(cx: &Context<'_>, jobs: &[JobFile]) {
    let Some(folder) = cx.layout.work(JobId::default()).parent().map(Path::to_owned) else {
        return;
    };
    let kept: Vec<PathBuf> = jobs.iter().map(|j| cx.layout.work(j.id)).collect();
    for (name, _) in safe_fs::list(&folder).unwrap_or_default() {
        let path = folder.join(name);
        if !kept.contains(&path)
            && let Err(e) = remove_work(&path)
        {
            tracing::warn!("cannot remove {}: {e}", path.display());
        }
    }
}

/// Undoes bottles whose copying was interrupted before the end. The person's folder may be out of reach today.
fn finish_copies(cx: &Context<'_>) {
    let copies = cx.store.copies().unwrap_or_else(|e| {
        tracing::error!("cannot look for unfinished copies: {e}");
        Vec::new()
    });
    for id in copies {
        if cx.is_for_another_engine(id) {
            continue;
        }
        if let Err(e) = cx.store.finish_copy(id) {
            tracing::error!(bottle = %id, "a copy is left for the next start: {e}");
        }
    }
}

/// Deletes bottles that were never finished and trees that nobody names. One that fails does not stop the others.
fn sweep(cx: &Context<'_>) -> Result<()> {
    let jobs = job_files(cx)?;
    for id in cx.store.ids()? {
        if cx.is_for_another_engine(id) {
            continue;
        }
        // First: what looks like a tree that nobody names may hold the present saves.
        if let Err(e) = cx.store.settle_earlier_saves(id) {
            tracing::error!(bottle = %id, "earlier saves are half brought back: {e}");
            continue;
        }
        let removed = cx.store.remove_unfinished_copy(id);
        transaction::logged("removing an unfinished copy of saves", removed);
        let swept = match if_there(cx.store.load(id)) {
            Ok(Some(b)) if b.live_tree != 0 => {
                let b = forget_missing_tree(cx, b);
                b.and_then(|b| undo::bring_back(cx, &b, &[]).and(delete_other_trees(cx, &b, None)))
            }
            Ok(_) if jobs.iter().any(|j| j.bottle == id) => continue,
            Ok(unfinished) => delete_leftover(cx, id, unfinished.as_ref()),
            Err(e) => Err(e),
        };
        if let Err(e) = swept {
            tracing::error!(bottle = %id, "not tidied up: {e}");
        }
    }
    Ok(())
}

fn delete_leftover(cx: &Context<'_>, id: BottleId, bottle: Option<&BottleFile>) -> Result<()> {
    tracing::info!(bottle = %id, "deleting a bottle that was never finished");
    for tree in cx.store.trees(id)? {
        cx.stop(&cx.layout.tree(id, tree))?;
    }
    delete_unfinished(cx, id, bottle)
}

/// Without its folder, the previous tree is nothing to go back to. Returns the bottle as it is then.
pub(crate) fn forget_missing_tree(cx: &Context<'_>, b: BottleFile) -> Result<BottleFile> {
    if let Some(tree) = b.previous_tree
        && safe_fs::metadata(&cx.layout.tree(b.id, tree))?.is_none()
    {
        tracing::warn!(bottle = %b.id, tree, "the previous tree is gone");
        fault::point()?;
        return cx.store.update(b.id, &mut |b| {
            b.previous_tree = b.previous_tree.filter(|t| *t != tree);
            Ok(())
        });
    }
    Ok(b)
}

/// Deletes all trees except the live one, the previous one and those of jobs other than `done`.
pub(crate) fn delete_other_trees(cx: &Context<'_>, b: &BottleFile, done: Option<JobId>) -> Result<()> {
    let trees = cx.store.trees(b.id)?;
    let others = trees
        .into_iter()
        .filter(|t| *t != b.live_tree && Some(*t) != b.previous_tree);
    let jobs = job_files(cx)?;
    for tree in others {
        let is_named = |j: &JobFile| j.bottle == b.id && j.to_tree == tree && Some(j.id) != done;
        if jobs.iter().any(is_named) {
            continue;
        }
        tracing::info!(bottle = %b.id, tree, "deleting a tree nobody uses");
        cx.stop(&cx.layout.tree(b.id, tree))?;
        fault::point()?;
        cx.store.delete_tree(b.id, tree)?;
    }
    Ok(())
}

/// Forgets jobs that were committed into this tree but not completely finished.
pub(crate) fn forget_jobs(cx: &Context<'_>, bottle: BottleId, tree: u32) -> Result<()> {
    for job in job_files(cx)? {
        if job.bottle == bottle && job.to_tree == tree {
            remove_job(cx, job.id)?;
        }
    }
    Ok(())
}
