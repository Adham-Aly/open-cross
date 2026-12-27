//! Removes everything that is ours: the data folder, the Mac apps, what macOS keeps for the app, and the person's files if
//! they want that.
//!
//! When the files stay, what programs have saved inside their bottles is copied out first, of all of them. If one copy fails,
//! nothing is removed. Then the settings get another name. From then on no program starts any more, and a removal that is
//! interrupted goes on at the next start, before anything else. Only what we know to be ours goes; links are removed, never
//! followed. Of the person's files, those are ours that a program of the library uses, and in the standard folder also what
//! programs left that were removed earlier. `items` says all of it by name.

mod items;

use crate::{
    App, Core,
    app::EngineSource,
    disk::mark,
    failure::{Logged, io_error, named, refused},
    logging,
    nap::{self, NapPreference},
    outside::Outside,
    place,
    programs::{SAVE_LIMIT, STOP_LIMIT, not_saved},
    steam::games_folders,
    sync::lock,
    views::{RemovalItem, RemovalView, path_text},
};
use items::BY_FINDER;
use oc_bottles::{Exclusive, OLDER_COPIES, OTHER_SAVED_DATA, SET_ASIDE, Store, USER_FOLDERS, files, if_there, safe_fs};
use oc_install::steam_folder;
use oc_model::*;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// For what somebody has just begun, like a copy of a program. An open command is ended.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long programs may keep a bottle that is to go.
const BOTTLE_LIMIT: Duration = Duration::from_secs(15);
/// For macOS to give back the room of deleted files. Usually that takes less than a second.
const ROOM_LIMIT: Duration = Duration::from_secs(5);

/// Bottles that nobody can use until they have gone: what is opened meanwhile could save something that nobody copies.
type Held = HashMap<BottleId, Exclusive>;

/// How far a removal of everything has come in this process.
#[derive(Default)]
pub(crate) enum Stage {
    #[default]
    NotBegun,
    /// The service is closed, and something may be left. With what is not ours and stays.
    Begun(Vec<RemovalItem>),
    /// What is in our places now is somebody else's, like another copy of the app.
    Done(Vec<RemovalItem>),
}

impl App {
    /// What `remove_everything` would remove. Measures now, which takes a moment.
    pub fn removal(&self) -> Result<RemovalView> {
        let core = &self.core;
        let bottles = core.store.list()?;
        let in_use = bottles.iter().filter(|b| core.is_in_use(b));
        let running: Vec<_> = in_use.map(|b| b.name.clone()).collect();
        let view = core
            .removal_of(&core.layout(), true)
            .list(&core.store, !running.is_empty())?;
        Ok(RemovalView { running, ..view })
    }

    /// Ends all programs and removes everything of ours. Returns what is in our folders and stays, because it is not ours.
    /// `shown`: the items the person has seen in `RemovalView`. When more than those would go, nothing does:
    /// `removal-changed`.
    ///
    /// Afterwards this service is closed and the process has to end. With `not-removed`, too: then something is left, and
    /// calling this again or the next start goes on. After any other error nothing was removed and everything goes on, for
    /// example `saves-not-copied`; programs may have been ended.
    pub fn remove_everything(&self, delete_files: bool, shown: Option<&[RemovalItem]>) -> Result<Vec<RemovalItem>> {
        let core = &self.core;
        let mut stage = lock(&core.removing);
        let l = &core.layout();
        let next = format!("{} goes on with this when it is opened again.", brand::NAME);
        let mut held = Held::new();
        let stays = match &*stage {
            Stage::NotBegun => {
                let closed = core.changes.close();
                let view = core.prepare_removal(l, delete_files, shown)?;
                if !delete_files {
                    held = core.copy_saves_out(l)?;
                }
                if let Err(e) = begin(&core.store, l, delete_files) {
                    core.store.drop_kept_saves().logged("remove copied saves");
                    return Err(e);
                }
                closed.for_good();
                *stage = Stage::Begun(view.stays.clone());
                view.stays
            }
            Stage::Begun(stays) => {
                begin(&core.store, l, delete_files).map_err(|e| unfinished(e, &next))?;
                stays.clone()
            }
            Stage::Done(stays) => return Ok(stays.clone()),
        };
        self.remove_now(l, delete_files, held)
            .map_err(|e| unfinished(e, &next))?;
        let is_there = |item: &RemovalItem| {
            item.path
                .as_ref()
                .is_some_and(|p| Path::new(p).symlink_metadata().is_ok())
        };
        let stays: Vec<_> = stays.into_iter().filter(is_there).collect();
        *stage = Stage::Done(stays.clone());
        Ok(stays)
    }

