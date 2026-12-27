//! What stays in the files folder when a program is removed, and how the same program finds it when it is added again: under
//! another version, as an archive, a folder or an installer.
//!
//! What the programs have saved lies in `Other Saved Data`, as on the Windows drive. Beside it goes a list of the programs, so
//! that a new copy is known by more than the name of the folder, and so that saves beside a program find the folder that the
//! new copy has.

use crate::{
    failure::{At, if_there},
    files,
    progress::{self, Found, OwnFolder, Place},
    safe_fs::{self, Kind},
    saves::{self, Wins},
    store::{OTHER_SAVED_DATA, Store, first_free},
};
use oc_model::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// The list of programs, in `Other Saved Data`.
pub(crate) const LIST: &str = "programs.toml";
/// Beside `Other Saved Data`: what another copy of the program has replaced. Never put back by itself.
pub const SET_ASIDE: &str = "Set Aside";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Left {
    schema: u32,
    #[serde(default, rename = "program")]
    programs: Vec<LeftProgram>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct LeftProgram {
    name: String,
    /// The file it starts from, without its folder.
    file: String,
    /// Its own folder below the drive, with `/`. Empty when it had none.
    #[serde(default)]
    folder: String,
    /// The one the bottle was about.
    #[serde(default)]
    main: bool,
}

impl Left {
    fn add(&mut self, others: Self) {
        for other in others.programs {
            let is_it = |p: &LeftProgram| p.folder.eq_ignore_ascii_case(&other.folder);
            if !self.programs.iter().any(is_it) {
                self.programs.push(other);
            }
        }
    }
    /// The program it is about.
    pub fn name(&self) -> Option<&str> {
        self.programs.iter().find(|p| p.main).map(|p| &p.name[..])
    }
    /// The same program, maybe in another version? `file` is the name of its own file, when it is known.
    pub fn is_of(&self, name: &str, file: Option<&str>) -> bool {
        self.programs.iter().any(|p| p.main && is_same(p, name, file))
    }
}

/// A program that was put into a tree, for the saves that an earlier one had beside it.
pub struct Added<'a> {
    pub program: &'a ProgramEntry,
    /// The one the bottle is about.
    pub main: bool,
}

impl Store {
    /// The files folder for a new bottle: one that an earlier bottle of this program has left, by its name or by what it had in
    /// it, or a new one. `file` is the name of the program's own file, when it is known.
    pub fn files_folder_for(&self, name: &str, file: Option<&str>) -> Result<String> {
        let exact = self.free_files_folder(name)?;
        let folders = self.layout().program_files("");
        // Somebody's folder has that name already, or nobody can say whose is whose.
        if safe_fs::exists(&folders.join(&exact)) || self.any_damaged()? {
            return Ok(exact);
        }
        let mut fitting = Vec::new();
        for (folder, kind) in if_there(safe_fs::list(&folders))?.unwrap_or_default() {
            let kept = folders.join(&folder).join(OTHER_SAVED_DATA);
            if kind != Kind::Folder || folder.starts_with('.') || self.files_folder_used(&folder, None)? {
                continue;
            }
            if read(&kept).is_of(name, file) {
                let left = safe_fs::metadata(&kept.join(LIST))?.map_or(0, |m| m.modified);
                fitting.push((left, folder));
            }
        }
        // The one that was left last.
        Ok(fitting.into_iter().max().map_or(exact, |(_, folder)| folder))
    }

    /// Notes in the folder `new`, which becomes a part of `files`, which programs have left them, when there is anything in one.
    pub(crate) fn note_programs(&self, b: &BottleFile, files: &Path, new: &Path) -> Result<()> {
        if !holds_files(files)? && !holds_files(new)? {
            return Ok(());
        }
        write_list(b, &new.join(OTHER_SAVED_DATA))
    }

