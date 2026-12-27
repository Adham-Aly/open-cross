//! What people change about a program: name, settings, shared folders, and whether it is in the grid.

use crate::{
    App, Core,
    app::id,
    failure::refused,
    library::chooser,
    place,
    sync::lock,
    views::{GraphicsChooser, SettingsView},
};
use oc_engine::env_name_allowed;
use oc_model::*;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Letters for shared folders. The others belong to Windows, discs, Steam games and the engine.
const LETTERS: std::ops::RangeInclusive<char> = 'M'..='X';
pub(crate) const NAME_LIMIT: usize = 100;

pub(crate) fn view(b: &BottleFile, p: &ProgramEntry) -> SettingsView {
    let s = &p.settings;
    SettingsView {
        // What the app has found is part of "automatic".
        graphics: match chooser(p) {
            GraphicsChooser::AfterFailedStart => Graphics::Automatic,
            _ => s.graphics,
        }
        .to_string(),
        maths: s.maths.to_string(),
        hide_direct3d12: s.hide_direct3d12,
        apple_opengl: s.apple_opengl,
        old_program_mode: s.old_program_mode,
        performance_overlay: s.performance_overlay,
        arguments: oc_install::join(&p.args),
        environment: s.env.iter().map(|(name, value)| format!("{name}={value}")).collect(),
        high_resolution: b.high_resolution,
        fast_sync: b.fast_sync,
        language: b.language.clone(),
    }
}

/// The settings a view stands for.
struct Checked {
    program: ProgramSettings,
    args: Vec<String>,
    language: String,
}

fn check(v: &SettingsView) -> Result<Checked> {
    if v.arguments.contains(char::is_control) {
        return Err(refused("The arguments have to be one line of text."));
    }
    let mut env = BTreeMap::new();
    for entry in &v.environment {
        let (name, value) = entry
            .split_once('=')
            .map(|(name, value)| (name.trim(), value))
            .ok_or_else(|| refused(&format!("“{entry}” is not of the form NAME=value.")))?;
        if !env_name_allowed(name) {
            return Err(refused(&format!("The variable “{name}” cannot be set for a program.")));
        }
        // Windows does not tell upper and lower case apart here.
        if env.keys().any(|n: &String| n.eq_ignore_ascii_case(name)) {
            return Err(refused(&format!("The variable “{name}” is there twice.")));
        }
        env.insert(name.to_owned(), value.to_owned());
    }
    let language = v.language.trim();
    if !language.is_empty() && !is_language(language) {
        return Err(refused(&format!("“{language}” is not a language like ja_JP.")));
    }
    let unknown = |what: &str, value: &str| refused(&format!("“{value}” is not a choice for {what}."));
    Ok(Checked {
        program: ProgramSettings {
            graphics: v.graphics.parse().map_err(|_| unknown("graphics", &v.graphics))?,
            maths: v.maths.parse().map_err(|_| unknown("arithmetic", &v.maths))?,
            hide_direct3d12: v.hide_direct3d12,
            apple_opengl: v.apple_opengl,
            old_program_mode: v.old_program_mode,
            performance_overlay: v.performance_overlay,
            env,
        },
        args: oc_install::split(&v.arguments),
        language: language.into(),
    })
}

