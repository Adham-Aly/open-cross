//! For everything inside a tree or a files folder, which programs control. They may put links, pipes, locked files or
//! endlessly nested folders there, and we run outside their sandbox. So nothing here ever follows a link.
//!
//! Paths are absolute, without `..`, and their roots are real: a link in any component gives `bad-data`.

use crate::{
    failure::{At, bad_data, if_there, internal},
    walk::{self, Visitor},
};
use oc_model::{Code, OcError, Result};
use rustix::{
    fd::{AsFd, OwnedFd},
    fs::{Access, AtFlags, CloneFlags, Mode, OFlags, RenameFlags, Stat, accessat, openat, statat, unlinkat},
    io::Errno,
};
use std::{
    collections::HashSet,
    ffi::{CStr, CString, OsStr, OsString},
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, BorrowedFd},
        unix::ffi::{OsStrExt, OsStringExt},
    },
    path::{Component, Path, PathBuf},
};

/// More entries than this in one folder are not worth the memory.
const LIST_LIMIT: usize = 200_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// The link itself, whatever it points to.
    Link,
    /// A pipe, a socket or a device.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metadata {
    pub kind: Kind,
    pub size: u64,
    /// Seconds since 1970.
    pub modified: u64,
}

impl From<&Stat> for Metadata {
    fn from(s: &Stat) -> Self {
        let kind = match s.st_mode & libc::S_IFMT {
            libc::S_IFREG => Kind::File,
            libc::S_IFDIR => Kind::Folder,
            libc::S_IFLNK => Kind::Link,
            _ => Kind::Other,
        };
        Self {
            kind,
            size: s.st_size.try_into().unwrap_or(0),
            modified: s.st_mtime.try_into().unwrap_or(0),
        }
    }
}

/// Regular files only; never waits on a pipe. The caller limits how much it reads, or uses `read`.
pub fn open_read(path: &Path) -> Result<File> {
    open_file(path, OFlags::RDONLY)
}

/// The whole file, or `bad-data` when it has more than `limit` bytes.
pub fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open_read(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .at("read", path)?;
    if bytes.len() as u64 > limit {
        return Err(bad_data(path, format!("larger than {limit} bytes")));
    }
    Ok(bytes)
}

/// The path of a regular file with the letters it has on the disk. One can be asked for in others: small ones, or "ö" as two.
pub fn as_on_disk(path: &Path) -> Result<PathBuf> {
    let real = rustix::fs::getpath(open_read(path)?).at("find", path)?;
    Ok(OsString::from_vec(real.into_bytes()).into())
}

/// Creates or empties a regular file.
pub fn create(path: &Path) -> Result<File> {
    let file = open_file(path, OFlags::WRONLY | OFlags::CREATE)?;
    file.set_len(0).at("empty", path)?;
    Ok(file)
}

fn open_file(path: &Path, flags: OFlags) -> Result<File> {
    let flags = flags | OFlags::NOFOLLOW_ANY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
    let file = File::from(rustix::fs::open(checked(path)?, flags, Mode::from_raw_mode(0o644)).at("open", path)?);
    if !file.metadata().at("read", path)?.is_file() {
        return Err(bad_data(path, "not a regular file"));
    }
    Ok(file)
}

/// Creates the folder and those above it, as far as they are missing.
pub fn create_dir_all(path: &Path) -> Result<()> {
    match open_folder(path) {
        Err(e) if e.code == Code::NotFound => {}
        found => return found.map(drop),
    }
    let (parent, name) = split(path)?;
    create_dir_all(parent)?;
    match rustix::fs::mkdirat(open_folder(parent)?, name, Mode::from_raw_mode(0o755)) {
        Ok(()) | Err(Errno::EXIST) => open_folder(path).map(drop),
        Err(e) => Err(e).at("create", path),
    }
}

/// What is at `path` itself, None when nothing is. A link further up gives `bad-data`.
pub fn metadata(path: &Path) -> Result<Option<Metadata>> {
    Ok(stat(path)?.as_ref().map(Metadata::from))
}

