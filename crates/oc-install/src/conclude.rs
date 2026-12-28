//! From `installed` to the end, for `install` and `recover` alike. Every step here can run again after any interruption.

use crate::{
    Failed, Installed, additions, command,
    context::{Context, now},
    discovery::{self, Found, Place},
    driver, fault,
    folders::drive_c,
    joblog::JobLog,
    merge::{Changes, Known},
    naming, portable,
    prepare::{self, Origin},
    recovery, runner,
    runtime::{self, Source},
    transaction::{self, enter, logged},
};
use oc_bottles::{Added, files, if_there, safe_fs};
use oc_engine::paths::to_mac;
use oc_model::*;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

/// What `installing` leaves for later. Written to `work/<job>` before the state changes to `installed`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Facts {
    pub schema: u32,
    pub done: Done,
    pub origin: Origin,
    /// Microsoft's installers outside of the tree that may be needed.
    #[serde(default)]
    pub brought: Vec<PathBuf>,
    #[serde(default)]
    pub additions: Vec<Addition>,
    /// Additions that are not in the new tree any more.
    #[serde(default)]
    pub gone: Vec<AdditionId>,
    /// Windows paths of files that stayed as they were.
    #[serde(default)]
    pub kept: Vec<String>,
    #[serde(default)]
    pub failed: Vec<Failed>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub(crate) enum Done {
    /// An installer ran.
    Ran {
        #[serde(default)]
        exit: Option<u32>,
        /// What it had started and left running.
        #[serde(default)]
        launched: Vec<String>,
    },
    /// A portable program is in the tree, here.
    Placed {
        start: String,
        /// The program of the bottle that this is a newer copy of.
        #[serde(default)]
        replaces: Option<ProgramId>,
        #[serde(default)]
        args: Vec<String>,
        /// A Windows path; empty: the program's own folder.
        #[serde(default)]
        work_dir: String,
        /// Other programs for people that came with it, beside it.
        #[serde(default)]
        further: Vec<String>,
    },
    /// A Windows component was added.
    Added { id: String },
    /// Something was added or taken out, and no program was.
    Changed,
    /// Set-up files ran for a program.
    SetUp {
        #[serde(default)]
        launched: Vec<String>,
    },
    /// What this program lacks is still to be added.
    Asked { program: ProgramId, by: AddedBy },
}

/// What the commit will write and `finished` needs. Written to `work/<job>` before the commit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Plan {
    schema: u32,
    note: Option<Code>,
    launch: Option<ProgramId>,
    exit: Option<u32>,
    origin: Origin,
    #[serde(default)]
    runtimes: Vec<String>,
    /// For a new bottle, when what it was made for needs one and its installer did not.
    #[serde(default)]
    language: String,
    changes: Changes,
    #[serde(default)]
    extras: BTreeMap<ProgramId, Extra>,
    #[serde(default)]
    additions: Vec<Addition>,
    #[serde(default)]
    gone: Vec<AdditionId>,
    #[serde(default)]
    kept: Vec<String>,
    #[serde(default)]
    failed: Vec<Failed>,
}
/// What `bottle.toml` does not hold about a program.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Extra {
    /// A Windows path; empty: the program itself.
    pub icon_file: String,
    pub icon_number: i32,
    pub uninstall: String,
}

/// What was found out about each of these programs.
pub(crate) fn extras(ids: &[ProgramId], found: &[Found]) -> BTreeMap<ProgramId, Extra> {
    let extra = |f: &Found| {
        let (icon_file, icon_number) = f.icon.clone().unwrap_or_default();
        Extra {
            icon_file,
            icon_number,
            uninstall: f.uninstall.clone(),
        }
    };
    ids.iter().copied().zip(found.iter().map(extra)).collect()
}

pub(crate) fn facts_file(l: &Layout, job: JobId) -> PathBuf {
    l.work(job).join("facts.toml")
}
fn plan_file(l: &Layout, job: JobId) -> PathBuf {
    l.work(job).join("plan.toml")
}

