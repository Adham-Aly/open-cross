//! What a person has reached with the programs of a bottle, outside the folders that lead out of it: saved games and settings
//! in `AppData` and the registry, what was saved into the Windows user's other folders, and what old programs write beside
//! their own file.
//!
//! It is carried from one place to another in three cases, always the same way: out of a bottle before that is removed, back
//! into a new bottle for the same program, and into the earlier tree when an install is undone. Nothing is moved, so the
//! place it comes from stays whole until somebody removes it. Every file is there as the old one or the new one at any
//! moment, and only a newer one replaces another, so all of it can be done again after an interruption.
//!
//! Both places look like a Windows drive, with `user.reg` in or beside it. Programs control what is in them: links are left
//! out and never followed, and so is everything that is no regular file.

use crate::{
    disk,
    failure::{At, internal},
    if_there, kept,
    registry::{self, Engines},
    safe_fs::{self, Kind, Metadata, is_plain_name},
    saves,
    walk::{self, Visitor},
};
use oc_model::{Code, OcError, ProgramEntry, Result, Target};
use rustix::{
    fd::{BorrowedFd, OwnedFd},
    fs::{AtFlags, Stat, statat},
    io::Errno,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::CStr,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

/// Far more than the user's part of any registry.
pub(crate) const MOST_REGISTRY: u64 = 256 << 20;
/// Where few programs save, and many installers put something: like the folder of a program.
pub(crate) const FOR_ALL_USERS: &str = "ProgramData";
/// Where we put programs without an installer.
pub const PROGRAMS: &str = "Programs";
/// Each folder in these belongs to a program.
pub(crate) const PROGRAM_FOLDERS: [&str; 3] = [PROGRAMS, "Program Files", "Program Files (x86)"];

/// A folder that looks like a Windows drive, and the user's registry that goes with it.
pub(crate) struct Place {
    pub drive: PathBuf,
    pub registry: PathBuf,
}
impl Place {
    pub fn tree(tree: &Path) -> Self {
        Self {
            drive: tree.join("drive_c"),
            registry: tree.join("user.reg"),
        }
    }
    pub fn kept(folder: &Path) -> Self {
        Self {
            drive: folder.to_owned(),
            registry: folder.join("user.reg"),
        }
    }
}

/// What to take.
pub(crate) enum What {
    /// All there is: somebody has chosen it before. Not from these folders.
    Everything { without: Vec<OwnFolder> },
    /// What people and programs have written themselves.
    Own {
        /// Seconds since 1970: only what was changed after that.
        since: u64,
        /// What got its place after that is somebody's too, whatever its own date says: a save that was given another name
        /// or copied in. None when the tree does not tell.
        placed: Option<u64>,
        /// What was put into an earlier tree in this way, as far as it is asked for. Below the drive, in lower case.
        known: BTreeSet<String>,
        programs: Vec<OwnFolder>,
        /// Files that somebody has added and nobody has changed, below the drive in lower case.
        added: BTreeSet<String>,
    },
}

/// The folder of a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnFolder {
    /// On the drive.
    pub path: PathBuf,
    /// Since when its files are the person's.
    pub since: u64,
    /// It is the person's copy of a folder or an archive, where somebody may have played before.
    pub given: bool,
}

/// Which files of a folder are somebody's.
#[derive(Clone, Copy)]
struct After<'a> {
    /// Seconds since 1970. 0: all of them.
    changed: u64,
    /// Unknown, a name that says so has to do.
    placed: Option<u64>,
    /// Those that were put there before the tree was made. Below the drive, in lower case.
    known: Option<&'a BTreeSet<String>>,
}
impl After<'_> {
    const ALL: Self = Self {
        changed: 0,
        placed: None,
        known: None,
    };
}

/// By folder, what is somebody's by its date and yet left out.
pub(crate) type LeftOut = BTreeMap<PathBuf, LeftFiles>;
#[derive(Clone, Copy, Debug)]
pub(crate) struct LeftFiles {
    pub count: u64,
    pub bytes: u64,
    /// All of them are in a folder whose contents are made again, or in one of Windows' own. Otherwise they only look like
    /// parts of a program.
    pub remade: bool,
}

