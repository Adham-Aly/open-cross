//! What a removal of everything is about, by name: what goes, what goes with the person's files, and what stays.

use super::{Removal, is_standard, unfinished_of};
use crate::{
    disk::{files_size, folder_size},
    failure::{Logged, refused},
    outside::size_of,
    steam::{games_folders, size_that_goes},
    views::{RemovalItem, RemovalKind, RemovalView, path_text},
};
use oc_bottles::{SteamFolder, Store, if_there, safe_fs};
use oc_model::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// Finder leaves these in folders it has shown.
pub(super) const BY_FINDER: [&str; 2] = [".DS_Store", ".localized"];

impl RemovalItem {
    fn new(kind: RemovalKind) -> Self {
        Self {
            kind,
            names: Vec::new(),
            path: None,
            count: 0,
            bytes: None,
            with_older_saves: false,
        }
    }
    fn at(self, path: &Path) -> Self {
        Self {
            path: Some(path_text(path)),
            ..self
        }
    }
    fn of(self, names: Vec<String>) -> Self {
        Self {
            count: number(names.len()),
            names,
            ..self
        }
    }
    fn many(self, count: usize) -> Self {
        Self {
            count: number(count),
            ..self
        }
    }
    fn size(self, bytes: u64) -> Self {
        Self {
            bytes: Some(bytes),
            ..self
        }
    }
    /// Would somebody who has seen `shown` be surprised that this goes?
    fn is_new_to(&self, shown: &[Self]) -> bool {
        // macOS writes a report whenever it likes, and people know that there are some.
        let counts = !matches!(self.kind, RemovalKind::CrashReports | RemovalKind::Caches);
        !shown
            .iter()
            .any(|s| s.kind == self.kind && s.path == self.path && (!counts || s.count >= self.count))
    }
}

impl RemovalView {
    /// Is there anything that would go now, and that is not in `shown`? Those are the items of an earlier view.
    pub(super) fn has_more_than(&self, shown: &[RemovalItem], files_too: bool) -> bool {
        let files = self.with_files.iter().filter(|_| files_too);
        self.goes.iter().chain(files).any(|item| item.is_new_to(shown))
    }
}