/// Fails only before the commit. The caller holds the exclusive lock and has everything put back then.
pub(crate) fn conclude(cx: &Context<'_>, job: &mut JobFile, facts: &Facts) -> Result<Installed> {
    enter(cx, job, JobState::Installed, "Finishing")?;
    let tree = cx.tree(job);
    cx.stop_saved(&tree, None)?;
    let b = cx.store.load(job.bottle)?;
    let mut log = JobLog::open(&cx.layout, job.id);
    let (mut plan, main) = decide(cx, job, &b, facts)?;
    if let Some(main) = &main {
        add_components(cx, job, &b, main, facts, &mut plan, &mut log)?;
    }
    if matches!(facts.done, Done::Asked { .. }) && plan.additions.is_empty() {
        return Err(nothing_installed("nothing that it lacks could be added"));
    }

    let new = plan.changes.added.iter().map(|program| Added {
        program,
        main: job.new_bottle && Some(program.id) == plan.changes.main,
    });
    fault::point()?;
    let gave_way = cx.store.bring_saves_beside(&b, job.to_tree, &new.collect::<Vec<_>>())?;
    plan.kept.extend(gave_way.iter().map(|file| additions::windows(file)));

    fault::point()?;
    runner::clean(&tree)?;
    // The bottle's own drives again, without the install source.
    fault::point()?;
    cx.engine.apply_settings(&b, job.to_tree)?;
    cx.stop_saved(&tree, None)?;
    fault::point()?;
    files::write(&plan_file(&cx.layout, job.id), &plan)?;
    // Otherwise a power failure could leave a live tree whose files are still empty.
    cx.store.flush_disk()?;
    enter(cx, job, JobState::Committed, "Finishing")?;
    commit(cx, job, &plan)?;
    finish(cx, job)
}

/// The one write that makes the new tree live.
fn commit(cx: &Context<'_>, job: &JobFile, plan: &Plan) -> Result<()> {
    fault::point()?;
    cx.store.update(job.bottle, &mut |b| {
        if b.live_tree != job.from_tree.unwrap_or(0) {
            return Err(OcError::new(
                Code::Internal,
                format!("tree {} is live, expected {:?}", b.live_tree, job.from_tree),
            ));
        }
        b.previous_tree = job.from_tree;
        b.live_tree = job.to_tree;
        b.forget_old_moves();
        plan.changes.apply(b);
        if b.language.is_empty() {
            b.language.clone_from(&plan.language);
        }
        for id in &plan.runtimes {
            b.runtimes.entry(id.clone()).or_insert(job.to_tree);
        }
        // What had gone before is not in the tree that Undo goes back to from now on.
        b.additions.retain(|a| a.gone_in.is_none());
        for a in b.additions.iter_mut().filter(|a| plan.gone.contains(&a.id)) {
            a.gone_in = Some(job.to_tree);
        }
        b.additions.extend(plan.additions.iter().cloned());
        Ok(())
    })?;
    Ok(())
}

