//! A program that lacks files of its own, together with those that a person has picked for it.

use crate::{
    choose::{Choice, choose_program},
    folder, is_general_place, meant_program,
    names::{has_extension, name_of},
};
use oc_inspect::{Around, made_for, started_by};
use oc_model::*;
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
};

/// Entries looked at in the folders that a person has picked.
const MAX_ENTRIES: usize = 50_000;

/// What a program has got now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Completed {
    /// Files and folders of the person's, each under the name by which the program looks for it.
    pub parts: Vec<PathBuf>,
    /// What it still lacks, also of what these need themselves.
    pub missing: Vec<String>,
}

/// Finds what the program at `path`, or in that folder, lacks among `given`: files, or folders with them at any depth. Only
/// looks. `has` and `home` as for [`glance`](crate::glance).
///
/// Nothing of it: `not-in-it`. Only a library for another processor: `wrong-kind-of-file`.
pub fn complete(path: &Path, given: &[PathBuf], home: &Path, has: &dyn Fn(&str, Arch) -> bool) -> Result<Completed> {
    let Some(program) = program_of(path, home)? else {
        return Ok(Completed::default());
    };
    let mut wanted: VecDeque<String> = crate::glance::missing(&program, path, has)?.into();
    let Some(first) = wanted.front().cloned().filter(|_| !given.is_empty()) else {
        return Ok(Completed {
            parts: Vec::new(),
            missing: wanted.into(),
        });
    };
    let (place, arch) = (place_of(&program), oc_inspect::pe_info(&runs(&program))?.arch);
    let around = Around {
        root: if path.is_dir() { path } else { &place },
        folders: &[],
        has,
    };
    let given = Given::list(given)?;
    let (mut found, mut asked, mut unfit) = (Completed::default(), wanted.clone(), None);
    while let Some(name) = wanted.pop_front() {
        let is_library = has_extension(Path::new(&name), &["dll"]);
        let part = match given.find(&name, arch, is_library) {
            Ok(part) => part,
            Err(wrong) => {
                unfit.get_or_insert(wrong);
                None
            }
        };
        let Some(part) = part else {
            found.missing.push(name);
            continue;
        };
        if is_library {
            for m in oc_inspect::needs_at(&part, &place, arch, &around)? {
                if crate::glance::matters(&m) && !asked.contains(&m.dll) {
                    asked.push_back(m.dll.clone());
                    wanted.push_back(m.dll);
                }
            }
        }
        found.parts.push(part);
    }
    match unfit {
        _ if !found.parts.is_empty() => Ok(found),
        Some((file, is)) => Err(wrong_kind(&file, &is, arch)),
        None => Err(OcError::new(Code::NotInIt, format!("{first} is not among the files")).with("file", first)),
    }
}

/// Puts copies of `parts` where the program `start` looks for them. What is there stays.
pub fn lay(parts: &[PathBuf], start: &Path, c: &CancelToken, p: &dyn Progress) -> Result<()> {
    let place = place_of(start);
    for part in parts {
        let to = place.join(name_of(part));
        if to.symlink_metadata().is_err() {
            folder::copy_part(part, &to, c, p)?;
        }
    }
    Ok(())
}

/// None when nobody knows yet which one it is, or when it is no program.
fn program_of(path: &Path, home: &Path) -> Result<Option<PathBuf>> {
    let given = oc_inspect::inspect(path)?;
    Ok(match given.kind {
        FileKind::Program(_) => Some(meant_program(path, home)?),
        FileKind::Folder if !is_general_place(path, home) => match choose_program(path, &given.title)? {
            Choice::One(program) => {
                let is_program = matches!(oc_inspect::inspect(&program)?.kind, FileKind::Program(_));
                is_program.then_some(program)
            }
            _ => None,
        },
        _ => None,
    })
}

/// A batch file and the starter of an Unreal game start another program, and that one looks beside itself.
fn runs(program: &Path) -> PathBuf {
    started_by(program).pop().unwrap_or_else(|| program.to_owned())
}
fn place_of(program: &Path) -> PathBuf {
    runs(program).parent().unwrap_or(Path::new("/")).to_owned()
}

/// Files and folders that a person has picked, and what is in the folders, the nearest first.
struct Given(Vec<PathBuf>);