/// The same with everything the system knows.
pub(crate) fn stat(path: &Path) -> Result<Option<Stat>> {
    let Some((parent, name)) = if_there(open_parent(path))? else {
        return Ok(None);
    };
    look(&parent, &name).at("read", path)
}

/// Is a file or folder there, reached without any link?
pub fn exists(path: &Path) -> bool {
    matches!(metadata(path), Ok(Some(m)) if matches!(m.kind, Kind::File | Kind::Folder))
}

/// The names in a folder, sorted. Leaves out names that are not UTF-8: no path of ours can hold them.
pub fn list(folder: &Path) -> Result<Vec<(String, Kind)>> {
    let fd = open_folder(folder)?;
    let names = walk::names(fd.as_fd(), LIST_LIMIT).at("list", folder)?;
    let Some(names) = names else {
        return Err(bad_data(folder, format!("more than {LIST_LIMIT} entries")));
    };
    let mut entries = Vec::with_capacity(names.len());
    for name in names {
        // None: gone again, because programs may be running.
        if let Some(stat) = look(&fd, &name).at("read", folder)?
            && let Ok(name) = name.into_string()
        {
            entries.push((name, Metadata::from(&stat).kind));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(entries)
}

/// Moves a file, folder or link to another place on the same disk, also a locked one. Fails when something is at `to`
/// already.
pub fn rename(from: &Path, to: &Path) -> Result<()> {
    let (from_parent, from_name) = open_parent(from)?;
    let (to_parent, to_name) = open_parent(to)?;
    let doing = format!("move {} to", from.display());
    let rename = || {
        let flags = RenameFlags::NOREPLACE;
        match rustix::fs::renameat_with(&from_parent, &from_name, &to_parent, &to_name, flags) {
            // exFAT cannot check it in the same step.
            Err(Errno::NOTSUP) if look(&to_parent, &to_name)?.is_none() => {
                rustix::fs::renameat(&from_parent, &from_name, &to_parent, &to_name)
            }
            renamed => renamed,
        }
    };
    unlocking(from_parent.as_fd(), &from_name, rename).at(&doing, to)
}

/// Two folders on the same disk get each other's place in one step.
pub(crate) fn swap(a: &Path, b: &Path) -> Result<()> {
    let ((a_parent, a_name), (b_parent, b_name)) = (open_parent(a)?, open_parent(b)?);
    let swapped = rustix::fs::renameat_with(&a_parent, &a_name, &b_parent, &b_name, RenameFlags::EXCHANGE);
    swapped
        .map_err(io::Error::from)
        .at(&format!("swap {} with", a.display()), b)
}

/// Copies one regular file in, as a clone where the disk can. `from` is ours or the person's own choice and may be behind a
/// link. The copy can be written to. Never replaces anything: false when something is at `to` already.
pub fn copy_in(from: &Path, to: &Path) -> Result<bool> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
    let source = File::from(rustix::fs::open(from, flags, Mode::empty()).at("open", from)?);
    if !source.metadata().at("read", from)?.is_file() {
        return Err(bad_data(from, "not a regular file"));
    }
    let (parent, name) = open_parent(to)?;
    match copy(&source, &parent, &name) {
        Ok(()) => Ok(true),
        // Also a link that leads nowhere.
        Err(e) if matches!(e.raw_os_error(), Some(libc::EEXIST | libc::ELOOP)) => Ok(false),
        Err(e) => Err(e).at("copy a file to", to),
    }
}

/// Fails when `name` is there, also as a link.
fn copy(source: &File, parent: &OwnedFd, name: &CStr) -> io::Result<()> {
    // From <sys/clonefile.h>: CLONE_NOFOLLOW_ANY. Without it the clone would appear where a dangling link points.
    let flags = CloneFlags::NOOWNERCOPY | CloneFlags::from_bits_retain(0x0008);
    match rustix::fs::fclonefileat(source, parent, name, flags) {
        // Another disk, or one that cannot clone.
        Err(Errno::XDEV | Errno::NOTSUP | Errno::INVAL) => copy_bytes(source, parent, name),
        Err(e) => Err(e.into()),
        Ok(()) => make_changeable(parent.as_fd(), name),
    }
}

/// Copies one regular file, as a clone where the disk can, in place of the file or link at `to`. That is the old one or the
/// new one at any moment. The copy keeps the time of the last change and can be written to.
pub(crate) fn copy_over(from: &Path, to: &Path) -> Result<()> {
    let source = match open_read(from) {
        Err(e) if is_refused(&e) => {
            let (parent, name) = open_parent(from)?;
            make_changeable(parent.as_fd(), &name).at("unlock", from)?;
            open_read(from)?
        }
        source => source?,
    };
    put(to, |parent, name| copy(&source, parent, name))
}

/// Writes a file in place of the file or link at `to`. That is the old one or the new one at any moment.
pub(crate) fn write_over(to: &Path, bytes: &[u8]) -> Result<()> {
    put(to, |parent, name| {
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut file = File::from(openat(parent, name, flags, Mode::from_raw_mode(0o644))?);
        file.write_all(bytes)?;
        file.sync_all()
    })
}

/// What `copy_over` and `write_over` make their files as. One that a killed process left is used up by the next.
pub(crate) const UNFINISHED: &CStr = c".opencross-unfinished";

fn put(to: &Path, make: impl FnOnce(&OwnedFd, &CStr) -> io::Result<()>) -> Result<()> {
    let (parent, name) = open_parent(to)?;
    let made = remove_entry(parent.as_fd(), UNFINISHED, AtFlags::empty())
        .map_err(io::Error::from)
        .and_then(|()| make(&parent, UNFINISHED))
        .and_then(|()| {
            let rename = || rustix::fs::renameat(&parent, UNFINISHED, &parent, &name);
            Ok(unlocking(parent.as_fd(), &name, rename)?)
        });
    if made.is_err() {
        let _ = unlinkat(&parent, UNFINISHED, AtFlags::empty());
    }
    made.at("write", to)
}

/// Was it a missing right, and not something else, that made it fail?
pub(crate) fn is_refused(e: &OcError) -> bool {
    let cause = std::error::Error::source(e).and_then(|e| e.downcast_ref::<io::Error>());
    cause.is_some_and(|e| e.kind() == io::ErrorKind::PermissionDenied)
}

fn copy_bytes(source: &File, parent: &OwnedFd, name: &CStr) -> io::Result<()> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let target = openat(parent, name, flags, Mode::from_raw_mode(0o644))?;
    // SAFETY: both descriptors are open for the whole call, and a null state is allowed.
    let result = unsafe {
        libc::fcopyfile(
            source.as_raw_fd(),
            target.as_raw_fd(),
            std::ptr::null_mut(),
            libc::COPYFILE_DATA,
        )
    };
    let error = match result {
        0 => match source
            .metadata()
            .and_then(|m| m.modified())
            .and_then(|at| File::from(target).set_modified(at))
        {
            Ok(()) => return Ok(()),
            Err(e) => e,
        },
        _ => io::Error::last_os_error(),
    };
    let _ = unlinkat(parent, name, AtFlags::empty());
    Err(error)
}

