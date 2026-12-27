//! Our own small TOML files. Whoever reads one sees the old text or the new one, never a mixture.

use crate::failure::{At, bad_data, internal};
use oc_model::Result;
use rustix::fs::{CWD, Mode, OFlags};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::fd::AsRawFd,
    path::Path,
    time::Duration,
};

/// Far more than any file of ours needs.
const LIMIT: u64 = 8 << 20;
/// The only version of our files there is.
const SCHEMA: i64 = 1;
/// A temporary file this old belongs to a writer that was killed.
const ABANDONED: Duration = Duration::from_secs(600);

/// `not-found` when there is none; `bad-data` with the parameter `file` when it is damaged, too large or from a newer
/// version.
pub fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = File::from(rustix::fs::open(path, flags, Mode::empty()).at("open", path)?);
    if !file.metadata().at("read", path)?.is_file() {
        return Err(bad_data(path, "not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).at("read", path)?;
    if bytes.len() as u64 > LIMIT {
        return Err(bad_data(path, format!("larger than {LIMIT} bytes")));
    }
    let text = String::from_utf8(bytes).map_err(|e| bad_data(path, &e).caused_by(e))?;

    // First, because a newer version may have changed anything else.
    #[derive(Deserialize)]
    struct Version {
        schema: Option<i64>,
    }
    let version: Version = toml::from_str(&text).map_err(|e| bad_data(path, &e).caused_by(e))?;
    if version.schema.is_some_and(|s| s != SCHEMA) {
        return Err(bad_data(
            path,
            format!("schema {:?}, expected {SCHEMA}", version.schema),
        ));
    }
    toml::from_str(&text).map_err(|e| bad_data(path, &e).caused_by(e))
}

/// Atomic, like `write_text`.
pub fn write<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let text = toml::to_string(value).map_err(|e| bad_data(path, &e).caused_by(e))?;
    write_text(path, &text)
}

/// Atomic, like `write_bytes`.
pub fn write_text(path: &Path, text: &str) -> Result<()> {
    write_bytes(path, text.as_bytes())
}

/// Atomic, also when the power fails: a temporary file in the same folder, put on the disk, then renamed. After a power
/// failure whatever was written later is there only if this is.
/// Creates the folder the file is in, but not that folder's parent, so a late writer cannot bring back a deleted bottle.
pub fn write_bytes(path: &Path, content: &[u8]) -> Result<()> {
    if content.len() as u64 > LIMIT {
        return Err(bad_data(path, format!("would be larger than {LIMIT} bytes")));
    }
    let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
        return Err(internal(format!("{} is not a file path", path.display())));
    };
    match rustix::fs::mkdir(folder, Mode::from_raw_mode(0o755)) {
        Ok(()) | Err(rustix::io::Errno::EXIST) => {}
        Err(e) => return Err(e).at("create", folder),
    }
    let folder_file = File::open(folder).at("open", folder)?;

    let temporary = folder.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4().simple()));
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let written = rustix::fs::openat(CWD, &temporary, flags, Mode::from_raw_mode(0o600))
        .map_err(io::Error::from)
        .and_then(|fd| {
            let mut file = File::from(fd);
            file.write_all(content)?;
            flush(&file)
        })
        .and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written.at("write", path)?;
    flush(&folder_file).at("write", folder)
}

/// What is written after this reaches the disk after it. That is all an order of steps needs, and takes a fraction of the
/// time of waiting until the drive has emptied its memory. Some file systems only know `fsync`.
fn flush(file: &File) -> io::Result<()> {
    // SAFETY: a system call on an open descriptor, without further arguments.
    match unsafe { libc::fcntl(file.as_raw_fd(), libc::F_BARRIERFSYNC) } {
        -1 => Ok(rustix::fs::fsync(file)?),
        _ => Ok(()),
    }
}

/// Clears what killed writers left behind in one of our own folders. Watchers and helpers go on writing while the app
/// starts, so a young file stays. Not worth failing for.
pub(crate) fn remove_abandoned(folder: &Path) {
    let is_ours = |name: &str| {
        let id = name.strip_prefix('.').and_then(|n| n.strip_suffix(".tmp"));
        id.and_then(|n| n.rsplit_once('.'))
            .is_some_and(|(file, id)| !file.is_empty() && id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    let entries = match std::fs::read_dir(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(e) => return tracing::warn!("cannot tidy up {}: {e}", folder.display()),
        Ok(entries) => entries,
    };
    for entry in entries
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(is_ours))
    {
        // This is about the entry itself, never about what a link points to.
        let Ok(there) = entry.metadata() else { continue };
        let age = there.modified().ok().and_then(|at| at.elapsed().ok());
        if there.is_file()
            && age.is_some_and(|age| age > ABANDONED)
            && let Err(e) = std::fs::remove_file(entry.path())
        {
            tracing::warn!("cannot remove {}: {e}", entry.path().display());
        }
    }
}
