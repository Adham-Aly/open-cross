//! What to do with something that is meant for a program that is there: which files go where, and which of Microsoft's
//! installers are among them. Nothing here changes a tree.

use crate::{
    How, Request, What,
    additions::{self, Placement},
    context::{Context, Report, io_error},
    fault,
    folders::drive_c,
    prepare::{Prepared, Work, disc_folder},
    setups, transaction,
};
use oc_archive::{Addition as Sorted, Placed, Receiver};
use oc_bottles::safe_fs::{self, real_path};
use oc_engine::paths::to_mac;
use oc_model::*;
use std::path::{Path, PathBuf};

/// An archive in an archive is common, a third one is not.
const DEPTH: usize = 3;

/// The program of the bottle that something is meant for.
pub(crate) fn program(b: Option<&BottleFile>, id: ProgramId) -> Result<&ProgramEntry> {
    let found = b.and_then(|b| b.programs.iter().find(|p| p.id == id));
    found.ok_or_else(|| OcError::new(Code::NotFound, format!("the bottle has no program {id}")))
}

/// A program and its folder in the live tree.
struct Place<'a> {
    entry: &'a ProgramEntry,
    drive: PathBuf,
    file: PathBuf,
    root: PathBuf,
}
impl<'a> Place<'a> {
    fn of(cx: &Context<'_>, b: &'a BottleFile, id: ProgramId) -> Result<Self> {
        let entry = program(Some(b), id)?;
        let drive = drive_c(&cx.layout.tree(b.id, b.live_tree));
        let file = match &entry.target {
            Target::Windows { path } => to_mac(b, &cx.layout, b.live_tree, path),
            Target::SteamGame { .. } => None,
        };
        let file = file.filter(|f| f.starts_with(&drive)).ok_or_else(|| {
            refused(
                &entry.name,
                format!(
                    "{} keeps its files outside of this Windows. Nothing can be added there.",
                    entry.name
                ),
            )
        })?;
        let root = oc_archive::root_of(&file, &drive);
        Ok(Self {
            entry,
            drive,
            file,
            root,
        })
    }
    /// The program's folder, below the drive.
    fn folder(&self) -> Result<&Path> {
        let folder = self.root.strip_prefix(&self.drive);
        folder.map_err(|_| OcError::new(Code::Internal, format!("{} is not on the drive", self.root.display())))
    }
    fn receiver(&self) -> Receiver<'_> {
        Receiver {
            program: &self.file,
            root: &self.root,
            title: &self.entry.name,
        }
    }

    fn sort(&self, dropped: &[PathBuf], how: How, work: &Path) -> Result<Sorted> {
        match how {
            How::Files => {
                let dropped = dropped.iter().map(|path| without_ours(path, work));
                let dropped = dropped.collect::<Result<Vec<_>>>()?.concat();
                oc_archive::as_files(&dropped, &self.receiver())
            }
            How::Build => oc_archive::sort_addition(dropped, &self.receiver()),
        }
    }

    /// The files that are for the program, and what starts it from now on when they are another build.
    /// `given`: the name of what was dropped. `wanted`: without one of these, the rest is of no use.
    fn choose(
        &self,
        sorted: Sorted,
        how: How,
        given: &str,
        wanted: &[String],
    ) -> Result<(Vec<Placed>, Option<PathBuf>)> {
        let name = &self.entry.name;
        let (placed, build) = match (sorted, how) {
            (Sorted::Files(placed), _) => (placed, None),
            (
                Sorted::Build {
                    files, program: start, ..
                },
                How::Build,
            ) => (files, Some(self.folder()?.join(start))),
            (Sorted::Unfit(files), _) => return Err(does_not_fit(self.entry, &files)),
            (Sorted::NewProgram(_) | Sorted::Unclear, _) => {
                return Err(refused(name, format!("This is not a newer version of {name}.")));
            }
            _ => (Vec::new(), None),
        };
        // It may be a folder with files in it.
        let is_wanted = |p: &Placed| {
            p.to.iter()
                .any(|name| wanted.iter().any(|w| name.eq_ignore_ascii_case(w)))
        };
        if let Some(first) = wanted.first()
            && !placed.iter().any(is_wanted)
        {
            return Err(OcError::new(Code::NotInIt, format!("{first} is not among the files"))
                .with("name", name)
                .with("file", first));
        }
        // All of it is only about the files, like a note.
        if placed.is_empty() {
            return Err(OcError::new(Code::NothingForIt, "none of it belongs to the program")
                .with("name", name)
                .with("file", given));
        }
        Ok((placed, build))
    }
}

