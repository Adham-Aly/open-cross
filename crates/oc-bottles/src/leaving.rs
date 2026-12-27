//! What programs have saved inside a bottle that goes, when the person's files stay.
//!
//! It is copied out first, into a hidden folder of ours beside the files folders. That becomes part of the files folder only
//! when it is certain that the bottle goes. So many bottles can go together or not at all: a copy that fails, or an app that
//! is killed, leaves nothing in the person's files, and the library as it was.

use crate::{
    copies::require_all,
    disk,
    failure::{At, bad_data, if_there, internal},
    files,
    kept::{self, SET_ASIDE},
    progress::{self, Place, What},
    registry::Engines,
    removing::each_file,
    safe_fs::{self, Kind},
    store::{OTHER_SAVED_DATA, Store, first_free},
};
use oc_model::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Beside the files folders, with the number of the bottle.
const LEAVING: &str = ".leaving-";
/// In there: what will be in the files folder, and the one that gives way for it.
const FILES: &str = "files";
const REPLACED: &str = "replaced";
/// Written last. Without it, what is there is not complete.
const ABOUT: &str = "about.toml";
/// The files folder of a bottle whose own file is damaged, so that nobody knows its name.
const RECOVERED: &str = "Recovered";
/// In there: the copies of earlier saves that such a bottle had. They may be the better ones.
pub const OLDER_COPIES: &str = "Older Copies of Saves";
/// In there: files that were just being exchanged for others.
const INTERRUPTED: &str = "Files";

#[derive(Serialize, Deserialize)]
struct About {
    schema: u32,
    /// The files folder. None: a new one.
    folder: Option<String>,
}

impl Store {
    /// Copies out what programs have saved inside this bottle, for `delete_kept`. The caller has stopped it, and keeps it from
    /// being used until then. When earlier saves were just being brought back, that is finished or undone first: until then nobody
    /// knows which are the present ones. Else this changes nothing in the bottle or in the person's files, and it leaves nothing
    /// behind when it fails.
    pub fn keep_saves(&self, id: BottleId) -> Result<()> {
        // An earlier try may have left the only copy of something.
        self.drop_kept(id)?;
        let to = self.leaving(id);
        let kept = self.copy_out(id, &to);
        if kept.is_err() {
            safe_fs::remove_tree(&to).unwrap_or_else(|e| tracing::warn!("the next start removes it: {e}"));
        }
        kept
    }

    fn copy_out(&self, id: BottleId, to: &Path) -> Result<()> {
        let files = to.join(FILES);
        let folder = match self.load(id) {
            Ok(b) if b.live_tree == 0 => return Ok(()),
            Ok(_) => {
                self.settle_earlier_saves(id)?;
                let b = self.load(id)?;
                let own = self.layout().program_files(&b.files_folder);
                if safe_fs::metadata(&own)?.is_some_and(|m| m.kind != Kind::Folder) {
                    // A program can put a link there as well, so nobody knows what it leads to.
                    return Err(bad_data(&own, "a link").with("path", own.to_string_lossy()));
                }
                // What an earlier copy of the program has left is part of it: the newer of two files counts.
                copy_folder(&own.join(OTHER_SAVED_DATA), &files.join(OTHER_SAVED_DATA))?;
                self.carry_out(
                    id,
                    b.live_tree,
                    &self.own(&b, 0)?,
                    &self.engines_names(&b.engine),
                    &files,
                )?;
                self.note_programs(&b, &own, &files)?;
                Some(b.files_folder)
            }
            // It is being removed already.
            Err(e) if e.code == Code::NotFound => return Ok(()),
            Err(_) => {
                let Some(newest) = self.trees(id)?.last().copied() else {
                    return Ok(());
                };
                let what = self.own_of_damaged(id, newest)?;
                self.carry_out(id, newest, &what, &Engines::default(), &files)?;
                for copy in self.copies_of(id)? {
                    copy_folder(&self.earlier(id).join(&copy), &files.join(OLDER_COPIES).join(&copy))?;
                }
                copy_folder(&self.interrupted_files(id), &files.join(OLDER_COPIES).join(INTERRUPTED))?;
                None
            }
        };
        if !safe_fs::exists(&files) {
            return Ok(());
        }
        // The original goes next.
        disk::flush(to).at("flush the disk of", to)?;
        files::write(&to.join(ABOUT), &About { schema: 1, folder })
    }

    /// Fails when a single file cannot be copied.
    fn carry_out(&self, id: BottleId, tree: u32, what: &What, engines: &Engines, files: &Path) -> Result<()> {
        let from = Place::tree(&self.layout().tree(id, tree));
        let kept = Place::kept(&files.join(OTHER_SAVED_DATA));
        let failed = progress::carry(&from, &kept, what, engines, &kept::new_aside(files)?)?;
        failed.map_or(Ok(()), Err)
    }

    /// Has `keep_saves` copied anything, and all of it?
    pub fn are_saves_kept(&self, id: BottleId) -> bool {
        safe_fs::exists(&self.leaving(id).join(ABOUT))
    }

