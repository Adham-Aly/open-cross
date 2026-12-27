//! A new folder that is filled out of sight and appears under its name when it is complete.

use crate::io_error;
use oc_model::*;
use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags};
use rustix::io::Errno;
use std::ffi::OsString;
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How much is read and written between two looks at the cancel token.
pub(crate) const CHUNK: usize = 1 << 20;
/// How much is written between two looks at the free space.
const LOOK_AGAIN: u64 = 100_000_000;

const FOLDER: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW_ANY);

/// Removes everything again unless `commit` is reached.
pub(crate) struct Staging {
    parent: OwnedFd,
    folder: OwnedFd,
    path: PathBuf,
    dest: PathBuf,
    name: OsString,
    committed: bool,
}

impl Staging {
    pub fn new(dest: &Path) -> Result<Self> {
        let refuse = |why: &str| OcError::new(Code::Internal, format!("cannot stage to {}: {why}", dest.display()));
        let (Some(above), Some(name)) = (dest.parent(), dest.file_name()) else {
            return Err(refuse("it has no name"));
        };
        if !dest.is_absolute() {
            return Err(refuse("the path is not absolute"));
        }
        let parent = open_parent(above)?;
        match rustix::fs::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => {}
            Err(e) => return Err(io_error("look at", dest, e)),
            Ok(stat) if FileType::from_raw_mode(stat.st_mode) != FileType::Directory => {
                return Err(refuse("a file or a link is there"));
            }
            Ok(_) => {
                let mut entries = std::fs::read_dir(dest).map_err(|e| io_error("list", dest, e))?;
                if entries.next().is_some() {
                    return Err(refuse("the folder is not empty"));
                }
            }
        }
        let hidden = format!(".{}.partial", uuid::Uuid::new_v4());
        let path = above.join(&hidden);
        rustix::fs::mkdirat(&parent, &hidden, Mode::from_raw_mode(0o755)).map_err(|e| io_error("create", &path, e))?;
        let folder = match rustix::fs::openat(&parent, &hidden, FOLDER, Mode::empty()) {
            Ok(folder) => folder,
            Err(e) => {
                let _ = std::fs::remove_dir(&path);
                return Err(io_error("open", &path, e));
            }
        };
        Ok(Self {
            parent,
            folder,
            path,
            dest: dest.to_path_buf(),
            name: name.to_owned(),
            committed: false,
        })
    }

    pub fn dest(&self) -> &Path {
        &self.dest
    }

    pub fn fd(&self) -> &OwnedFd {
        &self.folder
    }

    /// Number of the disk it is on.
    pub fn disk(&self) -> Result<u64> {
        let stat = rustix::fs::fstat(&self.folder).map_err(|e| io_error("look at", &self.path, e))?;
        Ok(stat.st_dev as u64)
    }

    /// `disk-full` unless `bytes` fit and some space is left over.
    pub fn check_space(&self, bytes: u64) -> Result<()> {
        let disk = rustix::fs::fstatvfs(&self.folder).map_err(|e| io_error("measure", &self.path, e))?;
        let free = disk.f_bavail.saturating_mul(disk.f_frsize);
        let need = bytes.saturating_add(KEPT_FREE);
        if free >= need {
            return Ok(());
        }
        let detail = format!("{need} bytes needed, {free} free at {}", self.path.display());
        Err(OcError::disk_full(detail, Some(need), free))
    }

    /// Creates one folder whose parent exists. One that is there already, however it is spelled, is fine.
    pub fn create_folder(&self, relative: &Path) -> Result<()> {
        match rustix::fs::mkdirat(&self.folder, relative, Mode::from_raw_mode(0o755)) {
            Ok(()) => Ok(()),
            Err(Errno::EXIST) => match rustix::fs::statat(&self.folder, relative, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(stat) if FileType::from_raw_mode(stat.st_mode) == FileType::Directory => Ok(()),
                _ => Err(collision(relative)),
            },
            Err(e) => Err(io_error("create", &self.path.join(relative), e)),
        }
    }

    /// Creates a plain file. A name that the disk takes for one it already has is refused.
    pub fn create_file(&self, relative: &Path) -> Result<File> {
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW_ANY | OFlags::CLOEXEC;
        match rustix::fs::openat(&self.folder, relative, flags, Mode::from_raw_mode(0o644)) {
            Ok(fd) => Ok(fd.into()),
            Err(Errno::EXIST) => Err(collision(relative)),
            Err(e) => Err(io_error("create", &self.path.join(relative), e)),
        }
    }

    pub fn write(&self, file: &mut File, bytes: &[u8], relative: &Path) -> Result<()> {
        file.write_all(bytes)
            .map_err(|e| io_error("write", &self.path.join(relative), e))
    }

    /// Gives the folder its name. Only an empty folder is ever replaced.
    pub fn commit(mut self) -> Result<PathBuf> {
        let hidden = self.path.file_name().unwrap_or_default();
        rustix::fs::renameat(&self.parent, hidden, &self.parent, &self.name)
            .map_err(|e| io_error("rename to", &self.dest, e))?;
        self.committed = true;
        Ok(std::mem::take(&mut self.dest))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        // The path ends in the unique name made in `new`, and removing does not follow links.
        if !self.committed
            && let Err(e) = std::fs::remove_dir_all(&self.path)
        {
            tracing::warn!("cannot remove {}: {e}", self.path.display());
        }
    }
}