/// Like `copy_in`, under the first free name of `name.txt`, `name 2.txt`, `name 3.txt` and so on. Returns the copy's path.
pub fn copy_in_beside(from: &Path, folder: &Path, name: &str) -> Result<PathBuf> {
    if !is_plain_name(name) {
        return Err(internal(format!("{name:?} is not a file name")));
    }
    for to in numbered(name).map(|name| folder.join(name)) {
        if copy_in(from, &to)? {
            return Ok(to);
        }
    }
    Err(internal(format!("no free name for {name:?} in {}", folder.display())))
}

/// `name.txt`, `name 2.txt`, `name 3.txt` and so on, for as long as anybody could want.
pub(crate) fn numbered(name: &str) -> impl Iterator<Item = String> {
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    let others = (2..=9_999).map(move |n| format!("{stem} {n}{extension}"));
    std::iter::once(name.to_owned()).chain(others)
}

/// Makes `at` a link to `target`, which nobody checks or follows. Replaces a link or an empty folder. Anything else stays,
/// and the answer is false.
pub fn link(target: &Path, at: &Path) -> Result<bool> {
    let (parent, name) = open_parent(at)?;
    if let Some(stat) = look(&parent, &name).at("read", at)? {
        let removed = match Metadata::from(&stat).kind {
            Kind::Link => {
                let old = rustix::fs::readlinkat(&parent, &name, Vec::new()).at("read", at)?;
                if old.as_bytes() == target.as_os_str().as_bytes() {
                    return Ok(true);
                }
                remove_entry(parent.as_fd(), &name, AtFlags::empty())
            }
            Kind::Folder => remove_entry(parent.as_fd(), &name, AtFlags::REMOVEDIR),
            Kind::File | Kind::Other => return Ok(false),
        };
        match removed {
            Err(Errno::NOTEMPTY) => return Ok(false),
            removed => removed.at("replace", at)?,
        }
    }
    rustix::fs::symlinkat(target, &parent, &name).at("create", at)?;
    Ok(true)
}

