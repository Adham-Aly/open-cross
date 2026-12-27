//! Copying a program together with what lies beside it. Clones where the disk allows it.

use crate::belongs::program_folder;
use crate::names::name_of;
use crate::staging::{CHUNK, Meter, Staging, open_below};
use crate::unpack::unpacked_size;
use crate::{io_error, is_general_place, is_mac_clutter};
use oc_model::*;
use rustix::fs::{AtFlags, CloneFlags, Dir, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

/// The folder that `stage` copies whole for this program, and its size in bytes. None when the program stands alone among
/// things that are none of its business.
pub fn whole_folder(i: &Inspection, home: &Path) -> Result<Option<(PathBuf, u64)>> {
    Ok(beside(i, home, &CancelToken::default())?.map(|c| (c.root, c.bytes)))
}

/// How many bytes `stage` takes on the disk that `dest` is or will be on. Clones take none.
pub fn stage_space(i: &Inspection, home: &Path, dest: &Path) -> Result<u64> {
    if let FileKind::Zip { unpacked, .. } = i.kind {
        return unpacked_size(&i.path, unpacked).map_err(|e| e.about(&i.path));
    }
    let there = dest.ancestors().find_map(|folder| folder.metadata().ok());
    let source = i.path.metadata().map_err(|e| io_error("look at", &i.path, e))?;
    if there.is_some_and(|there| there.dev() == source.dev()) {
        return Ok(0);
    }
    Ok(match i.kind {
        FileKind::Program(_) => match whole_folder(i, home)? {
            Some((_, bytes)) => bytes,
            None => source
                .len()
                .saturating_add(companions(i, i.path.parent(), &CancelToken::default())?.bytes),
        },
        _ => i.size,
    })
}

pub(crate) fn copy_folder(from: &Path, home: &Path, dest: &Path, c: &CancelToken, p: &dyn Progress) -> Result<PathBuf> {
    if is_general_place(from, home) {
        return Err(refused(from, "it is a general place"));
    }
    copy_all(from, dest, c, p)
}

fn copy_all(from: &Path, dest: &Path, c: &CancelToken, p: &dyn Progress) -> Result<PathBuf> {
    Contents::list(from, c)?.copy(dest, c, p)
}

/// A disc is one thing even though it is the root of a volume.
pub(crate) fn copy_disc(
    from: &Path,
    start: Option<&Path>,
    dest: &Path,
    c: &CancelToken,
    p: &dyn Progress,
) -> Result<PathBuf> {
    if !from.is_dir() {
        return Err(OcError::new(
            Code::Internal,
            format!("{} has to be mounted first", from.display()),
        ));
    }
    let dest = copy_all(from, dest, c, p)?;
    let start = start
        .and_then(|s| s.strip_prefix(from).ok())
        .filter(|s| is_plain(s))
        .map(|s| dest.join(s));
    Ok(start.unwrap_or(dest))
}

pub(crate) fn copy_program(
    i: &Inspection,
    home: &Path,
    dest: &Path,
    c: &CancelToken,
    p: &dyn Progress,
) -> Result<PathBuf> {
    let Some(contents) = beside(i, home, c)? else {
        return copy_files(i, dest, c, p);
    };
    let program = real(&i.path)?;
    let inside = program.strip_prefix(&contents.root).map(Path::to_path_buf);
    let inside = inside.map_err(|_| OcError::new(Code::Internal, format!("{} moved", program.display())))?;
    Ok(contents.copy(dest, c, p)?.join(inside))
}

/// Copies the file itself and its companions, and nothing else. A companion that is a folder brings everything in it.
pub(crate) fn copy_files(i: &Inspection, dest: &Path, c: &CancelToken, p: &dyn Progress) -> Result<PathBuf> {
    let (Some(folder), Some(name)) = (i.path.parent(), i.path.file_name().map(Path::new)) else {
        return Err(io_error(
            "open",
            &i.path,
            std::io::Error::from(std::io::ErrorKind::NotFound),
        ));
    };
    // The person chose this file, so a link to it is followed; a companion that is a link was chosen by nobody.
    let chosen = File::open(&i.path).map_err(|e| io_error("open", &i.path, e))?;
    let about = chosen.metadata().map_err(|e| io_error("look at", &i.path, e))?;
    if !about.is_file() {
        return Err(OcError::new(
            Code::Internal,
            format!("{} is not a plain file", i.path.display()),
        ));
    }

    let beside = companions(i, Some(folder), c)?;
    let staging = Staging::new(dest)?;
    let disk = staging.disk()?;
    let size = |device: u64, bytes: u64| if device == disk { 0 } else { bytes };
    staging.check_space(size(about.dev(), about.len()) + size(beside.device, beside.bytes))?;
    let mut meter = Meter::new(&staging, c, p, Step::Copying, about.len() + beside.bytes);
    copy_file(chosen, &staging, name, &i.path, &mut meter)?;
    beside.copy_to(&staging, &mut meter)?;
    meter.finish()?;
    Ok(staging.commit()?.join(name))
}

/// Copies one file or folder to `to`, where nothing is yet. It appears complete or not at all.
pub(crate) fn copy_part(from: &Path, to: &Path, c: &CancelToken, p: &dyn Progress) -> Result<()> {
    if from.is_dir() {
        return copy_all(from, to, c, p).map(drop);
    }
    let name = Path::new(name_of(from));
    let file = File::open(from).map_err(|e| io_error("open", from, e))?;
    let about = file.metadata().map_err(|e| io_error("look at", from, e))?;
    let staging = Staging::new(&to.with_file_name(format!(".{}.part", name.display())))?;
    staging.check_space(if staging.disk()? == about.dev() { 0 } else { about.len() })?;
    let mut meter = Meter::new(&staging, c, p, Step::Copying, about.len());
    copy_file(file, &staging, name, from, &mut meter)?;
    meter.finish()?;
    let aside = staging.commit()?;
    std::fs::rename(aside.join(name), to).map_err(|e| io_error("rename to", to, e))?;
    std::fs::remove_dir(&aside).map_err(|e| io_error("remove", &aside, e))
}

/// What `i` says must travel with it, without the file itself.
fn companions(i: &Inspection, folder: Option<&Path>, c: &CancelToken) -> Result<Contents> {
    let folder = folder.unwrap_or(Path::new("/"));
    let mut beside = Contents::nothing_of(folder)?;
    let mut brought: Vec<&Path> = vec![];
    // Sorted, so that a folder comes before what is in it.
    for companion in BTreeSet::from_iter(&i.companions) {
        let Some(relative) = companion.strip_prefix(folder).ok().filter(|r| is_plain(r)) else {
            tracing::warn!("{} is not beside {}, left out", companion.display(), i.path.display());
            continue;
        };
        if folder.join(relative) == i.path || brought.iter().any(|b| relative.starts_with(b)) {
            continue;
        }
        beside.add(relative, c)?;
        brought.push(relative);
    }
    Ok(beside)
}

fn beside(i: &Inspection, home: &Path, c: &CancelToken) -> Result<Option<Contents>> {
    folder_of(i, home)?.map(|folder| Contents::list(&folder, c)).transpose()
}

/// The folder a program belongs to. An alias of a program counts as the program.
pub(crate) fn folder_of(i: &Inspection, home: &Path) -> Result<Option<PathBuf>> {
    let program = Inspection {
        path: real(&i.path)?,
        ..i.clone()
    };
    Ok(program_folder(&program, home))
}

fn real(path: &Path) -> Result<PathBuf> {
    std::fs::canonicalize(path).map_err(|e| io_error("find", path, e))
}

fn refused(folder: &Path, why: &str) -> OcError {
    OcError::new(Code::FolderTooBig, format!("{} is not copied: {why}", folder.display()))
}

fn is_plain(relative: &Path) -> bool {
    relative.components().next().is_some() && relative.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Plain files and folders below `root`, each folder before what is in it.
struct Contents {
    root: PathBuf,
    fd: OwnedFd,
    device: u64,
    folders: Vec<PathBuf>,
    files: Vec<PathBuf>,
    bytes: u64,
}

impl Contents {
    /// Everything in a folder.
    fn list(root: &Path, cancel: &CancelToken) -> Result<Self> {
        let mut found = Self::nothing_of(root)?;
        found.add_folder(PathBuf::new(), cancel)?;
        Ok(found)
    }

    fn nothing_of(root: &Path) -> Result<Self> {
        let fd = File::open(root).map_err(|e| io_error("open", root, e))?;
        let about = fd.metadata().map_err(|e| io_error("look at", root, e))?;
        Ok(Self {
            root: root.to_path_buf(),
            fd: fd.into(),
            device: about.dev(),
            folders: vec![],
            files: vec![],
            bytes: 0,
        })
    }

    /// Adds one file, or a folder with everything in it, and the folders above it. A link on the way is left out like
    /// everywhere else.
    fn add(&mut self, relative: &Path, cancel: &CancelToken) -> Result<()> {
        let path = self.root.join(relative);
        let stat = match open_below(&self.fd, relative, OFlags::empty()).and_then(rustix::fs::fstat) {
            Ok(stat) => stat,
            Err(Errno::LOOP) => {
                tracing::warn!("{} is a link, left out", path.display());
                return Ok(());
            }
            Err(e) => return Err(io_error("open", &path, e)),
        };
        let above: Vec<_> = relative.ancestors().skip(1).map(Path::to_path_buf).collect();
        self.folders
            .extend(above.into_iter().rev().filter(|f| !f.as_os_str().is_empty()));
        if self.enter(relative.to_path_buf(), &stat) {
            self.add_folder(relative.to_path_buf(), cancel)?;
        }
        Ok(())
    }

    fn add_folder(&mut self, folder: PathBuf, cancel: &CancelToken) -> Result<()> {
        let mut open = vec![folder];
        while let Some(folder) = open.pop() {
            cancel.check()?;
            let here = if folder.as_os_str().is_empty() {
                Path::new(".")
            } else {
                &folder
            };
            let shown = self.root.join(&folder);
            let fail = |e: Errno| io_error("read", &shown, e);
            let fd = open_below(&self.fd, here, OFlags::DIRECTORY).map_err(fail)?;
            for entry in Dir::read_from(&fd).map_err(fail)? {
                let entry = entry.map_err(fail)?;
                let name = entry
                    .file_name()
                    .to_str()
                    .map_err(|_| OcError::new(Code::Internal, format!("a name in {} is not UTF-8", shown.display())))?;
                if name == "." || name == ".." || is_mac_clutter(name) {
                    continue;
                }
                let stat = rustix::fs::statat(&fd, name, AtFlags::SYMLINK_NOFOLLOW)
                    .map_err(|e| io_error("read", &shown.join(name), e))?;
                let path = folder.join(name);
                if self.enter(path.clone(), &stat) {
                    open.push(path);
                }
            }
        }
        Ok(())
    }

    /// Notes one entry, and says whether it is a folder to look into. Links and special files are left out, because a link
    /// can lead anywhere, and so are other volumes.
    fn enter(&mut self, path: PathBuf, stat: &Stat) -> bool {
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::RegularFile => {
                self.bytes = self.bytes.saturating_add(u64::try_from(stat.st_size).unwrap_or(0));
                self.files.push(path);
            }
            FileType::Directory if stat.st_dev as u64 == self.device => {
                self.folders.push(path);
                return true;
            }
            kind => tracing::warn!("{} is left out: {kind:?}", self.root.join(path).display()),
        }
        false
    }

    fn copy(&self, dest: &Path, c: &CancelToken, p: &dyn Progress) -> Result<PathBuf> {
        let staging = Staging::new(dest)?;
        // Otherwise the copy would contain itself.
        if real(staging.dest().parent().unwrap_or(dest))?.starts_with(real(&self.root)?) {
            return Err(refused(&self.root, "it holds the destination"));
        }
        // Clones take no space.
        staging.check_space(if staging.disk()? == self.device { 0 } else { self.bytes })?;
        let mut meter = Meter::new(&staging, c, p, Step::Copying, self.bytes);
        self.copy_to(&staging, &mut meter)?;
        meter.finish()?;
        staging.commit()
    }

    fn copy_to(&self, staging: &Staging, meter: &mut Meter<'_>) -> Result<()> {
        for folder in &self.folders {
            staging.create_folder(folder)?;
        }
        for relative in &self.files {
            let from = self.root.join(relative);
            let file = open_below(&self.fd, relative, OFlags::empty()).map_err(|e| io_error("open", &from, e))?;
            copy_file(file.into(), staging, relative, &from, meter)?;
        }
        Ok(())
    }
}

/// `from` is only for messages.
fn copy_file(mut file: File, to: &Staging, relative: &Path, from: &Path, meter: &mut Meter<'_>) -> Result<()> {
    match rustix::fs::fclonefileat(&file, to.fd(), relative, CloneFlags::NOFOLLOW | CloneFlags::NOOWNERCOPY) {
        Ok(()) => {
            let copy = open_below(to.fd(), relative, OFlags::empty()).map_err(|e| io_error("open", from, e))?;
            make_plain(&copy).map_err(|e| io_error("unlock", from, e))?;
            return meter.add(rustix::fs::fstat(&copy).map_or(0, |s| u64::try_from(s.st_size).unwrap_or(0)));
        }
        // Another disk, or one that cannot clone.
        Err(Errno::XDEV | Errno::NOTSUP | Errno::OPNOTSUPP | Errno::NOSYS) => {}
        Err(Errno::EXIST) => return to.create_file(relative).map(drop),
        Err(e) => return Err(io_error("copy", from, e)),
    }
    let mut copy = to.create_file(relative)?;
    let mut buffer = vec![0; CHUNK];
    loop {
        let n = file.read(&mut buffer).map_err(|e| io_error("read", from, e))?;
        if n == 0 {
            break;
        }
        to.write(&mut copy, &buffer[..n], relative)?;
        meter.add(n as u64)?;
    }
    if let Ok(modified) = file.metadata().and_then(|m| m.modified()) {
        copy.set_modified(modified).map_err(|e| io_error("date", from, e))?;
    }
    Ok(())
}

/// A clone keeps the locks and permissions of its original: it could be neither changed nor deleted.
pub(crate) fn make_plain(copy: &(impl AsFd + AsRawFd)) -> rustix::io::Result<()> {
    const LOCKS: u32 = libc::UF_IMMUTABLE | libc::UF_APPEND;
    let flags = rustix::fs::fstat(copy)?.st_flags;
    if flags & LOCKS != 0 {
        // SAFETY: the descriptor is open for the whole call, and nothing else is passed.
        if unsafe { libc::fchflags(copy.as_raw_fd(), flags & !LOCKS) } != 0 {
            return Err(Errno::from_io_error(&std::io::Error::last_os_error()).unwrap_or(Errno::PERM));
        }
    }
    rustix::fs::fchmod(copy, Mode::from_raw_mode(0o644))
}