    /// Puts what an earlier bottle has kept from the folders of its programs into the folders that these programs have now. After
    /// they were put there, and before anybody opens them; can be done again. Returns the files that were there and gave way.
    pub fn bring_saves_beside(&self, b: &BottleFile, tree: u32, added: &[Added<'_>]) -> Result<Vec<PathBuf>> {
        let drive = Place::tree(&self.layout().tree(b.id, tree)).drive;
        let mut gave_way = Vec::new();
        for a in added {
            let Some(own) = progress::folder_of(a.program) else {
                continue;
            };
            let kept = kept_beside(&self.kept_data(b), a)?;
            if kept.is_empty() {
                continue;
            }
            let newest_other = newest_of_the_copy(&drive, &own, &kept)?;
            for (below, file) in kept {
                let target = own.join(&below);
                match safe_fs::metadata(&drive.join(&target))? {
                    Some(there) if (there.size, there.modified) == (file.size, file.seconds()) => continue,
                    Some(there) if there.kind == Kind::File => {
                        if saves::wins(&below, file.metadata(), there, newest_other) == Wins::New {
                            // Ours stays where it was kept.
                            continue;
                        }
                        gave_way.push(target.clone());
                    }
                    // Files that belong to the copy are worth more than a single one.
                    Some(there) if there.kind == Kind::Folder => continue,
                    _ => {}
                }
                progress::copy(&self.kept_data(b).join(&file.path), &drive, &target)?;
            }
        }
        Ok(gave_way)
    }

    /// Files in the folder of this program that came back from an earlier bottle and are still what they were. They are older
    /// than the copy they lie in, and all the same the person's. Below the drive, in lower case.
    pub fn brought_back(&self, b: &BottleFile, tree: u32, added: &Added<'_>) -> Result<BTreeSet<String>> {
        let drive = Place::tree(&self.layout().tree(b.id, tree)).drive;
        let Some(own) = progress::folder_of(added.program) else {
            return Ok(BTreeSet::new());
        };
        let mut found = BTreeSet::new();
        for (below, file) in kept_beside(&self.kept_data(b), added)? {
            let path = own.join(below);
            let there = safe_fs::metadata(&drive.join(&path))?;
            if there.is_some_and(|t| (t.size, t.modified) == (file.size, file.seconds())) {
                found.insert(path.to_string_lossy().to_lowercase());
            }
        }
        Ok(found)
    }

    /// Keeps a copy of a file that another one is about to replace. `path` is below the drive of this tree.
    pub fn set_aside(&self, b: &BottleFile, tree: u32, path: &Path) -> Result<()> {
        // Files of one change come one by one, and belong together.
        let files = self.layout().program_files(&b.files_folder);
        let aside = first_aside(&files, &local_time(SystemTime::now()), |folder| {
            is_free(&folder.join(path))
        })?;
        let from = Place::tree(&self.layout().tree(b.id, tree)).drive.join(path);
        progress::copy(&from, &aside, path)
    }

    fn kept_data(&self, b: &BottleFile) -> PathBuf {
        self.layout().program_files(&b.files_folder).join(OTHER_SAVED_DATA)
    }
}

/// The folder in a files folder for what gives way now. Two changes in the same second get one each.
pub(crate) fn new_aside(files: &Path) -> Result<PathBuf> {
    first_aside(files, &local_time(SystemTime::now()), is_free)
}

fn first_aside(files: &Path, time: &str, is_free: impl Fn(&Path) -> Result<bool>) -> Result<PathBuf> {
    let folder = files.join(SET_ASIDE);
    let name = first_free(time, |name| is_free(&folder.join(name)))?;
    Ok(folder.join(name))
}

/// Fails when nobody can tell, for example in a folder that may not be read.
fn is_free(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(false),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(true),
        Err(e) => Err(e).at("look at", path),
    }
}

/// Like `2026-12-26 08.14.05`: people look for a day in Finder, which takes no colons.
fn local_time(at: SystemTime) -> String {
    let since = at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let since = libc::time_t::try_from(since).unwrap_or(0);
    // SAFETY: zeroes are a valid `tm`, and `localtime_r` writes to nothing else.
    let t = unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&since, &mut t);
        t
    };
    format!(
        "{:04}-{:02}-{:02} {:02}.{:02}.{:02}",
        t.tm_year + 1900,
        t.tm_mon + 1,
        t.tm_mday,
        t.tm_hour,
        t.tm_min,
        t.tm_sec
    )
}

