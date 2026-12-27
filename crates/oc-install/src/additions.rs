//! Files that come into a program's folder later: a missing DLL, a mod, a newer build. And taking them out again.
//!
//! `bottle.toml` has a summary of each addition, for the interface and the rules. The list of its files, and what they have
//! replaced, lie in the tree itself, in `additions/<id>/` beside the drive. So they belong to the same restore point as the
//! files, and every copy of the tree has them.
//!
//! Three things are never replaced by loose files, and only the first by a newer build: what the program brought, what it or
//! the person has changed since, and what was added before. Whatever stays for that reason is reported.
//!
//! Programs can write into the tree, so the lists are untrusted: every path in them is checked, and none leads out of the
//! drive or into Windows' folder.

use crate::folders::{drive_c, files_below};
use oc_bottles::{
    addition_folder, if_there,
    safe_fs::{self, Kind, Metadata, is_plain_name},
    saves::{self, Wins},
};
use oc_model::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

const LIST: &str = "files.toml";
/// Enough for the list of the largest game.
const LIST_LIMIT: u64 = 64 << 20;
/// Files of programs. Nobody's settings are in them.
const PROGRAM_FILES: [&str; 6] = ["exe", "dll", "sys", "ocx", "com", "drv"];

/// A file on its way into the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    /// Ours to move.
    pub from: PathBuf,
    /// Below `drive_c`.
    pub to: PathBuf,
}

#[derive(Clone, Copy)]
pub(crate) enum Mode<'a> {
    /// The program's own files stay.
    Files,
    /// Another build of the program: only what is the person's stays. It cannot be taken out again, so nothing it replaces is
    /// kept.
    Build(Persons<'a>),
}
/// What tells the person's files from those of the build before.
#[derive(Clone, Copy)]
pub(crate) struct Persons<'a> {
    /// Seconds since 1970, when that build was in place. What is newer was changed by the program.
    pub since: u64,
    /// Files that came back from an earlier copy, below `drive_c` and in lower case.
    pub brought_back: &'a BTreeSet<String>,
    /// Keeps a copy of a file that gives way to that of the build all the same, by its path below `drive_c`.
    pub set_aside: &'a dyn Fn(&Path) -> Result<()>,
}

/// What became of the files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Put {
    pub files: u32,
    pub size: u64,
    /// Below `drive_c`: were there and stay as they are.
    pub kept: Vec<PathBuf>,
    /// DLLs that now lie in the tree, below `drive_c`.
    pub dlls: Vec<PathBuf>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct List {
    schema: u32,
    /// Folders that were made for the files, the outer ones first.
    #[serde(default)]
    folders: Vec<String>,
    /// Of a build: what the program had changed by then, so that the next build leaves it as well.
    #[serde(default)]
    own: Vec<String>,
    #[serde(default, rename = "file")]
    files: Vec<Added>,
}
/// The place in the list is the number under which what it replaced is kept.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Added {
    /// Below `drive_c`, with `/`.
    path: String,
    size: u64,
    modified: u64,
    /// Was there a file of an earlier addition, or of a newer build?
    #[serde(default)]
    replaced: bool,
}

/// All additions of a tree, the oldest first.
struct Layers {
    tree: PathBuf,
    drive: PathBuf,
    lists: Vec<(AdditionId, List)>,
    /// Where each file is listed, by its path in lower case: place of the addition and number in it, the oldest first.
    files: BTreeMap<String, Vec<(usize, usize)>>,
}

impl Layers {
    fn read(tree: &Path, additions: &[AdditionId]) -> Result<Self> {
        let mut layers = Self {
            drive: drive_c(tree),
            tree: tree.to_owned(),
            lists: Vec::new(),
            files: BTreeMap::new(),
        };
        for id in additions {
            // Components and installers have no list.
            let Some(list) = if_there(read_list(&layers.folder(*id)))? else {
                continue;
            };
            for (number, file) in list.files.iter().enumerate() {
                let places = layers.files.entry(file.path.to_lowercase()).or_default();
                places.push((layers.lists.len(), number));
            }
            layers.lists.push((*id, list));
        }
        Ok(layers)
    }