    fn remove_now(&self, l: &Layout, files_too: bool, held: Held) -> Result<()> {
        // Whatever else works here could bring back what has just gone.
        self.close()?;
        if !self.has_ended(PATIENCE) {
            return Err(not_removed(
                "Something is still being finished.",
                "a thread does not end",
            ));
        }
        let core = &self.core;
        let removal = core.removal_of(l, files_too);
        removal.run(&core.store, &*core.place().engine, core.nap.as_deref(), held)?;
        logging::stop();
        removal.data(true)?;
        if let Some(outside) = &core.outside {
            outside.remove_preferences_file();
        }
        Ok(())
    }
}

impl Core {
    fn removal_of<'a>(&'a self, l: &'a Layout, files_too: bool) -> Removal<'a> {
        Removal {
            l,
            given: &self.given,
            files_too,
            outside: self.outside.as_ref(),
        }
    }

    /// Copies what programs have saved out of every bottle, and keeps all of them from being used until they have gone. When one
    /// file cannot be copied, nothing is left of the copies and everything is as before.
    fn copy_saves_out(&self, l: &Layout) -> Result<Held> {
        let engine = self.place().engine;
        let removal = self.removal_of(l, false);
        let copy = || {
            let mut held = Held::new();
            for id in self.store.ids()? {
                let name = self.store.load(id).map_or(String::new(), |b| b.name);
                let lock = removal.take(&self.store, &*engine, id).map_err(|e| named(e, &name))?;
                // A clone takes no room, but a name in a folder does.
                with_room(l, || self.store.keep_saves(id)).map_err(|e| not_copied(e, &name))?;
                held.insert(id, lock);
            }
            Ok(held)
        };
        let copied = copy();
        if copied.is_err() {
            self.store.drop_kept_saves().logged("remove copied saves");
        }
        copied
    }
}

fn not_copied(e: OcError, name: &str) -> OcError {
    let param = |key: &str| e.params.get(key).cloned();
    let file = param("path").or(param("file")).unwrap_or_default();
    let reason = match (e.code, param("need"), param("free")) {
        (Code::DiskFull, Some(need), Some(free)) => format!("It needs about {need} of free space, and {free} is free."),
        (Code::DiskFull, ..) => "The disk is full.".into(),
        // Trying again alone would not help.
        _ => format!(
            "{} If you do not need it, delete it, then try again.",
            where_it_is(Path::new(&file))
        ),
    };
    let mut told = OcError::new(Code::SavesNotCopied, e.detail.clone())
        .with("file", file)
        .with("cause", e.code.to_string())
        .with("reason", reason);
    for key in ["need", "free"] {
        if let Some(value) = param(key) {
            told = told.with(key, value);
        }
    }
    named(told, name).caused_by(e)
}

/// For somebody who looks for it in Finder. A path that no program can open is longer than any window: then its beginning.
fn where_it_is(file: &Path) -> String {
    const SHOWN: usize = 300;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let folder = file.parent().unwrap_or(file);
    let shown = folder
        .ancestors()
        .find(|f| f.as_os_str().len() <= SHOWN)
        .unwrap_or(folder);
    let more = if shown == folder { "" } else { "/…" };
    format!("“{name}” in “{}{more}” could not be copied.", path_text(shown))
}

/// The first step.
fn begin(store: &Store, l: &Layout, files_too: bool) -> Result<()> {
    if files_too {
        // They would count as the present ones if the person wants to keep the files after all.
        with_room(l, || store.drop_kept_saves())?;
    }
    with_room(l, || note(l, files_too))
}

