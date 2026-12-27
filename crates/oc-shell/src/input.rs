//! Opening and reading files that nobody has checked yet.

use oc_model::{Code, OcError, Result};
use rustix::fs::{CWD, FileType, Mode, OFlags, fstat, openat};
use std::{
    fs::File,
    io::Read,
    os::{fd::AsFd, unix::fs::FileExt},
    path::Path,
};

/// A regular file for reading. `NONBLOCK` keeps a planted pipe from holding us up.
pub fn open(path: &Path) -> Result<File> {
    open_at(CWD, path, path, OFlags::empty())
}

/// A file directly inside `folder`. Neither of the two may be a link.
pub fn open_inside(folder: &Path, name: &str) -> Result<File> {
    let path = folder.join(name);
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let dir = openat(CWD, folder, flags, Mode::empty()).map_err(|e| failed(&path, e.into()))?;
    open_at(dir, Path::new(name), &path, OFlags::NOFOLLOW)
}

fn open_at(dir: impl AsFd, name: &Path, shown: &Path, extra: OFlags) -> Result<File> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC | extra;
    let file = openat(dir, name, flags, Mode::empty()).map_err(|e| failed(shown, e.into()))?;
    let stat = fstat(&file).map_err(|e| failed(shown, e.into()))?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(OcError::new(
            Code::BadData,
            format!("{}: not a regular file", shown.display()),
        ));
    }
    Ok(file.into())
}

/// The whole file, or an error when it is larger than `limit`.
pub fn read_all(mut file: &File, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let read = Read::by_ref(&mut file).take(limit + 1).read_to_end(&mut bytes);
    read.map_err(|e| OcError::new(Code::BadData, "cannot read").caused_by(e))?;
    if bytes.len() as u64 > limit {
        return Err(OcError::new(Code::BadData, format!("larger than {limit} bytes")));
    }
    Ok(bytes)
}

/// Reading here and there in a file that may be very large.
pub struct Pieces<'a> {
    file: &'a File,
    len: u64,
}

impl<'a> Pieces<'a> {
    /// No icon and no table of a program is near this size.
    const LARGEST: usize = 16 << 20;

    pub fn new(file: &'a File) -> Result<Self> {
        let len = file
            .metadata()
            .map_err(|e| OcError::new(Code::BadData, "cannot read").caused_by(e))?
            .len();
        Ok(Self { file, len })
    }

    /// `None` when the piece is not completely inside the file, so a made-up length never takes memory.
    pub fn read(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        if len > Self::LARGEST || at.checked_add(len as u64)? > self.len {
            return None;
        }
        let mut piece = vec![0; len];
        self.file.read_exact_at(&mut piece, at).ok()?;
        Some(piece)
    }
}

fn failed(path: &Path, e: std::io::Error) -> OcError {
    let code = match e.kind() {
        std::io::ErrorKind::NotFound => Code::NotFound,
        std::io::ErrorKind::PermissionDenied => Code::NoAccess,
        _ => Code::BadData,
    };
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
    OcError::new(code, format!("{}: {e}", path.display()))
        .with("name", name)
        .caused_by(e)
}
