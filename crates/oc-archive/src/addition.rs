//! What a person drops on a program: is it something to install, are these files that belong into its folder and where, or is
//! it another build of the program, or another program?

use crate::choose::{Choice, choose_program, is_game, walk};
use crate::names::{has_extension, is_same_but_for_variant, name_of, stem_of, words};
use oc_inspect::{Redistributable, is_inner_folder, made_for, redistributable};
use oc_model::*;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 32;
/// Folders of Windows in which programs have folders of their own.
const SHARED: [&str; 9] = [
    "program files",
    "program files (x86)",
    "programs",
    "games",
    "programdata",
    "local",
    "roaming",
    "common files",
    "desktop",
];
/// What the engines of games bring. Two games that have these have nothing to do with each other.
const OF_ENGINES: [&str; 13] = [
    "unityplayer.dll",
    "unitycrashhandler64.exe",
    "unitycrashhandler32.exe",
    "gameassembly.dll",
    "monobleedingedge",
    "d3d12",
    "engine",
    "steam_api.dll",
    "steam_api64.dll",
    "bin",
    "lib",
    "redist",
    "_commonredist",
];
/// Folders that programs of all kinds have. The same name says nothing, but the same file in one of them does.
const GENERAL_FOLDERS: [&str; 32] = [
    "data",
    "assets",
    "res",
    "resources",
    "content",
    "media",
    "game",
    "plugins",
    "scripts",
    "locale",
    "locales",
    "lang",
    "languages",
    "music",
    "sound",
    "sounds",
    "audio",
    "video",
    "videos",
    "movies",
    "images",
    "textures",
    "fonts",
    "shaders",
    "levels",
    "maps",
    "saves",
    "config",
    "docs",
    "licenses",
    "tools",
    "extras",
];
/// Files, without their endings, that many programs have at the top.
const GENERAL_FILES: [&str; 8] = [
    "readme",
    "license",
    "licence",
    "copying",
    "changelog",
    "version",
    "config",
    "settings",
];
/// What a person opens with a program. Players and editors that draw like games open these too.
const OPENED: [&str; 40] = [
    "txt", "md", "pdf", "rtf", "doc", "docx", "odt", "xls", "xlsx", "csv", "ppt", "pptx", "htm", "html", "epub", "png",
    "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff", "svg", "psd", "ico", "mp3", "ogg", "wav", "flac", "m4a", "mid",
    "mp4", "mkv", "avi", "mov", "webm", "wmv", "mpg", "m3u",
];
/// So many files of one kind make a folder the place for that kind.
const COLLECTION: usize = 2;

/// The program something is dropped on.
#[derive(Clone, Copy, Debug)]
pub struct Receiver<'a> {
    pub program: &'a Path,
    /// See [`root_of`].
    pub root: &'a Path,
    pub title: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub from: PathBuf,
    /// Below the root, in the spelling of the folders and files that are there.
    pub to: PathBuf,
    pub replaces: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Addition {
    /// To be run for this program.
    Installer(PathBuf),
    /// Nothing but Microsoft's installers for what programs need.
    Components(Vec<Redistributable>),
    Files(Vec<Placed>),
    /// Another build of the same program, with its versions as far as they are known.
    Build {
        files: Vec<Placed>,
        /// Below the root: what starts it from now on.
        program: PathBuf,
        from: String,
        to: String,
    },
    /// Libraries for other programs, and which. Nothing of the rest is of use then.
    Unfit(Vec<(PathBuf, Vec<Arch>)>),
    /// Clearly another program, and the file that starts it.
    NewProgram(PathBuf),
    /// One file that is no part of a program: something to open with it.
    Document(PathBuf),
    /// Only the person knows.
    Unclear,
    /// An archive or a disc image. What is in it can be sorted once it is unpacked or mounted.
    Packed(PathBuf),
}

/// The folder with everything of the program, for one in a bottle. `drive` is the Mac folder that is `C:`. Folders that
/// Windows keeps for all programs are never the answer, unless the program itself lies in one.
pub fn root_of(program: &Path, drive: &Path) -> PathBuf {
    let own = program.parent().unwrap_or(drive);
    let is_shared = |folder: &Path| {
        let name = name_of(folder).to_lowercase();
        !folder.starts_with(drive) || folder == drive || SHARED.contains(&name.as_str())
    };
    let inner = |folder: &&Path| is_inner_folder(name_of(folder));
    let above = own
        .ancestors()
        .find(|folder| !inner(folder))
        .filter(|folder| !is_shared(folder));
    let Some(root) = above else { return own.to_owned() };
    // Unreal Engine lies beside the folder of the game.
    let around = root
        .parent()
        .filter(|around| !is_shared(around) && around.join("Engine").is_dir());
    around.unwrap_or(root).to_owned()
}

