//! A copy of what somebody has made with a program, in a folder of their own choice, and bringing it back.
//!
//! It looks like the files folder of a program: `Documents` and the others, and in `Other Saved Data` what lay on the Windows
//! drive, with the list of programs that says what belongs where. So a person can look into it, and it fits another version
//! of the program as well.

use crate::{
    added, disk,
    earlier::NewSaves,
    failure::{At, bad_data, if_there, internal},
    files,
    kept::{self, Added},
    progress::{self, LeftFiles, LeftOut, Place},
    registry::{self, Engines},
    removing::each_file,
    safe_fs::{self, Kind},
    steam::require_disk,
    store::{OTHER_SAVED_DATA, Store, USER_FOLDERS, first_free},
};
use oc_model::*;
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

/// In words, for whoever opens the folder.
const ABOUT: &str = "About These Saves.txt";
const REGISTRY: &str = "user.reg";

fn unfinished_copy(id: BottleId) -> String {
    format!(".saves-{id}")
}

/// A folder that `save_copy` has made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavesCopy {
    /// The program it is of.
    pub name: String,
    /// Seconds since 1970.
    pub made: u64,
    pub bytes: u64,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BroughtBack {
    pub files: u64,
    /// Where those are that were there and gave way.
    pub set_aside: Option<PathBuf>,
}

/// In the folder of a bottle: a copy that is being made, and nobody has finished if it is still there at the next start.
const COPYING: &str = "copying.toml";
#[derive(Serialize, Deserialize)]
struct Copying {
    folder: PathBuf,
}

impl Store {
    /// The same into a new folder in this one, named after `name`, and returns that. It is there completely or not at all.
    pub fn save_copy_in(&self, id: BottleId, folder: &Path, name: &str) -> Result<PathBuf> {
        self.remove_unfinished_copy(id)?;
        self.remove_abandoned_copies(folder);
        // Under a name that nobody takes for a finished one.
        let unfinished = folder.join(unfinished_copy(id));
        let note = self.layout().bottle(id).join(COPYING);
        let make = || {
            files::write(
                &note,
                &Copying {
                    folder: unfinished.clone(),
                },
            )?;
            self.save_copy(id, &unfinished)?;
            let free = first_free(name, |name| Ok(safe_fs::metadata(&folder.join(name))?.is_none()))?;
            let to = folder.join(free);
            safe_fs::rename(&unfinished, &to)?;
            Ok(to)
        };
        let made = make();
        if let Err(e) = self.remove_unfinished_copy(id) {
            tracing::warn!("the next start removes an unfinished copy: {e}");
        }
        made
    }

    /// Those of programs that were deleted since. Nobody else notes them.
    fn remove_abandoned_copies(&self, folder: &Path) {
        for (name, kind) in safe_fs::list(folder).unwrap_or_default() {
            let id = name.strip_prefix(".saves-").and_then(|id| id.parse::<BottleId>().ok());
            if let Some(id) = id
                && kind == Kind::Folder
                && !safe_fs::exists(&self.layout().bottle(id))
                && let Err(e) = safe_fs::remove_tree(&folder.join(name))
            {
                tracing::warn!("an unfinished copy stays: {e}");
            }
        }
    }

    /// Removes what is left of a copy that was interrupted. Fails when its disk is not there: then the next start tries again.
    pub fn remove_unfinished_copy(&self, id: BottleId) -> Result<()> {
        let note = self.layout().bottle(id).join(COPYING);
        let left = if_there(files::read::<Copying>(&note)).unwrap_or_else(|e| {
            tracing::warn!("nobody knows where a copy was made: {e}");
            None
        });
        if let Some(Copying { folder }) = left
            && folder.file_name().is_some_and(|n| n == unfinished_copy(id).as_str())
        {
            require_disk(&folder)?;
            safe_fs::remove_tree(&folder)?;
        }
        safe_fs::remove(&note)
    }

