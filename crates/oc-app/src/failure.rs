//! Errors for the person in front of the screen.

use oc_model::{Code, OcError, brand};
use std::{io, path::Path};

/// A failed operation on a file of ours.
pub(crate) fn io_error(doing: &str, path: &Path, e: io::Error) -> OcError {
    let code = match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Code::DiskFull,
        _ => Code::Internal,
    };
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
    let mut hint = format!("{} could not {doing} “{name}”.", brand::NAME);
    if matches!(
        e.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    ) {
        hint += " macOS does not allow it.";
    }
    OcError::new(code, format!("could not {doing} {}: {e}", path.display()))
        .with("hint", hint)
        .caused_by(e)
}

/// A file or folder that a person has chosen, and that cannot be opened.
pub(crate) fn cannot_open(path: &Path, e: io::Error) -> OcError {
    match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
            OcError::new(Code::NotFound, format!("{}: {e}", path.display())).with("name", name)
        }
        _ => io_error("open", path, e),
    }
}

/// The request makes no sense now. `hint` is a sentence that says why, or what to do instead.
pub(crate) fn refused(hint: &str) -> OcError {
    OcError::new(Code::SettingRefused, hint).with("hint", hint)
}

/// Fills in the name for the message, unless whoever failed knew a better one. A damaged program has none.
pub(crate) fn named(mut e: OcError, name: &str) -> OcError {
    if !name.is_empty() {
        e.params.entry("name".into()).or_insert_with(|| name.into());
    }
    e
}

/// For what is worth a line in the log and nothing else.
pub(crate) trait Logged<T> {
    fn logged(self, doing: &str) -> Option<T>;
}
impl<T> Logged<T> for Result<T, OcError> {
    fn logged(self, doing: &str) -> Option<T> {
        self.inspect_err(|e| tracing::warn!("{doing}: {e}")).ok()
    }
}
