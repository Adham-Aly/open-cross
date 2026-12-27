//! What something is, told while it is still held over the window, and why it cannot be used.

use crate::{App, Core, sync::lock, views::DropLook};
use oc_archive::{Cannot, Choice, Completed, Glance, choose_program, glance};
use oc_model::*;
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

/// Whoever drags something waits no longer for a word about it. A big folder on a slow disk takes more.
const LIMIT: Duration = Duration::from_millis(50);

/// The last thing looked at. Without an answer the look has not ended.
pub(crate) type Last = Option<(PathBuf, Option<DropLook>)>;

/// Endings of the files that can be added, in lower case and without the dot. Folders can be added as well.
pub fn supported_types() -> impl Iterator<Item = &'static str> {
    oc_inspect::SUPPORTED.iter().map(|t| t.ending)
}

impl App {
    /// Quick, and never fails. Works before the engine is there.
    pub fn look(&self, paths: &[String]) -> DropLook {
        let [path] = paths else { return DropLook::Unknown };
        let path = PathBuf::from(path);
        {
            let mut last = lock(&self.core.looks);
            if let Some((_, known)) = last.as_ref().filter(|(p, _)| *p == path) {
                return known.unwrap_or(DropLook::Unknown);
            }
            *last = Some((path.clone(), None));
        }
        let (core, (tell, told)) = (self.core.clone(), mpsc::channel());
        let look = move || {
            let seen = look_of(&core.glance(&path), path.is_dir());
            let mut last = lock(&core.looks);
            if let Some((_, answer)) = last.as_mut().filter(|(p, _)| *p == path) {
                *answer = Some(seen);
            }
            // Nobody may be waiting any more.
            let _ = tell.send(seen);
        };
        if crate::app::spawn("look", look).is_err() {
            return DropLook::Unknown;
        }
        told.recv_timeout(LIMIT).unwrap_or(DropLook::Unknown)
    }
}

fn look_of(g: &Glance, is_folder: bool) -> DropLook {
    match g {
        Glance::Open { is_game: true, .. } => DropLook::Game,
        Glance::Open { .. } => DropLook::App,
        Glance::Install { .. } => DropLook::Installer,
        Glance::Archive | Glance::Several => DropLook::Unknown,
        Glance::Components => DropLook::Components,
        // What it lacks can be added later.
        Glance::Cannot(Cannot::Incomplete(_)) => DropLook::App,
        Glance::Cannot(_) if is_folder => DropLook::UnusableFolder,
        Glance::Cannot(_) => DropLook::UnusableFile,
    }
}

impl Core {
    pub fn glance(&self, path: &Path) -> Glance {
        glance(path, &self.layout().home, &|dll, arch| self.windows_has(dll, arch))
    }

    /// What the program lacks, and which of these files are that.
    pub fn complete(&self, path: &Path, with: &[PathBuf]) -> Result<Completed> {
        oc_archive::complete(path, with, &self.layout().home, &|dll, arch| {
            self.windows_has(dll, arch)
        })
    }

    /// Will Windows have this library, or a component that is added when a program needs it? Without an engine nobody knows,
    /// and then nothing is said to be missing.
    fn windows_has(&self, dll: &str, arch: Arch) -> bool {
        let p = self.place();
        let folder = if arch == Arch::X86 { "syswow64" } else { "system32" };
        let system = p.layout.template(p.engine.id()).join("drive_c/windows").join(folder);
        !system.is_dir()
            || oc_recover::engine_has(dll, arch)
            || oc_help::component_for(dll, arch).is_some()
            || system.join(dll).exists()
    }

    /// The file that is meant by one inside the folder of a program.
    pub fn meant(&self, path: &Path) -> Result<PathBuf> {
        match oc_inspect::supported(path) {
            Some(oc_inspect::Given::Program) if path.is_file() => oc_archive::meant_program(path, &self.layout().home),
            _ => Ok(path.to_owned()),
        }
    }
}

/// The components that Microsoft's installers in it bring, when there is nothing else in it. Not one that is too little known
/// to run by itself: that is an installer like any other.
pub(crate) fn components(path: &Path) -> Result<Vec<String>> {
    let found = if path.is_dir() {
        match choose_program(path, "")? {
            Choice::Components(found) => found,
            _ => Vec::new(),
        }
    } else if oc_inspect::supported(path) == Some(oc_inspect::Given::Program) {
        oc_inspect::redistributable(path)?.into_iter().collect()
    } else {
        Vec::new()
    };
    let known = found.into_iter().filter(|c| !c.commands.is_empty());
    Ok(known.map(|c| c.component).collect())
}

/// `failed`: what reading the file said, which may be more exact.
pub(crate) fn refusal(why: &Cannot, path: &Path, failed: Option<OcError>) -> OcError {
    let code = match why {
        Cannot::MacApp if path.is_dir() && path.extension().is_none_or(|e| e != "app") => Code::MacVersion,
        Cannot::MacApp | Cannot::MacDisk => Code::MacApp,
        Cannot::Shortcut => Code::Shortcut,
        Cannot::OtherSystem => Code::OtherSystem,
        Cannot::StorePackage => Code::UnsupportedStorePackage,
        Cannot::Unfinished => Code::Unfinished,
        Cannot::Library => Code::Library,
        Cannot::Driver => Code::Driver,
        Cannot::NoProgram => Code::NoProgramInFolder,
        Cannot::ForDos => Code::Unsupported16Bit,
        Cannot::ForArm32 => Code::UnsupportedArm32,
        Cannot::Unreadable if path.exists() => Code::Unreadable,
        Cannot::Damaged | Cannot::Unreadable | Cannot::Incomplete(_) | Cannot::Other => {
            return failed
                .unwrap_or_else(|| OcError::new(Code::NotAWindowsFile, format!("{}: {why:?}", path.display())));
        }
    };
    let e = OcError::new(code, format!("{}: {why:?}", path.display())).about(path);
    match failed {
        Some(cause) => e.caused_by(cause),
        None => e,
    }
}