fn refused(name: &str, hint: String) -> OcError {
    OcError::new(Code::SettingRefused, &hint)
        .with("name", name)
        .with("hint", hint)
}

pub(crate) fn prepare(cx: &Context<'_>, r: &Request, b: Option<&BottleFile>, work: &Path) -> Result<Prepared> {
    let b = b.ok_or_else(|| OcError::new(Code::Internal, "this needs a bottle"))?;
    match &r.what {
        What::Add {
            files,
            program,
            how,
            by,
            wanted,
        } => add(cx, b, files, *program, *how, *by, wanted, work),
        What::Complete { program: id, by } => {
            let title = program(Some(b), *id)?.name.clone();
            let work = Work::Complete { program: *id, by: *by };
            Ok(Prepared::of(JobKind::AddRuntime, title, work))
        }
        What::Components { file, program, by } => {
            let place = Place::of(cx, b, *program)?;
            let mut prepared = Prepared::of(
                JobKind::AddRuntime,
                place.entry.name.clone(),
                Work::Complete {
                    program: *program,
                    by: *by,
                },
            );
            let sort = |dropped: &[PathBuf]| oc_archive::sort_addition(dropped, &place.receiver());
            let Sorted::Components(from) = open(cx, vec![file.clone()], work, &mut prepared, sort)? else {
                return Err(refused(
                    &place.entry.name,
                    "There are no installers of Windows components in it.".into(),
                ));
            };
            prepared.work = Work::Components {
                from,
                program: *program,
                by: *by,
            };
            Ok(prepared)
        }
        What::TakeOut { additions } => {
            let is_there = |id: &AdditionId| {
                let mut there = b.additions.iter().filter(|a| a.gone_in.is_none());
                there.any(|a| a.id == *id && a.kind == AdditionKind::Files)
            };
            if additions.is_empty() || !additions.iter().all(is_there) {
                return Err(OcError::new(Code::NotFound, "no such added files"));
            }
            let work = Work::TakeOut {
                additions: additions.clone(),
            };
            Ok(Prepared::of(JobKind::TakeOut, b.name.clone(), work))
        }
        What::SetUp { files, program } => setups::prepare(cx, b, files, *program, r.visible, work),
        What::File(_) | What::Program { .. } | What::Runtime { .. } | What::Steam { .. } => {
            Err(OcError::new(Code::Internal, "this is prepared elsewhere"))
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "the parts of one request")]
fn add(
    cx: &Context<'_>,
    b: &BottleFile,
    files: &[PathBuf],
    program: ProgramId,
    how: How,
    by: AddedBy,
    wanted: &[String],
    work: &Path,
) -> Result<Prepared> {
    let place = Place::of(cx, b, program)?;
    let folder = place.folder()?;
    // Only its name is used until the work is known.
    let mut prepared = Prepared::of(
        JobKind::AddFiles,
        place.entry.name.clone(),
        Work::Complete { program, by },
    );
    let sort = |dropped: &[PathBuf]| place.sort(dropped, how, work);
    let sorted = open(cx, files.to_vec(), work, &mut prepared, sort)?;
    let given = files.first().and_then(|f| f.file_name()).unwrap_or_default();
    let given = given.to_string_lossy().into_owned();
    let (placed, build) = place.choose(sorted, how, &given, wanted)?;
    if build.is_some() {
        prepared.kind = JobKind::UpdateBuild;
    }
    prepared.origin.name = given;
    prepared.work = Work::Put {
        files: bring_in(cx, &placed, folder, work)?,
        folder: folder.to_owned(),
        build,
        program,
        by,
    };
    Ok(prepared)
}

/// As `transaction::install` would find it, but for what is still packed.
pub(crate) fn check(cx: &Context<'_>, r: &Request) -> Result<()> {
    let (
        What::Add {
            files,
            program,
            how,
            wanted,
            ..
        },
        Some(bottle),
    ) = (&r.what, r.bottle)
    else {
        return Ok(());
    };
    let b = cx.store.load(bottle)?;
    let place = Place::of(cx, &b, *program)?;
    let sorted = place.sort(files, *how, &cx.layout.work(r.job))?;
    if matches!(sorted, Sorted::Packed(_)) {
        return Ok(());
    }
    let given = files.first().and_then(|f| f.file_name()).unwrap_or_default();
    let (placed, build) = place.choose(sorted, *how, &given.to_string_lossy(), wanted)?;
    if build.is_some() {
        return Ok(());
    }
    let folder = place.folder()?;
    let placed = placed.into_iter().map(|p| Placement {
        from: real_path(&p.from),
        to: folder.join(p.to),
    });
    let tree = cx.layout.tree(b.id, b.live_tree);
    match additions::all_kept(&tree, placed, &transaction::present(&b))? {
        Some(kept) => Err(transaction::nothing_added(&place.entry.name, &kept)),
        None => Ok(()),
    }
}

/// A folder that something was unpacked into has a name that means nothing: only what is in it counts.
fn without_ours(path: &Path, work: &Path) -> Result<Vec<PathBuf>> {
    let is_ours = path.parent().map(real_path) == Some(real_path(work)) && path.is_dir();
    if !is_ours {
        return Ok(vec![path.to_owned()]);
    }
    let failed = |e| io_error("read", path, e);
    let entries = std::fs::read_dir(path).map_err(failed)?;
    let mut entries = entries
        .map(|e| Ok(e.map_err(failed)?.path()))
        .collect::<Result<Vec<_>>>()?;
    entries.sort();
    Ok(entries)
}

/// Opens archives and discs until what is in them can be sorted.
fn open(
    cx: &Context<'_>,
    mut dropped: Vec<PathBuf>,
    work: &Path,
    prepared: &mut Prepared,
    sort: impl Fn(&[PathBuf]) -> Result<Sorted>,
) -> Result<Sorted> {
    for level in 0..DEPTH {
        cx.cancel.check()?;
        let packed = match sort(&dropped)? {
            Sorted::Packed(packed) => packed,
            sorted => return Ok(sorted),
        };
        let inspection = oc_inspect::inspect(&packed)?;
        let opened = if matches!(inspection.kind, FileKind::Disc { .. }) {
            fault::point()?;
            let disc = oc_archive::mount(&packed, &disc_folder(work))?;
            let path = disc.path.clone();
            prepared.keep(disc);
            path
        } else {
            let progress = Report {
                sink: cx.sink,
                state: JobState::Planned,
                words: None,
            };
            let to = work.join(format!("opened-{level}"));
            fault::point()?;
            oc_archive::stage_locked(&inspection, &cx.layout.home, &to, cx.cancel, &progress, cx.sink)?
        };
        dropped.retain(|d| *d != packed);
        dropped.push(opened);
    }
    Err(OcError::new(Code::UnsafeArchive, "archives in archives in archives"))
}

fn does_not_fit(p: &ProgramEntry, files: &[(PathBuf, Vec<Arch>)]) -> OcError {
    let (file, made_for) = files
        .first()
        .map_or((Path::new(""), &[][..]), |(f, m)| (f.as_path(), m.as_slice()));
    let name = |arch: &Arch| match arch {
        Arch::X86 => "x86",
        Arch::X64 => "x64",
        Arch::Arm64 => "arm64",
    };
    let file = file.file_name().unwrap_or_default().to_string_lossy();
    let is = made_for.iter().map(name).collect::<Vec<_>>().join(", ");
    let detail = format!("{file} is made for {is}, and the program for {}", name(&p.arch));
    OcError::new(Code::WrongKindOfFile, detail)
        .with("name", &p.name)
        .with("file", file)
        .with("is", is)
        .with("wants", name(&p.arch))
}

/// Copies files into the job's folder, from where they are moved. Those that are there already stay where they are.
fn bring_in(cx: &Context<'_>, placed: &[Placed], folder: &Path, work: &Path) -> Result<Vec<Placement>> {
    let work = real_path(work);
    let store = work.join("files");
    safe_fs::create_dir_all(&store)?;
    let total = placed.len() as u64;
    let progress = Report {
        sink: cx.sink,
        state: JobState::Planned,
        words: None,
    };
    let mut files = Vec::new();
    for (number, Placed { from, to, .. }) in placed.iter().enumerate() {
        cx.cancel.check()?;
        progress.report(Step::Copying, number as u64, Some(total));
        let real = real_path(from);
        // Not those of a disc, which cannot be moved.
        let from = if real.starts_with(&work) && !real.starts_with(disc_folder(&work)) {
            real
        } else {
            let size = std::fs::metadata(&real).map_err(|e| io_error("read", from, e))?.len();
            // A copy on the same disk is a clone and takes none, but nobody knows here.
            oc_fetch::require_space(&store, size)?;
            let copy = store.join(number.to_string());
            safe_fs::copy_in(&real, &copy)?;
            copy
        };
        files.push(Placement {
            from,
            to: folder.join(to),
        });
    }
    Ok(files)
}