impl Removal<'_> {
    /// Measures everything. `programs_run`: some of ours do, and will be ended.
    pub(super) fn list(&self, store: &Store, programs_run: bool) -> Result<RemovalView> {
        use RemovalKind::*;
        let l = self.l;
        let (mut goes, mut with_files) = (Vec::new(), Vec::new());
        // What stays inside of the bottles is copied out of them, so it counts as files.
        let (mut in_files, mut named) = (0, 0);
        let mut older = RemovalItem::new(OlderSaves).size(0);
        let mut not_kept = Vec::new();
        for id in store.ids()? {
            let inside = store
                .size_in_bottle(id)
                .logged("measure what programs have saved")
                .unwrap_or(0);
            let (copies, copies_bytes) = store
                .earlier_size(id)
                .logged("measure earlier saves")
                .unwrap_or_default();
            in_files += inside;
            let (names, program, files) = match store.load(id) {
                // It is being removed already.
                Err(e) if e.code == Code::NotFound => continue,
                Err(_) => {
                    let all = folder_size(&l.bottle(id))
                        .logged("measure a damaged program")
                        .unwrap_or(0);
                    in_files += copies_bytes;
                    (
                        self.names_of_damaged(id),
                        all.saturating_sub(inside + copies_bytes),
                        None,
                    )
                }
                Ok(b) => {
                    older.count += number(copies);
                    older.bytes = older.bytes.map(|bytes| bytes + copies_bytes);
                    let what = store.what_goes(id).map_err(|e| unread(e, &l.bottle(id)))?;
                    let left_out = what.left_out.iter().filter(|left| !left.remade);
                    let (count, bytes) = left_out.fold((0, 0), |(n, bytes), left| (n + left.count, bytes + left.bytes));
                    let names = shown_names(&b);
                    if count > 0 {
                        let item = RemovalItem::new(NotKept)
                            .at(&l.bottle(id))
                            .of(names.clone())
                            .size(bytes);
                        not_kept.push(item.many(usize::try_from(count).unwrap_or(usize::MAX)));
                        named += bytes;
                    }
                    let program = what.program.saturating_sub(copies_bytes + bytes);
                    (names, program, Some(l.program_files(&b.files_folder)))
                }
            };
            named += program;
            goes.push(
                RemovalItem::new(Program)
                    .at(&l.bottle(id))
                    .of(names.clone())
                    .size(program),
            );
            let there = files.as_deref().map_or(Ok(0), files_size)?;
            if files.as_deref().is_some_and(safe_fs::exists) || inside > 0 || files.is_none() && copies > 0 {
                let item = RemovalItem::new(Files).at(files.as_deref().unwrap_or(&l.bottle(id)));
                with_files.push(RemovalItem {
                    with_older_saves: files.is_none() && copies > 0,
                    ..item.of(names).size(there + inside + files.map_or(copies_bytes, |_| 0))
                });
            }
        }
        named += older.bytes.unwrap_or(0);
        for folder in self.left_files(store)? {
            // Nobody knows any more which program an unfinished one is of.
            let names = Some(name_of(&folder)).filter(|name| unfinished_of(name).is_none());
            let item = RemovalItem::new(LeftFiles).at(&folder).of(names.into_iter().collect());
            with_files.push(item.size(folder_size(&folder)?));
        }
        let (games, not_ours) = self.steam(store)?;
        for folder in &games {
            with_files.push(
                RemovalItem::new(SteamGames)
                    .at(&folder.path)
                    .size(size_that_goes(folder)?),
            );
        }

        let unknown = self
            .unknown(store, &games, &not_ours)
            .logged("look for what is not ours")
            .unwrap_or_default();
        let not_our_bytes: u64 = unknown
            .iter()
            .filter(|p| p.starts_with(&l.support))
            .map(|p| size_of(p))
            .sum();
        let data = folder_size(&l.support)?.saturating_sub(not_our_bytes + in_files);
        goes.push(RemovalItem::new(Engine).at(&l.support).size(data.saturating_sub(named)));
        if older.count > 0 {
            goes.push(older);
        }
        goes.append(&mut not_kept);
        let launchers = self.launchers().map_err(|e| unread(e, &l.launchers))?;
        let shown = launchers.iter().filter(|(at, _)| at.starts_with(&l.launchers)).count();
        if shown > 0 {
            goes.push(RemovalItem::new(Launchers).at(&l.launchers).many(shown));
        }
        goes.push(RemovalItem::new(Settings));
        let mut goes_bytes = data;
        for (path, _) in self.moved_launchers(store)? {
            goes_bytes += size_of(&path);
            let item = RemovalItem::new(MovedLauncher).at(&path).of(vec![name_of(&path)]);
            goes.push(item.size(size_of(&path)));
        }

        let mut stays: Vec<_> = unknown
            .iter()
            .map(|path| RemovalItem::new(Unknown).at(path).of(vec![name_of(path)]))
            .collect();
        stays.extend(not_ours.iter().map(|path| RemovalItem::new(SteamFolder).at(path)));
        if let Some(outside) = self.outside {
            let (shaders, shared) = outside.sorted_shader_caches(l, programs_run);
            let caches = [outside.own_caches(), shaders].concat();
            for (kind, paths) in [(Caches, caches), (CrashReports, outside.crash_reports())] {
                let bytes = paths.iter().map(|p| size_of(p)).sum();
                if !paths.is_empty() {
                    goes.push(RemovalItem::new(kind).many(paths.len()).size(bytes));
                    goes_bytes += bytes;
                }
            }
            stays.extend(
                shared
                    .iter()
                    .map(|path| RemovalItem::new(SharedCaches).at(path).size(size_of(path))),
            );
        }
        Ok(RemovalView {
            with_files_bytes: with_files.iter().filter_map(|i| i.bytes).sum(),
            goes,
            goes_bytes,
            with_files,
            stays,
            running: Vec::new(),
        })
    }

    /// Only the Mac apps still say which programs were in it.
    fn names_of_damaged(&self, id: BottleId) -> Vec<String> {
        let launchers = self.launchers().unwrap_or_default().into_iter();
        let its = launchers.filter(|(path, _)| {
            let file = oc_bottles::files::read::<LauncherFile>(&path.join("Contents/Resources/launcher.toml"));
            file.is_ok_and(|f| f.bottle == id)
        });
        let mut names: BTreeMap<ProgramId, String> = BTreeMap::new();
        for (path, program) in its {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            // A copy has a longer one.
            let known = names.entry(program).or_insert_with(|| name.clone());
            if name.len() < known.len() {
                *known = name;
            }
        }
        names.into_values().collect()
    }

    /// The person's files that are ours to remove: by bottle, and what programs left that were deleted earlier.
    pub(super) fn files(&self, store: &Store) -> Result<BTreeSet<PathBuf>> {
        let mut found: BTreeSet<_> = self.files_in_use(store)?;
        found.extend(self.left_files(store)?);
        if is_standard(&self.given.files, &self.l.files) {
            let names = self
                .names_in_files()
                .into_iter()
                .filter(|name| unfinished_of(name).is_some());
            found.extend(names.map(|name| self.l.program_files(&name)));
        }
        found.retain(|f| safe_fs::exists(f));
        Ok(found)
    }
    fn files_in_use(&self, store: &Store) -> Result<BTreeSet<PathBuf>> {
        let bottles = store.list()?;
        Ok(bottles.iter().map(|b| self.l.program_files(&b.files_folder)).collect())
    }
    /// Only in the standard folder: in one of the person's nothing would tell that they were ours.
    fn left_files(&self, store: &Store) -> Result<BTreeSet<PathBuf>> {
        let in_use = self.files_in_use(store)?;
        if !is_standard(&self.given.files, &self.l.files) {
            return Ok(BTreeSet::new());
        }
        let all = self
            .names_in_files()
            .into_iter()
            .map(|name| self.l.program_files(&name));
        let left = all.filter(|f| !in_use.contains(f) && super::is_left_over(f));
        Ok(left.chain(self.forgotten(store)?).collect())
    }
    /// Hidden folders that `Store` was removing or copying for a bottle that is gone, for example since somebody has deleted the
    /// data folder in Finder. They may hold the only copy of something.
    fn forgotten(&self, store: &Store) -> Result<Vec<PathBuf>> {
        let ids = store.ids()?;
        let names = self.names_in_files().into_iter();
        let gone = names.filter(|name| unfinished_of(name).is_some_and(|id| !ids.contains(&id)));
        Ok(gone.map(|name| self.l.program_files(&name)).collect())
    }
    /// What cannot be looked at is not known to be ours.
    fn names_in_files(&self) -> Vec<String> {
        let names =
            if_there(safe_fs::list(&self.l.program_files(""))).logged("look for files of programs that are gone");
        let names = names.flatten().unwrap_or_default().into_iter();
        names.map(|(name, _)| name).collect()
    }

    /// Folders with Steam and its games: those that go, and those that nobody knows to be ours. One on a disk that is not there
    /// is in neither.
    pub(super) fn steam(&self, store: &Store) -> Result<(Vec<SteamFolder>, BTreeSet<PathBuf>)> {
        let (mut goes, mut stays) = (Vec::new(), BTreeSet::new());
        for b in store.list()? {
            let there = games_folders(store, self.l, &b)?.into_iter().filter(|g| !g.away);
            let (ours, others): (Vec<_>, Vec<_>) = there.partition(|g| g.goes);
            goes.extend(ours);
            stays.extend(others.into_iter().map(|g| g.path));
        }
        goes.extend(self.left_games()?);
        // Without a mark even one in our own place may be the person's.
        let is_steam = |f: &Path| safe_fs::exists(&f.join("steamapps")) || safe_fs::exists(&f.join("steam.exe"));
        let there = self
            .our_place_for_steam()
            .map_or(Ok(Vec::new()), |place| all_in(&place))?;
        stays.extend(
            there
                .into_iter()
                .filter(|(f, is_folder)| *is_folder && is_steam(f))
                .map(|(f, _)| f),
        );
        stays.retain(|s| !goes.iter().any(|g| g.path == *s));
        Ok((goes, stays))
    }
    fn our_place_for_steam(&self) -> Option<PathBuf> {
        is_standard(&self.given.files, &self.l.files).then(|| self.l.files.join("Games/Steam"))
    }
    /// Steam may have been removed without its games.
    pub(super) fn left_games(&self) -> Result<Vec<SteamFolder>> {
        self.our_place_for_steam()
            .map_or(Ok(Vec::new()), |place| SteamFolder::left_in(&place))
    }

    /// Mac apps that lead to programs in this data folder, and that somebody has moved out of our folders.
    pub(super) fn moved_launchers(&self, store: &Store) -> Result<Vec<(PathBuf, ProgramId)>> {
        let Some(outside) = self.outside else {
            return Ok(Vec::new());
        };
        let known = store.list()?.into_iter().flat_map(|b| b.programs).map(|p| p.id);
        let known: BTreeSet<_> = known.chain(self.launchers()?.into_iter().map(|(_, p)| p)).collect();
        let known: Vec<_> = known.into_iter().collect();
        Ok(oc_launchers::moved_away(self.l, &known, &outside.find_apps))
    }

    /// What is in our folders and is not ours, by the outermost file or folder. In a folder that the person has chosen it is no
    /// surprise that something is.
    fn unknown(&self, store: &Store, games: &[SteamFolder], other_games: &BTreeSet<PathBuf>) -> Result<Vec<PathBuf>> {
        let l = self.l;
        let mut found = self.unknown_data()?;
        found.extend(games.iter().flat_map(|g| g.stays.iter().map(|name| g.path.join(name))));
        if super::own(&self.given.launchers, &l.launchers) {
            let ours: BTreeSet<_> = self.launchers()?.into_iter().map(|(path, _)| path).collect();
            let unfinished = |path: &Path| {
                let id = name_of(path);
                let id = id.strip_prefix('.').and_then(|n| n.strip_suffix(".partial"));
                id.is_some_and(|id| id.parse::<ProgramId>().is_ok())
            };
            let there = all_in(&l.launchers)?.into_iter().map(|(path, _)| path);
            found.extend(there.filter(|path| !ours.contains(path) && !unfinished(path)));
        }
        if super::own(&self.given.files, &l.files) {
            let ours = self.files(store)?;
            let steam: BTreeSet<_> = games.iter().map(|g| &g.path).chain(other_games).collect();
            // Each of these is ours as long as it is a folder, and is looked into.
            let places = [
                l.files.clone(),
                l.program_files(""),
                l.files.join("Games"),
                l.files.join("Games/Steam"),
            ];
            for place in &places {
                for (path, is_folder) in all_in(place)? {
                    let is_place = is_folder && places.contains(&path);
                    if !is_place && !ours.contains(&path) && !steam.contains(&path) {
                        found.push(path);
                    }
                }
            }
        }
        if !is_standard(&self.given.files, &l.files) {
            // Nobody sees them, and they may be of a library on another Mac that uses this disk.
            found.extend(self.forgotten(store)?);
        }
        Ok(found)
    }

    /// The same in the data folder.
    pub(super) fn unknown_data(&self) -> Result<Vec<PathBuf>> {
        let l = self.l;
        let bin = l.helper().parent().map(Path::to_path_buf).unwrap_or_default();
        let engines = l.support.join("engines");
        let folders = [
            bin,
            engines,
            l.downloads(),
            l.bottles(),
            l.jobs(),
            l.support.join("work"),
            l.own_logs(),
            l.problems(),
        ];
        let files = [
            l.settings(),
            l.settings().with_extension("damaged.toml"),
            l.removing(true),
            l.removing(false),
            l.nap_mark(),
            l.caches_mark(),
            l.told(),
            l.app_lock(),
            l.support.join(".room"),
        ];
        let data = all_in(&l.support)?.into_iter().filter(|(path, is_folder)| {
            let known = if *is_folder { &folders[..] } else { &files[..] };
            !known.contains(path) && (*is_folder || !is_unfinished_file(path))
        });
        let mut found: Vec<_> = data.map(|(path, _)| path).collect();
        let bottles = all_in(&l.bottles())?.into_iter();
        let others = bottles.filter(|(path, is_folder)| !(*is_folder && name_of(path).parse::<BottleId>().is_ok()));
        found.extend(others.map(|(path, _)| path));
        Ok(found)
    }
}

