use crate::sys;
use oc_model::*;
use std::{fs::OpenOptions, io, os::unix::fs::OpenOptionsExt, path::Path};

/// Process ID of whoever holds an `fcntl` lock on byte 0. None when nobody does or the file does not exist.
///
/// Not for files this process has locked itself: the system does not report its own locks, and closing any descriptor of a
/// file gives them up.
pub fn lock_holder(file: &Path) -> Result<Option<i32>> {
    let failed =
        |e: io::Error| OcError::new(Code::Internal, format!("cannot ask who holds {}", file.display())).caused_by(e);
    let open = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file);
    let file = match open {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other.map_err(failed)?,
    };
    match sys::first_byte_lock(&file).map_err(failed)? {
        None => Ok(None),
        Some(pid) if pid > 0 => Ok(Some(pid)),
        // For signals, -1 means every process. It must never look like an ID.
        Some(_) => Err(failed(io::Error::other(
            "the lock belongs to a file descriptor, not to a process",
        ))),
    }
}