/// What was kept from the folder of this program, by its path below that folder. Of two the newer.
pub(crate) fn kept_beside(kept: &Path, added: &Added<'_>) -> Result<BTreeMap<PathBuf, Found>> {
    let own = progress::folder_of(added.program);
    let file = file_name(added.program);
    let list = read(kept).programs;
    let mut newest: BTreeMap<PathBuf, Found> = BTreeMap::new();
    let mut folders = beside_folders(kept, &list)?;
    folders.extend(
        own.clone()
            .filter(|o| safe_fs::exists(&kept.join(o)) && !folders.contains(o)),
    );
    for folder in folders {
        let listed = list.iter().filter(|p| Path::new(&p.folder) == folder);
        let is_its = own.as_ref().is_some_and(|o| o.as_os_str().eq_ignore_ascii_case(&folder))
                || listed.clone().any(|p| p.main && added.main || p.file.eq_ignore_ascii_case(&file))
                // The list of what is there is lost.
                || list.is_empty() && added.main;
        if !is_its {
            continue;
        }
        for found in progress::everything_in(kept, &folder)? {
            let below = found.path.strip_prefix(&folder).unwrap_or(&found.path).to_owned();
            let older = newest.get(&below).is_none_or(|f| f.changed < found.changed);
            if older {
                newest.insert(below, found);
            }
        }
    }
    Ok(newest)
}

/// The same for a copy that somebody has brought back.
pub(crate) fn add_list(kept: &Path, from: &Path) -> Result<()> {
    let mut left = read(kept);
    left.schema = 1;
    left.add(read(from));
    safe_fs::create_dir_all(kept)?;
    files::write(&kept.join(LIST), &left)
}

/// Notes the programs of a bottle beside what they have saved.
pub(crate) fn write_list(b: &BottleFile, kept: &Path) -> Result<()> {
    let main = b.programs.iter().position(|p| p.shown).unwrap_or(0);
    let programs = b.programs.iter().enumerate().filter_map(|(at, p)| {
        let Target::Windows { path } = &p.target else {
            return None;
        };
        Some(LeftProgram {
            name: p.name.clone(),
            file: path.rsplit(['\\', '/']).next()?.to_owned(),
            folder: progress::folder_of(p).map_or(String::new(), |f| f.to_string_lossy().into_owned()),
            main: at == main,
        })
    });
    let mut left = Left {
        schema: 1,
        programs: programs.collect(),
    };
    // Saves of an earlier copy still lie where that one had its folder.
    left.add(read(kept));
    safe_fs::create_dir_all(kept)?;
    files::write(&kept.join(LIST), &left)
}

/// Folders of programs in what was kept.
pub(crate) fn beside(kept: &Path) -> Result<Vec<OwnFolder>> {
    let list = read(kept).programs;
    let folders = beside_folders(kept, &list)?.into_iter().map(|path| OwnFolder {
        path,
        since: 0,
        given: false,
    });
    Ok(folders.collect())
}

fn beside_folders(kept: &Path, list: &[LeftProgram]) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for listed in list.iter().filter(|p| !p.folder.is_empty()) {
        let folder = PathBuf::from(&listed.folder);
        // People can write into the list.
        let is_sound = folder.iter().all(|n| n.to_str().is_some_and(safe_fs::is_plain_name));
        if is_sound && !found.contains(&folder) {
            found.push(folder);
        }
    }
    for (name, kind) in if_there(safe_fs::list(kept))?.unwrap_or_default() {
        let is = |names: &[&str]| names.iter().any(|n| name.eq_ignore_ascii_case(n));
        if kind != Kind::Folder || is(&["users", progress::FOR_ALL_USERS, "windows"]) {
            continue;
        }
        // In a folder there that no listed program had, somebody else has saved: it goes back to where it was. Only for what we
        // put there the name does not say whose it is.
        if is(&progress::PROGRAM_FOLDERS) && (list.is_empty() || is(&[progress::PROGRAMS])) {
            for (inner, kind) in safe_fs::list(&kept.join(&name))? {
                let folder = Path::new(&name).join(inner);
                if kind == Kind::Folder && !found.contains(&folder) {
                    found.push(folder);
                }
            }
        } else if list.is_empty() {
            found.push(name.into());
        }
    }
    found.retain(|f| safe_fs::exists(&kept.join(f)));
    Ok(found)
}

/// The last change among the files of a copy that are neither saves nor ours. For what an installer has written nobody can tell
/// from its date that it was played.
fn newest_of_the_copy(drive: &Path, own: &Path, kept: &BTreeMap<PathBuf, Found>) -> Result<u64> {
    if !own.starts_with(progress::PROGRAMS) {
        return Ok(u64::MAX);
    }
    let files = progress::everything_in(drive, own)?;
    let others = files.iter().filter(|f| {
        let below = f.path.strip_prefix(own).unwrap_or(&f.path);
        let is_ours = kept
            .get(below)
            .is_some_and(|k| (k.size, k.changed) == (f.size, f.changed));
        !saves::is_save(below) && !is_ours
    });
    Ok(others.map(Found::seconds).max().unwrap_or(u64::MAX))
}

