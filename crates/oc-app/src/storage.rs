//! The Settings window: what takes space, the downloads, the engine's copy, and the folder for Steam games.

use crate::{
    App,
    app::Place,
    disk::{entries, folder_size},
    failure::{io_error, named, refused},
    place,
    views::{StorageView, path_text},
};
use oc_bottles::safe_fs;
use oc_engine::setup;
use oc_install::steam_folder;
use oc_model::*;
use rustix::fs::Access;
use std::{
    collections::HashSet,
    fs::DirEntry,
    path::{Path, PathBuf},
    sync::{Arc, PoisonError},
    time::Duration,
};

impl App {
    /// Measures now, which takes a moment.
    pub fn storage(&self) -> Result<StorageView> {
        let p = self.core.place();
        let l = &p.layout;
        let mut downloads = 0;
        for folder in own_downloads(l)? {
            downloads += folder_size(&folder)?;
        }
        let engine = l.engine(p.engine.id());
        Ok(StorageView {
            engine_bytes: folder_size(&engine)? + folder_size(&l.downloads())?.saturating_sub(downloads),
            downloads_bytes: downloads,
            files_dir: path_text(&l.files),
            launchers_dir: path_text(&l.launchers),
            steam_dir: path_text(&l.steam),
            licences_dir: path_text(&engine.join("wine/share/licenses")),
        })
    }

    /// Everything that was downloaded but the engine, which may be gone from its address one day.
    pub fn delete_downloads(&self) -> Result<()> {
        let _change = self.core.changes.begin()?;
        if self.core.jobs.any_runs() {
            return Err(refused(
                "Something is being installed. Try again when that is finished.",
            ));
        }
        for folder in own_downloads(&self.core.layout())? {
            safe_fs::remove_tree(&folder)?;
        }
        Ok(())
    }

    /// Saves what the engine is made from. `set_up_engine` takes the folder.
    pub fn export_engine(&self, folder: &str) -> Result<()> {
        let _change = self.core.changes.begin()?;
        setup::export(&self.core.layout(), Path::new(folder))
    }

    /// From now on Steam looks for its games there. Moves nothing.
    pub fn set_steam_dir(&self, folder: &str) -> Result<()> {
        let core = &self.core;
        let _change = core.changes.begin()?;
        let before = core.place();
        let folder = place::shareable(&before.layout, Path::new(folder))?;
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        if folder.starts_with(before.layout.home.join("Library/Mobile Documents")) {
            return Err(refused(
                "Games cannot be in iCloud Drive, which may take them off this Mac. Choose another folder.",
            ));
        }
        if rustix::fs::access(&folder, Access::WRITE_OK | Access::EXEC_OK).is_err() {
            return Err(refused(&format!(
                "Nothing can be saved in “{name}”. Choose another folder."
            )));
        }
        let disk = rustix::fs::statfs(&folder).map_err(|e| io_error("look at", &folder, e.into()))?;
        if disk.f_fstypename.map(|c| c as u8)[..5] != *b"apfs\0" {
            return Err(OcError::new(
                Code::NotApfs,
                format!("{} is on another file system", folder.display()),
            ));
        }
        let steam = core.installed_steam()?;
        if core.jobs.adds_steam() || steam.as_ref().is_some_and(|b| core.jobs.has_bottle(b.id)) {
            let changing = OcError::new(Code::BottleChanging, "a job works on Steam");
            return Err(named(changing, "Steam"));
        }
        // Held until the new place counts, so that Steam cannot start with the old one.
        let held = steam
            .map(|b| {
                core.store
                    .lock_exclusive(b.id, Duration::ZERO)
                    .map_err(|e| named(e, &b.name))
            })
            .transpose()?;
        if let Some(b) = core.installed_steam()?
            && let Some(old) = steam_folder(&before.layout, &b)
            && let Some(name) = old.file_name()
        {
            // For when it is deleted. In the new one it is only ours if somebody has moved it there.
            core.store.note_steam_folder(b.id, &old)?;
            core.store.note_steam_folder(b.id, &folder.join(name))?;
        }
        place::set_steam(&before.layout, &folder)?;
        let layout = Layout {
            steam: folder,
            ..Layout::clone(&before.layout)
        };
        let after = Place {
            engine: core.source.engine(&layout),
            layout: Arc::new(layout),
        };
        *core.place.write().unwrap_or_else(PoisonError::into_inner) = after;
        drop(held);
        core.look_for_games();
        core.announce();
        Ok(())
    }
}

/// How much of the engine is not on this Mac yet. After an interruption that can be nothing.
pub(crate) fn engine_download(l: &Layout) -> u64 {
    let downloads = setup::downloads().into_iter();
    let missing = downloads.filter(|d| !l.archive(&d.sha256, &d.file_name).is_file());
    missing.map(|d| d.size).sum()
}

/// Folders in the archive that do not belong to the engine.
fn own_downloads(l: &Layout) -> Result<Vec<PathBuf>> {
    let engine: HashSet<String> = setup::downloads().into_iter().map(|d| d.sha256).collect();
    let folders = entries(&l.downloads())?.into_iter();
    let is_ours = |e: &DirEntry| e.file_name().to_str().is_some_and(|n| !engine.contains(n));
    Ok(folders.filter(is_ours).map(|e| e.path()).collect())
}