/// Removing is how people make room, but when a disk is completely full not even a name can be changed on it; files can still be
/// deleted. So then the downloads go first: nothing needs them, and they can be had again.
fn with_room(l: &Layout, work: impl Fn() -> Result<()>) -> Result<()> {
    // With an amount it is another disk that is full, where the person's files are.
    let is_full = |e: &OcError| e.code == Code::DiskFull && !e.params.contains_key("need");
    match work() {
        Err(e) if is_full(&e) => safe_fs::remove_tree(&l.downloads())?,
        done => return done,
    }
    let until = Instant::now() + ROOM_LIMIT;
    loop {
        // Without this macOS may take a long time to make use of the room.
        let flushed = fs::File::open(&l.support).and_then(|f| Ok(rustix::fs::fcntl_fullfsync(f)?));
        flushed
            .map_err(|e| io_error("flush", &l.support, e))
            .logged("make room");
        match work() {
            Err(e) if is_full(&e) && Instant::now() < until => thread::sleep(Duration::from_millis(50)),
            done => return done,
        }
    }
}

/// Leaves the mark of a removal, which names the folders.
fn note(l: &Layout, files_too: bool) -> Result<()> {
    let mark = l.removing(files_too);
    let other = l.removing(!files_too);
    if safe_fs::exists(&mark) {
        return Ok(());
    }
    let from = if safe_fs::exists(&other) { other } else { l.settings() };
    // Somebody may have changed or deleted them since the start. They have to name the folders that are in use.
    if !files::read::<Settings>(&from).is_ok_and(|s| layout_of(s, l) == *l) {
        files::write(&from, &place::settings_of(l))?;
    }
    fs::rename(&from, &mark).map_err(|e| io_error("rename", &from, e))
}

/// The folders these settings mean, without links.
fn layout_of(settings: Settings, given: &Layout) -> Layout {
    Layout {
        files: safe_fs::real_path(&settings.files_dir),
        launchers: safe_fs::real_path(&settings.launchers_dir),
        steam: safe_fs::real_path(&settings.steam_dir),
        ..given.clone()
    }
}

/// Goes on with a removal that an earlier run could not finish. To be called before the settings are read. When it fails
/// again, everything is given back its place, so that a later start never removes what was added since.
pub(crate) fn go_on(
    given: &Layout,
    source: &dyn EngineSource,
    nap: Option<&dyn NapPreference>,
    outside: Option<&Outside>,
) -> Result<()> {
    for files_too in [true, false] {
        let mark = given.removing(files_too);
        if safe_fs::exists(&given.settings()) {
            // Somebody has put the settings back. What they name is in use, and nothing of it may go.
            safe_fs::remove(&mark)?;
            continue;
        }
        let settings = match if_there(files::read::<Settings>(&mark)) {
            Ok(None) => continue,
            Ok(Some(settings)) => settings,
            Err(e) => {
                // Only the settings know which folders are meant.
                fs::rename(&mark, given.settings()).map_err(|e| io_error("rename", &mark, e))?;
                return Err(e);
            }
        };
        let l = layout_of(settings, given);
        let removal = Removal {
            l: &l,
            given,
            files_too,
            outside,
        };
        let done = removal
            .run(&Store::new(l.clone()), &*source.engine(&l), nap, Held::new())
            .and_then(|()| removal.data(false));
        if done.is_err() {
            fs::rename(&mark, l.settings()).map_err(|e| io_error("rename", &mark, e))?;
        }
        return done.map_err(|e| unfinished(e, "To try again, remove the data in Settings once more."));
    }
    Ok(())
}

