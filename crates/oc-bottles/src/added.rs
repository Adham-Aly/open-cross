//! Files that came into a program's folder after its install: a missing DLL, a mod. `oc-install` puts them there and keeps the
//! lists of them, one for each addition, in the tree itself.

use crate::{
    failure::{bad_data, if_there, internal},
    safe_fs::{self, Kind},
};
use oc_model::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// In a tree, beside its drive: a folder for each addition.
const FOLDER: &str = "additions";
const LIST: &str = "files.toml";
/// Enough for the list of the largest game.
const LIST_LIMIT: u64 = 64 << 20;

#[derive(Default, Deserialize)]
struct List {
    #[serde(default, rename = "file")]
    files: Vec<File>,
}
#[derive(Deserialize)]
struct File {
    /// Below the drive, with `/`.
    path: String,
    size: u64,
    modified: u64,
}

/// In a tree, beside its drive: files that somebody had put into the one it was cloned from, although they have older dates. A
/// clone has another date on everything, so nobody could tell any more.
const PLACED: &str = "placed.toml";
#[derive(Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Placed {
    /// Below the drive, in lower case.
    #[serde(default)]
    pub files: BTreeSet<String>,
    /// Those of them that got there after the last install. Only a tree that was made for a newer engine has some.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub since_install: BTreeSet<String>,
}

impl Placed {
    /// This one got there now, whatever its date says.
    pub fn add(&mut self, path: &Path) {
        let name = path.to_string_lossy().to_lowercase();
        self.files.insert(name.clone());
        self.since_install.insert(name);
    }
}

pub(crate) fn placed(tree: &Path) -> Placed {
    let read = || -> Result<Placed> {
        let path = tree.join(PLACED);
        let Some(text) = if_there(safe_fs::read(&path, LIST_LIMIT))? else {
            return Ok(Placed::default());
        };
        toml::from_slice(&text).map_err(|e| bad_data(&path, e.message()))
    };
    // Programs can write here. A damaged list only means that nobody knows of these files.
    read().unwrap_or_else(|e| {
        tracing::warn!("a list of files cannot be used: {e}");
        Placed::default()
    })
}

pub(crate) fn write_placed(tree: &Path, placed: &Placed) -> Result<()> {
    let text = toml::to_string(placed).map_err(|e| internal(e.to_string()))?;
    safe_fs::write_over(&tree.join(PLACED), text.as_bytes())
}

/// The folder in which an addition has its list, `files.toml`.
pub fn addition_folder(tree: &Path, id: AdditionId) -> PathBuf {
    tree.join(FOLDER).join(id.to_string())
}

/// Files that are still what was added, so nobody's progress is in them. Below the drive, in lower case.
pub fn as_added(tree: &Path) -> Result<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    let folder = tree.join(FOLDER);
    for (name, _) in if_there(safe_fs::list(&folder))?.unwrap_or_default() {
        let Some(text) = if_there(safe_fs::read(&folder.join(name).join(LIST), LIST_LIMIT))? else {
            continue;
        };
        // Programs can write here. A damaged list only means that an added file counts as somebody's.
        let list: List = match String::from_utf8(text)
            .map_err(|e| e.to_string())
            .and_then(|t| toml::from_str(&t).map_err(|e| e.message().to_owned()))
        {
            Ok(list) => list,
            Err(e) => {
                tracing::warn!("a list of added files cannot be used: {e}");
                List::default()
            }
        };
        for file in list.files {
            let path = Path::new(&file.path);
            if !path.iter().all(|n| n.to_str().is_some_and(safe_fs::is_plain_name)) {
                continue;
            }
            let there = safe_fs::metadata(&tree.join("drive_c").join(path))?;
            if there.is_some_and(|t| t.kind == Kind::File && (t.size, t.modified) == (file.size, file.modified)) {
                found.insert(file.path.to_lowercase());
            }
        }
    }
    Ok(found)
}
