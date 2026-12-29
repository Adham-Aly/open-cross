use crate::{AdditionId, Arch, BottleId, Code, EngineId, InstallerFamily, JobId, ProgramId, StartNotes};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

/// `settings.toml`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub schema: u32,
    pub files_dir: PathBuf,
    pub launchers_dir: PathBuf,
    pub steam_dir: PathBuf,
    pub engine: EngineId,
}

/// `told.toml`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToldFile {
    pub schema: u32,
    /// When the newest thing that was told has happened, in microseconds since 1970.
    pub until: u64,
}

/// `bottles/<id>/bottle.toml`. Only the app process writes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BottleFile {
    pub schema: u32,
    pub id: BottleId,
    pub name: String,
    pub kind: BottleKind,
    pub engine: EngineId,
    /// 0: the first install is not committed yet. `Store::list` leaves such a bottle out and the helper refuses it.
    pub live_tree: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_tree: Option<u32>,
    /// Folder under `<files>/Files/`.
    pub files_folder: String,
    /// On in every new bottle. One from before 0.1.7 began with `false`, and nothing tells that from a choice of the person.
    pub high_resolution: bool,
    pub fast_sync: bool,
    /// Empty follows the Mac. Otherwise like `ja_JP`; old Japanese games need it.
    #[serde(default)]
    pub language: String,
    /// Installed Windows components, with the tree each was added in.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub runtimes: BTreeMap<String, u32>,
    #[serde(default, rename = "folder", skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<SharedFolder>,
    #[serde(default, rename = "program", skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<ProgramEntry>,
    /// What was added to its programs later.
    #[serde(default, rename = "addition", skip_serializing_if = "Vec::is_empty")]
    pub additions: Vec<Addition>,
    /// Those of its trees that were made from another one for a newer engine.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moved: Vec<MovedTree>,
    /// It could not go on with a newer engine, so it opens with the one it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_move: Option<FailedMove>,
}
impl BottleFile {
    /// Receipts, additions and components name the tree that they came with. Whatever is compared with those goes by this
    /// number.
    pub fn installs_of(&self, tree: u32) -> u32 {
        self.moved_tree(tree).map_or(tree, |m| m.installs_of)
    }
    /// When the tree was made for its engine, in seconds since 1970. 0: it came with an install.
    pub fn moved_at(&self, tree: u32) -> u64 {
        self.moved_tree(tree).map_or(0, |m| m.at)
    }
    fn moved_tree(&self, tree: u32) -> Option<&MovedTree> {
        self.moved.iter().find(|m| m.tree == tree)
    }
    /// Has the bottle moved to another engine since this tree was made?
    pub fn is_from_before_move(&self, tree: u32) -> bool {
        self.moved.iter().any(|m| m.tree > tree)
    }
    /// `tree` was made from `from` for the engine and goes live. In the same write, so that nobody ever sees one without the
    /// other.
    pub fn go_on_with(&mut self, tree: u32, from: u32, at: u64) {
        let installs_of = self.installs_of(from);
        self.live_tree = tree;
        self.moved.push(MovedTree { tree, installs_of, at });
        self.forget_old_moves();
    }
    pub fn forget_old_moves(&mut self) {
        let named = [Some(self.live_tree), self.previous_tree];
        self.moved.retain(|m| named.contains(&Some(m.tree)));
    }
    /// DLLs that were put beside this program, in lower case. It has to use them although the engine has some of that name.
    pub fn added_dlls(&self, program: ProgramId) -> impl Iterator<Item = &str> {
        self.additions
            .iter()
            .filter(move |a| a.program == Some(program) && a.gone_in.is_none())
            .flat_map(|a| a.dlls.iter().map(String::as_str))
    }
}
/// Why, as in `OcError`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedMove {
    pub to: EngineId,
    pub code: Code,
    pub detail: String,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovedTree {
    pub tree: u32,
    pub installs_of: u32,
    /// Seconds since 1970. Every file has got its place at that time or before, whatever its own date says.
    pub at: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Addition {
    pub id: AdditionId,
    pub kind: AdditionKind,
    /// For people: `fmod.dll`, `Textures` or `Visual C++ 2015-2022`.
    pub name: String,
    pub program: Option<ProgramId>,
    pub by: AddedBy,
    /// Seconds since 1970.
    pub date: u64,
    pub size: u64,
    /// How many.
    pub files: u32,
    /// In lower case: those that lie beside the program's `.exe`.
    #[serde(default)]
    pub dlls: Vec<String>,
    /// Windows paths of files that a new build did not replace, because the program or the person had changed them.
    #[serde(default)]
    pub kept: Vec<String>,
    /// The tree it came with.
    pub tree: u32,
    /// The tree it was taken out in. It stays here for as long as Undo can bring it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone_in: Option<u32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AdditionKind {
    Files,
    /// A newer or older version of the program itself.
    Build,
    Component,
    Installer,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AddedBy {
    Person,
    Automatic,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BottleKind {
    Program,
    Steam,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedFolder {
    pub letter: char,
    pub path: PathBuf,
    pub writable: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgramEntry {
    pub id: ProgramId,
    pub name: String,
    pub target: Target,
    #[serde(default)]
    pub args: Vec<String>,
    /// Windows path; empty means the program's own folder.
    #[serde(default)]
    pub work_dir: String,
    pub arch: Arch,
    pub class: ProgramClass,
    /// Shown in the grid and given a Mac app. False for extra shortcuts.
    pub shown: bool,
    #[serde(default)]
    pub settings: ProgramSettings,
    #[serde(default)]
    pub fixes: Vec<FixId>,
    /// `fixes` holds what the app found by itself when the program did not start, not steps of Try a Fix.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed_by_itself: bool,
    /// What the last of `fixes` has changed. None when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_by_fix: Option<SetByFix>,
}
/// Exactly this is put back, and only where nobody has changed it since.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetByFix {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graphics: Option<Replaced<Graphics>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maths: Option<Replaced<Maths>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide_direct3d12: Option<Replaced<bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_program_mode: Option<Replaced<bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fast_sync: Option<Replaced<bool>>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replaced<T> {
    pub before: T,
    pub after: T,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Target {
    Windows { path: String },
    SteamGame { app_id: u32 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProgramClass {
    App,
    Game,
    Console,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgramSettings {
    pub graphics: Graphics,
    pub maths: Maths,
    pub hide_direct3d12: bool,
    pub apple_opengl: bool,
    pub old_program_mode: bool,
    pub performance_overlay: bool,
    /// Advanced only. Names are checked against a deny list before use.
    pub env: BTreeMap<String, String>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Graphics {
    #[default]
    Automatic,
    Compatible,
    Alternative,
}
/// Automatic is the engine's fast arithmetic, except for programs whose own file shows that they count with more digits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Maths {
    #[default]
    Automatic,
    Exact,
    Fast,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FixId {
    AddRuntime,
    UseDirect3d11,
    CompatibleGraphics,
    AlternativeGraphics,
    ExactMaths,
    OldProgramMode,
    StandardSync,
}

/// `bottles/<id>/sessions/<main_pid>-<main_start>.toml`. Only the watcher writes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionFile {
    pub schema: u32,
    pub program: Option<ProgramId>,
    pub tree: u32,
    pub main_pid: i32,
    /// `oc_proc::start_time`: microseconds since 1970.
    pub main_start: u64,
    pub owns_session: bool,
    /// Seconds since 1970.
    pub started: u64,
    pub ended: Option<u64>,
    pub window_seen: bool,
    pub outcome: Outcome,
    pub acknowledged: bool,
    pub log: PathBuf,
    #[serde(default)]
    pub start: StartNotes,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    Running,
    Ended,
    NoWindow,
    Crashed,
    Stopped,
}

/// `jobs/<id>.toml`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobFile {
    pub schema: u32,
    pub id: JobId,
    pub kind: JobKind,
    pub state: JobState,
    pub bottle: BottleId,
    pub new_bottle: bool,
    pub title: String,
    pub source: PathBuf,
    pub silent: bool,
    pub from_tree: Option<u32>,
    pub to_tree: u32,
    pub started: u64,
    /// What a program lacked and the person has picked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<PathBuf>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum JobKind {
    Install,
    AddPortable,
    AddRuntime,
    AddFiles,
    UpdateBuild,
    TakeOut,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum JobState {
    Planned,
    Copying,
    Installing,
    Installed,
    Committed,
    Finished,
}

/// `bottles/<id>/receipts/<program>.toml`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    pub schema: u32,
    pub program: ProgramId,
    /// When the install began.
    pub installed: u64,
    /// When everything of this install was in place: what is newer was written by the program or the person. 0 in files of
    /// the first test builds.
    #[serde(default)]
    pub ready: u64,
    /// The same of the program's first install, which updates carry on. 0: there was none before.
    #[serde(default)]
    pub first_ready: u64,
    pub source_name: String,
    pub source_sha256: String,
    pub family: Option<InstallerFamily>,
    pub silent: bool,
    pub exit_code: Option<u32>,
    pub tree: u32,
    pub engine: EngineId,
    /// From the Uninstall registry key; empty when there is none.
    pub uninstall_command: String,
}
/// `<Launcher>.app/Contents/Resources/launcher.toml`, read by the stub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LauncherFile {
    pub schema: u32,
    pub helper: PathBuf,
    pub bottle: BottleId,
    pub program: ProgramId,
    pub stub_version: String,
}
/// `problems/<uuid>.toml`, written by the helper when it cannot start a program. The app shows it once and deletes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemFile {
    pub schema: u32,
    pub bottle: BottleId,
    pub program: ProgramId,
    pub code: Code,
    pub detail: String,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
}