/// What programs have saved.
#[derive(Default)]
pub(crate) struct Saved {
    pub files: Vec<Found>,
    pub left_out: LeftOut,
    /// Folders that cannot be looked into.
    pub unread: Vec<PathBuf>,
}

/// Makes `to` have everything of `from` that it lacks or has older.
/// What of the two cannot have the place goes into the folder `aside`, when it may be somebody's.
/// Returns what is wrong with the first of the files that cannot be copied at all.
pub(crate) fn carry(from: &Place, to: &Place, what: &What, engines: &Engines, aside: &Path) -> Result<Option<OcError>> {
    let Newer { files: newer, unread } = newer(from, to, what)?;
    if let Some(folder) = unread.first() {
        let e = OcError::new(Code::Internal, format!("{} cannot be read", folder.display()));
        return Err(naming(e, &from.drive.join(folder)));
    }
    require_space(&from.drive, &to.drive, newer.iter().map(|(f, _)| f.size).sum())?;
    let mut failed = None;
    let mut folder = None;
    for (file, way) in &newer {
        let parent = file.path.parent().unwrap_or(Path::new(""));
        let mut copy = || {
            match way {
                Way::Replaces => {}
                Way::SetsAside => copy(&to.drive.join(&file.path), aside, &file.path)?,
                Way::GoesAside => return copy(&from.drive.join(&file.path), aside, &file.path),
            }
            if folder != Some(parent) {
                make_folders(&to.drive, parent)?;
                folder = Some(parent);
            }
            safe_fs::copy_over(&from.drive.join(&file.path), &to.drive.join(&file.path))
        };
        match copy() {
            // Its path is longer than any program on a Mac can open, or it is no longer a file. That must not keep a person
            // from removing the program for ever.
            Err(e) if e.code == Code::BadData => {
                tracing::warn!("cannot be kept: {e}");
                failed.get_or_insert(naming(e, &from.drive.join(&file.path)));
            }
            copied => copied.map_err(|e| naming(e, &from.drive.join(&file.path)))?,
        }
    }
    carry_registry(from, to, what, engines)?;
    Ok(failed)
}

/// How many bytes `to` would grow by with `carry`, as far as it can be read. Changes no file.
pub(crate) fn size(from: &Place, to: &Place, what: &What, engines: &Engines) -> Result<u64> {
    let (mut more, mut less) = (0, 0);
    for (file, way) in newer(from, to, what)?.files {
        more += file.size;
        if way != Way::Replaces {
            continue;
        }
        // A link on the way there goes, and nothing behind it.
        let there = safe_fs::metadata(&to.drive.join(&file.path)).ok().flatten();
        less += there.filter(|m| m.kind == Kind::File).map_or(0, |m| m.size);
    }
    if let Some((merged, before)) = merged_registry(from, to, what, engines)? {
        more += merged.len() as u64;
        less += before;
    }
    Ok(more.saturating_sub(less))
}

/// How a file gets to its place.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Replaces,
    /// The one that is there has a later date, and was replaced by hand.
    SetsAside,
    /// Nobody can tell whether it is somebody's or came with the program, so the one that is there stays.
    GoesAside,
}

/// The files of `from` that `to` lacks or has older.
fn newer(from: &Place, to: &Place, what: &What) -> Result<Newer> {
    let mut newer = Vec::new();
    let saved = saved(from, what)?;
    for file in saved.files {
        let way = match way(&to.drive.join(&file.path), &file) {
            // Mostly a link on the way there, which goes when the folders are made.
            Err(e) if e.code == Code::BadData => Some(Way::Replaces),
            way => way?,
        };
        newer.extend(way.map(|way| (file, way)));
    }
    Ok(Newer {
        files: newer,
        unread: saved.unread,
    })
}
struct Newer {
    files: Vec<(Found, Way)>,
    unread: Vec<PathBuf>,
}

