use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Arch {
    X86,
    X64,
    Arm64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InstallerFamily {
    Msi,
    Nsis,
    Inno,
    Burn,
    InstallShield,
    SevenZip,
}
impl InstallerFamily {
    /// Its marks are certain, and it knows a way to install without windows.
    pub fn can_be_silent(self) -> bool {
        matches!(self, Self::Msi | Self::Nsis | Self::Inno | Self::Burn)
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionStrings {
    pub product: String,
    pub description: String,
    pub company: String,
    pub original_filename: String,
    pub version: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeInfo {
    pub arch: Arch,
    pub gui: bool,
    pub is_dll: bool,
    pub dotnet: bool,
    /// Lower case, `.dll` included, normal and delay-loaded together.
    pub imports: Vec<String>,
    /// Those of `imports` that are loaded only when the program first uses them.
    pub delay_imports: Vec<String>,
    pub version: VersionStrings,
    /// `requestedExecutionLevel` is `requireAdministrator` or `highestAvailable`.
    pub wants_admin: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileKind {
    Program(PeInfo),
    /// `family` is None when only its name or description says "setup": then it always runs visibly.
    Installer {
        family: Option<InstallerFamily>,
        pe: Option<PeInfo>,
    },
    /// An ISO or a mounted disc; `start` is the file its autorun.inf or root names.
    Disc {
        start: Option<PathBuf>,
    },
    /// A zip, 7-Zip, RAR or LHA archive. For all but a zip `entries` is 0 and `unpacked` the size of the file itself: only
    /// `oc_archive::stage_space` knows more.
    Zip {
        entries: u64,
        unpacked: u64,
    },
    Folder,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inspection {
    pub path: PathBuf,
    pub kind: FileKind,
    /// Best human name: product name, else file description, else cleaned file name.
    pub title: String,
    pub size: u64,
    /// Files and folders that must travel with it: `setup-1.bin`, `data1.cab`, DLLs it imports, a game's `<stem>_Data` or `Engine`.
    pub companions: Vec<PathBuf>,
    /// Icon as PNG, 256 px when present. `oc-inspect` leaves it None; `oc-app` fills it with `oc_shell::icon_png`.
    pub icon_png: Option<Vec<u8>>,
}
