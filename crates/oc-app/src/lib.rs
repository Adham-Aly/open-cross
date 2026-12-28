//! The service behind the interface: the library, jobs, and everything people do with their programs.
//!
//! One `App` holds the lock on the support folder. Its functions are those of the Swift interface and may be called from
//! any thread. None of them holds a lock while it works: `Cache` and `Jobs` are locked for the moment it takes to read or
//! change them, bottles are locked on the disk by `Store`. Changes are told through `Events`, from a thread of their own.
//!
//! - `sync` and `disk` are what all of them stand on.
//! - `library` keeps what the files say, `watch` looks whether they changed, `background` does what takes time.
//! - `jobs` runs installs and downloads; `offer` looks at a file before.
//! - `look` says what something is while it is held over the window, `drops` adds what was dropped on a program.
//! - `starts` goes on with programs that did not start, `main_file` changes which file starts one, and
//!   `setups` runs the set-up files that came with one.
//! - `opening`, `programs`, `settings`, `fixes`, `tools`, `storage` and `steam` are what people do, and `removal`
//!   takes everything away again, with `outside` for what macOS keeps. `saves` says where a program has saved something and what goes with it, and makes copies of that.

mod amount;
mod app;
mod background;
mod bell;
mod changes;
mod disk;
mod doctor;
mod drops;
mod engines;
mod failure;
mod fixes;
mod given_engine;
mod jobs;
mod library;
mod logging;
mod look;
mod main_file;
mod nap;
mod offer;
mod opening;
mod outside;
mod own_programs;
mod place;
mod programs;
mod removal;
mod saves;
mod settings;
mod setups;
mod shown;
mod starts;
mod startup;
mod steam;
mod storage;
mod sync;
mod tools;
mod views;
mod watch;

pub(crate) use app::Core;
pub use app::{App, EngineSource, Opener, Options};
pub use doctor::{Health, NeedView, ProcessView};
pub use given_engine::GivenEngine;
pub use look::supported_types;
pub use nap::{Nap, NapPreference};
pub use oc_archive::Password;
pub use oc_bottles::EarlierKind;
pub use oc_install::join as join_arguments;
pub use opening::open_launcher;
pub use outside::{FindApps, Outside, Preferences, forget_preferences};
pub use own_programs::originals;
pub use saves::{
    DocumentsOffer, GamesFolder, GamesOffer, LeftOutOffer, PlaceKind, PlaceView, RemoveOffer, SavesBack, SavesCopy,
};
pub use shown::log_to_show;
pub use views::*;
