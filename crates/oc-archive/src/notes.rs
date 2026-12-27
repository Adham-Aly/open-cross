//! What GOG's installers write beside a game: which program starts it, and how.

use crate::choose::walk;
use crate::names::{has_extension, name_of};
use serde::Deserialize;
use std::path::{Component, Path, PathBuf};

const LARGEST: u64 = 1 << 20;
/// How far below the given folder the game's own may be.
const DEPTH: usize = 4;

/// How a program wants to be started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    /// One command line, as Windows writes it.
    pub arguments: String,
    /// Below the given folder.
    pub work_dir: PathBuf,
}

pub(crate) struct Noted {
    pub program: PathBuf,
    pub start: Start,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Info {
    #[serde(default)]
    play_tasks: Vec<Task>,
}
#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[derive(Default)]
struct Task {
    is_primary: bool,
    path: String,
    arguments: String,
    working_dir: String,
}

/// How to start `program`, a file below `folder`, when a note there speaks of it. Games for DOS need it: their program is an
/// emulator, and its arguments name the game.
pub fn noted_start(folder: &Path, program: &Path) -> Option<Start> {
    noted(folder)
        .filter(|noted| noted.program == program)
        .map(|noted| noted.start)
}

pub(crate) fn noted(folder: &Path) -> Option<Noted> {
    let files = walk(folder, DEPTH, |path| {
        has_extension(path, &["info"]) && name_of(path).to_lowercase().starts_with("goggame-")
    });
    files.ok()?.iter().find_map(|note| read(folder, note))
}

fn read(folder: &Path, note: &Path) -> Option<Noted> {
    if note.metadata().ok()?.len() > LARGEST {
        return None;
    }
    let text = std::fs::read_to_string(note).ok()?;
    let info: Info = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let place = note.parent()?;
    // Extras such as a soundtrack have a note of their own, without a primary task.
    let task = info.play_tasks.into_iter().find(|task| task.is_primary)?;
    let program = below(place, &task.path)?;
    if !program.is_file() {
        return None;
    }
    let work_dir = match task.working_dir.is_empty() {
        true => program.parent()?.to_path_buf(),
        false => below(place, &task.working_dir)?,
    };
    Some(Noted {
        program,
        start: Start {
            arguments: task.arguments,
            work_dir: work_dir.strip_prefix(folder).ok()?.to_path_buf(),
        },
    })
}

/// A Windows path below `folder`, in any case. Each step must be listed there and be no link.
fn below(folder: &Path, windows: &str) -> Option<PathBuf> {
    let mut path = folder.to_path_buf();
    for part in Path::new(&windows.replace('\\', "/")).components() {
        let Component::Normal(wanted) = part else {
            return matches!(part, Component::CurDir).then_some(path);
        };
        let wanted = wanted.to_str()?.to_lowercase();
        let mut entries = std::fs::read_dir(&path).ok()?.flatten();
        let found = entries.find(|e| e.file_name().to_str().is_some_and(|name| name.to_lowercase() == wanted))?;
        if found.file_type().ok()?.is_symlink() {
            return None;
        }
        path = found.path();
    }
    Some(path)
}

#[cfg(test)]
mod tests;