    fn folder(&self, id: AdditionId) -> PathBuf {
        addition_folder(&self.tree, id)
    }
    /// Where the file is kept that this one replaced.
    fn replaced(&self, (list, number): (usize, usize)) -> PathBuf {
        self.folder(self.lists[list].0).join(number.to_string())
    }
    fn entry(&mut self, (list, number): (usize, usize)) -> &mut Added {
        &mut self.lists[list].1.files[number]
    }
    /// The last addition of this file, when what is there now is still what was added.
    fn on_top(&self, path: &str, there: Metadata) -> Option<(usize, usize)> {
        let at = *self.files.get(&path.to_lowercase())?.last()?;
        is_as_added(&self.lists[at.0].1.files[at.1], there).then_some(at)
    }

    fn save(&self) -> Result<()> {
        for (id, list) in &self.lists {
            write_list(&self.folder(*id), list)?;
        }
        Ok(())
    }
}

fn is_as_added(file: &Added, there: Metadata) -> bool {
    there.kind == Kind::File && (there.size, there.modified) == (file.size, file.modified)
}

/// Moves files into the tree. `before` are the additions it has, the oldest first; `folder` is the program's own, below
/// `drive_c`. The caller throws the tree away when this fails.
pub(crate) fn put(
    tree: &Path,
    id: AdditionId,
    files: &[Placement],
    mode: Mode<'_>,
    before: &[AdditionId],
    folder: &Path,
) -> Result<Put> {
    let mut layers = Layers::read(tree, before)?;
    let mut list = List {
        schema: 1,
        ..List::default()
    };
    let own = match mode {
        Mode::Files => BTreeSet::new(),
        Mode::Build(persons) => persons_files(&layers, folder, &persons)?,
    };
    let newest_other = newest_that_is_no_save(files, folder)?;
    list.own = own.iter().cloned().collect();
    let store = layers.folder(id);
    safe_fs::create_dir_all(&store)?;

    let mut put = Put::default();
    let mut made = BTreeSet::new();
    for Placement { from, to } in files {
        let path = checked(to)?;
        let target = layers.drive.join(to);
        let there = safe_fs::metadata(&target)?;
        // The lists have the names as they are on the disk, which takes "ö" in one letter or two for the same.
        let known = match there {
            Some(there) if there.kind == Kind::File => spelled(&layers.drive, &target)?,
            _ => path.clone(),
        };
        // A file and a folder of one name: the program knows better which of them it needs.
        if there.is_some_and(|t| t.kind != Kind::File) {
            put.kept.push(to.clone());
            continue;
        }
        let mut replaced = false;
        if let Some(there) = there {
            if is_same(from, &target)? {
                continue;
            }
            let earlier = layers.on_top(&known, there);
            match mode {
                Mode::Files if earlier.is_none() => {
                    put.kept.push(to.clone());
                    continue;
                }
                Mode::Files => {
                    safe_fs::rename(&target, &store.join(list.files.len().to_string()))?;
                    replaced = true;
                }
                Mode::Build(_) if earlier.is_some() => {
                    // It comes to light when the last of the additions is taken out.
                    let first = layers.files[&known.to_lowercase()][0];
                    let hidden = layers.replaced(first);
                    safe_fs::remove(&hidden)?;
                    safe_fs::rename(from, &hidden)?;
                    layers.entry(first).replaced = true;
                    put.kept.push(to.clone());
                    continue;
                }
                Mode::Build(persons) if own.contains(&known.to_lowercase()) => {
                    let new = safe_fs::metadata(from)?.unwrap_or(there);
                    if saves::wins(below(to, folder), there, new, newest_other) == Wins::Persons {
                        put.kept.push(to.clone());
                        continue;
                    }
                    (persons.set_aside)(to)?;
                    safe_fs::remove(&target)?;
                }
                Mode::Build(_) => safe_fs::remove(&target)?,
            }
        }
        make_folders(&layers.drive, to, &mut made)?;
        safe_fs::rename(from, &target)?;
        let added = not_newer_than_now(&target)?;
        put.files = put.files.saturating_add(1);
        put.size += added.size;
        if has_ending(to, &["dll"]) {
            put.dlls.push(to.clone());
        }
        if matches!(mode, Mode::Files) {
            list.files.push(Added {
                path,
                size: added.size,
                modified: added.modified,
                replaced,
            });
        }
    }
    if matches!(mode, Mode::Files) {
        list.folders = made.into_iter().collect();
    }
    write_list(&store, &list)?;
    layers.save()?;
    Ok(put)
}

