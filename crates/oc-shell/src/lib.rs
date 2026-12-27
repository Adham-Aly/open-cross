//! Windows shell formats: icons, shortcuts and registry text files.
//!
//! Everything read here may come from a Windows program that wants to do harm. Files are opened without waiting on pipes,
//! sizes found in a file never decide how much memory is taken, and damaged data gives an error or "nothing", never a panic.

mod icon;
mod input;
mod lnk;
mod registry;
mod search;
mod uninstall;
mod windows;

pub use icon::{icns, icon_from, icon_png, program_icon};
pub use lnk::{Shortcut, shortcut_from};
pub use registry::{RegKey, RegValue, Registry};
pub use search::search_folders;
pub use uninstall::{UninstallEntry, uninstall_entries};
pub use windows::icon_location;