/// What `carry` takes, and what it leaves out.
pub(crate) fn saved(from: &Place, what: &What) -> Result<Saved> {
    let mut all;
    match what {
        What::Everything { without } => {
            all = search(&from.drive, Path::new(""), After::ALL, without)?;
            // Ours, beside the folders of the drive.
            let ours = ["user.reg", kept::LIST].map(Path::new);
            all.files.retain(|f| !ours.contains(&f.path.as_path()));
        }
        What::Own {
            since,
            placed,
            known,
            programs,
            ..
        } => {
            let after = |first: u64| After {
                changed: *since.max(&first),
                placed: placed.map(|p| p.max(first)),
                known: Some(known),
            };
            all = search(&from.drive, Path::new("users"), after(0), programs)?;
            if let Some(first) = programs.iter().map(|p| p.since).min() {
                // Old programs save anywhere. What was there before the first one was installed is not theirs.
                let mut others = search(&from.drive, Path::new(""), after(first), programs)?;
                others.files.retain(|f| is_elsewhere(&f.path));
                others.left_out.retain(|folder, _| is_elsewhere(folder));
                others.unread.retain(|folder| is_elsewhere(folder));
                all.add(others);
            }
            for p in programs {
                let mut own = search(&from.drive, &p.path, after(p.since), &[])?;
                if p.given && *since == 0 {
                    // Looked through once more: these are few, and their dates say nothing.
                    let known: BTreeSet<PathBuf> = own.files.iter().map(|f| f.path.clone()).collect();
                    let mut brought = search(&from.drive, &p.path, After::ALL, &[])?.files;
                    brought.retain(|f| {
                        let below = f.path.strip_prefix(&p.path).unwrap_or(&f.path);
                        !known.contains(&f.path) && saves::is_save(below)
                    });
                    own.files.extend(brought);
                }
                all.add(own);
            }
        }
    }
    if let What::Own { added, .. } = what {
        // A mod goes with the program. A save that was put in is one all the same.
        all.files.retain(|f| {
            saves::is_save(&f.path)
                || saves::is_setting(&f.path)
                || !added.contains(&f.path.to_string_lossy().to_lowercase())
        });
    }
    Ok(all)
}

impl Saved {
    fn add(&mut self, others: Self) {
        self.files.extend(others.files);
        self.left_out.extend(others.left_out);
        self.unread.extend(others.unread);
    }
}

/// Is it not where programs save, or the program itself is, which is looked through anyway?
fn is_elsewhere(path: &Path) -> bool {
    let top = path.iter().next().and_then(|n| n.to_str()).unwrap_or_default();
    !["users", FOR_ALL_USERS]
        .iter()
        .any(|name| top.eq_ignore_ascii_case(name))
}

/// The folder that is a program's, or its maker's, for a file on the drive.
pub(crate) fn makers_folder(path: &Path) -> PathBuf {
    let is = |at: usize, names: &[&str]| {
        let part = path.iter().nth(at).and_then(|p| p.to_str());
        part.is_some_and(|p| names.iter().any(|n| p.eq_ignore_ascii_case(n)))
    };
    let depth = match () {
        () if is(0, &["users"]) && is(2, &["appdata"]) && is(4, &["programs"]) => 6,
        () if is(0, &["users"]) && is(2, &["appdata"]) => 5,
        () if is(0, &["users"]) => 3,
        () if is(0, &[FOR_ALL_USERS]) || is(0, &PROGRAM_FOLDERS) => 2,
        () => 1,
    };
    path.parent().into_iter().flatten().take(depth).collect()
}

/// Whose a saved file is, for telling what one program has saved from what another has: the folder of its maker, or that of the
/// program among the documents. A file that lies in no such folder is only itself. In lower case, as Windows sees it.
pub(crate) fn owner(path: &Path) -> PathBuf {
    let path = in_lower_case(path);
    let parts: Vec<&str> = path.iter().filter_map(|p| p.to_str()).collect();
    let depth = match parts[..] {
        ["users", _, "appdata", _, "programs", ..] => 6,
        ["users", _, "appdata", ..] | ["users", _, "documents", "my games", ..] => 5,
        ["users", _, "documents" | "saved games", ..] => 4,
        ["users", ..] => 3,
        [first, ..] if PROGRAM_FOLDERS.iter().any(|p| first.eq_ignore_ascii_case(p)) => 2,
        ["programdata", ..] => 2,
        _ => 1,
    };
    if parts.len() > depth {
        path.iter().take(depth).collect()
    } else {
        path
    }
}
pub(crate) fn in_lower_case(path: &Path) -> PathBuf {
    path.to_string_lossy().to_lowercase().into()
}

