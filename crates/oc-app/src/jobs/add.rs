//! What is dropped on a program, from the moment its archive is open: files, a newer build, an installer, or something else
//! after all.

use super::{Answer, CLOSED, Order, sink::Report};
use crate::{
    Core, drops,
    failure::refused,
    offer,
    views::{JobPhase, JobQuestion, JobWork, UiJobKind},
};
use oc_archive::Addition;
use oc_bottles::safe_fs;
use oc_install::{How, Installed, Request, What};
use oc_model::*;
use std::path::PathBuf;

/// An archive in an archive is common, a third one is not.
const DEPTH: usize = 3;

/// Fields as in `Order::Add`.
pub(super) struct Dropped {
    pub bottle: BottleId,
    pub program: ProgramId,
    pub files: Vec<PathBuf>,
    pub sure: bool,
    pub wanted: Vec<String>,
}

/// What an archive or disc turned out to hold.
struct Opened {
    sorted: Addition,
    /// To be handed on: what was dropped, the folder it was unpacked into, or the disc image.
    files: Vec<PathBuf>,
    /// The archive or disc itself.
    from: Option<Inspection>,
}

impl Core {
    pub(super) fn add_dropped(&self, report: &Report<'_>, d: Dropped, stop_first: bool) -> Result<Installed> {
        let opened = self.open_dropped(report, &d)?;
        let files = opened.files.clone();
        let first = || files.first().cloned().unwrap_or_default();
        // Never the folder it was unpacked into.
        let given = || drops::name_of(&d.files);
        let add = |how| What::Add {
            files: files.clone(),
            program: d.program,
            how,
            by: AddedBy::Person,
            wanted: d.wanted.clone(),
        };
        let what = match &opened.sorted {
            // Whoever is sure says so about files, whatever else they could be.
            _ if d.sure => add(How::Files),
            // What does not fit is refused there, in the same words.
            Addition::Files(_) | Addition::Unfit(_) => add(How::Files),
            Addition::Build { .. } => {
                report.change(|j| j.view.work = JobWork::Updating);
                add(How::Build)
            }
            Addition::Components(_) => {
                report.change(|j| j.view.work = JobWork::Installing);
                What::Components {
                    file: first(),
                    program: d.program,
                    by: AddedBy::Person,
                }
            }
            Addition::Installer(file) => {
                report.change(|j| j.view.work = JobWork::Installing);
                // An image is mounted again by whoever runs what is on it.
                let on_disc = opened.from.as_ref().filter(|f| matches!(f.kind, FileKind::Disc { .. }));
                What::File(Box::new(
                    on_disc.cloned().map_or_else(|| oc_inspect::inspect(file), Ok)?,
                ))
            }
            Addition::NewProgram(_) if !report.belongs(JobQuestion::NewProgram { name: given() })? => {
                return self.add_as_new(report, opened);
            }
            Addition::Unclear | Addition::Document(_) if !report.belongs(JobQuestion::Unclear { name: given() })? => {
                return self.add_as_new(report, opened);
            }
            Addition::NewProgram(_) | Addition::Unclear | Addition::Document(_) | Addition::Packed(_) => {
                add(How::Files)
            }
        };
        let in_use = !stop_first && self.is_in_use(&self.store.load(d.bottle)?);
        let done = match in_use {
            true => Err(self.busy_unless_useless(report, what, d.bottle, given())),
            false => self.install(report, what, Some(d.bottle), false, stop_first),
        };
        done.map_err(|e| match e.code {
            Code::NothingForIt => e.with("file", given()),
            _ => e,
        })
    }

    /// Nobody should have to stop a program for something that turns out to be of no use to it.
    fn busy_unless_useless(&self, report: &Report<'_>, what: What, bottle: BottleId, given: String) -> OcError {
        let request = Request {
            job: report.id,
            what,
            bottle: Some(bottle),
            visible: false,
        };
        let useless = oc_install::check(&self.services(&self.place(), &*self.fetcher), &request).err();
        useless.unwrap_or_else(|| OcError::new(Code::BottleBusy, "a program runs in the bottle").with("file", given))
    }

    fn open_dropped(&self, report: &Report<'_>, d: &Dropped) -> Result<Opened> {
        let b = self.store.load(d.bottle)?;
        let gone = || OcError::new(Code::NotFound, "the program was removed");
        let p = b.programs.iter().find(|p| p.id == d.program).ok_or_else(gone)?;
        let place = drops::Place::of(self, &b, p)?;
        let sort = |files: &[PathBuf]| match d.sure {
            true => oc_archive::as_files(files, &place.receiver()),
            false => oc_archive::sort_addition(files, &place.receiver()),
        };
        let work = self.layout().work(report.id);
        let mut opened = Opened {
            sorted: sort(&d.files)?,
            files: d.files.clone(),
            from: None,
        };
        for level in 0..DEPTH {
            let Addition::Packed(packed) = &opened.sorted else {
                return Ok(opened);
            };
            report.show(JobPhase::Preparing, None, "");
            let given = oc_inspect::inspect(packed)?;
            if matches!(given.kind, FileKind::Disc { .. }) {
                // Only for a look: what follows mounts it again and copies from it.
                let disc = oc_archive::mount(packed, &work.join("look"))?;
                opened = Opened {
                    sorted: sort(std::slice::from_ref(&disc.path))?,
                    files: vec![packed.clone()],
                    from: Some(given),
                };
                break;
            }
            // What is added is named after its folder.
            let title = &opened.from.as_ref().unwrap_or(&given).title;
            let folder = work.join(format!("given-{level}"));
            safe_fs::create_dir_all(&folder)?;
            let name = title.replace(['/', ':'], " ");
            let to = folder.join(if safe_fs::is_plain_name(&name) { &name } else { "Files" });
            oc_archive::stage_locked(&given, &self.layout().home, &to, &report.cancel, report, report)?;
            opened = Opened {
                sorted: sort(std::slice::from_ref(&to))?,
                files: vec![to],
                from: opened.from.or(Some(given)),
            };
        }
        match opened.sorted {
            Addition::Packed(_) => Err(OcError::new(Code::UnsafeArchive, "archives in archives in archives")),
            _ => Ok(opened),
        }
    }

    /// The same job goes on, with what is unpacked already.
    fn add_as_new(&self, report: &Report<'_>, opened: Opened) -> Result<Installed> {
        let file = opened.files.first().cloned().unwrap_or_default();
        let mut found = match &opened.from {
            Some(disc) if matches!(disc.kind, FileKind::Disc { .. }) => disc.clone(),
            _ => oc_inspect::inspect(&file)?,
        };
        let given = opened.from.as_ref().unwrap_or(&found);
        let (path, title) = (given.path.clone(), given.title.clone());
        found.title = title;
        report.change(|j| {
            j.order = Order::Install {
                path,
                bottle: None,
                visible: false,
                program: None,
                with: Vec::new(),
            };
            (j.view.kind, j.view.program, j.view.work) = (UiJobKind::Install, None, JobWork::Installing);
        });
        found.icon_png = offer::icon(&found);
        self.show_file(report, &found, false);
        self.install(report, What::File(Box::new(found)), None, false, false)
    }
}

impl Report<'_> {
    /// Asks whether it belongs to the program.
    fn belongs(&self, question: JobQuestion) -> Result<bool> {
        match self.wait_for_answer(|j| j.view.question = Some(question))? {
            Answer::BelongsToProgram(yes) => Ok(yes),
            _ => Err(refused(CLOSED)),
        }
    }
}
