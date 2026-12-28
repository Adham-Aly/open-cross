//! Removing a bottle, and what that is about.
//!
//! A bottle goes with everything that belongs to it, or without what somebody has made with its programs. Before it goes, a
//! mark in its folder names what lies elsewhere and goes along. Then `bottle.toml` leaves its place: from that moment on no
//! program of it is in the library, and whatever is interrupted is finished at the next start.

use crate::{
    added,
    failure::{At, if_there},
    files,
    kept::SET_ASIDE,
    progress::{self, FOR_ALL_USERS, OwnFolder, PROGRAMS, Place, What},
    registry::{self, Engines},
    safe_fs::{self, Kind, Metadata},
    saves,
    steam::{self, SteamFolder},
    store::{OTHER_SAVED_DATA, Store},
};
use oc_model::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// Stands for a files folder that does not exist yet. No bottle has one with such a name.
const NEW: &str = ".new";
/// Beside the files folders, with the number of the bottle: files that go.
const REMOVED: &str = ".removed-";
/// In the folder of a bottle: what goes with it. Counts only once `bottle.toml` is gone.
const MARK: &str = "deleted.toml";
/// Finder leaves these in folders it has shown.
pub(crate) const BY_FINDER: [&str; 2] = [".DS_Store", ".localized"];

/// What lies elsewhere and goes with a bottle.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Going {
    schema: u32,
    /// The files folder, by its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    files: Option<String>,
    /// The folders of Steam, with its games. Each has the mark of this bottle, or it is somebody else's by now and stays.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    games: Vec<PathBuf>,
}

/// What removing a bottle with everything takes away, besides Steam's games. All of it together is the space that comes back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goes {
    /// Where saves and settings are.
    pub saves: Vec<SavePlace>,
    /// Other files in the files folder.
    pub documents: Documents,
    /// The rest: programs and Windows' own files.
    pub program: u64,
    /// Files that programs have written and `save_copy` leaves out. They are in `program`.
    pub left_out: Vec<LeftOut>,
    /// Folders that cannot be looked into: there may be more than all of this says.
    pub unread: Vec<PathBuf>,
}
/// Files that are made again when they are missing, that Windows has for itself, or that belong to a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// All of them are in this folder.
    pub path: PathBuf,
    pub count: u64,
    pub bytes: u64,
    /// They are temporary, made again when they are missing, or Windows' own. The others only look like parts of a program.
    pub remade: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Documents {
    pub count: u64,
    pub bytes: u64,
    /// The folder that all of them are in.
    pub path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holds {
    /// The files folder.
    Files,
    /// The program itself.
    OwnFolder,
    /// What it saves for this user.
    AppData,
    /// What it saves for all users.
    AllUsers,
    /// `path` is a key and no folder.
    Registry,
    /// Somewhere on its drive.
    Elsewhere,
}
/// Where a program has saved something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavePlace {
    pub holds: Holds,
    pub path: PathBuf,
    pub bytes: u64,
}

impl Store {
    /// Removes the bottle, its logs and, if wanted, its files folder. The caller has stopped it. From one moment to the next
    /// it is not listed and its files folder has left its place, so that a program added again meanwhile gets a new one.
    /// Finishes an interrupted removal, whatever `files_too` says then. Refuses when `bottle.toml` is damaged, and changes
    /// nothing when the files folder cannot be moved. Succeeds when there is no such bottle.
    ///
    /// Without `files_too`, what programs have saved inside the bottle goes into the files folder first. When a single file
    /// cannot be copied, nothing is removed.
    pub fn delete(&self, id: BottleId, files_too: bool) -> Result<()> {
        if files_too {
            return self.delete_with_games(id, &[]);
        }
        if_there(self.load(id))?;
        self.keep_saves(id)?;
        self.delete_kept(id)
    }

    /// The same without the files, after `keep_saves`. Also for a bottle whose `bottle.toml` is damaged: its saves get a files
    /// folder of their own, because nobody knows which one was its.
    pub fn delete_kept(&self, id: BottleId) -> Result<()> {
        self.put_saves_in_place(id)?;
        match self.load(id) {
            Err(e) if e.code == Code::BadData => self.delete_damaged(id)?,
            _ => self.go(id, false, &[])?,
        }
        self.forget_kept_saves(id)
    }

    /// The same with the files, and with these folders of Steam and its games, as `steam_folders` has told them. Those that do
    /// not go stay.
    pub fn delete_with_games(&self, id: BottleId, games: &[SteamFolder]) -> Result<()> {
        let done = self.go(id, true, games);
        if !matches!(self.load(id), Err(e) if e.code == Code::NotFound) {
            return done;
        }
        // Otherwise the next start would take saves that were copied out once for the only ones, and put them back.
        done.and(self.forget_kept_saves(id))
    }

