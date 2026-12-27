//! Telling LaunchServices, which Finder, Spotlight and the Dock ask for names and icons.
//!
//! It also notices new apps by itself, only later. So a failure here is logged and nothing more.

use objc2_core_foundation::{CFArray, CFRetained, CFString, CFURL};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::NonNull;
use std::time::Duration;

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn LSRegisterURL(url: &CFURL, update: u8) -> i32;
    fn LSCopyApplicationURLsForBundleIdentifier(id: &CFString, error: *mut *mut u8) -> Option<NonNull<CFArray>>;
}

/// There is no public function for this, only Apple's tool.
const TOOL: &str =
    "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

pub fn register(bundle: &Path) {
    let Some(url) = CFURL::from_directory_path(bundle) else {
        tracing::warn!("no address for {}", bundle.display());
        return;
    };
    // SAFETY: LaunchServices only reads the address, which lives longer than the call.
    let status = unsafe { LSRegisterURL(&url, 1) };
    if status != 0 {
        tracing::warn!(status, "LaunchServices did not take {}", bundle.display());
    }
}

/// To be called while the bundle is still there.
pub fn forget(bundle: &Path) {
    /// Not worth a long wait.
    const LIMIT: Duration = Duration::from_secs(10);
    match oc_proc::run_tool(Command::new(TOOL).arg("-u").arg(bundle), LIMIT) {
        Ok(output) if output.status.success() => {}
        // It also fails for an app it does not know, which is as good.
        Ok(output) => tracing::debug!(
            "lsregister {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ),
        Err(e) => tracing::warn!("lsregister: {e}"),
    }
}

/// The apps with this bundle ID, wherever they are. macOS follows one that somebody moves, mostly within a moment. That is lost
/// when `forget` was called for the place it had. A copy that nobody has opened is not known.
pub fn with_id(id: &str) -> Vec<PathBuf> {
    // SAFETY: no error is asked for, and a function with Copy in its name hands over what it returns: a list of addresses.
    let urls = unsafe {
        LSCopyApplicationURLsForBundleIdentifier(&CFString::from_str(id), std::ptr::null_mut())
            .map(|urls| CFRetained::cast_unchecked::<CFArray<CFURL>>(CFRetained::from_raw(urls)))
    };
    let urls = urls.iter().flat_map(|urls| urls.iter());
    urls.filter_map(|url| url.to_file_path()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, thread, time::Instant};

    /// LaunchServices may take some milliseconds, and longer on a busy Mac, until it answers with what it was just told.
    fn becomes(id: &str, apps: usize) -> bool {
        let begun = Instant::now();
        while with_id(id).len() != apps {
            if begun.elapsed() > Duration::from_secs(60) {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
        true
    }

    #[test]
    fn launch_services_learns_and_forgets() {
        let run = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.run");
        let run = run.join(env::var("OC_WP").unwrap_or_else(|_| "oc-launchers".into()));
        fs::create_dir_all(&run).unwrap();
        let dir = tempfile::tempdir_in(run.canonicalize().unwrap()).unwrap();
        let app = dir.path().join("Größe & mehr.app");
        let id = format!("local.opencross.test.{}", oc_model::ProgramId::new());
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/MacOS/launcher"), fs::read("/usr/bin/true").unwrap()).unwrap();
        let mut info = plist::Dictionary::new();
        for (key, value) in [
            ("CFBundleIdentifier", id.as_str()),
            ("CFBundleExecutable", "launcher"),
            ("CFBundlePackageType", "APPL"),
        ] {
            info.insert(key.into(), value.into());
        }
        plist::Value::Dictionary(info)
            .to_file_xml(app.join("Contents/Info.plist"))
            .unwrap();

        assert!(with_id(&id).is_empty());
        register(&app);
        let learnt = becomes(&id, 1);
        forget(&app);
        assert!(learnt && becomes(&id, 0), "learnt: {learnt}");
    }
}