impl Core {
    /// Refuses, or ends all programs. Nothing has gone when this returns, and nobody can begin anything new. Returns what the
    /// removal is about.
    fn prepare_removal(&self, l: &Layout, files_too: bool, shown: Option<&[RemovalItem]>) -> Result<RemovalView> {
        if self.jobs.any_runs() {
            return Err(refused(
                "Something is being installed. Wait until that is finished, or cancel it.",
            ));
        }
        let removal = self.removal_of(l, files_too);
        for folder in [&l.files, &l.launchers, &l.steam] {
            if folder.starts_with(&l.support) {
                return Err(refused(&format!(
                    "“{}” is among {}’s own data and would go with it. Move it to another place first.",
                    path_text(folder),
                    brand::NAME
                )));
            }
        }
        if let Some(away) = removal.away(&self.store)? {
            return Err(refused(&format!("{away} Connect it, then try again.")));
        }
        let view = removal.list(&self.store, true)?;
        if shown.is_some_and(|shown| view.has_more_than(shown, files_too)) {
            return Err(OcError::new(Code::RemovalChanged, "more would go than was shown"));
        }
        self.end_commands(Instant::now() + PATIENCE);
        for b in self.store.list()? {
            let stopped = match files_too {
                true => self.stop(&b),
                // The registry is copied too, and the bottle goes.
                false => self.stop_and_save(&b),
            };
            stopped.map_err(|e| named(e, &b.name))?;
        }
        if !self.changes.have_ended(PATIENCE) {
            return Err(refused(&format!(
                "{} is still busy with something else. Try again in a moment.",
                brand::NAME
            )));
        }
        Ok(view)
    }
}

fn not_removed(what: &str, detail: impl Into<String>) -> OcError {
    OcError::new(Code::NotRemoved, detail).with("hint", what)
}
/// Whatever stopped a removal that has begun. Adds what happens next.
fn unfinished(e: OcError, next: &str) -> OcError {
    let hint = match e.params.get("hint") {
        Some(left) if e.code == Code::NotRemoved => format!("{left} {next}"),
        _ => next.into(),
    };
    not_removed(&hint, e.detail)
}

struct Removal<'a> {
    l: &'a Layout,
    /// The folders before the settings named others.
    given: &'a Layout,
    files_too: bool,
    /// None in a copy for development.
    outside: Option<&'a Outside>,
}

/// What could not be removed.
#[derive(Default)]
struct Left(Vec<(PathBuf, OcError)>);
impl Left {
    fn note(&mut self, path: &Path, removed: Result<()>) {
        if let Err(e) = removed {
            tracing::error!("{} is left: {e}", path.display());
            self.0.push((path.into(), e));
        }
    }
    fn into_result(self) -> Result<()> {
        /// More names would hide what the person can do about it.
        const NAMED: usize = 3;
        if self.0.is_empty() {
            return Ok(());
        }
        let names: Vec<_> = self
            .0
            .iter()
            .map(|(path, _)| format!("“{}”", path_text(path)))
            .collect();
        let more = match names.len().saturating_sub(NAMED) {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        let what = format!("Still there: {}{more}.", names[..names.len().min(NAMED)].join(", "));
        let details: Vec<_> = self.0.iter().map(|(_, e)| e.to_string()).collect();
        Err(not_removed(&what, details.join("; ")))
    }
}

impl Removal<'_> {
    /// Everything but the data folder itself. What fails keeps nothing else from being removed, and everything here can be
    /// done again.
    fn run(&self, store: &Store, engine: &dyn Engine, nap: Option<&dyn NapPreference>, mut held: Held) -> Result<()> {
        // Since the removal began. Without its bottle nobody would know what belongs to it there.
        if let Some(away) = self.away(store)? {
            return Err(not_removed(&away, "a folder is out of reach"));
        }
        let mut left = Left::default();
        // The helper first: without it the Mac apps start nothing.
        let bin = self.l.helper().parent().map(Path::to_path_buf).unwrap_or_default();
        left.note(&bin, safe_fs::remove_tree(&bin));
        // These before the others: macOS follows one that was moved only as long as its old place is known. On another disk one
        // may stay, and then it does nothing any more.
        for (path, program) in self
            .moved_launchers(store)
            .logged("look for moved Mac apps")
            .unwrap_or_default()
        {
            oc_launchers::remove_one(self.l, &path, program).logged("remove a Mac app that was moved");
        }
        match self.launchers() {
            Ok(found) => {
                for (path, program) in found {
                    left.note(&path, oc_launchers::remove_one(self.l, &path, program));
                }
            }
            Err(e) => left.note(&self.l.launchers, Err(e)),
        }
        for id in store.ids()? {
            left.note(&self.l.bottle(id), self.bottle(store, engine, id, held.remove(&id)));
        }
        if left.0.is_empty() {
            // Only what is left of an interruption: the saves are in their places.
            store.drop_kept_saves().logged("remove what is left of copied saves");
        }
        // What is left of the files is only nobody's once every bottle has gone.
        if self.files_too && left.0.is_empty() {
            for games in self.left_games()? {
                left.note(&games.path, games.remove());
            }
            for folder in self.files(store)? {
                left.note(&folder, safe_fs::remove_tree(&folder));
            }
        }
        if left.0.is_empty() {
            self.tidy_files();
        }
        if own(&self.given.launchers, &self.l.launchers) {
            remove_if_empty(&self.l.launchers);
        }
        if let Some(nap) = nap {
            left.note(&self.l.nap_mark(), nap::allow_again(self.l, nap));
        }
        if let Some(outside) = self.outside {
            outside.remove(&outside.sorted_shader_caches(self.l, false).0);
        }
        left.into_result()
    }