    /// The same without the files, for a bottle whose first install did not succeed. What Steam has put into a new folder goes
    /// as well.
    pub fn delete_unfinished(&self, id: BottleId) -> Result<()> {
        let begun = if_there(self.load(id))?.is_some_and(|b| b.live_tree == 0);
        let games = if begun {
            self.made_steam_folders(id)?
        } else {
            Vec::new()
        };
        self.go(id, false, &games)
    }

    fn go(&self, id: BottleId, files_too: bool, games: &[SteamFolder]) -> Result<()> {
        let mut programs = Vec::new();
        let mut is_new = false;
        // With the files somebody has deleted a program. Otherwise it may be an install that failed, which its log explains.
        let mut is_deleted = files_too;
        let going = {
            let _changing = self.changing()?;
            match self.load(id) {
                Ok(b) => {
                    let going = self.unlist(&b, files_too, games)?;
                    (programs, is_new) = (b.programs, true);
                    going
                }
                Err(e) if e.code == Code::NotFound => match self.begun(id) {
                    Some(going) => {
                        is_deleted = true;
                        self.move_files(id, &going)?;
                        going
                    }
                    None if files_too => return Err(e),
                    None => Going::default(),
                },
                Err(e) => return Err(e),
            }
        };
        if is_deleted && let Err(e) = self.flush_disk() {
            // Only a power failure in the next moment could bring back a program without its files.
            tracing::warn!("{e}");
        }
        self.free_steam_folders(id, &going.games);
        // One failure keeps nothing else from being removed; the first is reported.
        let mut result = safe_fs::remove_tree(&self.removed_files(id)).and(self.remove_earlier(id));
        let mut waits = false;
        for games in &going.games {
            // Its disk may come back. That is told once.
            match steam::require_disk(games) {
                Err(e) if !is_new => {
                    tracing::info!(bottle = %id, "a folder of Steam's is left for later: {e}");
                    waits = true;
                }
                there => result = result.and(there.and_then(|()| steam::remove_of(games, id))),
            }
        }
        for p in programs {
            result = result.and(safe_fs::remove_tree(&self.layout().logs(p.id)));
        }
        if is_deleted {
            result = result.and(self.remove_job_logs(id));
        }
        result = result.and(self.forget_servers(id));
        // On a disk that is not there it can wait for ever.
        if let Err(e) = self.remove_unfinished_copy(id) {
            tracing::warn!("an unfinished copy stays: {e}");
        }
        // The bottle's folder goes last: as long as it is there, `ids` names it and the removal can be finished.
        let rest = match result {
            Ok(()) if !waits => self.layout().bottle(id),
            _ => self.trees_folder(id),
        };
        result.and(safe_fs::remove_tree(&rest))
    }

    fn remove_job_logs(&self, id: BottleId) -> Result<()> {
        self.job_logs(id)?.iter().try_for_each(|log| safe_fs::remove(log))
    }

    /// The logs of its installs, the oldest first. Each names the bottle it was about.
    pub fn job_logs(&self, id: BottleId) -> Result<Vec<PathBuf>> {
        /// The name is at the beginning.
        const HEAD: u64 = 64 << 10;
        let folder = self.layout().own_logs();
        let line = format!("Bottle: {id}");
        let mut found = Vec::new();
        for (name, kind) in if_there(safe_fs::list(&folder))?.unwrap_or_default() {
            if kind != Kind::File || !name.starts_with("job-") {
                continue;
            }
            let path = folder.join(name);
            let file = safe_fs::open_read(&path)?;
            let written = file.metadata().and_then(|m| m.modified()).at("read", &path)?;
            let mut head = Vec::new();
            file.take(HEAD).read_to_end(&mut head).at("read", &path)?;
            if String::from_utf8_lossy(&head).lines().any(|l| l == line) {
                found.push((written, path));
            }
        }
        found.sort();
        Ok(found.into_iter().map(|(_, path)| path).collect())
    }

