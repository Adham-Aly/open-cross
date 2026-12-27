//! What the interface shows about a file before anything is done with it.

use crate::{
    App, Core, amount,
    failure::Logged,
    look,
    views::{BottleChoice, Offer, OfferAction, path_text},
};
use oc_archive::{
    Cannot, Choice, Completed, Glance, Pick, Store, choose_program, programs_to_pick, store_of, whole_folder,
};
use oc_install::{What, needed_space};
use oc_model::*;
use oc_recover::Evidence;
use std::path::{Path, PathBuf};

const ICON_SIZE: u32 = 256;

impl App {
    /// Reads a file or folder. Runs nothing.
    pub fn inspect(&self, path: &str) -> Result<Offer> {
        self.inspect_with(path, &[])
    }

    /// The same for a program with files that a person has picked, because it lacks some: `missing` is what it lacks even so.
    /// Fails when none of them is of use: `not-in-it`, or `wrong-kind-of-file` when one is for another processor.
    pub fn inspect_with(&self, path: &str, with: &[String]) -> Result<Offer> {
        let with: Vec<_> = with.iter().map(PathBuf::from).collect();
        self.core.offer(Path::new(path), &with)
    }
}

/// Installers of these kinds can work without showing their windows.
pub(crate) fn can_be_silent(kind: &FileKind) -> bool {
    matches!(kind, FileKind::Installer { family: Some(family), .. } if family.can_be_silent())
}

pub(crate) fn is_steam_setup(i: &Inspection) -> bool {
    let FileKind::Installer { pe: Some(pe), .. } = &i.kind else {
        return false;
    };
    let v = &pe.version;
    let is = |text: &str, word: &str| text.trim().eq_ignore_ascii_case(word);
    let by_name = i.path.file_stem().is_some_and(|n| n.eq_ignore_ascii_case("SteamSetup"));
    v.company.to_lowercase().starts_with("valve") && (by_name || is(&v.product, "Steam"))
}

/// The file's own icon, or that of the program a folder is about.
pub(crate) fn icon(i: &Inspection) -> Option<Vec<u8>> {
    match i.kind {
        FileKind::Program(_) | FileKind::Installer { .. } => oc_shell::program_icon(&i.path, ICON_SIZE)
            .logged("read an icon")
            .flatten(),
        FileKind::Disc { .. } | FileKind::Zip { .. } | FileKind::Folder => None,
    }
}

/// For a copy of a game that asks for the program of its shop.
pub(crate) fn store_notice(store: Store) -> String {
    let words = match store {
        Store::Steam { .. } => "This game comes from Steam. If it does not open, install it in Steam instead.",
        Store::Epic => "This copy comes from the Epic Games Launcher and may ask for it.",
    };
    words.into()
}

impl Core {
    fn offer(&self, path: &Path, with: &[PathBuf]) -> Result<Offer> {
        let path = &self.meant(path).unwrap_or_else(|_| path.to_owned());
        let given = oc_inspect::inspect(path);
        let Completed { parts, missing } = match (self.glance(path), &given) {
            (Glance::Cannot(Cannot::Incomplete(missing)), Ok(_)) => match with {
                [] => Completed {
                    parts: Vec::new(),
                    missing,
                },
                _ => self.complete(path, with)?,
            },
            (Glance::Cannot(why), _) => return Err(look::refusal(&why, path, given.err())),
            _ => Completed::default(),
        };
        let given = given?;
        let components = look::components(path)?;
        let asks_which = match given.kind {
            FileKind::Folder => matches!(programs_to_pick(path, &given.title)?, Pick::Ask(_)),
            FileKind::Zip { .. } => true,
            _ => false,
        };
        let inner = if components.is_empty() { inside(&given)? } else { None };
        let main = inner.as_ref().unwrap_or(&given);
        let action = match &main.kind {
            _ if is_steam_setup(main) => OfferAction::AddSteam,
            FileKind::Installer { .. } | FileKind::Disc { .. } => OfferAction::Install,
            FileKind::Program(_) | FileKind::Zip { .. } | FileKind::Folder => OfferAction::Open,
        };
        let l = self.layout();
        let store = match action {
            OfferAction::Open => store_of(&given, &l.home),
            OfferAction::Install | OfferAction::AddSteam => None,
        };
        // Its library alone says little: many games that have it run without Steam as well.
        let steam = match store {
            Some(Store::Steam { app }) if needs_steam(main) => Some(self.steam_offer(app)?),
            _ => None,
        };
        let copied = match &given.kind {
            FileKind::Folder => Some((given.path.clone(), given.size)),
            FileKind::Program(_) => whole_folder(&given, &l.home)?,
            _ => None,
        };
        let kind = match &given.kind {
            FileKind::Program(_) => "Program",
            FileKind::Installer { .. } => "Installer",
            FileKind::Disc { .. } => "Disc",
            FileKind::Zip { .. } => "Archive",
            FileKind::Folder => "Folder",
        };
        let detail = match given.size {
            0 => kind.into(),
            size => format!("{kind} · {}", amount::size(size)),
        };
        let notice = oc_help::notice_for(main);
        let title = match main.kind {
            FileKind::Program(_) | FileKind::Installer { .. } => &main.title,
            _ => &given.title,
        };
        let mut bottles = self.store.list()?;
        bottles.retain(|b| b.kind == BottleKind::Program);
        let place = self.place();
        let needed_bytes = needed_space(&place.layout, place.engine.id(), &order(&given, parts))?;
        let choice = |b: &BottleFile| BottleChoice {
            id: b.id.to_string(),
            name: b.name.clone(),
        };
        Ok(Offer {
            path: path_text(path),
            title: title.clone(),
            icon_png: icon(main),
            action,
            detail,
            size_bytes: given.size,
            suggested_bottle: suggested(title, &bottles).map(|b| b.id.to_string()),
            bottles: bottles.iter().map(choice).collect(),
            blocked: notice.as_ref().is_some_and(|n| n.blocked),
            notice: match store {
                Some(store) if notice.is_none() && steam.is_none() => Some(store_notice(store)),
                _ => notice.map(|n| n.text),
            },
            needed_bytes,
            silent: can_be_silent(&main.kind),
            copies_folder: copied.map(|(folder, size)| {
                let name = folder.file_name().unwrap_or_default().to_string_lossy();
                format!("“{name}” ({})", amount::size(size))
            }),
            steam,
            components_only: !components.is_empty(),
            needed_by: self.needed_by(&components)?,
            missing,
            asks_which,
        })
    }
}

