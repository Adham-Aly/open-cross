//! The releases of the engine this app knows, and which of them this Mac gets. The facts are in `data/engines.toml`.

use oc_model::*;
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    engine: Vec<Release>,
}

/// The fields are explained in the table.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub id: EngineId,
    pub(crate) wine: String,
    macos: Macos,
    pub(crate) team: String,
    pub(crate) signed: String,
    pub(crate) identity: String,
    pub(crate) template: u32,
    pub(crate) mullion: bool,
    pub(crate) d3d8: bool,
    pub(crate) hides_mono: bool,
    pub(crate) lingers: bool,
    pub(crate) visual_cpp: bool,
    pub(crate) steam_web: Vec<String>,
    pub(crate) rgss3: String,
    pub(crate) afp: bool,
    #[serde(default)]
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) archive: Download,
    pub(crate) mono: Option<Download>,
    pub(crate) gecko: Gecko,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Macos {
    from: String,
    before: Option<String>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Gecko {
    pub version: String,
    pub x86: Download,
    pub x64: Download,
}

static TABLE: LazyLock<Vec<Release>> = LazyLock::new(|| {
    let table: Table = toml::from_str(include_str!("../data/engines.toml")).expect("tests read this file too");
    table.engine
});

/// The bundle ID by which macOS knows every program of the engine: for its preferences, its caches and App Nap. The sandbox
/// opens the cache of this name.
pub const IDENTITY: &str = "app.mach9.loader";

/// How the names of the tests' engines begin.
const STAND_IN: &str = "fake-";

/// The newest first.
pub fn releases() -> &'static [Release] {
    &TABLE
}

/// None for one that only a later version of the app knows.
pub fn release(id: &EngineId) -> Option<&'static Release> {
    releases().iter().find(|r| r.id == *id)
}

/// Has a program that uses this engine the alternative graphics? The tests' stand-in counts as the newest.
pub fn has_alternative_graphics(id: &EngineId) -> bool {
    release(id).unwrap_or(&releases()[0]).mullion
}

/// Is its own Visual C++ runtime as good as Microsoft's?
pub fn has_visual_cpp(id: &EngineId) -> bool {
    release(id).unwrap_or(&releases()[0]).visual_cpp
}

/// The engine for this Mac: the newest one that its macOS runs. An older macOS than any of them needs is refused at the
/// start of the app (`oc_proc::mac::check`).
pub fn engine_id() -> EngineId {
    this_macs().id.clone()
}

pub(crate) fn this_macs() -> &'static Release {
    for_macos(&oc_proc::mac::version())
}

fn for_macos(version: &str) -> &'static Release {
    let oldest = releases().last().expect("tests read this file too");
    releases().iter().find(|r| r.runs_on(version)).unwrap_or(oldest)
}

/// Can this Mac run it? False for one that only a later version of the app knows.
pub fn runs_here(id: &EngineId) -> bool {
    let is_stand_in = cfg!(debug_assertions) && id.0.starts_with(STAND_IN);
    is_stand_in || release(id).is_some_and(|r| r.runs_on(&oc_proc::mac::version()))
}

/// One that only a later version of the app knows is newer than all others.
pub fn is_newer(id: &EngineId, than: &EngineId) -> bool {
    let place = |id: &EngineId| releases().iter().position(|r| r.id == *id).map_or(0, |at| at + 1);
    place(id) < place(than)
}

/// Was it the newest one for the macOS that it begins with? Then a Mac that works with it gets another because of a newer macOS,
/// and otherwise because of a newer version of the app.
pub fn is_newest_of_its_macos(id: &EngineId) -> bool {
    release(id).is_some_and(|r| for_macos(&r.macos.from).id == r.id)
}

impl Release {
    /// Otherwise its programs need help to go by [`IDENTITY`].
    pub(crate) fn loader_is_app(&self) -> bool {
        self.identity == IDENTITY
    }

    fn runs_on(&self, macos: &str) -> bool {
        let before = self.macos.before.as_deref();
        !oc_proc::mac::is_older(macos, &self.macos.from) && before.is_none_or(|b| oc_proc::mac::is_older(macos, b))
    }

    /// All files a setup needs, the engine first.
    pub(crate) fn downloads(&self) -> Vec<Download> {
        let engine = [&self.archive].into_iter().chain(&self.mono);
        engine.chain(self.gecko.packages()).cloned().collect()
    }
}
impl Gecko {
    /// For 32-bit and for 64-bit programs.
    pub fn packages(&self) -> [&Download; 2] {
        [&self.x86, &self.x64]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn id(version: &str) -> EngineId {
        EngineId(format!("mach9-{version}"))
    }

    #[test]
    fn every_macos_gets_the_newest_engine_it_runs() {
        for (macos, engine) in [
            ("26.6", "0.4.0"),
            ("26.7.3", "0.4.0"),
            ("26.10", "0.4.0"),
            ("27.0", "0.9.0-rc.1"),
            ("27.2.1", "0.9.0-rc.1"),
            ("28.0", "0.9.0-rc.1"),
        ] {
            assert_eq!(for_macos(macos).id, id(engine), "{macos}");
        }
    }

    #[test]
    fn why_a_bottle_gets_a_newer_engine() {
        assert!(is_newest_of_its_macos(&id("0.4.0")));
        assert!(!is_newest_of_its_macos(&id("0.3.0")));
        assert!(!is_newest_of_its_macos(&EngineId("fake-1".into())));
    }

    /// Otherwise the app would start on a Mac without an engine for it, or refuse one that has one.
    #[test]
    fn the_oldest_engine_begins_where_the_app_does() {
        let oldest = releases().last().unwrap();
        assert_eq!(oldest.macos.from, brand::MINIMUM_MACOS);
        for pair in releases().windows(2) {
            assert!(
                oc_proc::mac::is_older(&pair[1].macos.from, &pair[0].macos.from),
                "the newest first"
            );
        }
    }

    #[test]
    fn the_order_is_that_of_the_table() {
        let (new, old, unknown) = (id("0.9.0-rc.1"), id("0.4.0"), id("9.0"));
        assert!(is_newer(&new, &old) && !is_newer(&old, &new) && !is_newer(&new, &new));
        assert!(is_newer(&unknown, &new) && !is_newer(&new, &unknown));
        assert!(!runs_here(&unknown) && runs_here(&engine_id()) && runs_here(&oc_testkit::engine_id()));
    }

    #[test]
    fn the_table_is_complete() {
        let mut ids = HashSet::new();
        for r in releases() {
            assert!(ids.insert(&r.id), "{:?} is there twice", r.id);
            // That it is the right one, only the engine can tell: tools/macos_check.py engines.
            assert!(r.identity.contains('.'), "{:?} names no identity", r.id);
            for d in r.downloads() {
                assert!(
                    d.url.starts_with("https://") && d.url.ends_with(&format!("/{}", d.file_name)),
                    "{d:?}"
                );
                assert!(
                    d.sha256.len() == 64 && d.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
                    "{d:?}"
                );
                assert!(d.size > 1_000_000, "{d:?}");
            }
            assert!(
                r.gecko
                    .packages()
                    .iter()
                    .all(|d| d.file_name.contains(&r.gecko.version))
            );
        }
    }
}