/// Removes one file or link; never a folder. Succeeds when nothing is there.
pub fn remove(path: &Path) -> Result<()> {
    let Some((parent, name)) = if_there(open_parent(path))? else {
        return Ok(());
    };
    match look(&parent, &name).at("read", path)? {
        None => Ok(()),
        Some(stat) if Metadata::from(&stat).kind == Kind::Folder => {
            Err(internal(format!("{} is a folder and was not removed", path.display())))
        }
        Some(_) => remove_entry(parent.as_fd(), &name, AtFlags::empty()).at("remove", path),
    }
}

/// Removes a folder when it is empty. True when it is gone.
pub fn remove_empty_folder(path: &Path) -> Result<bool> {
    let Some((parent, name)) = if_there(open_parent(path))? else {
        return Ok(true);
    };
    match look(&parent, &name).at("read", path)? {
        None => return Ok(true),
        Some(stat) if Metadata::from(&stat).kind != Kind::Folder => return Ok(false),
        Some(_) => {}
    }
    match remove_entry(parent.as_fd(), &name, AtFlags::REMOVEDIR) {
        Err(Errno::NOTEMPTY) => Ok(false),
        removed => removed.at("remove", path).map(|()| true),
    }
}

/// Removes a folder with everything in it, or a single file or link. Removes links themselves, never what they point to,
/// and stops at another disk mounted inside. Copes with locked and unreadable entries. Succeeds when nothing is there.
pub fn remove_tree(path: &Path) -> Result<()> {
    /// Programs that are still ending may add files while we work.
    const ATTEMPTS: u32 = 10;

    let Some((parent, name)) = if_there(open_parent(path))? else {
        return Ok(());
    };
    for _ in 0..ATTEMPTS {
        let Some(stat) = look(&parent, &name).at("read", path)? else {
            return Ok(());
        };
        if Metadata::from(&stat).kind != Kind::Folder {
            return remove_entry(parent.as_fd(), &name, AtFlags::empty()).at("remove", path);
        }
        if stat.st_dev != rustix::fs::fstat(&parent).at("read", path)?.st_dev {
            return Err(Errno::XDEV).at("remove", path);
        }
        if let Some(top) = Remove.enter(parent.as_fd(), &name).at("open", path)? {
            walk::walk(top, &mut Remove).at("remove the contents of", path)?;
        }
        match remove_entry(parent.as_fd(), &name, AtFlags::REMOVEDIR) {
            Err(Errno::NOTEMPTY) => {}
            removed => return removed.at("remove", path),
        }
    }
    Err(Errno::NOTEMPTY).at("remove", path)
}