impl Core {
    /// Programs that lack one of these components, the one opened last first.
    fn needed_by(&self, components: &[String]) -> Result<Vec<String>> {
        if components.is_empty() {
            return Ok(Vec::new());
        }
        let mut found = Vec::new();
        for b in self.store.list()?.iter().filter(|b| b.kind == BottleKind::Program) {
            let sessions = self.store.sessions(b.id).logged("read sessions").unwrap_or_default();
            for p in b.programs.iter().filter(|p| p.shown) {
                let lacks = Evidence::of(&self.layout(), b, p).components;
                if lacks.iter().any(|id| components.contains(id)) {
                    let opened = sessions.iter().find(|s| s.program == Some(p.id)).map(|s| s.started);
                    found.push((opened, p.id.to_string()));
                }
            }
        }
        found.sort_by(|a, b| b.cmp(a));
        Ok(found.into_iter().map(|(_, id)| id).collect())
    }
}

/// What the job is told when the person agrees, so that it would refuse with the figure that the question names.
fn order(given: &Inspection, parts: Vec<PathBuf>) -> What {
    let file = Box::new(given.clone());
    if is_steam_setup(given) {
        What::Steam {
            local: Some(given.path.clone()),
        }
    } else if parts.is_empty() {
        What::File(file)
    } else {
        What::Program { file, parts }
    }
}

/// Has Steam wrapped the program, so that it does not start without Steam?
fn needs_steam(i: &Inspection) -> bool {
    matches!(i.kind, FileKind::Program(_))
        && oc_inspect::is_wrapped_by_steam(&i.path)
            .logged("look for Steam's wrapping")
            .unwrap_or(false)
}

/// What is inside a folder decides. An archive or disc image is only looked into when it is added.
fn inside(given: &Inspection) -> Result<Option<Inspection>> {
    let file = match &given.kind {
        FileKind::Folder => match choose_program(&given.path, &given.title)? {
            Choice::One(file) => file,
            Choice::Ask(_) | Choice::Components(_) => return Ok(None),
            Choice::None => {
                let detail = format!("no program in {}", given.path.display());
                return Err(OcError::new(Code::NotAWindowsFile, detail));
            }
        },
        FileKind::Disc { start: Some(file) } => file.clone(),
        _ => return Ok(None),
    };
    oc_inspect::inspect(&file).map(Some)
}

/// The bottle that has a program with this name, whatever its version.
fn suggested<'a>(title: &str, bottles: &'a [BottleFile]) -> Option<&'a BottleFile> {
    let wanted = plain(title);
    let fits = |name: &str| !wanted.is_empty() && plain(name) == wanted;
    bottles
        .iter()
        .find(|b| b.programs.iter().any(|p| p.shown && fits(&p.name)) || fits(&b.name))
}

/// `7-Zip 26.00 (x64) Setup` and `7-zip` are the same program. `Portal 2` is not `Portal`.
fn plain(name: &str) -> String {
    const NOISE: &str = "setup installer install update version x64 x86 arm64 64-bit 32-bit win64 win32";
    let is_version = |w: &str| {
        let number = w.strip_prefix('v').unwrap_or(w);
        number.contains('.') && number.chars().all(|c| c.is_ascii_digit() || c == '.')
    };
    let name = name.to_lowercase();
    let words = name.split(|c: char| c.is_whitespace() || "()[]_,".contains(c));
    let words = words.filter(|w| !w.is_empty() && !is_version(w) && NOISE.split(' ').all(|n| n != *w));
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_finds_its_program() {
        let bottle = |name: &str| {
            let mut b = oc_testkit::bottle(name);
            b.programs.push(oc_testkit::program(name, r"C:\a.exe"));
            b
        };
        let bottles = [bottle("Notepad++"), bottle("7-Zip File Manager"), bottle("Portal")];
        let name = |title| suggested(title, &bottles).map(|b| b.name.as_str());
        assert_eq!(name("Notepad++ Installer v8.9.1"), Some("Notepad++"));
        assert_eq!(name("Notepad++"), Some("Notepad++"));
        assert_eq!(name("Portal 2"), None);
        assert_eq!(name("Setup"), None);
        assert_eq!(plain("7-Zip 26.00 (x64) Setup"), "7-zip");
    }

    #[test]
    fn steam_is_told_from_its_name_and_maker() {
        let mut i = oc_testkit::installer(Path::new("/x/SteamSetup.exe"), InstallerFamily::Nsis);
        assert!(!is_steam_setup(&i));
        let mut pe = oc_testkit::pe_info();
        pe.version.company = "Valve Corporation".into();
        i.kind = FileKind::Installer {
            family: Some(InstallerFamily::Nsis),
            pe: Some(pe),
        };
        assert!(is_steam_setup(&i));
        i.path = "/x/Half-Life.exe".into();
        assert!(!is_steam_setup(&i));
    }
}
