use crate::{Code, OcError, Result};
use objc2_foundation::{NSNumber, NSString, NSURL, NSURLVolumeAvailableCapacityForImportantUsageKey};
use std::path::Path;

/// Fails with `disk-full` and fills in `need` and `free`. `at` does not have to exist yet.
pub fn require_space(at: &Path, bytes: u64) -> Result<()> {
    let place = existing(at);
    let empty = rustix::fs::statvfs(place)
        .map(|fs| fs.f_bavail.saturating_mul(fs.f_frsize))
        .map_err(|e| {
            OcError::new(
                Code::Internal,
                format!("cannot read the free space at {}", place.display()),
            )
            .caused_by(e)
        })?;
    if empty >= bytes || free_on_demand(place).is_some_and(|free| free >= bytes) {
        Ok(())
    } else {
        Err(disk_full(at, Some(bytes)))
    }
}

/// For a write that failed. `need` may not be known.
pub fn disk_full(at: &Path, need: Option<u64>) -> OcError {
    let place = existing(at);
    let empty = rustix::fs::statvfs(place).map_or(0, |fs| fs.f_bavail.saturating_mul(fs.f_frsize));
    let free = empty.max(free_on_demand(place).unwrap_or(0));
    let detail = format!("{} has no room for {need:?} bytes, {free} free", at.display());
    OcError::disk_full(detail, need, free)
}

fn existing(at: &Path) -> &Path {
    at.ancestors().find(|path| path.exists()).unwrap_or(Path::new("."))
}

/// What the Finder calls available: macOS also makes room by deleting its own caches and snapshots.
fn free_on_demand(at: &Path) -> Option<u64> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(at.to_str()?));
    let mut value = None;
    // SAFETY: the key is a constant of Foundation. Its value is a number, which is checked below.
    unsafe { url.getResourceValue_forKey_error(&mut value, NSURLVolumeAvailableCapacityForImportantUsageKey) }.ok()?;
    u64::try_from(value?.downcast_ref::<NSNumber>()?.longLongValue()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_is_missing() {
        let folder = tempfile::tempdir().unwrap();
        let later = folder.path().join("not/there/yet");
        require_space(&later, 1).unwrap();
        let e = require_space(&later, u64::MAX).unwrap_err();
        assert_eq!(e.code, Code::DiskFull);
        assert!(e.params["need"].ends_with("\u{a0}TB"), "{:?}", e.params);
        assert_ne!(e.params["free"], "0\u{a0}KB");
        assert!(free_on_demand(folder.path()).is_some_and(|free| free > 0));
    }
}
