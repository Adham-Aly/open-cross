//! Which file of a folder is the program?

use crate::names::{
    Purpose, drawing_rank, fits, has_extension, is_component, is_main_name, is_same_but_for_variant, name_of,
    purpose_of, resembles, stem_of, without_variant, words,
};
use crate::notes::noted;
use crate::{io_error, is_mac_clutter};
use oc_inspect::Redistributable;
use oc_model::*;
use std::cmp::Reverse;
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

mod own;

pub use own::{OwnProgram, Pick, about_program, offered, own_programs, programs_to_pick};
pub(crate) use own::{is_game, set_up_for};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    One(PathBuf),
    /// The best ones, best first.
    Ask(Vec<PathBuf>),
    /// Nothing but Microsoft's installers for what programs need.
    Components(Vec<Redistributable>),
    None,
}

/// How far to look for programs.
const MAX_DEPTH: usize = 12;
const MAX_ENTRIES: usize = 200_000;
/// Of so many programs, the nearest, the insides are read. The others are only known by name.
const MAX_PROGRAMS: usize = 400;
/// By how much the best must win.
const CLEAR_LEAD: i32 = 2;
/// How far behind the best a program may be and still be meant.
const IN_REACH: i32 = 3;
/// More than this nobody wants to read through.
const MOST_CHOICES: usize = 10;
/// Programs that update themselves keep each version in a folder of its own, such as `app-1.2.0`.
const VERSION_FOLDER: &str = "app-";

#[derive(Clone)]
struct Candidate {
    path: PathBuf,
    /// Below the folder that is searched.
    relative: PathBuf,
    purpose: Option<Purpose>,
    arch: Arch,
    windowed: bool,
    /// Files beside it bear its name, or are libraries it needs.
    has_files: bool,
    /// Its name is that of the folder or the title.
    is_called_so: bool,
    has_icon: bool,
    title: String,
    product: String,
    description: String,
    score: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Main,
    /// It starts the program, and is in the way of it.
    Launcher,
    /// Uninstallers, tools, components.
    Side,
}

/// An installer if one is certain and nothing is installed there yet, else the program for which most speaks. `title` is
/// what the program is called, for a folder whose own name says nothing. It may be empty.
///
/// 1. When the shop that sold the game left a note about what starts it, that.
/// 2. Microsoft's installers for components are out, whatever they are called. So are uninstallers, crash reporters,
///    servers, components and other programs known by their names.
/// 3. The same program for several processors, or starting itself from a folder further down, is one.
/// 4. For each other program, points: it opens windows; it is named like the folder or `title`; it is nearest to the top;
///    files there are its own; it has an icon. Its very name counts a little more than one that is similar.
/// 5. A launcher counts only when there is no other program, or no clear one.
pub fn choose_program(folder: &Path, title: &str) -> Result<Choice> {
    if let Some(noted) = noted(folder) {
        return Ok(Choice::One(noted.program));
    }
    Found::in_folder(folder, title)?.choice()
}

/// Does nothing speak for the first of the offered programs more than for the second?
#[derive(Clone, Copy, PartialEq, Eq)]
struct IsTie(bool);

/// What a folder holds, by what each file says about itself.
struct Found {
    candidates: Vec<Candidate>,
    /// A batch file, and which of the candidates it starts. It takes its place.
    starter: Option<(Candidate, PathBuf)>,
    /// Installers that are known for sure, and those that only look like it.
    certain: Vec<PathBuf>,
    probable: Vec<PathBuf>,
    /// What the installers install.
    titles: Vec<String>,
    components: Vec<Redistributable>,
    /// Programs of kinds that nothing here can run, and damaged ones.
    unusable: Vec<(PathBuf, OcError)>,
    /// The other installers, which are no `.exe`.
    packages: Vec<Inspection>,
    unread: Vec<PathBuf>,
    /// The innermost folder that everything is in.
    top: PathBuf,
}