/// Sorts what was dropped. The same for the files themselves and for a copy of them.
pub fn sort_addition(dropped: &[PathBuf], to: &Receiver) -> Result<Addition> {
    let to = Program::of(to)?;
    match dropped {
        [folder] if folder.is_dir() => sort_folder(folder, &to),
        [file] => sort_file(file, &to),
        several => sort_several(several, &to),
    }
}

/// The same when the person has said that it belongs to the program: only [`Addition::Files`], [`Addition::Unfit`] or, for an
/// archive alone, [`Addition::Packed`].
pub fn as_files(dropped: &[PathBuf], to: &Receiver) -> Result<Addition> {
    let to = Program::of(to)?;
    if let [only] = dropped
        && only.is_file()
    {
        match oc_inspect::inspect(only) {
            Ok(found) if matches!(found.kind, FileKind::Zip { .. } | FileKind::Disc { .. }) => {
                return Ok(Addition::Packed(only.clone()));
            }
            Err(e) if is_damaged(&e) => return Err(e),
            _ => {}
        }
    }
    place_all(dropped, &to)
}

struct Program<'a> {
    /// The file that runs in the end, not a batch file.
    file: PathBuf,
    root: &'a Path,
    title: &'a str,
    pe: PeInfo,
    /// Files and folders below the root, by lower-case path.
    there: BTreeMap<String, PathBuf>,
}

impl<'a> Program<'a> {
    fn of(to: &Receiver<'a>) -> Result<Self> {
        let file = oc_inspect::batch_program(to.program).unwrap_or_else(|| to.program.to_owned());
        let mut there = BTreeMap::new();
        for path in walk(to.root, MAX_DEPTH, |_| true)? {
            let Ok(relative) = path.strip_prefix(to.root) else {
                continue;
            };
            for part in relative.ancestors().filter(|part| !part.as_os_str().is_empty()) {
                there.entry(key(part)).or_insert_with(|| part.to_owned());
            }
        }
        Ok(Self {
            pe: oc_inspect::pe_info(&file)?,
            file,
            root: to.root,
            title: to.title,
            there,
        })
    }

    /// Of the program file, below the root.
    fn relative(&self) -> &Path {
        self.file
            .strip_prefix(self.root)
            .unwrap_or(Path::new(name_of(&self.file)))
    }

    fn own_folder(&self) -> &Path {
        self.relative().parent().unwrap_or(Path::new(""))
    }

    /// `relative` in the spelling of what is there.
    fn placed(&self, from: &Path, relative: &Path) -> Placed {
        let known = relative
            .ancestors()
            .find_map(|part| Some((part, self.there.get(&key(part))?)));
        let to = match known {
            Some((part, there)) => match relative.strip_prefix(part) {
                Ok(rest) if !rest.as_os_str().is_empty() => there.join(rest),
                _ => there.clone(),
            },
            None => relative.to_owned(),
        };
        Placed {
            from: from.to_owned(),
            to,
            replaces: self.there.contains_key(&key(relative)),
        }
    }

    /// Does this file bear the name of the program, or that of another version of it?
    fn is_build(&self, file: &Path, pe: &PeInfo) -> bool {
        let product = |pe: &PeInfo| words(&pe.version.product);
        let (own, theirs) = (product(&self.pe), product(pe));
        if !own.is_empty() && !theirs.is_empty() && own != theirs {
            return false;
        }
        let (old, new) = (stem_of(&self.file), stem_of(file));
        let is_same_name = words(old) == words(new) && !words(old).is_empty() || is_same_but_for_variant(old, new);
        old.eq_ignore_ascii_case(new) || is_same_name && !own.is_empty() && own == theirs
    }

    /// Made for this program? The same maker is enough only when one of them does not say what it is.
    fn is_related(&self, pe: &PeInfo) -> bool {
        let (own, theirs) = (&self.pe.version, &pe.version);
        let product = words(&theirs.product);
        let names = [words(&own.product), words(self.title)];
        let mut names = names.iter().filter(|name| !name.is_empty());
        if names.any(|name| product.contains(name.as_str())) {
            return true;
        }
        let maker = words(&own.company);
        let is_silent = product.is_empty() || words(&own.product).is_empty();
        is_silent && !maker.is_empty() && maker == words(&theirs.company)
    }
}

fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn is_packed(file: &Path) -> bool {
    let kind = oc_inspect::inspect(file).map(|found| found.kind);
    matches!(kind, Ok(FileKind::Zip { .. } | FileKind::Disc { .. }))
}

fn is_library(file: &Path) -> bool {
    oc_inspect::pe_info(file).is_ok_and(|pe| pe.is_dll)
}

/// An archive or disc that cannot be opened: as it is it helps no program.
fn is_damaged(e: &OcError) -> bool {
    matches!(e.code, Code::ArchiveUnreadable | Code::DiscUnreadable)
}

fn sort_file(file: &Path, to: &Program) -> Result<Addition> {
    if let Ok(Some(found)) = redistributable(file) {
        return Ok(Addition::Components(vec![found]));
    }
    if is_library(file) {
        return place_all(&[file.to_owned()], to);
    }
    let found = match oc_inspect::inspect(file) {
        Ok(found) => found,
        Err(e) if is_damaged(&e) => return Err(e),
        // Games open no documents: a file of a kind that nobody knows is more likely to be a part of one.
        Err(_) if !has_extension(file, &OPENED) && is_game(&to.file) => return Ok(Addition::Unclear),
        Err(_) => return Ok(Addition::Document(file.to_owned())),
    };
    Ok(match found.kind {
        FileKind::Zip { .. } | FileKind::Disc { .. } => Addition::Packed(file.to_owned()),
        FileKind::Program(pe) if to.is_build(file, &pe) => {
            build(file, &pe, file.parent().unwrap_or(file), vec![file.to_owned()], to)
        }
        // The program itself may be called "Setup" as well.
        FileKind::Installer { pe: Some(pe), .. }
            if key(Path::new(name_of(file))) == key(Path::new(name_of(&to.file))) =>
        {
            build(file, &pe, file.parent().unwrap_or(file), vec![file.to_owned()], to)
        }
        FileKind::Installer { .. } => Addition::Installer(file.to_owned()),
        FileKind::Program(pe) if to.is_related(&pe) || !named(to, name_of(file)).is_empty() => {
            return place_all(&[file.to_owned()], to);
        }
        FileKind::Program(_) | FileKind::Folder => Addition::Unclear,
    })
}

fn sort_folder(folder: &Path, to: &Program) -> Result<Addition> {
    let files = walk(folder, MAX_DEPTH, |_| true)?;
    // Another build of the program, wherever it lies in the folder: the one whose place is most like that of the program.
    let builds = files.iter().filter(|file| has_extension(file, &["exe"]));
    let builds = builds.filter_map(|file| {
        let pe = oc_inspect::pe_info(file).ok().filter(|pe| !pe.is_dll)?;
        to.is_build(file, &pe).then_some((file, pe))
    });
    let likeness = |file: &Path, pe: &PeInfo| {
        let is_same_name = name_of(file).eq_ignore_ascii_case(name_of(&to.file));
        (is_same_name, common_end(file, &to.file), pe.arch == to.pe.arch)
    };
    if let Some((file, pe)) = builds.max_by_key(|(file, pe)| likeness(file, pe)) {
        let (file, pe) = (file.clone(), pe);
        return Ok(build(&file, &pe, folder, files, to));
    }
    let choice = match oc_inspect::inspect(folder)?.kind {
        FileKind::Disc { start: Some(start) } => Choice::One(start),
        _ => choose_program(folder, "")?,
    };
    let chosen = match choice {
        Choice::Components(found) => return Ok(Addition::Components(found)),
        Choice::One(file) => {
            let found = oc_inspect::inspect(&file)?;
            if matches!(found.kind, FileKind::Installer { .. }) {
                return Ok(Addition::Installer(file));
            }
            Some(found)
        }
        // Several programs may be meant. If they are no parts of this one, the first stands for them.
        Choice::Ask(files) => files
            .first()
            .and_then(|file| oc_inspect::inspect(file).ok())
            .filter(|found| matches!(found.kind, FileKind::Program(_))),
        Choice::None => None,
    };
    let has_programs = files
        .iter()
        .any(|file| has_extension(file, &["exe"]) && !is_library(file));
    let place = best_place(folder, &files, to);
    if let Some(program) = &chosen
        && !matches!(&program.kind, FileKind::Program(pe) if to.is_related(pe))
    {
        // With files of its own beside it, or in a folder of its own name, it is all there.
        let mut around = program.path.ancestors().skip(1).take_while(|f| f.starts_with(folder));
        let own_name = words(stem_of(&program.path));
        let is_named_so = !own_name.is_empty() && around.any(|around| words(name_of(around)) == own_name);
        if !program.companions.is_empty() || is_named_so {
            return Ok(Addition::NewProgram(program.path.clone()));
        }
        if !place.as_ref().is_some_and(|place| place.is_telling) {
            return Ok(Addition::Unclear);
        }
    }
    if place.is_none() && has_programs {
        return Ok(Addition::Unclear);
    }
    let sorted = place_all(&[folder.to_owned()], to)?;
    let replaces_program = |files: &[Placed]| files.iter().any(|placed| placed.to == to.relative());
    Ok(match sorted {
        Addition::Files(files) if replaces_program(&files) => Addition::Unclear,
        sorted => sorted,
    })
}

