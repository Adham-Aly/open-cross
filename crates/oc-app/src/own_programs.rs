//! Our helper, launcher stub and Windows runner in `<support>/bin/`. Programs start through these copies, so they keep
//! working when the app is moved, replaced or deleted.

use crate::failure::io_error;
use oc_model::{Code, Layout, OcError, Result, brand};
use std::{
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

/// How long to wait before each new look at an app that is not whole: macOS may just be copying or replacing it.
const PATIENCE: [Duration; 3] = [
    Duration::from_millis(300),
    Duration::from_millis(900),
    Duration::from_millis(1800),
];

/// Says which version the copies are of. In the support folder.
const MARK: &str = "bin/version";

/// Where the originals are: in the app's bundle, or beside a developer's program.
pub fn originals() -> Result<PathBuf> {
    let own = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|e| io_error("find", Path::new("this program"), e))?;
    let folder = own.parent().unwrap_or(Path::new("/"));
    let bundled = folder.with_file_name("Resources").join("bin");
    Ok(if bundled.is_dir() { bundled } else { folder.into() })
}

/// `refresh`, also when a part of the app is missing for a moment, or for good while this version is in place already.
pub(crate) fn prepare(l: &Layout, from: &Path) -> Result<()> {
    let mut done = refresh(l, from);
    let mut waits = PATIENCE.iter();
    while let Err(e) = &done
        && e.code == Code::AppIncomplete
    {
        if is_in_place(l) {
            tracing::warn!("the copies of this version are used: {e}");
            return Ok(());
        }
        let Some(wait) = waits.next() else { break };
        thread::sleep(*wait);
        done = refresh(l, from);
    }
    done
}

fn is_in_place(l: &Layout) -> bool {
    let mark = fs::read_to_string(l.support.join(MARK)).unwrap_or_default();
    mark.lines().next() == Some(brand::VERSION) && [l.helper(), l.stub(), l.runner()].iter().all(|c| c.is_file())
}

/// Brings the copies up to date. They are replaced in one step each: programs that run from the old ones go on.
fn refresh(l: &Layout, from: &Path) -> Result<()> {
    let copies = [l.helper(), l.stub(), l.runner()];
    let mark = l.support.join(MARK);
    let bin = l.support.join("bin");
    let mut version = format!("{}\n", brand::VERSION);
    for copy in &copies {
        let original = original(from, copy);
        let m = fs::metadata(&original).map_err(|e| cannot_use("look at", &original, e))?;
        // The version alone would keep old copies while a new version is being made.
        version += &format!("{} {} {}.{:09}\n", name(copy), m.len(), m.mtime(), m.mtime_nsec());
    }
    if fs::read_to_string(&mark).is_ok_and(|v| v == version) && copies.iter().all(|c| c.is_file()) {
        return Ok(());
    }
    fs::create_dir_all(&bin).map_err(|e| io_error("create", &bin, e))?;
    for copy in &copies {
        put(&original(from, copy), copy).map_err(|e| cannot_use("copy", &original(from, copy), e))?;
    }
    fs::write(&mark, version).map_err(|e| io_error("write", &mark, e))?;
    tracing::info!("our own programs were copied from {}", from.display());
    Ok(())
}

fn cannot_use(doing: &str, original: &Path, e: io::Error) -> OcError {
    match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
            OcError::new(Code::AppIncomplete, format!("{} is missing", original.display())).caused_by(e)
        }
        _ => io_error(doing, original, e),
    }
}

fn name(path: &Path) -> &str {
    path.file_name().and_then(|n| n.to_str()).unwrap_or_default()
}

fn original(from: &Path, copy: &Path) -> PathBuf {
    from.join(name(copy))
}

fn put(from: &Path, to: &Path) -> io::Result<()> {
    let new = to.with_file_name(format!(".{}.new", name(to)));
    match fs::remove_file(&new) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    fs::copy(from, &new)?;
    // With the mark, macOS would ask before every program or refuse to start it.
    match rustix::fs::removexattr(&new, c"com.apple.quarantine") {
        Ok(()) | Err(rustix::io::Errno::NOATTR) => {}
        Err(e) => return Err(e.into()),
    }
    fs::set_permissions(&new, fs::Permissions::from_mode(0o755))?;
    // After a power failure the mark would otherwise vouch for a file with nothing in it.
    fs::File::open(&new)?.sync_all()?;
    fs::rename(&new, to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::fs::{XattrFlags, getxattr, setxattr};

    #[test]
    fn copies_are_refreshed_when_an_original_changes() {
        let dir = tempfile::tempdir().unwrap();
        let l = Layout::inside(dir.path());
        let from = dir.path().join("originals");
        fs::create_dir(&from).unwrap();
        assert_eq!(refresh(&l, &from).unwrap_err().code, Code::AppIncomplete);

        for copy in [l.helper(), l.stub(), l.runner()] {
            fs::write(from.join(name(&copy)), "one").unwrap();
        }
        let quarantine = c"com.apple.quarantine";
        setxattr(from.join("oc-runner.exe"), quarantine, b"0081;", XattrFlags::empty()).unwrap();
        refresh(&l, &from).unwrap();
        assert_eq!(fs::read(l.runner()).unwrap(), b"one");
        assert!(getxattr(l.runner(), quarantine, &mut [0u8; 64]).is_err());
        assert_eq!(fs::metadata(l.helper()).unwrap().mode() & 0o777, 0o755);

        // Up to date: not touched again.
        let before = fs::metadata(l.helper()).unwrap().ino();
        refresh(&l, &from).unwrap();
        assert_eq!(fs::metadata(l.helper()).unwrap().ino(), before);

        // Whoever has the old one open keeps it.
        let mut old = fs::File::open(l.helper()).unwrap();
        fs::write(from.join("opencross-helper"), "second").unwrap();
        refresh(&l, &from).unwrap();
        assert_eq!(fs::read(l.helper()).unwrap(), b"second");
        assert_eq!(io::read_to_string(&mut old).unwrap(), "one");

        // A copy that went missing comes back.
        fs::remove_file(l.stub()).unwrap();
        refresh(&l, &from).unwrap();
        assert!(l.stub().is_file());
    }
}
