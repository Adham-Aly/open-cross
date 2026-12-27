//! The types, traits, errors and messages every other crate shares. No file, network or process access.

pub mod bytes;
mod engine;
mod error;
mod files;
mod ids;
mod inspect;
mod launch;
mod messages;
mod names;
mod paths;
mod start;

/// Bytes that stay free on the disk after everything has been written, so that the Mac and Windows still work.
pub const KEPT_FREE: u64 = 300_000_000;

/// Names from `brand.toml`.
pub mod brand {
    include!(concat!(env!("OUT_DIR"), "/brand.rs"));
}

pub use engine::*;
pub use error::*;
pub use files::*;
pub use ids::*;
pub use inspect::*;
pub use launch::*;
pub use messages::*;
pub use paths::*;
pub use start::*;