/// What the work has brought. Also returns the main program when it is new to the bottle or was changed.
fn decide(cx: &Context<'_>, job: &JobFile, b: &BottleFile, facts: &Facts) -> Result<(Plan, Option<Found>)> {
    let place = Place::new(cx, b, job.to_tree, job.from_tree, &job.title);
    let mut plan = Plan {
        schema: 1,
        note: None,
        launch: None,
        exit: None,
        origin: facts.origin.clone(),
        runtimes: Vec::new(),
        language: String::new(),
        changes: Changes::default(),
        extras: BTreeMap::new(),
        additions: facts.additions.clone(),
        gone: facts.gone.clone(),
        kept: facts.kept.clone(),
        failed: facts.failed.clone(),
    };
    let is_there = |p: &ProgramEntry| exists(&cx.layout, b, job.to_tree, p);
    let mut known = Known {
        programs: &b.programs,
        is_there: &is_there,
        links: discovery::links(&place.base),
        replaced: None,
    };
    let found = match &facts.done {
        Done::Added { id } => {
            plan.runtimes.push(id.clone());
            return Ok((plan, None));
        }
        Done::Changed => return Ok((plan, None)),
        Done::Asked { program, .. } => {
            let p = b.programs.iter().find(|p| p.id == *program);
            let found = p.and_then(|p| match &p.target {
                Target::Windows { path } => place.program(path, &p.name).or_else(|| place.batch_file(path, &p.name)),
                Target::SteamGame { .. } => None,
            });
            let found = found.ok_or_else(|| nothing_installed("the program cannot be read"))?;
            return Ok((plan, Some(found)));
        }
        Done::Placed {
            start,
            replaces,
            args,
            work_dir,
            further,
        } => {
            known.replaced = *replaces;
            known.links.extend(portable::noted(&cx.layout, b, *replaces));
            let program = place.program(start, &job.title);
            let program = program.or_else(|| place.batch_file(start, &job.title));
            let program = program.ok_or_else(|| nothing_installed("the copied program cannot be read"))?;
            let others = further.iter().filter_map(|f| place.beside(&program, f)).collect();
            let program = Found {
                args: args.clone(),
                work_dir: work_dir.clone(),
                ..program
            };
            [vec![program], others].concat()
        }
        Done::SetUp { .. } => {
            // Components are no programs.
            if !facts.additions.iter().any(|a| a.kind == AdditionKind::Installer) {
                return Ok((plan, None));
            }
            let (found, note) = judge(cx, job, &known, facts, &place, Some(0))?;
            plan.note = note;
            found
        }
        Done::Ran { exit, launched } => {
            plan.exit = *exit;
            // The person pressed Cancel after "Launch now"? Then the installer had finished before.
            let exit = if launched.is_empty() { *exit } else { Some(0) };
            let (found, note) = judge(cx, job, &known, facts, &place, exit)?;
            plan.note = note;
            found
        }
    };
    let (changes, ids) = Changes::new(&known, &found);
    plan.changes = changes;
    plan.extras = extras(&ids, &found);
    if let Done::Ran { launched, .. } | Done::SetUp { launched } = &facts.done
        && !launched.is_empty()
    {
        let running = found
            .iter()
            .position(|f| launched.iter().any(|image| naming::same_text(image, &f.exe)));
        plan.launch = running.map(|at| ids[at]).or(plan.changes.main);
    }
    if let Done::Ran { .. } = &facts.done
        && !job.new_bottle
        && plan.changes.added.is_empty()
        && !b.programs.iter().any(|p| naming::same_product(&p.name, &job.title))
    {
        // An extension of what is there. New programs speak for themselves, and an update is the program.
        let of = plan.changes.main;
        let added = Addition {
            kind: AdditionKind::Installer,
            ..transaction::component(job, job.title.clone(), of, AddedBy::Person)
        };
        plan.additions.push(added);
    }
    let main = found.into_iter().next();
    if job.new_bottle
        && let Some(program) = main.as_ref().and_then(|f| place.mac(&f.exe))
        // First without following any link, as everywhere in a tree.
        && safe_fs::open_read(&program).is_ok()
    {
        plan.language = prepare::language(&program);
    }
    Ok((plan, main))
}