/// `ja_JP`, `zh_Hans_CN`, or a language alone.
fn is_language(text: &str) -> bool {
    let mut parts = text.split('_');
    let first = parts.next().unwrap_or_default();
    matches!(first.len(), 2 | 3)
        && first.bytes().all(|b| b.is_ascii_lowercase())
        && parts.all(|p| matches!(p.len(), 2..=4) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

impl App {
    pub fn save_settings(&self, program: &str, settings: SettingsView) -> Result<()> {
        let new = check(&settings)?;
        let mut picked = false;
        let changed = self.core.change_program(program, &mut |b, at| {
            b.high_resolution = settings.high_resolution;
            b.fast_sync = settings.fast_sync;
            b.language.clone_from(&new.language);
            let p = &mut b.programs[at];
            let mut wanted = new.program.clone();
            if chooser(p) == GraphicsChooser::AfterFailedStart && wanted.graphics == Graphics::Automatic {
                wanted.graphics = p.settings.graphics;
            } else if wanted.graphics != p.settings.graphics || chooser(p) == GraphicsChooser::AfterFailedStart {
                // A choice of the person now, and no step of ours any more.
                p.fixes
                    .retain(|f| !matches!(f, FixId::CompatibleGraphics | FixId::AlternativeGraphics));
                if p.fixes.is_empty() {
                    (p.fixed_by_itself, p.set_by_fix) = (false, None);
                }
                // Undoing a fix that is left must not undo the person's choice.
                if let Some(set) = &mut p.set_by_fix {
                    (set.graphics, set.hide_direct3d12) = (None, None);
                }
                picked = true;
            }
            p.settings = wanted;
            p.args.clone_from(&new.args);
            Ok(())
        });
        let changed = changed.and_then(|()| {
            if picked {
                self.core.forget_attempts(program)
            } else {
                Ok(())
            }
        });
        changed.map_err(|e| match e.code {
            // The names were checked, so it is a value the engine's rules cannot hold.
            Code::BadData if !e.params.contains_key("file") => {
                refused("A value in the environment has characters that cannot be used.").caused_by(e)
            }
            _ => e,
        })
    }

    /// Also gives the program's Mac app the new name.
    pub fn rename(&self, program: &str, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.contains(char::is_control) || name.chars().count() > NAME_LIMIT {
            return Err(refused("A name has between 1 and 100 characters."));
        }
        let _change = self.core.changes.begin()?;
        self.core.change_program(program, &mut |b, at| {
            // The bottle is called like its main program, for as long as that has the name.
            if b.name == b.programs[at].name {
                b.name = name.into();
            }
            b.programs[at].name = name.into();
            Ok(())
        })?;
        self.core.build_launcher(id(program)?).map(drop)
    }

    /// Only the last visible program of a bottle cannot be hidden: nothing would lead to the bottle any more.
    pub fn set_shown(&self, program: &str, shown: bool) -> Result<()> {
        let _change = self.core.changes.begin()?;
        self.core.change_program(program, &mut |b, at| {
            b.programs[at].shown = shown;
            if b.programs.iter().any(|p| p.shown) {
                Ok(())
            } else {
                Err(refused(
                    "At least one program of an installation has to stay in the library.",
                ))
            }
        })?;
        self.core.build_launcher(id(program)?).map(drop)
    }

    /// Gives the program's bottle a Mac folder, under the first free letter. A folder it has already gets the new rights.
    pub fn add_folder(&self, program: &str, path: &str, writable: bool) -> Result<()> {
        let path = place::shareable(&self.core.layout(), Path::new(path))?;
        self.core.change_program(program, &mut |b, _| {
            if let Some(known) = b.folders.iter_mut().find(|f| f.path == path) {
                known.writable = writable;
                return Ok(());
            }
            let letter = LETTERS
                .into_iter()
                .find(|l| b.folders.iter().all(|f| f.letter != *l))
                .ok_or_else(|| refused("No more folders can be added. Remove one first."))?;
            b.folders.push(SharedFolder {
                letter,
                path: path.clone(),
                writable,
            });
            Ok(())
        })
    }

    pub fn remove_folder(&self, program: &str, letter: &str) -> Result<()> {
        self.core.change_program(program, &mut |b, _| {
            let before = b.folders.len();
            b.folders
                .retain(|f| !letter.eq_ignore_ascii_case(f.letter.encode_utf8(&mut [0; 4])));
            if b.folders.len() == before {
                return Err(refused("This folder is not shared with the program anymore."));
            }
            Ok(())
        })
    }
}

impl Core {
    /// Changes the bottle of a program. `change` gets the program's place in it.
    pub fn change_program(
        &self,
        program: &str,
        change: &mut dyn FnMut(&mut BottleFile, usize) -> Result<()>,
    ) -> Result<()> {
        self.with(program, |b, p| {
            self.change(b.id, &mut |b| {
                // It may have been removed since.
                let gone = || OcError::new(Code::NotFound, "the program was removed");
                let at = b.programs.iter().position(|e| e.id == p.id).ok_or_else(gone)?;
                change(b, at)
            })
        })
    }

    /// Makes the program's Mac app, or brings it up to date.
    pub fn build_launcher(&self, program: ProgramId) -> Result<PathBuf> {
        let built = {
            // Read under this lock: of two changes at the same time, the later one has to stay.
            let _one = lock(&self.launchers);
            let (b, at) = self.store.find(program)?;
            oc_launchers::build(&self.layout(), &b, &b.programs[at])
        };
        self.look_for_launchers();
        built
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain() -> SettingsView {
        view(&oc_testkit::bottle("A"), &oc_testkit::program("A", r"C:\a.exe"))
    }
    fn hint(v: SettingsView) -> String {
        check(&v).err().expect("a refusal").params["hint"].clone()
    }

    #[test]
    fn settings_come_back_as_they_were_shown() {
        let mut v = plain();
        v.graphics = "alternative".into();
        v.maths = "exact".into();
        v.arguments = r#"-w "two words" x\"y"#.into();
        v.environment = vec!["A=1=2".into(), "SDL_X=".into()];
        v.language = "zh_Hans_CN".into();
        v.apple_opengl = true;
        let new = check(&v).unwrap();
        assert_eq!(new.args, ["-w", "two words", "x\"y"]);
        let (mut b, mut p) = (oc_testkit::bottle("A"), oc_testkit::program("A", r"C:\a.exe"));
        b.language = new.language;
        (p.settings, p.args) = (new.program, new.args);
        v.arguments = oc_install::join(&p.args);
        assert_eq!(view(&b, &p), v);
    }

    #[test]
    fn refuses_settings_that_cannot_work() {
        for (name, value) in [("graphics", "best"), ("maths", "")] {
            let mut v = plain();
            *(if name == "maths" { &mut v.maths } else { &mut v.graphics }) = value.into();
            assert!(hint(v).contains("not a choice"));
        }
        for entry in ["PATH=/x", "wineprefix=x", "FEX_A=1", "no equals sign", "=x"] {
            hint(SettingsView {
                environment: vec![entry.into()],
                ..plain()
            });
        }
        assert!(
            hint(SettingsView {
                environment: vec!["a=1".into(), "A=2".into()],
                ..plain()
            })
            .contains("twice")
        );
        hint(SettingsView {
            arguments: "a\nb".into(),
            ..plain()
        });
        for language in ["japanese", "ja-JP", "JA", "ja_", "ja_../.."] {
            hint(SettingsView {
                language: language.into(),
                ..plain()
            });
        }
        assert!(
            ["ja_JP", "de", "", "fil_PH"]
                .iter()
                .all(|l| l.is_empty() || is_language(l))
        );
    }
}
