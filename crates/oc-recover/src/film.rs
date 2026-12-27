//! Games made with Unity write a log of their own, which alone tells that they get no pictures.

use oc_bottles::safe_fs;
use oc_engine::paths::to_mac;
use oc_model::*;
use std::{
    path::PathBuf,
    time::{Duration, SystemTime},
};

/// The file with the names of the maker and the game is tiny.
const NAMES: u64 = 4096;

/// Unity's log of one start.
#[derive(Clone, Debug)]
pub struct UnityLog {
    path: PathBuf,
    /// In seconds since 1970. What is older was written by an earlier start.
    since: u64,
}

impl UnityLog {
    /// None when the program is not made with Unity. The log need not be there yet.
    pub fn of(l: &Layout, b: &BottleFile, p: &ProgramEntry, since: u64) -> Option<Self> {
        let Target::Windows { path } = &p.target else {
            return None;
        };
        let stem = path.rsplit_once('.')?.0;
        let names = to_mac(b, l, b.live_tree, &format!(r"{stem}_Data\app.info"))?;
        let names = safe_fs::read(&names, NAMES).ok()?;
        let log = oc_help::unity_log(&String::from_utf8_lossy(&names))?;
        let path = to_mac(b, l, b.live_tree, &format!(r"C:\users\user\AppData\LocalLow\{log}"))?;
        Some(Self { path, since })
    }

    /// How long it is now. None before the program has written it.
    pub fn size(&self) -> Option<u64> {
        // A link in the tree could lead anywhere.
        let about = safe_fs::open_read(&self.path).ok()?.metadata().ok()?;
        let written = about.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        (written >= Duration::from_secs(self.since)).then_some(about.len())
    }

    pub fn path(&self) -> Option<&std::path::Path> {
        self.size().map(|_| self.path.as_path())
    }

    /// What the game cannot show: a film, or anything at all.
    pub fn trouble(&self) -> Option<Cause> {
        let said = oc_help::start_failure(&[self.path()?], &[])?.cause;
        matches!(said, Cause::NoFilm | Cause::ShowsNothing).then_some(said)
    }
}
