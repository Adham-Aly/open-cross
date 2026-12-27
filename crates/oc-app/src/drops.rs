//! What people drop on a program of the library: files it lacks, a mod, a newer build, an installer, or a document.

use crate::{
    App, Core,
    background::Task,
    failure::{Logged, refused},
    jobs::Order,
    look,
    views::{DropResult, path_text},
};
use oc_archive::{Addition, Cannot, Glance, Receiver, sort_addition};
use oc_bottles::PROGRAMS;
use oc_install::{JobSink, Request, What};
use oc_model::*;
use std::path::PathBuf;

/// Programs that open archives themselves, by file name.
const OPENS_ARCHIVES: [&str; 8] = [
    "7zfm.exe",
    "winrar.exe",
    "peazip.exe",
    "bandizip.exe",
    "izarc.exe",
    "winzip64.exe",
    "winzip32.exe",
    "zipgenius.exe",
];
/// Programs of shops, whose games lie in their own bottle.
const SHOPS: [&str; 13] = [
    "epicgameslauncher.exe",
    "galaxyclient.exe",
    "ubisoftconnect.exe",
    "upc.exe",
    "uplay.exe",
    "eadesktop.exe",
    "ealauncher.exe",
    "origin.exe",
    "battle.net.exe",
    "battle.net launcher.exe",
    "itch.exe",
    "amazon games.exe",
    "legacygameslauncher.exe",
];

fn is_one_of(p: &ProgramEntry, names: &[&str]) -> bool {
    let Target::Windows { path } = &p.target else {
        return false;
    };
    let name = path.rsplit('\\').next().unwrap_or(path).to_lowercase();
    names.contains(&name.as_str())
}
pub(crate) fn opens_archives(p: &ProgramEntry) -> bool {
    is_one_of(p, &OPENS_ARCHIVES)
}
pub(crate) fn installs_others(p: &ProgramEntry) -> bool {
    is_one_of(p, &SHOPS)
}

/// A program and the folder with everything of it.
pub(crate) struct Place<'a> {
    pub file: PathBuf,
    pub root: PathBuf,
    /// All that the person has given, for a program that was copied. Its main file may lie further down in it.
    pub whole: PathBuf,
    title: &'a str,
}
impl<'a> Place<'a> {
    pub fn of(core: &Core, b: &BottleFile, p: &'a ProgramEntry) -> Result<Self> {
        let drive = core.layout().tree(b.id, b.live_tree).join("drive_c");
        let file = core.file_of(b, p).filter(|f| f.starts_with(&drive) && f.is_file());
        let file = file.ok_or_else(|| {
            refused(&format!(
                "{} keeps its files outside of this Windows. Nothing can be added there.",
                p.name
            ))
        })?;
        let root = oc_archive::root_of(&file, &drive);
        let copies = drive.join(PROGRAMS);
        let copy = file
            .strip_prefix(&copies)
            .ok()
            .and_then(|below| below.parent()?.iter().next());
        Ok(Self {
            whole: copy.map_or_else(|| root.clone(), |name| copies.join(name)),
            root,
            file,
            title: &p.name,
        })
    }
    pub fn receiver(&self) -> Receiver<'_> {
        Receiver {
            program: &self.file,
            root: &self.root,
            title: self.title,
        }
    }
}

impl App {
    /// Finds out what the files are to this program, and begins at once when that is clear. An archive or disc image is only
    /// looked into by the job. Files that are added while the program runs are checked by the job before it fails with
    /// `bottle-busy`.
    pub fn drop_on(&self, program: &str, paths: &[String]) -> Result<DropResult> {
        let core = &self.core;
        let files = oc_archive::without_other_parts(paths.iter().map(PathBuf::from).collect());
        let order = core.with(program, |b, p| {
            let place = Place::of(core, b, p)?;
            if !opens_archives(p) {
                core.refuse_useless(&files)?;
            }
            let sorted = sort_addition(&files, &place.receiver())?;
            let add = |wanted| Order::Add {
                bottle: b.id,
                program: p.id,
                files: files.clone(),
                sure: false,
                wanted,
            };
            let runs = |order| {
                core.require_quiet(b)
                    .map_err(|e| e.with("file", name_of(&files)))
                    .map(|()| order)
            };
            let order = match &sorted {
                Addition::NewProgram(_) => return Ok(Err(DropResult::NewProgram)),
                Addition::Unclear => return Ok(Err(DropResult::Unclear)),
                Addition::Document(file) => {
                    self.open_file(program, &path_text(file), false)?;
                    return Ok(Err(DropResult::Opened));
                }
                Addition::Packed(file) if opens_archives(p) => {
                    self.open_file(program, &path_text(file), false)?;
                    return Ok(Err(DropResult::Opened));
                }
                Addition::Installer(file) => runs(Order::Install {
                    path: file.clone(),
                    bottle: Some(b.id),
                    visible: false,
                    program: Some(p.id),
                    with: Vec::new(),
                })?,
                Addition::Components(found) if found.iter().all(|c| c.commands.is_empty()) => runs(Order::Install {
                    path: found.first().map(|c| c.path.clone()).unwrap_or_default(),
                    bottle: Some(b.id),
                    visible: false,
                    program: Some(p.id),
                    with: Vec::new(),
                })?,
                Addition::Components(_) if files.len() == 1 => runs(Order::Components {
                    bottle: b.id,
                    program: p.id,
                    file: files[0].clone(),
                })?,
                // Several installers are sorted once more by the job, one after the other.
                Addition::Components(_)
                | Addition::Files(_)
                | Addition::Build { .. }
                | Addition::Unfit(_)
                | Addition::Packed(_) => add(core.wanted(b, p)?),
            };
            Ok(Ok(order))
        })?;
        match order {
            Ok(order) => Ok(DropResult::Working {
                job: self.start(order)?,
            }),
            Err(result) => Ok(result),
        }
    }