    /// Puts what `keep_saves` has copied into the files folder. Can be done again after an interruption. An empty folder still
    /// says that it was done, until `forget_kept_saves`. When this returns, a power failure cannot take them away any more: the
    /// bottle goes next.
    pub(crate) fn put_saves_in_place(&self, id: BottleId) -> Result<()> {
        if !self.are_saves_kept(id) {
            return Ok(());
        }
        let from = self.leaving(id);
        match self.folder_for(id, &from)? {
            Some(folder) => self.put_into(&folder, &from)?,
            None if safe_fs::exists(&from.join(FILES)) => {
                let new = self.layout().program_files(&self.free_folder_for_recovery()?);
                safe_fs::rename(&from.join(FILES), &new)?;
            }
            None => {}
        }
        disk::flush(&from).at("flush the disk of", &from)
    }

    /// The files folder of the bottle. None: they need a new one.
    fn folder_for(&self, id: BottleId, from: &Path) -> Result<Option<String>> {
        let about: About = files::read(&from.join(ABOUT))?;
        let Some(folder) = about.folder else { return Ok(None) };
        if !safe_fs::is_plain_name(&folder) {
            return Err(internal(format!("{folder:?} is no name of a files folder")));
        }
        // When the bottle has gone long since, another may have it by now.
        let is_taken = self.files_folder_used(&folder, Some(id))?;
        Ok((!is_taken).then_some(folder))
    }

    fn put_into(&self, folder: &str, from: &Path) -> Result<()> {
        let files = from.join(FILES);
        let to = self.layout().program_files(folder);
        for (name, _) in if_there(safe_fs::list(&files.join(SET_ASIDE)))?.unwrap_or_default() {
            let aside = to.join(SET_ASIDE);
            safe_fs::create_dir_all(&aside)?;
            let free = first_free(&name, |name| Ok(safe_fs::metadata(&aside.join(name))?.is_none()))?;
            safe_fs::rename(&files.join(SET_ASIDE).join(&name), &aside.join(free))?;
        }
        let new = files.join(OTHER_SAVED_DATA);
        if safe_fs::exists(&new) {
            safe_fs::create_dir_all(&to)?;
            let place = to.join(OTHER_SAVED_DATA);
            if safe_fs::metadata(&place)?.is_some() {
                safe_fs::rename(&place, &from.join(REPLACED))?;
            }
            safe_fs::rename(&new, &place)?;
        }
        Ok(())
    }

    /// Once the bottle has gone.
    pub(crate) fn forget_kept_saves(&self, id: BottleId) -> Result<()> {
        safe_fs::remove_tree(&self.leaving(id))
    }

    /// Removes what `keep_saves` has copied for bottles that stay after all: another one failed, or the app was killed. The only
    /// saves of a bottle that has gone are put in their place first.
    pub fn drop_kept_saves(&self) -> Result<()> {
        let folders = self.layout().program_files("");
        let mut result = Ok(());
        for (name, _) in if_there(safe_fs::list(&folders))?.unwrap_or_default() {
            let id = name.strip_prefix(LEAVING).and_then(|id| id.parse::<BottleId>().ok());
            if let Some(id) = id {
                result = result.and(self.drop_kept(id));
            }
        }
        result
    }

    fn drop_kept(&self, id: BottleId) -> Result<()> {
        match self.load(id) {
            Err(e) if e.code == Code::NotFound => self.put_saves_in_place(id)?,
            Err(e) if e.code != Code::BadData => return Err(e),
            _ => self.put_replaced_back(id)?,
        }
        self.forget_kept_saves(id)
    }

    /// `put_saves_in_place` was interrupted when what had been in the files folder had just given way.
    fn put_replaced_back(&self, id: BottleId) -> Result<()> {
        let from = self.leaving(id);
        if !safe_fs::exists(&from.join(REPLACED)) {
            return Ok(());
        }
        let Some(folder) = self.folder_for(id, &from)? else {
            return Ok(());
        };
        let place = self.layout().program_files(&folder).join(OTHER_SAVED_DATA);
        match safe_fs::metadata(&place)? {
            // The new one is there already, which has all of it.
            Some(_) => Ok(()),
            None => safe_fs::rename(&from.join(REPLACED), &place),
        }
    }

    fn leaving(&self, id: BottleId) -> PathBuf {
        self.layout().program_files(&format!("{LEAVING}{id}"))
    }

    fn free_folder_for_recovery(&self) -> Result<String> {
        first_free(RECOVERED, |folder| {
            Ok(safe_fs::metadata(&self.layout().program_files(folder))?.is_none())
        })
    }
}

/// Every file of a folder of ours into a new one, as clones where the disk can. Nothing when there is no such folder.
fn copy_folder(from: &Path, to: &Path) -> Result<()> {
    if !safe_fs::exists(from) {
        return Ok(());
    }
    let (mut all, mut size) = (Vec::new(), 0);
    let mut unread = each_file(from, &mut |path, about| {
        size += about.size;
        all.push(path.to_owned());
        Ok(())
    })?;
    unread.iter_mut().for_each(|folder| *folder = from.join(&*folder));
    require_all(&unread)?;
    safe_fs::create_dir_all(to)?;
    progress::require_space(from, to, size)?;
    all.iter()
        .try_for_each(|path| progress::copy(&from.join(path), to, path))
}