struct Remove;
impl Visitor for Remove {
    fn enter(&mut self, parent: BorrowedFd<'_>, name: &CStr) -> io::Result<Option<OwnedFd>> {
        let folder = match walk::open_child(parent, name) {
            Err(Errno::NOENT) => return Ok(None),
            Err(Errno::ACCESS | Errno::PERM) => {
                make_changeable(parent, name)?;
                walk::open_child(parent, name)?
            }
            folder => folder?,
        };
        let stat = rustix::fs::fstat(&folder)?;
        if stat.st_mode & 0o700 != 0o700 || stat.st_flags & LOCKED != 0 {
            // By its name: without the right to search the folder, even `.` in it is out of reach.
            make_changeable(parent, name)?;
        }
        Ok(Some(folder))
    }
    fn entry(&mut self, parent: BorrowedFd<'_>, name: &CStr) -> io::Result<()> {
        Ok(remove_entry(parent, name, AtFlags::empty())?)
    }
    fn leave(&mut self, parent: BorrowedFd<'_>, name: &CStr) -> io::Result<()> {
        match remove_entry(parent, name, AtFlags::REMOVEDIR) {
            // Something new appeared in it: the next attempt finds it.
            Err(Errno::NOTEMPTY) => Ok(()),
            removed => Ok(removed?),
        }
    }
}

/// Removes one entry, also a locked one. Fine when it is gone already.
fn remove_entry(parent: BorrowedFd<'_>, name: &CStr, flags: AtFlags) -> rustix::io::Result<()> {
    match unlocking(parent, name, || unlinkat(parent, name, flags)) {
        Err(Errno::NOENT) => Ok(()),
        removed => removed,
    }
}

/// Does something with an entry. When that is refused, unlocks it and the folder it is in, and tries once more.
fn unlocking(parent: BorrowedFd<'_>, name: &CStr, work: impl Fn() -> rustix::io::Result<()>) -> rustix::io::Result<()> {
    match work() {
        Err(Errno::ACCESS | Errno::PERM) => {
            let _ = make_changeable(parent, name);
            let _ = make_changeable(parent, c".");
            work()
        }
        done => done,
    }
}

/// The space that everything in a folder takes on the disk. Links count as themselves; folders that cannot be read and other
/// disks count as nothing. Files that are clones of each other share their space, so they count once.
pub fn folder_size(path: &Path) -> Result<u64> {
    let mut size = Size::default();
    size.add(path)?;
    Ok(size.bytes)
}

/// Adds up folders that may have clones in common.
#[derive(Default)]
pub(crate) struct Size {
    bytes: u64,
    counted: HashSet<(libc::dev_t, u64)>,
}

impl Size {
    /// Returns what this folder takes beside those that were added before.
    pub fn add(&mut self, path: &Path) -> Result<u64> {
        let before = self.bytes;
        walk::walk(open_folder(path)?, self).at("measure", path)?;
        Ok(self.bytes - before)
    }
}

impl Visitor for Size {
    fn enter(&mut self, parent: BorrowedFd<'_>, name: &CStr) -> io::Result<Option<OwnedFd>> {
        let Ok(folder) = walk::open_child(parent, name) else {
            return Ok(None);
        };
        // Without the right to search it there is nothing to see, and no way back up.
        let there = rustix::fs::fstat(parent)?.st_dev;
        Ok(statat(&folder, c"..", AtFlags::empty())
            .is_ok_and(|up| up.st_dev == there)
            .then_some(folder)
            .filter(|f| rustix::fs::fstat(f).is_ok_and(|s| s.st_dev == there)))
    }
    fn entry(&mut self, parent: BorrowedFd<'_>, name: &CStr) -> io::Result<()> {
        if let Some(stat) = look(parent, name)?
            && clone_id(parent, name).is_none_or(|id| self.counted.insert((stat.st_dev, id)))
        {
            self.bytes = self.bytes.saturating_add(Metadata::from(&stat).size);
        }
        Ok(())
    }
    fn leave(&mut self, _: BorrowedFd<'_>, _: &CStr) -> io::Result<()> {
        Ok(())
    }
}