impl Found {
    fn in_folder(folder: &Path, title: &str) -> Result<Self> {
        let files = walk(folder, MAX_DEPTH, |f| has_extension(f, &["exe", "msi", "bat", "cmd"]))?;
        let (batch, mut files): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| has_extension(f, &["bat", "cmd"]));
        let unread = files.split_off(files.len().min(MAX_PROGRAMS));
        Ok(Self {
            unread,
            ..Self::of(files, &batch, folder, title)
        })
    }

    fn of(mut files: Vec<PathBuf>, batch: &[PathBuf], folder: &Path, title: &str) -> Self {
        let mut components = vec![];
        let mut is_microsofts = |path: &PathBuf| match oc_inspect::redistributable(path) {
            Ok(Some(found)) => {
                components.push(found);
                true
            }
            _ => false,
        };
        files.retain(|path| !is_microsofts(path));
        let top = common_folder(&files).unwrap_or(folder).to_owned();
        // What lies in `updater` or `_CommonRedist` is no better than such a name of its own.
        let among_tools = |path: &Path, names: &[&str]| {
            let mut folders = path
                .parent()?
                .strip_prefix(&top)
                .ok()?
                .iter()
                .filter_map(|part| part.to_str());
            folders
                .find(|part| is_component(part, names))
                .and_then(|part| purpose_of(part, names))
        };
        let around = top.ancestors().take_while(|f| f.starts_with(folder));
        let names: Vec<&str> = [title].into_iter().chain(around.map(name_of)).collect();

        let (mut unusable, mut packages) = (vec![], vec![]);
        let (mut candidates, mut certain, mut probable) = (vec![], vec![], vec![]);
        let mut titles = vec![];
        for path in &files {
            let found = match oc_inspect::inspect(path) {
                Ok(found) => found,
                Err(e) => {
                    unusable.push((path.clone(), e));
                    continue;
                }
            };
            if let FileKind::Installer { family, .. } = &found.kind
                && path.parent() == Some(&top)
                && !is_component(stem_of(path), &names)
            {
                let is_certain =
                    family.is_some_and(InstallerFamily::can_be_silent) || oc_inspect::brings_packages(&found);
                if is_certain { &mut certain } else { &mut probable }.push(path.clone());
                titles.push(found.title.clone());
            }
            if let FileKind::Installer { pe: None, .. } = found.kind {
                packages.push(found);
                continue;
            }
            let mut candidate = Candidate::new(found, folder, &names);
            if let Some(candidate) = candidate.as_mut().filter(|c| c.role() != Role::Side) {
                candidate.purpose = among_tools(&candidate.path, &names).or(candidate.purpose);
            }
            candidates.extend(candidate);
        }
        Self {
            starter: batch_file(batch, folder, &names, &candidates),
            candidates,
            certain,
            probable,
            titles,
            components,
            unusable,
            packages,
            unread: vec![],
            top,
        }
    }

    /// The candidates as they compete with each other.
    fn competing(&self) -> Vec<Candidate> {
        let mut candidates = self.candidates.clone();
        if let Some((starter, program)) = &self.starter {
            candidates.retain(|c| c.path != *program);
            candidates.push(starter.clone());
        }
        only_one_of_each(candidates)
    }

    /// Fails when there are only programs of a kind that nothing here can run.
    fn choice(&mut self) -> Result<Choice> {
        let (choice, _) = self.judge();
        let is_other_kind =
            |(_, e): &(PathBuf, OcError)| matches!(e.code, Code::Unsupported16Bit | Code::UnsupportedArm32);
        let is_empty = matches!(choice, Choice::None | Choice::Components(_));
        match self.unusable.iter().position(is_other_kind) {
            Some(at) if is_empty => Err(self.unusable.swap_remove(at).1),
            _ => Ok(choice),
        }
    }

    fn judge(&self) -> (Choice, IsTie) {
        let Self { certain, probable, .. } = self;
        let mut candidates = self
            .candidates
            .iter()
            .chain(self.starter.iter().map(|(starter, _)| starter));
        // What the installers would install lies there already: beside them, or further down under the same name.
        let is_same = |c: &Candidate| self.titles.iter().any(|title| fits(stem_of(&c.path), title));
        let has_files = |c: &&Candidate| c.role() == Role::Main && c.has_files;
        let is_installed = |c: &Candidate| c.path.parent() == Some(&self.top) || c.windowed && is_same(c);
        if !certain.is_empty() && !candidates.clone().filter(has_files).any(is_installed) {
            let meant = candidates.filter(has_files).find(|c| c.windowed && c.is_called_so);
            return match (meant, choose_installer(certain.clone())) {
                (Some(program), Choice::One(installer)) => {
                    (Choice::Ask(vec![program.path.clone(), installer]), IsTie(false))
                }
                (_, installer) => (installer, IsTie(true)),
            };
        }
        if !probable.is_empty() && candidates.all(|c| c.role() == Role::Side) {
            return (choose_installer(probable.clone()), IsTie(true));
        }
        if self.candidates.is_empty() && !self.components.is_empty() {
            return (Choice::Components(self.components.clone()), IsTie(false));
        }
        decide(&self.competing())
    }
}