    /// The data folder, which holds what tells that a removal goes on, so that goes last. With `whole` also the lock of this
    /// process; without it the app goes on with an empty folder. What is not ours stays there.
    fn data(&self, whole: bool) -> Result<()> {
        let mut left = Left::default();
        let (mark, lock) = (self.l.removing(self.files_too), self.l.app_lock());
        let unknown = self.unknown_data()?;
        for folder in [&self.l.bottles(), &self.l.support] {
            for (name, _) in if_there(safe_fs::list(folder))?.unwrap_or_default() {
                let path = folder.join(name);
                if path != mark && path != lock && !unknown.iter().any(|u| u.starts_with(&path)) {
                    left.note(&path, safe_fs::remove_tree(&path));
                }
            }
        }
        left.into_result()?;
        safe_fs::remove(&mark)?;
        if whole {
            safe_fs::remove(&lock)?;
            if own(&self.given.support, &self.l.support) {
                remove_if_empty(&self.l.support);
            }
        }
        Ok(())
    }

    /// Stops everything in a bottle and removes it.
    fn bottle(&self, store: &Store, engine: &dyn Engine, id: BottleId, held: Option<Exclusive>) -> Result<()> {
        let _lock = held.map_or_else(|| self.take(store, engine, id), Ok)?;
        if !self.files_too {
            // Mostly its saves were copied out before the removal began. Then the files were to go as well at first.
            if !store.are_saves_kept(id) {
                store.keep_saves(id)?;
            }
            return store.delete_kept(id);
        }
        match store.load(id) {
            Err(e) if e.code == Code::BadData => store.delete_damaged(id),
            // Goes on with one that was being removed.
            Err(e) if e.code == Code::NotFound => store.delete_kept(id),
            bottle => store.delete_with_games(id, &games_folders(store, self.l, &bottle?)?),
        }
    }

    /// Stops everything in a bottle and keeps it from being used. Fails when the files stay and something that programs have set
    /// was not written.
    ///
    /// A program may have been opened in the last moment. Its helper then holds the bottle, and becomes the program.
    fn take(&self, store: &Store, engine: &dyn Engine, id: BottleId) -> Result<Exclusive> {
        mark(&self.l.stopping(id), "announce a stop");
        let limit = if self.files_too { STOP_LIMIT } else { SAVE_LIMIT };
        let stop = || {
            for tree in store.trees(id)? {
                if !engine.stop_and_save(&self.l.tree(id, tree), limit)? && !self.files_too {
                    return Err(not_saved());
                }
            }
            Ok(())
        };
        let until = Instant::now() + BOTTLE_LIMIT;
        loop {
            stop()?;
            match store.lock_exclusive(id, Duration::from_secs(1)) {
                Err(e) if e.code == Code::BottleBusy && Instant::now() < until => {}
                Err(e) => return Err(e),
                Ok(lock) => {
                    // What had begun and ended meanwhile has left its server.
                    stop()?;
                    return Ok(lock);
                }
            }
        }
    }