    /// Copies everything that somebody has made with the programs of a bottle into the new folder `to`. The caller has stopped
    /// them. Fails when a single file cannot be copied, and then `to` is not complete.
    pub fn save_copy(&self, id: BottleId, to: &Path) -> Result<()> {
        let b = self.load(id)?;
        let files = self.layout().program_files(&b.files_folder);
        if safe_fs::metadata(&files)?.is_some_and(|m| m.kind == Kind::Link) {
            // A program can put one there as well, so nobody knows what it leads to.
            let hint = format!(
                "The folder with the files of “{}” was replaced by a link, which is not followed. Copy those files yourself.",
                b.name
            );
            return Err(bad_data(&files, "a link").with("hint", hint));
        }
        let kept = to.join(OTHER_SAVED_DATA);
        let (mut all, mut size) = (Vec::new(), self.size_in_bottle(id)?);
        let unread = each_file(&files, &mut |path, about| {
            size += about.size;
            all.push(path.to_owned());
            Ok(())
        })?;
        require_all(&unread)?;
        safe_fs::create_dir_all(to)?;
        progress::require_space(&files, to, size)?;
        for path in all {
            progress::copy(&files.join(&path), to, &path)?;
        }
        let tree = self.layout().tree(id, b.live_tree);
        let (from, what) = (Place::tree(&tree), self.own(&b, 0)?);
        let failed = progress::carry(
            &from,
            &Place::kept(&kept),
            &what,
            &self.engines_names(&b.engine),
            &kept::new_aside(to)?,
        )?;
        if let Some(e) = failed {
            return Err(e);
        }
        let left_out = progress::saved(&from, &what)?.left_out;
        kept::write_list(&b, &kept)?;
        safe_fs::write_over(&to.join(ABOUT), about(&b.name, &left_out).as_bytes())?;
        // The original may go next.
        disk::flush(to).at("flush the disk of", to)
    }

    /// The copy that this folder is. None when it is something else.
    pub fn saves_copy(&self, folder: &Path) -> Result<Option<SavesCopy>> {
        let kept = folder.join(OTHER_SAVED_DATA);
        // At once, whatever somebody has dropped.
        if !safe_fs::exists(&kept.join(kept::LIST)) {
            return Ok(None);
        }
        let Some(name) = kept::read(&kept).name().map(str::to_owned) else {
            return Ok(None);
        };
        Ok(Some(SavesCopy {
            name,
            made: safe_fs::metadata(&kept.join(kept::LIST))?.map_or(0, |m| m.modified),
            bytes: safe_fs::folder_size(folder)?,
        }))
    }

    /// Is the copy of the program that this bottle is about?
    pub fn is_copy_of(&self, folder: &Path, b: &BottleFile) -> bool {
        let list = kept::read(&folder.join(OTHER_SAVED_DATA));
        let main = main_program(b);
        main.is_some_and(|p| {
            let file = kept::file_name(p);
            [&b.name, &p.name].iter().any(|n| list.is_of(n, Some(&file)))
        })
    }

    /// Puts what is in a copy to where the programs of this bottle look for it. The caller has stopped them and holds the lock.
    /// What the copy has wins: the person has chosen it. What was there and differs goes to `SET_ASIDE`. When it fails, nothing
    /// has changed, and what an interruption leaves is finished or undone by `settle_earlier_saves`. Can be done again.
    pub fn bring_copy_back(&self, id: BottleId, copy: &Path) -> Result<BroughtBack> {
        self.settle_earlier_saves(id)?;
        let b = self.load(id)?;
        let files = self.layout().program_files(&b.files_folder);
        let mut back = BroughtBack::default();
        let done = self.exchange(&b, None, |new| {
            let aside = kept::new_aside(&new.files)?;
            back = self.fill_with_copy(&b, copy, new, &aside)?;
            let aside = aside.strip_prefix(&new.files).map_err(|e| internal(e.to_string()))?;
            // Where it is once these files have their place.
            back.set_aside = back.set_aside.take().map(|_| files.join(aside));
            Ok(Some(aside.to_owned()))
        });
        self.end_exchange(&b, done)?;
        Ok(back)
    }

    fn fill_with_copy(&self, b: &BottleFile, copy: &Path, new: &NewSaves, aside: &Path) -> Result<BroughtBack> {
        let files = &new.files;
        let mut bringing = Bringing {
            engines: self.engines_names(&b.engine),
            aside: aside.to_owned(),
            done: BroughtBack::default(),
        };
        progress::require_space(copy, files, safe_fs::folder_size(copy)?)?;

        let mut own_files = Vec::new();
        let unread = each_file(copy, &mut |path, _| {
            if !path.starts_with(OTHER_SAVED_DATA) && path != Path::new(ABOUT) && !is_macos_own(copy, path) {
                own_files.push(path.to_owned());
            }
            Ok(())
        })?;
        require_all(&unread)?;
        for path in own_files {
            bringing.put(&copy.join(&path), files, &path)?;
        }

        let (theirs, from) = (copy.join(OTHER_SAVED_DATA), &new.copied);
        safe_fs::create_dir_all(from)?;
        for file in progress::everything_in(&theirs, Path::new(""))? {
            if !is_macos_own(&theirs, &file.path) {
                progress::copy(&theirs.join(&file.path), from, &file.path)?;
            }
        }
        progress::require_space(from, &new.tree, safe_fs::folder_size(from)?)?;

        // Kept as well, as after a removal: files that are older than the program are known as the person's by that.
        let kept = files.join(OTHER_SAVED_DATA);
        for path in saved_in(from)? {
            match in_the_files_folder(&path) {
                Some(place) => bringing.put(&from.join(&path), files, &place)?,
                None => {
                    // It may be nowhere else.
                    bringing.make_way(&from.join(&path), &kept, &path)?;
                    progress::copy(&from.join(&path), &kept, &path)?;
                }
            }
        }
        kept::add_list(&kept, from)?;
        bringing.registry(&from.join(REGISTRY), &kept.join(REGISTRY))?;

        let place = Place::tree(&new.tree);
        let mut placed = added::placed(&new.tree);
        for (path, to) in on_the_drive(b, from)? {
            bringing.put(&from.join(path), &place.drive, &to)?;
            placed.add(&to);
        }
        added::write_placed(&new.tree, &placed)?;
        bringing.registry(&from.join(REGISTRY), &place.registry)?;
        Ok(bringing.done)
    }