/// Would nothing change if these files were put in with `Mode::Files`? Then those of the program that are in their way.
pub(crate) fn all_kept(
    tree: &Path,
    files: impl IntoIterator<Item = Placement>,
    before: &[AdditionId],
) -> Result<Option<Vec<PathBuf>>> {
    let layers = Layers::read(tree, before)?;
    let mut kept = Vec::new();
    for Placement { from, to } in files {
        let target = layers.drive.join(&to);
        let Some(there) = safe_fs::metadata(&target)? else {
            return Ok(None);
        };
        if there.kind == Kind::File {
            if is_same(&from, &target)? {
                continue;
            }
            if layers.on_top(&spelled(&layers.drive, &target)?, there).is_some() {
                return Ok(None);
            }
        }
        kept.push(to);
    }
    Ok(Some(kept))
}

/// Takes additions out and gives back what they had replaced. `all` are those of the tree, the oldest first. Returns the files
/// that stay because they are no longer what was added.
pub(crate) fn take_out(tree: &Path, all: &[AdditionId], out: &[AdditionId]) -> Result<Vec<PathBuf>> {
    let mut layers = Layers::read(tree, all)?;
    let mut kept = Vec::new();
    for at in (0..layers.lists.len()).rev() {
        let id = layers.lists[at].0;
        if !out.contains(&id) {
            continue;
        }
        for number in 0..layers.lists[at].1.files.len() {
            let file = layers.lists[at].1.files[number].clone();
            let below = layers.replaced((at, number));
            let key = file.path.to_lowercase();
            let places = layers.files.get_mut(&key).expect("every listed file has a place");
            let mine = places
                .iter()
                .position(|p| *p == (at, number))
                .expect("it is one of them");
            places.remove(mine);
            // One that came later lies on top of this one, and has kept it.
            let place = match places.get(mine).copied() {
                Some(later) => {
                    layers.entry(later).replaced = file.replaced;
                    layers.replaced(later)
                }
                None => {
                    let target = layers.drive.join(checked(Path::new(&file.path))?);
                    match safe_fs::metadata(&target)? {
                        Some(there) if !is_as_added(&file, there) => {
                            kept.push(file.path.into());
                            continue;
                        }
                        // Somebody has deleted it. What it replaced comes back all the same.
                        _ => target,
                    }
                }
            };
            safe_fs::remove(&place)?;
            if file.replaced {
                if let Some(parent) = place.parent() {
                    safe_fs::create_dir_all(parent)?;
                }
                safe_fs::rename(&below, &place)?;
            }
        }
        for folder in layers.lists[at].1.folders.iter().rev() {
            safe_fs::remove_empty_folder(&layers.drive.join(checked(Path::new(folder))?))?;
        }
        layers.lists[at].1.files.clear();
    }
    layers.lists.retain(|(id, _)| !out.contains(id));
    layers.save()?;
    for id in out {
        safe_fs::remove_tree(&layers.folder(*id))?;
    }
    Ok(kept)
}

/// Forgets lists that nobody needs any more. The files stay.
pub(crate) fn forget(tree: &Path, additions: &[AdditionId]) -> Result<()> {
    additions
        .iter()
        .try_for_each(|id| safe_fs::remove_tree(&addition_folder(tree, *id)))
}

/// The files of an addition as Windows paths. Empty when it has no list.
pub(crate) fn files_of(tree: &Path, id: AdditionId) -> Result<Vec<String>> {
    let list = if_there(read_list(&addition_folder(tree, id)))?.unwrap_or_default();
    let mut files: Vec<String> = list.files.iter().map(|f| windows(Path::new(&f.path))).collect();
    files.sort_by_key(|file| file.to_lowercase());
    Ok(files)
}

/// `C:\…` for a path below `drive_c`.
pub(crate) fn windows(path: &Path) -> String {
    format!("C:\\{}", path.to_string_lossy().replace('/', "\\"))
}

/// Files in the program's folder that are the person's, in lower case: written by the program since it came, saves by their
/// names, and what was found to be so before.
fn persons_files(layers: &Layers, folder: &Path, persons: &Persons<'_>) -> Result<BTreeSet<String>> {
    let known = layers.lists.iter().flat_map(|(_, list)| &list.own);
    let known: BTreeSet<&str> = known.chain(persons.brought_back).map(String::as_str).collect();
    let mut changed = BTreeSet::new();
    for file in files_below(&layers.drive.join(folder), usize::MAX, usize::MAX)? {
        if has_ending(&file, &PROGRAM_FILES) {
            continue;
        }
        let is_save = saves::is_save(&file);
        let file = folder.join(file);
        let (Some(there), Some(text)) = (safe_fs::metadata(&layers.drive.join(&file))?, file.to_str()) else {
            continue;
        };
        let name = text.to_lowercase();
        if is_save || there.modified > persons.since || known.contains(name.as_str()) {
            changed.insert(name);
        }
    }
    Ok(changed)
}