    /// The person has said that they belong to this program. When it could not start for want of a file, it opens afterwards.
    /// While it runs, the job fails as in `drop_on`.
    pub fn add_to(&self, program: &str, paths: &[String]) -> Result<String> {
        let core = &self.core;
        let order = core.with(program, |b, p| {
            Place::of(core, b, p)?;
            let files: Vec<_> = paths.iter().map(PathBuf::from).collect();
            core.refuse_useless(&files)?;
            Ok(Order::Add {
                bottle: b.id,
                program: p.id,
                files,
                sure: true,
                wanted: core.wanted(b, p)?,
            })
        })?;
        self.start(order)
    }

    /// What they replaced comes back. Fails with `bottle-busy` while the program is open.
    pub fn remove_additions(&self, program: &str, ids: &[String]) -> Result<()> {
        let core = &self.core;
        core.with(program, |b, _| {
            core.not_changing(b)?;
            core.require_quiet(b)?;
            let additions = ids.iter().map(|text| crate::app::id(text)).collect::<Result<_>>()?;
            let request = Request {
                job: JobId::new(),
                what: What::TakeOut { additions },
                bottle: Some(b.id),
                visible: false,
            };
            let (place, never) = (core.place(), CancelToken::default());
            let done = oc_install::install(&core.services(&place, &*core.fetcher), &request, &Quietly, &never);
            core.reread(b.id);
            core.background.add(Task::Measure(b.id));
            done.map(drop)
        })
    }
}

/// The name of the first, to speak about what was dropped.
pub(crate) fn name_of(files: &[PathBuf]) -> String {
    let name = files.first().and_then(|file| file.file_name());
    name.unwrap_or_default().to_string_lossy().into_owned()
}

/// It takes about a second, and nothing of it is asked or shown.
struct Quietly;
impl oc_archive::AskPassword for Quietly {
    fn password(&self, archive: &str, _: bool) -> Result<oc_archive::Password> {
        Err(OcError::new(Code::ArchiveLocked, format!("{archive} needs a password")))
    }
}
impl JobSink for Quietly {
    fn update(&self, _: JobState, _: Option<f64>, _: &str) {}
    fn quiet(&self, _: u32) {}
    fn ask(&self, _: &[oc_archive::OwnProgram]) -> Result<Vec<PathBuf>> {
        Err(OcError::new(Code::Cancelled, "nobody is asked"))
    }
}

impl Core {
    /// A shortcut and the like are never part of a program. They have the same words here as when they are to be added.
    fn refuse_useless(&self, files: &[PathBuf]) -> Result<()> {
        let [file] = files else { return Ok(()) };
        // A mod for Windows and the Mac is a folder with both in it.
        if file.is_dir() && file.extension().is_none_or(|e| e != "app") {
            return Ok(());
        }
        let useless = |why: &Cannot| {
            matches!(
                why,
                Cannot::Shortcut | Cannot::Unfinished | Cannot::MacApp | Cannot::MacDisk
            )
        };
        match self.glance(file) {
            Glance::Cannot(why) if useless(&why) => Err(look::refusal(&why, file, None)),
            _ => Ok(()),
        }
    }

    /// Before a job that changes the files of the bottle's programs: it would only wait for the person.
    pub fn require_quiet(&self, b: &BottleFile) -> Result<()> {
        match self.is_in_use(b) {
            true => Err(OcError::new(Code::BottleBusy, "a program runs in the bottle")),
            false => Ok(()),
        }
    }

    /// Did the last start fail for want of something? Then whoever adds something waits for the program.
    pub fn lacks_something(&self, bottle: BottleId, program: ProgramId) -> bool {
        let sessions = self.store.sessions(bottle).logged("read how a program ended");
        let last = sessions.into_iter().flatten().find(|s| s.program == Some(program));
        last.and_then(|s| s.start.failure).is_some_and(|f| {
            matches!(
                f.cause,
                Cause::MissingDll { .. }
                    | Cause::MissingFunction { .. }
                    | Cause::WrongArchitecture { .. }
                    | Cause::DotNet { .. }
            )
        })
    }

    /// Names of the files without which the last start failed.
    fn wanted(&self, b: &BottleFile, p: &ProgramEntry) -> Result<Vec<String>> {
        let sessions = self.store.sessions(b.id)?;
        let last = sessions.into_iter().find(|s| s.program == Some(p.id));
        let Some((failure, mut names)) = last.and_then(|s| Some((s.start.failure?, s.start.missing))) else {
            return Ok(Vec::new());
        };
        if let Cause::MissingDll { dll, .. } | Cause::WrongArchitecture { dll, .. } = failure.cause
            && oc_help::component_for(&dll, p.arch).is_none()
            && !names.contains(&dll)
        {
            names.push(dll);
        }
        Ok(names)
    }
}