/// Moves everything out of one folder into another on the same disk. Nothing is replaced: what has the name of something
/// else gets a number. Can be done again after an interruption, also with a copy of what was moved before.
pub(crate) fn move_into(from: &Path, to: &Path) -> Result<()> {
    for (name, kind) in entries(from)? {
        let source = from.join(&name);
        if kind == Kind::Folder && safe_fs::remove_empty_folder(&source)? {
            continue;
        }
        let about = safe_fs::metadata(&source)?;
        for target in safe_fs::numbered(&name).map(|name| to.join(name)) {
            let there = safe_fs::metadata(&target)?;
            match (kind, there.map(|t| t.kind)) {
                (_, None) => safe_fs::rename(&source, &target)?,
                (Kind::Folder, Some(Kind::Folder)) => {
                    move_into(&source, &target)?;
                    safe_fs::remove_empty_folder(&source)?;
                }
                (Kind::File, _) if there == about => safe_fs::remove(&source)?,
                _ => continue,
            }
            break;
        }
    }
    Ok(())
}

/// The registry that `to` would have, and the size of the one it has. None when nothing changes.
fn merged_registry(from: &Place, to: &Place, what: &What, engines: &Engines) -> Result<Option<(Vec<u8>, u64)>> {
    let since = match what {
        What::Everything { .. } => 0,
        What::Own { since, .. } => *since,
    };
    let Some(theirs) = if_there(safe_fs::read(&from.registry, MOST_REGISTRY))? else {
        return Ok(None);
    };
    let ours = match if_there(safe_fs::read(&to.registry, MOST_REGISTRY)) {
        // Mostly a link on the way there.
        Err(e) if e.code == Code::BadData => None,
        ours => ours?,
    };
    let merged = registry::merged(&theirs, ours.as_deref(), since, false, engines);
    Ok(merged.map(|merged| (merged, ours.map_or(0, |o| o.len() as u64))))
}

fn carry_registry(from: &Place, to: &Place, what: &What, engines: &Engines) -> Result<()> {
    let Some((merged, _)) = merged_registry(from, to, what, engines)? else {
        return Ok(());
    };
    if let Some(folder) = to.registry.parent() {
        safe_fs::create_dir_all(folder)?;
    }
    safe_fs::write_over(&to.registry, &merged)
}

/// The folder that a program was installed into, on the drive. None when there is none that is the program's alone.
pub(crate) fn folder_of(p: &ProgramEntry) -> Option<PathBuf> {
    let Target::Windows { path } = &p.target else {
        return None;
    };
    let path = path.replace('/', "\\");
    let (drive, rest) = path.split_once(":\\")?;
    let parts: Vec<&str> = rest.split('\\').collect();
    let is = |at: usize, names: &[&str]| {
        parts
            .get(at)
            .is_some_and(|p| names.iter().any(|n| p.eq_ignore_ascii_case(n)))
    };
    let depth = if is(0, &["users"]) {
        if !is(2, &["AppData"]) {
            return None;
        }
        if is(4, &["Programs"]) { 6 } else { 5 }
    } else if is(0, &["Programs", "Program Files", "Program Files (x86)"]) {
        2
    } else {
        1
    };
    let is_usable = drive.eq_ignore_ascii_case("c")
        && parts.len() > depth
        && !is_the_systems(parts[0])
        && !is(0, &[FOR_ALL_USERS])
        && parts.iter().all(|p| is_plain_name(p));
    is_usable.then(|| parts[..depth].iter().collect())
}