    /// In words, when a folder is on a disk that is not there now. One that is missing on a disk that is there was deleted.
    fn away(&self, store: &Store) -> Result<Option<String>> {
        let is_away = |folder: &PathBuf| {
            let disk: PathBuf = folder.components().take(3).collect();
            disk.parent() == Some(Path::new("/Volumes")) && !disk.exists()
        };
        // Without the files to go, what programs have saved elsewhere is put beside them.
        let mut needed = vec![self.l.launchers.clone(), self.l.files.clone()];
        if self.files_too {
            needed.extend(
                store
                    .list()?
                    .iter()
                    .find_map(|b| steam_folder(self.l, b))
                    .map(|_| self.l.steam.clone()),
            );
        }
        let away = needed.into_iter().find(is_away);
        Ok(away.map(|f| format!("“{}” is on a disk that is not connected.", path_text(&f))))
    }

    /// Mac apps that lead to programs in this data folder, with the copies that somebody has made of them.
    fn launchers(&self) -> Result<Vec<(PathBuf, ProgramId)>> {
        let is_ours = |path: &Path| {
            let file = files::read::<LauncherFile>(&path.join("Contents/Resources/launcher.toml"));
            file.is_ok_and(|f| f.helper == self.l.helper())
        };
        let mut ours = oc_launchers::all(self.l)?;
        ours.retain(|(path, _)| is_ours(path));
        ours.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(ours)
    }

    /// Folders we made around the files go when nothing is in them.
    fn tidy_files(&self) {
        let files = &self.l.files;
        remove_if_empty(&self.l.program_files(""));
        if is_standard(&self.given.files, files) {
            for folder in ["Games/Steam", "Games"] {
                remove_if_empty(&files.join(folder));
            }
        }
        if own(&self.given.files, files) {
            remove_if_empty(files);
        }
    }
}

/// Is the folder in use the one we always use, and not one the settings name?
fn is_standard(given: &Path, used: &Path) -> bool {
    fs::canonicalize(given).is_ok_and(|real| real == used)
}

/// Did we make it ourselves? A folder that somebody has put behind a link stays, or the link would lead nowhere.
fn own(given: &Path, used: &Path) -> bool {
    is_standard(given, used) && fs::symlink_metadata(given).is_ok_and(|m| m.is_dir())
}

/// The bottle of a folder that `Store` was removing or copying, like `.removed-<bottle>`.
fn unfinished_of(name: &str) -> Option<BottleId> {
    let starts = [".removed-", ".copy-", ".leaving-", ".back-"];
    let id = starts.iter().find_map(|start| name.strip_prefix(start));
    id.and_then(|id| id.parse().ok())
}

/// Did a program that is gone leave this folder? It has the folders that every program gets, and what was kept when it was
/// removed, or only that. Nothing else.
fn is_left_over(folder: &Path) -> bool {
    /// Test versions of the app made only these.
    const ALWAYS: [&str; 3] = ["Documents", "Downloads", "Saved Games"];
    // Fails for a link and for a file.
    let Ok(mut inside) = safe_fs::list(folder) else {
        return false;
    };
    inside.retain(|(name, _)| !BY_FINDER.contains(&name.as_str()));
    let has = |wanted: &str| inside.iter().any(|(name, _)| name == wanted);
    let is_ours = |(name, kind): &(String, safe_fs::Kind)| {
        *kind == safe_fs::Kind::Folder
            && ([OTHER_SAVED_DATA, SET_ASIDE, OLDER_COPIES].contains(&name.as_str())
                || USER_FOLDERS.contains(&name.as_str()))
    };
    inside.iter().all(is_ours) && (ALWAYS.into_iter().all(has) || inside.len() == 1 && has(OTHER_SAVED_DATA))
}

/// Removes a folder that has nothing in it but what Finder put there. Anything else, or a failure, leaves it.
fn remove_if_empty(folder: &Path) {
    let remove = || -> Result<()> {
        // Leaves out names that are not text, but with those the folder is not empty either.
        let inside = if_there(safe_fs::list(folder))?.unwrap_or_default();
        if inside.iter().all(|(name, _)| BY_FINDER.contains(&name.as_str())) {
            for (name, _) in inside {
                safe_fs::remove(&folder.join(name))?;
            }
            safe_fs::remove_empty_folder(folder)?;
        }
        Ok(())
    };
    remove().logged("remove an empty folder");
}