fn sort_several(dropped: &[PathBuf], to: &Program) -> Result<Addition> {
    let components: Vec<_> = dropped
        .iter()
        .filter_map(|file| redistributable(file).ok().flatten())
        .collect();
    if !components.is_empty() && components.len() == dropped.len() {
        return Ok(Addition::Components(components));
    }
    // An installer with the parts it needs.
    let (mut installers, mut programs) = (vec![], vec![]);
    for file in dropped.iter().filter(|file| file.is_file() && !is_library(file)) {
        match oc_inspect::inspect(file) {
            Ok(found) if matches!(found.kind, FileKind::Installer { .. }) => installers.push(found),
            Ok(Inspection {
                kind: FileKind::Program(pe),
                ..
            }) => programs.push((file, pe)),
            _ => {}
        }
    }
    if let [installer] = installers.as_slice() {
        let is_part = |file: &PathBuf| *file == installer.path || installer.companions.contains(file);
        if dropped.iter().all(is_part) {
            return Ok(Addition::Installer(installer.path.clone()));
        }
    }
    if !installers.is_empty() || dropped.iter().any(|file| file.is_file() && is_packed(file)) {
        return Ok(Addition::Unclear);
    }
    if let Some((file, pe)) = programs.iter().find(|(file, pe)| to.is_build(file, pe)) {
        let mut files = vec![];
        for dropped in dropped {
            match dropped.is_dir() {
                true => files.extend(walk(dropped, MAX_DEPTH, |_| true)?),
                false => files.push(dropped.clone()),
            }
        }
        return Ok(build(file, pe, file.parent().unwrap_or(file), files, to));
    }
    let is_known = |(file, pe): &(&PathBuf, PeInfo)| to.is_related(pe) || !named(to, name_of(file)).is_empty();
    if !programs.iter().all(is_known) {
        return Ok(Addition::Unclear);
    }
    place_all(dropped, to)
}

/// How many parts at the end of two paths are the same.
fn common_end(a: &Path, b: &Path) -> usize {
    let pairs = a.iter().rev().zip(b.iter().rev());
    pairs
        .take_while(|(a, b)| a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()))
        .count()
}

/// `new` takes the place of the program, and everything around it lies as it does there.
fn build(new: &Path, pe: &PeInfo, given: &Path, files: Vec<PathBuf>, to: &Program) -> Addition {
    let old = to.relative();
    let (new_folder, old_folder) = (new.parent().unwrap_or(given), to.own_folder());
    // `New/bin/Game.exe` for `bin/Game.exe`: then `New` is what lies in the root.
    let given_depth = new_folder.strip_prefix(given).map_or(0, |inside| inside.iter().count());
    let shared = common_end(new_folder, old_folder).min(given_depth);
    let up = |folder: &Path| folder.ancestors().nth(shared).unwrap_or(folder).to_owned();
    let (from, into) = (up(new_folder), up(old_folder));
    let placed = files.iter().filter_map(|file| {
        let relative = file.strip_prefix(&from).ok()?;
        Some(to.placed(file, &into.join(relative)))
    });
    let program = to.placed(new, &old.with_file_name(name_of(new))).to;
    Addition::Build {
        files: placed.collect(),
        program,
        from: to.pe.version.version.clone(),
        to: pe.version.version.clone(),
    }
}

