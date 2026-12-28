//! Programs that do not start: why, what is worth trying, and what is remembered about it.
//!
//! The helper notices such a program and tries something else, also while the app is closed. The app installs components for it,
//! and shows the rest. Both work with what is here.

mod digest;
mod evidence;
mod film;
mod moving;
mod starts;
mod words;

pub use digest::settings as settings_digest;
pub use evidence::{Evidence, cause, engine_has, next, uses_graphics};
pub use film::UnityLog;
pub use moving::{is_from_newer, move_to, next_engine, untried_engine};
pub use oc_help::said;
pub use starts::{Starts, apply, tried, with_trial};
pub use words::{problem, stuck};

/// How many changes are tried for one opening by the person.
pub const TRIALS: u32 = 2;