/// Folders of the drive in which nobody keeps anything of their own.
fn is_the_systems(name: &str) -> bool {
    ["windows", "opencross"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

#[derive(Clone, Debug)]
pub(crate) struct Found {
    /// On the drive.
    pub path: PathBuf,
    pub size: u64,
    pub changed: Duration,
    /// Something was done to it later than its date says: it got here, or another name, or only other rights. Also when that
    /// was in an earlier tree.
    pub placed: bool,
    /// Its date alone makes it somebody's.
    pub written: bool,
}
impl Found {
    pub fn seconds(&self) -> u64 {
        self.changed.as_secs()
    }
    /// As in the lists of files that were put into a tree.
    pub fn lowercase(&self) -> String {
        self.path.to_string_lossy().to_lowercase()
    }
    pub fn metadata(&self) -> Metadata {
        Metadata {
            kind: Kind::File,
            size: self.size,
            modified: self.seconds(),
        }
    }
}

/// Everything that may be of the person's below `folder` of a drive, or of the whole one.
pub(crate) fn everything_in(drive: &Path, folder: &Path) -> Result<Vec<Found>> {
    let found = search(drive, folder, After::ALL, &[])?;
    match found.unread.first() {
        Some(folder) => Err(OcError::new(
            Code::Internal,
            format!("{} cannot be read", folder.display()),
        )),
        None => Ok(found.files),
    }
}

/// Copies one file to its place on another drive.
pub(crate) fn copy(from: &Path, drive: &Path, path: &Path) -> Result<()> {
    make_folders(drive, path.parent().unwrap_or(Path::new("")))?;
    safe_fs::copy_over(from, &drive.join(path)).map_err(|e| naming(e, from))
}

/// Looks for files that may go along. Folders that their owner may not read are opened for that; nothing else changes.
fn search(drive: &Path, folder: &Path, after: After<'_>, without: &[OwnFolder]) -> Result<Saved> {
    let top = match folder.as_os_str().is_empty() {
        true => drive.to_owned(),
        false => drive.join(folder),
    };
    let mut search = Search {
        after,
        without,
        top: folder.iter().count(),
        here: folder.to_owned(),
        doubtful: None,
        found: Saved::default(),
    };
    if safe_fs::metadata(&top)?.is_some_and(|m| m.kind == Kind::Folder) {
        walk::walk(open(&top)?, &mut search).at("look through", &top)?;
    }
    Ok(search.found)
}

struct Search<'a> {
    after: After<'a>,
    /// Not in these.
    without: &'a [OwnFolder],
    /// How many folders `here` had at the beginning.
    top: usize,
    here: PathBuf,
    /// The outermost folder of `here` that is `Holds::Remade`, by the number of those it is in.
    doubtful: Option<usize>,
    found: Saved,
}

/// What is in a folder.
#[derive(Clone, Copy, PartialEq)]
enum Holds {
    Anything,
    /// What is made again when it is missing, or Windows' own. Only a name that says so makes something in it a save.
    Remade,
    /// Nothing that a program of the bottle has written.
    Nothing,
}

/// Exact names of folders whose contents are made again. A name that only ends in "cache" can be a program's.
const REMADE: [&str; 27] = [
    "blob_storage",
    "cache",
    "caches",
    "code cache",
    "codecache",
    "crashpad",
    "d3dscache",
    "dawncache",
    "dawngraphitecache",
    "dawnwebgpucache",
    "deriveddatacache",
    "dxcache",
    "fontcache",
    "glcache",
    "gpucache",
    "graphitedawncache",
    "grshadercache",
    "htmlcache",
    "inetcache",
    "media cache",
    "scriptcache",
    "shadercache",
    "temp",
    "temporary internet files",
    "tmp",
    "vkcache",
    "webcache",
];
/// Folders of Windows itself, and of parts of it, in the one called Microsoft. Games of theirs lie there too.
const WINDOWS_OWN: [&str; 20] = [
    "clr_v2.0",
    "clr_v4.0",
    "clr_v4.0_32",
    "credentials",
    "crypto",
    "edge",
    "edgeupdate",
    "edgewebview",
    "feeds",
    "input",
    "inputpersonalization",
    "internet explorer",
    "media player",
    "netframework",
    "network",
    "protect",
    "systemcertificates",
    "vault",
    "windows",
    "windows nt",
];
/// The same where programs lie.
const WINDOWS_PROGRAMS: [&str; 9] = [
    "common files",
    "dotnet",
    "internet explorer",
    "microsoft.net",
    "msbuild",
    "reference assemblies",
    "windows kits",
    "windows media player",
    "windows nt",
];

impl Search<'_> {
    fn holds(&self, name: &str) -> Holds {
        let name = &name.to_lowercase()[..];
        let parts: Vec<String> = self.here.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
        match parts.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            [] if name == "opencross" => Holds::Nothing,
            // Settings of old programs lie in Windows' folder itself.
            ["windows"] => Holds::Nothing,
            // What a new user starts with.
            ["users"] if name == "default" => Holds::Nothing,
            ["users", _, "appdata", _, "microsoft"] | ["programdata", "microsoft"] if WINDOWS_OWN.contains(&name) => {
                Holds::Remade
            }
            ["program files" | "program files (x86)"] if WINDOWS_PROGRAMS.contains(&name) => Holds::Remade,
            _ if REMADE.contains(&name) => Holds::Remade,
            _ => Holds::Anything,
        }
    }

    /// Is this file somebody's, by when it was changed, when it got here, or its name?
    fn is_somebodys(&self, path: &Path, stat: &Stat) -> bool {
        let After { changed, placed, .. } = self.after;
        is_written(stat, changed)
            || is_placed(stat, placed)
            || self.is_known(path)
            || placed.is_none() && saves::is_save(&below(path, self.top))
    }
    fn is_known(&self, path: &Path) -> bool {
        let is_in = |known: &BTreeSet<String>| known.contains(&path.to_string_lossy().to_lowercase());
        self.after.known.is_some_and(is_in)
    }
}

