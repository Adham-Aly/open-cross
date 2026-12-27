//! Processes of the engine: listing, ending, locks, windows and resource use. Also runs macOS's own tools.
//!
//! A process is identified by its ID together with its start time (`start_time`), because macOS uses process IDs again.
//! Only processes in a sandbox that may read the tree of a bottle are looked at closely; of all others nothing is read but
//! when they started, whether they are in one, and for `runs` the name of their file.

mod exit;
mod gpu;
mod list;
mod lock;
pub mod mac;
mod sys;
mod tool;
mod usage;
mod window;

pub use exit::{End, kill};
pub use gpu::graphics_time;
pub use list::processes_of;
pub use lock::lock_holder;
pub use tool::run_tool;
pub use usage::{Usage, usage};
pub use window::{
    activate, covers_screen, has_window, has_window_of, is_in_front, is_on_screen, main_screen, since_key,
    since_modifier, since_press, window_owner,
};

/// When the process started: microseconds since 1970 by the clock of that moment.
///
/// The kernel notes the value once. It stays the same when the process executes another program or somebody sets the
/// clock, so together with the ID it names one process for good. None when there is no such process, when it has ended
/// (also while its parent has not collected it yet), and when it belongs to somebody else.
pub fn start_time(pid: i32) -> Option<u64> {
    sys::start_time(pid).ok().flatten()
}

/// Does this user run a program whose file has this name? Yes, when that cannot be told.
pub fn runs(name: &str) -> bool {
    let is_it = |pid: i32| sys::program(pid).is_some_and(|p| p.file_name().is_some_and(|n| n == name));
    sys::own_user_pids().map_or(true, |pids| pids.into_iter().any(is_it))
}
