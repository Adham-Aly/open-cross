use oc_model::{Code, OcError, Result};
use std::{io, path::Path};

/// Turns a system error into one of ours, with the path in the technical text and the file's name for the message.
pub(crate) trait At<T> {
    fn at(self, doing: &str, path: &Path) -> Result<T>;
}

impl<T, E: Into<io::Error>> At<T> for std::result::Result<T, E> {
    fn at(self, doing: &str, path: &Path) -> Result<T> {
        self.map_err(|e| {
            let e = e.into();
            let code = match e.raw_os_error() {
                Some(libc::ENOENT | libc::ENOTDIR) => Code::NotFound,
                // A link where none may be, or a name no file of ours can have.
                Some(libc::ELOOP | libc::ENAMETOOLONG | libc::EILSEQ) => Code::BadData,
                Some(libc::ENOSPC | libc::EDQUOT) => Code::DiskFull,
                _ => Code::Internal,
            };
            let error = OcError::new(code, format!("could not {doing} {}: {e}", path.display()));
            match code {
                Code::NotFound => error.with("name", file_name(path)),
                Code::BadData => error.with("file", file_name(path)),
                _ => error,
            }
            .caused_by(e)
        })
    }
}

pub(crate) fn bad_data(path: &Path, why: impl std::fmt::Display) -> OcError {
    /// A parser quotes the whole line it fails at, and a damaged file may be a single one.
    const ENOUGH: usize = 1_000;
    let mut why = why.to_string();
    why.truncate(why.floor_char_boundary(ENOUGH));
    OcError::new(Code::BadData, format!("{}: {why}", path.display())).with("file", file_name(path))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Something of ours was used in a way that must not happen.
pub(crate) fn internal(why: impl Into<String>) -> OcError {
    OcError::new(Code::Internal, why)
}

/// None when the thing itself is not there. Any other failure stays one.
pub fn if_there<T>(found: Result<T>) -> Result<Option<T>> {
    match found {
        Err(e) if e.code == Code::NotFound => Ok(None),
        found => found.map(Some),
    }
}
