//! Set-up files that a person has picked for a program that does not start: Microsoft's installers, others, and batch files,
//! most of them from the folder the program came in. They run one after another in one new tree, so there is one restore
//! point for all of them. One that fails does not take the others along.

use crate::{
    Failed, additions, arrivals, command, conclude,
    context::Context,
    discovery::has_extension,
    folders::drive_c,
    joblog::JobLog,
    naming,
    prepare::{Prepared, Preparing, Work},
    runner, runtime,
    transaction::component,
};
use oc_bottles::safe_fs::{self, real_path};
use oc_inspect::Redistributable;
use oc_model::*;
use std::path::{Path, PathBuf};

pub(crate) struct SetUpFile {
    /// Of the file, for people.
    name: String,
    /// What it is listed as: a component by what it is, others by their file, by which they are known again.
    title: String,
    place: Place,
    does: Does,
}
enum Place {
    /// Below `drive_c`, so that the copy in the new tree is meant.
    Tree(PathBuf),
    Mac(PathBuf),
}
enum Does {
    /// A component of Microsoft's, with its own commands.
    Component(Redistributable),
    Runs {
        family: Option<InstallerFamily>,
        silent: bool,
    },
}

/// What the files have done.
pub(crate) struct Ran {
    pub additions: Vec<Addition>,
    pub failed: Vec<Failed>,
    /// Programs that the installers had started and left running.
    pub launched: Vec<String>,
}

pub(crate) fn prepare(
    cx: &Context<'_>,
    b: &BottleFile,
    files: &[PathBuf],
    program: ProgramId,
    visible: bool,
    work: &Path,
) -> Result<Prepared> {
    let entry = arrivals::program(Some(b), program)?;
    let title = entry.name.clone();
    let drive = real_path(&drive_c(&cx.layout.tree(b.id, b.live_tree)));
    let mut all = Vec::new();
    for (number, file) in files.iter().enumerate() {
        cx.cancel.check()?;
        let is_batch = is_batch(file);
        let real = real_path(file);
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let place = match real.strip_prefix(&drive) {
            Ok(below) => Place::Tree(below.to_owned()),
            Err(_) => {
                let i = &oc_inspect::inspect(file)?;
                let work = &work.join(format!("setup-{number}"));
                let (path, _) = Preparing {
                    cx,
                    i,
                    work,
                    visible,
                    parts: &[],
                }
                .with_its_folder(i, None)?;
                Place::Mac(path)
            }
        };
        // What a batch file does is not looked into: the person has picked it.
        let family = match is_batch {
            true => None,
            false => match oc_inspect::inspect(file)?.kind {
                FileKind::Installer { family, .. } => family,
                _ => None,
            },
        };
        let known = match is_batch {
            true => None,
            false => oc_inspect::redistributable(file)?.filter(|r| !r.commands.is_empty() && !visible),
        };
        all.push(SetUpFile {
            title: known
                .as_ref()
                .map_or_else(|| name.clone(), |r| listed_as(r, entry.arch)),
            name,
            place,
            does: match known {
                Some(known) => Does::Component(known),
                None => Does::Runs {
                    family,
                    silent: !visible && command::can_be_silent(family),
                },
            },
        });
    }
    if all.is_empty() {
        return Err(OcError::new(Code::NotFound, "no set-up file was picked"));
    }
    let silent = all.iter().all(|f| match f.does {
        Does::Component(_) => true,
        Does::Runs { silent, .. } => silent,
    });
    let mut prepared = Prepared::of(JobKind::AddRuntime, title, Work::SetUp { files: all, program });
    prepared.origin.silent = silent;
    Ok(prepared)
}

/// The name under which a component is listed after its installer has run for a program. The one for the other kind of
/// programs is another component to people, though Microsoft calls both the same.
pub fn listed_as(r: &Redistributable, program: Arch) -> String {
    match r.arch.filter(|a| *a != program) {
        Some(Arch::X86) => format!("{} (x86)", r.name),
        Some(Arch::X64) => format!("{} (x64)", r.name),
        Some(Arch::Arm64) => format!("{} (ARM64)", r.name),
        None => r.name.clone(),
    }
}