type Wrong = (PathBuf, Vec<Arch>);

impl Given {
    fn list(given: &[PathBuf]) -> Result<Self> {
        let real = |path: &PathBuf| fs::canonicalize(path).map_err(|e| crate::io_error("open", path, e));
        let mut all = given.iter().map(real).collect::<Result<Vec<_>>>()?;
        let mut at = 0;
        while at < all.len() && all.len() < MAX_ENTRIES {
            // Links are left out: they can lead anywhere, also back.
            let is_folder = all[at].symlink_metadata().is_ok_and(|m| m.is_dir());
            if is_folder {
                let inside = fs::read_dir(&all[at]).into_iter().flatten().flatten();
                let mut inside: Vec<_> = inside.map(|entry| entry.path()).collect();
                inside.sort();
                all.extend(inside);
            }
            at += 1;
        }
        Ok(Self(all))
    }

    /// `name` may lead through folders: then the first of them is the part. Fails with a library that has the name and is made
    /// for others.
    fn find(&self, name: &str, arch: Arch, is_library: bool) -> std::result::Result<Option<PathBuf>, Wrong> {
        let mut steps = name.split('\\');
        let top = steps.next().unwrap_or(name);
        let below: PathBuf = steps.collect();
        let mut wrong = None;
        for path in self.0.iter().filter(|p| name_of(p).eq_ignore_ascii_case(top)) {
            let Ok(about) = path.symlink_metadata() else { continue };
            let is_it = match is_library {
                true => about.is_file(),
                false => about.is_dir() && path.join(&below).exists(),
            };
            if !is_it {
                continue;
            }
            match made_for(path) {
                Ok(is) if is_library && !is.contains(&arch) => {
                    wrong.get_or_insert((path.clone(), is));
                }
                Err(_) if is_library => {}
                _ => return Ok(Some(path.clone())),
            }
        }
        wrong.map_or(Ok(None), Err)
    }
}

