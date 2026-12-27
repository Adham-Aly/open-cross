use rustix::{
    fd::{AsFd, BorrowedFd, OwnedFd},
    fs::{AtFlags, Dir, FileType, Mode, OFlags, fstat, openat, statat},
    io::Errno,
};
use std::{
    ffi::{CStr, CString},
    io,
};

pub(crate) trait Visitor {
    /// Opens a folder that was found. None leaves it out.
    fn enter(&mut self, parent: BorrowedFd<'_>, name: &CStr) -> io::Result<Option<OwnedFd>>;
    /// Anything that is not a folder.
    fn entry(&mut self, parent: BorrowedFd<'_>, name: &CStr) -> io::Result<()>;
    /// Everything in the folder has been visited.
    fn leave(&mut self, parent: BorrowedFd<'_>, name: &CStr) -> io::Result<()>;
}

/// Opens a folder in `parent`; a link in its place is refused.
pub(crate) fn open_child(parent: BorrowedFd<'_>, name: &CStr) -> rustix::io::Result<OwnedFd> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    openat(parent, name, flags, Mode::empty())
}

/// The names in a folder without `.` and `..`, or None when there are more than `limit`.
pub(crate) fn names(folder: BorrowedFd<'_>, limit: usize) -> io::Result<Option<Vec<CString>>> {
    let mut names = Vec::new();
    for entry in Dir::read_from(folder)? {
        let name = entry?.file_name().to_owned();
        if name.as_c_str() == c"." || name.as_c_str() == c".." {
            continue;
        }
        if names.len() == limit {
            return Ok(None);
        }
        names.push(name);
    }
    Ok(Some(names))
}

/// Visits everything below `top`. Works at any depth with a handful of open files: only the current folder is open, and the
/// way back up is checked against the folder we came from. Never leaves the disk `top` is on.
pub(crate) fn walk(top: OwnedFd, visitor: &mut dyn Visitor) -> io::Result<()> {
    struct Level {
        name: CString,
        identity: (libc::dev_t, libc::ino_t),
        folders: Vec<CString>,
    }
    let identity = |folder: BorrowedFd<'_>| fstat(folder).map(|s| (s.st_dev, s.st_ino));
    let mut here = top;
    let first = identity(here.as_fd())?;
    let mut levels = vec![Level {
        name: c".".into(),
        identity: first,
        folders: visit_entries(here.as_fd(), visitor)?,
    }];
    while let Some(level) = levels.last_mut() {
        if let Some(name) = level.folders.pop() {
            let Some(folder) = visitor.enter(here.as_fd(), &name)? else {
                continue;
            };
            let identity = identity(folder.as_fd())?;
            if identity.0 != first.0 {
                return Err(Errno::XDEV.into());
            }
            levels.push(Level {
                name,
                identity,
                folders: visit_entries(folder.as_fd(), visitor)?,
            });
            here = folder;
        } else if let Some(done) = levels.pop()
            && let Some(parent) = levels.last()
        {
            let up = open_child(here.as_fd(), c"..")?;
            if identity(up.as_fd())? != parent.identity {
                return Err(io::Error::other("a folder was moved while it was being read"));
            }
            here = up;
            visitor.leave(here.as_fd(), &done.name)?;
        }
    }
    Ok(())
}

/// Visits what is no folder and returns the folders.
fn visit_entries(folder: BorrowedFd<'_>, visitor: &mut dyn Visitor) -> io::Result<Vec<CString>> {
    let mut folders = Vec::new();
    // Read to the end first: removing entries while reading makes the system skip some.
    for name in names(folder, usize::MAX)?.unwrap_or_default() {
        match statat(folder, &name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(s) if FileType::from_raw_mode(s.st_mode) == FileType::Directory => folders.push(name),
            Ok(_) => visitor.entry(folder, &name)?,
            Err(Errno::NOENT) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(folders)
}