/// The same number for all files that still share their contents since one was cloned from the other. None on disks that do
/// not say.
fn clone_id(parent: BorrowedFd<'_>, name: &CStr) -> Option<u64> {
    /// What the system fills in: its length, then the attribute, without a gap.
    #[repr(C, packed(4))]
    struct Answer {
        length: u32,
        id: u64,
    }
    let mut wanted = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: 0,
        volattr: 0,
        dirattr: 0,
        fileattr: 0,
        forkattr: libc::ATTR_CMNEXT_CLONEID,
    };
    let mut answer = Answer { length: 0, id: 0 };
    // SAFETY: both structures live through the call and have the form it expects, and the size given is the answer's.
    let result = unsafe {
        libc::getattrlistat(
            parent.as_raw_fd(),
            name.as_ptr(),
            (&raw mut wanted).cast(),
            (&raw mut answer).cast(),
            size_of::<Answer>(),
            libc::c_ulong::from(libc::FSOPT_NOFOLLOW | libc::FSOPT_ATTR_CMN_EXTENDED),
        )
    };
    let id = answer.id;
    (result == 0 && answer.length as usize == size_of::<Answer>() && id != 0).then_some(id)
}

/// Lets us read everything below `path`. Cloning needs that, and Windows programs may have taken the right away. What can be
/// read already stays as it is.
pub(crate) fn make_readable(path: &Path) -> Result<()> {
    struct Readable;
    impl Readable {
        fn check(parent: BorrowedFd<'_>, name: &CStr, needed: Access) -> io::Result<()> {
            let is_link = |s: &Stat| Metadata::from(s).kind == Kind::Link;
            if look(parent, name)?.as_ref().is_none_or(is_link) {
                return Ok(());
            }
            // Asks the system, because an access list can forbid what the permissions allow.
            match accessat(parent, name, needed, AtFlags::EACCESS) {
                Err(Errno::ACCESS | Errno::PERM) => make_changeable(parent, name),
                checked => Ok(checked?),
            }
        }
    }
    impl Visitor for Readable {
        fn enter(&mut self, parent: BorrowedFd<'_>, name: &CStr) -> io::Result<Option<OwnedFd>> {
            Self::check(parent, name, Access::READ_OK | Access::EXEC_OK)?;
            Ok(Some(walk::open_child(parent, name)?))
        }
        fn entry(&mut self, parent: BorrowedFd<'_>, name: &CStr) -> io::Result<()> {
            Self::check(parent, name, Access::READ_OK)
        }
        fn leave(&mut self, _: BorrowedFd<'_>, _: &CStr) -> io::Result<()> {
            Ok(())
        }
    }
    let (parent, name) = open_parent(path)?;
    let top = Readable.enter(parent.as_fd(), &name).at("open", path)?;
    top.map_or(Ok(()), |top| walk::walk(top, &mut Readable).at("read", path))
}

const LOCKED: u32 = libc::UF_IMMUTABLE | libc::UF_APPEND;

/// Takes away what keeps the owner from changing or removing one entry: Finder's lock, an access list and missing
/// permissions. Works on a link itself.
pub(crate) fn make_changeable(parent: BorrowedFd<'_>, name: &CStr) -> io::Result<()> {
    let Some(stat) = look(parent, name)? else { return Ok(()) };
    // First, because a locked file refuses the rest.
    if stat.st_flags & LOCKED != 0 {
        set_attribute(
            parent,
            name,
            libc::ATTR_CMN_FLAGS,
            &(stat.st_flags & !LOCKED).to_ne_bytes(),
        )?;
    }
    remove_access_list(parent, name)?;
    let needed = match Metadata::from(&stat).kind {
        Kind::Link => return Ok(()),
        Kind::Folder => 0o700,
        Kind::File | Kind::Other => 0o600,
    };
    let mode = u32::from(stat.st_mode) & 0o7777;
    if mode & needed != needed {
        set_attribute(parent, name, libc::ATTR_CMN_ACCESSMASK, &(mode | needed).to_ne_bytes())?;
    }
    Ok(())
}

