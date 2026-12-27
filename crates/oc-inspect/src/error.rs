use oc_model::{Code, OcError};
use std::{io, path::Path};

pub(crate) fn not_windows(detail: impl Into<String>) -> OcError {
    OcError::new(Code::NotAWindowsFile, detail)
}

/// For files that are what they should be, but lack data their headers promise.
pub(crate) fn damaged(detail: impl Into<String>) -> OcError {
    OcError::new(Code::DamagedFile, detail)
}

pub(crate) fn unreadable(e: io::Error) -> OcError {
    OcError::new(Code::Internal, format!("cannot read the file: {e}")).caused_by(e)
}

pub(crate) fn cannot_open(path: &Path, e: io::Error) -> OcError {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
    match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
            OcError::new(Code::NotFound, format!("no file at {}", path.display()))
                .with("name", name)
                .caused_by(e)
        }
        _ => unreadable(e).with("name", name),
    }
}