    /// Puts what `fill_with_copy` has left in `from` into the tree before the last install as well, or an undo would lose it.
    /// What gives way there is no loss.
    pub(crate) fn fill_previous(&self, b: &BottleFile, from: &Path) -> Result<()> {
        let Some(tree) = b.previous_tree else {
            return Ok(());
        };
        let place = Place::tree(&self.layout().tree(b.id, tree));
        for (path, to) in on_the_drive(b, from)? {
            let (file, there) = (from.join(path), place.drive.join(&to));
            let is_file = safe_fs::metadata(&there)?.is_some_and(|t| t.kind == Kind::File);
            if !is_file || !has_same_bytes(&file, &there)? {
                progress::copy(&file, &place.drive, &to)?;
            }
        }
        let engines = self.engines_names(&b.engine);
        if let Some((merged, _)) = merged_registry(&from.join(REGISTRY), &place.registry, &engines)? {
            safe_fs::write_over(&place.registry, &merged)?;
        }
        Ok(())
    }
}

/// The files of `Other Saved Data` that a program has saved.
fn saved_in(from: &Path) -> Result<Vec<PathBuf>> {
    let is_ours = |path: &Path| [REGISTRY, kept::LIST].iter().any(|n| path == Path::new(n));
    let files = progress::everything_in(from, Path::new(""))?
        .into_iter()
        .map(|f| f.path);
    Ok(files.filter(|path| !is_ours(path)).collect())
}

/// Those of them that go to the drive, and where: what lay beside a program goes to the folder that it has in this bottle.
fn on_the_drive(b: &BottleFile, from: &Path) -> Result<Vec<(PathBuf, PathBuf)>> {
    let beside = kept::beside(from)?;
    let is_beside = |path: &Path| beside.iter().any(|folder| path.starts_with(&folder.path));
    let mut places: Vec<_> = saved_in(from)?
        .into_iter()
        .filter(|path| in_the_files_folder(path).is_none() && !is_beside(path))
        .map(|path| (path.clone(), path))
        .collect();
    for p in &b.programs {
        let main = main_program(b).is_some_and(|main| main.id == p.id);
        let Some(folder) = progress::folder_of(p) else { continue };
        let files = kept::kept_beside(from, &Added { program: p, main })?.into_iter();
        places.extend(files.map(|(below, file)| (file.path, folder.join(below))));
    }
    Ok(places)
}

/// With what is there already, when the two differ. None when there is nothing to write.
fn merged_registry(from: &Path, to: &Path, engines: &Engines) -> Result<Option<(Vec<u8>, bool)>> {
    let read = |path: &Path| if_there(safe_fs::read(path, progress::MOST_REGISTRY));
    let (Some(theirs), ours) = (read(from)?, read(to)?) else {
        return Ok(None);
    };
    let merged = registry::merged(&theirs, ours.as_deref(), 0, true, engines);
    Ok(merged.map(|merged| (merged, ours.is_some())))
}

/// Where a file goes that gives way: beside another one that did before, for example from the Windows drive and from what an
/// earlier copy has left. None when it is there already.
pub(crate) fn place_aside(file: &Path, aside: &Path, path: &Path) -> Result<Option<PathBuf>> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    for name in safe_fs::numbered(name) {
        let path = path.with_file_name(name);
        let there = aside.join(&path);
        if safe_fs::metadata(&there)?.is_none() {
            return Ok(Some(path));
        }
        if has_same_bytes(file, &there)? {
            return Ok(None);
        }
    }
    Err(internal(format!("no free name for {}", path.display())))
}

/// Nothing is left out without a word.
pub(crate) fn require_all(unread: &[PathBuf]) -> Result<()> {
    let Some(folder) = unread.first() else {
        return Ok(());
    };
    let hint = format!("The folder “{}” cannot be read.", folder.display());
    let e = OcError::new(Code::Internal, format!("{} cannot be read", folder.display()));
    Err(e.with("hint", hint).with("path", folder.to_string_lossy()))
}