fn remove_access_list(parent: BorrowedFd<'_>, name: &CStr) -> io::Result<()> {
    /// `struct kauth_filesec` from <sys/kauth.h>, without entries.
    #[repr(C)]
    struct NoAccessList {
        reference: libc::attrreference_t,
        magic: u32,
        owner: [u8; 16],
        group: [u8; 16],
        entries: u32,
        flags: u32,
    }
    const MAGIC: u32 = 0x012c_c16d;
    const NO_LIST: u32 = u32::MAX;
    let value = NoAccessList {
        reference: libc::attrreference_t {
            attr_dataoffset: size_of::<libc::attrreference_t>() as i32,
            attr_length: (size_of::<NoAccessList>() - size_of::<libc::attrreference_t>()) as u32,
        },
        magic: MAGIC,
        owner: [0; 16],
        group: [0; 16],
        entries: NO_LIST,
        flags: 0,
    };
    // SAFETY: the structure is made of plain integers without gaps between them.
    let bytes = unsafe { std::slice::from_raw_parts((&raw const value).cast::<u8>(), size_of::<NoAccessList>()) };
    match set_attribute(parent, name, libc::ATTR_CMN_EXTENDED_SECURITY, bytes) {
        // This disk has no access lists.
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EINVAL)) => Ok(()),
        set => set,
    }
}

/// Sets one attribute of an entry, never of what a link points to.
fn set_attribute(parent: BorrowedFd<'_>, name: &CStr, attribute: libc::attrgroup_t, value: &[u8]) -> io::Result<()> {
    let mut list = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: attribute,
        volattr: 0,
        dirattr: 0,
        fileattr: 0,
        forkattr: 0,
    };
    // SAFETY: `name` ends with a zero byte, and the system only reads `value` within its length.
    let result = unsafe {
        libc::setattrlistat(
            parent.as_raw_fd(),
            name.as_ptr(),
            (&raw mut list).cast(),
            value.as_ptr().cast_mut().cast(),
            value.len(),
            libc::FSOPT_NOFOLLOW,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// The entry itself; None when there is none.
fn look(parent: impl AsFd, name: &CStr) -> rustix::io::Result<Option<Stat>> {
    match statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => Ok(Some(stat)),
        Err(Errno::NOENT) => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn open_folder(path: &Path) -> Result<OwnedFd> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW_ANY | OFlags::CLOEXEC;
    rustix::fs::open(checked(path)?, flags, Mode::empty()).at("open", path)
}

/// The folder an entry is in, and the entry's name.
fn open_parent(path: &Path) -> Result<(OwnedFd, CString)> {
    let (parent, name) = split(path)?;
    Ok((open_folder(parent)?, name))
}

fn split(path: &Path) -> Result<(&Path, CString)> {
    let path = checked(path)?;
    match (path.parent(), path.file_name().map(|n| CString::new(n.as_bytes()))) {
        (Some(parent), Some(Ok(name))) => Ok((parent, name)),
        _ => Err(bad_data(path, "not a usable path")),
    }
}

/// `..` would leave the folder without any link.
fn checked(path: &Path) -> Result<&Path> {
    let plain = |c| matches!(c, Component::RootDir | Component::Normal(_));
    if path.is_absolute() && path.components().all(plain) {
        Ok(path)
    } else {
        Err(bad_data(path, "not an absolute path without \"..\""))
    }
}

/// The real path of a place that may not exist yet: links in the part that exists are resolved. For the roots that everything
/// here starts from.
pub fn real_path(path: &Path) -> PathBuf {
    path.ancestors()
        .find_map(|there| Some(std::fs::canonicalize(there).ok()?.join(path.strip_prefix(there).ok()?)))
        // `join` with nothing left leaves a slash at the end.
        .map_or_else(|| path.to_owned(), |real| real.components().collect())
}

/// Is `name` exactly one component, so that joining it to a folder stays right inside that folder?
pub fn is_plain_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    !name.contains('\0') && parts.next() == Some(Component::Normal(OsStr::new(name))) && parts.next().is_none()
}