fn is_batch(file: &Path) -> bool {
    ["bat", "cmd"].iter().any(|e| has_extension(file, e))
}

/// Runs them in the new tree. Fails when none of them has worked, or when the tree cannot be used any more.
pub(crate) fn run(
    cx: &Context<'_>,
    job: &JobFile,
    b: &BottleFile,
    files: Vec<SetUpFile>,
    program: ProgramId,
    log: &mut JobLog,
) -> Result<Ran> {
    let mut ran = Ran {
        additions: Vec::new(),
        failed: Vec::new(),
        launched: Vec::new(),
    };
    let mut first_failure = None;
    let count = files.len();
    for (number, file) in files.into_iter().enumerate() {
        cx.cancel.check()?;
        let words = match count {
            1 => format!("Running {}", file.name),
            _ => format!("Running {} ({} of {count})", file.name, number + 1),
        };
        cx.sink
            .update(JobState::Installing, Some(number as f64 / count as f64), &words);
        match run_one(cx, b, job.to_tree, &file, log) {
            Ok(launched) => {
                ran.launched.extend(launched);
                let kind = match file.does {
                    Does::Component(_) => AdditionKind::Component,
                    Does::Runs { .. } => AdditionKind::Installer,
                };
                ran.additions.push(Addition {
                    kind,
                    ..component(job, file.title, Some(program), AddedBy::Person)
                });
            }
            // Nothing can be built on a tree in which something still runs, and the others would not fit on the disk either.
            Err(e) if matches!(e.code, Code::DidNotStop | Code::Cancelled | Code::DiskFull) => return Err(e),
            Err(e) => {
                log.line(format_args!("{}: {e}", file.name));
                ran.failed.push(Failed {
                    name: file.name.clone(),
                    code: e.code,
                });
                first_failure.get_or_insert(e.with("name", file.name));
            }
        }
    }
    match first_failure {
        Some(e) if ran.additions.is_empty() => Err(e),
        _ => Ok(ran),
    }
}

fn run_one(cx: &Context<'_>, b: &BottleFile, tree: u32, file: &SetUpFile, log: &mut JobLog) -> Result<Vec<String>> {
    let (path, bottle, windows) = match &file.place {
        Place::Tree(below) => {
            let path = drive_c(&cx.layout.tree(b.id, tree)).join(below);
            // One of the files before it may have put a link there.
            safe_fs::open_read(&path)?;
            (path, b.clone(), additions::windows(below))
        }
        Place::Mac(path) => {
            let folder = path.parent().unwrap_or(Path::new("/"));
            let windows = crate::prepare::windows_path(Path::new(path.file_name().unwrap_or_default()))?;
            (path.clone(), runtime::with_source(b, folder), format!("D:\\{windows}"))
        }
    };
    let (family, silent) = match &file.does {
        Does::Component(known) => {
            let known = Redistributable { path, ..known.clone() };
            return runtime::run_brought(cx, b, tree, &known, log).map(|()| Vec::new());
        }
        Does::Runs { family, silent } => (*family, *silent),
    };
    cx.engine.apply_settings(&bottle, tree)?;
    let command = runner::Command {
        bottle: &bottle,
        tree,
        folder: format!("{}\\", naming::folder_of(&windows).trim_end_matches('\\')),
        line: match is_batch(&path) {
            true => command::join(&["cmd.exe", "/c", &windows]),
            false => command::installer(family, &windows, silent),
        },
        silent,
        as_x64: family == Some(InstallerFamily::Inno),
    };
    let ended = runner::run(cx, &command, log)?;
    if command::wants_restart(ended.exit) {
        runner::restart(cx, &bottle, tree, log)?;
    }
    if command::is_success(ended.exit) || ended.exit == Some(command::OTHER_VERSION) || !ended.launched.is_empty() {
        return Ok(ended.launched);
    }
    if ended
        .exit
        .is_some_and(|code| command::is_cancelled(code, family, silent))
    {
        return Err(OcError::new(Code::InstallerCancelled, "cancelled in the installer"));
    }
    conclude::require_some_space(cx)?;
    Err(command::installer_failed(ended.exit))
}