fn below(path: &Path, depth: usize) -> PathBuf {
    path.iter().skip(depth).collect()
}

/// Within the same second it was the installer.
fn is_written(stat: &Stat, after: u64) -> bool {
    after == 0 || changed(stat).as_secs() > after
}

fn is_placed(stat: &Stat, after: Option<u64>) -> bool {
    let at = u64::try_from(stat.st_ctime).unwrap_or(0);
    after.is_some_and(|after| at > after)
}

/// Since when a tree tells what was put into it: since `ready`, when its install was complete. A clone has the time at which
/// it was made on every file, so that is before. None when it is after: then the whole tree was copied since, for example to
/// another Mac.
pub(crate) fn tells_since(tree: &Path, ready: u64) -> Result<Option<u64>> {
    let windows = tree.join("drive_c/windows");
    let mut oldest = None;
    for (name, _) in if_there(safe_fs::list(&windows))?.unwrap_or_default() {
        if let Some(stat) = safe_fs::stat(&windows.join(name))? {
            let at = u64::try_from(stat.st_ctime).unwrap_or(0);
            oldest = Some(oldest.map_or(at, |o: u64| o.min(at)));
        }
    }
    Ok(oldest.filter(|at| *at <= ready).map(|_| ready))
}

/// A folder of a program, also one that its owner may not read.
pub(crate) fn open(folder: &Path) -> Result<OwnedFd> {
    match safe_fs::open_folder(folder) {
        Err(e) if safe_fs::is_refused(&e) => {
            safe_fs::make_readable(folder)?;
            safe_fs::open_folder(folder)
        }
        opened => opened,
    }
}

