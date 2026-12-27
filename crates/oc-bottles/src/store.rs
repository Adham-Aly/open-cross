use crate::{
    added::{self, Placed},
    disk,
    failure::{At, bad_data, if_there, internal},
    files, kept,
    lock::{Kind, Lock, lock, lock_folder},
    progress::{self, Found, OwnFolder, Place, What},
    registry::{self, Engines},
    safe_fs::{self, is_plain_name, real_path},
};
use oc_model::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

/// Sessions and logs kept for each program.
const KEEP: usize = 10;
/// Good endings on the live tree after which nobody needs the previous one.
const SETTLED: usize = 3;
/// Folders of the Windows user that are links to the files folder. The desktop is none: installers put their shortcuts there.
pub const USER_FOLDERS: [&str; 6] = ["Documents", "Downloads", "Music", "Pictures", "Saved Games", "Videos"];
/// Beside them, when a bottle was removed: what its programs had saved elsewhere.
pub const OTHER_SAVED_DATA: &str = "Other Saved Data";

/// Beside the files folders: marks a bottle that is being copied. No bottle's folder begins with a dot.
const COPY: &str = ".copy-";

/// Everything about bottles on disk. Clones share one state; several stores, also in several processes, may work on the
/// same folder.
#[derive(Clone)]
pub struct Store {
    layout: Arc<Layout>,
    /// Damaged files already logged. Callers read the same folders every second.
    reported: Arc<Mutex<BTreeSet<PathBuf>>>,
}
/// Trees of the bottle may be changed. Unlocks when dropped.
pub struct Exclusive {
    _lock: Lock,
}
/// The bottle is in use, so its trees stay as they are. Unlocks when dropped.
pub struct Shared {
    _lock: Lock,
}

impl Store {
    pub fn new(layout: Layout) -> Self {
        // Links further up, like `/tmp`, are the person's or the system's own. From here on paths have none.
        let layout = Layout {
            support: real_path(&layout.support),
            files: real_path(&layout.files),
            ..layout
        };
        Self {
            layout: Arc::new(layout),
            reported: Arc::default(),
        }
    }

    pub(crate) fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Every bottle whose first install was committed, by name. Leaves out damaged ones and logs them.
    pub fn list(&self) -> Result<Vec<BottleFile>> {
        let mut bottles = Vec::new();
        for id in self.ids()? {
            match if_there(self.load(id)) {
                Ok(found) => bottles.extend(found.filter(|b| b.live_tree != 0)),
                Err(e) => self.report(&self.layout.bottle_file(id), &e),
            }
        }
        bottles.sort_by_cached_key(|b| (b.name.to_lowercase(), b.id));
        Ok(bottles)
    }

    /// Every bottle folder, also of bottles without a usable `bottle.toml`.
    pub fn ids(&self) -> Result<Vec<BottleId>> {
        let parse = |name: &str| name.parse().ok().filter(|id: &BottleId| id.to_string() == name);
        let mut ids: Vec<_> = folders(&self.layout.bottles())?
            .iter()
            .filter_map(|n| parse(n))
            .collect();
        ids.sort();
        Ok(ids)
    }

    pub fn load(&self, id: BottleId) -> Result<BottleFile> {
        let path = self.layout.bottle_file(id);
        let bottle: BottleFile = files::read(&path)?;
        if bottle.id != id {
            return Err(bad_data(&path, format!("belongs to bottle {}", bottle.id)));
        }
        check(&bottle).map_err(|why| bad_data(&path, why))?;
        Ok(bottle)
    }

    /// Writes the file of a new bottle and creates its folders. Refuses when there is one.
    pub fn save(&self, b: &BottleFile) -> Result<()> {
        require_sound(b)?;
        let _changing = self.changing()?;
        let path = self.layout.bottle_file(b.id);
        if fs::symlink_metadata(&path).is_ok() {
            return Err(internal(format!("bottle {} exists already", b.id)));
        }
        self.require_own_files_folder(b)?;
        for folder in [
            self.trees_folder(b.id),
            self.layout.sessions(b.id),
            self.layout.requests(b.id),
            self.layout.receipts(b.id),
            self.layout.icons(b.id),
            self.layout.hidden_launchers(b.id),
        ] {
            fs::create_dir_all(&folder).at("create", &folder)?;
        }
        files::write(&path, b)
    }

