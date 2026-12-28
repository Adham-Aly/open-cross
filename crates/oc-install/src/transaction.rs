//! From a request to the commit: `planned`, `copying` and `installing`. What follows is in `conclude`.

use crate::{
    Installed, Request, What,
    additions::{self, Mode, Persons},
    arrivals,
    conclude::{self, Done, Facts},
    context::{Context, now},
    fault, folders,
    joblog::JobLog,
    naming, portable,
    prepare::{self, Outline, Prepared, Work},
    recovery::{self, Settled},
    runner,
    runtime::{self, with_source},
    setups, steam,
};
use oc_bottles::{Added, files};
use oc_model::*;
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, SystemTime},
};

pub(crate) fn install(cx: &Context<'_>, r: &Request) -> Result<Installed> {
    let existing = existing_bottle(cx, r)?;
    let outline = prepare::outline(&cx.layout, cx.engine.id(), r, existing.as_ref())?;
    let title = outline.title.clone();
    attempt(cx, r, outline, existing).map_err(|e| match e.params.contains_key("name") {
        true => e,
        false => e.with("name", title),
    })
}

fn attempt(cx: &Context<'_>, r: &Request, outline: Outline, existing: Option<BottleFile>) -> Result<Installed> {
    cx.cancel.check()?;
    oc_fetch::require_space(&cx.layout.support, outline.space)?;

    let id = existing.as_ref().map_or_else(BottleId::new, |b| b.id);
    // Held until everything is done, also when that is putting everything back.
    let _lock = cx.store.lock_exclusive(id, patience(&cx.layout, id))?;
    let mut job = JobFile {
        schema: 1,
        id: r.job,
        kind: outline.kind,
        state: JobState::Planned,
        bottle: id,
        new_bottle: existing.is_none(),
        title: outline.title,
        source: outline.source,
        silent: outline.silent,
        from_tree: None,
        to_tree: 0,
        started: now(),
        with: match &r.what {
            What::Program { parts, .. } => parts.clone(),
            _ => Vec::new(),
        },
    };
    let failure = match go(cx, r, &mut job) {
        Ok(installed) => return Ok(installed),
        Err(e) => e,
    };
    tracing::info!(job = %job.id, state = ?job.state, "putting everything back: {failure}");
    JobLog::open(&cx.layout, job.id).line(format_args!("failed: {failure}"));
    match recovery::undo_job(cx, &job) {
        Ok(Settled::Undone) => Err(failure),
        // The commit reported an error after it had happened.
        Ok(Settled::Committed) => conclude::finish(cx, &mut job),
        // More serious than why it failed: something still runs. The job file stays, so `recover` cleans up.
        Err(e) if e.code == Code::DidNotStop => Err(e),
        Err(e) => {
            tracing::error!(job = %job.id, "could not put everything back, the next start tries again: {e}");
            Err(failure)
        }
    }
}

fn existing_bottle(cx: &Context<'_>, r: &Request) -> Result<Option<BottleFile>> {
    match (r.bottle, &r.what) {
        (Some(id), _) => cx.store.load(id).and_then(|b| match b.live_tree {
            0 => Err(OcError::new(Code::NotFound, format!("bottle {id} is not finished"))),
            _ => Ok(Some(b)),
        }),
        // There is one Steam, because there is one games folder.
        (None, What::Steam { .. }) => {
            let all = cx.store.list()?;
            Ok(all.into_iter().find(|b| b.kind == BottleKind::Steam))
        }
        (None, What::File(_) | What::Program { .. }) => Ok(None),
        (None, _) => Err(OcError::new(Code::Internal, "this needs a bottle")),
    }
}

/// The watcher of a session that was just stopped holds its lock a moment longer. A session that runs is not waited for.
fn patience(l: &Layout, id: BottleId) -> Duration {
    const JUST_NOW: Duration = Duration::from_secs(10);
    let stopped = std::fs::metadata(l.stopping(id)).and_then(|m| m.modified());
    let age = stopped.ok().and_then(|at| SystemTime::now().duration_since(at).ok());
    match age.is_some_and(|age| age < JUST_NOW) {
        true => Duration::from_secs(5),
        false => Duration::ZERO,
    }
}

