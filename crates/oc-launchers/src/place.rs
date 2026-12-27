//! Where launchers lie: finding, naming, moving into place and deleting.

use crate::{bundle, bundle::Contents, services};
use oc_bottles::safe_fs;
use oc_model::*;
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use std::{
    fs,
    io::{self, Write},
};

/// A bundle that is ours.
pub struct Launcher {
    pub path: PathBuf,
    pub file: LauncherFile,
}

/// People sort their apps into folders. Deeper than this nobody does.
const DEPTH: u32 = 3;

/// Every launcher in the launchers folder and in the bottles, whether or not its program still exists.
pub fn all(l: &Layout) -> Result<Vec<Launcher>> {
    let mut found = Vec::new();
    collect(&l.launchers, DEPTH, &mut found)?;
    for name in entries(&l.bottles())?
        .iter()
        .filter_map(|e| e.file_name().into_string().ok())
    {
        if let Ok(id) = name.parse() {
            collect(&l.hidden_launchers(id), 0, &mut found)?;
        }
    }
    Ok(found)
}

fn collect(folder: &Path, depth: u32, found: &mut Vec<Launcher>) -> Result<()> {
    for entry in entries(folder)? {
        // The type of the entry itself: a link is not a folder, wherever it leads.
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let path = entry.path();
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")) {
            found.extend(bundle::owner(&path).map(|file| Launcher { path, file }));
        } else if depth > 0
            // What an interrupted call left, see `Work`.
            && !entry.file_name().as_encoded_bytes().starts_with(b".")
            && let Err(e) = collect(&path, depth - 1, found)
        {
            tracing::warn!("launchers in a folder were not looked at: {e}");
        }
    }
    Ok(())
}

