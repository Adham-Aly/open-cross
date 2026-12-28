//! What the interface and `ocx` show. IDs are UUID text; everything is ready to be displayed.

use crate::logging;
use oc_bottles::EarlierKind;
use oc_model::{Action, Code, FailedMove, OcError, message, note, stays_behind};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};

/// Where changes are reported. Called from a thread of its own, one event at a time, with no lock held: it may call
/// every function of `App` except `close`.
pub trait Events: Send + Sync {
    fn event(&self, event: Event);
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    LibraryChanged,
    Job(Box<JobView>),
    /// A program ended badly, or could not be started.
    Problem {
        program: String,
        message: Box<UiMessage>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UiMessage {
    pub code: String,
    pub title: String,
    pub body: String,
    pub actions: Vec<Action>,
    /// Technical English.
    pub detail: String,
    /// The log itself. `log_to_show` makes the copy for the person.
    pub log_path: Option<String>,
    /// Names of the files a program lacks.
    pub missing: Vec<String>,
    /// The values in its sentences, for `ocx`.
    pub params: BTreeMap<String, String>,
}
impl UiMessage {
    pub fn new(code: Code, params: &BTreeMap<String, String>, detail: &str, log: Option<&Path>) -> Self {
        let words = message(code, params);
        Self {
            code: code.to_string(),
            title: words.title,
            body: match words.body {
                body if body.is_empty() && code == Code::Internal => {
                    "Try again. If it happens again, copy the report.".into()
                }
                body => body,
            },
            actions: words.actions,
            detail: detail.into(),
            log_path: log.map(path_text),
            missing: Vec::new(),
            params: params.clone(),
        }
    }
    /// For an install that succeeded, but not without a word.
    pub(crate) fn note(code: Code, name: &str, log: Option<&Path>) -> Self {
        let params = BTreeMap::from([("name".into(), name.into())]);
        let words = note(code, &params);
        Self {
            title: words.title,
            body: words.body,
            actions: words.actions,
            ..Self::new(code, &params, "a note", log)
        }
    }
    pub(crate) fn stays_behind(failed: &FailedMove, name: &str) -> Self {
        let mut params = failed.params.clone();
        params.insert("name".into(), name.into());
        let words = stays_behind(failed.code, &params);
        Self {
            title: words.title,
            body: words.body,
            actions: words.actions,
            ..Self::new(failed.code, &params, &failed.detail, None)
        }
    }
    /// For a call of the interface that failed, and also writes it to the log.
    pub fn of_failed_call(e: &OcError) -> Self {
        tracing::warn!("told the person: {e}");
        Self::from(e)
    }
    pub fn of(e: &OcError, log: Option<&Path>) -> Self {
        Self::new(e.code, &e.params, &whole_detail(e), log)
    }
}
/// For what concerns neither a program nor a job. Then only our own log can say more.
impl From<&OcError> for UiMessage {
    fn from(e: &OcError) -> Self {
        let mut message = Self::of(e, None);
        if message.actions.contains(&Action::ShowLog) {
            message.log_path = logging::path().as_deref().map(path_text);
        }
        message
    }
}

/// The error with everything that led to it.
fn whole_detail(e: &OcError) -> String {
    let mut text = e.detail.clone();
    let mut source = std::error::Error::source(e);
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text = format!("{text}: {cause_text}");
        }
        source = cause.source();
    }
    text
}

