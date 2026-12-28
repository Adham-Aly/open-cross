use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Code {
    // engine
    EngineMissing,
    EngineDownload,
    EngineDamaged,
    EngineBlocked,
    MacTooOld,
    NotAppleSilicon,
    MacUnsuitable,
    /// A bottle whose engine does not run on this Mac, or is not known to this version of the app.
    FromNewer,
    // files
    NotFound,
    NotAWindowsFile,
    OtherSystem,
    Unfinished,
    Library,
    Driver,
    Unreadable,
    MacApp,
    MacVersion,
    Shortcut,
    NoProgramInFolder,
    DamagedFile,
    UnsupportedStorePackage,
    Unsupported16Bit,
    UnsupportedArm32,
    UnsafeArchive,
    ArchiveLocked,
    ArchiveUnreadable,
    ArchivePartMissing,
    ArchiveUnsupported,
    FolderTooBig,
    DiscUnreadable,
    // space and place
    DiskFull,
    NotApfs,
    FolderRefused,
    SettingRefused,
    NoAccess,
    // install
    InstallerFailed,
    /// It had done its work, but what it wrote to the registry was lost at the end.
    InstallNotSaved,
    InstallerCancelled,
    NothingInstalled,
    NeedsDriver,
    ComponentsOnly,
    WrongKindOfFile,
    NotInIt,
    NothingNew,
    NothingForIt,
    KeptItsOwn,
    SetupIncomplete,
    DownloadFailed,
    HashMismatch,
    // running
    BottleBusy,
    BottleChanging,
    AlreadyRunning,
    NoWindow,
    Crashed,
    MissingFile,
    NeedsComponent,
    NeedsDebugFiles,
    DidNotStart,
    NoFixHelped,
    WrongProgram,
    NotResponding,
    NoPicture,
    OpenWithoutWindow,
    StartStalled,
    DidNotStop,
    SettingsNotSaved,
    HelperMissing,
    AppIncomplete,
    SandboxFailed,
    // steam
    SteamNotInstalled,
    // removing
    NotRemoved,
    SavesNotCopied,
    RemovalChanged,
    // everything else
    Cancelled,
    BadData,
    Internal,
}
#[derive(Debug, thiserror::Error)]
#[error("{code:?}: {detail}")]
pub struct OcError {
    pub code: Code,
    /// Technical English for the log. Never shown on its own.
    pub detail: String,
    /// Values for the message text, for example `{"name": "7-Zip", "need": "3.2 GB"}`.
    pub params: BTreeMap<String, String>,
    #[source]
    pub source: Option<Box<dyn std::error::Error + Send + Sync>>,
}
impl OcError {
    pub fn new(code: Code, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
            params: BTreeMap::new(),
            source: None,
        }
    }
    /// `disk-full` with `need` and `free` in words. Without `need` the message leaves out how much that is.
    pub fn disk_full(detail: impl Into<String>, need: Option<u64>, free: u64) -> Self {
        let error = Self::new(Code::DiskFull, detail).with("free", size_in_words(free, false));
        match need {
            Some(need) => error.with("need", size_in_words(need, true)),
            None => error,
        }
    }
    pub fn with(mut self, key: &str, value: impl Into<String>) -> Self {
        self.params.insert(key.into(), value.into());
        self
    }
    /// Names the file that a person has given, for the messages that speak about it. Whoever failed may have known better.
    pub fn about(mut self, file: &Path) -> Self {
        let speaks_of_it = matches!(
            self.code,
            Code::Unfinished
                | Code::Unreadable
                | Code::DamagedFile
                | Code::UnsafeArchive
                | Code::ArchiveLocked
                | Code::ArchiveUnreadable
                | Code::ArchiveUnsupported
                | Code::DiscUnreadable
        );
        if let Some(name) = file.file_name().filter(|_| speaks_of_it) {
            let name = name.to_string_lossy().into_owned();
            self.params.entry("file".into()).or_insert(name);
        }
        self
    }
    /// Nothing is wrong: what was given had nothing to add. Everything is as before.
    pub fn changed_nothing(&self) -> bool {
        matches!(self.code, Code::NothingNew | Code::NothingForIt | Code::KeptItsOwn)
    }
    pub fn caused_by(mut self, e: impl std::error::Error + Send + Sync + 'static) -> Self {
        self.source = Some(Box::new(e));
        self
    }
}
pub type Result<T, E = OcError> = std::result::Result<T, E>;

/// Like the Finder, with 1 GB = 1000 MB. `up`: what is needed is rounded up, what is free down.
/// No line ends between a number and its unit.
fn size_in_words(bytes: u64, up: bool) -> String {
    let count = |unit: u64| if up { bytes.div_ceil(unit) } else { bytes / unit };
    for (unit, name) in [(1000, "KB"), (1_000_000, "MB")] {
        if count(unit) < 1000 {
            return format!("{}\u{a0}{name}", count(unit));
        }
    }
    let (tenths, name) = if count(100_000_000) < 10_000 {
        (count(100_000_000), "GB")
    } else {
        (count(100_000_000_000), "TB")
    };
    match tenths % 10 {
        0 => format!("{}\u{a0}{name}", tenths / 10),
        rest => format!("{}.{rest}\u{a0}{name}", tenths / 10),
    }
}
