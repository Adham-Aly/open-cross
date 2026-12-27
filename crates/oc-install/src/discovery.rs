//! Which programs are in a tree that were not in the one it was made from?

use crate::{
    command,
    context::Context,
    folders::{self, files_below, is_program_place},
    merge::Link,
    naming, steam,
};
use oc_archive::Choice;
use oc_bottles::safe_fs::{self, Kind};
use oc_engine::paths::{to_mac, to_windows};
use oc_model::*;
use oc_shell::UninstallEntry;
use std::path::{Path, PathBuf};

/// A program that was found.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub name: String,
    pub target: String,
    pub args: Vec<String>,
    pub work_dir: String,
    /// The program file that runs in the end, which `arch`, `class` and `pe` are about: `target`, or what that batch file
    /// starts.
    pub exe: String,
    pub arch: Arch,
    pub class: ProgramClass,
    /// Where its shortcut takes its icon from: file and number. None: from the program.
    pub icon: Option<(String, i32)>,
    /// From the list of installed programs; empty when it is not there.
    pub uninstall: String,
    pub pe: PeInfo,
}

impl Found {
    pub fn entry(&self, id: ProgramId, shown: bool) -> ProgramEntry {
        ProgramEntry {
            id,
            name: self.name.clone(),
            target: Target::Windows {
                path: self.target.clone(),
            },
            args: self.args.clone(),
            work_dir: self.work_dir.clone(),
            arch: self.arch,
            class: self.class,
            shown,
            settings: ProgramSettings::default(),
            fixes: Vec::new(),
            fixed_by_itself: false,
            set_by_fix: None,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Survey {
    /// The main program first.
    pub found: Vec<Found>,
    /// When `found` is empty: programs that could be meant, best first.
    pub choices: Vec<PathBuf>,
}

/// Where to look.
pub(crate) struct Place<'a> {
    pub layout: &'a Layout,
    /// Decides the drive letters.
    pub bottle: &'a BottleFile,
    pub tree: u32,
    /// The tree it was made from.
    pub base: PathBuf,
    /// What the product is called.
    pub title: &'a str,
    /// The name of the folder on `G:` that Steam is in.
    pub steam: String,
}

impl<'a> Place<'a> {
    /// Compares `tree` with `from`, or with the engine's template when that is None.
    pub fn new(cx: &'a Context<'_>, bottle: &'a BottleFile, tree: u32, from: Option<u32>, title: &'a str) -> Self {
        let base = match from {
            Some(n) => cx.layout.tree(bottle.id, n),
            None => cx.layout.template(&bottle.engine),
        };
        Self {
            layout: &cx.layout,
            bottle,
            tree,
            base,
            title,
            steam: steam::folder_name(cx, bottle),
        }
    }

    pub fn root(&self) -> PathBuf {
        self.layout.tree(self.bottle.id, self.tree)
    }

    pub fn mac(&self, windows: &str) -> Option<PathBuf> {
        to_mac(self.bottle, self.layout, self.tree, windows).filter(|p| is_file(p))
    }

    /// The program at a Windows path, when it is one that runs.
    pub fn program(&self, windows: &str, name: &str) -> Option<Found> {
        let file = self.mac(windows).filter(|f| has_extension(f, "exe"))?;
        // First without following any link, further up either. Nothing of this tree runs that could make one now.
        let pe = match safe_fs::open_read(&file).and_then(|_| oc_inspect::whole_info(&file)) {
            Ok(pe) if !pe.is_dll => pe,
            Ok(_) => return None,
            Err(e) => {
                tracing::info!(%windows, "not a program that runs here: {e}");
                return None;
            }
        };
        Some(Found {
            name: name.to_owned(),
            target: windows.to_owned(),
            args: Vec::new(),
            work_dir: String::new(),
            exe: windows.to_owned(),
            arch: pe.arch,
            class: oc_inspect::class_of(&pe),
            icon: None,
            uninstall: String::new(),
            pe,
        })
    }

    /// A batch file as a program. What it is like is up to the program it starts. When that cannot be told, it is a script
    /// for the console.
    pub fn batch_file(&self, windows: &str, name: &str) -> Option<Found> {
        const INTERPRETER: &str = r"C:\windows\system32\cmd.exe";
        let file = self.mac(windows)?;
        if !["bat", "cmd"].iter().any(|e| has_extension(&file, e)) {
            return None;
        }
        // First without following any link, as in `program`.
        safe_fs::open_read(&file).ok()?;
        let started = oc_inspect::batch_program(&file).and_then(|exe| self.program_at(&exe));
        let found = match started {
            Some(exe) => Found {
                icon: Some((exe.target.clone(), 0)),
                ..exe
            },
            None => Found {
                class: ProgramClass::Console,
                ..self.program(INTERPRETER, name)?
            },
        };
        Some(Found {
            name: name.to_owned(),
            target: windows.to_owned(),
            ..found
        })
    }

    /// The same for a file on the Mac, named after what it says about itself.
    pub fn program_at(&self, file: &Path) -> Option<Found> {
        let windows = to_windows(self.bottle, self.layout, self.tree, file)?;
        let mut found = self.program(&windows, naming::stem(naming::file_of(&windows)))?;
        let version = &found.pe.version;
        let told = [&version.product, &version.description]
            .into_iter()
            .find(|t| !t.trim().is_empty());
        if let Some(told) = told {
            found.name = oc_inspect::with_its_number(naming::without_version(told), file, "");
        }
        Some(found)
    }

    /// Another program that came with a portable one, like that for its settings.
    pub fn beside(&self, main: &Found, windows: &str) -> Option<Found> {
        let found = self.program(windows, "")?;
        let name = oc_inspect::program_title(&self.mac(windows)?, "");
        let name = match naming::same_text(&name, &main.name) {
            true => naming::stem(naming::file_of(windows)).to_owned(),
            false => name,
        };
        Some(Found { name, ..found })
    }

    /// New shortcuts, else new entries in the list of installed programs, else new program folders.
    pub fn survey(&self) -> Survey {
        let mut survey = Survey {
            found: self.announced(),
            choices: Vec::new(),
        };
        if survey.found.is_empty() {
            self.new_folders(&mut survey);
        }
        survey
    }

    /// What an installer made known itself: new shortcuts, else new entries in the list of installed programs.
    pub fn announced(&self) -> Vec<Found> {
        let entries = self.entries(|_, old| old.is_none());
        let mut all = self.shortcuts(&entries, |file| {
            !is_unchanged(&self.root().join(file), &self.base.join(file))
        });
        if all.is_empty() && self.bottle.kind == BottleKind::Steam {
            all.extend(steam::client(self));
        }
        if all.is_empty() {
            all = self.registered(&entries);
        }
        self.with_uninstallers(all, &entries)
    }

    /// Programs whose entry was there before and says something else now, or belongs to what was just installed: an update
    /// of one without shortcuts.
    pub fn updated(&self) -> Vec<Found> {
        let entries = self.entries(|e, old| {
            old.is_some_and(|b| (&b.icon, &b.location, &b.version) != (&e.icon, &e.location, &e.version))
                || naming::same_product(&e.name, self.title)
        });
        self.with_uninstallers(self.registered(&entries), &entries)
    }

    /// Chooses by the entry and what it was before.
    fn entries(&self, wanted: impl Fn(&UninstallEntry, Option<&UninstallEntry>) -> bool) -> Vec<UninstallEntry> {
        let before = installed(&self.base);
        let mut entries = installed(&self.root());
        entries.retain(|e| wanted(e, before.iter().find(|b| b.key == e.key && b.system == e.system)));
        entries
    }

    /// `entries` are those of the programs that were found. Others may know more.
    fn with_uninstallers(&self, mut all: Vec<Found>, entries: &[UninstallEntry]) -> Vec<Found> {
        let others = installed(&self.root());
        for found in &mut all {
            let own = entry_of(found, entries).or(match entries {
                [only] => Some(only),
                _ => entry_of(found, &others),
            });
            found.uninstall = own.map(|e| e.command.clone()).unwrap_or_default();
        }
        all
    }

    /// Programs that shortcuts start, the best one first. `wanted` gets the shortcut's place in the tree.
    fn shortcuts(&self, entries: &[UninstallEntry], wanted: impl Fn(&Path) -> bool) -> Vec<Found> {
        let mut ranked: Vec<((bool, u32, usize, usize), Found)> = Vec::new();
        for file in link_files(&self.root()).into_iter().filter(|f| wanted(&f.path)) {
            let found = self.shortcut(&self.root().join(&file.path), entries);
            if let Some(found) = found.filter(|f| !ranked.iter().any(|(_, other)| same_program(other, f))) {
                let names = entries.iter().map(|e| e.name.as_str()).chain([self.title]);
                let likeness = names.map(|n| naming::likeness(&found.name, n)).max().unwrap_or(0);
                // Better is larger: on the desktop, like the product, in few folders, with a short name.
                let rank = (
                    file.on_desktop,
                    likeness,
                    usize::MAX - file.depth,
                    usize::MAX - found.name.len(),
                );
                ranked.push((rank, found));
            }
        }
        ranked.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
        ranked.into_iter().map(|(_, found)| found).collect()
    }

    /// The program a shortcut starts. None for uninstallers, manuals and parts of Windows.
    fn shortcut(&self, file: &Path, entries: &[UninstallEntry]) -> Option<Found> {
        let name = naming::stem(file.file_name()?.to_str()?);
        let link = match safe_fs::open_read(file).and_then(|f| oc_shell::shortcut_from(&f)) {
            Ok(link) => link,
            Err(e) => {
                tracing::debug!(%name, "left out a shortcut: {e}");
                return None;
            }
        };
        let target = naming::stem(naming::file_of(&link.target));
        let args = link.args.to_lowercase();
        let uninstalls = args.split_whitespace().any(|a| {
            ["/uninstall", "-uninstall", "--uninstall", "/x", "/remove"]
                .iter()
                .any(|u| a.starts_with(u))
        }) || entries.iter().any(|e| {
            command::split(&e.command)
                .first()
                .is_some_and(|c| naming::same_text(c, &link.target))
                && naming::is_side_matter(target, "")
        });
        if uninstalls
            || oc_steam::app_id_in(&format!("{} {}", link.target, link.args)).is_some()
            || !is_program_place(&link.target)
            || naming::is_side_matter(name, self.title)
            || naming::is_side_matter(target, self.title)
        {
            return None;
        }
        let mut found = self
            .program(&link.target, name)
            .or_else(|| self.batch_file(&link.target, name))?;
        found.args = command::split(&link.args);
        let own_folder = link.target.rsplit_once('\\').map(|(folder, _)| folder).unwrap_or("");
        if !naming::same_text(link.work_dir.trim_end_matches('\\'), own_folder) {
            found.work_dir = link.work_dir;
        }
        found.icon = link.icon.or(found.icon);
        Some(found)
    }

    /// Programs that the list of installed programs names, for installers without shortcuts.
    fn registered(&self, entries: &[UninstallEntry]) -> Vec<Found> {
        // An entry names a file at most. A shortcut to it, though not a new one, also knows how to start it.
        let linked = self.shortcuts(entries, |_| true);
        let mut found: Vec<Found> = Vec::new();
        for entry in entries {
            let name = naming::without_version(&entry.name);
            let (icon, _) = oc_shell::icon_location(&entry.icon);
            let by_icon = Some(icon)
                .filter(|i| {
                    is_program_place(i) && !naming::is_side_matter(naming::stem(naming::file_of(i)), &entry.name)
                })
                .and_then(|i| self.program(&i, &name));
            let by_folder = || {
                let folder = entry.location.trim_end_matches('\\');
                let folder = Some(folder).filter(|f| is_program_place(f))?;
                let folder = to_mac(self.bottle, self.layout, self.tree, folder)?;
                match choose(&folder, &entry.name) {
                    Choice::One(file) => self.program_at(&file).map(|f| Found {
                        name: name.clone(),
                        ..f
                    }),
                    _ => None,
                }
            };
            let program = by_icon.or_else(by_folder).map(|p| {
                let link = linked.iter().find(|f| naming::same_text(&f.target, &p.target));
                link.cloned().unwrap_or(p)
            });
            if let Some(program) = program
                && !found.iter().any(|f| same_program(f, &program))
            {
                found.push(program);
            }
        }
        found.sort_by_key(|f| std::cmp::Reverse(naming::likeness(&f.name, self.title)));
        found
    }

    /// Folders with programs in the usual places that the old tree does not have.
    fn new_folders(&self, survey: &mut Survey) {
        /// Where programs have a folder each, below `drive_c`.
        const PLACES: [&str; 7] = [
            "Program Files",
            "Program Files (x86)",
            "",
            "Games",
            "users/user/AppData/Local/Programs",
            "users/user/AppData/Local",
            "users/user/AppData/Roaming",
        ];
        const NOT_PROGRAMS: [&str; 10] = [
            "common files",
            "microsoft",
            "temp",
            "windows",
            "users",
            "programdata",
            "opencross",
            "installshield installation information",
            "package cache",
            "programs",
        ];
        let mut certain = Vec::new();
        for place in PLACES {
            let (folder, old) = (
                folders::drive_c(&self.root()).join(place),
                folders::drive_c(&self.base).join(place),
            );
            for (name, kind) in safe_fs::list(&folder).unwrap_or_default() {
                if kind != Kind::Folder
                    || NOT_PROGRAMS.contains(&name.to_lowercase().as_str())
                    || PLACES.iter().any(|p| naming::same_text(p, &name))
                    || safe_fs::exists(&old.join(&name))
                {
                    continue;
                }
                match choose(&folder.join(name), self.title) {
                    Choice::One(file) => certain.push(file),
                    Choice::Ask(files) => survey.choices.extend(files),
                    Choice::Components(_) | Choice::None => {}
                }
            }
        }
        if let ([only], []) = (certain.as_slice(), survey.choices.as_slice()) {
            survey.found.extend(self.program_at(only));
        }
        if survey.found.is_empty() {
            survey.choices.splice(..0, certain);
            survey.choices.retain(|f| self.program_at(f).is_some());
        }
    }
}

/// Everything in a tree's list of installed programs. Games in Steam have entries as well, but they come from Steam's own
/// files.
fn installed(tree: &Path) -> Vec<UninstallEntry> {
    let mut entries = oc_shell::uninstall_entries(tree).unwrap_or_else(|e| {
        tracing::warn!(tree = %tree.display(), "no list of installed programs: {e}");
        Vec::new()
    });
    entries.retain(|e| oc_steam::app_id_in(&e.command).is_none());
    entries
}

/// A shortcut's file.
struct LinkFile {
    /// Below the tree.
    path: PathBuf,
    on_desktop: bool,
    /// How many folders below the desktop or start menu.
    depth: usize,
}

/// All shortcuts of a tree: the desktops, then the start menus.
fn link_files(tree: &Path) -> Vec<LinkFile> {
    const PLACES: [(bool, &str); 4] = [
        (true, "users/Public/Desktop"),
        (true, "users/user/Desktop"),
        (false, "ProgramData/Microsoft/Windows/Start Menu/Programs"),
        (
            false,
            "users/user/AppData/Roaming/Microsoft/Windows/Start Menu/Programs",
        ),
    ];
    let mut all = Vec::new();
    for (on_desktop, place) in PLACES {
        let place = Path::new("drive_c").join(place);
        let files = files_below(&tree.join(&place), 6, 5_000).unwrap_or_else(|e| {
            tracing::warn!("cannot look for shortcuts: {e}");
            Vec::new()
        });
        let links = files.into_iter().filter(|f| has_extension(f, "lnk"));
        all.extend(links.map(|file| LinkFile {
            path: place.join(&file),
            on_desktop,
            depth: file.components().count(),
        }));
    }
    all
}

/// What the shortcuts of a tree say.
pub(crate) fn links(tree: &Path) -> Vec<Link> {
    let read = |file: LinkFile| {
        let link = safe_fs::open_read(&tree.join(&file.path)).and_then(|f| oc_shell::shortcut_from(&f));
        let link = link.ok()?;
        Some(Link {
            name: naming::stem(file.path.file_name()?.to_str()?).to_owned(),
            target: link.target,
            args: command::split(&link.args),
        })
    };
    link_files(tree).into_iter().filter_map(read).collect()
}

/// When the first shortcut to this program was made, in seconds since 1970. Installers do that at the end.
pub(crate) fn linked_at(tree: &Path, target: &str) -> Option<u64> {
    let made = |file: LinkFile| {
        let path = tree.join(&file.path);
        let link = oc_shell::shortcut_from(&safe_fs::open_read(&path).ok()?).ok()?;
        naming::same_text(&link.target, target).then_some(safe_fs::metadata(&path).ok()??.modified)
    };
    link_files(tree).into_iter().filter_map(made).min()
}

pub(crate) fn choose(folder: &Path, title: &str) -> Choice {
    oc_archive::choose_program(folder, title).unwrap_or_else(|e| {
        tracing::info!(folder = %folder.display(), "no program found: {e}");
        Choice::None
    })
}

fn same_program(a: &Found, b: &Found) -> bool {
    naming::same_text(&a.target, &b.target) && a.args == b.args
}

/// Was this file left alone since the tree was made from the other one? An installer that runs again writes the same once more.
fn is_unchanged(file: &Path, old: &Path) -> bool {
    const LARGEST: u64 = 1 << 20;
    let state = |path: &Path| {
        let written = safe_fs::open_read(path).ok()?.metadata().ok()?.modified().ok()?;
        Some((written, safe_fs::read(path, LARGEST).ok()?))
    };
    state(file).is_some_and(|now| state(old) == Some(now))
}

/// The entry in whose folder this program lies.
fn entry_of<'a>(found: &Found, entries: &'a [UninstallEntry]) -> Option<&'a UninstallEntry> {
    let inside = |folder: &str| {
        let folder = folder.trim_end_matches('\\').to_lowercase();
        !folder.is_empty() && found.target.to_lowercase().starts_with(&format!("{folder}\\"))
    };
    let folder_of = |file: &str| {
        file.rsplit_once('\\')
            .map_or(String::new(), |(folder, _)| folder.to_owned())
    };
    entries.iter().find(|e| {
        inside(&e.location)
            || inside(&folder_of(&oc_shell::icon_location(&e.icon).0))
            || command::split(&e.command)
                .first()
                .is_some_and(|c| is_program_place(c) && inside(&folder_of(c)))
    })
}

pub(crate) fn is_file(path: &Path) -> bool {
    matches!(safe_fs::metadata(path), Ok(Some(m)) if m.kind == Kind::File)
}

pub(crate) fn has_extension(path: &Path, wanted: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(wanted))
}
