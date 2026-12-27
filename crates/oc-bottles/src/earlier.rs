//! Copies of what was saved in a bottle, from before it went on with a newer engine: the engine may fit the program less well
//! than the one before. Beside them are those that are made before one is brought back, so that nothing is ever lost by that.
//! A copy that somebody has made in a folder of their own, in `copies`, comes back in the same way.
//!
//! A copy is never changed. Bringing one back makes a new tree and a new files folder, and both get their places together:
//! whatever interrupts it, the bottle has all of its present saves or all of the earlier ones.

use crate::{
    added,
    copies::{has_same_bytes, place_aside, require_all},
    disk,
    failure::{At, bad_data, if_there, internal},
    files, kept,
    progress::{self, FOR_ALL_USERS, Place, Saved},
    registry,
    removing::{each_file, is_save_in_files},
    safe_fs::{self, Kind, Metadata, is_plain_name},
    saves,
    store::{Store, clone_readable, first_free},
};
use oc_model::*;
use rustix::{fs::XattrFlags, io::Errno};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// In the folder of a bottle: a folder for each copy.
const EARLIER: &str = "earlier";
/// The same while it is being removed.
const GOING: &str = ".earlier-going";
/// In a copy: what it is about, the files folder, the drive, and the settings that OpenCross had for the bottle. Those are for
/// people, and nothing brings them back.
const ABOUT: &str = "about.toml";
const FILES: &str = "files";
const DRIVE: &str = "drive_c";
const SETTINGS: &str = "settings.toml";
/// What programs have written into the first is the user's, into the second for all users, by their installers mostly.
const HIVES: [&str; 2] = ["user.reg", "system.reg"];
/// Beside the copies: how long they stay.
const KEEP: &str = "keep.toml";
/// A copy that is being made.
const UNFINISHED: &str = ".unfinished";
/// In the folder of a bottle while a copy is being brought back.
const JOURNAL: &str = "bringing.toml";
/// Beside the files folders, a folder with the new one in it, called `FILES` as soon as it is complete, and then with the one
/// that was replaced.
const BACK: &str = ".back-";
/// The new one until it is complete.
const MAKING: &str = "making";
/// What a person's own copy has for the Windows drive, for the tree before the last install, which gets it at the end.
const COPIED: &str = "copied";
/// An attribute of the new files folder. It stays the same in a backup, on another Mac and when somebody moves the folder.
const MARK: &str = "app.opencross.bringing";

const DAY: u64 = 24 * 60 * 60;
/// So long at least, in seconds, and until every program has started so often without trouble.
const LIFE: u64 = 30 * DAY;
const GOOD_STARTS: u32 = 3;
/// A clock can be set wrong by years. More than this never counts at once.
const MOST_AT_ONCE: u64 = 7 * DAY;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EarlierKind {
    /// From before the bottle moved to a newer engine, which an update of macOS had made necessary.
    BeforeMacosUpdate,
    /// The same, and the engine came with an update of the app.
    BeforeAppUpdate,
    /// The ones it had until others were brought back.
    BeforeBringingBack,
}

/// A copy that can be brought back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EarlierSaves {
    pub id: String,
    /// When these were the present ones, in seconds since 1970.
    pub from: u64,
    pub bytes: u64,
    pub kind: EarlierKind,
    /// The last one that was brought back: the present saves come from it.
    pub brought_back: bool,
    /// The programs it is of. What others have saved that came later stays as it is.
    pub programs: Vec<ProgramId>,
    /// Those of them that are another version now, with other files in the same folder. In there, only files whose names say
    /// that they are saves or settings are brought back.
    pub updated: Vec<ProgramId>,
}

#[derive(Debug, Serialize, Deserialize)]
struct About {
    schema: u32,
    kind: EarlierKind,
    from: u64,
    /// The live tree at that time. While it still is, what the copy was made for has not happened.
    tree: u32,
    /// The tree of the last install at that time.
    installs_of: u32,
    /// Without this file.
    count: u64,
    bytes: u64,
    /// The folders of the programs.
    #[serde(default)]
    programs: Vec<ProgramFiles>,
    /// All programs of the bottle.
    #[serde(default)]
    ids: Vec<ProgramId>,
}