/// In the order of their names. Nothing when there is no such folder.
fn entries(folder: &Path) -> Result<Vec<fs::DirEntry>> {
    let read = || fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>();
    match read() {
        Ok(mut entries) => {
            entries.sort_by_key(fs::DirEntry::file_name);
            Ok(entries)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(failed("read", folder, e)),
    }
}

/// Did the program get another name, and does the bundle still have the one we gave it? A name the user chose stays.
pub fn follows_program(path: &Path, contents: &Contents) -> bool {
    let (Some(stem), Some(old)) = (path.file_stem().and_then(|s| s.to_str()), bundle::name_in(path)) else {
        return false;
    };
    let (old, new) = (safe_name(&old), contents.file_name());
    let ours = |rest: &str| rest.is_empty() || rest.strip_prefix(' ').is_some_and(|n| n.parse::<u32>().is_ok());
    old != new && stem != new && stem.strip_prefix(old.as_str()).is_some_and(ours)
}

/// Moves a bundle to `<folder>/<name>.app`, or to `<name> 2.app` and so on when something else has that name.
/// The disk decides whether two names are the same, so upper and lower case are treated as Finder does.
pub fn move_to_free_name(bundle: &Path, folder: &Path, name: &str) -> Result<PathBuf> {
    let mut number = 1u32;
    loop {
        let to = folder.join(if number == 1 {
            format!("{name}.app")
        } else {
            format!("{name} {number}.app")
        });
        let moved = if same_file(bundle, &to) {
            fs::rename(bundle, &to) // only upper and lower case differ
        } else {
            renameat_with(CWD, bundle, CWD, &to, RenameFlags::NOREPLACE).map_err(io::Error::from)
        };
        match moved {
            Ok(()) => return Ok(to),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => number += 1,
            Err(e) => return Err(failed("move a launcher to", &to, e)),
        }
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((fs::symlink_metadata(a), fs::symlink_metadata(b)), (Ok(a), Ok(b)) if (a.dev(), a.ino()) == (b.dev(), b.ino()))
}

pub fn create_folder(folder: &Path) -> Result<()> {
    fs::create_dir_all(folder).map_err(|e| failed("create", folder, e))
}

/// Where the launchers of one program are made and deleted, out of sight, because a bundle that is only half there would
/// not be recognised as ours. It goes with everything in it, also what an interrupted call left.
pub struct Work<'a> {
    l: &'a Layout,
    program: ProgramId,
    /// The program's folder in `work/`.
    folder: PathBuf,
    /// Its hidden folder among the launchers, used when those are on another disk: only within one disk does a bundle
    /// move in one step.
    beside: PathBuf,
}

impl<'a> Work<'a> {
    /// The folders themselves are made when something is put into them.
    pub fn new(l: &'a Layout, program: ProgramId) -> Result<Self> {
        let work = Self {
            l,
            program,
            folder: l.work(JobId(program.0)),
            beside: l.launchers.join(format!(".{program}.partial")),
        };
        work.clear()?;
        Ok(work)
    }

    /// Writes a file of our own to `place`, in the support folder, in one step.
    pub fn put(&self, content: &[u8], modified: SystemTime, place: &Path) -> Result<()> {
        create_folder(&self.folder)?;
        let new = self.folder.join("new");
        let write = || {
            let mut file = fs::File::create(&new)?;
            file.write_all(content)?;
            file.set_modified(modified)?;
            file.sync_all()?;
            fs::rename(&new, place)
        };
        write().map_err(|e| failed("write", place, e))
    }

    /// A complete, signed bundle that can be moved to `place`.
    pub fn make(&self, contents: &Contents, place: &Path) -> Result<PathBuf> {
        self.clear()?;
        let new = self.folder_for(place)?.join("new.app");
        contents.write(&new)?;
        Ok(new)
    }

    /// Makes a bundle and puts it where `old` is, in one step.
    pub fn replace(&self, old: &Path, contents: &Contents) -> Result<()> {
        let new = self.make(contents, old)?;
        let swap =
            || renameat_with(CWD, &new, CWD, old, RenameFlags::EXCHANGE).map_err(|e| failed("replace", old, e.into()));
        swap()?;
        if self.is_ours(&new) {
            return Ok(());
        }
        swap()?;
        Err(foreign(old))
    }

    /// Deletes a launcher.
    pub fn discard(&self, launcher: &Path) -> Result<()> {
        self.clear()?;
        let old = self.folder_for(launcher)?.join("old.app");
        services::forget(launcher);
        match fs::rename(launcher, &old) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            moved => moved.map_err(|e| failed("remove", launcher, e))?,
        }
        if !self.is_ours(&old) {
            renameat_with(CWD, &old, CWD, launcher, RenameFlags::NOREPLACE)
                .map_err(|e| failed("put back", launcher, e.into()))?;
            return Err(foreign(launcher));
        }
        self.clear()
    }

    /// Asked again once a bundle is out of everybody's reach: since it was found, something else may have taken its place.
    fn is_ours(&self, bundle: &Path) -> bool {
        bundle::owner(bundle).is_some_and(|file| file.program == self.program)
    }

    /// The one of our two folders that is on the disk of `place`.
    fn folder_for(&self, place: &Path) -> Result<&Path> {
        let disk = |folder: &Path| {
            let about = fs::metadata(folder).map_err(|e| failed("look at", folder, e))?;
            Ok(about.dev())
        };
        let launchers = &self.l.launchers;
        let folder = if !place.starts_with(launchers) || disk(launchers)? == disk(&self.l.support)? {
            &self.folder
        } else {
            require_apfs(launchers)?;
            &self.beside
        };
        create_folder(folder)?;
        Ok(folder)
    }

    fn clear(&self) -> Result<()> {
        safe_fs::remove_tree(&self.folder)?;
        safe_fs::remove_tree(&self.beside)
    }
}

impl Drop for Work<'_> {
    fn drop(&mut self) {
        if let Err(e) = self.clear() {
            tracing::warn!("{e}");
        }
    }
}

/// Other file systems cannot exchange two bundles in one step, and on some no signature is valid.
fn require_apfs(folder: &Path) -> Result<()> {
    let disk = rustix::fs::statfs(folder).map_err(|e| failed("look at", folder, e.into()))?;
    if disk.f_fstypename.map(|c| c as u8).starts_with(b"apfs\0") {
        return Ok(());
    }
    Err(OcError::new(
        Code::NotApfs,
        format!("{} is on another file system", folder.display()),
    ))
}

fn foreign(path: &Path) -> OcError {
    OcError::new(
        Code::Internal,
        format!("{} is not ours any more and stays", path.display()),
    )
}

pub fn failed(what: &str, path: &Path, e: io::Error) -> OcError {
    let code = if e.kind() == io::ErrorKind::StorageFull {
        Code::DiskFull
    } else {
        Code::Internal
    };
    OcError::new(code, format!("could not {what} {}: {e}", path.display())).caused_by(e)
}