/// Where a dropped folder fits into the program.
struct Place {
    /// What of the folder is laid on `into`.
    from: PathBuf,
    /// Below the root.
    into: PathBuf,
    /// They have more in common than what most programs have.
    is_telling: bool,
}

/// The place where most of the folder's files and folders are there already. None when nothing is.
fn best_place(folder: &Path, files: &[PathBuf], to: &Program) -> Option<Place> {
    // The folder itself, what is in it, and what is in one that is alone in it.
    let starts = wrapped(folder);
    let own_name = name_of(folder).to_lowercase();
    let same_name = to.there.iter().filter(|(key, path)| {
        Path::new(key.as_str())
            .file_name()
            .is_some_and(|name| name.to_string_lossy() == own_name)
            && to.root.join(path).is_dir()
    });
    let mut places: Vec<(PathBuf, PathBuf, bool)> = same_name
        .map(|(_, path)| (folder.to_owned(), path.clone(), true))
        .collect();
    for from in starts {
        for into in [Path::new(""), to.own_folder()] {
            places.push((from.clone(), into.to_owned(), false));
        }
    }
    let score = |(from, into, by_name): &(PathBuf, PathBuf, bool)| {
        let mut found = BTreeSet::new();
        let mut count = usize::from(*by_name);
        let mut is_telling = *by_name && !GENERAL_FOLDERS.contains(&own_name.as_str());
        for file in files {
            let Ok(relative) = file.strip_prefix(from) else {
                continue;
            };
            // A file with the name of the program says nothing: another build of it has been looked for already.
            let is_there = |part: &Path| {
                let place = key(&into.join(part));
                to.there.contains_key(&place) && place != key(to.relative())
            };
            let is_known = is_there(relative);
            count += usize::from(is_known);
            is_telling |= is_known && tells(relative);
            let first = relative.iter().next().map(Path::new).filter(|first| is_there(first));
            found.extend(first.map(key));
        }
        is_telling |= found
            .iter()
            .any(|name| tells(Path::new(name)) && !GENERAL_FOLDERS.contains(&name.as_str()));
        (count + found.len(), is_telling)
    };
    let scored = places.into_iter().map(|place| (score(&place), place));
    // Of equal ones the first.
    let best = scored.min_by_key(|((count, _), _)| Reverse(*count))?;
    let ((count, is_telling), (from, into, _)) = best;
    (count > 0).then_some(Place { from, into, is_telling })
}

/// Do two programs that both have this file or folder belong together? Not when it is of an engine, a library, or something
/// like a readme.
fn tells(relative: &Path) -> bool {
    let first = relative
        .iter()
        .next()
        .map(|first| key(Path::new(first)))
        .unwrap_or_default();
    let is_at_top = relative.iter().count() == 1;
    let is_general = is_at_top && GENERAL_FILES.contains(&stem_of(Path::new(&first)));
    !OF_ENGINES.contains(&first.as_str()) && !is_general && !has_extension(relative, &["dll"])
}

/// The folder, the one that is alone in it, and so on.
fn wrapped(folder: &Path) -> Vec<PathBuf> {
    std::iter::successors(Some(folder.to_owned()), |folder| only_folder(folder)).collect()
}

/// The one folder in a folder that holds nothing else.
fn only_folder(folder: &Path) -> Option<PathBuf> {
    let mut entries = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|name| !crate::is_mac_clutter(name)));
    let first = entries
        .next()
        .filter(|e| e.file_type().is_ok_and(|kind| kind.is_dir()))?;
    entries.next().is_none().then(|| first.path())
}

/// Files of this name below the root.
fn named<'a>(to: &'a Program, name: &str) -> Vec<&'a PathBuf> {
    let name = name.to_lowercase();
    let mut found: Vec<&PathBuf> = to
        .there
        .values()
        .filter(|path| name_of(path).to_lowercase() == name && to.root.join(path).is_file())
        .collect();
    found.sort_by_key(|path| (path.parent() != Some(to.own_folder()), path.iter().count()));
    found
}