    /// Takes `bottle.toml` away and the files folder out of its place: both or none. Returns what is left to be removed.
    fn unlist(&self, b: &BottleFile, files_too: bool, games: &[SteamFolder]) -> Result<Going> {
        let file = self.layout().bottle_file(b.id);
        // One that was not begun after all would take the files along later.
        safe_fs::remove(&self.mark(b.id))?;
        let mut going = Going {
            schema: 1,
            files: files_too.then(|| b.files_folder.clone()),
            games: games.iter().filter(|g| g.goes).map(|g| g.path.clone()).collect(),
        };
        if going.files.is_none() && going.games.is_empty() {
            safe_fs::remove(&file)?;
            return Ok(going);
        }
        self.require_own_files_folder(b)?;
        let aside = file.with_extension("removed");
        let begin = || {
            files::write(&self.mark(b.id), &going)?;
            fs::rename(&file, &aside).at("rename", &file)?;
            self.move_files(b.id, &going).or_else(|e| {
                fs::rename(&aside, &file).at("put back", &file)?;
                Err(e)
            })
        };
        match begin() {
            // Not even room for that, and removing is how people make some. Our caller's lock keeps others from getting the
            // folder meanwhile.
            Err(e) if e.code == Code::DiskFull => {
                safe_fs::remove(&file)?;
                let files = going.files.as_ref().map(|f| self.layout().program_files(f));
                files.map_or(Ok(()), |files| safe_fs::remove_tree(&files))?;
            }
            begun => begun?,
        }
        going.files = None;
        Ok(going)
    }

    /// Takes the files folder of a bottle that is going out of the way, when nobody has got it since.
    fn move_files(&self, id: BottleId, going: &Going) -> Result<()> {
        let Some(folder) = going.files.as_ref().filter(|f| safe_fs::is_plain_name(f)) else {
            return Ok(());
        };
        if !self.files_folder_used(folder, Some(id))? {
            match safe_fs::rename(&self.layout().program_files(folder), &self.removed_files(id)) {
                Err(e) if e.code != Code::NotFound => return Err(e),
                _ => {}
            }
        }
        // What gets this name from now on is somebody else's.
        let rest = Going {
            files: None,
            ..going.clone()
        };
        files::write(&self.mark(id), &rest)
    }

    fn mark(&self, id: BottleId) -> PathBuf {
        self.layout().bottle(id).join(MARK)
    }
    fn removed_files(&self, id: BottleId) -> PathBuf {
        self.layout().program_files(&format!("{REMOVED}{id}"))
    }
    /// Files that somebody has deleted with their program. As long as there is the bottle, `delete` finishes that.
    pub(crate) fn remove_forgotten_files(&self) -> Result<()> {
        let (ids, folders) = (self.ids()?, self.layout().program_files(""));
        let mut result = Ok(());
        for (name, _) in if_there(safe_fs::list(&folders))?.unwrap_or_default() {
            let id = name.strip_prefix(REMOVED).and_then(|id| id.parse::<BottleId>().ok());
            if id.is_some_and(|id| !ids.contains(&id)) {
                result = result.and(safe_fs::remove_tree(&folders.join(name)));
            }
        }
        result
    }
    /// A removal that an earlier run could not finish.
    fn begun(&self, id: BottleId) -> Option<Going> {
        if_there(files::read(&self.mark(id))).unwrap_or_else(|e| {
            tracing::error!(bottle = %id, "nobody knows any more what goes with it: {e}");
            None
        })
    }

    /// By how much the files folder would grow if the bottle were removed now without `files_too`: what programs have saved
    /// inside the bottle. Only looks, also while programs run.
    pub fn size_in_bottle(&self, id: BottleId) -> Result<u64> {
        let (tree, files, what, engines) = match self.load(id) {
            Ok(b) if b.live_tree == 0 => return Ok(0),
            Ok(b) => {
                let engines = self.engines_names(&b.engine);
                (b.live_tree, b.files_folder.clone(), self.own(&b, 0)?, engines)
            }
            Err(e) if e.code == Code::NotFound => return Ok(0),
            Err(_) => match self.trees(id)?.last() {
                Some(newest) => {
                    let what = self.own_of_damaged(id, *newest)?;
                    (*newest, String::from(NEW), what, Engines::default())
                }
                None => return Ok(0),
            },
        };
        let kept = self.layout().program_files(&files).join(OTHER_SAVED_DATA);
        let tree = self.layout().tree(id, tree);
        progress::size(&Place::tree(&tree), &Place::kept(&kept), &what, &engines)
    }

    /// What removing this bottle with its files takes away. Only looks.
    pub fn what_goes(&self, id: BottleId) -> Result<Goes> {
        let b = self.load(id)?;
        let (inside, left_out, mut unread) = self.saved_by_place(&b)?;
        let bytes: u64 = inside.iter().map(|p| p.bytes).sum();
        let (saves, documents) = files_of(&self.layout().program_files(&b.files_folder), &mut unread)?;
        Ok(Goes {
            saves: saves.into_iter().chain(inside).collect(),
            documents,
            program: self.own_size(id)?.saturating_sub(bytes),
            left_out,
            unread,
        })
    }