/// Opens `folder`, creating what is missing of it. Fails if any part of the path is a symbolic link.
fn open_parent(folder: &Path) -> Result<OwnedFd> {
    let open = |path: &Path| rustix::fs::openat(CWD, path, FOLDER, Mode::empty());
    for existing in folder.ancestors() {
        match open(existing) {
            Ok(fd) if existing == folder => return Ok(fd),
            Ok(_) => break,
            Err(Errno::NOENT) => {}
            Err(e) => return Err(io_error("open without following links", existing, e)),
        }
    }
    std::fs::create_dir_all(folder).map_err(|e| io_error("create", folder, e))?;
    open(folder).map_err(|e| io_error("open without following links", folder, e))
}

fn collision(relative: &Path) -> OcError {
    OcError::new(
        Code::UnsafeArchive,
        format!("two entries share the name {}", relative.display()),
    )
}

/// Counts bytes, reports them, and stops the work when it is cancelled or the disk fills up.
pub(crate) struct Meter<'a> {
    staging: &'a Staging,
    cancel: &'a CancelToken,
    progress: &'a dyn Progress,
    step: Step,
    total: u64,
    done: u64,
    space_checked: u64,
    reported: Instant,
}

impl<'a> Meter<'a> {
    /// `total` is what `add` will count. The caller has checked the space.
    pub fn new(
        staging: &'a Staging,
        cancel: &'a CancelToken,
        progress: &'a dyn Progress,
        step: Step,
        total: u64,
    ) -> Self {
        progress.report(step, 0, Some(total));
        Self {
            staging,
            cancel,
            progress,
            step,
            total,
            done: 0,
            space_checked: 0,
            reported: Instant::now(),
        }
    }

    pub fn add(&mut self, bytes: u64) -> Result<()> {
        self.cancel.check()?;
        self.done += bytes;
        // Other programs use the disk at the same time.
        if self.done - self.space_checked >= LOOK_AGAIN {
            self.space_checked = self.done;
            self.staging.check_space(0)?;
        }
        if self.reported.elapsed() >= Duration::from_millis(100) {
            self.reported = Instant::now();
            self.report();
        }
        Ok(())
    }

    pub fn finish(self) -> Result<()> {
        self.report();
        self.cancel.check()
    }

    fn report(&self) {
        self.progress
            .report(self.step, self.done, Some(self.total.max(self.done)));
    }
}

/// Opens something below `root` for reading, with no symbolic link anywhere on the way.
pub(crate) fn open_below(root: impl AsFd, relative: &Path, flags: OFlags) -> rustix::io::Result<OwnedFd> {
    let flags = flags | OFlags::RDONLY | OFlags::NOFOLLOW_ANY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    rustix::fs::openat(root, relative, flags, Mode::empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn appears_complete_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("new/folder/x");
        let staging = Staging::new(&dest).unwrap();
        staging.create_folder(Path::new("a")).unwrap();
        staging.create_folder(Path::new("A")).unwrap();
        staging.create_file(Path::new("a/b")).unwrap();
        assert_eq!(
            staging.create_file(Path::new("a/B")).unwrap_err().code,
            Code::UnsafeArchive
        );
        assert_eq!(
            staging.create_folder(Path::new("a/b")).unwrap_err().code,
            Code::UnsafeArchive
        );
        assert!(!dest.exists());
        assert_eq!(staging.commit().unwrap(), dest);
        assert!(dest.join("a/b").is_file());
        assert_eq!(fs::read_dir(dest.parent().unwrap()).unwrap().count(), 1);

        // Something is there now.
        assert!(Staging::new(&dest).is_err());
        let empty = dir.path().join("empty");
        fs::create_dir(&empty).unwrap();
        drop(Staging::new(&empty).unwrap());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        Staging::new(&empty).unwrap().commit().unwrap();
    }

    #[test]
    fn never_goes_through_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        fs::create_dir(&outside).unwrap();
        symlink(&outside, dir.path().join("link")).unwrap();
        symlink(dir.path().join("nowhere"), dir.path().join("dangling")).unwrap();
        for dest in ["link", "link/x", "link/x/y", "dangling", "dangling/x"] {
            assert!(Staging::new(&dir.path().join(dest)).is_err(), "{dest}");
        }
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        assert!(!dir.path().join("nowhere").exists());
        assert!(Staging::new(Path::new("relative/x")).is_err());
        assert!(Staging::new(Path::new("/")).is_err());
    }

    #[test]
    fn a_full_disk_is_named_with_sizes() {
        let dir = tempfile::tempdir().unwrap();
        let staging = Staging::new(&dir.path().join("x")).unwrap();
        staging.check_space(0).unwrap();
        let e = staging.check_space(5_000_000_000_000_000).unwrap_err();
        assert_eq!(e.code, Code::DiskFull);
        assert_eq!(e.params["need"], "5000.1\u{a0}TB");
        assert!(e.params.contains_key("free"));
        assert_eq!(staging.check_space(u64::MAX).unwrap_err().code, Code::DiskFull);
    }
}