/// Nothing goes that the person has not seen by name.
fn unread(e: OcError, folder: &Path) -> OcError {
    let hint = format!(
        "“{}” cannot be read completely, so nobody can say what would go. Allow reading it in Finder, then try again.",
        path_text(folder)
    );
    refused(&hint).caused_by(e)
}

/// What is in a folder, and whether it is a folder itself and no link. Without what Finder has made. Nothing in one that is
/// not there, or behind a link.
fn all_in(folder: &Path) -> Result<Vec<(PathBuf, bool)>> {
    if !safe_fs::exists(folder) {
        return Ok(Vec::new());
    }
    let all = safe_fs::list(folder)?.into_iter();
    let all = all.filter(|(name, _)| !BY_FINDER.contains(&name.as_str()));
    Ok(all
        .map(|(name, kind)| (folder.join(name), kind == safe_fs::Kind::Folder))
        .collect())
}

/// `.settings.toml.<32 digits>.tmp`: a file of ours that somebody was killed at.
fn is_unfinished_file(path: &Path) -> bool {
    let name = name_of(path);
    let id = name
        .strip_prefix('.')
        .and_then(|n| n.strip_suffix(".tmp"))
        .and_then(|n| n.rsplit_once('.'));
    id.is_some_and(|(_, id)| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The programs with a card, or the name of the bottle when there is none.
fn shown_names(b: &BottleFile) -> Vec<String> {
    let shown: Vec<_> = b.programs.iter().filter(|p| p.shown).map(|p| p.name.clone()).collect();
    if shown.is_empty() { vec![b.name.clone()] } else { shown }
}
fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or(String::new(), |n| n.to_string_lossy().into_owned())
}
fn number(count: usize) -> u32 {
    count.try_into().unwrap_or(u32::MAX)
}