fn wrong_kind(file: &Path, is: &[Arch], wants: Arch) -> OcError {
    let name = |arch: &Arch| match arch {
        Arch::X86 => "x86",
        Arch::X64 => "x64",
        Arch::Arm64 => "arm64",
    };
    let (file, is) = (name_of(file), is.iter().map(name).collect::<Vec<_>>().join(", "));
    let detail = format!("{file} is made for {is}, and the program for {}", name(&wants));
    OcError::new(Code::WrongKindOfFile, detail)
        .with("file", file)
        .with("is", is)
        .with("wants", name(&wants))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oc_inspect::samples::Pe;

    struct Desk(tempfile::TempDir);
    impl Desk {
        fn new(files: &[(&str, Vec<u8>)]) -> Self {
            let desk = Self(tempfile::tempdir().unwrap());
            for (name, data) in files {
                fs::create_dir_all(desk.at(name).parent().unwrap()).unwrap();
                fs::write(desk.at(name), data).unwrap();
            }
            desk
        }
        fn at(&self, name: &str) -> PathBuf {
            self.0.path().canonicalize().unwrap().join(name)
        }
        fn complete(&self, program: &str, given: &[&str]) -> Result<Completed> {
            let given: Vec<_> = given.iter().map(|name| self.at(name)).collect();
            let has = |dll: &str, _| dll == "kernel32.dll";
            complete(&self.at(program), &given, &self.at("Home"), &has)
        }
        #[track_caller]
        fn is(&self, given: &[&str], parts: &[&str], missing: &[&str]) {
            let found = self.complete("Valley", given).unwrap();
            assert_eq!(found.parts, parts.iter().map(|p| self.at(p)).collect::<Vec<_>>());
            assert_eq!(found.missing, missing);
        }
    }
    fn pe(dll: bool, arch: Arch, imports: &[&str]) -> Vec<u8> {
        Pe {
            dll,
            machine: if arch == Arch::X86 { 0x014c } else { 0x8664 },
            imports: imports.iter().map(|i| i.to_string()).collect(),
            ..Pe::named("Valley", "Valley")
        }
        .build()
    }
    fn library(imports: &[&str]) -> Vec<u8> {
        pe(true, Arch::X64, imports)
    }

    fn valley() -> Desk {
        Desk::new(&[
            ("Valley/Valley.exe", pe(false, Arch::X64, &["core.dll", "sound.dll"])),
            ("Valley/level.dat", vec![1]),
            ("Mail/CORE.dll", library(&["deep.dll"])),
            // Beside the picked file, and picked by nobody.
            ("Mail/deep.dll", library(&[])),
            ("Old/core.dll", pe(true, Arch::X86, &[])),
            ("Backup/x86/core.dll", pe(true, Arch::X86, &[])),
            ("Backup/x64/core.dll", library(&[])),
            ("Backup/x64/sound.dll", library(&["kernel32.dll"])),
            ("Backup/notes.txt", vec![2]),
        ])
    }

    #[test]
    fn what_was_picked_and_what_is_still_missing() {
        let desk = valley();
        desk.is(&[], &[], &["core.dll", "sound.dll"]);
        desk.is(&["Mail/CORE.dll"], &["Mail/CORE.dll"], &["sound.dll", "deep.dll"]);
        desk.is(
            &["Mail/CORE.dll", "Mail/deep.dll", "Backup/x64/sound.dll"],
            &["Mail/CORE.dll", "Backup/x64/sound.dll", "Mail/deep.dll"],
            &[],
        );
        // In a folder, the one for the right processor.
        desk.is(&["Backup"], &["Backup/x64/core.dll", "Backup/x64/sound.dll"], &[]);
    }

    #[test]
    fn what_is_of_no_use_says_so() {
        let desk = valley();
        let e = desk.complete("Valley", &["Backup/notes.txt"]).unwrap_err();
        assert_eq!((e.code, e.params["file"].as_str()), (Code::NotInIt, "core.dll"));
        let e = desk.complete("Valley", &["Old/core.dll"]).unwrap_err();
        assert_eq!(e.code, Code::WrongKindOfFile);
        assert_eq!((e.params["is"].as_str(), e.params["wants"].as_str()), ("x86", "x64"));
        // Nothing is missing any more, so nothing is said about what was picked.
        fs::copy(desk.at("Backup/x64/core.dll"), desk.at("Valley/core.dll")).unwrap();
        fs::copy(desk.at("Backup/x64/sound.dll"), desk.at("Valley/sound.dll")).unwrap();
        desk.is(&["Backup/notes.txt"], &[], &[]);
    }

    #[test]
    fn a_folder_that_is_missing_itself() {
        let game = pe(false, Arch::X64, &["unityplayer.dll"]);
        let desk = Desk::new(&[
            ("Valley/Rocket.exe", game),
            ("Valley/UnityPlayer.dll", library(&[])),
            ("Download/Rocket_Data/a", vec![1]),
        ]);
        desk.is(&["Download"], &["Download/Rocket_Data"], &[]);
        desk.is(&["Download/Rocket_Data"], &["Download/Rocket_Data"], &[]);
    }

    #[test]
    fn parts_are_copied_beside_the_program() {
        struct Quiet;
        impl Progress for Quiet {
            fn report(&self, _: Step, _: u64, _: Option<u64>) {}
        }
        let desk = valley();
        fs::create_dir(desk.at("Download")).unwrap();
        fs::write(desk.at("Download/a"), "a").unwrap();
        let parts = ["Mail/CORE.dll", "Backup/x64/sound.dll", "Download"].map(|p| desk.at(p));
        let start = desk.at("Valley/Valley.exe");
        for _ in 0..2 {
            lay(&parts, &start, &CancelToken::default(), &Quiet).unwrap();
        }
        assert_eq!(fs::read(desk.at("Valley/core.dll")).unwrap(), library(&["deep.dll"]));
        assert_eq!(fs::read(desk.at("Valley/Download/a")).unwrap(), b"a");
        assert!(desk.at("Mail/CORE.dll").is_file() && desk.at("Download/a").is_file());
        assert_eq!(fs::read_dir(desk.at("Valley")).unwrap().count(), 5);
        // What the program has is its own.
        fs::write(desk.at("Valley/sound.dll"), "its own").unwrap();
        lay(&parts, &start, &CancelToken::default(), &Quiet).unwrap();
        assert_eq!(fs::read(desk.at("Valley/sound.dll")).unwrap(), b"its own");
    }
}