fn go(cx: &Context<'_>, r: &Request, job: &mut JobFile) -> Result<Installed> {
    let existing = match job.new_bottle {
        true => None,
        // Again, now that nobody else can change its trees.
        false => Some(cx.sound_bottle(job.bottle)?),
    };
    job.from_tree = existing.as_ref().map(|b| b.live_tree);
    job.to_tree = cx.store.next_tree(job.bottle)?;
    enter(cx, job, JobState::Planned, "Preparing")?;
    let mut log = JobLog::open(&cx.layout, job.id);
    log.line(format_args!("{} from {}", job.title, job.source.display()));
    // By this it is found when the program is deleted.
    log.line(format_args!("Bottle: {}", job.bottle));
    let mut prepared = prepare::prepare(cx, r, existing.as_ref(), &cx.layout.work(job.id))?;
    cx.cancel.check()?;

    job.kind = prepared.kind;
    job.title = prepared.title.clone();
    if let Work::Run { silent, .. } = prepared.work {
        job.silent = silent;
    }
    enter(cx, job, JobState::Copying, "Preparing")?;
    let bottle = match existing {
        Some(b) => b,
        None => new_bottle(cx, job, matches!(r.what, What::Steam { .. }), &prepared)?,
    };
    if let (What::Steam { .. }, Work::Run { line, .. }) = (&r.what, &mut prepared.work) {
        fault::point()?;
        line.push_str(&steam::argument(cx, &bottle)?);
    }
    let with_source = match &prepared.source {
        Some(folder) => with_source(&bottle, folder),
        None => bottle.clone(),
    };
    let words = match job.kind {
        JobKind::AddFiles => "Adding files",
        JobKind::UpdateBuild => "Updating",
        JobKind::TakeOut => "Removing files",
        JobKind::Install | JobKind::AddPortable | JobKind::AddRuntime => "Installing",
    };
    let mut once_more = prepared.runs_by_itself();
    let facts = loop {
        make_tree(cx, job, &bottle)?;
        fault::point()?;
        cx.engine.apply_settings(&with_source, job.to_tree)?;
        cx.cancel.check()?;
        enter(cx, job, JobState::Installing, words)?;
        match work(cx, job, &prepared, &with_source, &mut log) {
            // Its files are there and what belongs to them in the registry is not. So nothing of this tree is used, and what
            // goes wrong once need not go wrong again. Nobody has to press anything for that.
            Err(e) if once_more && e.code == Code::InstallNotSaved => {
                once_more = false;
                log.line(format_args!("{e}. Once more from the beginning"));
                tracing::warn!(job = %job.id, "once more in a new tree: {e}");
                enter(cx, job, JobState::Copying, "Trying once more")?;
                cx.stop(&cx.tree(job))?;
                fault::point()?;
                cx.store.delete_tree(job.bottle, job.to_tree)?;
            }
            done => break done?,
        }
    };
    // With it a mounted disc.
    drop(prepared);
    cx.cancel.check()?;
    // Before the state that needs it.
    fault::point()?;
    files::write(&conclude::facts_file(&cx.layout, job.id), &facts)?;
    conclude::conclude(cx, job, &facts)
}

/// The new tree: a copy of the live one, or of a fresh Windows for a new bottle.
fn make_tree(cx: &Context<'_>, job: &JobFile, b: &BottleFile) -> Result<()> {
    if job.new_bottle {
        fault::point()?;
        cx.store.clone_template(&b.engine, (b.id, job.to_tree))?;
        fault::point()?;
        cx.store.bring_progress_back(b, job.to_tree)?;
    } else {
        // Nothing should run with the lock free, but a clone of a tree in use would be damaged, and so would one that lacks what
        // the engine's server had not written yet.
        cx.stop_live(b)?;
        fault::point()?;
        cx.store.clone_tree((b.id, b.live_tree), (b.id, job.to_tree))?;
    }
    fault::point()?;
    cx.store.link_user_folders(b, job.to_tree)
}

/// The job file first, then the work.
pub(crate) fn enter(cx: &Context<'_>, job: &mut JobFile, state: JobState, words: &str) -> Result<()> {
    job.state = state;
    fault::point()?;
    files::write(&cx.layout.job_file(job.id), job)?;
    cx.sink.update(state, None, words);
    Ok(())
}

fn new_bottle(cx: &Context<'_>, job: &JobFile, steam: bool, prepared: &Prepared) -> Result<BottleFile> {
    /// Two installs at once must not choose the same files folder.
    static CHOOSING: Mutex<()> = Mutex::new(());
    let _choosing = CHOOSING.lock().unwrap_or_else(PoisonError::into_inner);
    // What an installer brings is not known yet.
    let file = match &prepared.work {
        Work::Place { start, .. } => start.file_name().and_then(|name| name.to_str()),
        _ => None,
    };
    let b = BottleFile {
        schema: 1,
        id: job.bottle,
        name: job.title.clone(),
        kind: match steam {
            true => BottleKind::Steam,
            false => BottleKind::Program,
        },
        engine: cx.engine.id().clone(),
        live_tree: 0,
        previous_tree: None,
        files_folder: cx.store.files_folder_for(&job.title, file)?,
        high_resolution: false,
        fast_sync: true,
        language: prepared.language.clone(),
        runtimes: Default::default(),
        folders: Vec::new(),
        programs: Vec::new(),
        additions: Vec::new(),
        moved: Vec::new(),
        failed_move: None,
    };
    fault::point()?;
    cx.store.save(&b)?;
    cx.write_rules(&b)?;
    Ok(b)
}