    /// The only way to change an existing file: reads, changes and writes it, one caller at a time across all processes.
    /// `change` must not call `save`, `update` or a deleting function. When it fails nothing is written.
    /// The caller then rewrites `rules.txt`.
    pub fn update(&self, id: BottleId, change: &mut dyn FnMut(&mut BottleFile) -> Result<()>) -> Result<BottleFile> {
        let _changing = self.changing()?;
        let before = self.load(id)?;
        let mut bottle = before.clone();
        change(&mut bottle)?;
        if bottle.id != id {
            return Err(internal("a bottle cannot change its ID"));
        }
        require_sound(&bottle)?;
        if bottle != before {
            files::write(&self.layout.bottle_file(id), &bottle)?;
        }
        Ok(bottle)
    }

    /// The bottle with this program, and the program's place in it.
    pub fn find(&self, p: ProgramId) -> Result<(BottleFile, usize)> {
        for bottle in self.list()? {
            if let Some(index) = bottle.programs.iter().position(|e| e.id == p) {
                return Ok((bottle, index));
            }
        }
        Err(OcError::new(Code::NotFound, format!("no bottle has program {p}")))
    }

    /// A folder name for a new bottle's files, made from an untrusted name. Adds a number when another bottle uses it, also
    /// when the disk only sees the same name written differently. A folder left by a removed bottle is used again: people
    /// find their files when they install the program once more. Not while a bottle is damaged: the folder may be its own.
    pub fn free_files_folder(&self, name: &str) -> Result<String> {
        first_free(&safe_name(name), |folder| {
            let can_be_used = match safe_fs::metadata(&self.layout.program_files(folder))? {
                Some(there) => there.kind == safe_fs::Kind::Folder && !self.any_damaged()?,
                None => true,
            };
            Ok(can_be_used && !self.files_folder_used(folder, None)?)
        })
    }

    pub(crate) fn any_damaged(&self) -> Result<bool> {
        let is_damaged = |id| matches!(self.load(id), Err(e) if e.code != Code::NotFound);
        Ok(self.ids()?.into_iter().any(is_damaged))
    }

    /// The first step of copying a bottle: clones its files folder into the mark of the copy, `.copy-<id>`. Returns the
    /// name of the folder they get, made from `name`: one that neither a bottle nor anything on the disk has.
    ///
    /// The mark says until `finish_copy` that everything of this bottle can go, its files included.
    pub fn clone_files(&self, from: &str, name: &str, new: BottleId) -> Result<String> {
        if !is_plain_name(from) {
            return Err(internal(format!("{from:?} is not a folder name")));
        }
        let from = self.layout.program_files(from);
        let folder = first_free(&safe_name(name), |folder| {
            let there = safe_fs::metadata(&self.layout.program_files(folder))?;
            Ok(there.is_none() && !self.files_folder_used(folder, None)?)
        })?;
        let files = self.copied_files(new);
        if safe_fs::metadata(&from)?.is_some() {
            disk::require_apfs_with_space(&from, 0)?;
            safe_fs::create_dir_all(&self.copy_mark(new))?;
            clone_readable(&from, &files)?;
        } else {
            safe_fs::create_dir_all(&files)?;
        }
        Ok(folder)
    }

    /// Moves the cloned files to their place. The bottle was saved before, with 0 as its live tree.
    pub fn place_copied_files(&self, new: &BottleFile) -> Result<()> {
        safe_fs::rename(
            &self.copied_files(new.id),
            &self.layout.program_files(&new.files_folder),
        )
    }

    /// Bottles that were being copied, whether that was finished or not.
    pub fn copies(&self) -> Result<Vec<BottleId>> {
        let id = |name: &String| name.strip_prefix(COPY)?.parse().ok();
        Ok(folders(&self.layout.program_files(""))?.iter().filter_map(id).collect())
    }

    /// The last step of copying a bottle, whether it went well or not. What was not committed goes completely.
    pub fn finish_copy(&self, new: BottleId) -> Result<()> {
        let made = if_there(self.load(new))?;
        if made.as_ref().is_none_or(|b| b.live_tree == 0) {
            if let Some(b) = &made
                // Still in the mark: then what has the name of the bottle's folder is not ours.
                && safe_fs::metadata(&self.copied_files(new))?.is_none()
            {
                self.require_own_files_folder(b)?;
                safe_fs::remove_tree(&self.layout.program_files(&b.files_folder))?;
            }
            self.delete(new, false)?;
        }
        safe_fs::remove_tree(&self.copy_mark(new))
    }

    fn copy_mark(&self, id: BottleId) -> PathBuf {
        self.layout.program_files(&format!("{COPY}{id}"))
    }
    fn copied_files(&self, id: BottleId) -> PathBuf {
        self.copy_mark(id).join("files")
    }

