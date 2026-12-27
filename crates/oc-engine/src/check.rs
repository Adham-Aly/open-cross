//! Is this the engine we expect, and does macOS still let it run?

use crate::{Mach9, Release, io_error, plan::Place, releases, rules, work_folder};
use oc_model::*;
use std::{
    fs,
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

impl Mach9 {
    pub(crate) fn check_engine(&self) -> Result<()> {
        self.require_files()?;
        if self.official {
            verify_signature(&self.wine_folder().join(&self.release.signed), &self.release.team)?;
        }
        self.mono()?;
        self.version()
    }

    /// Wine Mono, by its real path inside the engine. The folder's name holds its version.
    pub(crate) fn mono(&self) -> Result<PathBuf> {
        let folder = self.wine_folder().join("share/wine/mono");
        let versions = fs::read_dir(&folder).into_iter().flatten().flatten();
        versions
            .filter(|e| e.file_name().to_string_lossy().starts_with("wine-mono-"))
            .max_by_key(fs::DirEntry::file_name)
            .and_then(|e| fs::canonicalize(e.path()).ok())
            .ok_or_else(|| OcError::new(Code::EngineDamaged, format!("no Wine Mono in {}", folder.display())))
    }

    /// The folder with the fonts that Wine brings itself.
    pub(crate) fn fonts(&self) -> PathBuf {
        let folder = self.wine_folder().join("share/wine/fonts");
        fs::canonicalize(&folder).unwrap_or(folder)
    }

    /// Starts the engine for a moment. It creates nothing and needs no tree, only an empty folder in its place.
    pub(crate) fn version(&self) -> Result<()> {
        let folder = tempfile::Builder::new()
            .prefix("check-")
            .tempdir_in(work_folder(&self.layout)?)
            .map_err(|e| io_error("creating a folder", e))?;
        let place = empty_place(folder.path(), self.release)?;
        let plan = self.plan(&place, vec!["--version".into()], place.tree.clone())?;
        let (status, output) = self.start_and_wait(&plan, Some(Duration::from_secs(60)), &CancelToken::default())?;
        if status.signal() == Some(libc::SIGKILL) {
            return Err(OcError::new(Code::EngineBlocked, "macOS killed `wine --version`"));
        }
        // The tests' stand-in is one and the same for all releases.
        let is_right = |line: &str| match self.official {
            true => line == self.release.wine,
            false => releases().iter().any(|r| line == r.wine),
        };
        if status.success() && output.lines().any(is_right) {
            Ok(())
        } else {
            Err(OcError::new(
                Code::EngineDamaged,
                format!("`wine --version`: {status}, {output:?}"),
            ))
        }
    }
}

/// A folder like a bottle's, for work that belongs to no bottle.
pub(crate) fn empty_place(folder: &Path, release: &Release) -> Result<Place<'static>> {
    let place = Place {
        tree: folder.join("tree"),
        rules: folder.join("rules.txt"),
        requests: folder.join("requests"),
        faces: None,
        language: "",
        fast_sync: true,
        read_only: Vec::new(),
        read_write: Vec::new(),
    };
    let make = || -> std::io::Result<()> {
        fs::create_dir_all(place.tree.join(crate::plan::HOME).join("tmp"))?;
        fs::create_dir_all(&place.requests)
    };
    make().map_err(|e| io_error("creating an empty tree", e))?;
    fs::write(&place.rules, rules::template_text(release)?).map_err(|e| io_error("writing the rules", e))?;
    Ok(place)
}

/// Signed by Mach9's author with a certificate from Apple.
fn verify_signature(app: &Path, team: &str) -> Result<()> {
    // It reads the whole engine, more than a gigabyte.
    const LIMIT: Duration = Duration::from_secs(600);
    let signer = format!(r#"-R=anchor apple generic and certificate leaf[subject.OU] = "{team}""#);
    let mut codesign = Command::new("/usr/bin/codesign");
    codesign
        .args(["--verify", "--deep", "--strict", &signer])
        .arg(app)
        .env_clear();
    let out = oc_proc::run_tool(&mut codesign, LIMIT).map_err(|e| io_error("running codesign", e))?;
    if out.status.success() {
        return Ok(());
    }
    let words = String::from_utf8_lossy(&out.stderr).into_owned();
    let code = if words.contains("REVOKED") {
        Code::EngineBlocked
    } else {
        Code::EngineDamaged
    };
    Err(OcError::new(code, format!("codesign: {}", words.trim())))
}