/// Did the installer succeed, and what did it install? `exit` is None when nobody knows.
fn judge(
    cx: &Context<'_>,
    job: &JobFile,
    known: &Known<'_>,
    facts: &Facts,
    place: &Place<'_>,
    exit: Option<u32>,
) -> Result<(Vec<Found>, Option<Code>)> {
    let origin = &facts.origin;
    if matches!(exit, Some(1602 | 1223)) {
        return Err(OcError::new(Code::InstallerCancelled, "cancelled in the installer"));
    }
    let mut survey = place.survey();
    if !job.new_bottle && survey.found.is_empty() {
        // An update may leave the shortcut alone, or move a program that never had one.
        survey.found = place.updated();
        survey
            .found
            .retain(|f| Changes::new(known, std::slice::from_ref(f)).0.added.is_empty());
    }
    let success = command::is_success(exit);
    let has_driver = driver::was_added(&place.base, &place.root());
    // A failed installer can have touched files of a program that was there before.
    let is_new = match (success, job.new_bottle) {
        (true, _) | (_, true) => !survey.found.is_empty(),
        (false, false) => Changes::new(known, &survey.found).0.brings_something(),
    };
    if is_new {
        let failed = !success && exit != Some(command::OTHER_VERSION);
        let note = match (has_driver, failed) {
            (true, _) => Some(Code::NeedsDriver),
            (false, true) => Some(Code::InstallerFailed),
            (false, false) => None,
        };
        return Ok((main_first(cx, job, known, place, survey.found)?, note));
    }
    if has_driver && job.new_bottle {
        return Err(OcError::new(Code::NeedsDriver, "it installed a driver and no program"));
    }
    if !job.new_bottle && (success || exit == Some(command::OTHER_VERSION)) {
        // An update of what is there, or that version was there already.
        return Ok((Vec::new(), has_driver.then_some(Code::NeedsDriver)));
    }
    if !success {
        if exit.is_some_and(|code| command::is_cancelled(code, origin.family, origin.silent)) {
            return Err(OcError::new(Code::InstallerCancelled, "cancelled in the installer"));
        }
        require_some_space(cx)?;
        return Err(command::installer_failed(exit));
    }
    if survey.choices.is_empty() {
        return Err(nothing_installed("no shortcut, no entry, no new folder with a program"));
    }
    let offered = oc_archive::offered(&survey.choices, &drive_c(&place.root()), &job.title);
    let chosen = cx.sink.ask(&offered)?;
    let chosen = chosen.iter().filter(|f| survey.choices.contains(f));
    let found: Vec<Found> = chosen.filter_map(|f| place.program_at(f)).collect();
    match found.is_empty() {
        true => Err(OcError::new(Code::Cancelled, "none of the programs was chosen")),
        false => Ok((found, None)),
    }
}

/// Installers have their own codes for a full disk. More than this was free before the installer ran.
pub(crate) fn require_some_space(cx: &Context<'_>) -> Result<()> {
    oc_fetch::require_space(&cx.layout.support, KEPT_FREE)
}

/// An installer has made shortcuts to several programs, and more than one may be what the person wants: asks which. Not when it
/// was an update of something that is there.
fn main_first(
    cx: &Context<'_>,
    job: &JobFile,
    known: &Known<'_>,
    place: &Place<'_>,
    mut found: Vec<Found>,
) -> Result<Vec<Found>> {
    if job.kind != JobKind::Install || Changes::new(known, &found).0.added.len() != found.len() {
        return Ok(found);
    }
    let mut files: Vec<PathBuf> = Vec::new();
    for file in found.iter().filter_map(|f| place.mac(&f.exe)) {
        if !files.contains(&file) {
            files.push(file);
        }
    }
    let offered = oc_archive::offered(&files, &drive_c(&place.root()), &job.title);
    if offered.iter().filter(|p| p.is_likely).count() > 1 {
        let chosen = cx.sink.ask(&offered)?;
        let is_chosen = |f: &Found| place.mac(&f.exe).is_some_and(|file| chosen.contains(&file));
        let main = found.iter().position(is_chosen);
        let main = main.ok_or_else(|| OcError::new(Code::Cancelled, "none of the programs was chosen"))?;
        found[..=main].rotate_right(1);
    }
    Ok(found)
}

fn nothing_installed(detail: &str) -> OcError {
    OcError::new(Code::NothingInstalled, detail)
}

