use crate::{BottleId, EngineId, JobId, ProgramId};
use std::path::{Path, PathBuf};

/// Every path in the product comes from here. Nothing else joins folder names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub support: PathBuf,
    pub files: PathBuf,
    pub launchers: PathBuf,
    /// Drive `G:` of the Steam bottle.
    pub steam: PathBuf,
    /// The person's home folder: never copied whole, never shared whole.
    pub home: PathBuf,
}
impl Layout {
    /// Development and tests: everything inside one folder.
    pub fn inside(dir: &Path) -> Self {
        Self {
            support: dir.join("support"),
            files: dir.join("files"),
            launchers: dir.join("launchers"),
            steam: dir.join("files/Games/Steam"),
            home: dir.join("home"),
        }
    }
    pub fn settings(&self) -> PathBuf {
        self.support.join("settings.toml")
    }
    /// The settings under another name, as long as everything of ours is being removed. `files_too`: the person's files as well.
    pub fn removing(&self, files_too: bool) -> PathBuf {
        self.support.join(if files_too {
            "removing-with-files.toml"
        } else {
            "removing.toml"
        })
    }
    /// There when it was us who told macOS not to slow the engine's programs down.
    pub fn nap_mark(&self) -> PathBuf {
        self.support.join("no-app-nap")
    }
    /// Says whether the engine's shader caches are ours alone: whether they were there before our first engine.
    pub fn caches_mark(&self) -> PathBuf {
        self.support.join("shader-caches")
    }
    /// Up to when the interface has heard what went wrong.
    pub fn told(&self) -> PathBuf {
        self.support.join("told.toml")
    }
    pub fn app_lock(&self) -> PathBuf {
        self.support.join("app.lock")
    }
    pub fn helper(&self) -> PathBuf {
        self.support.join("bin/opencross-helper")
    }
    pub fn stub(&self) -> PathBuf {
        self.support.join("bin/opencross-launcher")
    }
    pub fn runner(&self) -> PathBuf {
        self.support.join("bin/oc-runner.exe")
    }
    pub fn problems(&self) -> PathBuf {
        self.support.join("problems")
    }
    /// Where the app itself writes one. The helper's have names of their own.
    pub fn problem_file(&self, id: ProgramId) -> PathBuf {
        self.problems().join(format!("{id}.toml"))
    }
    pub fn downloads(&self) -> PathBuf {
        self.support.join("archive")
    }
    pub fn engine_ready(&self, id: &EngineId) -> PathBuf {
        self.engine(id).join("ready")
    }
    pub fn archive(&self, sha256: &str, file_name: &str) -> PathBuf {
        self.downloads().join(sha256).join(file_name)
    }
    pub fn engine(&self, id: &EngineId) -> PathBuf {
        self.support.join("engines").join(&id.0)
    }
    pub fn template(&self, id: &EngineId) -> PathBuf {
        self.engine(id).join("template")
    }
    pub fn bottles(&self) -> PathBuf {
        self.support.join("bottles")
    }
    pub fn bottle(&self, id: BottleId) -> PathBuf {
        self.bottles().join(id.to_string())
    }
    pub fn bottle_file(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("bottle.toml")
    }
    pub fn bottle_lock(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("lock")
    }
    pub fn rules(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("rules.txt")
    }
    /// Written by the app before every stop, so that the watcher records `stopped` and no problem.
    pub fn stopping(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("stopping")
    }
    pub fn links(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("links")
    }
    pub fn hidden_launchers(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("launchers")
    }
    pub fn requests(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("requests")
    }
    /// What gives programs their names in the menu bar.
    pub fn faces(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("faces")
    }
    pub fn sessions(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("sessions")
    }
    /// What is known about the starts of the bottle's programs.
    pub fn starts(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("starts")
    }
    pub fn start_file(&self, id: BottleId, program: ProgramId) -> PathBuf {
        self.starts(id).join(format!("{program}.toml"))
    }
    pub fn receipts(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("receipts")
    }
    pub fn icons(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("icons")
    }
    pub fn tree(&self, id: BottleId, n: u32) -> PathBuf {
        self.bottle(id).join("trees").join(n.to_string())
    }
    pub fn jobs(&self) -> PathBuf {
        self.support.join("jobs")
    }
    pub fn job_file(&self, id: JobId) -> PathBuf {
        self.jobs().join(format!("{id}.toml"))
    }
    pub fn work(&self, id: JobId) -> PathBuf {
        self.support.join("work").join(id.to_string())
    }
    /// Logs as the person sees them. At the next start they are gone.
    pub fn shown_logs(&self) -> PathBuf {
        self.support.join("work/shown")
    }
    pub fn own_logs(&self) -> PathBuf {
        self.support.join("logs")
    }
    pub fn logs(&self, id: ProgramId) -> PathBuf {
        self.own_logs().join(id.to_string())
    }
    pub fn job_log(&self, id: JobId) -> PathBuf {
        self.own_logs().join(format!("job-{id}.log"))
    }
    /// Written by the app when a setting or folder changes while a session runs: that session is out of date.
    pub fn restart(&self, id: BottleId) -> PathBuf {
        self.bottle(id).join("restart")
    }
    /// `folder` is `BottleFile::files_folder`, made with `safe_name`.
    pub fn program_files(&self, folder: &str) -> PathBuf {
        self.files.join("Files").join(folder)
    }
}
/// Turns an untrusted name into one plain file name: `/` and `:` become `-`, control characters and leading dots are dropped,
/// at most 100 characters and 200 bytes, never empty.
pub fn safe_name(name: &str) -> String {
    let mut out = String::new();
    let plain = name
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if matches!(c, '/' | ':') { '-' } else { c });
    for c in plain.skip_while(|c| *c == '.' || c.is_whitespace()).take(100) {
        if out.len() + c.len_utf8() > 200 {
            break;
        }
        out.push(c);
    }
    let out = out.trim_end();
    if out.is_empty() { "Program".into() } else { out.into() }
}