    /// `bottle-busy` when still taken after `wait`: 5 seconds after a stop, otherwise zero. Creates the folder of a new
    /// bottle.
    pub fn lock_exclusive(&self, id: BottleId, wait: Duration) -> Result<Exclusive> {
        let folder = self.layout.bottle(id);
        fs::create_dir_all(&folder).at("create", &folder)?;
        match lock(&self.layout.bottle_lock(id), Kind::Exclusive, wait)? {
            Some(lock) => Ok(Exclusive { _lock: lock }),
            None => Err(self.taken(id, Code::BottleBusy)),
        }
    }

    /// `bottle-changing` when still taken after `wait`, `not-found` when there is no such bottle.
    pub fn lock_shared(&self, id: BottleId, wait: Duration) -> Result<Shared> {
        match lock(&self.layout.bottle_lock(id), Kind::Shared, wait)? {
            Some(lock) => Ok(Shared { _lock: lock }),
            None => Err(self.taken(id, Code::BottleChanging)),
        }
    }

    /// One more than the highest number among trees and session files, so that no number is used twice.
    pub fn next_tree(&self, id: BottleId) -> Result<u32> {
        let mut highest = self.trees(id)?.last().copied().unwrap_or(0);
        for session in self.sessions(id)? {
            highest = highest.max(session.tree);
        }
        if let Some(b) = if_there(self.load(id))? {
            highest = highest.max(b.live_tree).max(b.previous_tree.unwrap_or(0));
        }
        highest
            .checked_add(1)
            .ok_or_else(|| internal(format!("bottle {id} has no tree numbers left")))
    }

    /// Clones the engine's template. The new tree is there completely or not at all.
    pub fn clone_template(&self, engine: &EngineId, to: (BottleId, u32)) -> Result<()> {
        if !self.layout.engine_ready(engine).is_file() {
            return Err(OcError::new(Code::EngineMissing, format!("{} is not set up", engine.0)));
        }
        self.clone_folder(&self.layout.template(engine), to)
    }

    /// Clones a stopped tree, for another install or another bottle. The new tree is there completely or not at all.
    pub fn clone_tree(&self, from: (BottleId, u32), to: (BottleId, u32)) -> Result<()> {
        self.clone_with(from, to, false)
    }

    /// The same for a newer engine: the clone holds the same installs, and still tells what was put into it since the last one.
    pub fn clone_for_engine(&self, id: BottleId, from: u32, to: u32) -> Result<()> {
        self.clone_with((id, from), (id, to), true)
    }

    fn clone_with(&self, from: (BottleId, u32), to: (BottleId, u32), same_installs: bool) -> Result<()> {
        // A clone has another date on everything, and this is told by those.
        let mut placed = self.placed_in(from.0, from.1).unwrap_or_else(|e| {
            tracing::warn!(bottle = %from.0, "nobody knows what was put into a tree: {e}");
            added::placed(&self.layout.tree(from.0, from.1))
        });
        if !same_installs {
            placed.since_install.clear();
        }
        self.clone_folder(&self.layout.tree(from.0, from.1), to)?;
        if placed == Placed::default() {
            return Ok(());
        }
        added::write_placed(&self.layout.tree(to.0, to.1), &placed)
    }

