//! Going back to the tree before the last install. What the person has reached since goes along.

use crate::{
    conclude::{self, exists},
    context::{Context, now},
    discovery::{self, Place},
    fault,
    merge::{Changes, Known},
    portable, recovery,
    transaction::logged,
};
use oc_model::*;
use std::time::Duration;

/// How long the watcher of a stopped session may hold its lock.
const PATIENCE: Duration = Duration::from_secs(5);

/// One write of `bottle.toml` makes the previous tree live, or a copy of it when that was last used with an earlier engine.
/// Launchers of programs it does not have go before that, so that an interruption leaves a program without a launcher, which
/// the next start repairs, and never the other way round.
pub(crate) fn undo(cx: &Context<'_>, id: BottleId) -> Result<()> {
    let _lock = cx.store.lock_exclusive(id, PATIENCE)?;
    let b = cx.sound_bottle(id)?;
    let b = recovery::forget_missing_tree(cx, b)?;
    let previous = b.previous_tree.ok_or_else(|| {
        OcError::new(Code::SettingRefused, format!("bottle {id} has no previous tree"))
            .with("hint", "There is no installation that could be undone.")
    })?;
    cx.stop_live(&b)?;
    cx.stop(&cx.layout.tree(id, previous))?;
    if !b.is_from_before_move(previous) {
        return go_back(cx, &b, previous, None);
    }
    // It is the only one there is of that install, so it stays as it is until the copy is live.
    let copy = cx.store.next_tree(id)?;
    let done = bring_forward(cx, &b, previous, copy).and_then(|copy| go_back(cx, &b, previous, Some(copy)));
    if done.is_err() && cx.store.load(id).is_ok_and(|now| now.live_tree != copy) {
        let removed = cx
            .stop(&cx.layout.tree(id, copy))
            .and_then(|()| cx.store.delete_tree(id, copy));
        logged("deleting the copy of the previous tree", removed);
    }
    done
}

/// The previous tree for the engine at hand.
struct Copy {
    tree: u32,
    /// Seconds since 1970. What is put into it from now on has a later date.
    made: u64,
}

fn bring_forward(cx: &Context<'_>, b: &BottleFile, previous: u32, tree: u32) -> Result<Copy> {
    fault::point()?;
    cx.store.clone_for_engine(b.id, previous, tree)?;
    fault::point()?;
    cx.engine
        .apply_settings(b, tree)
        .and_then(|()| cx.store.prove(cx.engine, b, previous, tree))
        .map_err(|e| {
            e.with(
                "hint",
                "What was there before could not be made ready for the newer Windows engine. Nothing was changed.",
            )
        })?;
    let made = now();
    while now() == made {
        cx.host.sleep(Duration::from_millis(20));
    }
    Ok(Copy { tree, made })
}

fn go_back(cx: &Context<'_>, b: &BottleFile, previous: u32, copy: Option<Copy>) -> Result<()> {
    let (id, live) = (b.id, b.live_tree);
    let to = copy.as_ref().map_or(previous, |c| c.tree);
    // What came with the previous tree or before it.
    let installs = b.installs_of(previous);

    // An update can have moved or renamed a program. Its old shortcut still knows how it was.
    let place = Place::new(cx, b, to, None, &b.name);
    let is_there = |p: &ProgramEntry| exists(&cx.layout, b, to, p);
    let known = Known {
        programs: &b.programs,
        is_there: &is_there,
        links: discovery::links(&cx.layout.tree(id, live)),
        replaced: None,
    };
    let mut found = place.announced();
    found.extend(portable::earlier_copies(&place, &known.gone().collect::<Vec<_>>()));
    let (mut changes, _) = Changes::new(&known, &found);
    changes.added.clear();
    changes.moved.retain(|m| m.from != m.to);
    let mut returned: Vec<ProgramId> = changes.moved.iter().map(|m| m.to.id).collect();
    changes.dropped = known.gone().map(|p| p.id).filter(|p| !returned.contains(p)).collect();

    // Before the commit: when it fails, both trees are still there.
    fault::point()?;
    cx.store.take_progress_along(b, to)?;
    cx.store.flush_disk()?;

    recovery::forget_jobs(cx, id, b.installs_of(live))?;
    for p in &changes.dropped {
        fault::point()?;
        cx.host.remove_launcher(&cx.layout, *p)?;
    }
    fault::point()?;
    let b = cx.store.update(id, &mut |b| {
        b.previous_tree = None;
        match &copy {
            Some(copy) => {
                b.engine = cx.engine.id().clone();
                b.go_on_with(copy.tree, previous, copy.made);
            }
            None => {
                b.live_tree = previous;
                b.forget_old_moves();
            }
        }
        let before = b.runtimes.len();
        b.runtimes.retain(|_, tree| *tree <= installs);
        if b.runtimes.len() < before {
            for p in &mut b.programs {
                p.fixes.retain(|fix| *fix != FixId::AddRuntime);
            }
        }
        // What was taken out or replaced by the undone work is there again.
        b.additions.retain(|a| a.tree <= installs);
        for a in &mut b.additions {
            a.gone_in = a.gone_in.filter(|tree| *tree <= installs);
        }
        changes.apply(b);
        // The person may have hidden all but those that go now, and something has to be left to open.
        if !b.programs.iter().any(|p| p.shown)
            && let Some(first) = b.programs.first_mut()
        {
            first.shown = true;
            returned.push(first.id);
        }
        Ok(())
    })?;

    // Done. What follows is made up for at the next start when it fails.
    logged("writing the rules", cx.write_rules(&b));
    for p in &changes.dropped {
        logged("forgetting a program", conclude::forget(cx, id, *p));
    }
    logged("bringing icons and receipts back", bring_back(cx, &b, &returned));
    logged("deleting the undone tree", recovery::delete_other_trees(cx, &b, None));
    Ok(())
}

/// Makes icons and launchers of the programs that are `returned`, and of those whose receipt tells of an install that was
/// undone. That receipt goes last: as long as it is there, the next start knows that this has to be done.
pub(crate) fn bring_back(cx: &Context<'_>, b: &BottleFile, returned: &[ProgramId]) -> Result<()> {
    let installs = b.installs_of(b.live_tree);
    let is_undone = |id: &ProgramId| matches!(cx.store.receipt(b.id, *id), Ok(Some(r)) if r.tree > installs);
    let all = b.programs.iter().map(|p| p.id);
    let (undone, others): (Vec<_>, Vec<_>) = all.partition(is_undone);
    let shown_anew: Vec<_> = others
        .into_iter()
        .filter(|id| returned.contains(id))
        .chain(undone.clone())
        .collect();
    if shown_anew.is_empty() {
        return Ok(());
    }
    let place = Place::new(cx, b, b.live_tree, None, &b.name);
    let found = place.announced();
    let known = Known {
        programs: &b.programs,
        is_there: &|_| true,
        links: Vec::new(),
        replaced: None,
    };
    let (_, ids) = Changes::new(&known, &found);
    conclude::present(cx, b, &shown_anew, &conclude::extras(&ids, &found))?;
    for id in undone {
        fault::point()?;
        cx.store.restore_receipt(b.id, id)?;
    }
    Ok(())
}
