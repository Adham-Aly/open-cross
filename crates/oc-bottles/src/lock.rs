use crate::failure::At;
use oc_model::Result;
use rustix::{
    fs::{FlockOperation, Mode, OFlags, flock},
    io::{Errno, retry_on_intr},
};
use std::{
    fs::File,
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

const PAUSE: Duration = Duration::from_millis(20);

/// An `flock`, let go when dropped or when the process ends in any way.
pub(crate) struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        // Closing would not do: a child process that is just being started still holds a copy of the descriptor.
        let _ = flock(&self.0, FlockOperation::Unlock);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Shared,
    Exclusive,
}

/// None when someone still holds it after `wait`. `not-found` when the file's folder is missing, or the file was deleted
/// while waiting: whoever deleted it deleted what it protects.
pub(crate) fn lock(path: &Path, kind: Kind, wait: Duration) -> Result<Option<Lock>> {
    let deadline = Instant::now().checked_add(wait);
    let flags = OFlags::RDONLY | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let file = File::from(rustix::fs::open(path, flags, Mode::from_raw_mode(0o600)).at("open", path)?);
    let operation = match kind {
        Kind::Shared => FlockOperation::NonBlockingLockShared,
        Kind::Exclusive => FlockOperation::NonBlockingLockExclusive,
    };
    loop {
        match retry_on_intr(|| flock(&file, operation)) {
            Ok(()) => break,
            Err(Errno::WOULDBLOCK) => {}
            Err(e) => return Err(e).at("lock", path),
        }
        let left = deadline.map_or(PAUSE, |d| d.saturating_duration_since(Instant::now()));
        if left.is_zero() {
            return Ok(None);
        }
        sleep(left.min(PAUSE));
    }
    let lock = Lock(file);
    let ours = rustix::fs::fstat(&lock.0).at("read", path)?;
    let there = rustix::fs::lstat(path).at("read", path)?;
    if (ours.st_dev, ours.st_ino) != (there.st_dev, there.st_ino) {
        return Err(Errno::NOENT).at("lock", path);
    }
    Ok(Some(lock))
}

/// Waits as long as it takes for sole use of `folder`. For steps of a few milliseconds.
pub(crate) fn lock_folder(folder: &Path) -> Result<Lock> {
    let file = File::open(folder).at("open", folder)?;
    retry_on_intr(|| flock(&file, FlockOperation::LockExclusive)).at("lock", folder)?;
    Ok(Lock(file))
}