    /// Where the programs of the bottle are and where they have saved something, besides the files folder. Of a program's own
    /// folder the whole size. Only looks.
    pub fn save_places(&self, id: BottleId) -> Result<Vec<SavePlace>> {
        let b = self.load(id)?;
        let drive = Place::tree(&self.layout().tree(id, b.live_tree)).drive;
        let mut places = Vec::new();
        for p in self.program_folders(&b)? {
            let path = drive.join(&p.path);
            if p.path != Path::new(FOR_ALL_USERS) && safe_fs::exists(&path) {
                places.push(SavePlace {
                    holds: Holds::OwnFolder,
                    bytes: safe_fs::folder_size(&path)?,
                    path,
                });
            }
        }
        let saved = self.saved_by_place(&b)?.0.into_iter();
        places.extend(saved.filter(|p| p.holds != Holds::OwnFolder));
        Ok(places)
    }

    /// What programs have saved inside the bottle: by maker or program, the folder that all of its files have in common.
    /// Then what is left out, and folders that cannot be looked into.
    fn saved_by_place(&self, b: &BottleFile) -> Result<(Vec<SavePlace>, Vec<LeftOut>, Vec<PathBuf>)> {
        let tree = self.layout().tree(b.id, b.live_tree);
        let place = Place::tree(&tree);
        let programs = self.program_folders(b)?;
        let mut groups: BTreeMap<(Holds, PathBuf), (PathBuf, u64)> = BTreeMap::new();
        let saved = progress::saved(&place, &self.own(b, 0)?)?;
        for file in saved.files {
            let parts: Vec<&str> = file.path.iter().filter_map(|p| p.to_str()).collect();
            let is = |at: usize, name: &str| parts.get(at).is_some_and(|p| p.eq_ignore_ascii_case(name));
            let folder = file.path.parent().unwrap_or(Path::new(""));
            let own_folder = programs
                .iter()
                .find(|p| p.path != Path::new(FOR_ALL_USERS) && file.path.starts_with(&p.path));
            let (group, inner) = match own_folder {
                Some(own) => {
                    let below = file.path.strip_prefix(&own.path).unwrap_or(&file.path);
                    if saves::may_be_a_download(below, file.size) {
                        continue;
                    }
                    ((Holds::OwnFolder, own.path.clone()), own.path.clone())
                }
                None => {
                    let holds = match () {
                        () if is(0, "users") && is(2, "appdata") => Holds::AppData,
                        () if is(0, FOR_ALL_USERS) => Holds::AllUsers,
                        () => Holds::Elsewhere,
                    };
                    ((holds, progress::makers_folder(&file.path)), folder.to_owned())
                }
            };
            let entry = groups.entry(group).or_insert((inner.clone(), 0));
            entry.0 = in_common(&entry.0, &inner);
            entry.1 += file.size;
        }
        let mut found: Vec<_> = groups
            .into_iter()
            .map(|((holds, _), (path, bytes))| SavePlace {
                holds,
                path: place.drive.join(path),
                bytes,
            })
            .collect();
        let text = if_there(safe_fs::read(&place.registry, progress::MOST_REGISTRY))?.unwrap_or_default();
        let keys = registry::programs_keys(&text, &self.engines_names(&b.engine)).into_iter();
        found.extend(keys.map(|(key, bytes)| SavePlace {
            holds: Holds::Registry,
            path: format!("HKEY_CURRENT_USER\\{key}").into(),
            bytes,
        }));
        let left_out = saved.left_out.into_iter().map(|(folder, left)| LeftOut {
            path: place.drive.join(folder),
            count: left.count,
            bytes: left.bytes,
            remade: left.remade,
        });
        let unread = saved.unread.iter().map(|folder| place.drive.join(folder));
        Ok((found, left_out.collect(), unread.collect()))
    }

    /// Removes a bottle whose `bottle.toml` is damaged, which the caller has stopped, with all that programs have saved inside
    /// it. Nobody knows any more which files folder is its own, so that stays.
    pub fn delete_damaged(&self, id: BottleId) -> Result<()> {
        self.free_steam_folders(id, &[]);
        self.forget_servers(id)?;
        self.remove_earlier(id)?;
        safe_fs::remove_tree(&self.layout().bottle(id))
    }

    /// The engine's servers leave a folder for each tree, outside of ours. Only the tree tells which one it is.
    fn forget_servers(&self, id: BottleId) -> Result<()> {
        for tree in self.trees(id)? {
            self.forget_server(id, tree);
        }
        Ok(())
    }

