//! An engine from a folder instead of the official download, for tests and `ocx`.

use crate::EngineSource;
use oc_bottles::safe_fs;
use oc_engine::{Mach9, engine_id, server_base, setup};
use oc_model::*;
use std::{fs, path::Path, path::PathBuf, process::Command, sync::Arc};

/// The folder holds `wine/`. Its signature is not checked.
pub struct GivenEngine(pub PathBuf);

fn engine(l: &Layout, id: EngineId) -> Mach9 {
    let folder = l.engine(&id);
    Mach9::with_engine(l.clone(), id, server_base(), folder)
}

impl EngineSource for GivenEngine {
    fn engine(&self, l: &Layout) -> Arc<dyn Engine> {
        Arc::new(engine(l, setup::in_use(l)))
    }

    /// Copies it to the engine's place, where the helper looks for it.
    fn set_up(&self, l: &Layout, _: &dyn Fetcher, _: Option<&Path>, p: &dyn Progress, c: &CancelToken) -> Result<()> {
        let folder = l.engine(&engine_id());
        // An update needs the internet, as with the real one.
        let earlier = setup::in_use(l);
        if offline().is_some() && earlier != engine_id() && setup::is_ready_as(l, &earlier) {
            return Err(OcError::new(Code::EngineDownload, format!("{OFFLINE} is set")));
        }
        if !folder.join("wine").exists() {
            // Under another name until it is complete.
            let new = folder.join("wine.new");
            let failed = |why: String| OcError::new(Code::EngineMissing, format!("{}: {why}", self.0.display()));
            safe_fs::remove_tree(&new)?;
            fs::create_dir_all(&folder).map_err(|e| failed(e.to_string()))?;
            let mut copy = Command::new("/bin/cp");
            let copy = copy.arg("-cRp").arg(self.0.join("wine")).arg(&new).output();
            let copy = copy.map_err(|e| failed(e.to_string()))?;
            if !copy.status.success() {
                return Err(failed(String::from_utf8_lossy(&copy.stderr).into_owned()));
            }
            fs::rename(&new, folder.join("wine")).map_err(|e| failed(e.to_string()))?;
        }
        setup::set_up_given(&engine(l, engine_id()), p, c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Silent;
    impl Progress for Silent {
        fn report(&self, _: Step, _: u64, _: Option<u64>) {}
    }

    #[test]
    fn a_copy_that_was_interrupted_is_made_again() {
        let dir = tempfile::tempdir().unwrap();
        let l = Layout::inside(&fs::canonicalize(dir.path()).unwrap());
        let wine = dir.path().join("given/wine");
        fs::create_dir_all(&wine).unwrap();
        for name in ["a", "b"] {
            fs::write(wine.join(name), name).unwrap();
        }
        let set_mode = |mode| fs::set_permissions(wine.join("b"), fs::Permissions::from_mode(mode)).unwrap();
        let source = GivenEngine(dir.path().join("given"));
        let set_up = || {
            let fetcher = oc_testkit::MockFetcher::new(&l);
            source.set_up(&l, &fetcher, None, &Silent, &CancelToken::default())
        };
        set_mode(0o000);
        assert_eq!(set_up().unwrap_err().code, Code::EngineMissing);
        set_mode(0o644);
        // It is no engine, but now it is here in full.
        assert!(set_up().is_err());
        assert_eq!(fs::read(l.engine(&engine_id()).join("wine/b")).unwrap(), b"b");
    }
}
