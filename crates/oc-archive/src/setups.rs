//! The set-up files that lie in the folder of a program, for one that does not start.

use crate::choose::{set_up_for, walk};
use crate::names::{Purpose, has_extension, name_of, purpose_of, stem_of};
use oc_inspect::{Redistributable, redistributable};
use oc_model::*;
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 12;
/// Of so many programs the insides are read.
const MOST_READ: usize = 400;

/// Something in the folder of a program that installs what it may need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupFile {
    pub path: PathBuf,
    /// "_CommonRedist/vcredist", or empty at the top.
    pub place: String,
    /// "Set-up for Microsoft Visual C++ 2022 (64-bit)".
    pub description: String,
    /// Ticked beforehand.
    pub is_likely: bool,
    /// One of Microsoft's that is known. Its commands install it without windows, if it has any.
    pub component: Option<Redistributable>,
}

/// All set-up files below `folder`, the likely ones first. `program` is the one that does not start, `missing` are the names
/// of the libraries that it lacks, and `is_there` tells what its bottle has already.
///
/// Likely is what brings something missing, and any of Microsoft's that runs by itself, is for programs of this kind and is
/// not there: its makers put it there for a reason. An installer of anything else, one that is not needed here and a batch
/// file are for the person to decide.
pub fn setup_files(
    folder: &Path,
    program: &Path,
    missing: &[String],
    is_there: &dyn Fn(&Redistributable) -> bool,
) -> Result<Vec<SetupFile>> {
    let arch = oc_inspect::started_by(program)
        .last()
        .and_then(|program| oc_inspect::pe_info(program).ok())
        .map(|pe| pe.arch);
    let files = walk(folder, MAX_DEPTH, |f| has_extension(f, &["exe", "msi", "bat", "cmd"]))?;
    let own = [stem_of(program)];
    let mut found: Vec<SetupFile> = files
        .into_iter()
        .filter(|path| path != program)
        .take(MOST_READ)
        .filter_map(|path| {
            let component = redistributable(&path).ok().flatten();
            let (description, is_likely) = match &component {
                Some(c) => {
                    let fits = arch.is_none() || c.arch.is_none() || c.arch == arch;
                    (set_up_for(c), !c.commands.is_empty() && fits && !is_there(c))
                }
                None => other(&path, &own, missing)?,
            };
            let place = path.parent()?.strip_prefix(folder).ok()?;
            Some(SetupFile {
                place: place.to_string_lossy().into_owned(),
                path,
                description,
                is_likely,
                component,
            })
        })
        .collect();
    // Stable: the nearest stay first.
    found.sort_by_key(|file| (!file.is_likely, file.component.is_none()));
    Ok(found)
}

/// Those of other makers. None for what installs nothing.
fn other(path: &Path, own: &[&str], missing: &[String]) -> Option<(String, bool)> {
    let stem = stem_of(path);
    let purpose = purpose_of(stem, own);
    if has_extension(path, &["bat", "cmd"]) {
        let installs = matches!(purpose, Some(Purpose::Installer | Purpose::Component));
        return installs.then(|| (format!("Runs the commands in “{}”", name_of(path)), false));
    }
    let lacks = |start: &str| missing.iter().any(|dll| dll.starts_with(start));
    let lower = stem.to_lowercase();
    // These do not say what they are in a way that every version has.
    for (part, words, is_missing) in [
        ("oalinst", "Set-up for OpenAL, for sound", lacks("openal")),
        ("physx", "Set-up for NVIDIA PhysX", lacks("physx")),
        (
            "prereqsetup",
            "Set-up for what games with the Unreal Engine need",
            !missing.is_empty(),
        ),
    ] {
        if lower.contains(part) {
            return Some((words.into(), is_missing));
        }
    }
    let about = oc_inspect::inspect(path).ok()?;
    let installs = matches!(about.kind, FileKind::Installer { .. }) && purpose != Some(Purpose::Uninstaller);
    installs.then(|| (format!("Set-up for {}", about.title), false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::tests::runtime;
    use oc_inspect::samples::{self, Pe};
    use std::fs;

    #[test]
    fn likely_ones_are_ticked_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let vc = |arch: &str, year: &str| {
            runtime(&format!(
                "Microsoft Visual C++ {year} Redistributable ({arch}) - 14.40.33810"
            ))
        };
        let files: [(&str, Vec<u8>); 11] = [
            ("Rocket.exe", samples::program()),
            ("redist/a.exe", vc("x64", "2015-2022")),
            ("redist/b.exe", vc("x86", "2015-2022")),
            ("redist/c.exe", vc("x64", "2013")),
            ("redist/oalinst.exe", samples::program()),
            ("redist/PhysX_setup.exe", samples::program()),
            ("bonus/other.msi", samples::msi("Screen Saver", &[])),
            ("install redist.bat", b"start redist".to_vec()),
            ("run.bat", b"start Rocket.exe".to_vec()),
            ("unins000.exe", samples::program()),
            ("notes.exe", samples::program()),
        ];
        for (name, data) in files {
            fs::create_dir_all(dir.path().join(name).parent().unwrap()).unwrap();
            fs::write(dir.path().join(name), data).unwrap();
        }
        let program = dir.path().join("Rocket.exe");
        let has_2013 = |c: &Redistributable| c.component == "vc2013";
        let found = setup_files(dir.path(), &program, &["openal32.dll".into()], &has_2013).unwrap();
        let shown: Vec<_> = found
            .iter()
            .map(|f| (name_of(&f.path), f.place.as_str(), f.description.as_str(), f.is_likely))
            .collect();
        assert_eq!(
            shown,
            [
                ("a.exe", "redist", "Set-up for Microsoft Visual C++ 2022 (64-bit)", true),
                ("oalinst.exe", "redist", "Set-up for OpenAL, for sound", true),
                (
                    "b.exe",
                    "redist",
                    "Set-up for Microsoft Visual C++ 2022 (32-bit)",
                    false
                ),
                (
                    "c.exe",
                    "redist",
                    "Set-up for Microsoft Visual C++ 2013 (64-bit)",
                    false
                ),
                (
                    "install redist.bat",
                    "",
                    "Runs the commands in “install redist.bat”",
                    false
                ),
                ("other.msi", "bonus", "Set-up for Screen Saver", false),
                ("PhysX_setup.exe", "redist", "Set-up for NVIDIA PhysX", false),
            ]
        );
    }

    #[test]
    fn a_program_of_32_bits_gets_those_for_32_bits() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("Old.exe");
        let old = Pe {
            machine: 0x014c,
            ..Pe::default()
        };
        fs::write(&program, old.build()).unwrap();
        for arch in ["x64", "x86"] {
            let text = format!("Microsoft Visual C++ 2013 Redistributable ({arch}) - 12.0.40664");
            fs::write(dir.path().join(format!("{arch}.exe")), runtime(&text)).unwrap();
        }
        let found = setup_files(dir.path(), &program, &[], &|_| false).unwrap();
        let ticked: Vec<_> = found.iter().map(|f| (name_of(&f.path), f.is_likely)).collect();
        assert_eq!(ticked, [("x86.exe", true), ("x64.exe", false)]);
    }
}