/// Tells whether a program is still the same version: its code has the same files, sizes and dates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ProgramFiles {
    /// Its folder on the drive.
    folder: PathBuf,
    count: u64,
    bytes: u64,
    newest: u64,
}
impl ProgramFiles {
    /// Is this a file in its folder that may be a save or a part of the program? Only names tell.
    fn keeps(&self, path: &Path) -> bool {
        let below = path.strip_prefix(&self.folder);
        below.is_ok_and(|below| !saves::is_save(below) && !saves::is_setting(below))
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Keep {
    schema: u32,
    /// When somebody last looked at this, by the clock of that time.
    seen: u64,
    /// How many seconds have passed since the last copy was made or brought back.
    age: u64,
    /// The copy that was brought back last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    brought_back: Option<String>,
    /// Those that had a card then.
    #[serde(default)]
    programs: Vec<Starts>,
}
#[derive(Debug, Serialize, Deserialize)]
struct Starts {
    program: ProgramId,
    good: u32,
}
impl Keep {
    fn new(b: &BottleFile, now: u64) -> Self {
        Self {
            schema: 1,
            seen: now,
            age: 0,
            brought_back: None,
            programs: cards(b).map(|program| Starts { program, good: 0 }).collect(),
        }
    }
    /// Whether there is something to note. For less than a day there is not: the app looks at this whenever it is opened.
    fn look(&mut self, now: u64) -> bool {
        let is_noted = now < self.seen || now - self.seen >= DAY;
        if is_noted {
            self.age += now.saturating_sub(self.seen).min(MOST_AT_ONCE);
            self.seen = now;
        }
        is_noted
    }
    fn is_over(&self, b: &BottleFile) -> bool {
        let is_there = |s: &&Starts| cards(b).any(|p| p == s.program);
        self.age >= LIFE && self.programs.iter().filter(is_there).all(|s| s.good >= GOOD_STARTS)
    }
}
/// Steam's games are not among them: Steam starts them, and nobody sees how that goes.
fn cards(b: &BottleFile) -> impl Iterator<Item = ProgramId> {
    let is_card = |p: &&ProgramEntry| p.shown && matches!(p.target, Target::Windows { .. });
    b.programs.iter().filter(is_card).map(|p| p.id)
}

#[derive(Debug, Serialize, Deserialize)]
struct Bringing {
    schema: u32,
    from: u32,
    to: u32,
    /// The new files folder has this mark, wherever it is.
    mark: String,
    at: u64,
    /// The copy, when it is one of ours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    copy: Option<String>,
    /// Only with a person's own copy: the folder in the new files folder for what gave way. Such a copy has documents as well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    aside: Option<PathBuf>,
}

/// The places of the new saves until they get those of the present ones, which they are clones of at first.
pub(crate) struct NewSaves {
    pub tree: PathBuf,
    pub files: PathBuf,
    /// For what of a person's own copy goes to the Windows drive.
    pub copied: PathBuf,
}

impl Store {
    /// Copies everything that was saved in a stopped bottle, before it moves to a newer engine. The copy is complete and on the
    /// disk after that, and counts once the bottle has another live tree. None is made when nothing was saved. `settings` are the bottle's without what was found out
    /// for the earlier engine.
    pub fn keep_earlier_saves(&self, b: &BottleFile, settings: &BottleFile, kind: EarlierKind) -> Result<()> {
        self.settle_earlier_saves(b.id)?;
        let new = self.copy_present(b, settings, kind, None)?;
        if self.holds_nothing(b, &new)? {
            self.remove_unfinished(b.id);
            return Ok(());
        }
        self.name_copy(b, &new).map(drop)
    }

    /// How many copies there are, and what they take. Also of a bottle whose `bottle.toml` is damaged.
    pub fn earlier_size(&self, id: BottleId) -> Result<(usize, u64)> {
        let copies = self.copies_of(id)?;
        let sizes = copies
            .iter()
            .map(|copy| safe_fs::folder_size(&self.earlier(id).join(copy)));
        Ok((copies.len(), sizes.sum::<Result<u64>>()?))
    }

    /// The newest first.
    pub fn earlier_saves(&self, b: &BottleFile) -> Result<Vec<EarlierSaves>> {
        let mut found = Vec::new();
        let copies = self.copies_of(b.id)?;
        if copies.is_empty() {
            return Ok(found);
        }
        let brought_back = self.keep(b)?.brought_back;
        let present = self.program_files(b).unwrap_or_else(|e| {
            tracing::warn!(bottle = %b.id, "nobody knows whether its programs were updated: {e}");
            Vec::new()
        });
        for id in copies {
            match self.about(b.id, &id) {
                Ok(about) if about.tree != b.live_tree => found.push(EarlierSaves {
                    brought_back: brought_back.as_ref() == Some(&id),
                    id,
                    from: about.from,
                    bytes: about.bytes,
                    kind: about.kind,
                    updated: updated_since(b, &present, &about),
                    programs: about.ids,
                }),
                Ok(_) => {}
                Err(e) => tracing::warn!(bottle = %b.id, "earlier saves cannot be used: {e}"),
            }
        }
        found.sort_by(|a, b| (b.from, &b.id).cmp(&(a.from, &a.id)));
        Ok(found)
    }

    /// Makes one of them the present saves, and those a copy. The caller has stopped the bottle and holds its lock. Documents in
    /// the files folder stay as they are. When it fails, nothing has changed.
    pub fn bring_earlier_saves_back(&self, id: BottleId, copy: &str) -> Result<BottleFile> {
        self.settle_earlier_saves(id)?;
        let b = self.load(id)?;
        let gone = || OcError::new(Code::NotFound, format!("{id} has no earlier saves {copy:?}"));
        if !self.earlier_saves(&b)?.iter().any(|e| e.id == copy) {
            return Err(gone());
        }
        let from = self.earlier(id).join(copy);
        let about = self.about(id, copy)?;
        let (count, bytes) = measure(&from)?;
        if (count, bytes) != (about.count, about.bytes) {
            let why = format!(
                "{count} files with {bytes} bytes, and there were {} with {}",
                about.count, about.bytes
            );
            return Err(bad_data(&from, why).with("hint", "This copy is damaged."));
        }

        let done = match self.keep_present(&b, &from) {
            Ok(true) => self.exchange(&b, Some(copy), |new| {
                self.fill_tree(&b, &from, &about, &new.tree)?;
                self.fill_files(&b, &from, &about, &new.files)?;
                Ok(None)
            }),
            Ok(false) => {
                self.begin_again(&b, copy)?;
                return Ok(b);
            }
            Err(e) => Err(e),
        };
        self.end_exchange(&b, done)
    }

    /// After `exchange`, however that went: the bottle has the new saves, or this fails and it has those that it had.
    pub(crate) fn end_exchange(&self, b: &BottleFile, done: Result<()>) -> Result<BottleFile> {
        let id = b.id;
        let done = done.and_then(|()| self.settle_earlier_saves(id));
        if done.is_err() {
            // Back to the present saves, unless the others are complete already.
            let again = self.give_files_back(b).and_then(|()| self.settle_earlier_saves(id));
            if let Err(e) = again {
                tracing::error!(bottle = %id, "the next start has to put its saves in order: {e}");
            }
        }
        let now = self.load(id)?;
        if now.live_tree == b.live_tree {
            done?;
            return Err(internal("the saves did not get their place"));
        }
        if let Err(e) = done {
            tracing::warn!(bottle = %id, "saves are back, but: {e}");
        }
        Ok(now)
    }

    /// The new files folder has its place, and its tree cannot get its own: then the present saves stay.
    fn give_files_back(&self, b: &BottleFile) -> Result<()> {
        let Some(bringing) = if_there(files::read::<Bringing>(&self.journal(b.id)))? else {
            return Ok(());
        };
        let (files, old) = (
            self.layout().program_files(&b.files_folder),
            self.back(b.id).join(FILES),
        );
        if self.load(b.id)?.live_tree != bringing.to && has_mark(&files, &bringing.mark)? {
            change_places(&files, &old)?;
        }
        Ok(())
    }

    /// Nobody knows yet whether these are the right ones.
    fn begin_again(&self, b: &BottleFile, copy: &str) -> Result<()> {
        let keep = Keep {
            brought_back: Some(copy.to_owned()),
            ..Keep::new(b, now_seconds())
        };
        self.write_keep(b, &keep)
    }

    /// Copies the present saves, unless there is such a copy. False when they are those that are to be brought back.
    fn keep_present(&self, b: &BottleFile, from: &Path) -> Result<bool> {
        let present = self.copy_present(b, b, EarlierKind::BeforeBringingBack, Some(from))?;
        let is_there = is_same(&present, from)?;
        let mut is_known = is_there;
        for other in self.copies_of(b.id)? {
            is_known |= is_same(&present, &self.earlier(b.id).join(other))?;
        }
        match is_known {
            true => self.remove_unfinished(b.id),
            false => _ = self.name_copy(b, &present)?,
        }
        Ok(!is_there)
    }

    /// Puts saves into clones of the live tree and of the files folder with `fill`, and gives those the places of the present
    /// ones. `copy` is the one of ours that they come from. `fill` returns `Bringing::aside`. Then comes `end_exchange`.
    pub(crate) fn exchange(
        &self,
        b: &BottleFile,
        copy: Option<&str>,
        fill: impl FnOnce(&NewSaves) -> Result<Option<PathBuf>>,
    ) -> Result<()> {
        let (id, l) = (b.id, self.layout());
        let (new, back) = (self.next_tree(id)?, self.back(id));
        let mark = uuid::Uuid::new_v4().simple().to_string();
        let make = || {
            step()?;
            self.clone_for_engine(id, b.live_tree, new)?;
            step()?;
            let saves = NewSaves {
                tree: l.tree(id, new),
                files: self.clone_of_files(b)?,
                copied: back.join(COPIED),
            };
            let aside = fill(&saves)?;
            step()?;
            give_mark(&saves.files, &mark)?;
            let made = back.join(FILES);
            safe_fs::rename(&saves.files, &made)?;
            step()?;
            // Before the note that says that all of it is there.
            self.flush_disk()?;
            let files = l.program_files("");
            disk::flush(&files).at("flush the disk of", &files)?;
            let bringing = Bringing {
                schema: 1,
                from: b.live_tree,
                to: new,
                mark,
                at: now_seconds(),
                copy: copy.map(str::to_owned),
                aside,
            };
            step()?;
            files::write(&self.journal(id), &bringing)?;
            // The files folders can be on another disk, and nothing may change there while this note can still get lost.
            self.flush_disk()?;
            Ok(made)
        };
        let made = match make() {
            Ok(made) => made,
            Err(e) => {
                if let Err(e) = self.delete_tree(id, new) {
                    tracing::warn!("a tree that nobody uses stays: {e}");
                }
                return Err(e);
            }
        };
        step()?;
        change_places(&made, &l.program_files(&b.files_folder))?;
        step()
    }

    /// Programs that are another version by now, and have other files of their own.
    fn other_versions(&self, b: &BottleFile, about: &About) -> Result<Vec<ProgramFiles>> {
        let mut programs = self.program_files(b)?;
        programs.retain(|p| !about.programs.contains(p));
        Ok(programs)
    }

    /// Puts the earlier saves into `tree`, a clone of the live one.
    fn fill_tree(&self, b: &BottleFile, copy: &Path, about: &About, tree: &Path) -> Result<()> {
        let old = self.layout().tree(b.id, b.live_tree);
        let place = Place::tree(tree);
        let others = self.other_versions(b, about)?;
        let is_its_own = |path: &Path| others.iter().any(|p| p.keeps(path));
        let theirs = files_in(&copy.join(DRIVE))?;
        let had: BTreeSet<PathBuf> = theirs.keys().map(|path| progress::owner(path)).collect();
        let is_same_install = about.installs_of == b.installs_of(b.live_tree);
        let present = self.saved_inside(b)?;
        // Another program has come into these since: a launcher has installed it, for example. Without these files it is broken.
        let is_newcomers = |folder: &Path| {
            let was_there = |p: &ProgramFiles| p.folder.as_os_str().eq_ignore_ascii_case(folder.as_os_str());
            !about.programs.iter().any(was_there)
        };
        let newcomers: BTreeSet<PathBuf> = present
            .left_out
            .iter()
            .filter(|(folder, left)| !left.remade && is_newcomers(folder))
            .map(|(folder, _)| progress::in_lower_case(folder))
            .collect();
        // What nobody had then belongs to a program that came later, or was saved for the first time since.
        let goes = |path: &Path| {
            let owner = progress::owner(path);
            !is_its_own(path) && (had.contains(&owner) || is_same_install && !newcomers.contains(&owner))
        };
        for file in present.files.iter().filter(|f| goes(&f.path)) {
            safe_fs::remove(&place.drive.join(&file.path))?;
        }
        step()?;
        let mut placed = added::placed(tree);
        for path in theirs.keys().filter(|path| !is_its_own(path)) {
            progress::copy(&copy.join(DRIVE).join(path), &place.drive, path)?;
            // Their dates are from before, and they are the person's all the same.
            placed.add(path);
        }
        added::write_placed(tree, &placed)?;
        step()?;
        let engines = self.engines_names(&b.engine);
        for (hive, name) in HIVES.into_iter().enumerate() {
            // What installers have written belongs to what they have installed.
            if hive == 1 && !is_same_install {
                continue;
            }
            let read = |folder: &Path| safe_fs::read(&folder.join(name), progress::MOST_REGISTRY);
            let Some(theirs) = if_there(read(copy))? else {
                continue;
            };
            let merged = registry::with_programs_of(&read(&old)?, &theirs, &engines, now_seconds(), is_same_install);
            let merged = merged.ok_or_else(|| bad_data(&old.join(name), "not a registry"))?;
            safe_fs::write_over(&tree.join(name), &merged)?;
        }
        Ok(())
    }

    /// The files folder. Fails when it is a link, which a program can have put there as well.
    fn real_files(&self, b: &BottleFile) -> Result<PathBuf> {
        let files = self.layout().program_files(&b.files_folder);
        if safe_fs::metadata(&files)?.is_some_and(|m| m.kind == Kind::Link) {
            let hint = format!(
                "The folder with the files of “{}” was replaced by a link, which is not followed.",
                b.name
            );
            return Err(bad_data(&files, "a link").with("hint", hint));
        }
        Ok(files)
    }

    fn clone_of_files(&self, b: &BottleFile) -> Result<PathBuf> {
        let files = self.real_files(b)?;
        let back = self.back(b.id);
        let new = back.join(MAKING);
        safe_fs::create_dir_all(&back)?;
        disk::require_apfs_with_space(&back, 0)?;
        match safe_fs::metadata(&files)? {
            Some(_) => clone_readable(&files, &new)?,
            None => safe_fs::create_dir_all(&new)?,
        }
        Ok(new)
    }

    /// Puts the earlier saves into `new`, a clone of the files folder. The documents of today stay.
    fn fill_files(&self, b: &BottleFile, copy: &Path, about: &About, new: &Path) -> Result<()> {
        step()?;
        let theirs = files_in(&copy.join(FILES))?;
        progress::require_space(copy, new, theirs.values().map(|m| m.size).sum())?;
        // As in the tree: what a program has saved that came later stays.
        let in_windows = |path: &Path| Path::new("users/user").join(path);
        let had: BTreeSet<PathBuf> = theirs.keys().map(|path| progress::owner(&in_windows(path))).collect();
        let is_same_install = about.installs_of == b.installs_of(b.live_tree);
        let goes = |path: &Path| {
            is_save_in_files(path) && (is_same_install || had.contains(&progress::owner(&in_windows(path))))
        };
        for path in files_in(new)?.keys().filter(|path| goes(path)) {
            safe_fs::remove(&new.join(path))?;
        }
        for path in theirs.keys() {
            progress::copy(&copy.join(FILES).join(path), new, path)?;
        }
        Ok(())
    }

    /// Finishes or undoes what was interrupted, and removes copies of moves that did not happen. Nothing may run in the bottle,
    /// and nothing may be opened before this. The caller holds its lock.
    pub fn settle_earlier_saves(&self, id: BottleId) -> Result<()> {
        self.finish_bringing_back(id)?;
        safe_fs::remove_tree(&self.layout().bottle(id).join(GOING))?;
        if !safe_fs::exists(&self.earlier(id)) {
            return Ok(());
        }
        safe_fs::remove_tree(&self.earlier(id).join(UNFINISHED))?;
        let live = self.load(id)?.live_tree;
        let mut any = false;
        for copy in self.copies_of(id)? {
            // One that cannot be read goes with the others.
            match self.about(id, &copy) {
                Ok(about) if about.tree == live => safe_fs::remove_tree(&self.earlier(id).join(copy))?,
                _ => any = true,
            }
        }
        if !any {
            safe_fs::remove_tree(&self.earlier(id))?;
        }
        Ok(())
    }

    fn finish_bringing_back(&self, id: BottleId) -> Result<()> {
        let (journal, back) = (self.journal(id), self.back(id));
        let Some(bringing) = if_there(files::read::<Bringing>(&journal))? else {
            return self.clear_back(id);
        };
        let b = self.load(id)?;
        let all = self.layout().program_files("");
        if !safe_fs::exists(&all) {
            // Its disk may come back, and until then nobody knows which saves are the present ones.
            return Err(OcError::new(Code::NotFound, format!("{} is not there", all.display())));
        }
        let (files, old) = (self.layout().program_files(&b.files_folder), back.join(FILES));
        let is_live = b.live_tree == bringing.to;
        let aside = bringing.aside.as_deref();
        let goes = match (has_mark(&files, &bringing.mark)?, has_mark(&old, &bringing.mark)?) {
            (true, _) if is_live => bringing.from,
            (true, _) if b.live_tree == bringing.from => {
                bring_documents_along(&old, &files, aside)?;
                step()?;
                self.update(id, &mut |b| {
                    b.go_on_with(bringing.to, bringing.from, bringing.at);
                    Ok(())
                })?;
                step()?;
                bringing.from
            }
            // Another tree went live before this was finished, and it has the saves that were there before.
            (true, _) => {
                if safe_fs::exists(&old) {
                    bring_documents_along(&files, &old, aside)?;
                    safe_fs::swap(&files, &old)?;
                }
                bringing.to
            }
            // The two are on two disks, and the power failed.
            (false, true) if is_live => {
                bring_documents_along(&files, &old, aside)?;
                change_places(&old, &files)?;
                bringing.from
            }
            (false, true) => bringing.to,
            (false, false) => {
                match (safe_fs::metadata(&files)?.is_some(), safe_fs::metadata(&old)?.is_some()) {
                    (true, true) => return Err(which_of_the_two(&b, &files, &old)),
                    // Somebody has deleted the other one, or moved it away because we asked for that.
                    (false, true) => safe_fs::rename(&old, &files)?,
                    _ => {}
                }
                if is_live { bringing.from } else { bringing.to }
            }
        };
        if goes == bringing.from {
            if let Some(copy) = &bringing.copy
                && safe_fs::exists(&self.earlier(id))
            {
                self.begin_again(&b, copy)?;
            }
            let copied = back.join(COPIED);
            if safe_fs::exists(&copied)
                && let Err(e) = self.fill_previous(&b, &copied)
            {
                // The present saves are complete, and an undo takes along what it can tell from the program's files.
                tracing::warn!(bottle = %id, "the tree before the last install does not have all saves of a copy: {e}");
            }
            step()?;
        }
        safe_fs::remove_tree(&back)?;
        self.delete_tree(id, goes)?;
        take_mark(&files);
        safe_fs::remove(&journal)
    }

    /// Without a note, all that can be there is a new folder that never got its place. Anything else were the present saves once,
    /// and the note was lost.
    fn clear_back(&self, id: BottleId) -> Result<()> {
        let back = self.back(id);
        let old = back.join(FILES);
        if safe_fs::metadata(&old)?.is_some() && !has_any_mark(&old)? {
            let aside = kept::new_aside(&self.layout().program_files(&self.load(id)?.files_folder))?;
            tracing::warn!(bottle = %id, "nobody knows whose saves these are: they go to {}", aside.display());
            safe_fs::create_dir_all(aside.parent().unwrap_or(&aside))?;
            safe_fs::rename(&old, &aside)?;
        }
        safe_fs::remove_tree(&back)
    }

    /// Everything of this kind goes with the bottle.
    pub(crate) fn remove_earlier(&self, id: BottleId) -> Result<()> {
        safe_fs::remove_tree(&self.back(id))?;
        safe_fs::remove_tree(&self.layout().bottle(id).join(GOING))?;
        safe_fs::remove_tree(&self.earlier(id))
    }

    /// A program has started and was used without trouble.
    pub fn count_good_start(&self, id: BottleId, program: ProgramId) -> Result<()> {
        if !safe_fs::exists(&self.earlier(id)) {
            return Ok(());
        }
        let _changing = self.changing()?;
        let b = self.load(id)?;
        let mut keep = self.keep(&b)?;
        let starts = keep.programs.iter_mut().find(|s| s.program == program);
        let Some(starts) = starts.filter(|s| s.good < GOOD_STARTS) else {
            return Ok(());
        };
        starts.good += 1;
        self.write_keep(&b, &keep)
    }

    /// Removes the copies when nobody needs them any more: all of them, because each may be the way back from another. True when
    /// it did. Leaves everything for another time while the bottle is in use. `now` is in seconds since 1970.
    pub fn drop_outlived_saves(&self, id: BottleId, now: u64) -> Result<bool> {
        if !safe_fs::exists(&self.earlier(id)) {
            return Ok(false);
        }
        let _lock = match self.lock_exclusive(id, Duration::ZERO) {
            Err(e) if e.code == Code::BottleBusy => return Ok(false),
            lock => lock?,
        };
        self.settle_earlier_saves(id)?;
        let going = self.layout().bottle(id).join(GOING);
        {
            let _changing = self.changing()?;
            let b = self.load(id)?;
            if !safe_fs::exists(&self.earlier(id)) {
                return Ok(false);
            }
            let mut keep = self.keep(&b)?;
            let has_news = keep.look(now);
            if !keep.is_over(&b) {
                if has_news {
                    self.write_keep(&b, &keep)?;
                }
                return Ok(false);
            }
            // At once, so that nobody brings back half of one.
            safe_fs::rename(&self.earlier(id), &going)?;
        }
        safe_fs::remove_tree(&going)?;
        Ok(true)
    }

    /// A damaged one, or none, only means that they stay longer.
    fn keep(&self, b: &BottleFile) -> Result<Keep> {
        match if_there(files::read(&self.earlier(b.id).join(KEEP))) {
            Err(e) if e.code == Code::BadData => {
                tracing::warn!("nobody knows how long earlier saves were kept: {e}");
                Ok(Keep::new(b, now_seconds()))
            }
            keep => Ok(keep?.unwrap_or_else(|| Keep::new(b, now_seconds()))),
        }
    }
    fn write_keep(&self, b: &BottleFile, keep: &Keep) -> Result<()> {
        files::write(&self.earlier(b.id).join(KEEP), keep)
    }

    /// Everything that was saved in the bottle, in a folder that has no name yet. Also whatever `other`, a copy that is about to be
    /// brought back, has a file for: that one gives way, whatever it is.
    fn copy_present(
        &self,
        b: &BottleFile,
        settings: &BottleFile,
        kind: EarlierKind,
        other: Option<&Path>,
    ) -> Result<PathBuf> {
        let l = self.layout();
        let new = self.earlier(b.id).join(UNFINISHED);
        safe_fs::remove_tree(&new)?;
        step()?;
        let files = self.real_files(b)?;
        let mut in_files = files_in(&files)?;
        let mut theirs = [BTreeMap::new(), BTreeMap::new()];
        if let Some(other) = other {
            theirs = [files_in(&other.join(FILES))?, files_in(&other.join(DRIVE))?];
        }
        in_files.retain(|path, _| is_save_in_files(path) || theirs[0].contains_key(path));
        let drive = l.tree(b.id, b.live_tree).join(DRIVE);
        let found = self.saved_inside(b)?.files.into_iter();
        let mut inside: BTreeMap<PathBuf, u64> = found.map(|f| (f.path, f.size)).collect();
        for path in theirs[1].keys() {
            if let Some(there) = safe_fs::metadata(&drive.join(path))?.filter(|m| m.kind == Kind::File) {
                inside.insert(path.clone(), there.size);
            }
        }
        let tree = l.tree(b.id, b.live_tree);
        let size = in_files.values().map(|m| m.size).chain(inside.values().copied()).sum();
        safe_fs::create_dir_all(&new)?;
        progress::require_space(&files, &new, size)?;
        for path in in_files.keys() {
            progress::copy(&files.join(path), &new.join(FILES), path)?;
        }
        step()?;
        for path in inside.keys() {
            progress::copy(&drive.join(path), &new.join(DRIVE), path)?;
        }
        let engines = self.engines_names(&b.engine);
        for name in HIVES {
            let hive = tree.join(name);
            let Some(text) = if_there(safe_fs::read(&hive, progress::MOST_REGISTRY))? else {
                continue;
            };
            let text = registry::of_programs(&text, &engines).ok_or_else(|| bad_data(&hive, "not a registry"))?;
            safe_fs::write_over(&new.join(name), &text)?;
        }
        files::write(&new.join(SETTINGS), settings)?;
        let (count, bytes) = measure(&new)?;
        let about = About {
            schema: 1,
            kind,
            from: now_seconds(),
            tree: b.live_tree,
            installs_of: b.installs_of(b.live_tree),
            count,
            bytes,
            programs: self.program_files(b)?,
            ids: b.programs.iter().map(|p| p.id).collect(),
        };
        files::write(&new.join(ABOUT), &about)?;
        Ok(new)
    }

    /// What the installer has written for the whole Mac says nothing about that.
    fn holds_nothing(&self, b: &BottleFile, copy: &Path) -> Result<bool> {
        let engines = self.engines_names(&b.engine);
        let mut installed = 0;
        for p in &b.programs {
            installed = installed.max(self.sound_receipt(b.id, p.id)?.map_or(0, |r| r.ready));
        }
        for (name, since) in HIVES.into_iter().zip([0, installed]) {
            let text = if_there(safe_fs::read(&copy.join(name), progress::MOST_REGISTRY))?;
            if text.is_some_and(|text| registry::has_programs_values(&text, since, &engines)) {
                return Ok(false);
            }
        }
        Ok(files_in(&copy.join(FILES))?.is_empty() && files_in(&copy.join(DRIVE))?.is_empty())
    }

    /// Gives a copy its place. From then on it is a copy like the others.
    fn name_copy(&self, b: &BottleFile, new: &Path) -> Result<PathBuf> {
        let folder = self.earlier(b.id);
        disk::flush(new).at("flush the disk of", new)?;
        let keep = Keep {
            brought_back: self.keep(b)?.brought_back,
            ..Keep::new(b, now_seconds())
        };
        self.write_keep(b, &keep)?;
        step()?;
        let is_free = |name: &str| Ok(safe_fs::metadata(&folder.join(name))?.is_none());
        let to = folder.join(first_free(&now_seconds().to_string(), is_free)?);
        safe_fs::rename(new, &to)?;
        step()?;
        Ok(to)
    }

    fn remove_unfinished(&self, id: BottleId) {
        let earlier = self.earlier(id);
        let removed = safe_fs::remove_tree(&earlier.join(UNFINISHED));
        if let Err(e) = removed.and_then(|()| safe_fs::remove_empty_folder(&earlier)) {
            tracing::warn!("a copy that nobody needs stays: {e}");
        }
    }

    /// What is somebody's in the live tree. Large files that a program may have downloaded are among them, because nobody can tell
    /// that from a save, and clones of them take no space.
    fn saved_inside(&self, b: &BottleFile) -> Result<Saved> {
        let place = Place::tree(&self.layout().tree(b.id, b.live_tree));
        let saved = progress::saved(&place, &self.own(b, 0)?)?;
        require_all(&saved.unread)?;
        Ok(saved)
    }

    fn program_files(&self, b: &BottleFile) -> Result<Vec<ProgramFiles>> {
        let drive = Place::tree(&self.layout().tree(b.id, b.live_tree)).drive;
        let mut programs = Vec::new();
        for p in self.program_folders(b)? {
            if p.path == Path::new(FOR_ALL_USERS) {
                continue;
            }
            let mut files = files_in(&drive.join(&p.path))?;
            files.retain(|path, _| saves::is_program_file(path) && !saves::is_shortcut(path));
            programs.push(ProgramFiles {
                folder: p.path,
                count: files.len() as u64,
                bytes: files.values().map(|m| m.size).sum(),
                newest: files.values().map(|m| m.modified).max().unwrap_or(0),
            });
        }
        Ok(programs)
    }

    pub(crate) fn copies_of(&self, id: BottleId) -> Result<Vec<String>> {
        let entries = if_there(safe_fs::list(&self.earlier(id)))?
            .unwrap_or_default()
            .into_iter();
        let copies = entries.filter(|(name, kind)| *kind == Kind::Folder && !name.starts_with('.'));
        Ok(copies.map(|(name, _)| name).collect())
    }
    fn about(&self, id: BottleId, copy: &str) -> Result<About> {
        if !is_plain_name(copy) {
            return Err(internal(format!("{copy:?} is no copy")));
        }
        files::read(&self.earlier(id).join(copy).join(ABOUT))
    }

    pub(crate) fn earlier(&self, id: BottleId) -> PathBuf {
        self.layout().bottle(id).join(EARLIER)
    }
    fn journal(&self, id: BottleId) -> PathBuf {
        self.layout().bottle(id).join(JOURNAL)
    }
    /// The files folder that was replaced, or the new one, when bringing a copy back was interrupted.
    pub(crate) fn interrupted_files(&self, id: BottleId) -> PathBuf {
        self.back(id).join(FILES)
    }
    fn back(&self, id: BottleId) -> PathBuf {
        self.layout().program_files(&format!("{BACK}{id}"))
    }
}

/// What somebody has written into the files folder while the new one was being made. `old` is the one that was replaced, or
/// gone already. In the folder `aside` of the two is what gave way to a person's own copy, and that one has won already.
fn bring_documents_along(old: &Path, new: &Path, aside: Option<&Path>) -> Result<()> {
    let goes_along = |path: &Path| !is_save_in_files(path) || aside.is_some_and(|aside| path.starts_with(aside));
    for (path, about) in files_in(old)?.iter().filter(|(path, _)| goes_along(path)) {
        let file = old.join(path);
        // It may be in use for a while already, after an interruption.
        if safe_fs::metadata(&new.join(path))?.is_some_and(|there| there.modified >= about.modified) {
            continue;
        }
        let has_given_way = match aside {
            Some(aside) => place_aside(&file, &new.join(aside), path)?.is_none(),
            None => false,
        };
        if !has_given_way {
            progress::copy(&file, new, path)?;
        }
    }
    Ok(())
}

/// All files below a folder. Fails when one of its folders cannot be read.
fn files_in(folder: &Path) -> Result<BTreeMap<PathBuf, Metadata>> {
    let mut files = BTreeMap::new();
    let unread = each_file(folder, &mut |path, about| {
        files.insert(path.to_owned(), about);
        Ok(())
    })?;
    require_all(&unread)?;
    Ok(files)
}

/// The files of a copy and their size, without the one that says so.
fn measure(copy: &Path) -> Result<(u64, u64)> {
    let mut files = files_in(copy)?;
    files.remove(Path::new(ABOUT));
    Ok((files.len() as u64, files.values().map(|m| m.size).sum()))
}

/// Would bringing back one be the same as bringing back the other? The files are only read when their names, sizes and dates are
/// the same, which does not say that they are: many games save the same number of bytes each time.
fn is_same(a: &Path, b: &Path) -> Result<bool> {
    for folder in [FILES, DRIVE] {
        let (a, b) = (a.join(folder), b.join(folder));
        let files = files_in(&a)?;
        if files != files_in(&b)? {
            return Ok(false);
        }
        for path in files.keys() {
            if !has_same_bytes(&a.join(path), &b.join(path))? {
                return Ok(false);
            }
        }
    }
    for name in HIVES {
        let read = |copy: &Path| if_there(safe_fs::read(&copy.join(name), progress::MOST_REGISTRY));
        let same = match (read(a)?, read(b)?) {
            (Some(a), Some(b)) => registry::have_same(&a, &b),
            (a, b) => a == b,
        };
        if !same {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Programs whose folder has files of another version now.
fn updated_since(b: &BottleFile, present: &[ProgramFiles], about: &About) -> Vec<ProgramId> {
    let is_updated = |p: &&ProgramEntry| {
        let Some(folder) = progress::folder_of(p) else {
            return false;
        };
        let of = |all: &[ProgramFiles]| all.iter().find(|p| p.folder == folder).cloned();
        of(&about.programs)
            .zip(of(present))
            .is_some_and(|(then, now)| then != now)
    };
    b.programs.iter().filter(is_updated).map(|p| p.id).collect()
}

/// `new` gets the place of `files`, and what was there the place of `new`. There may have been nothing.
fn change_places(new: &Path, files: &Path) -> Result<()> {
    match safe_fs::metadata(files)? {
        Some(_) => safe_fs::swap(new, files),
        None => safe_fs::rename(new, files),
    }
}

/// What the mark of a folder says. None also for what is no folder of ours.
fn mark_of(folder: &Path) -> Result<Option<Vec<u8>>> {
    if safe_fs::metadata(folder)?.is_none_or(|m| m.kind != Kind::Folder) {
        return Ok(None);
    }
    let mut value = [0; 64];
    match rustix::fs::fgetxattr(progress::open(folder)?, MARK, &mut value[..]) {
        Ok(length) => Ok(Some(value[..length].to_vec())),
        Err(Errno::NOATTR | Errno::NOTSUP) => Ok(None),
        Err(e) => Err(e).at("look at the mark of", folder),
    }
}
fn has_mark(folder: &Path, mark: &str) -> Result<bool> {
    Ok(mark_of(folder)?.is_some_and(|there| there == mark.as_bytes()))
}
fn has_any_mark(folder: &Path) -> Result<bool> {
    Ok(mark_of(folder)?.is_some())
}
fn give_mark(folder: &Path, mark: &str) -> Result<()> {
    rustix::fs::fsetxattr(progress::open(folder)?, MARK, mark.as_bytes(), XattrFlags::empty()).at("mark", folder)
}
/// One that stays says nothing any more: each has its own.
fn take_mark(folder: &Path) {
    let taken = progress::open(folder).and_then(|open| match rustix::fs::fremovexattr(open, MARK) {
        Err(Errno::NOATTR) => Ok(()),
        taken => taken.at("take the mark from", folder),
    });
    if let Err(e) = taken {
        tracing::info!("{e}");
    }
}

/// Both lost their marks, as on a way over another kind of disk. Nothing is deleted, and a person can see which one is right.
fn which_of_the_two(b: &BottleFile, files: &Path, old: &Path) -> OcError {
    let hint = format!(
        "Two folders may hold the present saves of “{}”: “{}” and “{}”. Move the wrong one to another place, then try again. Finder shows hidden folders after Command-Shift-Period.",
        b.name,
        files.display(),
        old.display()
    );
    bad_data(old, "nobody knows whether these are the present saves").with("hint", hint)
}

fn now_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Between two changes on the disk. In a test, everything can end here.
#[cfg(not(test))]
#[inline(always)]
fn step() -> Result<()> {
    Ok(())
}
#[cfg(test)]
use tests::step;

#[cfg(test)]
mod tests {
    use super::*;
    use oc_testkit::{
        TestHome,
        registry::{Registry, Value},
    };
    use std::{
        cell::Cell,
        fs,
        os::unix::fs::MetadataExt as _,
        panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    };

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Fault {
        /// Nothing of ours runs any more.
        Kill,
        DiskFull,
    }
    thread_local! {
        /// After how many steps, counted down.
        static PLAN: Cell<Option<(u32, Fault)>> = const { Cell::new(None) };
    }
    pub(super) fn step() -> Result<()> {
        match PLAN.take() {
            None => Ok(()),
            Some((1, Fault::Kill)) => resume_unwind(Box::new(())),
            Some((1, Fault::DiskFull)) => Err(OcError::new(Code::DiskFull, "simulated")),
            Some((left, fault)) => {
                PLAN.set(Some((left - 1, fault)));
                Ok(())
            }
        }
    }

    const PROGRAM: &str = "drive_c/Programs/Fx";
    const DATA: &str = "drive_c/users/user/AppData/Roaming/Fx";
    const KEY: &str = r"Software\Maker\Fx";
    const GAME: &str = r"Software\Microsoft\Microsoft Games\Fx";
    const ENGINES: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const MACHINES: &str = r"Software\Wow6432Node\Maker";

    type Saves = BTreeMap<String, String>;

    struct Bench {
        home: TestHome,
        store: Store,
        id: BottleId,
    }
    impl Bench {
        fn new() -> Self {
            let home = TestHome::new();
            home.with_template();
            let store = Store::new(home.layout.clone());
            let mut b = oc_testkit::bottle("Fx");
            b.programs = vec![oc_testkit::program("Fx", r"C:\Programs\Fx\Fx.exe")];
            store.save(&b).unwrap();
            home.tree(b.id, 1);
            store.link_user_folders(&b, 1).unwrap();
            let bench = Self { home, store, id: b.id };
            bench.write(&format!("{PROGRAM}/Fx.exe"), "MZ 1");
            let ready = now_seconds() - 1000;
            let receipt = Receipt {
                schema: 1,
                program: b.programs[0].id,
                installed: ready,
                ready,
                first_ready: ready,
                source_name: "Fx".into(),
                source_sha256: String::new(),
                family: None,
                silent: true,
                exit_code: None,
                tree: 1,
                engine: b.engine.clone(),
                uninstall_command: String::new(),
            };
            bench.store.save_receipt(b.id, &receipt).unwrap();
            bench
        }
        fn b(&self) -> BottleFile {
            self.store.load(self.id).unwrap()
        }
        fn tree(&self) -> PathBuf {
            self.home.layout.tree(self.id, self.b().live_tree)
        }
        fn files(&self) -> PathBuf {
            self.home.layout.program_files("Fx")
        }
        fn write(&self, path: &str, text: &str) {
            put(&self.tree().join(path), text);
        }
        fn document(&self, path: &str, text: &str) {
            put(&self.files().join(path), text);
        }
        fn set(&self, key: &str, value: &str) {
            let mut registry = Registry::load(&self.tree()).unwrap();
            let hive = match key == MACHINES {
                true => &mut registry.system,
                false => &mut registry.user,
            };
            hive.set(key, "x", Value::Text(value.into()));
            registry.save(&self.tree()).unwrap();
        }
        fn value(&self, key: &str) -> String {
            let registry = Registry::load(&self.tree()).unwrap();
            let hive = if key == MACHINES {
                registry.system
            } else {
                registry.user
            };
            match hive.get(key, "x") {
                Some(Value::Text(text)) => text.clone(),
                other => format!("{other:?}"),
            }
        }

        /// What somebody has reached, in all the places where that can be.
        fn play(&self, level: &str) {
            self.write(&format!("{DATA}/slot.sav"), level);
            self.write(&format!("{PROGRAM}/scores.dat"), level);
            self.write(&format!("{DATA}/only at {level}.dat"), level);
            self.document("Saved Games/Fx/world", level);
            self.document("Documents/My Games/Fx/profile", level);
            self.document(&format!("Saved Games/only at {level}"), level);
            for key in [KEY, GAME] {
                self.set(key, level);
            }
        }
        fn saves(&self) -> Saves {
            let (tree, files) = (self.tree(), self.files());
            let mut all = Saves::new();
            for (top, folder) in [(&tree, PROGRAM), (&tree, DATA), (&files, "")] {
                for path in files_in(&top.join(folder)).unwrap().into_keys() {
                    if folder == PROGRAM && saves::is_program_file(&path) || path.starts_with("Documents/Letters") {
                        continue;
                    }
                    let text = fs::read_to_string(top.join(folder).join(&path)).unwrap();
                    all.insert(format!("{folder}/{}", path.display()), text);
                }
            }
            all.extend([KEY, GAME].map(|key| (key.to_owned(), self.value(key))));
            all
        }

        /// As a move to a newer engine does it.
        fn moves(&self) {
            let b = self.b();
            self.store
                .keep_earlier_saves(&b, &b, EarlierKind::BeforeMacosUpdate)
                .unwrap();
            let (old, new) = (b.live_tree, self.store.next_tree(b.id).unwrap());
            self.store.clone_for_engine(b.id, old, new).unwrap();
            let go_on = &mut |b: &mut BottleFile| {
                b.go_on_with(new, old, now_seconds());
                Ok(())
            };
            self.store.update(b.id, go_on).unwrap();
            self.store.delete_tree(b.id, old).unwrap();
        }
        /// As an install does it. These programs come with it.
        fn installs(&self, programs: &[ProgramEntry]) {
            let b = self.b();
            let new = self.store.next_tree(b.id).unwrap();
            self.store.clone_tree((b.id, b.live_tree), (b.id, new)).unwrap();
            let installed = &mut |b: &mut BottleFile| {
                b.live_tree = new;
                b.programs.extend(programs.iter().cloned());
                Ok(())
            };
            self.store.update(b.id, installed).unwrap();
            self.store.delete_tree(b.id, b.live_tree).unwrap();
        }
        /// The next start of the app, before anything else, and what it does after that: it deletes trees that nobody names.
        fn starts(&self) {
            self.store.settle_earlier_saves(self.id).unwrap();
            let live = self.b().live_tree;
            for tree in self.store.trees(self.id).unwrap() {
                if tree != live {
                    self.store.delete_tree(self.id, tree).unwrap();
                }
            }
        }
        /// Killed when the files folder had its place already and the tree had not.
        fn half_back(&self) -> Bringing {
            self.half_way(|| self.back().map(drop))
        }
        fn half_way(&self, bring: impl Fn() -> Result<()>) -> Bringing {
            for steps in 1.. {
                PLAN.set(Some((steps, Fault::Kill)));
                let killed = catch_unwind(AssertUnwindSafe(&bring)).is_err();
                PLAN.take();
                assert!(killed, "too late");
                let note = if_there(files::read::<Bringing>(&self.store.journal(self.id))).unwrap();
                if let Some(note) = note.filter(|note| has_mark(&self.files(), &note.mark).unwrap()) {
                    return note;
                }
                self.starts();
            }
            unreachable!()
        }
        fn goes_live(&self, note: &Bringing) {
            let go_on = &mut |b: &mut BottleFile| {
                b.go_on_with(note.to, note.from, note.at);
                Ok(())
            };
            self.store.update(self.id, go_on).unwrap();
        }
        /// The folder with the saves that were just replaced.
        fn replaced(&self) -> PathBuf {
            self.store.back(self.id).join(FILES)
        }
        /// Moved with the first saves, and played on since. Returns those and the present ones.
        fn moved() -> (Self, Saves, Saves) {
            let bench = Self::new();
            bench.play("1");
            let first = bench.saves();
            bench.moves();
            assert_eq!(bench.saves(), first);
            bench.play("7");
            fs::remove_file(bench.tree().join(DATA).join("only at 1.dat")).unwrap();
            bench.document("Documents/Letters/a.txt", "today");
            let present = bench.saves();
            assert_ne!(first, present);
            (bench, first, present)
        }
        fn kinds(&self) -> Vec<EarlierKind> {
            let all = self.store.earlier_saves(&self.b()).unwrap();
            assert!(all.iter().all(|e| e.bytes > 0 && e.from + 100 > now_seconds()));
            all.into_iter().map(|e| e.kind).collect()
        }
        fn first(&self) -> String {
            let all = self.store.earlier_saves(&self.b()).unwrap();
            all.into_iter()
                .find(|e| e.kind != EarlierKind::BeforeBringingBack)
                .unwrap()
                .id
        }
        fn brought_back(&self) -> Vec<bool> {
            let all = self.store.earlier_saves(&self.b()).unwrap();
            all.into_iter().map(|e| e.brought_back).collect()
        }
        fn back(&self) -> Result<BottleFile> {
            self.store.bring_earlier_saves_back(self.id, &self.first())
        }
        /// Nothing is left of what was begun.
        fn assert_tidy(&self) {
            assert_eq!(self.store.trees(self.id).unwrap(), [self.b().live_tree]);
            for path in [self.store.journal(self.id), self.store.back(self.id)] {
                assert!(!path.exists(), "{}", path.display());
            }
            let copies = self.store.copies_of(self.id).unwrap();
            assert_eq!(copies.len(), self.kinds().len());
            assert!(!self.store.earlier(self.id).join(UNFINISHED).exists());
            let letter = fs::read_to_string(self.files().join("Documents/Letters/a.txt"));
            assert_eq!(letter.unwrap(), "today");
        }
    }

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn earlier_saves_come_back_and_the_present_ones_stay_as_a_copy() {
        let (bench, first, present) = Bench::moved();
        bench.set(ENGINES, "of the engine");
        assert_eq!(bench.kinds(), [EarlierKind::BeforeMacosUpdate]);
        assert_eq!(bench.brought_back(), [false]);
        bench.back().unwrap();
        assert_eq!(bench.saves(), first);
        assert_eq!(bench.brought_back(), [false, true]);
        assert_eq!(bench.value(ENGINES), "of the engine");
        assert_eq!(fs::read(bench.tree().join(PROGRAM).join("Fx.exe")).unwrap(), b"MZ 1");
        let kinds = [EarlierKind::BeforeBringingBack, EarlierKind::BeforeMacosUpdate];
        assert_eq!(bench.kinds(), kinds);
        bench.assert_tidy();
        // What came back is known as somebody's, whatever its date says.
        let goes = bench.store.what_goes(bench.id).unwrap();
        assert!(
            goes.saves
                .iter()
                .any(|s| s.path.ends_with("Programs/Fx") && s.bytes == 1),
            "{goes:?}"
        );

        // The way back. The ones from before the move are there already, so no third copy is made.
        let newest = bench.store.earlier_saves(&bench.b()).unwrap().remove(0).id;
        bench.store.bring_earlier_saves_back(bench.id, &newest).unwrap();
        assert_eq!(bench.saves(), present);
        assert_eq!(bench.kinds(), kinds);
        assert_eq!(bench.brought_back(), [true, false]);
        let live = bench.b().live_tree;
        // These are the present ones.
        bench.store.bring_earlier_saves_back(bench.id, &newest).unwrap();
        assert_eq!(bench.b().live_tree, live);
        bench.back().unwrap();
        assert_eq!(bench.saves(), first);
        bench.assert_tidy();
        // They go with the bottle.
        bench.store.delete(bench.id, true).unwrap();
        assert!(!bench.home.layout.bottle(bench.id).exists());
    }

    /// Killed or out of space at every step: all of the present saves or all of the earlier ones, never some of both.
    #[test]
    fn whatever_interrupts_it_leaves_one_or_the_other() {
        for fault in [Fault::Kill, Fault::DiskFull] {
            let mut seen = [false; 2];
            for steps in 1.. {
                let (bench, first, present) = Bench::moved();
                PLAN.set(Some((steps, fault)));
                let done = catch_unwind(AssertUnwindSafe(|| bench.back()));
                let was_hit = PLAN.take().is_none();
                let kinds = [EarlierKind::BeforeBringingBack, EarlierKind::BeforeMacosUpdate];
                if done.is_err() {
                    bench.starts();
                }
                let now = bench.saves();
                let is_back = now == first;
                assert!(is_back || now == present, "{fault:?} after {steps}: {now:?}");
                assert_eq!(bench.kinds(), if is_back { &kinds[..] } else { &kinds[1..] });
                assert_eq!(bench.brought_back().last(), Some(&is_back));
                if let Ok(done) = &done {
                    assert_eq!(done.is_ok(), is_back, "{fault:?} after {steps}: {done:?}");
                }
                bench.assert_tidy();
                bench.back().unwrap();
                assert_eq!(bench.saves(), first);
                seen[usize::from(is_back)] = true;
                if !was_hit {
                    break;
                }
            }
            assert_eq!(seen, [true; 2]);
        }
    }

    /// A copy in a folder of the person's own, brought back the same way. It has documents too, what gives way is set aside, and
    /// the tree before the last install gets it as well.
    #[test]
    fn whatever_interrupts_a_copy_of_ones_own_leaves_one_or_the_other() {
        const LETTER: &str = "Documents/Letters/a.txt";
        let begun = || {
            let bench = Bench::new();
            bench.play("1");
            bench.document(LETTER, "of the copy");
            let copy = bench.home.path().join("Copy");
            bench.store.save_copy(bench.id, &copy).unwrap();
            let b = bench.b();
            let new = bench.store.next_tree(b.id).unwrap();
            bench.store.clone_tree((b.id, b.live_tree), (b.id, new)).unwrap();
            let installed = &mut |b: &mut BottleFile| {
                (b.previous_tree, b.live_tree) = (Some(b.live_tree), new);
                Ok(())
            };
            bench.store.update(b.id, installed).unwrap();
            bench.play("7");
            bench.document(LETTER, "of today");
            bench.document("Documents/Letters/b.txt", "today");
            (bench, copy)
        };
        // Without what was set aside, which has a name of its own each time, and the copy's registry, which has times in it.
        let saves = |bench: &Bench| {
            let mut all = bench.saves();
            all.retain(|name, _| !name.starts_with("/Set Aside/") && name != "/Other Saved Data/user.reg");
            all.insert(LETTER.into(), fs::read_to_string(bench.files().join(LETTER)).unwrap());
            all
        };
        let aside = |bench: &Bench| {
            let folder = bench.files().join("Set Aside");
            let all = if_there(files_in(&folder)).unwrap().unwrap_or_default().into_keys();
            let texts = all.map(|path| fs::read_to_string(folder.join(path)).unwrap());
            // Of a registry the first line: the others have times in them.
            let first = |text: String| text.lines().next().unwrap_or_default().to_owned();
            texts.map(first).collect::<BTreeSet<_>>()
        };
        let (bench, copy) = begun();
        let present = saves(&bench);
        let back = bench.store.bring_copy_back(bench.id, &copy).unwrap();
        let first = saves(&bench);
        assert_eq!(
            (&first[LETTER][..], &first[&format!("{DATA}/slot.sav")][..]),
            ("of the copy", "1")
        );
        assert_eq!(first[KEY], "1");
        let given_way = aside(&bench);
        assert!(
            given_way.contains("of today") && given_way.contains("7"),
            "{given_way:?}"
        );
        assert!(back.set_aside.unwrap().starts_with(bench.files().join("Set Aside")));

        for fault in [Fault::Kill, Fault::DiskFull] {
            let mut seen = [false; 2];
            for steps in 1.. {
                let (bench, copy) = begun();
                PLAN.set(Some((steps, fault)));
                let done = catch_unwind(AssertUnwindSafe(|| bench.store.bring_copy_back(bench.id, &copy)));
                let was_hit = PLAN.take().is_none();
                if done.is_err() {
                    bench.store.settle_earlier_saves(bench.id).unwrap();
                }
                let now = saves(&bench);
                let is_back = now == first;
                assert!(is_back || now == present, "{fault:?} after {steps}: {now:?}");
                assert_eq!(aside(&bench), if is_back { given_way.clone() } else { BTreeSet::new() });
                if let Ok(done) = &done {
                    assert_eq!(done.is_ok(), is_back, "{fault:?} after {steps}: {done:?}");
                }
                assert_eq!(
                    fs::read_to_string(bench.files().join("Documents/Letters/b.txt")).unwrap(),
                    "today"
                );
                assert!(!bench.store.journal(bench.id).exists() && !bench.store.back(bench.id).exists());
                let b = bench.b();
                let previous = b.previous_tree.unwrap();
                // The next start deletes the other trees.
                if is_back && done.is_err() {
                    bench.store.take_progress_along(&b, previous).unwrap();
                    let save = bench.home.layout.tree(b.id, previous).join(DATA).join("slot.sav");
                    assert_eq!(fs::read_to_string(save).unwrap(), "1");
                }
                seen[usize::from(is_back)] = true;
                if !was_hit {
                    break;
                }
            }
            assert_eq!(seen, [true; 2]);
        }
    }

    /// Written while the new files folder was being made.
    #[test]
    fn a_letter_that_was_written_meanwhile_wins_over_a_copy_of_ones_own() {
        let bench = Bench::new();
        bench.document("Documents/a.txt", "of the copy");
        bench.document("Documents/b.txt", "of the copy");
        let copy = bench.home.path().join("Copy");
        bench.store.save_copy(bench.id, &copy).unwrap();
        for name in ["Documents/a.txt", "Documents/b.txt"] {
            let file = fs::File::options().write(true).open(copy.join(name)).unwrap();
            file.set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000))
                .unwrap();
            bench.document(name, "of today");
        }
        bench.half_way(|| bench.store.bring_copy_back(bench.id, &copy).map(drop));
        for name in ["Documents/b.txt", "Documents/c.txt"] {
            put(&bench.replaced().join(name), "of this moment");
        }
        bench.store.settle_earlier_saves(bench.id).unwrap();
        let text = |name: &str| fs::read_to_string(bench.files().join("Documents").join(name)).unwrap();
        assert_eq!(
            ["a.txt", "b.txt", "c.txt"].map(text),
            ["of the copy", "of this moment", "of this moment"]
        );
    }

    /// The same while the copy is made, before the move: it counts only when the bottle has moved.
    #[test]
    fn a_copy_without_a_move_goes_again() {
        for steps in 1.. {
            let bench = Bench::new();
            bench.play("1");
            let b = bench.b();
            PLAN.set(Some((steps, Fault::Kill)));
            let kind = EarlierKind::BeforeAppUpdate;
            let made = catch_unwind(AssertUnwindSafe(|| bench.store.keep_earlier_saves(&b, &b, kind)));
            assert_eq!(PLAN.take().is_none(), made.is_err());
            assert_eq!(bench.kinds(), []);
            bench.store.settle_earlier_saves(bench.id).unwrap();
            assert!(!bench.store.earlier(bench.id).exists());
            if made.is_ok() {
                break;
            }
        }
    }

    #[test]
    fn without_a_folder_for_files_there_is_one_again() {
        let (bench, first, _) = Bench::moved();
        fs::remove_dir_all(bench.files()).unwrap();
        bench.back().unwrap();
        assert_eq!(bench.saves(), first);
    }

    /// An update has brought other files of its own. Mixed with the ones from before, it would not start any more.
    #[test]
    fn a_program_that_is_another_version_keeps_what_belongs_to_it() {
        let (bench, ..) = Bench::moved();
        bench.write(&format!("{PROGRAM}/slot 1.sav"), "7");
        let updated = || bench.store.earlier_saves(&bench.b()).unwrap().remove(0).updated;
        assert_eq!(updated(), []);
        bench.write(&format!("{PROGRAM}/Fx.exe"), "MZ version 2");
        assert_eq!(updated(), [bench.b().programs[0].id]);
        bench.back().unwrap();
        let own = |name: &str| fs::read_to_string(bench.tree().join(PROGRAM).join(name)).ok();
        assert_eq!(own("scores.dat").unwrap(), "7");
        assert_eq!(own("Fx.exe").unwrap(), "MZ version 2");
        assert_eq!(own("slot 1.sav"), None);
        assert_eq!(bench.saves()[&format!("{DATA}/slot.sav")], "1");
    }

    #[test]
    fn what_installers_wrote_comes_back_only_to_the_same_installs() {
        for is_same_install in [true, false] {
            let bench = Bench::new();
            bench.play("1");
            bench.set(MACHINES, "1");
            bench.moves();
            bench.play("7");
            bench.set(MACHINES, "7");
            if !is_same_install {
                bench.installs(&[]);
            }
            bench.back().unwrap();
            assert_eq!(bench.value(KEY), "1");
            assert_eq!(bench.value(MACHINES), if is_same_install { "1" } else { "7" });
        }
    }

    #[test]
    fn what_cannot_be_copied_or_brought_back_is_said() {
        let (bench, _, present) = Bench::moved();
        let copy = bench.store.earlier(bench.id).join(bench.first());
        fs::write(copy.join(FILES).join("Saved Games/Fx/world"), "longer than before").unwrap();
        let e = bench.back().unwrap_err();
        assert_eq!(
            (e.code, &e.params["hint"][..]),
            (Code::BadData, "This copy is damaged.")
        );
        assert_eq!(bench.saves(), present);
        let unknown = bench.store.bring_earlier_saves_back(bench.id, "../x");
        assert_eq!(unknown.unwrap_err().code, Code::NotFound);

        // Nobody knows where it leads.
        let elsewhere = bench.home.path().join("elsewhere");
        fs::rename(bench.files(), &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, bench.files()).unwrap();
        let b = bench.b();
        let e = bench.store.keep_earlier_saves(&b, &b, EarlierKind::BeforeAppUpdate);
        assert!(e.unwrap_err().params["hint"].contains("replaced by a link"));
    }

    /// Some games save the same number of bytes each time, and some keep the date.
    #[test]
    fn saves_with_the_same_size_and_date_are_not_the_same() {
        for path in ["Saved Games/slot.sav", "Documents/My Games/Fx/profile"] {
            let bench = Bench::new();
            let write = |level: &str| {
                bench.document(path, level);
                let file = fs::File::options().write(true).open(bench.files().join(path)).unwrap();
                file.set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000))
                    .unwrap();
            };
            write("level 1");
            bench.moves();
            write("level 7");
            bench.back().unwrap();
            assert_eq!(fs::read_to_string(bench.files().join(path)).unwrap(), "level 1");
            let kinds = [EarlierKind::BeforeBringingBack, EarlierKind::BeforeMacosUpdate];
            assert_eq!(bench.kinds(), kinds);
        }
    }

    /// Its size says nothing about what a file is.
    #[test]
    fn a_large_save_is_never_lost() {
        let bench = Bench::new();
        let path = format!("{PROGRAM}/world.dat");
        let grows = |level: &str, size: u64| {
            bench.write(&path, level);
            let file = fs::File::options().write(true).open(bench.tree().join(&path)).unwrap();
            file.set_len(size).unwrap();
        };
        let is = |level: u8, size: u64| {
            let mut first = [0];
            let mut file = fs::File::open(bench.tree().join(&path)).unwrap();
            std::io::Read::read_exact(&mut file, &mut first).unwrap();
            assert_eq!((first[0], file.metadata().unwrap().len()), (level, size));
        };
        grows("1", 95_000_000);
        bench.moves();
        grows("7", 105_000_000);
        bench.back().unwrap();
        is(b'1', 95_000_000);
        let newest = bench.store.earlier_saves(&bench.b()).unwrap().remove(0).id;
        bench.store.bring_earlier_saves_back(bench.id, &newest).unwrap();
        is(b'7', 105_000_000);
    }

    /// The person has added a file since, in the place of one that was saved. It is no save, and it gives way all the same.
    #[test]
    fn whatever_gives_way_is_in_a_copy() {
        let (bench, ..) = Bench::moved();
        let there = fs::metadata(bench.tree().join(PROGRAM).join("scores.dat")).unwrap();
        let list = format!(
            "[[file]]\npath = \"Programs/Fx/scores.dat\"\nsize = 1\nmodified = {}\n",
            there.mtime()
        );
        put(
            &added::addition_folder(&bench.tree(), AdditionId::new()).join("files.toml"),
            &list,
        );
        let saved = bench.store.saved_inside(&bench.b()).unwrap();
        assert!(!saved.files.iter().any(|f| f.path.ends_with("scores.dat")), "premise");
        bench.back().unwrap();
        let newest = bench.store.earlier_saves(&bench.b()).unwrap().remove(0).id;
        let kept = bench
            .store
            .earlier(bench.id)
            .join(newest)
            .join("drive_c/Programs/Fx/scores.dat");
        assert_eq!(fs::read_to_string(kept).unwrap(), "7");
    }

    /// The folder was moved in Finder, or came from a backup or another Mac.
    #[test]
    fn it_goes_on_with_another_copy_of_the_folders() {
        let (bench, first, _) = Bench::moved();
        bench.half_back();
        for folder in [bench.files(), bench.replaced()] {
            let copy = folder.with_file_name("copy");
            let copied = std::process::Command::new("/bin/cp")
                .arg("-Rp")
                .args([&folder, &copy])
                .status();
            assert!(copied.unwrap().success());
            fs::remove_dir_all(&folder).unwrap();
            fs::rename(&copy, &folder).unwrap();
        }
        bench.store.settle_earlier_saves(bench.id).unwrap();
        assert_eq!(bench.saves(), first);
        bench.assert_tidy();
    }

    /// The marks got lost as well, on a disk that has none.
    #[test]
    fn nothing_goes_while_nobody_knows_which_saves_are_the_present_ones() {
        for is_live in [false, true] {
            let (bench, _, present) = Bench::moved();
            let note = bench.half_back();
            if is_live {
                bench.goes_live(&note);
            }
            let live = bench.b().live_tree;
            take_mark(&bench.files());
            for _ in 0..2 {
                let e = bench.store.settle_earlier_saves(bench.id).unwrap_err();
                assert!(e.params["hint"].contains("Two folders"), "{e:?}");
                assert_eq!(bench.store.trees(bench.id).unwrap().len(), 2);
                assert!(bench.files().exists() && bench.replaced().join("Saved Games/only at 7").exists());
            }
            // The person decides, and gets what is left.
            fs::rename(bench.files(), bench.home.path().join("wrong")).unwrap();
            bench.store.settle_earlier_saves(bench.id).unwrap();
            assert_eq!(bench.b().live_tree, live);
            assert_eq!(
                fs::read_to_string(bench.files().join("Saved Games/Fx/world")).unwrap(),
                "7"
            );
            if !is_live {
                assert_eq!(bench.saves(), present);
            }
            bench.assert_tidy();
        }
    }

    /// The support folder is from a backup that knows nothing of it.
    #[test]
    fn a_lost_note_costs_no_saves() {
        let (bench, ..) = Bench::moved();
        bench.half_back();
        fs::remove_file(bench.store.journal(bench.id)).unwrap();
        bench.store.settle_earlier_saves(bench.id).unwrap();
        let aside = fs::read_dir(bench.files().join("Set Aside")).unwrap();
        let aside: Vec<_> = aside.map(|e| e.unwrap().path()).collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(fs::read_to_string(aside[0].join("Saved Games/Fx/world")).unwrap(), "7");
        assert!(!bench.store.back(bench.id).exists());
        assert_eq!(
            fs::read_to_string(bench.files().join("Saved Games/Fx/world")).unwrap(),
            "1"
        );
    }

    /// With the files folders on another disk, a power failure can undo the change there and not the note in the bottle.
    #[test]
    fn a_change_that_the_power_took_back_is_made_again() {
        let (bench, first, _) = Bench::moved();
        let note = bench.half_back();
        safe_fs::swap(&bench.files(), &bench.replaced()).unwrap();
        bench.goes_live(&note);
        bench.store.settle_earlier_saves(bench.id).unwrap();
        assert_eq!(bench.saves(), first);
        bench.assert_tidy();
    }

    /// Nobody finished it before something was installed. That stays, with the saves that it was made with.
    #[test]
    fn what_went_live_meanwhile_stays() {
        let (bench, _, present) = Bench::moved();
        let note = bench.half_back();
        bench.installs(&[]);
        let live = bench.b().live_tree;
        assert!(live != note.from && live != note.to);
        bench.store.settle_earlier_saves(bench.id).unwrap();
        assert_eq!(bench.b().live_tree, live);
        assert_eq!(bench.saves(), present);
        bench.assert_tidy();
    }

    /// The same when the folder that was replaced is gone: the only one there is stays.
    #[test]
    fn the_only_folder_there_is_stays() {
        let (bench, first, _) = Bench::moved();
        bench.half_back();
        bench.installs(&[]);
        fs::remove_dir_all(bench.replaced()).unwrap();
        bench.store.settle_earlier_saves(bench.id).unwrap();
        for (name, level) in first.iter().filter(|(name, _)| name.starts_with('/')) {
            assert_eq!(bench.saves().get(name), Some(level), "{name}");
        }
        bench.assert_tidy();
    }

    #[test]
    fn a_program_that_came_later_keeps_what_it_has() {
        for by_a_launcher in [false, true] {
            let (bench, first, _) = Bench::moved();
            let mut quake = oc_testkit::program("Quake", r"C:\Program Files\Quake\Quake.exe");
            quake.shown = true;
            if !by_a_launcher {
                bench.installs(std::slice::from_ref(&quake));
            }
            let files = [
                "drive_c/Program Files/Quake/Quake.exe",
                "drive_c/Program Files/Quake/data.pak",
                "drive_c/Program Files/Quake/quake.ini",
                "drive_c/Program Files/Quake/saves/1.sav",
                "drive_c/users/user/AppData/Roaming/Id/quake.dat",
            ];
            let documents = ["Saved Games/Quake/1", "Documents/My Games/Quake/profile"];
            // Nobody can tell a launcher's games from those of the program itself, but for their own folder.
            let kept = if by_a_launcher {
                (&files[..4], &[][..])
            } else {
                (&files[..], &documents[..])
            };
            files.iter().for_each(|f| bench.write(f, "quake"));
            documents.iter().for_each(|d| bench.document(d, "quake"));
            bench.set(r"Software\Id\Quake", "quake");
            bench.back().unwrap();
            for file in kept.0 {
                assert_eq!(fs::read_to_string(bench.tree().join(file)).unwrap(), "quake", "{file}");
            }
            for file in kept.1 {
                assert_eq!(fs::read_to_string(bench.files().join(file)).unwrap(), "quake", "{file}");
            }
            if !by_a_launcher {
                assert_eq!(bench.value(r"Software\Id\Quake"), "quake");
                // Of its own copy it knows nothing, but it is in the one of the present saves.
                let of_it: Vec<_> = bench.store.earlier_saves(&bench.b()).unwrap();
                let of_it: Vec<_> = of_it.iter().map(|e| e.programs.contains(&quake.id)).collect();
                assert_eq!(of_it, [true, false]);
            }
            for (name, level) in &first {
                assert_eq!(bench.saves().get(name), Some(level), "{name}");
            }
        }
    }

    #[test]
    fn values_for_the_whole_mac_are_saves_when_no_installer_wrote_them() {
        let bench = Bench::new();
        let set = |at: u64| {
            bench.set(MACHINES, "1");
            let file = bench.tree().join(HIVES[1]);
            let text = fs::read_to_string(&file).unwrap();
            let is_its = |k: &&str| k.to_lowercase().starts_with("[software\\\\wow6432node\\\\maker]");
            let key = text.split("\n\n").find(is_its).unwrap();
            let contents = key
                .lines()
                .filter(|l| l.starts_with('"'))
                .collect::<Vec<_>>()
                .join("\n");
            let name = key.split(']').next().unwrap();
            fs::write(&file, text.replace(key, &format!("{name}] {at}\n{contents}"))).unwrap();
        };
        set(now_seconds() - 2000);
        bench.moves();
        assert_eq!(bench.kinds(), []);
        set(now_seconds());
        bench.moves();
        assert_eq!(bench.kinds(), [EarlierKind::BeforeMacosUpdate]);
    }

    /// The names that Windows has below `Microsoft` come from the engine's own registry.
    #[test]
    fn without_the_earlier_engine_the_next_one_tells_what_is_windows_own() {
        let bench = Bench::new();
        let template = |id: &EngineId| {
            let folder = bench.home.layout.template(id);
            let mut registry = Registry::load(&folder).unwrap();
            let key = r"Software\Microsoft\Internet Explorer";
            registry.user.set(key, "x", Value::Text("new".into()));
            registry.save(&folder).unwrap();
        };
        template(&bench.b().engine);
        let older = &mut |b: &mut BottleFile| {
            b.engine = EngineId("fake-0".into());
            Ok(())
        };
        bench.store.update(bench.id, older).unwrap();
        bench.play("1");
        bench.set(r"Software\Microsoft\Internet Explorer", "of Windows");
        bench.moves();
        let copy = bench.store.earlier(bench.id).join(bench.first());
        let text = fs::read_to_string(copy.join(HIVES[0])).unwrap();
        assert!(
            text.contains("Microsoft Games") && !text.contains("Internet Explorer"),
            "{text}"
        );
    }

    #[test]
    fn a_program_that_has_saved_nothing_needs_no_copy() {
        let bench = Bench::new();
        bench.moves();
        assert_eq!(bench.kinds(), []);
        assert!(!bench.store.earlier(bench.id).exists());
    }

    #[test]
    fn a_letter_that_was_written_meanwhile_stays() {
        let dir = tempfile::tempdir().unwrap();
        let [old, new] = ["old", "new"].map(|name| dir.path().join(name));
        let write = |folder: &Path, name: &str, text: &str, at: u64| {
            put(&folder.join(name), text);
            let file = fs::File::options().write(true).open(folder.join(name)).unwrap();
            file.set_modified(UNIX_EPOCH + Duration::from_secs(at)).unwrap();
        };
        let names = ["changed.txt", "same.txt", "used since.txt", "slot.sav"];
        for (name, now, then) in [
            (names[0], 20, 10),
            (names[1], 10, 10),
            (names[2], 10, 30),
            (names[3], 20, 10),
        ] {
            write(&old, name, "old folder", now);
            write(&new, name, "new folder", then);
        }
        write(&old, "written.txt", "old folder", 20);
        bring_documents_along(&old, &new, None).unwrap();
        let text = |name: &str| fs::read_to_string(new.join(name)).unwrap();
        assert_eq!(
            names.map(text),
            ["old folder", "new folder", "new folder", "new folder"]
        );
        assert_eq!(text("written.txt"), "old folder");
    }

    #[test]
    fn copies_stay_for_a_month_and_until_every_program_has_worked() {
        let bench = Bench::new();
        bench.play("1");
        let more = &mut |b: &mut BottleFile| {
            for (name, shown) in [("Editor", true), ("Hidden", false)] {
                let mut p = oc_testkit::program(name, r"C:\Programs\Fx\More.exe");
                p.shown = shown;
                b.programs.push(p);
            }
            Ok(())
        };
        bench.store.update(bench.id, more).unwrap();
        bench.moves();
        let programs: Vec<_> = bench.b().programs.iter().map(|p| p.id).collect();
        let start = now_seconds();
        let is_over = |day: u64| bench.store.drop_outlived_saves(bench.id, start + day * DAY).unwrap();
        let works = |at: usize, times: u32| {
            (0..times).for_each(|_| bench.store.count_good_start(bench.id, programs[at]).unwrap());
        };
        // Nothing is written when there is nothing to note.
        let keep = || fs::metadata(bench.store.earlier(bench.id).join(KEEP)).unwrap().ino();
        let first = keep();
        for hours in [0, 1, 23] {
            let now = start + hours * 60 * 60;
            assert!(!bench.store.drop_outlived_saves(bench.id, now).unwrap());
        }
        assert_eq!(keep(), first);
        works(0, 3);
        works(1, 2);
        // A clock that jumps by years tells of a week, and one that goes back of nothing.
        assert!(!is_over(4000));
        assert!(!is_over(0));
        for day in [7, 14, 21] {
            assert!(!is_over(day));
        }
        // Long enough, but one of them has not started three times.
        assert!(!is_over(28) && !is_over(29));
        works(1, 1);
        {
            let _in_use = bench.store.lock_shared(bench.id, Duration::ZERO).unwrap();
            assert!(!is_over(30));
        }
        assert!(is_over(30));
        assert!(!bench.store.earlier(bench.id).exists());
        assert_eq!(bench.kinds(), []);
        works(0, 1);
        assert!(!is_over(31));
        assert!(!bench.store.earlier(bench.id).exists());
    }

    #[test]
    fn it_begins_again_after_bringing_back_and_the_removed_do_not_count() {
        let (bench, ..) = Bench::moved();
        let program = bench.b().programs[0].id;
        let start = now_seconds();
        let is_over = |day: u64| bench.store.drop_outlived_saves(bench.id, start + day * DAY).unwrap();
        let wait = |from: u64| (from..from + 30).step_by(5).any(is_over);
        assert!(!wait(1));
        (0..2).for_each(|_| bench.store.count_good_start(bench.id, program).unwrap());
        bench.back().unwrap();
        bench.store.count_good_start(bench.id, program).unwrap();
        assert!(!wait(1) && !is_over(31));
        // What takes its place was never opened with the earlier engine.
        let replace = &mut |b: &mut BottleFile| {
            b.programs = vec![oc_testkit::program("Fx 2", r"C:\Programs\Fx\Fx.exe")];
            Ok(())
        };
        bench.store.update(bench.id, replace).unwrap();
        assert!(is_over(32));
    }

    #[test]
    fn the_copies_are_in_the_size_of_the_bottle() {
        let (bench, ..) = Bench::moved();
        let before = bench.store.own_size(bench.id).unwrap();
        // Nothing else has these any more.
        let big = "x".repeat(1_000_000);
        let copy = bench.store.earlier(bench.id).join(bench.first());
        fs::write(copy.join(DRIVE).join("big"), &big).unwrap();
        let more = bench.store.own_size(bench.id).unwrap() - before;
        assert_eq!(more, big.len() as u64);
    }
}
