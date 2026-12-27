//! Steam's own files. Windows programs can change all of them, so nothing here follows a link or trusts a length.

mod programs;
mod vdf;

pub use programs::{icon_png, programs};

use oc_bottles::safe_fs::{self, Kind};
use oc_model::*;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use vdf::Map;

/// "Steamworks Common Redistributables": components that games share.
const SHARED_COMPONENTS: u32 = 228980;
/// The bit of `StateFlags` that says every file of a game is there.
const FULLY_INSTALLED: u64 = 4;
/// Real files have a few kilobytes.
const FILE_LIMIT: u64 = 4 << 20;
const LIBRARY_LIMIT: usize = 64;
const PAUSE: Duration = Duration::from_millis(50);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub app_id: u32,
    pub name: String,
    pub installed: bool,
    pub folder: PathBuf,
    pub size: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Library {
    /// Sorted by number.
    pub games: Vec<Game>,
    /// Games whose file could not be read, for example because Steam is writing or replacing it.
    unreadable: BTreeSet<u32>,
    /// The list of libraries is missing or damaged, or a library is not there, for example on a disk that is not connected.
    incomplete: bool,
}
impl Library {
    /// Is this game certainly no longer in Steam's files? One that is only missing from `games` may be back a moment later.
    pub fn is_gone(&self, app_id: u32) -> bool {
        !self.incomplete && !self.unreadable.contains(&app_id) && !self.games.iter().any(|g| g.app_id == app_id)
    }
}

/// `steam` is the folder on `G:` that Steam is in, if it is there; `steam_dir` is `G:` itself and `drive_c` the `C:` of the bottle's live tree. Steam and its games may be on either; other
/// letters are left out. Tolerates files Steam is writing at this moment. Fails with `steam-not-installed` when Steam is
/// on neither.
pub fn library(steam_dir: &Path, steam: Option<&Path>, drive_c: Option<&Path>) -> Result<Library> {
    let drives = Drives {
        g: steam_dir,
        c: drive_c,
    };
    let steam = [
        steam.map(Path::to_owned),
        drive_c.map(|c| c.join("Program Files (x86)/Steam")),
    ]
    .into_iter()
    .flatten()
    .find(|folder| safe_fs::exists(folder))
    .ok_or_else(|| {
        let detail = format!("no Steam folder in {}", steam_dir.display());
        OcError::new(Code::SteamNotInstalled, detail)
    })?;
    let mut result = Library::default();
    let mut unread = vec![];
    for steamapps in drives.libraries(&steam, &mut result.incomplete) {
        match manifests(&steamapps) {
            Ok(found) => unread.extend(found),
            Err(e) => {
                tracing::info!("could not list games: {e}");
                result.incomplete = true;
            }
        }
    }
    let mut found = BTreeMap::new();
    patiently(|| {
        unread.retain(|(file, app_id)| match game(file, *app_id) {
            Ok(new) => {
                let known = found.entry(*app_id).or_insert_with(|| new.clone());
                if new.installed && !known.installed {
                    *known = new;
                }
                false
            }
            Err(e) => {
                tracing::debug!("could not read a game: {e}");
                true
            }
        });
        unread.is_empty()
    });
    result.unreadable = unread.into_iter().map(|(_, app_id)| app_id).collect();
    result.games = found.into_values().collect();
    Ok(result)
}

struct Drives<'a> {
    g: &'a Path,
    c: Option<&'a Path>,
}
impl Drives<'_> {
    /// The `steamapps` folder of each library, Steam's own first.
    fn libraries(&self, steam: &Path, incomplete: &mut bool) -> Vec<PathBuf> {
        let own = steam.join("steamapps");
        let mut all = vec![own.clone()];
        let mut list = Ok(Map::default());
        patiently(|| {
            list = read(&own.join("libraryfolders.vdf"));
            list.is_ok()
        });
        if let Err(e) = &list {
            tracing::info!("could not read the list of Steam libraries: {e}");
            *incomplete = true;
        }
        if let Ok(root) = list {
            let folders = root.map("libraryfolders").into_iter().flat_map(Map::entries);
            for (key, value) in folders.filter(|(key, _)| key.bytes().all(|b| b.is_ascii_digit())) {
                // Older versions of Steam write the path itself in place of a group.
                let Some(path) = value.as_map().map_or_else(|| value.as_text(), |m| m.text("path")) else {
                    continue;
                };
                match self.to_mac(path) {
                    Some(folder) => all.push(folder.join("steamapps")),
                    None => tracing::info!("left out Steam library {key}: it is on another drive"),
                }
            }
        }
        let mut seen = HashSet::new();
        all.retain(|folder| seen.insert(folder.to_string_lossy().to_lowercase()));
        all.truncate(LIBRARY_LIMIT);
        all
    }

    fn to_mac(&self, windows: &str) -> Option<PathBuf> {
        let (drive, rest) = windows.split_once(':')?;
        let mut path = match drive {
            "G" | "g" => self.g,
            "C" | "c" => self.c?,
            _ => return None,
        }
        .to_owned();
        if !rest.is_empty() && !rest.starts_with(['\\', '/']) {
            return None;
        }
        for part in rest.split(['\\', '/']).filter(|p| !p.is_empty()) {
            if !is_windows_name(part) {
                return None;
            }
            path.push(part);
        }
        Some(path)
    }
}