impl Candidate {
    /// None for what is no program, and for an MSI package.
    fn new(found: Inspection, folder: &Path, names: &[&str]) -> Option<Self> {
        let (pe, is_installer) = match found.kind {
            FileKind::Program(pe) => (pe, false),
            FileKind::Installer { pe: Some(pe), .. } => (pe, true),
            _ => return None,
        };
        let stem = stem_of(&found.path);
        let named =
            |text: &str, fits: fn(&str, &str) -> bool| names.iter().any(|name| fits(&words(text), &words(name)));
        let is_same = |a: &str, b: &str| !a.is_empty() && a == b;
        let is_called_so = is_main_name(stem) || names.iter().any(|name| fits(stem, name));
        // One with the very name is meant, not another one that says it belongs to the same product.
        let likeness = if named(stem, is_same) {
            4
        } else if is_called_so || named(&pe.version.description, is_same) {
            3
        } else if named(&pe.version.product, resembles) {
            1
        } else {
            0
        };
        let purpose = match purpose_of(stem, names) {
            None | Some(Purpose::Launcher | Purpose::Component) if is_installer => Some(Purpose::Installer),
            None | Some(Purpose::Launcher) if is_for_testing(&pe) => Some(Purpose::Testing),
            None if !pe.gui => Some(Purpose::Console),
            named => named,
        };
        let has_files = !found.companions.is_empty();
        let has_icon = oc_inspect::has_icon(&found.path).unwrap_or(false);
        let points = |yes: bool, points: i32| if yes { points } else { 0 };
        let score = likeness + points(pe.gui, 3) + points(has_files, 2) + points(has_icon, 1);
        Some(Self {
            relative: found.path.strip_prefix(folder).ok()?.to_path_buf(),
            path: found.path,
            purpose,
            arch: pe.arch,
            windowed: pe.gui,
            has_files,
            is_called_so,
            has_icon,
            title: found.title,
            product: pe.version.product,
            description: pe.version.description,
            score,
        })
    }

    fn role(&self) -> Role {
        match self.purpose {
            None | Some(Purpose::Console | Purpose::Variant) => Role::Main,
            Some(Purpose::Launcher) => Role::Launcher,
            Some(_) => Role::Side,
        }
    }

    fn depth(&self) -> usize {
        self.relative.iter().count()
    }