/// Beside what was kept. Nothing when there is no list, or a damaged one: then the names of the folders have to do.
pub(crate) fn read(kept: &Path) -> Left {
    match if_there(files::read::<Left>(&kept.join(LIST))) {
        Ok(left) => left.unwrap_or_default(),
        Err(e) => {
            tracing::warn!("a list of programs cannot be used: {e}");
            Left::default()
        }
    }
}

pub(crate) fn file_name(p: &ProgramEntry) -> String {
    match &p.target {
        Target::Windows { path } => path.rsplit(['\\', '/']).next().unwrap_or_default().to_owned(),
        Target::SteamGame { .. } => String::new(),
    }
}

/// The same program, maybe in another version? Its name without the version says so, or its name without any number together
/// with its file: "Portal" and "Portal 2" are two, and their files have two names.
fn is_same(p: &LeftProgram, name: &str, file: Option<&str>) -> bool {
    /// Many programs are called that.
    const COMMON: [&str; 8] = ["app", "game", "launcher", "main", "nw", "play", "setup", "start"];
    let numbers = |w: &String| w.chars().all(|c| c.is_ascii_digit());
    let words = |name: &str| -> Vec<String> {
        let lower = name.to_lowercase();
        let words = lower.split_whitespace().map(|w| w.trim_matches(['(', ')', '-', ',']));
        let is_version = |w: &str| {
            let w = w.strip_prefix('v').unwrap_or(w);
            w.contains('.') && w.starts_with(|c: char| c.is_ascii_digit()) || matches!(w, "x64" | "x86" | "version")
        };
        words
            .filter(|w| !w.is_empty() && !is_version(w))
            .map(str::to_owned)
            .collect()
    };
    let (a, b) = (words(&p.name), words(name));
    if !a.is_empty() && a == b {
        return true;
    }
    let without = |all: Vec<String>| all.into_iter().filter(|w| !numbers(w)).collect::<Vec<_>>();
    let (a, b) = (without(a), without(b));
    let is_its_file = file.is_some_and(|f| {
        let stem = f.rsplit_once('.').map_or(f, |(stem, _)| stem).to_lowercase();
        f.eq_ignore_ascii_case(&p.file) && !COMMON.contains(&stem.as_str())
    });
    !a.is_empty() && a == b && is_its_file
}

/// Is there any file below this folder, besides what Finder leaves?
fn holds_files(folder: &Path) -> Result<bool> {
    let files = progress::everything_in(folder, Path::new(""))?;
    Ok(files
        .iter()
        .any(|f| f.path.file_name().is_some_and(|n| n != ".DS_Store")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn what_gives_way_in_the_same_second_stays() {
        let dir = tempfile::tempdir().unwrap();
        let time = "2026-12-26 08.14.05";
        let next = || first_aside(dir.path(), time, is_free).unwrap();
        for name in [time, "2026-12-26 08.14.05 2", "2026-12-26 08.14.05 3"] {
            let folder = next();
            assert_eq!(folder, dir.path().join(SET_ASIDE).join(name));
            fs::create_dir_all(&folder).unwrap();
        }
        // Another file of the same change goes to the first ones.
        let of_file = |name: &'static str| {
            let is_free = move |folder: &Path| is_free(&folder.join(name));
            first_aside(dir.path(), time, is_free).unwrap()
        };
        fs::write(of_file("a.sav").join("a.sav"), "").unwrap();
        assert_eq!(of_file("b.sav"), dir.path().join(SET_ASIDE).join(time));
        assert_eq!(
            of_file("a.sav"),
            dir.path().join(SET_ASIDE).join("2026-12-26 08.14.05 2")
        );
    }

    /// Somebody has taken away the right to look into it.
    #[test]
    fn a_folder_that_cannot_be_looked_into_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(SET_ASIDE);
        fs::create_dir(&folder).unwrap();
        let mode = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
        mode(0o000);
        let aside = new_aside(dir.path());
        mode(0o755);
        assert_eq!(aside.unwrap_err().code, Code::Internal);
    }
}