    /// What programs have saved in this tree, when `bottle.toml` is damaged and nobody knows which they are. The receipts still
    /// tell when the first of them was installed.
    pub(crate) fn own_of_damaged(&self, id: BottleId, tree: u32) -> Result<What> {
        let receipts = if_there(safe_fs::list(&self.layout().receipts(id)))?.unwrap_or_default();
        let mut installed = Vec::new();
        for (name, _) in receipts {
            if let Some(Ok(program)) = name.strip_suffix(".toml").map(str::parse) {
                installed.extend(self.sound_receipt(id, program)?);
            }
        }
        // Without any, all of it counts.
        let since = installed.iter().map(|r| r.first_ready).min().unwrap_or(0);
        let ready = installed.iter().map(|r| r.ready).max().unwrap_or(0);
        let tree = self.layout().tree(id, tree);
        let folder = |path: &str, given| OwnFolder {
            path: path.into(),
            since,
            given,
        };
        Ok(What::Own {
            since: 0,
            placed: progress::tells_since(&tree, ready)?,
            known: added::placed(&tree).files,
            programs: vec![folder(FOR_ALL_USERS, false), folder(PROGRAMS, true)],
            added: added::as_added(&tree)?,
        })
    }
}

/// Is this a save or a setting in a files folder, and no document?
pub(crate) fn is_save_in_files(path: &Path) -> bool {
    let top = path.iter().next().unwrap_or_default();
    [OTHER_SAVED_DATA, SET_ASIDE, "Saved Games"].iter().any(|n| top == *n)
        || saves::is_save(path)
        || saves::is_setting(path)
}

/// Where saves are in a files folder, and what else is there.
fn files_of(folder: &Path, unread: &mut Vec<PathBuf>) -> Result<(Vec<SavePlace>, Documents)> {
    let mut saves: Option<(PathBuf, u64)> = None;
    let mut documents: Option<(PathBuf, u64, u64)> = None;
    // Behind a link they are not ours: only the link goes.
    let is_link = safe_fs::metadata(folder)?.is_some_and(|m| m.kind == Kind::Link);
    let mut sort = |path: &Path, about: Metadata| {
        let parent = path.parent().unwrap_or(Path::new(""));
        if is_save_in_files(path) {
            let (common, bytes) = saves.get_or_insert_with(|| (parent.to_owned(), 0));
            *common = in_common(common, parent);
            *bytes += about.size;
        } else {
            let (common, count, bytes) = documents.get_or_insert_with(|| (parent.to_owned(), 0, 0));
            *common = in_common(common, parent);
            *count += 1;
            *bytes += about.size;
        }
        Ok(())
    };
    if !is_link {
        unread.extend(each_file(folder, &mut sort)?);
    }
    let saves = saves.map(|(path, bytes)| SavePlace {
        holds: Holds::Files,
        path: folder.join(path),
        bytes,
    });
    let (path, count, bytes) = documents.unwrap_or_default();
    let documents = Documents {
        count,
        bytes,
        path: folder.join(path),
    };
    Ok((saves.into_iter().collect(), documents))
}

/// Every regular file below a folder of the person's, by its path there. Leaves out links and what Finder has made.
/// Returns folders that cannot be read.
pub(crate) fn each_file(folder: &Path, visit: &mut dyn FnMut(&Path, Metadata) -> Result<()>) -> Result<Vec<PathBuf>> {
    let mut unread = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(below) = folders.pop() {
        let there = folder.join(&below);
        let entries = match if_there(safe_fs::list(&there)) {
            // A program has taken the right away.
            Err(e) if safe_fs::is_refused(&e) => safe_fs::make_readable(&there)
                .and_then(|()| safe_fs::list(&there))
                .map(Some),
            entries => entries,
        };
        let entries = entries.unwrap_or_else(|e| {
            tracing::warn!("{e}");
            unread.push(there);
            None
        });
        for (name, kind) in entries.unwrap_or_default() {
            let path = below.join(&name);
            match kind {
                Kind::Folder => folders.push(path),
                Kind::File if !BY_FINDER.contains(&name.as_str()) => {
                    // Gone meanwhile.
                    if let Some(about) = safe_fs::metadata(&folder.join(&path))? {
                        visit(&path, about)?;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(unread)
}

/// The folder that both are in, or are.
fn in_common(a: &Path, b: &Path) -> PathBuf {
    let same = a.iter().zip(b.iter()).take_while(|(a, b)| a == b);
    same.map(|(a, _)| a).collect()
}
