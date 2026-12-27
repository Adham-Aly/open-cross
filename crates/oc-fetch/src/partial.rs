//! A file on its way into the archive.

use crate::{Digest, POLL, Result, Sha256, Stop, hash_file, hex};
use rustix::fs::{XattrFlags, fgetxattr, fremovexattr, fsetxattr};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Seek, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

/// Name of the extended attribute that keeps the server's name for this version of the file. On the file itself it
/// cannot outlive or miss the content it belongs to.
const ETAG: &str = "etag";
const QUARANTINE: &str = "com.apple.quarantine";
const ETAG_LIMIT: usize = 1024;

/// Locked for one owner among all threads and processes, and hashed while it grows.
pub struct Partial {
    path: PathBuf,
    file: File,
    hasher: Sha256,
    len: u64,
    resumed: bool,
}

impl Partial {
    /// Creates the file and its folder when missing. While somebody else holds the file, `waiting` hears its size.
    pub fn open(path: &Path, waiting: &mut dyn FnMut(u64) -> Result<()>) -> Result<Self, Stop> {
        loop {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            let file = match OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)
            {
                // The folder was deleted in between.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    waiting(0)?;
                    continue;
                }
                file => file?,
            };
            match file.try_lock() {
                // The previous owner may have renamed or deleted it before letting go.
                Ok(()) if is_at(&file, path)? => {
                    return Ok(Self {
                        path: path.into(),
                        file,
                        hasher: Sha256::new(),
                        len: 0,
                        resumed: false,
                    });
                }
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => {
                    waiting(file.metadata()?.len())?;
                    std::thread::sleep(POLL);
                }
                Err(TryLockError::Error(e)) => return Err(e.into()),
            }
        }
    }

    /// Takes over what an earlier run left, or empties the file when it is longer than `limit`.
    pub fn load(&mut self, limit: Option<u64>, each: &mut dyn FnMut(u64) -> Result<()>) -> Result<(), Stop> {
        let present = self.file.metadata()?.len();
        if limit.is_some_and(|limit| present > limit) {
            return Ok(self.reset()?);
        }
        self.len = hash_file(&mut self.file, &mut self.hasher, each)?;
        self.resumed = self.len > 0;
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    /// Whether the content comes from more than one response.
    pub fn resumed(&self) -> bool {
        self.resumed
    }

    pub fn resume(&mut self) {
        self.resumed = self.len > 0;
    }

    /// Of the content so far.
    pub fn sha256(&self) -> String {
        hex(self.hasher.clone())
    }

    pub fn etag(&self) -> Option<String> {
        let mut value = Vec::with_capacity(ETAG_LIMIT);
        fgetxattr(&self.file, ETAG, rustix::buffer::spare_capacity(&mut value)).ok()?;
        String::from_utf8(value).ok()
    }

    pub fn reset(&mut self) -> io::Result<()> {
        self.file.set_len(0)?;
        self.file.rewind()?;
        self.hasher = Sha256::new();
        self.len = 0;
        self.resumed = false;
        remove_attribute(&self.file, ETAG)
    }

    /// Empties the file for a new response.
    pub fn start(&mut self, etag: Option<&str>) -> io::Result<()> {
        self.reset()?;
        match etag {
            Some(etag) if etag.len() <= ETAG_LIMIT => {
                Ok(fsetxattr(&self.file, ETAG, etag.as_bytes(), XattrFlags::empty())?)
            }
            _ => Ok(()),
        }
    }

    pub fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.file.write_all(data)?;
        self.hasher.update(data);
        self.len += data.len() as u64;
        Ok(())
    }

    /// Moves the file to its place in the archive.
    pub fn finish(self, dest: &Path) -> io::Result<()> {
        remove_attribute(&self.file, ETAG)?;
        remove_attribute(&self.file, QUARANTINE)?;
        self.file.sync_all()?;
        if let Some(folder) = dest.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::rename(&self.path, dest)
    }

    pub fn discard(self) {
        if let Err(e) = fs::remove_file(&self.path) {
            tracing::warn!("cannot delete {}: {e}", self.path.display());
        }
    }
}

/// Deletes what a download left, unless one is still writing it.
pub fn remove_abandoned(path: &Path) {
    let Ok(file) = File::open(path) else { return };
    if file.try_lock().is_ok()
        && is_at(&file, path).unwrap_or(false)
        && let Err(e) = fs::remove_file(path)
    {
        tracing::warn!("cannot delete {}: {e}", path.display());
    }
}

fn is_at(file: &File, path: &Path) -> io::Result<bool> {
    let ours = file.metadata()?;
    match fs::symlink_metadata(path) {
        Ok(there) => Ok((ours.dev(), ours.ino()) == (there.dev(), there.ino())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn remove_attribute(file: &File, name: &str) -> io::Result<()> {
    match fremovexattr(file, name) {
        Ok(()) | Err(rustix::io::Errno::NOATTR) => Ok(()),
        Err(e) => Err(e.into()),
    }
}
