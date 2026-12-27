//! What else a person may want to open: many old games come with a program for their settings, and some with an editor or a
//! server.

use crate::choose::{is_for_testing, walk};
use crate::names::{
    Purpose, has_extension, is_component, is_framework_tool, is_same_but_for_variant, purpose_of, stem_of,
};
use oc_model::*;
use std::path::{Path, PathBuf};

/// A person reads through so many. `own_programs` knows all of them.
const MOST: usize = 8;
/// Of so many programs the insides are read.
const MOST_READ: usize = 400;

/// The other programs with windows beside `program`, the likely ones first: those for settings, then those with an icon, by
/// name. Nothing that installs, removes, updates or reports, nothing for its makers only, and no other variant of `program`
/// itself.
pub fn further_programs(program: &Path) -> Result<Vec<PathBuf>> {
    let Some(folder) = program.parent() else {
        return Ok(vec![]);
    };
    let own = stem_of(program);
    let is_for_people = |path: &PathBuf| {
        let stem = stem_of(path);
        path != program
            && !is_component(stem, &[own])
            && !is_framework_tool(stem, &[own])
            && !is_same_but_for_variant(stem, own)
            && matches!(oc_inspect::inspect(path), Ok(Inspection { kind: FileKind::Program(pe), .. })
                if pe.gui && !is_for_testing(&pe))
    };
    let beside = walk(folder, 0, |file| has_extension(file, &["exe"]))?;
    let mut found: Vec<PathBuf> = vec![];
    for path in beside.into_iter().take(MOST_READ).filter(is_for_people) {
        if !found
            .iter()
            .any(|f| is_same_but_for_variant(stem_of(f), stem_of(&path)))
        {
            found.push(path);
        }
    }
    found.sort_by_cached_key(|path| {
        let group = match purpose_of(stem_of(path), &[own]) {
            Some(Purpose::Settings | Purpose::Editor) => 0,
            None | Some(Purpose::Launcher) => 1,
            Some(_) => 2,
        };
        (group, !oc_inspect::has_icon(path).unwrap_or(false))
    });
    found.truncate(MOST);
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::name_of;
    use oc_inspect::samples::{self, Pe};
    use std::fs;

    fn of(files: &[(&str, &[u8])]) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        for (name, data) in [("Smoke.exe", &samples::program()[..])].iter().chain(files) {
            fs::create_dir_all(dir.path().join(name).parent().unwrap()).unwrap();
            fs::write(dir.path().join(name), data).unwrap();
        }
        let found = further_programs(&dir.path().join("Smoke.exe")).unwrap();
        found.iter().map(|path| name_of(path).to_owned()).collect()
    }

    #[test]
    fn settings_and_editors() {
        let program = samples::program();
        let console = Pe {
            gui: false,
            ..Pe::default()
        };
        let for_testing = Pe {
            imports: vec!["MSVCR100D.dll".into()],
            ..Pe::default()
        };
        assert_eq!(
            of(&[
                ("config.exe", &program),
                ("LevelEditor.exe", &program),
                ("LevelEditor64.exe", &program),
                ("Smoke64.exe", &program),
                ("Smoked.exe", &for_testing.build()),
                ("tool.exe", &console.build()),
                ("setup.exe", &samples::nsis()),
                ("unins000.exe", &program),
                ("CrashSender.exe", &program),
                ("javaw.exe", &program),
                ("broken.exe", b"MZ"),
                ("bin/other.exe", &program),
            ]),
            ["LevelEditor.exe", "config.exe"]
        );
    }

    #[test]
    fn of_many_the_likely_ones() {
        let program = samples::program();
        let with_icon = Pe {
            icon: true,
            ..Pe::default()
        };
        let with_icon = with_icon.build();
        let names: Vec<String> = (b'a'..=b'k').map(|c| format!("part-{}.exe", char::from(c))).collect();
        let mut files: Vec<(&str, &[u8])> = names.iter().map(|name| (name.as_str(), &program[..])).collect();
        files.extend([
            ("part-z.exe", &with_icon[..]),
            ("Settings.exe", &program),
            ("server.exe", &with_icon),
        ]);
        let found = of(&files);
        assert_eq!(found[..3], ["Settings.exe", "part-z.exe", "part-a.exe"]);
        assert_eq!(found.len(), 8);
    }
}