impl Visitor for Search<'_> {
    fn enter(&mut self, parent: BorrowedFd<'_>, name: &CStr) -> io::Result<Option<OwnedFd>> {
        let Ok(text) = name.to_str() else { return Ok(None) };
        let path = self.here.join(text);
        let is_a_programs = |p: &OwnFolder| p.path.as_os_str().eq_ignore_ascii_case(path.as_os_str());
        let holds = self.holds(text);
        if holds == Holds::Nothing || self.without.iter().any(is_a_programs) {
            return Ok(None);
        }
        let is_on_this_disk = |folder: &OwnedFd| {
            Ok::<_, io::Error>(rustix::fs::fstat(folder)?.st_dev == rustix::fs::fstat(parent)?.st_dev)
        };
        let folder = match walk::open_child(parent, name) {
            Err(Errno::ACCESS | Errno::PERM) => {
                let opened = safe_fs::make_changeable(parent, name);
                opened.and_then(|()| Ok(walk::open_child(parent, name)?))
            }
            Err(Errno::NOENT) => return Ok(None),
            folder => folder.map_err(io::Error::from),
        };
        let folder = match folder {
            Ok(folder) if is_on_this_disk(&folder)? => folder,
            _ => {
                self.found.unread.push(path);
                return Ok(None);
            }
        };
        if rustix::fs::fstat(&folder)?.st_mode & 0o700 != 0o700 {
            safe_fs::make_changeable(parent, name)?;
        }
        if holds == Holds::Remade {
            self.doubtful.get_or_insert(self.here.iter().count());
        }
        self.here = path;
        Ok(Some(folder))
    }

    fn entry(&mut self, parent: BorrowedFd<'_>, name: &CStr) -> io::Result<()> {
        let stat = match statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => return Ok(()),
            stat => stat?,
        };
        let about = Metadata::from(&stat);
        let Ok(text) = name.to_str() else { return Ok(()) };
        let path = self.here.join(text);
        // Only settings, and not Windows' own.
        let is_windows_own = self.here.as_os_str().eq_ignore_ascii_case("windows")
            && (!text.to_lowercase().ends_with(".ini")
                || ["win.ini", "system.ini"].iter().any(|n| text.eq_ignore_ascii_case(n)));
        // On the desktop, for example, lies what somebody has made or put there. A shortcut leads nowhere without its program.
        let below_user: Vec<_> = self.here.iter().skip(2).collect();
        let is_put_there =
            self.here.starts_with("users") && below_user.first().is_none_or(|n| !n.eq_ignore_ascii_case("AppData"));
        if about.kind != Kind::File
            || is_windows_own
            || name == safe_fs::UNFINISHED
            || saves::is_shortcut(&path)
            || !self.is_somebodys(&path, &stat)
        {
            return Ok(());
        }
        let is_remade = |depth| !saves::is_named_as_save(&below(&path, depth + 1));
        let of_what_is_remade = self.doubtful.filter(|depth| is_remade(*depth));
        if of_what_is_remade.is_some() || !is_put_there && saves::is_program_file(&path) {
            let folder = match of_what_is_remade {
                Some(depth) => path.iter().take(depth + 1).collect(),
                None => makers_folder(&path),
            };
            let none = LeftFiles {
                count: 0,
                bytes: 0,
                remade: true,
            };
            let left = self.found.left_out.entry(folder).or_insert(none);
            left.count += 1;
            left.bytes += about.size;
            left.remade &= of_what_is_remade.is_some();
            return Ok(());
        }
        self.found.files.push(Found {
            placed: is_placed(&stat, self.after.placed) || self.is_known(&path),
            path,
            size: about.size,
            changed: changed(&stat),
            written: is_written(&stat, self.after.changed),
        });
        Ok(())
    }

    fn leave(&mut self, _: BorrowedFd<'_>, _: &CStr) -> io::Result<()> {
        self.here.pop();
        self.doubtful = self.doubtful.filter(|depth| *depth < self.here.iter().count());
        Ok(())
    }
}

fn changed(stat: &Stat) -> Duration {
    let seconds = Duration::from_secs(stat.st_mtime.try_into().unwrap_or(0));
    seconds + Duration::from_nanos(stat.st_mtime_nsec.try_into().unwrap_or(0))
}

