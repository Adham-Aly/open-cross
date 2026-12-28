//! Logs for the person's eyes. What they open is what they hand on to somebody who helps, so it is a copy that says as little
//! about them as a report does.

use crate::{failure::io_error, logging, views::path_text};
use oc_model::{Code, Layout, OcError, Result};
use std::{fs, path::Path};

/// A clean copy of a log of ours, such as `UiMessage::log_path`. Works also when the service could not begin.
pub fn log_to_show(log: &str) -> Result<String> {
    let l = logging::layout()
        .ok_or_else(|| OcError::new(Code::NotFound, "nothing has been logged yet").with("name", "The log"))?;
    show(l, Path::new(log))
}

pub(crate) fn show(l: &Layout, log: &Path) -> Result<String> {
    let text = oc_help::clean_log(log).map_err(|e| io_error("read", log, e))?;
    let name = log.strip_prefix(l.own_logs()).ok();
    let copy = l.shown_logs().join(name.unwrap_or(Path::new("log.log")));
    let folder = copy.parent().unwrap_or(&copy);
    fs::create_dir_all(folder).map_err(|e| io_error("create", folder, e))?;
    fs::write(&copy, text).map_err(|e| io_error("write", &copy, e))?;
    Ok(path_text(&copy))
}
