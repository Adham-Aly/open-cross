//! What a program has saved: where it is, what goes when the program is deleted, and copies of it in a folder of the person's
//! choice.

use crate::{
    App, Core,
    background::Task,
    disk::{files_size, folder_size},
    failure::refused,
    steam::{games_folders, games_in, size_that_goes, steam_app},
    views::path_text,
};
use oc_bottles::{Holds, SavePlace, SteamFolder, safe_fs};
use oc_model::*;
use serde::Serialize;
use std::path::Path;

/// What deleting a program is about: all of this goes, for good.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RemoveOffer {
    pub name: String,
    /// Other programs that go with it, without Steam's games.
    pub programs: Vec<String>,
    /// Deleting ends what runs.
    pub running: bool,
    /// Where saved games and settings are.
    pub saves: Vec<PlaceView>,
    pub saves_bytes: u64,
    /// Files of the person's in the program's folder, besides those.
    pub documents: Option<DocumentsOffer>,
    /// Steam's.
    pub games: Option<GamesOffer>,
    /// What `save_copy` would not take because it looks like parts of a program. What is certain to be temporary, made again
    /// or Windows' own is not named here, only in the copy.
    pub left_out: Option<LeftOutOffer>,
    /// Folders that could not be looked into. There may be more than all of this says.
    pub unread: Vec<String>,
    /// The program itself, with Windows' files and what is kept for an undo.
    pub program_bytes: u64,
    /// All of it.
    pub total_bytes: u64,
    /// What `save_copy` would copy. Nothing of Steam's folder.
    pub copy_bytes: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DocumentsOffer {
    pub count: u64,
    pub bytes: u64,
    /// The folder that all of them are in.
    pub path: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LeftOutOffer {
    pub count: u64,
    pub bytes: u64,
    /// The folders it is in, by their own names.
    pub names: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GamesOffer {
    /// The one in use now.
    pub path: String,
    /// Of all folders, with Steam itself.
    pub bytes: u64,
    pub names: Vec<String>,
    /// Steam keeps saved games there, and not all of them are in its cloud.
    pub has_saves: bool,
    /// All of them, also those from before the person chose another.
    pub folders: Vec<GamesFolder>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GamesFolder {
    pub path: String,
    pub bytes: u64,
    /// Names in it that are not Steam's. They stay.
    pub stays: Vec<String>,
    /// Its disk is not connected. The folder stays.
    pub away: bool,
}

/// A copy of what somebody has made with a program, as `save_copy` makes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SavesCopy {
    pub path: String,
    /// The program it is of.
    pub name: String,
    /// Seconds since 1970.
    pub made: u64,
    pub bytes: u64,
    /// Programs of the library it fits, by their IDs.
    pub programs: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SavesBack {
    pub files: u64,
    /// The folder with what was there and gave way.
    pub set_aside: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlaceKind {
    /// Documents, downloads and saved games.
    Files,
    /// What it saves for itself, as most programs do.
    AppData,
    /// The program itself. Old ones save there too.
    OwnFolder,
    AllUsers,
    /// `path` is a key: the registry editor shows it.
    Registry,
    SteamGames,
    Elsewhere,
}
/// Where a program is, or has saved something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlaceView {
    pub kind: PlaceKind,
    /// The last part of the path.
    pub title: String,
    pub path: String,
    pub bytes: u64,
}

impl App {
    /// Measures now, which takes a moment, and longer for Steam's games.
    pub fn before_remove(&self, program: &str) -> Result<RemoveOffer> {
        self.core.with_any(program, |b, p| self.core.before_remove(b, p))
    }

    /// Measures now, as `before_remove` does. The program itself is always there, and the files folder; the others only when
    /// it has written something there.
    pub fn places(&self, program: &str) -> Result<Vec<PlaceView>> {
        self.core.with_any(program, |b, _| self.core.places(b))
    }

    /// Copies everything that somebody has made with the programs of the bottle into a new folder in this one, and returns
    /// that. It is there completely or not at all. `bottle-busy` while one of them runs.
    pub fn save_copy(&self, program: &str, folder: &str) -> Result<String> {
        let core = &self.core;
        core.with_any(program, |b, _| {
            let folder = safe_fs::real_path(Path::new(folder));
            core.not_ours(
                &folder,
                "Choose a folder outside of it: what is in there may be deleted with the program.",
            )?;
            core.not_in_use(b)?;
            if oc_recover::is_from_newer(b) {
                // Stopping it would write to it.
                let _lock = core.hold(b.id)?;
                return core.save_copy(b, &folder);
            }
            core.alone(b, |b| core.save_copy(b, &folder))
        })
    }

    /// The copy that this folder is. None when it is something else.
    pub fn saves_copy(&self, folder: &str) -> Result<Option<SavesCopy>> {
        let store = &self.core.store;
        let folder = safe_fs::real_path(Path::new(folder));
        let Some(copy) = store.saves_copy(&folder)? else {
            return Ok(None);
        };
        let fitting = store.list()?.into_iter().filter(|b| store.is_copy_of(&folder, b));
        let shown = |b: BottleFile| b.programs.iter().find(|p| p.shown).map(|p| p.id.to_string());
        Ok(Some(SavesCopy {
            path: path_text(&folder),
            name: copy.name,
            made: copy.made,
            bytes: copy.bytes,
            programs: fitting.filter_map(shown).collect(),
        }))
    }

    /// Puts what is in a copy to where the program looks for it. The copy wins; what was there and differs is set aside. When it
    /// fails, nothing has changed, and what an interruption leaves is finished or undone before the program is used again.
    /// `bottle-busy` while a program of the bottle runs.
    pub fn bring_saves_back(&self, program: &str, copy: &str) -> Result<SavesBack> {
        let core = &self.core;
        core.with(program, |b, _| {
            let copy = safe_fs::real_path(Path::new(copy));
            core.not_ours(&copy, "Choose a copy that is somewhere else.")?;
            if core.store.saves_copy(&copy)?.is_none() {
                return Err(refused(&format!(
                    "“{}” is not a copy of saved games that {} has made.",
                    path_text(&copy),
                    brand::NAME
                )));
            }
            core.not_in_use(b)?;
            let back = core.alone(b, |b| core.store.bring_copy_back(b.id, &copy))?;
            core.reread(b.id);
            core.background.add(Task::Measure(b.id));
            Ok(SavesBack {
                files: back.files,
                set_aside: back.set_aside.as_deref().map(path_text),
            })
        })
    }
}

impl App {
    /// Makes one of `ProgramView::earlier_saves` the present saves of the program and of what shares its bottle, and keeps those
    /// it had as another. Its documents stay as they are. Stops the program first. When it fails, nothing has changed.
    pub fn bring_earlier_saves_back(&self, program: &str, id: &str) -> Result<()> {
        let core = &self.core;
        core.with(program, |b, _| {
            core.alone(b, |b| core.store.bring_earlier_saves_back(b.id, id))?;
            core.reread(b.id);
            core.background.add(Task::Measure(b.id));
            Ok(())
        })
    }
}

impl Core {
    fn before_remove(&self, b: &BottleFile, p: &ProgramEntry) -> Result<RemoveOffer> {
        let l = &self.layout();
        let goes = self.store.what_goes(b.id)?;
        let (steam, closed): (Vec<_>, Vec<_>) = games_folders(&self.store, l, b)?.into_iter().partition(|f| !f.unread);
        let games = self.games_offer(&steam)?;
        let unread = goes.unread.iter().chain(closed.iter().map(|f| &f.path));
        let others = b.programs.iter().filter(|o| o.id != p.id && steam_app(o).is_none());
        let saves: Vec<_> = goes.saves.into_iter().map(PlaceView::from).collect();
        let saves_bytes = saves.iter().map(|s| s.bytes).sum::<u64>();
        let copy_bytes = files_size(&l.program_files(&b.files_folder))? + self.store.size_in_bottle(b.id)?;
        let left_out = goes
            .left_out
            .iter()
            .filter(|l| !l.remade)
            .fold(LeftOutOffer::default(), |mut all, l| {
                all.count += l.count;
                all.bytes += l.bytes;
                let name = l
                    .path
                    .file_name()
                    .map_or(String::new(), |n| n.to_string_lossy().into_owned());
                if !all.names.contains(&name) {
                    all.names.push(name);
                }
                all
            });
        let games_bytes = games.as_ref().map_or(0, |g| g.bytes);
        Ok(RemoveOffer {
            name: p.name.clone(),
            programs: others.map(|o| o.name.clone()).collect(),
            running: self.is_in_use(b),
            total_bytes: saves_bytes + goes.documents.bytes + goes.program + games_bytes,
            saves,
            saves_bytes,
            documents: (goes.documents.count > 0).then(|| DocumentsOffer {
                count: goes.documents.count,
                bytes: goes.documents.bytes,
                path: path_text(&goes.documents.path),
            }),
            games,
            left_out: (left_out.count > 0).then_some(left_out),
            unread: unread.map(|f| path_text(f)).collect(),
            program_bytes: goes.program,
            copy_bytes,
        })
    }

    fn games_offer(&self, folders: &[SteamFolder]) -> Result<Option<GamesOffer>> {
        let Some(first) = folders.first() else {
            return Ok(None);
        };
        let mut offer = GamesOffer {
            path: path_text(&first.path),
            bytes: 0,
            names: Vec::new(),
            has_saves: false,
            folders: Vec::new(),
        };
        for folder in folders {
            let bytes = size_that_goes(folder)?;
            if folder.goes {
                for game in games_in(folder) {
                    if !offer.names.contains(&game.name) {
                        offer.names.push(game.name);
                    }
                }
                let users = safe_fs::list(&folder.path.join("userdata"));
                offer.has_saves |= users.is_ok_and(|users| !users.is_empty());
            }
            offer.bytes += bytes;
            offer.folders.push(GamesFolder {
                path: path_text(&folder.path),
                bytes,
                stays: folder.stays.clone(),
                away: folder.away,
            });
        }
        Ok(Some(offer))
    }

    fn save_copy(&self, b: &BottleFile, folder: &Path) -> Result<String> {
        let name = format!("{} Saves", safe_name(&b.name));
        Ok(path_text(&self.store.save_copy_in(b.id, folder, &name)?))
    }

    /// Refuses a folder that is among what we delete.
    fn not_ours(&self, folder: &Path, what_then: &str) -> Result<()> {
        let l = &self.layout();
        let ours = [&l.support, &l.files, &l.launchers, &l.steam];
        match ours.into_iter().any(|o| folder.starts_with(safe_fs::real_path(o))) {
            true => Err(refused(&format!(
                "“{}” is among {}’s own folders. {what_then}",
                path_text(folder),
                brand::NAME
            ))),
            false => Ok(()),
        }
    }

    fn not_in_use(&self, b: &BottleFile) -> Result<()> {
        if self.is_in_use(b) {
            return Err(OcError::new(Code::BottleBusy, "a program of the bottle runs"));
        }
        Ok(())
    }

    fn places(&self, b: &BottleFile) -> Result<Vec<PlaceView>> {
        let l = &self.layout();
        let files = l.program_files(&b.files_folder);
        let mut places = vec![PlaceView::new(PlaceKind::Files, &files, files_size(&files)?)];
        places.extend(self.store.save_places(b.id)?.into_iter().map(PlaceView::from));
        for games in games_folders(&self.store, l, b)?.into_iter().filter(|g| g.goes) {
            places.push(PlaceView::new(
                PlaceKind::SteamGames,
                &games.path,
                folder_size(&games.path)?,
            ));
        }
        Ok(places)
    }
}

impl PlaceView {
    fn new(kind: PlaceKind, path: &Path, bytes: u64) -> Self {
        let path = path_text(path);
        let separator = if kind == PlaceKind::Registry { '\\' } else { '/' };
        Self {
            kind,
            title: path.rsplit(separator).next().unwrap_or_default().to_owned(),
            path,
            bytes,
        }
    }
}
impl From<SavePlace> for PlaceView {
    fn from(place: SavePlace) -> Self {
        let kind = match place.holds {
            Holds::Files => PlaceKind::Files,
            Holds::OwnFolder => PlaceKind::OwnFolder,
            Holds::AppData => PlaceKind::AppData,
            Holds::AllUsers => PlaceKind::AllUsers,
            Holds::Registry => PlaceKind::Registry,
            Holds::Elsewhere => PlaceKind::Elsewhere,
        };
        Self::new(kind, &place.path, place.bytes)
    }
}