/// The work of `installing`.
fn work(cx: &Context<'_>, job: &JobFile, prepared: &Prepared, b: &BottleFile, log: &mut JobLog) -> Result<Facts> {
    let tree = job.to_tree;
    let mut facts = Facts {
        schema: 1,
        done: Done::Changed,
        origin: prepared.origin.clone(),
        brought: prepared.brought.clone(),
        additions: Vec::new(),
        gone: Vec::new(),
        kept: Vec::new(),
        failed: Vec::new(),
    };
    match &prepared.work {
        Work::Run { line, folder, silent } => {
            let command = runner::Command {
                bottle: b,
                tree,
                line: line.clone(),
                folder: folder.clone(),
                silent: *silent,
                // Windows here is one for ARM. Inno Setup knows that, and then refuses programs for x64 or installs the
                // 32-bit ones, although those for x64 run.
                as_x64: facts.origin.family == Some(InstallerFamily::Inno),
            };
            let ended = runner::run(cx, &command, log)?;
            if crate::command::wants_restart(ended.exit) {
                runner::restart(cx, b, tree, log)?;
            }
            facts.done = Done::Ran {
                exit: ended.exit,
                launched: ended.launched,
            };
        }
        Work::Place { staged, start, how } => {
            let (replaces, folder) = match portable::older_copy(&b.programs, start, &job.title) {
                Some((old, folder)) => (Some(old), folder),
                None => (None, portable::free_folder(&cx.tree(job), &job.title, start)),
            };
            let work_dir = how.as_ref().map(|h| h.work_dir.as_path());
            let further = portable::further(&staged.join(start));
            let placed = portable::place(&cx.tree(job), staged, start, work_dir, &folder)?;
            if let Some(older) = replaces {
                let below = Path::new(naming::file_of(folders::PROGRAMS)).join(&folder);
                build(cx, job, b, older, &below, &placed.files, AddedBy::Person, &mut facts)?;
            }
            facts.done = Done::Placed {
                further: further
                    .iter()
                    .map(|file| portable::beside(&placed.start, file))
                    .collect(),
                start: placed.start,
                replaces,
                args: how
                    .as_ref()
                    .map(|h| crate::command::split(&h.arguments))
                    .unwrap_or_default(),
                work_dir: placed.work_dir,
            };
        }
        Work::Add { runtime, files, by } => {
            runtime::add(cx, b, tree, runtime, files, log)?;
            facts.additions.push(component(job, runtime.name.clone(), None, *by));
            facts.done = Done::Added { id: runtime.id.clone() };
        }
        Work::Put {
            files,
            folder,
            build: Some(start),
            program,
            by,
        } => {
            build(cx, job, b, *program, folder, files, *by, &mut facts)?;
            let old = arrivals::program(Some(b), *program)?;
            facts.done = Done::Placed {
                start: additions::windows(start),
                replaces: Some(*program),
                args: old.args.clone(),
                work_dir: old.work_dir.clone(),
                further: Vec::new(),
            };
        }
        Work::Put {
            files,
            folder,
            build: None,
            program,
            by,
        } => {
            let p = arrivals::program(Some(b), *program)?;
            let id = AdditionId::new();
            let put = additions::put(&cx.tree(job), id, files, Mode::Files, &present(b), folder)?;
            facts.kept = put.kept.iter().map(|f| additions::windows(f)).collect();
            if put.files == 0 {
                return Err(nothing_added(&p.name, &put.kept));
            }
            let own_folder = match &p.target {
                Target::Windows { path } => naming::folder_of(path).to_lowercase(),
                Target::SteamGame { .. } => String::new(),
            };
            let beside = |dll: &&PathBuf| {
                let dll = additions::windows(dll).to_lowercase();
                naming::folder_of(&dll) == own_folder
            };
            let dlls = put.dlls.iter().filter(beside);
            let name = match files.as_slice() {
                [only] => only.to.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                _ => facts.origin.name.clone(),
            };
            facts.additions.push(Addition {
                id,
                kind: AdditionKind::Files,
                name,
                program: Some(*program),
                by: *by,
                date: now(),
                size: put.size,
                files: put.files,
                dlls: dlls
                    .filter_map(|d| Some(d.file_name()?.to_str()?.to_lowercase()))
                    .collect(),
                kept: facts.kept.clone(),
                tree,
                gone_in: None,
            });
        }
        Work::Components { from, program, by } => {
            let p = arrivals::program(Some(b), *program)?;
            let added = runtime::add_given(cx, b, tree, p, from, log)?;
            let added = added.into_iter().map(|name| component(job, name, Some(*program), *by));
            facts.additions.extend(added);
        }
        Work::Complete { program, by } => {
            facts.done = Done::Asked {
                program: *program,
                by: *by,
            };
        }
        Work::SetUp { files, program } => {
            let ran = setups::run(cx, job, b, files, *program, log)?;
            facts.done = Done::SetUp { launched: ran.launched };
            (facts.additions, facts.failed) = (ran.additions, ran.failed);
        }
        Work::TakeOut { additions: out } => {
            let kept = additions::take_out(&cx.tree(job), &present(b), out)?;
            facts.kept = kept.iter().map(|f| additions::windows(f)).collect();
            facts.gone.clone_from(out);
        }
    }
    Ok(facts)
}

