//! Small steps on files of ours that no program can reach.

use crate::failure::{Logged, io_error};
use oc_bottles::{
    files,
    safe_fs::{self, Kind},
};
use oc_model::{Layout, ProblemFile, Result};
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Nothing when there is no such folder.
pub(crate) fn entries(folder: &Path) -> Result<Vec<fs::DirEntry>> {
    match fs::read_dir(folder) {
        Ok(entries) => Ok(entries.flatten().collect()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(io_error("open", folder, e)),
    }
}

/// Without the hidden ones, which are still being written.
pub(crate) fn toml_files(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let is_hidden = |p: &Path| p.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b"."));
    let paths = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    paths.filter(move |p| p.extension().is_some_and(|e| e == "toml") && !is_hidden(p))
}

/// What helpers wrote about failed starts.
pub(crate) fn problems(l: &Layout) -> impl Iterator<Item = (PathBuf, ProblemFile)> + use<> {
    toml_files(&l.problems()).filter_map(|path| {
        let file = files::read(&path).logged("read a problem")?;
        Some((path, file))
    })
}

/// Nothing when there is no such folder.
pub(crate) fn folder_size(folder: &Path) -> Result<u64> {
    match safe_fs::exists(folder) {
        true => safe_fs::folder_size(folder),
        false => Ok(0),
    }
}

/// The same for the files of a program. Behind a link they are not ours: somebody has moved them.
pub(crate) fn files_size(folder: &Path) -> Result<u64> {
    match safe_fs::metadata(folder)? {
        Some(there) if there.kind == Kind::Folder => safe_fs::folder_size(folder),
        _ => Ok(0),
    }
}

/// Leaves an empty file whose age says when this happened. Without it, for example on a full disk, everything goes on.
pub(crate) fn mark(path: &Path, doing: &str) {
    // The time itself as well: an empty file that is emptied again has not changed.
    fs::File::create(path)
        .and_then(|file| file.set_modified(SystemTime::now()))
        .map_err(|e| io_error("write", path, e))
        .logged(doing);
}

/// When a file was written, in microseconds since 1970 like the start of a process.
pub(crate) fn written(path: &Path) -> Option<u64> {
    let m = fs::metadata(path).ok()?;
    u64::try_from(m.mtime() * 1_000_000 + m.mtime_nsec() / 1000).ok()
}

/// Now, in the same way.
pub(crate) fn micros_now() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |d| d.as_micros() as u64)
}

/// Creates the folder as well. Whoever looks sees the whole picture or none.
pub(crate) fn save_picture(path: &Path, png: &[u8]) -> Result<()> {
    let new = path.with_extension("new");
    let save = || {
        fs::create_dir_all(path.parent().unwrap_or(path))?;
        fs::write(&new, png)?;
        fs::rename(&new, path)
    };
    save().map_err(|e| io_error("write", path, e))
}
