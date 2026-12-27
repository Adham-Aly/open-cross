//! Archive and folder staging, disc images, and choosing the main program of a folder.
//!
//! Everything read here is untrusted: zips, folders and discs come from anywhere. Files are only ever created inside a
//! new folder that is held open, so nothing a zip or folder contains can lead a write out of it.

mod addition;
mod belongs;
mod choose;
mod complete;
mod components;
mod disc;
mod folder;
mod further;
mod glance;
mod letters;
mod lha;
mod names;
mod notes;
mod output;
mod packed;
mod password;
mod places;
mod plan;
mod rar;
mod setups;
mod seven;
mod staging;
mod store;
mod unpack;
mod unzip;

use oc_model::*;
use password::NobodyThere;
use std::path::{Path, PathBuf};

pub use addition::{Addition, Placed, Receiver, as_files, root_of, sort_addition};
pub use choose::{Choice, OwnProgram, Pick, about_program, choose_program, offered, own_programs, programs_to_pick};
pub use complete::{Completed, complete, lay};
pub use components::redistributables;
pub use disc::{Mounted, disc_start, mount, unmount};
pub use folder::{stage_space, whole_folder};
pub use further::further_programs;
pub use glance::{Cannot, Glance, glance, meant_program};
pub use names::Purpose;
pub use notes::{Start, noted_start};
pub use password::{AskPassword, Password};
pub use places::is_general_place;
pub use setups::{SetupFile, setup_files};
pub use store::{Store, store_beside, store_of};
pub use unpack::without_other_parts;

/// Copies or unpacks what must travel. Returns the start file, or the folder when it is not known yet.
/// `home` is `Layout::home`: a folder that is a general place is never copied whole.
///
/// `dest` must not exist yet, or be an empty folder; no part of its path may be a symbolic link. It appears complete or
/// not at all, and holds nothing but folders and plain files.
///
/// | Kind | What is copied |
/// |---|---|
/// | Zip, also 7-Zip, RAR and LHA | Everything in it; that of the inner one when it only holds another archive |
/// | Folder, or a mounted disc | Everything in it |
/// | Program | The folder it belongs to when `whole_folder` finds one, else the file and its companions |
/// | Installer | The file and its companions |
///
/// A companion that is a folder brings everything in it.
/// Symbolic links inside a folder, sockets and other volumes mounted in it are left out.
///
/// Nobody is asked for the password of an archive: `stage_locked` does that.
pub fn stage(i: &Inspection, home: &Path, dest: &Path, c: &CancelToken, p: &dyn Progress) -> Result<PathBuf> {
    stage_locked(i, home, dest, c, p, &NobodyThere)
}

/// `stage`, which asks for the password of a locked archive until it is right, before anything is written.
pub fn stage_locked(
    i: &Inspection,
    home: &Path,
    dest: &Path,
    c: &CancelToken,
    p: &dyn Progress,
    ask: &dyn AskPassword,
) -> Result<PathBuf> {
    match &i.kind {
        FileKind::Zip { .. } => unpack::unpack(&i.path, dest, c, p, ask).map_err(|e| e.about(&i.path)),
        FileKind::Folder => folder::copy_folder(&i.path, home, dest, c, p),
        FileKind::Disc { start } => folder::copy_disc(&i.path, start.as_deref(), dest, c, p),
        FileKind::Program(_) => folder::copy_program(i, home, dest, c, p),
        FileKind::Installer { .. } => folder::copy_files(i, dest, c, p),
    }
}

/// A failed file operation, in words the person can use.
fn io_error(doing: &str, path: &Path, e: impl Into<std::io::Error>) -> OcError {
    use std::io::ErrorKind::*;
    let e = e.into();
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned();
    let detail = format!("{doing} {}: {e}", path.display());
    let error = match e.kind() {
        NotFound => OcError::new(Code::NotFound, detail).with("name", name),
        StorageFull | QuotaExceeded => OcError::new(Code::DiskFull, detail),
        PermissionDenied => {
            OcError::new(Code::Internal, detail).with("hint", format!("macOS did not allow access to “{name}”."))
        }
        _ => OcError::new(Code::Internal, detail).with("hint", format!("“{name}” could not be copied.")),
    };
    error.caused_by(e)
}

/// What Finder leaves behind on other systems' disks and in zips. It is never part of a Windows program.
fn is_mac_clutter(name: &str) -> bool {
    const NAMES: [&str; 7] = [
        "__MACOSX",
        "Icon\r", // the picture of a folder
        ".DS_Store",
        ".Spotlight-V100",
        ".Trashes",
        ".fseventsd",
        ".TemporaryItems",
    ];
    name.starts_with("._") || NAMES.contains(&name)
}