/// How this file gets to `path`, if at all: when nothing is there, or something older.
fn way(path: &Path, file: &Found) -> Result<Option<Way>> {
    let Some(stat) = safe_fs::stat(path)? else {
        return Ok(Some(Way::Replaces));
    };
    let there = Metadata::from(&stat);
    if there.kind == Kind::Folder {
        // Files that somebody put into it are worth more than a single one.
        tracing::warn!("a folder has the place of a file: {}", path.display());
        return Ok(None);
    }
    if there.kind != Kind::File {
        return Ok(Some(Way::Replaces));
    }
    if (there.size, changed(&stat)) == (file.size, file.changed) {
        return Ok(None);
    }
    let is_newer = changed(&stat) < file.changed;
    let way = match () {
        () if file.written && is_newer => Way::Replaces,
        () if !file.placed => return Ok(None),
        // A save got another name, or another one was put in its place. Or the program has changed the rights of a file of its
        // own, which has no business in another version of it.
        () if !file.written && !saves::is_save(&file.path) && !has_same_beside(path, file)? => Way::GoesAside,
        () if is_newer => Way::Replaces,
        () => Way::SetsAside,
    };
    Ok(Some(way))
}

/// Did the folder of `path` have this file already, under another name?
fn has_same_beside(path: &Path, file: &Found) -> Result<bool> {
    let folder = path.parent().unwrap_or(path);
    for (name, _) in safe_fs::list(folder)? {
        let same = safe_fs::stat(&folder.join(name))?
            .is_some_and(|s| (Metadata::from(&s).size, changed(&s)) == (file.size, file.changed));
        if same {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Makes the folders below `top`, which may not be there either. What else has the name of one goes: it is older.
fn make_folders(top: &Path, below: &Path) -> Result<()> {
    safe_fs::create_dir_all(top)?;
    let mut folder = top.to_owned();
    for part in below {
        folder.push(part);
        if safe_fs::metadata(&folder)?.is_some_and(|m| m.kind != Kind::Folder) {
            safe_fs::remove(&folder)?;
        }
        safe_fs::create_dir_all(&folder)?;
    }
    Ok(())
}

/// Between two disks, copies take the space that clones do not.
pub(crate) fn require_space(from: &Path, to: &Path, size: u64) -> Result<()> {
    let is_there = |path: &Path| {
        path.ancestors()
            .find_map(|p| Some((p.to_owned(), std::fs::metadata(p).ok()?)))
    };
    let (Some((_, from)), Some((folder, to))) = (is_there(from), is_there(to)) else {
        return Err(internal("a place without a disk"));
    };
    use std::os::unix::fs::MetadataExt;
    if from.dev() == to.dev() {
        return Ok(());
    }
    disk::require_space(&folder, size)
}

fn entries(folder: &Path) -> Result<Vec<(String, Kind)>> {
    Ok(if_there(safe_fs::list(folder))?.unwrap_or_default())
}

/// Says which file it was, with its whole path: it is all the person can do something about.
fn naming(e: OcError, file: &Path) -> OcError {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let hint = format!("“{name}”, which the program has saved, could not be copied.");
    e.with("hint", hint).with("path", file.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whose_a_saved_file_is() {
        for (path, wanted) in [
            (
                "users/user/AppData/Roaming/Maker/Game/1.sav",
                "users/user/appdata/roaming/maker",
            ),
            (
                "users/user/AppData/Roaming/loose.dat",
                "users/user/appdata/roaming/loose.dat",
            ),
            (
                "users/user/AppData/Local/Programs/Fx/score",
                "users/user/appdata/local/programs/fx",
            ),
            (
                "users/user/Documents/My Games/Fx/a/b",
                "users/user/documents/my games/fx",
            ),
            ("users/user/Saved Games/Fx/world", "users/user/saved games/fx"),
            ("users/user/Saved Games/world", "users/user/saved games/world"),
            ("users/user/.fx/config", "users/user/.fx"),
            ("ProgramData/Maker/x", "programdata/maker"),
            ("Program Files (x86)/Fx/score", "program files (x86)/fx"),
            ("Fx Data/own.ini", "fx data"),
            ("hiscore.dat", "hiscore.dat"),
        ] {
            assert_eq!(owner(Path::new(path)), Path::new(wanted), "{path}");
        }
    }
}
