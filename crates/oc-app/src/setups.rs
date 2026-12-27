//! Set-up files that came with a program. When it does not start, the person can have them run.

use crate::{
    App, Core,
    drops::Place,
    failure::Logged,
    jobs::Order,
    views::{SetupFile, path_text},
};
use oc_inspect::Redistributable;
use oc_model::*;
use oc_recover::Evidence;
use std::path::PathBuf;

/// How many came with a program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Count {
    pub all: u32,
    /// Those that have not run.
    pub left: u32,
    /// Those of them that may well help.
    pub likely: u32,
}

impl App {
    /// Those in the program's folder, in the order in which they should run.
    pub fn setup_files(&self, program: &str) -> Result<Vec<SetupFile>> {
        let core = &self.core;
        core.with(program, |b, p| {
            let shown = |f: oc_archive::SetupFile| {
                let file = f.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                SetupFile {
                    path: path_text(&f.path),
                    description: match f.place.is_empty() {
                        true => file.clone(),
                        false => format!("{file} · {}", f.place),
                    },
                    name: f.description.clone(),
                    is_likely: f.is_likely,
                    was_run: was_run(b, p, &f),
                }
            };
            Ok(core.setups(b, p)?.into_iter().map(shown).collect())
        })
    }

    /// Runs them one after the other, with one state to go back to, and then opens the program.
    pub fn run_setup_files(&self, program: &str, paths: &[String]) -> Result<String> {
        let core = &self.core;
        let order = core.with(program, |b, p| {
            core.require_quiet(b)?;
            Ok(Order::SetUp {
                bottle: b.id,
                program: p.id,
                files: paths.iter().map(PathBuf::from).collect(),
            })
        })?;
        self.start(order)
    }
}

fn is_there(b: &BottleFile, p: &ProgramEntry, c: &Redistributable) -> bool {
    let name = oc_install::listed_as(c, p.arch);
    let added = |a: &Addition| a.gone_in.is_none() && a.name == name;
    // What a component has brought for the other kind of programs is not noted there.
    let is_for_it = c.arch.is_none_or(|arch| arch == p.arch);
    (is_for_it && b.runtimes.contains_key(&c.component)) || b.additions.iter().any(added)
}
fn was_run(b: &BottleFile, p: &ProgramEntry, f: &oc_archive::SetupFile) -> bool {
    let is_it = |name: &str| f.path.file_name().is_some_and(|file| file.eq_ignore_ascii_case(name));
    let by_name = |a: &Addition| a.gone_in.is_none() && is_it(&a.name);
    f.component.as_ref().is_some_and(|c| is_there(b, p, c)) || b.additions.iter().any(by_name)
}

impl Core {
    fn setups(&self, b: &BottleFile, p: &ProgramEntry) -> Result<Vec<oc_archive::SetupFile>> {
        let place = Place::of(self, b, p)?;
        let missing = Evidence::of(&self.layout(), b, p).missing;
        let missing: Vec<String> = missing.into_iter().map(|m| m.dll).collect();
        oc_archive::setup_files(&place.whole, &place.file, &missing, &|c| is_there(b, p, c))
    }

    pub fn count_setups(&self, b: &BottleFile, p: &ProgramEntry) -> Option<Count> {
        if b.kind != BottleKind::Program {
            return None;
        }
        let found = self.setups(b, p).logged("look for set-up files")?;
        let left = || found.iter().filter(|f| !was_run(b, p, f));
        Some(Count {
            all: found.len() as u32,
            left: left().count() as u32,
            likely: left().filter(|f| f.is_likely).count() as u32,
        })
    }
}