/// The program that a bottle is about.
fn main_program(b: &BottleFile) -> Option<&ProgramEntry> {
    b.programs.iter().find(|p| p.shown).or(b.programs.first())
}

struct Bringing {
    engines: Engines,
    aside: PathBuf,
    done: BroughtBack,
}
impl Bringing {
    fn put(&mut self, from: &Path, top: &Path, path: &Path) -> Result<()> {
        let to = top.join(path);
        match safe_fs::metadata(&to)?.map(|there| there.kind) {
            Some(Kind::File) if has_same_bytes(from, &to)? => return Ok(()),
            Some(Kind::Folder) => {
                return Err(internal(format!("a folder has the place of {}", to.display())));
            }
            _ => self.make_way(from, top, path)?,
        }
        progress::copy(from, top, path)?;
        self.done.files += 1;
        Ok(())
    }

    /// Sets aside what lies at `path` below `top`, unless it is the same as `from`.
    fn make_way(&mut self, from: &Path, top: &Path, path: &Path) -> Result<()> {
        let there = top.join(path);
        let is_file = safe_fs::metadata(&there)?.is_some_and(|t| t.kind == Kind::File);
        if is_file && !has_same_bytes(from, &there)? {
            self.set_aside(&there, path)?;
        }
        Ok(())
    }

    fn set_aside(&mut self, file: &Path, path: &Path) -> Result<()> {
        if let Some(path) = place_aside(file, &self.aside, path)? {
            progress::copy(file, &self.aside, &path)?;
        }
        self.done.set_aside.get_or_insert_with(|| self.aside.clone());
        Ok(())
    }

    fn registry(&mut self, from: &Path, to: &Path) -> Result<()> {
        if let Some((merged, was_there)) = merged_registry(from, to, &self.engines)? {
            if was_there {
                self.set_aside(to, Path::new(REGISTRY))?;
            }
            safe_fs::write_over(to, &merged)?;
        }
        Ok(())
    }
}

/// These folders of the Windows user are links to the files folder. Those of all users, in `Public`, are not.
fn in_the_files_folder(path: &Path) -> Option<PathBuf> {
    let parts: Vec<&str> = path.iter().filter_map(|n| n.to_str()).collect();
    let [users, user, folder, _, ..] = parts[..] else {
        return None;
    };
    let name = USER_FOLDERS.iter().find(|n| folder.eq_ignore_ascii_case(n))?;
    let rest: PathBuf = parts[3..].iter().collect();
    let is_its = users.eq_ignore_ascii_case("users") && user.eq_ignore_ascii_case("user");
    is_its.then(|| Path::new(name).join(rest))
}

/// On disks of other systems macOS writes what it notes about `name` into a file of its own, `._name`.
fn is_macos_own(top: &Path, path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str());
    let about = name.and_then(|n| n.strip_prefix("._"));
    about.is_some_and(|n| safe_fs::exists(&top.join(path).with_file_name(n)))
}

pub(crate) fn has_same_bytes(a: &Path, b: &Path) -> Result<bool> {
    let (one, other) = (safe_fs::metadata(a)?, safe_fs::metadata(b)?);
    if one.map(|m| m.size) != other.map(|m| m.size) {
        return Ok(false);
    }
    let read = |path: &Path| Ok::<_, OcError>(std::io::BufReader::with_capacity(1 << 20, safe_fs::open_read(path)?));
    let (mut one, mut other) = (read(a)?, read(b)?);
    let (mut left, mut right) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    loop {
        let n = one.read(&mut left).at("read", a)?;
        if n == 0 {
            return Ok(true);
        }
        if other.read_exact(&mut right[..n]).is_err() || left[..n] != right[..n] {
            return Ok(false);
        }
    }
}

fn about(program: &str, left_out: &LeftOut) -> String {
    let app = brand::NAME;
    let mut text = format!(
        "Saved games, settings and documents of “{program}”, copied by {app}.

Documents, Downloads, Saved Games and the like: files in these folders of the program.
Other Saved Data: what the program has kept on its Windows drive, in the same folders as there.
Other Saved Data/user.reg: its settings in the Windows registry.
Other Saved Data/programs.toml: tells {app} which program all of this is of.

To bring it back, add the program to {app} again and choose this folder there.
"
    );
    if !left_out.is_empty() {
        text += "
Not copied, because it is made again when it is missing or belongs to a program or to Windows:

";
        for (folder, LeftFiles { count, bytes, .. }) in left_out {
            let files = if *count == 1 { "file" } else { "files" };
            text += &format!("{}: {count} {files}, {bytes} bytes\n", folder.display());
        }
    }
    text
}