    fn clone_folder(&self, from: &Path, to: (BottleId, u32)) -> Result<()> {
        if to.1 == 0 {
            return Err(internal("0 is not a tree number"));
        }
        let trees = self.trees_folder(to.0);
        match fs::create_dir(&trees) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e).at("create", &trees),
            _ => {}
        }
        // A clone itself takes almost nothing.
        disk::require_apfs_with_space(&trees, KEPT_FREE)?;
        clone_readable(from, &self.layout.tree(to.0, to.1))
    }

    /// Replaces `USER_FOLDERS` with links to the files folder, and creates that. What is in such a folder goes there first.
    /// The tree is stopped. A folder stays as it is when the files folder is on
    /// another disk, where nothing can be moved in one step.
    pub fn link_user_folders(&self, b: &BottleFile, tree: u32) -> Result<()> {
        require_sound(b)?;
        let user = self.layout.tree(b.id, tree).join("drive_c/users/user");
        let files = self.layout.program_files(&b.files_folder);
        safe_fs::create_dir_all(&user)?;
        for name in USER_FOLDERS {
            let target = files.join(name);
            safe_fs::create_dir_all(&target)?;
            let folder = user.join(name);
            if safe_fs::metadata(&folder)?.is_some_and(|m| m.kind == safe_fs::Kind::Folder)
                && let Err(e) = progress::move_into(&folder, &target)
            {
                tracing::warn!(bottle = %b.id, tree, name, "its contents could not be moved: {e}");
            }
            if !safe_fs::link(&target, &folder)? {
                tracing::warn!(bottle = %b.id, tree, name, "the folder has contents and was left in the tree");
            }
        }
        Ok(())
    }

    /// Tree numbers, lowest first.
    pub fn trees(&self, id: BottleId) -> Result<Vec<u32>> {
        let parse = |name: &str| name.parse().ok().filter(|n: &u32| *n != 0 && n.to_string() == name);
        let mut trees: Vec<_> = folders(&self.trees_folder(id))?
            .iter()
            .filter_map(|n| parse(n))
            .collect();
        trees.sort_unstable();
        Ok(trees)
    }

    /// The space that the trees of a bottle and its earlier saves take. A tree begins as a clone of the engine's template; what is still the same
    /// takes no space, and removing the bottle would not bring any back.
    pub fn own_size(&self, id: BottleId) -> Result<u64> {
        let mut size = safe_fs::Size::default();
        // The engine may be missing, or another one since.
        let b = self.load(id)?;
        if_there(size.add(&self.layout.template(&b.engine)))?;
        let mut own = 0;
        for tree in self.trees(id)? {
            own += if_there(size.add(&self.layout.tree(id, tree)))?.unwrap_or(0);
        }
        let earlier = self.earlier(id);
        if safe_fs::exists(&earlier) {
            // Clones of what is there take nothing either.
            if_there(size.add(&self.layout.program_files(&b.files_folder)))?;
            own += size.add(&earlier)?;
        }
        Ok(own)
    }

    /// The caller has stopped it and holds the exclusive lock. Refuses the live tree, and any tree when `bottle.toml` is
    /// damaged, since that alone says which one is live. Succeeds when there is no such tree.
    pub fn delete_tree(&self, id: BottleId, tree: u32) -> Result<()> {
        if tree == 0 {
            return Err(internal("0 is not a tree number"));
        }
        {
            let _changing = self.changing()?;
            if let Some(mut b) = if_there(self.load(id))? {
                if b.live_tree == tree {
                    return Err(internal(format!("tree {tree} of {id} is live and was not deleted")));
                }
                if b.previous_tree == Some(tree) {
                    // Before it goes: nobody may go back to half a tree.
                    b.previous_tree = None;
                    b.forget_old_moves();
                    files::write(&self.layout.bottle_file(id), &b)?;
                }
            }
        }
        self.forget_server(id, tree);
        safe_fs::remove_tree(&self.layout.tree(id, tree))
    }

    /// Before a tree goes. A failure is no reason to keep it: macOS empties that place at a restart.
    pub(crate) fn forget_server(&self, id: BottleId, tree: u32) {
        let path = self.layout.tree(id, tree);
        if safe_fs::exists(&path)
            && let Err(e) = oc_sandbox::forget_server(&path)
        {
            tracing::warn!(bottle = %id, tree, "what the engine's server left stays: {e}");
        }
    }

    /// Puts into the tree of a new bottle what an earlier one with the same files folder had left when it was removed.
    /// Before anything runs in it, so that an installer finds the same as after an uninstall on Windows. It stays in the
    /// files folder as well. What was beside its programs waits for `bring_saves_beside`, because the new copy may get another
    /// folder.
    pub fn bring_progress_back(&self, b: &BottleFile, tree: u32) -> Result<()> {
        require_sound(b)?;
        let kept = self.layout.program_files(&b.files_folder).join(OTHER_SAVED_DATA);
        let tree = self.layout.tree(b.id, tree);
        let without = kept::beside(&kept)?;
        let everything = What::Everything { without };
        let aside = kept::new_aside(&self.layout.program_files(&b.files_folder))?;
        let engines = self.engines_names(&b.engine);
        progress::carry(&Place::kept(&kept), &Place::tree(&tree), &everything, &engines, &aside).map(drop)
    }

    /// Before an install is undone: puts into the previous tree what was saved since, but nothing that the installer did.
    /// Both trees are stopped.
    pub fn take_progress_along(&self, b: &BottleFile, previous: u32) -> Result<()> {
        let own = self.own(b, self.installed_at(b)?)?;
        let trees = [b.live_tree, previous].map(|tree| Place::tree(&self.layout.tree(b.id, tree)));
        let aside = kept::new_aside(&self.layout.program_files(&b.files_folder))?;
        progress::carry(&trees[0], &trees[1], &own, &self.engines_names(&b.engine), &aside).map(drop)
    }

    /// When the last install was complete: what has a later date is the person's. 0 when nobody knows.
    pub fn installed_at(&self, b: &BottleFile) -> Result<u64> {
        let tree = b.installs_of(b.live_tree);
        let mut since = 0;
        for p in &b.programs {
            let receipt = self.sound_receipt(b.id, p.id)?.filter(|r| r.tree == tree);
            since = since.max(receipt.map_or(0, |r| r.ready));
        }
        // Files that were only added are not what somebody has reached.
        let added = b.additions.iter().filter(|a| a.tree == tree);
        Ok(added.fold(since, |since, a| since.max(a.date)))
    }

    /// Since when the live tree tells what got its place in it: since that install, or since it was made for a newer engine.
    fn ready_since(&self, b: &BottleFile) -> Result<u64> {
        Ok(self.installed_at(b)?.max(b.moved_at(b.live_tree)))
    }

    /// Files that somebody has put into a live tree, or into one that it was cloned from, although they have older dates.
    fn placed_in(&self, id: BottleId, tree: u32) -> Result<Placed> {
        let mut all = added::placed(&self.layout.tree(id, tree));
        let Some(b) = if_there(self.load(id))?.filter(|b| b.live_tree == tree) else {
            return Ok(all);
        };
        let what = self.own(&b, 0)?;
        let ready = self.ready_since(&b)?;
        // In the clone the dates tell something again, but not of those that only their names have told.
        let by_name = matches!(what, What::Own { placed: None, .. });
        let saved = progress::saved(&Place::tree(&self.layout.tree(id, tree)), &what)?;
        // Most of what a user has is newer, and its date will still tell.
        let placed = saved.files.iter().filter(|f| match f.path.starts_with("users") {
            true => f.placed && f.seconds() <= ready,
            false => f.placed || by_name && crate::saves::is_save(&f.path),
        });
        all.files.extend(placed.map(Found::lowercase));
        let installed = self.installed_at(&b)?;
        if installed != 0 {
            let since = progress::saved(&Place::tree(&self.layout.tree(id, tree)), &self.own(&b, installed)?)?;
            // The others are known by their dates.
            let placed = since.files.iter().filter(|f| f.placed && f.seconds() <= installed);
            all.since_install.extend(placed.map(Found::lowercase));
        }
        Ok(all)
    }

    /// What programs have saved in the live tree since then. 0: all of it.
    pub(crate) fn own(&self, b: &BottleFile, since: u64) -> Result<What> {
        let tree = self.layout.tree(b.id, b.live_tree);
        let placed = added::placed(&tree);
        Ok(What::Own {
            since,
            placed: progress::tells_since(&tree, self.ready_since(b)?)?,
            known: match since {
                0 => placed.files,
                // Not again what was there when this tree was made.
                _ if since >= b.moved_at(b.live_tree) => BTreeSet::new(),
                _ => placed.since_install,
            },
            programs: self.program_folders(b)?,
            added: added::as_added(&tree)?,
        })
    }

    /// The names in the registry that are the engine's. When it is gone, those of all others that are there have to do: one
    /// engine has nearly the names of the next.
    pub(crate) fn engines_names(&self, engine: &EngineId) -> Engines {
        let read = |engine: &EngineId| {
            let template = self.layout.template(engine);
            let read = |name| safe_fs::read(&template.join(name), progress::MOST_REGISTRY).ok();
            registry::FILES.into_iter().filter_map(read).collect::<Vec<_>>()
        };
        let mut files = read(engine);
        if files.is_empty() {
            let engines = self.layout.engine(engine).parent().map(safe_fs::list);
            for (name, _) in engines.and_then(Result::ok).unwrap_or_default() {
                files.extend(read(&EngineId(name)));
            }
        }
        Engines::of(&files)
    }

    /// Nobody may lose a save because this file is damaged.
    pub(crate) fn sound_receipt(&self, id: BottleId, program: ProgramId) -> Result<Option<Receipt>> {
        match self.receipt(id, program) {
            Err(e) if e.code == Code::BadData => {
                tracing::warn!(bottle = %id, "a receipt cannot be used: {e}");
                Ok(None)
            }
            receipt => receipt,
        }
    }

    /// The folders of the bottle's programs, and since when what changed in them is the person's: since the first install.
    pub(crate) fn program_folders(&self, b: &BottleFile) -> Result<Vec<OwnFolder>> {
        let mut folders: BTreeMap<PathBuf, u64> = BTreeMap::new();
        for p in &b.programs {
            if let Some(folder) = progress::folder_of(p) {
                // Without a receipt nobody can tell what the installer has put there. Then all of it counts.
                let first = self.sound_receipt(b.id, p.id)?.map_or(0, |r| r.first_ready);
                let since = folders.entry(folder).or_insert(first);
                *since = first.min(*since);
            }
        }
        if let Some(first) = folders.values().min().copied() {
            folders.insert(progress::FOR_ALL_USERS.into(), first);
        }
        let folders = folders.into_iter().map(|(path, since)| OwnFolder {
            // Where programs without an installer are put.
            given: path.starts_with(progress::PROGRAMS),
            path,
            since,
        });
        Ok(folders.collect())
    }

    pub(crate) fn require_own_files_folder(&self, b: &BottleFile) -> Result<()> {
        if self.files_folder_used(&b.files_folder, Some(b.id))? {
            let detail = format!("another bottle uses the files folder {:?}", b.files_folder);
            return Err(internal(detail));
        }
        Ok(())
    }

    /// The newest first. Leaves out damaged ones and logs them.
    pub fn sessions(&self, id: BottleId) -> Result<Vec<SessionFile>> {
        let folder = self.layout.sessions(id);
        let mut sessions: Vec<SessionFile> = Vec::new();
        for path in toml_files(&folder)? {
            match if_there(files::read(&path)) {
                Ok(session) => sessions.extend(session),
                Err(e) => self.report(&path, &e),
            }
        }
        sessions.sort_by_key(|s| std::cmp::Reverse((s.started, s.main_start, s.main_pid)));
        Ok(sessions)
    }

    /// Where the file of a session is.
    pub fn session_file(&self, id: BottleId, main_pid: i32, main_start: u64) -> PathBuf {
        self.layout.sessions(id).join(format!("{main_pid}-{main_start}.toml"))
    }

    /// Creates or replaces the file of a session. `not-found` when the bottle is gone.
    pub fn save_session(&self, id: BottleId, session: &SessionFile) -> Result<()> {
        files::write(&self.session_file(id, session.main_pid, session.main_start), session)
    }

    /// Keeps the newest ten sessions and logs of every program, and all that still run.
    pub fn prune_sessions(&self, id: BottleId) -> Result<()> {
        let mut kept: BTreeMap<Option<ProgramId>, usize> = BTreeMap::new();
        let mut logs: BTreeMap<ProgramId, BTreeSet<PathBuf>> = BTreeMap::new();
        for session in self.sessions(id)? {
            let count = kept.entry(session.program).or_default();
            if *count < KEEP || is_running(&session) {
                *count += 1;
                if let Some(program) = session.program {
                    logs.entry(program).or_default().insert(session.log);
                }
            } else {
                safe_fs::remove(&self.session_file(id, session.main_pid, session.main_start))?;
            }
        }
        for (program, in_use) in logs {
            self.prune_logs(program, &in_use)?;
        }
        Ok(())
    }

    fn prune_logs(&self, program: ProgramId, in_use: &BTreeSet<PathBuf>) -> Result<()> {
        let folder = self.layout.logs(program);
        let names = entries(&folder)?;
        let started = |name: &str| name.strip_suffix(".log")?.parse::<u64>().ok();
        let mut logs: Vec<_> = names.into_iter().filter_map(|(n, _)| Some((started(&n)?, n))).collect();
        logs.sort_unstable_by(|a, b| b.cmp(a));
        let in_use: BTreeSet<_> = in_use.iter().filter_map(|p| p.file_name()?.to_str()).collect();
        for (_, name) in logs.iter().skip(KEEP).filter(|(_, n)| !in_use.contains(n.as_str())) {
            safe_fs::remove(&folder.join(name))?;
        }
        Ok(())
    }

    /// Deletes the previous tree once a program has ended well three times on the live one. True when it did. Takes the
    /// exclusive lock itself, and leaves everything for another time when that is taken.
    pub fn delete_settled_previous(&self, id: BottleId) -> Result<bool> {
        if self.settled_previous(id)?.is_none() {
            return Ok(false);
        }
        let _lock = match self.lock_exclusive(id, Duration::ZERO) {
            Err(e) if e.code == Code::BottleBusy => return Ok(false),
            lock => lock?,
        };
        // Again, now that nobody else can change it.
        let Some(previous) = self.settled_previous(id)? else {
            return Ok(false);
        };
        self.delete_tree(id, previous)?;
        Ok(true)
    }

    fn settled_previous(&self, id: BottleId) -> Result<Option<u32>> {
        let bottle = self.load(id)?;
        let Some(previous) = bottle.previous_tree else {
            return Ok(None);
        };
        let mut endings: BTreeMap<ProgramId, usize> = BTreeMap::new();
        for session in self.sessions(id)? {
            if let Some(program) = session.program
                && session.tree == bottle.live_tree
                && session.outcome == Outcome::Ended
            {
                *endings.entry(program).or_default() += 1;
            }
        }
        Ok(endings.values().any(|n| *n >= SETTLED).then_some(previous))
    }

    /// Keeps the receipt it replaces for `restore_receipt`, unless both are about the same tree. `first_ready` is carried on
    /// from that one.
    pub fn save_receipt(&self, id: BottleId, receipt: &Receipt) -> Result<()> {
        let mut receipt = receipt.clone();
        // A damaged one is of no use later.
        if let Ok(Some(old)) = self.receipt(id, receipt.program) {
            receipt.first_ready = old.first_ready;
            if old.tree == receipt.tree {
                // Written once more, after an interruption. The program may have been used since.
                receipt.ready = old.ready;
            } else {
                files::write(&self.earlier_receipt_file(id, receipt.program), &old)?;
            }
        } else if receipt.first_ready == 0 {
            receipt.first_ready = receipt.ready;
        }
        files::write(&self.receipt_file(id, receipt.program), &receipt)
    }

    /// None when the program has none.
    pub fn receipt(&self, id: BottleId, program: ProgramId) -> Result<Option<Receipt>> {
        let path = self.receipt_file(id, program);
        let Some(mut receipt) = if_there(files::read::<Receipt>(&path))? else {
            return Ok(None);
        };
        if receipt.ready == 0 {
            // The first test builds did not note it.
            (receipt.ready, receipt.first_ready) = (receipt.installed, receipt.installed);
        }
        Ok(Some(receipt))
    }

    /// The install that the receipt tells of was undone: the one before takes its place. Without one, none is left.
    pub fn restore_receipt(&self, id: BottleId, program: ProgramId) -> Result<()> {
        let (earlier, file) = (self.earlier_receipt_file(id, program), self.receipt_file(id, program));
        match if_there(fs::rename(&earlier, &file).at("restore", &file))? {
            Some(()) => Ok(()),
            None => safe_fs::remove(&file),
        }
    }

    /// Succeeds when the program has none.
    pub fn delete_receipt(&self, id: BottleId, program: ProgramId) -> Result<()> {
        safe_fs::remove(&self.earlier_receipt_file(id, program))?;
        safe_fs::remove(&self.receipt_file(id, program))
    }

    /// Clears what killed processes left: temporary files beside our own, saves that were copied out of a bottle that has
    /// stayed, and files that were being deleted with a bottle that is gone. Once at every start is enough. `is_ours`: may this bottle be changed here?
    pub fn remove_abandoned_files(&self, is_ours: &dyn Fn(&BottleFile) -> bool) -> Result<()> {
        let l = &self.layout;
        if let Err(e) = self.drop_kept_saves() {
            // Their disk may not be there.
            tracing::warn!("copied saves are left for the next start: {e}");
        }
        if let Err(e) = self.remove_forgotten_files() {
            tracing::warn!("files of a deleted program are left for the next start: {e}");
        }
        for folder in [l.support.clone(), l.jobs(), l.problems()] {
            files::remove_abandoned(&folder);
        }
        for id in self.ids()? {
            if self.load(id).is_ok_and(|b| !is_ours(&b)) {
                continue;
            }
            for folder in [l.bottle(id), l.sessions(id), l.receipts(id), l.icons(id)] {
                files::remove_abandoned(&folder);
            }
        }
        Ok(())
    }

    /// Waits until everything written to the disk of the bottles is safe from a power failure. Before a commit: otherwise
    /// the new tree could be live while the files in it are still empty.
    pub fn flush_disk(&self) -> Result<()> {
        let folder = self.layout.bottles();
        disk::flush(&folder).at("flush the disk of", &folder)
    }

    fn receipt_file(&self, id: BottleId, program: ProgramId) -> PathBuf {
        self.layout.receipts(id).join(format!("{program}.toml"))
    }
    fn earlier_receipt_file(&self, id: BottleId, program: ProgramId) -> PathBuf {
        self.layout.receipts(id).join(format!("{program}.earlier.toml"))
    }

    pub(crate) fn trees_folder(&self, id: BottleId) -> PathBuf {
        self.layout.bottle(id).join("trees")
    }

    /// Held while a `bottle.toml` is read, changed and written. A lock on the folder of all bottles serves the clones of
    /// this store, other stores and other processes alike.
    pub(crate) fn changing(&self) -> Result<Lock> {
        let folder = self.layout.bottles();
        fs::create_dir_all(&folder).at("create", &folder)?;
        lock_folder(&folder)
    }

    /// Does a bottle other than `except` use this files folder, under any spelling the disk takes for the same?
    pub(crate) fn files_folder_used(&self, folder: &str, except: Option<BottleId>) -> Result<bool> {
        use std::os::unix::fs::MetadataExt;
        let identity = |folder: &str| {
            let m = fs::symlink_metadata(self.layout.program_files(folder)).ok()?;
            Some((m.dev(), m.ino()))
        };
        let (lower, on_disk) = (folder.to_lowercase(), identity(folder));
        for id in self.ids()?.into_iter().filter(|id| Some(*id) != except) {
            let other = match if_there(self.load(id)) {
                Ok(Some(b)) => b.files_folder,
                Ok(None) => continue,
                Err(e) => {
                    self.report(&self.layout.bottle_file(id), &e);
                    continue;
                }
            };
            if other.to_lowercase() == lower || (on_disk.is_some() && identity(&other) == on_disk) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn taken(&self, id: BottleId, code: Code) -> OcError {
        let error = OcError::new(code, format!("the lock of bottle {id} is taken"));
        match self.load(id) {
            Ok(b) => error.with("name", b.name),
            Err(_) => error,
        }
    }

    /// Logs a damaged file once.
    fn report(&self, path: &Path, e: &OcError) {
        if self
            .reported
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_owned())
        {
            tracing::warn!(error = %e, "left out a damaged file");
        }
    }
}