/// For display. Names that are not valid text show a replacement character.
pub(crate) fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Library {
    pub engine: EngineView,
    pub programs: Vec<ProgramView>,
    pub jobs: Vec<JobView>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum EngineView {
    Missing { download_bytes: u64, disk_bytes: u64 },
    Ready { version: String },
    Broken { message: UiMessage },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunState {
    Idle,
    Starting,
    Running,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProgramView {
    pub id: String,
    pub bottle: String,
    pub name: String,
    pub icon_path: Option<String>,
    pub state: RunState,
    /// The one its bottle is about: what was installed first, or Steam itself. Every bottle has one.
    pub is_main: bool,
    /// Its class, and every game of Steam.
    pub is_game: bool,
    pub is_steam: bool,
    pub steam_app: Option<u32>,
    pub shown: bool,
    pub launcher_path: Option<String>,
    pub bottle_name: String,
    pub bottle_programs: u32,
    pub size_bytes: Option<u64>,
    pub last_opened: Option<u64>,
    pub notice: Option<String>,
    /// It still runs with the engine from before an update, and why: `move_to_newest_engine` tries again.
    pub engine_notice: Option<UiMessage>,
    pub problem: Option<UiMessage>,
    /// It did not start, and the app tries something about that. `state` is `Starting` all the time.
    pub fixing: bool,
    /// Steam hung at its start, and the app closes it and opens it again by itself. `state` is `Starting` all the time.
    pub reopening: bool,
    /// It runs, but broke down or shows nothing. Goes away by itself when that changes.
    pub not_responding: Option<UiMessage>,
    /// What can be done when it does not work, besides Try a Fix: `add-file`, `choose-program` and `run-setup-files`, as far as
    /// there is something to do, the likeliest first.
    pub ways: Vec<Action>,
    /// `next_fix` may have something. False when all was tried without success, or nothing of it can help.
    pub can_fix: bool,
    /// What draws the program now. None when that cannot be told, as for Steam's games.
    pub graphics_in_use: Option<GraphicsInUse>,
    /// Does its engine have the alternative graphics? That of macOS 26 has not.
    pub has_alternative_graphics: bool,
    /// Something the app changed by itself, in one sentence. Until `acknowledge`.
    pub news: Option<String>,
    /// Files that were added later and can be removed again.
    pub additions: Vec<AdditionView>,
    /// It opens archives itself.
    pub opens_archives: bool,
    /// The program of a shop other than Steam: what it has installed lies in its own bottle.
    pub installs_others: bool,
    /// Its own file, as `FoundProgram::path` of `start_files` names it. None for Steam and its games.
    pub main_file: Option<String>,
    /// Set-up files in its folder, for `setup_files`.
    pub setup_files: u32,
    pub can_undo_install: bool,
    /// Copies of what it had saved, from before an update or before others were brought back, the newest first. The other programs
    /// of its bottle that one is of as well have it under the same `id`. Of Steam's games, Steam itself has them. `bring_earlier_saves_back` makes one the present saves again.
    pub earlier_saves: Vec<EarlierSaves>,
    /// Its documents, downloads and saved games; for Steam the games folder.
    pub files_path: String,
    /// Those, and what it has saved in its bottle: all that `remove` deletes with `delete_files`. None while it is not known,
    /// and while the program is open.
    pub files_bytes: Option<u64>,
    /// The titles of the steps tried, in this order.
    pub fixes: Vec<String>,
    /// Changed settings or folders wait for the next start.
    pub restart_needed: bool,
    pub settings: SettingsView,
    pub folders: Vec<FolderView>,
}
/// A copy of what the program had saved at some time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EarlierSaves {
    pub id: String,
    /// When these were the present ones, in seconds since 1970.
    pub from: u64,
    pub bytes: u64,
    pub kind: EarlierKind,
    /// The last one that was brought back: the present saves come from it.
    pub brought_back: bool,
    /// The program is another version now, with other files in its folder. In there, only files whose names say that they are
    /// saves or settings are brought back.
    pub updated_since: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AdditionView {
    pub id: String,
    pub title: String,
    /// Seconds since 1970.
    pub added: u64,
    pub files: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct GraphicsInUse {
    pub set: GraphicsSet,
    pub chosen_by: GraphicsChooser,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum GraphicsSet {
    /// What the engine uses when nobody says anything.
    Usual,
    Compatible,
    Alternative,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum GraphicsChooser {
    /// Nobody: it is the usual one, or what the program needs by its files.
    Automatic,
    /// The program did not start with the usual one.
    AfterFailedStart,
    TryAFix,
    Person,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SettingsView {
    pub graphics: String,
    pub maths: String,
    pub hide_direct3d12: bool,
    pub apple_opengl: bool,
    pub old_program_mode: bool,
    pub performance_overlay: bool,
    /// One command line, quoted by the rules of Windows.
    pub arguments: String,
    /// `NAME=value`
    pub environment: Vec<String>,
    pub high_resolution: bool,
    pub fast_sync: bool,
    pub language: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FolderView {
    pub letter: String,
    pub path: String,
    pub writable: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum JobPhase {
    Waiting,
    Downloading,
    Preparing,
    Installing,
    Finishing,
    Done,
    Failed,
    Cancelled,
}
impl JobPhase {
    pub fn has_ended(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiJobKind {
    /// The engine itself.
    Setup,
    Install,
    /// A Windows component for `program`.
    Component,
    /// Files, a newer build or components that the person gave `program`.
    Addition,
}
/// The word for what a job does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum JobWork {
    Installing,
    Adding,
    Updating,
}
/// What a job waits to hear.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "about", rename_all = "kebab-case")]
pub enum JobQuestion {
    /// It could belong to the program or be one of its own: `answer_drop`. `name`: the file name of what was dropped.
    Unclear { name: String },
    /// It looks like a program of its own: `answer_drop`. `name` as above.
    NewProgram { name: String },
    /// `answer_password`. `archive`: its file name. `wrong`: the last answer did not open it.
    Password { archive: String, wrong: bool },
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct JobView {
    pub id: String,
    pub kind: UiJobKind,
    /// The program it changes, when known.
    pub program: Option<String>,
    pub title: String,
    pub icon_path: Option<String>,
    pub phase: JobPhase,
    pub fraction: Option<f64>,
    pub detail: String,
    pub can_cancel: bool,
    /// Cancelled by the person, and still putting everything back.
    pub cancelling: bool,
    pub installer_visible: bool,
    pub quiet_minutes: u32,
    pub added: Vec<String>,
    pub message: Option<UiMessage>,
    /// Not empty: the job waits for `choose_programs`, or for `cancel`.
    pub choices: Vec<FoundProgram>,
    pub work: JobWork,
    /// It is done and has copied what the person gave: nothing here needs the original any more.
    pub copied: bool,
    pub question: Option<JobQuestion>,
}
/// What became of something that was dropped on a program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "kebab-case")]
pub enum DropResult {
    Working {
        job: String,
    },
    /// The program opens it.
    Opened,
    /// Nothing was done yet: `inspect` tells more.
    NewProgram,
    /// Nothing was done yet: `add_to`, or as a new program.
    Unclear,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FoundProgram {
    /// To be handed back unchanged.
    pub path: String,
    /// Its file name: several can have the same title.
    pub name: String,
    /// What it calls itself, or what it is there for. May be empty.
    pub description: String,
    /// Its folder, for display.
    pub folder: String,
    pub icon_path: Option<String>,
    /// The one we would start.
    pub is_best: bool,
    /// To be shown at once. The others are helpers.
    pub is_likely: bool,
}
/// Something in a program's folder that installs what the program may need.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SetupFile {
    /// To be handed back unchanged.
    pub path: String,
    /// In everyday words.
    pub name: String,
    /// The file and its place.
    pub description: String,
    /// It may help: ticked beforehand.
    pub is_likely: bool,
    pub was_run: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum OfferAction {
    Install,
    Open,
    AddSteam,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub path: String,
    pub title: String,
    #[serde(skip)]
    pub icon_png: Option<Vec<u8>>,
    pub action: OfferAction,
    /// One line about the file, for example `Installer · 1.6 MB`.
    pub detail: String,
    /// The file or folder itself.
    pub size_bytes: u64,
    /// Existing bottle this looks like an update or add-on for.
    pub suggested_bottle: Option<String>,
    pub bottles: Vec<BottleChoice>,
    pub notice: Option<String>,
    /// The notice says it cannot work.
    pub blocked: bool,
    pub needed_bytes: u64,
    /// Can install without showing its windows.
    pub silent: bool,
    /// Set when a whole folder will be copied, for example `“Game” (1.2 GB)`.
    pub copies_folder: Option<String>,
    /// Set for a game that does not start without Steam. Opening it as it is stays possible.
    pub steam: Option<SteamOffer>,
    /// It holds only Windows components from Microsoft: `install` needs the bottle of the program they are for.
    pub components_only: bool,
    /// Programs that lack one of these components.
    pub needed_by: Vec<String>,
    /// Files that must lie beside this program and do not: it was taken out of its folder. It can be added, and the
    /// files later.
    pub missing: Vec<String>,
    /// The job will ask which program is meant. Of an archive nobody knows before it is open: then this is true as well.
    pub asks_which: bool,
}
/// What something looks like while it is held over the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DropLook {
    Game,
    App,
    Installer,
    /// Only Windows components from Microsoft.
    Components,
    /// An archive or a disc, several things, or something that takes too long to tell.
    Unknown,
    UnusableFile,
    UnusableFolder,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SteamOffer {
    pub explanation: String,
    pub step: SteamStep,
}
/// How the game gets into the library through Steam.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SteamStep {
    /// Steam comes first: `add_steam`.
    Add,
    /// `open_steam`, which shows the page of the game when its app ID is known.
    Install { app: Option<u32> },
    /// It is in the library already: `open_program`.
    Open { program: String },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BottleChoice {
    pub id: String,
    pub name: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowsTool {
    Settings,
    TaskManager,
    Controllers,
    Registry,
    Restart,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FixOffer {
    pub id: String,
    pub title: String,
    pub explanation: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RetryWith {
    Same,
    ShowInstaller,
    StopFirst,
    LocalFile { path: String },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StorageView {
    pub engine_bytes: u64,
    pub downloads_bytes: u64,
    pub files_dir: String,
    pub launchers_dir: String,
    pub steam_dir: String,
    pub licences_dir: String,
}
/// What `remove_everything` would remove. Everything is named, and every byte counts once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RemovalView {
    /// In any case.
    pub goes: Vec<RemovalItem>,
    pub goes_bytes: u64,
    /// Only when the person wants their files removed as well.
    pub with_files: Vec<RemovalItem>,
    pub with_files_bytes: u64,
    /// In any case, with the folder it is in.
    pub stays: Vec<RemovalItem>,
    /// What runs now and would be ended.
    pub running: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RemovalItem {
    pub kind: RemovalKind,
    /// The programs it is of. Of something unknown, its own name.
    pub names: Vec<String>,
    /// When it is in one place.
    pub path: Option<String>,
    /// How many programs, Mac apps, copies or files. 0 when that says nothing.
    pub count: u32,
    /// None when nobody knows.
    pub bytes: Option<u64>,
    /// `Files` of a program whose data is damaged: the older copies of its saves stay with them.
    pub with_older_saves: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemovalKind {
    // goes
    /// The programs that share a place, with what belongs to them alone.
    Program,
    /// The engine, downloads and logs.
    Engine,
    /// Mac apps in our folder.
    Launchers,
    /// One that somebody has moved elsewhere.
    MovedLauncher,
    /// Copies of saves from before an update, or before others were brought back.
    OlderSaves,
    /// Files that a program has written and that are no saves as far as anybody can tell. They are not kept.
    NotKept,
    Settings,
    Caches,
    CrashReports,
    // with the files
    /// Documents and saves.
    Files,
    /// The same of a program that was deleted earlier.
    LeftFiles,
    SteamGames,
    // stays
    /// Nothing of ours.
    Unknown,
    /// Steam in a folder that nobody knows to be ours.
    SteamFolder,
    /// Caches of the engine that another app may use as well.
    SharedCaches,
}
