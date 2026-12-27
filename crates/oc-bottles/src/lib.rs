//! Bottle files, trees, cloning, locks and receipts.

mod added;
mod copies;
mod disk;
mod earlier;
mod failure;
pub mod files;
mod kept;
mod leaving;
mod lock;
mod progress;
mod proof;
mod registry;
mod removing;
pub mod safe_fs;
pub mod saves;
mod steam;
mod store;
mod walk;

pub use added::{addition_folder, as_added};
pub use copies::{BroughtBack, SavesCopy};
pub use earlier::{EarlierKind, EarlierSaves};
pub use failure::if_there;
pub use kept::{Added, SET_ASIDE};
pub use leaving::OLDER_COPIES;
pub use progress::PROGRAMS;
pub use removing::{Documents, Goes, Holds, LeftOut, SavePlace};
pub use steam::SteamFolder;
pub use store::{Exclusive, OTHER_SAVED_DATA, Shared, Store, USER_FOLDERS};