    /// Which of the variants of one program is the best here.
    fn rank(&self) -> impl Ord + use<> {
        let arch = match self.arch {
            Arch::X64 => 0,
            Arch::X86 => 1,
            Arch::Arm64 => 2,
        };
        let version: Vec<u64> = self
            .relative
            .iter()
            .find_map(|part| part.to_str()?.strip_prefix(VERSION_FOLDER))
            .map(|version| version.split('.').map_while(|n| n.parse().ok()).collect())
            .unwrap_or_default();
        (
            !self.windowed,
            self.depth(),
            arch,
            drawing_rank(&self.relative.to_string_lossy()),
            Reverse(version),
        )
    }

    /// The same program, for another processor or as the one that starts it?
    fn is_variant_of(&self, other: &Self) -> bool {
        let folder = |c: &Self| c.relative.parent().map(Path::to_path_buf).unwrap_or_default();
        let place = |c: &Self| {
            let bare = |part: &str| match part.starts_with(VERSION_FOLDER) {
                true => String::new(),
                false => without_variant(part),
            };
            let parts = folder(c);
            let parts = parts
                .iter()
                .filter_map(|p| p.to_str())
                .map(bare)
                .filter(|p| !p.is_empty());
            parts.collect::<Vec<_>>()
        };
        self.role() == other.role()
            && is_same_but_for_variant(stem_of(&self.path), stem_of(&other.path))
            && (place(self) == place(other)
                || folder(self).starts_with(folder(other))
                || folder(other).starts_with(folder(self)))
    }
}

/// Made for its makers' own machines: only those have the libraries that such a program needs.
pub(crate) fn is_for_testing(pe: &PeInfo) -> bool {
    pe.imports.iter().any(|dll| oc_inspect::is_debug_runtime(dll))
}

/// Some makers put a batch file where one looks first, and their program further down with arguments that it needs. The
/// batch file takes its place.
fn batch_file(
    batch: &[PathBuf],
    folder: &Path,
    names: &[&str],
    candidates: &[Candidate],
) -> Option<(Candidate, PathBuf)> {
    let mains = candidates.iter().filter(|c| c.role() == Role::Main);
    let nearest = mains.map(Candidate::depth).min()?;
    let mut starters = batch.iter().filter_map(|path| {
        let program = oc_inspect::batch_with_arguments(path)?;
        let mut starter = Candidate::new(oc_inspect::inspect(path).ok()?, folder, names)?;
        let stem = stem_of(path);
        let is_meant = is_main_name(stem) || names.iter().any(|name| fits(stem, name)) || fits(stem, stem_of(&program));
        starter.score += i32::from(oc_inspect::has_icon(&program).unwrap_or(false));
        (starter.role() == Role::Main && starter.depth() < nearest && is_meant).then_some((starter, program))
    });
    let only = starters.next()?;
    starters.next().is_none().then_some(only)
}

fn only_one_of_each(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    // Stable: among equals the first name stays first.
    candidates.sort_by_key(Candidate::rank);
    let mut kept: Vec<Candidate> = vec![];
    for candidate in candidates {
        if !kept.iter().any(|k| k.is_variant_of(&candidate)) {
            kept.push(candidate);
        }
    }
    kept
}

fn decide(candidates: &[Candidate]) -> (Choice, IsTie) {
    let with = |role: Role| candidates.iter().filter(move |c| c.role() == role);
    let nearest = with(Role::Main).map(Candidate::depth).min();
    let score = |c: &Candidate| c.score + if Some(c.depth()) == nearest { 2 } else { 0 };
    let mut mains: Vec<&Candidate> = with(Role::Main).collect();
    mains.sort_by_key(|c| Reverse(score(c)));
    let launchers: Vec<&Candidate> = with(Role::Launcher).collect();

    let is_clear = match mains.as_slice() {
        [] => false,
        [only] => only.windowed || launchers.is_empty(),
        [first, second, ..] => score(first) - score(second) >= CLEAR_LEAD,
    };
    if is_clear {
        return (Choice::One(mains[0].path.clone()), IsTie(false));
    }
    if let [launcher] = launchers.as_slice() {
        return (Choice::One(launcher.path.clone()), IsTie(false));
    }
    // What is no use to open is offered only when there is nothing else, and never started without asking.
    let mut offered = if !mains.is_empty() {
        let best = score(mains[0]);
        mains.retain(|c| score(c) >= best - IN_REACH);
        mains
    } else if !launchers.is_empty() {
        launchers
    } else {
        with(Role::Side).collect()
    };
    offered.truncate(MOST_CHOICES);
    let is_tie = matches!(offered.as_slice(), [first, second, ..] if score(first) == score(second));
    let choice = match offered.is_empty() {
        true => Choice::None,
        false => Choice::Ask(offered.into_iter().map(|c| c.path.clone()).collect()),
    };
    (choice, IsTie(is_tie))
}