/// Components from Microsoft that the program itself needs. Without them the install still counts: Try a Fix offers them
/// again.
fn add_components(
    cx: &Context<'_>,
    job: &JobFile,
    b: &BottleFile,
    program: &Found,
    facts: &Facts,
    plan: &mut Plan,
    log: &mut JobLog,
) -> Result<()> {
    // What came with the program is of the version its makers tried, and needs no internet.
    let brought = runtime::brought(cx, b, job.to_tree, program, &facts.brought);
    let needed = runtime::needed_by(cx, b, job.to_tree, program, &brought);
    if needed.is_empty() {
        return Ok(());
    }
    let (id, by) = match &facts.done {
        Done::Asked { program, by } => (Some(*program), *by),
        _ => (plan.changes.main, AddedBy::Automatic),
    };
    for component in needed {
        let name = runtime::name_of(&component, &brought);
        cx.sink.update(JobState::Installed, None, &format!("Adding {name}"));
        match runtime::obtain(cx, b, job.to_tree, &component, program, &brought, log) {
            Ok(from) => {
                plan.additions.push(transaction::component(job, name, id, by));
                // One that came along may be for one kind of processor only, so it does not count as the whole component.
                if let Source::Microsoft(component) = from {
                    plan.runtimes.push(component);
                }
            }
            // The tree cannot be committed while something in it still runs.
            Err(e) if matches!(e.code, Code::DidNotStop | Code::Cancelled) => return Err(e),
            Err(e) => {
                tracing::warn!(%component, "not added: {e}");
                log.line(format_args!("{name} was not added: {e}"));
            }
        }
    }
    Ok(())
}

/// Is the file a program starts from there? Steam's games are Steam's matter. A program on a drive that is not connected now
/// counts as there: no change of a tree has taken it away.
pub(crate) fn exists(l: &Layout, b: &BottleFile, tree: u32, p: &ProgramEntry) -> bool {
    match &p.target {
        Target::Windows { path } => match to_mac(b, l, tree, path) {
            Some(file) => safe_fs::exists(&file),
            None => !path.get(..2).is_some_and(|drive| naming::same_text(drive, "C:")),
        },
        Target::SteamGame { .. } => true,
    }
}

/// After the commit: everything a person sees of it, and tidying up. Never fails. When something could not be done, the job
/// file stays and the next start does all of it again.
pub(crate) fn finish(cx: &Context<'_>, job: &mut JobFile) -> Result<Installed> {
    let mut complete = logged("noting the commit", enter(cx, job, JobState::Finished, "Finishing"));
    let plan: Option<Plan> = if_there(files::read(&plan_file(&cx.layout, job.id))).unwrap_or_else(|e| {
        tracing::warn!("the plan of job {} is lost: {e}", job.id);
        None
    });
    let mut installed = Installed {
        bottle: job.bottle,
        programs: Vec::new(),
        note: plan.as_ref().and_then(|p| p.note),
        launch: plan.as_ref().and_then(|p| p.launch),
        added: plan.iter().flat_map(|p| &p.additions).map(|a| a.id).collect(),
        kept: plan.as_ref().map(|p| p.kept.clone()).unwrap_or_default(),
        failed: plan.as_ref().map(|p| p.failed.clone()).unwrap_or_default(),
    };
    match cx.store.load(job.bottle) {
        Ok(b) => {
            if let Some(plan) = &plan {
                installed.programs = plan.changes.touched();
                installed.programs.retain(|id| b.programs.iter().any(|p| p.id == *id));
            }
            if installed.programs.is_empty() && matches!(job.kind, JobKind::Install | JobKind::AddPortable) {
                installed
                    .programs
                    .extend(b.programs.iter().find(|p| p.shown).map(|p| p.id));
            }
            complete &= logged("writing the rules", cx.write_rules(&b));
            if let Some(plan) = &plan {
                let ids = plan.changes.touched();
                complete &= logged("making the launchers", present(cx, &b, &ids, &plan.extras));
                complete &= logged("writing receipts", write_receipts(cx, job, plan, &ids));
                for id in &plan.changes.dropped {
                    complete &= logged("removing a launcher", forget(cx, b.id, *id));
                }
            }
            complete &= logged(
                "deleting older trees",
                recovery::delete_other_trees(cx, &b, Some(job.id)),
            );
        }
        Err(e) => complete = logged("reading the bottle", Err(e)),
    }
    if complete {
        logged("removing the job", recovery::remove_job(cx, job.id));
    }
    Ok(installed)
}

