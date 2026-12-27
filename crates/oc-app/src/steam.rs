//! Steam's games in the library. Steam's own files say which there are; we only follow.

use crate::{
    App, Core,
    background::Task,
    disk::folder_size,
    disk::save_picture,
    failure::{Logged, refused},
    jobs::Order,
    settings::NAME_LIMIT,
    sync::lock,
    views::{SteamOffer, SteamStep},
};
use oc_bottles::{
    SteamFolder, Store,
    safe_fs::{self, Kind},
};
use oc_install::steam_folder;
use oc_model::*;
use oc_steam::{Game, Library};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

const ICON_SIZE: u32 = 256;
/// Steam replaces its files and moves games. Only a game that is missing for longer than that takes has been deleted.
const GONE_AFTER: Duration = Duration::from_secs(4);

/// Games of the library that Steam's files no longer name, and since when.
pub(crate) type Missing = HashMap<u32, Instant>;

/// The number of a Steam game. None for a program of its own.
pub(crate) fn steam_app(p: &ProgramEntry) -> Option<u32> {
    match p.target {
        Target::SteamGame { app_id } => Some(app_id),
        Target::Windows { .. } => None,
    }
}

/// The folders of the Steam of this bottle with its games: that in use now, then those it had before the person chose another.
/// None when it is on drive C: then the one in that folder is another.
pub(crate) fn games_folders(store: &Store, l: &Layout, b: &BottleFile) -> Result<Vec<SteamFolder>> {
    match steam_folder(l, b) {
        Some(folder) => store.steam_folders(b.id, &folder),
        None => Ok(Vec::new()),
    }
}

/// What removing a folder of Steam frees, without what stays.
pub(crate) fn size_that_goes(folder: &SteamFolder) -> Result<u64> {
    if !folder.goes {
        return Ok(0);
    }
    let mut bytes = folder_size(&folder.path)?;
    for name in &folder.stays {
        // A file has no size as a folder.
        let path = folder.path.join(name);
        let there = safe_fs::metadata(&path)?;
        bytes = bytes.saturating_sub(match there.map(|m| (m.kind, m.size)) {
            Some((Kind::Folder, _)) => folder_size(&path)?,
            Some((_, size)) => size,
            None => 0,
        });
    }
    Ok(bytes)
}

/// The games in a folder of Steam.
pub(crate) fn games_in(folder: &SteamFolder) -> Vec<Game> {
    let read = || oc_steam::library(folder.path.parent()?, Some(&folder.path), None).logged("read Steam's files");
    read().map(|l| l.games).unwrap_or_default()
}

impl App {
    /// Adds Steam, from an installer the person has or from its own address. There is one Steam at most.
    pub fn add_steam(&self, local_installer: Option<&str>) -> Result<String> {
        if !self.core.jobs.adds_steam() {
            self.core.require_no_steam()?;
        }
        self.start(Order::Steam {
            local: local_installer.map(Into::into),
        })
    }

    /// Brings up Steam, with an app ID the page where it installs that game.
    pub fn open_steam(&self, app: Option<u32>) -> Result<()> {
        let _change = self.core.changes.begin()?;
        let missing = || OcError::new(Code::SteamNotInstalled, "no bottle has Steam");
        let b = self.core.installed_steam()?.ok_or_else(missing)?;
        match app {
            Some(app) => self.core.ask_steam(&b, format!("steam://install/{app}")),
            None => self.open_program(&steam_itself(&b)?.0.id.to_string()),
        }
    }
}

impl Core {
    /// The bottle Steam is in, as last read.
    pub fn steam_bottle(&self) -> Option<BottleFile> {
        self.known_bottles().into_iter().find(|b| b.kind == BottleKind::Steam)
    }
    /// The same, as it is on the disk now.
    pub fn installed_steam(&self) -> Result<Option<BottleFile>> {
        Ok(self.store.list()?.into_iter().find(|b| b.kind == BottleKind::Steam))
    }
    pub fn require_no_steam(&self) -> Result<()> {
        match self.installed_steam()? {
            Some(_) => Err(refused("Steam is in the library already.")),
            None => Ok(()),
        }
    }