/// The last change among those files of a build that hold no progress. A save that is newer was played with it.
fn newest_that_is_no_save(files: &[Placement], folder: &Path) -> Result<u64> {
    let mut newest = 0;
    for file in files.iter().filter(|f| !saves::is_save(below(&f.to, folder))) {
        newest = newest.max(safe_fs::metadata(&file.from)?.map_or(0, |m| m.modified));
    }
    Ok(newest)
}

/// Its place in the program's folder, whose own name says nothing.
fn below<'a>(file: &'a Path, folder: &Path) -> &'a Path {
    file.strip_prefix(folder).unwrap_or(file)
}

/// A path on the drive that files may be put at, with `/`.
fn checked(path: &Path) -> Result<String> {
    let parts: Option<Vec<&str>> = path.iter().map(|p| p.to_str().filter(|n| is_plain_name(n))).collect();
    let parts = parts.filter(|p| {
        let is = |name: &str| p.first().is_some_and(|first| first.eq_ignore_ascii_case(name));
        p.len() > 1 && !is("windows") && !is("opencross")
    });
    parts.map(|p| p.join("/")).ok_or_else(|| {
        OcError::new(
            Code::BadData,
            format!("nothing can be added at {} of a drive", path.display()),
        )
        .with("file", path.to_string_lossy())
    })
}

/// The path of a file below the drive as the disk has it.
fn spelled(drive: &Path, file: &Path) -> Result<String> {
    let real = safe_fs::as_on_disk(file)?;
    let below = real.strip_prefix(drive).unwrap_or(&real);
    Ok(below.to_string_lossy().into_owned())
}