fn place_all(dropped: &[PathBuf], to: &Program) -> Result<Addition> {
    let (mut placed, mut unfit) = (vec![], vec![]);
    let mut loose = vec![];
    for path in dropped {
        if !path.is_dir() {
            loose.push(path.clone());
            continue;
        }
        let files = walk(path, MAX_DEPTH, |_| true)?;
        if let Some(place) = best_place(path, &files, to) {
            for file in &files {
                let Ok(relative) = file.strip_prefix(&place.from) else {
                    continue;
                };
                let placed_file = to.placed(file, &place.into.join(relative));
                let made_for = made_for(file).ok().filter(|_| is_library(file)).unwrap_or_default();
                let is_beside = placed_file.to.parent() == Some(to.own_folder());
                match is_beside && !made_for.is_empty() && !made_for.contains(&to.pe.arch) {
                    true => unfit.push((file.clone(), made_for)),
                    false => placed.push(placed_file),
                }
            }
        } else if files.iter().all(|file| is_library(file) || is_text(file)) {
            loose.extend(files.into_iter().filter(|file| is_library(file)));
        } else {
            // A library is of use only beside the program. So a folder with one in it is only a wrapping.
            let inner = wrapped(path).pop().unwrap_or_else(|| path.clone());
            let is_direct = |file: &&PathBuf| file.parent() == Some(&inner) && has_extension(file, &["exe", "dll"]);
            let (direct, files): (Vec<&PathBuf>, Vec<_>) = files.iter().partition(is_direct);
            let around = if direct.is_empty() {
                path.parent().unwrap_or(path)
            } else {
                &inner
            };
            loose.extend(direct.into_iter().cloned());
            let inside = files
                .iter()
                .filter_map(|file| Some((file, file.strip_prefix(around).ok()?)));
            placed.extend(inside.map(|(file, relative)| to.placed(file, &to.own_folder().join(relative))));
        }
    }
    // The same library may be there for several kinds of programs.
    let mut by_name: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for file in loose {
        by_name.entry(name_of(&file).to_lowercase()).or_default().push(file);
    }
    for files in by_name.into_values() {
        let mut others = vec![];
        let mut is_placed = false;
        for file in &files {
            match place_file(file, to)? {
                Ok(place) if !is_placed => {
                    placed.push(place);
                    is_placed = true;
                }
                Ok(_) => {}
                Err(made_for) => others.push((file.clone(), made_for)),
            }
        }
        if !is_placed {
            unfit.extend(others);
        }
    }
    Ok(if unfit.is_empty() {
        Addition::Files(placed)
    } else {
        Addition::Unfit(unfit)
    })
}

fn is_text(file: &Path) -> bool {
    has_extension(file, &["txt", "md", "url", "htm", "html", "rtf", "pdf", "nfo"])
}

/// Where one file belongs. For a library that the program cannot load, the kinds of programs that can.
fn place_file(file: &Path, to: &Program) -> Result<std::result::Result<Placed, Vec<Arch>>> {
    let name = name_of(file);
    let made_for_whom = made_for(file).ok().filter(|_| is_library(file));
    let known = named(to, name);
    if let Some(ours) = made_for_whom {
        // One in a folder for other programs may be exchanged as well, as long as the new one is for the same.
        let theirs = |path: &&&PathBuf| {
            let theirs = made_for(&to.root.join(path)).unwrap_or_default();
            theirs.iter().any(|arch| ours.contains(arch))
        };
        let place = match known.iter().find(theirs) {
            Some(path) => path.to_path_buf(),
            None if ours.contains(&to.pe.arch) => to.own_folder().join(name),
            None => return Ok(Err(ours)),
        };
        return Ok(Ok(to.placed(file, &place)));
    }
    let place = match known.first() {
        Some(path) => path.to_path_buf(),
        None => collection_for(file, to).unwrap_or(to.own_folder()).join(name),
    };
    Ok(Ok(to.placed(file, &place)))
}

/// The only folder of the program that holds several files of this kind, unless some lie beside the program.
fn collection_for<'a>(file: &Path, to: &'a Program) -> Option<&'a Path> {
    let kind = file.extension()?.to_str()?;
    let mut folders: BTreeMap<&Path, usize> = BTreeMap::new();
    for path in to.there.values().filter(|path| has_extension(path, &[kind])) {
        *folders.entry(path.parent()?).or_default() += 1;
    }
    if folders.contains_key(to.own_folder()) {
        return None;
    }
    let mut collections = folders.into_iter().filter(|(_, count)| *count >= COLLECTION);
    let (folder, _) = collections.next()?;
    collections.next().is_none().then_some(folder)
}

#[cfg(test)]
mod tests;
