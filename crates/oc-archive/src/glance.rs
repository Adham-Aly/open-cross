//! What is this, seen while it is still being dragged: what adding it would do, or why it cannot be used.

use crate::belongs::program_folder;
use crate::choose::{Choice, choose_program, is_game};
use crate::is_general_place;
use crate::names::{has_extension, is_component, name_of, stem_of};
use oc_inspect::{Around, Missing, Why, redistributable};
use oc_model::*;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Glance {
    /// A program to add as it is. `is_game` only says what to call it.
    Open {
        title: String,
        is_game: bool,
    },
    /// Something that installs a program.
    Install {
        title: String,
    },
    /// Only unpacking it tells what is in it.
    Archive,
    /// Several programs, of which a person has to choose.
    Several,
    /// Nothing but Microsoft's installers for what programs need: they are for a program that is there already.
    Components,
    Cannot(Cannot),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cannot {
    /// An app for macOS, or a folder with one.
    MacApp,
    /// A disk image or an installer for macOS.
    MacDisk,
    /// It only says where a program is on the computer it was made on, or on the internet.
    Shortcut,
    /// For phones or for Linux.
    OtherSystem,
    /// From the Microsoft Store.
    StorePackage,
    /// The download is not finished.
    Unfinished,
    /// A part of a program, to be dropped on that program or added with its whole folder.
    Library,
    Driver,
    /// Taken out of its folder, or not copied whole: what is missing.
    Incomplete(Vec<String>),
    /// A folder without a program for Windows.
    NoProgram,
    ForDos,
    ForArm32,
    Damaged,
    /// macOS keeps it closed, or it is not there.
    Unreadable,
    /// Any other file.
    Other,
}

/// `has` says whether Windows, or a component that would be added, has a library of this name: what [`oc_inspect::needs`] asks.
/// `home` is `Layout::home`.
pub fn glance(path: &Path, home: &Path, has: &dyn Fn(&str, Arch) -> bool) -> Glance {
    if let Some(cannot) = by_name(path) {
        return Glance::Cannot(cannot);
    }
    look(path, home, has).unwrap_or_else(|e| {
        Glance::Cannot(match e.code {
            Code::Unsupported16Bit => Cannot::ForDos,
            Code::UnsupportedArm32 => Cannot::ForArm32,
            Code::UnsupportedStorePackage => Cannot::StorePackage,
            Code::DamagedFile | Code::ArchiveUnreadable | Code::DiscUnreadable => Cannot::Damaged,
            Code::NotFound | Code::NoAccess => Cannot::Unreadable,
            _ => match oc_inspect::pe_info(path) {
                Ok(pe) if pe.is_dll => Cannot::Library,
                Ok(_) => Cannot::Driver,
                Err(_) => Cannot::Other,
            },
        })
    })
}

/// The program that is meant by one that was picked inside its folder, so that both ways lead to the same one: a crash handler
/// or an uninstaller stands for the program, and the game itself for the starter that the makers put in front of it.
/// Everything else is what the person chose.
pub fn meant_program(picked: &Path, home: &Path) -> Result<PathBuf> {
    let found = oc_inspect::inspect(picked)?;
    let folder = program_folder(&found, home);
    let Some(Choice::One(main)) = folder.map(|folder| choose_program(&folder, "")).transpose()? else {
        return Ok(picked.to_owned());
    };
    let title = [name_of(&main)];
    let stands_for_it = is_component(stem_of(picked), &title) && redistributable(picked)?.is_none();
    let is_started = main != picked && oc_inspect::started_by(&main).iter().any(|started| started == picked);
    Ok(if stands_for_it || is_started {
        main
    } else {
        picked.to_owned()
    })
}

fn by_name(path: &Path) -> Option<Cannot> {
    const KINDS: [(&[&str], Cannot); 7] = [
        (&["app"], Cannot::MacApp),
        (&["dmg", "pkg", "mpkg"], Cannot::MacDisk),
        (&["lnk", "url", "webloc", "inetloc", "pif", "website"], Cannot::Shortcut),
        (
            &["apk", "ipa", "deb", "rpm", "appimage", "flatpak"],
            Cannot::OtherSystem,
        ),
        (
            &["crdownload", "part", "partial", "download", "opdownload"],
            Cannot::Unfinished,
        ),
        (&["sys", "inf"], Cannot::Driver),
        (&["dll", "ocx"], Cannot::Library),
    ];
    let known = KINDS.iter().find(|(endings, _)| has_extension(path, endings));
    known.map(|(_, cannot)| cannot.clone())
}

fn look(path: &Path, home: &Path, has: &dyn Fn(&str, Arch) -> bool) -> Result<Glance> {
    let given = oc_inspect::inspect(path)?;
    let program = match &given.kind {
        FileKind::Zip { .. } => return Ok(Glance::Archive),
        FileKind::Installer { .. } if redistributable(path)?.is_some() => return Ok(Glance::Components),
        FileKind::Installer { .. } | FileKind::Disc { .. } => return Ok(Glance::Install { title: given.title }),
        FileKind::Program(_) if redistributable(path)?.is_some() => return Ok(Glance::Components),
        FileKind::Program(_) => meant_program(path, home)?,
        // Looking through a whole Downloads folder or a disk would take long, and nobody means it.
        FileKind::Folder if is_general_place(path, home) => return Ok(Glance::Cannot(Cannot::Other)),
        FileKind::Folder => match choose_program(path, &given.title)? {
            Choice::One(program) => program,
            Choice::Ask(_) => return Ok(Glance::Several),
            Choice::Components(_) => return Ok(Glance::Components),
            Choice::None => return Ok(Glance::Cannot(without_program(path))),
        },
    };
    let found = match program == path {
        true => given,
        false => oc_inspect::inspect(&program)?,
    };
    if let FileKind::Installer { .. } = found.kind {
        return Ok(Glance::Install { title: found.title });
    }
    let missing = missing(&program, path, has)?;
    if !missing.is_empty() {
        return Ok(Glance::Cannot(Cannot::Incomplete(missing)));
    }
    Ok(Glance::Open {
        title: found.title,
        is_game: is_game(&program),
    })
}

/// A folder with an app for macOS in it was made for macOS.
fn without_program(folder: &Path) -> Cannot {
    let inside = std::fs::read_dir(folder).into_iter().flatten().flatten();
    match inside.into_iter().any(|entry| has_extension(&entry.path(), &["app"])) {
        true => Cannot::MacApp,
        false => Cannot::NoProgram,
    }
}

/// The program's own files without which it cannot start.
pub(crate) fn missing(program: &Path, given: &Path, has: &dyn Fn(&str, Arch) -> bool) -> Result<Vec<String>> {
    let mut missing = oc_inspect::missing_parts(program)?;
    let around = Around {
        root: if given.is_dir() {
            given
        } else {
            program.parent().unwrap_or(given)
        },
        folders: &[],
        has,
    };
    let needed = oc_inspect::needs(program, &around)?.into_iter();
    missing.extend(needed.filter(matters).map(|m| m.dll));
    Ok(missing)
}

/// Can the program not start without it, and could the person have it?
pub(crate) fn matters(m: &Missing) -> bool {
    m.at_start && m.why != Why::DebugRuntime
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::tests::runtime;
    use oc_inspect::samples::{self, Pe};
    use std::fs;

    fn at(files: &[(&str, Vec<u8>)], path: &str) -> Glance {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        for (name, data) in files {
            fs::create_dir_all(top.join(name).parent().unwrap()).unwrap();
            fs::write(top.join(name), data).unwrap();
        }
        let has = |dll: &str, _| ["kernel32.dll", "d3d11.dll"].contains(&dll);
        glance(&top.join(path), &top.join("Home"), &has)
    }
    fn open(title: &str, is_game: bool) -> Glance {
        Glance::Open {
            title: title.into(),
            is_game,
        }
    }

    fn unity() -> Vec<(&'static str, Vec<u8>)> {
        let game = Pe {
            imports: vec!["UnityPlayer.dll".into()],
            ..Pe::named("Rocket", "Rocket")
        };
        let engine = Pe {
            dll: true,
            imports: vec!["d3d11.dll".into()],
            ..Pe::default()
        };
        vec![
            ("Rocket/Rocket.exe", game.build()),
            ("Rocket/UnityPlayer.dll", engine.build()),
            ("Rocket/Rocket_Data/a", vec![]),
            ("Rocket/UnityCrashHandler64.exe", samples::program()),
        ]
    }

    #[test]
    fn the_program_and_its_folder_are_the_same() {
        for path in ["Rocket", "Rocket/Rocket.exe", "Rocket/UnityCrashHandler64.exe"] {
            assert_eq!(at(&unity(), path), open("Rocket", true), "{path}");
        }
    }

    #[test]
    fn a_game_and_its_starter_are_the_same() {
        let game = Pe::named("Rocket", "Rocket");
        let files = [
            ("Rocket/Rocket.exe", Pe::named("Rocket", "Rocket").build()),
            ("Rocket/Rocket/Binaries/Win64/Rocket-Win64-Shipping.exe", game.build()),
            ("Rocket/Engine/a", vec![]),
        ];
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        for (name, data) in &files {
            fs::create_dir_all(top.join(name).parent().unwrap()).unwrap();
            fs::write(top.join(name), data).unwrap();
        }
        let meant = |name: &str| meant_program(&top.join(name), &top.join("Home")).unwrap();
        for (name, _) in &files[..2] {
            assert_eq!(meant(name), top.join("Rocket/Rocket.exe"), "{name}");
        }
    }

    #[test]
    fn a_program_out_of_its_folder() {
        let alone = [("Rocket.exe", unity()[0].1.clone())];
        let missing = Cannot::Incomplete(vec!["Rocket_Data".into(), "unityplayer.dll".into()]);
        assert_eq!(at(&alone, "Rocket.exe"), Glance::Cannot(missing));
        let own = Pe {
            imports: vec!["engine.dll".into()],
            ..Pe::default()
        }
        .build();
        let missing = Cannot::Incomplete(vec!["engine.dll".into()]);
        assert_eq!(at(&[("Tool/Tool.exe", own)], "Tool"), Glance::Cannot(missing));
    }

    #[test]
    fn what_can_be_added() {
        let setup = Glance::Install { title: "Sample".into() };
        assert_eq!(at(&[("a.exe", samples::nsis())], "a.exe"), setup);
        assert_eq!(at(&[("Disk/setup.exe", samples::nsis())], "Disk"), setup);
        assert_eq!(at(&[("a.zip", samples::zip(&[("a", b"")]))], "a.zip"), Glance::Archive);
        let redist = runtime("Microsoft Windows Desktop Runtime - 8.0.4 (x64)");
        let files = [("Stuff/a.exe", redist)];
        assert_eq!(at(&files, "Stuff"), Glance::Components);
        assert_eq!(at(&files, "Stuff/a.exe"), Glance::Components);
        let two = [("x/a.exe", samples::program()), ("x/b.exe", samples::program())];
        assert_eq!(at(&two, "x"), Glance::Several);
    }

    #[test]
    fn what_cannot_be_used() {
        let nothing = || vec![];
        let library = Pe {
            dll: true,
            ..Pe::default()
        };
        let driver = Pe {
            driver: true,
            ..Pe::default()
        };
        let arm = Pe {
            machine: 0x01c4,
            ..Pe::default()
        };
        for (file, data, path, why) in [
            ("Chess.app/Contents/a", nothing(), "Chess.app", Cannot::MacApp),
            ("Chess/Chess.app/a", nothing(), "Chess", Cannot::MacApp),
            ("a.dmg", nothing(), "a.dmg", Cannot::MacDisk),
            ("Game.lnk", nothing(), "Game.lnk", Cannot::Shortcut),
            ("a.apk", nothing(), "a.apk", Cannot::OtherSystem),
            ("a.exe.crdownload", nothing(), "a.exe.crdownload", Cannot::Unfinished),
            ("a.dll", library.build(), "a.dll", Cannot::Library),
            ("a.sys", driver.build(), "a.sys", Cannot::Driver),
            ("a.exe", driver.build(), "a.exe", Cannot::Driver),
            ("Photos/a.png", nothing(), "Photos", Cannot::NoProgram),
            ("a.exe", samples::dos(), "a.exe", Cannot::ForDos),
            ("Old/a.exe", samples::windows_3(), "Old", Cannot::ForDos),
            ("a.exe", arm.build(), "a.exe", Cannot::ForArm32),
            ("a.exe", b"MZ".to_vec(), "a.exe", Cannot::Damaged),
            ("a.msix", nothing(), "a.msix", Cannot::StorePackage),
            ("a.txt", nothing(), "a.txt", Cannot::Other),
            ("a.txt", nothing(), "none.exe", Cannot::Unreadable),
        ] {
            assert_eq!(at(&[(file, data)], path), Glance::Cannot(why), "{path}");
        }
    }

    /// Every kind of file in the list is looked at, and none of them is refused by its name.
    #[test]
    fn the_list_and_the_look_agree() {
        for kind in oc_inspect::SUPPORTED {
            assert_eq!(by_name(&PathBuf::from(format!("a.{}", kind.ending))), None);
        }
    }
}