/// Icons and launchers of these programs.
pub(crate) fn present(
    cx: &Context<'_>,
    b: &BottleFile,
    ids: &[ProgramId],
    extras: &BTreeMap<ProgramId, Extra>,
) -> Result<()> {
    let mut result = Ok(());
    for p in b.programs.iter().filter(|p| ids.contains(&p.id)) {
        // A program without an icon gets a neutral one, so this is no reason to stop.
        if let Err(e) = write_icon(cx, b, p, extras.get(&p.id)) {
            tracing::warn!(program = %p.id, "no icon: {e}");
        }
        fault::point()?;
        if let Err(e) = cx.host.build_launcher(&cx.layout, b, p) {
            tracing::warn!(program = %p.id, "no launcher: {e}");
            result = result.and(Err(e));
        }
    }
    result
}

fn write_icon(cx: &Context<'_>, b: &BottleFile, p: &ProgramEntry, extra: Option<&Extra>) -> Result<()> {
    const SIZE: u32 = 256;
    let Target::Windows { path } = &p.target else {
        return Ok(());
    };
    let on_mac = |windows: &str| {
        let file = to_mac(b, &cx.layout, b.live_tree, windows).filter(|f| safe_fs::exists(f));
        file.ok_or_else(|| OcError::new(Code::NotFound, format!("{windows} is not there")))
    };
    let from_shortcut =
        |e: &Extra| oc_shell::icon_from(&safe_fs::open_read(&on_mac(&e.icon_file)?)?, e.icon_number, SIZE);
    let own = extra.filter(|e| !e.icon_file.is_empty()).and_then(|e| {
        let icon = from_shortcut(e);
        icon.inspect_err(|why| tracing::info!(file = %e.icon_file, "no icon: {why}"))
            .ok()?
    });
    let png = match own {
        Some(png) => Some(png),
        None => oc_shell::program_icon(&on_mac(path)?, SIZE)?,
    };
    fault::point()?;
    // The interface reads it at any moment. The launcher makes its own form from this one.
    let picture = cx.layout.icons(b.id).join(format!("{}.png", p.id));
    match png {
        Some(png) => files::write_bytes(&picture, &png),
        // Another version had one.
        None => safe_fs::remove(&picture),
    }
}

fn write_receipts(cx: &Context<'_>, job: &JobFile, plan: &Plan, ids: &[ProgramId]) -> Result<()> {
    for id in ids {
        fault::point()?;
        let receipt = Receipt {
            schema: 1,
            program: *id,
            installed: job.started,
            ready: now(),
            first_ready: 0,
            source_name: plan.origin.name.clone(),
            source_sha256: plan.origin.sha256.clone(),
            family: plan.origin.family,
            silent: plan.origin.silent,
            exit_code: plan.exit,
            tree: job.to_tree,
            engine: cx.engine.id().clone(),
            uninstall_command: plan.extras.get(id).map(|e| e.uninstall.clone()).unwrap_or_default(),
        };
        cx.store.save_receipt(job.bottle, &receipt)?;
    }
    Ok(())
}

/// Removes everything about a program that is no longer in the bottle.
pub(crate) fn forget(cx: &Context<'_>, b: BottleId, p: ProgramId) -> Result<()> {
    fault::point()?;
    cx.host.remove_launcher(&cx.layout, p)?;
    for ending in ["png", "icns"] {
        safe_fs::remove(&cx.layout.icons(b).join(format!("{p}.{ending}")))?;
    }
    cx.store.delete_receipt(b, p)?;
    safe_fs::remove_tree(&cx.layout.logs(p))
}