/// Clones a folder, and gives its owner the right to read files in it where a Windows program took that away.
pub(crate) fn clone_readable(from: &Path, to: &Path) -> Result<()> {
    let cloned = disk::clone(from, to);
    if matches!(&cloned, Err(e) if e.raw_os_error() == Some(libc::EACCES)) {
        tracing::info!(folder = %from.display(), "some files could not be read: allowing it to their owner");
        safe_fs::make_readable(from)?;
        return disk::clone(from, to).at("clone a folder to", to);
    }
    cloned.at("clone a folder to", to)
}

/// `base`, or the first of `base 2`, `base 3` and so on that is free.
pub(crate) fn first_free(base: &str, mut is_free: impl FnMut(&str) -> Result<bool>) -> Result<String> {
    for number in 1..=9_999 {
        let name = match number {
            1 => base.to_owned(),
            n => format!("{base} {n}"),
        };
        if is_free(&name)? {
            return Ok(name);
        }
    }
    Err(internal(format!("no free name for {base:?}")))
}

/// Without an end, a session may still run, or its watcher was killed.
fn is_running(s: &SessionFile) -> bool {
    s.ended.is_none() && oc_proc::start_time(s.main_pid) == Some(s.main_start)
}

/// What would make our own code touch the wrong files. A name from `safe_name` never begins with a dot; the name a removed
/// files folder gets does.
fn check(b: &BottleFile) -> std::result::Result<(), String> {
    if !is_plain_name(&b.files_folder) || b.files_folder.starts_with('.') {
        return Err(format!("{:?} is not a folder name", b.files_folder));
    }
    if b.previous_tree.is_some_and(|p| p == 0 || p == b.live_tree) {
        return Err(format!("tree {} is both live and previous", b.live_tree));
    }
    Ok(())
}

fn require_sound(b: &BottleFile) -> Result<()> {
    check(b).map_err(|why| internal(format!("bottle {}: {why}", b.id)))
}

/// What is in one of our own folders; nothing when it is missing.
fn entries(folder: &Path) -> Result<Vec<(String, safe_fs::Kind)>> {
    Ok(if_there(safe_fs::list(folder))?.unwrap_or_default())
}

fn folders(folder: &Path) -> Result<Vec<String>> {
    let folders = entries(folder)?
        .into_iter()
        .filter(|(_, kind)| *kind == safe_fs::Kind::Folder);
    Ok(folders.map(|(name, _)| name).collect())
}

fn toml_files(folder: &Path) -> Result<Vec<PathBuf>> {
    let names = entries(folder)?.into_iter().map(|(name, _)| name);
    let ours = names.filter(|name| !name.starts_with('.') && name.ends_with(".toml"));
    Ok(ours.map(|name| folder.join(name)).collect())
}