fn has_ending(path: &Path, endings: &[&str]) -> bool {
    path.extension()
        .is_some_and(|e| endings.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Makes the folders in which `file` lies, and notes those that were not there.
fn make_folders(drive: &Path, file: &Path, made: &mut BTreeSet<String>) -> Result<()> {
    let Some(parent) = file.parent() else { return Ok(()) };
    let folders: Vec<&Path> = parent.ancestors().filter(|p| !p.as_os_str().is_empty()).collect();
    for folder in folders.into_iter().rev() {
        let path = drive.join(folder);
        if safe_fs::metadata(&path)?.is_none() {
            made.insert(folder.to_string_lossy().into_owned());
        }
        safe_fs::create_dir_all(&path)?;
    }
    Ok(())
}

/// Archives know the time without its zone, and some hold any date. A file from the future would later look as if the program
/// had changed it.
pub(crate) fn not_newer_than_now(path: &Path) -> Result<Metadata> {
    let file = safe_fs::open_read(path)?;
    let failed = |e| crate::context::io_error("date", path, e);
    let now = SystemTime::now();
    if file.metadata().and_then(|m| m.modified()).map_err(failed)? > now {
        file.set_modified(now).map_err(failed)?;
    }
    safe_fs::metadata(path)?.ok_or_else(|| OcError::new(Code::Internal, format!("{} is gone", path.display())))
}

fn is_same(a: &Path, b: &Path) -> Result<bool> {
    let (mut one, mut two) = (safe_fs::open_read(a)?, safe_fs::open_read(b)?);
    let failed = |e| crate::context::io_error("compare", a, e);
    if one.metadata().map_err(failed)?.len() != two.metadata().map_err(failed)?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = (vec![0; 1 << 18], vec![0; 1 << 18]);
    loop {
        let n = one.read(&mut left).map_err(failed)?;
        if n == 0 {
            return Ok(true);
        }
        match two.read_exact(&mut right[..n]) {
            Ok(()) if left[..n] == right[..n] => {}
            Ok(()) => return Ok(false),
            Err(e) => return Err(failed(e)),
        }
    }
}

fn read_list(folder: &Path) -> Result<List> {
    let path = folder.join(LIST);
    let damaged = |why: String| {
        OcError::new(Code::BadData, format!("{}: {why}", path.display())).with("file", "The list of added files")
    };
    let text = String::from_utf8(safe_fs::read(&path, LIST_LIMIT)?).map_err(|e| damaged(e.to_string()))?;
    toml::from_str(&text).map_err(|e| damaged(e.message().to_owned()))
}

fn write_list(folder: &Path, list: &List) -> Result<()> {
    let path = folder.join(LIST);
    let text = toml::to_string(list).map_err(|e| OcError::new(Code::Internal, format!("{}: {e}", path.display())))?;
    let written = safe_fs::create(&path)?.write_all(text.as_bytes());
    written.map_err(|e| crate::context::io_error("write", &path, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &str = "Programs/Game";

    struct Bench {
        _folder: tempfile::TempDir,
        root: PathBuf,
        additions: Vec<AdditionId>,
    }
    impl Bench {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let root = folder.path().canonicalize().unwrap();
            let bench = Self {
                _folder: folder,
                root,
                additions: Vec::new(),
            };
            for (file, text) in [("game.exe", "1"), ("own.dll", "own 1"), ("settings.ini", "default")] {
                bench.write(&format!("tree/drive_c/{GAME}/{file}"), text, 100);
            }
            bench
        }
        fn write(&self, path: &str, text: &str, modified: u64) -> PathBuf {
            let path = self.root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            let time = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(modified);
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(time)
                .unwrap();
            path
        }
        fn build(&mut self, since: u64, files: &[(&str, &str)]) -> Put {
            let persons = Persons {
                since,
                brought_back: &BTreeSet::new(),
                set_aside: &|file| panic!("{} does not give way", file.display()),
            };
            self.put(Mode::Build(persons), files)
        }
        fn put(&mut self, mode: Mode<'_>, files: &[(&str, &str)]) -> Put {
            let files: Vec<Placement> = files
                .iter()
                .map(|(name, text)| Placement {
                    from: self.write(&format!("work/{name}"), text, 50),
                    to: Path::new(GAME).join(name),
                })
                .collect();
            let id = AdditionId::new();
            let put = put(
                &self.root.join("tree"),
                id,
                &files,
                mode,
                &self.additions,
                Path::new(GAME),
            )
            .unwrap();
            self.additions.push(id);
            put
        }
        fn take_out(&mut self, which: &[usize]) -> Vec<PathBuf> {
            let out: Vec<_> = which.iter().map(|i| self.additions[*i]).collect();
            let kept = take_out(&self.root.join("tree"), &self.additions, &out).unwrap();
            self.additions.retain(|id| !out.contains(id));
            kept
        }
        fn read(&self, name: &str) -> Option<String> {
            std::fs::read_to_string(self.root.join("tree/drive_c").join(GAME).join(name)).ok()
        }
        fn has(&self, name: &str, text: &str) {
            assert_eq!(self.read(name).as_deref(), Some(text), "{name}");
        }
    }
    fn in_game(name: &str) -> PathBuf {
        Path::new(GAME).join(name)
    }

    #[test]
    fn files_go_in_and_out_and_replace_nothing_of_the_program() {
        let mut b = Bench::new();
        let put = b.put(
            Mode::Files,
            &[("fmod.dll", "f"), ("own.dll", "other"), ("mods/a/x.pak", "x")],
        );
        assert_eq!((put.files, put.size), (2, 2));
        assert_eq!(
            (put.kept, put.dlls),
            (vec![in_game("own.dll")], vec![in_game("fmod.dll")])
        );
        b.has("own.dll", "own 1");
        b.has("mods/a/x.pak", "x");
        assert_eq!(
            files_of(&b.root.join("tree"), b.additions[0]).unwrap(),
            [r"C:\Programs\Game\fmod.dll", r"C:\Programs\Game\mods\a\x.pak"]
        );

        // The same once more adds nothing.
        assert_eq!(b.put(Mode::Files, &[("fmod.dll", "f")]).files, 0);

        assert_eq!(b.take_out(&[0]), Vec::<PathBuf>::new());
        assert_eq!((b.read("fmod.dll"), b.read("mods/a/x.pak")), (None, None));
        assert!(!b.root.join("tree/drive_c").join(GAME).join("mods").exists());
        b.has("game.exe", "1");
    }

    #[test]
    fn additions_lie_on_each_other_and_can_go_in_any_order() {
        for (first, second) in [(0, 0), (1, 0)] {
            let mut b = Bench::new();
            b.put(Mode::Files, &[("fmod.dll", "one"), ("a.txt", "a")]);
            b.put(Mode::Files, &[("FMOD.dll", "second")]);
            b.has("fmod.dll", "second");
            assert_eq!(b.take_out(&[first]), Vec::<PathBuf>::new());
            b.has("fmod.dll", if first == 0 { "second" } else { "one" });
            b.take_out(&[second]);
            assert_eq!(b.read("fmod.dll"), None);
        }
        let mut b = Bench::new();
        b.put(Mode::Files, &[("fmod.dll", "one")]);
        b.put(Mode::Files, &[("fmod.dll", "second")]);
        b.take_out(&[0, 1]);
        assert_eq!(b.read("fmod.dll"), None);
    }

    #[test]
    fn what_the_program_has_changed_stays_when_an_addition_goes() {
        let mut b = Bench::new();
        b.put(Mode::Files, &[("mod.ini", "volume=1"), ("mod.dll", "m")]);
        b.write(&format!("tree/drive_c/{GAME}/mod.ini"), "volume=7", 900);
        assert_eq!(b.take_out(&[0]), [in_game("mod.ini")]);
        b.has("mod.ini", "volume=7");
        assert_eq!(b.read("mod.dll"), None);
    }

    #[test]
    fn a_build_replaces_everything_but_what_is_the_persons() {
        let mut b = Bench::new();
        b.put(Mode::Files, &[("fmod.dll", "added")]);
        b.write(&format!("tree/drive_c/{GAME}/settings.ini"), "mine", 500);
        // An updater of the program itself wrote this one.
        b.write(&format!("tree/drive_c/{GAME}/own.dll"), "own 1.5", 500);
        b.write(&format!("tree/drive_c/{GAME}/save.dat"), "level 9", 500);
        let build = [
            ("game.exe", "2"),
            ("own.dll", "own 2"),
            ("settings.ini", "default 2"),
            ("fmod.dll", "from the build"),
            ("new.pak", "2"),
        ];
        let put = b.build(200, &build);
        assert_eq!(put.kept, [in_game("settings.ini"), in_game("fmod.dll")]);
        assert_eq!(put.files, 3);
        for (name, text) in [
            ("game.exe", "2"),
            ("own.dll", "own 2"),
            ("settings.ini", "mine"),
            ("fmod.dll", "added"),
            ("new.pak", "2"),
            ("save.dat", "level 9"),
        ] {
            b.has(name, text);
        }

        // The next one still knows whose settings these are, although they are older than the build before. It also brings a
        // file that until now only the program had written.
        let build = [("game.exe", "3"), ("settings.ini", "default 3"), ("save.dat", "empty")];
        let put = b.build(600, &build);
        assert_eq!(put.kept, [in_game("settings.ini"), in_game("save.dat")]);
        b.has("save.dat", "level 9");

        // Without the addition, the program has its own file again.
        b.take_out(&[0]);
        b.has("fmod.dll", "from the build");
    }

    #[test]
    fn nothing_goes_anywhere_else() {
        for bad in [
            "windows/system32/x.dll",
            "Windows/x",
            "opencross/x",
            "x.dll",
            "Programs/../windows/x",
            "/etc/x/y",
            "",
        ] {
            assert_eq!(checked(Path::new(bad)).unwrap_err().code, Code::BadData, "{bad}");
        }
        assert_eq!(checked(Path::new("Programs/G/x.dll")).unwrap(), "Programs/G/x.dll");

        // A program has written itself into the list.
        let mut b = Bench::new();
        b.put(Mode::Files, &[("a.txt", "a")]);
        let list = addition_folder(&b.root.join("tree"), b.additions[0]).join(LIST);
        let text = std::fs::read_to_string(&list).unwrap();
        std::fs::write(&list, text.replace(&format!("{GAME}/a.txt"), "../../work/a.txt")).unwrap();
        let precious = b.write("work/a.txt", "a", 50);
        take_out(&b.root.join("tree"), &b.additions, &b.additions).unwrap_err();
        assert!(precious.exists());
    }

    #[test]
    fn a_file_from_the_future_is_from_now() {
        let mut b = Bench::new();
        let from = b.write("work/x.pak", "x", 40_000_000_000);
        let to = in_game("x.pak");
        let id = AdditionId::new();
        put(
            &b.root.join("tree"),
            id,
            &[Placement { from, to }],
            Mode::Files,
            &[],
            Path::new(GAME),
        )
        .unwrap();
        b.additions.push(id);
        let there = safe_fs::metadata(&b.root.join("tree/drive_c").join(GAME).join("x.pak")).unwrap();
        assert!(there.unwrap().modified < 40_000_000_000);
        assert_eq!(b.take_out(&[0]), Vec::<PathBuf>::new());
        assert_eq!(b.read("x.pak"), None);
    }
}
