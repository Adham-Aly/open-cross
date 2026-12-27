//! Test helpers: a fake engine folder, mock contracts, temporary layouts and sample data. Only for tests, so most of it
//! panics when something is wrong.

pub mod behaviour;
pub mod command_line;
mod engine;
mod home;
pub mod lnk;
pub mod machine;
pub mod mock;
pub mod pe;
pub mod programs;
pub mod registry;
mod samples;
pub mod tree;

pub use behaviour::Behaviour;
pub use engine::{ENGINE_VERSION, built_program, fake_engine, lay_out_engine};
pub use home::{TestHome, processes_in};
pub use mock::{Call, MockEngine, MockFetcher, Operation};
pub use pe::Pe;
pub use samples::*;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant, SystemTime},
};

/// Waits until `condition` holds. Panics with `what` when it does not within `limit`.
#[track_caller]
pub fn wait_until(what: &str, limit: Duration, mut condition: impl FnMut() -> bool) {
    let end = Instant::now() + limit;
    while !condition() {
        assert!(Instant::now() < end, "waited {limit:?} for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// As an app leaves it that is killed while it brings earlier saves back: the files folder has its place, and the tree `to` does
/// not. `bottle` is the bottle's own folder. Returns the note about it.
#[track_caller]
pub fn half_brought_back(bottle: &Path, files: &Path, (from, to): (u32, u32)) -> PathBuf {
    let mut mark = Command::new("/usr/bin/xattr");
    let mark = mark.args(["-w", "app.opencross.bringing", "this-one"]).arg(files);
    assert!(mark.status().expect("xattr").success());
    let journal = bottle.join("bringing.toml");
    let text = format!(
        "schema = 1\nfrom = {from}\nto = {to}\nmark = \"this-one\"\nat = {}\ncopy = \"1\"\n",
        now()
    );
    fs::write(&journal, text).expect("the note");
    journal
}

/// Seconds since 1970.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