/// With several, `setup.exe` is the one that knows about the others. Of one for each processor, that for 64 bits.
fn choose_installer(mut found: Vec<PathBuf>) -> Choice {
    if let Some(at) = found.iter().position(|f| is_setup(f)) {
        return Choice::One(found.swap_remove(at));
    }
    let stem = |f: &PathBuf| stem_of(f).to_lowercase();
    let variants = found
        .iter()
        .map(|f| without_variant(&stem(f)))
        .collect::<BTreeSet<_>>()
        .len();
    let for_64_bits = found
        .iter()
        .position(|f| stem(f).contains("64") && !stem(f).contains("arm64"));
    match (found.len(), variants, for_64_bits) {
        (1, ..) => Choice::One(found.remove(0)),
        (_, 1, Some(at)) => Choice::One(found.swap_remove(at)),
        _ => Choice::Ask(found),
    }
}

/// `setup.exe` or `install.exe`.
fn is_setup(path: &Path) -> bool {
    let name = name_of(path);
    name.eq_ignore_ascii_case("setup.exe") || name.eq_ignore_ascii_case("install.exe")
}

/// The innermost folder that all these files are in.
fn common_folder(files: &[PathBuf]) -> Option<&Path> {
    let mut common = files.first()?.parent()?;
    for file in files {
        while !file.starts_with(common) {
            common = common.parent()?;
        }
    }
    Some(common)
}

/// The files that are wanted, by their names, the nearest first.
pub(crate) fn walk(top: &Path, max_depth: usize, wanted: impl Fn(&Path) -> bool) -> Result<Vec<PathBuf>> {
    let mut found = vec![];
    let mut seen = 0;
    let mut open = VecDeque::from([(top.to_path_buf(), 0)]);
    while let Some((folder, depth)) = open.pop_front() {
        let inside = match entries(&folder) {
            Err(e) if depth > 0 => {
                tracing::warn!("not searched: {e}");
                continue;
            }
            inside => inside?,
        };
        for entry in inside {
            seen += 1;
            if entry.is_folder && depth < max_depth {
                open.push_back((entry.path, depth + 1));
            } else if entry.is_file && wanted(&entry.path) {
                found.push(entry.path);
            }
        }
        if seen > MAX_ENTRIES {
            tracing::warn!("{} holds too much to search all of it", top.display());
            break;
        }
    }
    Ok(found)
}

struct Entry {
    path: PathBuf,
    is_folder: bool,
    /// Links are neither.
    is_file: bool,
}

/// What is in a folder, in a fixed order, without what Finder leaves there.
fn entries(folder: &Path) -> Result<Vec<Entry>> {
    let fail = |e| io_error("list", folder, e);
    let mut found = vec![];
    for entry in std::fs::read_dir(folder).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        if entry.file_name().to_str().is_none_or(is_mac_clutter) {
            continue;
        }
        let kind = entry.file_type().map_err(fail)?;
        found.push(Entry {
            path: entry.path(),
            is_folder: kind.is_dir(),
            is_file: kind.is_file(),
        });
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

#[cfg(test)]
mod tests;