    fn steam_files(&self, b: &BottleFile) -> Result<Library> {
        {
            let l = self.layout();
            oc_steam::library(
                &l.steam,
                steam_folder(&l, b).as_deref(),
                self.to_mac(b, r"C:\").as_deref(),
            )
        }
    }

    /// None when Steam's folder is not there, for example on a disk that is not connected.
    pub fn games(&self) -> Option<Vec<Game>> {
        self.steam_files(&self.steam_bottle()?)
            .logged("read Steam's files")
            .map(|l| l.games)
    }

    /// Takes new games into the library and lets go of those that Steam has deleted.
    pub fn look_for_games(&self) {
        // Two at once would add a game twice.
        let mut missing = lock(&self.steam);
        if let Some(steam) = self.steam_bottle() {
            self.follow_steam(steam.id, &mut missing)
                .logged("take over Steam's games");
        }
    }

    /// Whether another look has to decide if a game was deleted.
    pub fn misses_games(&self) -> bool {
        !lock(&self.steam).is_empty()
    }

    fn follow_steam(&self, id: BottleId, missing: &mut Missing) -> Result<()> {
        let b = self.store.load(id)?;
        if self.require_fitting(&b).is_err() {
            return Ok(());
        }
        let found = match self.steam_files(&b) {
            Err(e) if e.code == Code::SteamNotInstalled => {
                missing.clear();
                return Ok(());
            }
            found => found?,
        };
        let absent: Vec<_> = b
            .programs
            .iter()
            .filter_map(steam_app)
            .filter(|a| found.is_gone(*a))
            .collect();
        missing.retain(|a, _| absent.contains(a));
        for a in absent {
            missing.entry(a).or_insert_with(Instant::now);
        }
        let is_deleted = |a: u32| missing.get(&a).is_some_and(|since| since.elapsed() >= GONE_AFTER);
        let deleted = b.programs.iter().filter(|p| steam_app(p).is_some_and(is_deleted));
        let deleted: Vec<_> = deleted.map(|p| p.id).collect();
        let is_known = |g: &Game| b.programs.iter().any(|p| steam_app(p) == Some(g.app_id));
        let l = &self.layout();
        let mut new = Vec::new();
        for game in found.games.iter().filter(|g| g.installed && !is_known(g)) {
            let entry = entry(game);
            save_icon(l, id, entry.id, game).logged("save a game's icon");
            new.push(entry);
        }
        if deleted.is_empty() && new.is_empty() {
            return Ok(());
        }
        self.change(id, &mut |b| {
            b.programs.retain(|p| !deleted.contains(&p.id));
            b.programs.extend(new.iter().cloned());
            Ok(())
        })?;
        for p in deleted {
            oc_launchers::remove(l, p).logged("remove a game's Mac app");
            safe_fs::remove_tree(&l.logs(p)).logged("remove a game's logs");
        }
        self.look_for_launchers();
        // Makes the Mac apps of the new ones, which takes a while for many.
        self.background.add(Task::Repair(id));
        self.background.add(Task::Measure(id));
        Ok(())
    }

    /// A game runs while a program in its folder does, whoever started it.
    pub fn look_for_running_games(&self, b: &BottleFile) {
        let Some(session) = self.session(b).logged("look for running games") else {
            return;
        };
        let images: Vec<_> = session
            .into_iter()
            .flat_map(|s| s.processes)
            .filter(|p| !p.system)
            .filter_map(|process| self.to_mac(b, &process.image))
            .collect();
        let games = self.games().unwrap_or_default();
        let runs = |p: &&ProgramEntry| {
            let game = games.iter().find(|g| Some(g.app_id) == steam_app(p));
            game.is_some_and(|g| images.iter().any(|i| i.starts_with(&g.folder)))
        };
        let running = b.programs.iter().filter(runs).map(|p| p.id).collect();
        self.note(b.id, |n| n.games = running);
    }

    /// The way to a game through Steam, when the copy at hand belongs to it.
    pub fn steam_offer(&self, app: Option<u32>) -> Result<SteamOffer> {
        let steam = self.installed_steam()?;
        let is_it = |p: &&ProgramEntry| app.is_some() && steam_app(p) == app;
        let (step, explanation) = match &steam {
            None => (
                SteamStep::Add,
                "This game comes from Steam and usually needs it. Add Steam, sign in, and install the game there.",
            ),
            Some(b) => match b.programs.iter().find(is_it) {
                Some(p) => (
                    SteamStep::Open {
                        program: p.id.to_string(),
                    },
                    "This game is in your library already, from Steam.",
                ),
                None => (
                    SteamStep::Install { app },
                    "This game comes from Steam and usually needs it. Install it there instead.",
                ),
            },
        };
        Ok(SteamOffer {
            explanation: explanation.into(),
            step,
        })
    }

    /// Steam asks the person and deletes the game; then it leaves our library by itself.
    pub fn uninstall_game(self: &Arc<Self>, b: &BottleFile, app_id: u32) -> Result<()> {
        self.ask_steam(b, format!("steam://uninstall/{app_id}"))
    }

    /// Starts Steam with an address of its own. One that runs already takes it over.
    fn ask_steam(self: &Arc<Self>, b: &BottleFile, address: String) -> Result<()> {
        let (steam, path) = steam_itself(b)?;
        let command = [path].into_iter().chain(&steam.args).cloned().chain([address]);
        self.start_command(b.id, command.collect())
    }

    /// The most likely program of a game, for what its file says.
    pub fn program_of_game(&self, app_id: u32) -> Option<PeInfo> {
        program(&self.games()?.into_iter().find(|g| g.app_id == app_id)?)
    }
}

/// Steam in its bottle, and its path in Windows.
fn steam_itself(b: &BottleFile) -> Result<(&ProgramEntry, &String)> {
    let is_steam = |path: &str| {
        path.rsplit('\\')
            .next()
            .is_some_and(|n| n.eq_ignore_ascii_case("steam.exe"))
    };
    let found = b.programs.iter().find_map(|p| match &p.target {
        Target::Windows { path } if is_steam(path) => Some((p, path)),
        _ => None,
    });
    found.ok_or_else(|| OcError::new(Code::SteamNotInstalled, "no program is steam.exe"))
}

fn program(game: &Game) -> Option<PeInfo> {
    oc_steam::programs(game)
        .first()
        .and_then(|file| oc_inspect::whole_info(file).ok())
}

fn entry(game: &Game) -> ProgramEntry {
    ProgramEntry {
        id: ProgramId::new(),
        // It is also the name of a file, and Steam sets no limit.
        name: game.name.chars().take(NAME_LIMIT).collect(),
        target: Target::SteamGame { app_id: game.app_id },
        args: Vec::new(),
        work_dir: String::new(),
        arch: program(game).map_or(Arch::X64, |pe| pe.arch),
        class: ProgramClass::Game,
        shown: true,
        settings: ProgramSettings::default(),
        fixes: Vec::new(),
        fixed_by_itself: false,
        set_by_fix: None,
    }
}

fn save_icon(l: &Layout, b: BottleId, p: ProgramId, game: &Game) -> Result<()> {
    let Some(png) = oc_steam::icon_png(game, ICON_SIZE)? else {
        return Ok(());
    };
    save_picture(&l.icons(b).join(format!("{p}.png")), &png)
}