/// Additions that are in the live tree, the oldest first.
pub(crate) fn present(b: &BottleFile) -> Vec<AdditionId> {
    let there = b.additions.iter().filter(|a| a.gone_in.is_none());
    there.map(|a| a.id).collect()
}

/// Puts another build of a program over the one that is there.
#[expect(clippy::too_many_arguments, reason = "the parts of one step")]
fn build(
    cx: &Context<'_>,
    job: &JobFile,
    b: &BottleFile,
    program: ProgramId,
    folder: &Path,
    files: &[additions::Placement],
    by: AddedBy,
    facts: &mut Facts,
) -> Result<()> {
    let earlier = |a: &&Addition| a.kind == AdditionKind::Build && a.program == Some(program) && a.gone_in.is_none();
    let receipt = cx.store.receipt(b.id, program)?;
    // Without a receipt nobody can tell what the program has written.
    let since = receipt.map_or(u64::MAX, |r| r.ready);
    let since = b.additions.iter().filter(earlier).fold(since, |s, a| s.max(a.date));
    let main = b.programs.iter().find(|p| p.shown).map(|p| p.id);
    let of = Added {
        program: arrivals::program(Some(b), program)?,
        main: main == Some(program),
    };
    let persons = Persons {
        since,
        brought_back: &cx.store.brought_back(b, job.to_tree, &of)?,
        set_aside: &|file| cx.store.set_aside(b, job.to_tree, file),
    };
    let id = AdditionId::new();
    let put = additions::put(&cx.tree(job), id, files, Mode::Build(persons), &present(b), folder)?;
    facts.kept = put.kept.iter().map(|f| additions::windows(f)).collect();
    // The new one knows everything that the one before knew.
    facts.gone = b.additions.iter().filter(earlier).map(|a| a.id).collect();
    additions::forget(&cx.tree(job), &facts.gone)?;
    facts.additions.push(Addition {
        id,
        kind: AdditionKind::Build,
        name: facts.origin.name.clone(),
        program: Some(program),
        by,
        date: now(),
        size: put.size,
        files: put.files,
        dlls: Vec::new(),
        kept: facts.kept.clone(),
        tree: job.to_tree,
        gone_in: None,
    });
    Ok(())
}

pub(crate) fn component(job: &JobFile, name: String, program: Option<ProgramId>, by: AddedBy) -> Addition {
    Addition {
        id: AdditionId::new(),
        kind: AdditionKind::Component,
        name,
        program,
        by,
        date: now(),
        size: 0,
        files: 0,
        dlls: Vec::new(),
        kept: Vec::new(),
        tree: job.to_tree,
        gone_in: None,
    }
}

pub(crate) fn nothing_added(name: &str, kept: &[PathBuf]) -> OcError {
    let Some(own) = kept.first().and_then(|f| f.file_name()) else {
        return OcError::new(Code::NothingNew, "all of these files are there").with("name", name);
    };
    OcError::new(
        Code::KeptItsOwn,
        "none of these files is new, and its own are not replaced",
    )
    .with("name", name)
    .with("file", own.to_string_lossy())
}

/// For work after a commit, which is made up for later when it fails.
pub(crate) fn logged(what: &str, result: Result<()>) -> bool {
    if let Err(e) = &result {
        tracing::error!("{what} failed, the next start tries again: {e}");
    }
    result.is_ok()
}