/// One plain name that Windows allows for a file or folder.
fn is_windows_name(name: &str) -> bool {
    safe_fs::is_plain_name(name) && !name.contains(['\\', ':']) && !name.contains(char::is_control)
}

/// The `appmanifest_<number>.acf` files of a library's `steamapps` folder.
fn manifests(steamapps: &Path) -> Result<Vec<(PathBuf, u32)>> {
    let number = |name: &str| -> Option<u32> {
        let name = name.to_ascii_lowercase();
        name.strip_prefix("appmanifest_")?.strip_suffix(".acf")?.parse().ok()
    };
    Ok(safe_fs::list(steamapps)?
        .into_iter()
        .filter(|(_, kind)| *kind == Kind::File)
        .filter_map(|(name, _)| Some((steamapps.join(&name), number(&name)?)))
        .filter(|(_, app_id)| *app_id != SHARED_COMPONENTS)
        .collect())
}

fn game(file: &Path, app_id: u32) -> Result<Game> {
    let root = read(file)?;
    let bad = |what: &str| OcError::new(Code::BadData, format!("{}: {what}", file.display()));
    let state = root.map("AppState").ok_or_else(|| bad("no AppState"))?;
    let number = |key| state.text(key).and_then(|t| t.parse::<u64>().ok());
    let folder_name = state
        .text("installdir")
        .filter(|n| is_windows_name(n))
        .ok_or_else(|| bad("no usable installdir"))?;
    let folder = file.with_file_name("common").join(folder_name);
    let name: String = state
        .text("name")
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let name = name.trim();
    Ok(Game {
        app_id,
        name: if name.is_empty() { folder_name } else { name }.to_owned(),
        installed: number("StateFlags").unwrap_or(0) & FULLY_INSTALLED != 0 && safe_fs::exists(&folder),
        folder,
        size: number("SizeOnDisk").unwrap_or(0),
    })
}

fn read(file: &Path) -> Result<Map> {
    let bytes = safe_fs::read(file, FILE_LIMIT)?;
    vdf::parse(&bytes).ok_or_else(|| OcError::new(Code::BadData, format!("{} is incomplete", file.display())))
}

/// Tries up to three times until `done` says so: Steam may just be writing a file.
fn patiently(mut done: impl FnMut() -> bool) {
    for _ in 0..2 {
        if done() {
            return;
        }
        thread::sleep(PAUSE);
    }
    done();
}

/// The number of the game that a command line or a link of Steam's own names, as in the shortcuts and uninstall entries
/// Steam writes: `steam://rungameid/440`, `"G:\Steam\steam.exe" steam://uninstall/440` or `steam.exe -applaunch 440`.
/// None also for programs of other makers that the user added to Steam: their numbers are longer.
pub fn app_id_in(command: &str) -> Option<u32> {
    let lower = command.to_ascii_lowercase();
    [
        "steam://rungameid/",
        "steam://run/",
        "steam://launch/",
        "steam://uninstall/",
        "-applaunch ",
    ]
    .iter()
    .find_map(|start| {
        let (_, rest) = lower.split_once(start)?;
        let rest = rest.trim_start();
        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        rest[..end].parse().ok().filter(|id| *id != 0)
    })
}

/// The address behind "Install Steam" on store.steampowered.com. Steam replaces the file without notice, so neither its
/// hash nor its size can be known.
pub fn installer() -> Download {
    Download {
        url: "https://cdn.akamai.steamstatic.com/client/installer/SteamSetup.exe".into(),
        file_name: "SteamSetup.exe".into(),
        sha256: String::new(),
        size: 0,
    }
}

#[cfg(test)]
mod tests;
