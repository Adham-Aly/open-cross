//! The interface Swift calls. Converts `oc-app` to UniFFI types; holds no logic.

mod convert;

pub use convert::events;

use std::{path::Path, sync::Arc};

uniffi::setup_scaffolding!("opencross");

#[derive(Clone, Debug, uniffi::Record)]
pub struct UiMessage {
    pub code: String,
    pub title: String,
    pub body: String,
    pub actions: Vec<UiAction>,
    pub detail: String,
    /** Set when there is a log for `ShowLog`. */
    pub log_path: Option<String>,
    /// Names of the files a program lacks, for `AddFile`.
    #[uniffi(default = [])]
    pub missing: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum UiAction {
    Retry,
    ShowInstaller,
    ChooseProgram,
    TryFix,
    StopAndContinue,
    AddFolder,
    OpenCopy,
    UseLocalFile,
    RemoveProgram,
    ShowLog,
    CopyReport,
    Dismiss,
    /// `stop`
    Stop,
    /// `add_to` with files the person chooses or drops.
    AddFile,
    /// Choose something else to add.
    ChooseFile,
    /// `setup_files`, then `run_setup_files`.
    RunSetupFiles,
    /// Open Software Update in System Settings.
    UpdateMac,
    /// Hide the question until there is a new one: `keep_waiting`.
    KeepWaiting,
    /// Stop the program and open it once more: `open_again`.
    OpenAgain,
}
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    #[error("{message:?}")]
    Failed { message: Box<UiMessage> },
}

#[uniffi::export(with_foreign)]
pub trait EventSink: Send + Sync {
    fn on_event(&self, event: CoreEvent);
}
#[derive(Clone, Debug, uniffi::Enum)]
pub enum CoreEvent {
    LibraryChanged,
    Job {
        job: Box<JobView>,
    },
    /// A program ended badly; the interface opens its page.
    Problem {
        program: String,
        message: UiMessage,
    },
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct Library {
    pub engine: EngineView,
    pub programs: Vec<ProgramView>,
    pub jobs: Vec<JobView>,
}
#[derive(Clone, Debug, uniffi::Enum)]
pub enum EngineView {
    Missing { download_bytes: u64, disk_bytes: u64 },
    Ready { version: String },
    Broken { message: UiMessage },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RunState {
    Idle,
    Starting,
    Running,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct ProgramView {
    pub id: String,
    pub bottle: String,
    pub name: String,
    pub icon_path: Option<String>,
    pub state: RunState,
    /// The one its bottle is about: what was installed first, or Steam itself. Every bottle has exactly one.
    #[uniffi(default = false)]
    pub is_main: bool,
    /// "Play" instead of "Open". Every game of Steam, but not Steam itself.
    #[uniffi(default = false)]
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
    /// It still runs with the engine from before an update, and why. `move_to_newest_engine` tries again.
    #[uniffi(default = None)]
    pub engine_notice: Option<UiMessage>,
    pub problem: Option<UiMessage>,
    /// It did not start, and the app tries something about that. `state` is `Starting` all the time.
    #[uniffi(default = false)]
    pub fixing: bool,
    /// Steam hung at its start, and the app closes it and opens it again by itself. `state` is `Starting` all the time.
    #[uniffi(default = false)]
    pub reopening: bool,
    /// It runs, but broke down or shows nothing. Goes away by itself when that changes.
    #[uniffi(default = None)]
    pub not_responding: Option<UiMessage>,
    /// What can be done when it does not work, besides Try a Fix: `AddFile`, `ChooseProgram` and `RunSetupFiles`, as far as
    /// there is something to do, the likeliest first.
    #[uniffi(default = [])]
    pub ways: Vec<UiAction>,
    /// `next_fix` may have something. False when all was tried without success, or nothing of it can help.
    #[uniffi(default = true)]
    pub can_fix: bool,
    /// What draws the program now. None when that cannot be told, as for Steam's games.
    #[uniffi(default = None)]
    pub graphics_in_use: Option<GraphicsInUse>,
    /// Does its engine have the alternative graphics? Without them there is nothing to choose.
    #[uniffi(default = true)]
    pub has_alternative_graphics: bool,
    /// Something the app changed by itself, in one sentence, until `seen_news`.
    #[uniffi(default = None)]
    pub news: Option<String>,
    /// Files that were added later: `remove_additions`.
    #[uniffi(default = [])]
    pub additions: Vec<AdditionView>,
    /// It opens archives itself.
    #[uniffi(default = false)]
    pub opens_archives: bool,
    /// The program of a shop other than Steam: `remove` deletes what it has installed.
    #[uniffi(default = false)]
    pub installs_others: bool,
    /// The file that starts it, the same text as `FoundProgram.path` in `start_files`. None for Steam and its games.
    #[uniffi(default = None)]
    pub main_file: Option<String>,
    /// How many set-up files lie in its folder.
    #[uniffi(default = 0)]
    pub setup_files: u32,
    pub can_undo_install: bool,
    /// Copies of what it had saved, the newest first. Of Steam's games, Steam itself has them.
    #[uniffi(default = [])]
    pub earlier_saves: Vec<EarlierSaves>,
    /// Its documents, downloads and saved games; for Steam the games folder.
    pub files_path: String,
    /// Those, and what it has saved in its bottle: all that `remove` deletes besides the program. None while it is not known,
    /// and while the program is open.
    pub files_bytes: Option<u64>,
    /// Titles of the fixes, in the order they were applied.
    pub fixes: Vec<String>,
    /// Changed settings or folders wait for the next start.
    pub restart_needed: bool,
    pub settings: SettingsView,
    pub folders: Vec<FolderView>,
}
/// What a program had saved at some time. Programs in the same place that this is of as well have it under the same `id`; what
/// others have saved, which came there later, stays as it is.
#[derive(Clone, Debug, uniffi::Record)]
pub struct EarlierSaves {
    /// For `bring_earlier_saves_back`.
    pub id: String,
    /// Up to when these were the present ones, in seconds since 1970.
    pub from: u64,
    pub bytes: u64,
    pub kind: EarlierKind,
    /// The last one that was brought back: the present saves come from it, though more may have been saved since.
    pub brought_back: bool,
    /// The program is another version now, with other files in its folder. In there, only files whose names say that they are
    /// saves or settings are brought back.
    pub updated_since: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum EarlierKind {
    BeforeMacosUpdate,
    /// The new engine came with an update of this app.
    BeforeAppUpdate,
    /// The ones it had until others were brought back.
    BeforeBringingBack,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct AdditionView {
    pub id: String,
    pub title: String,
    /// Seconds since 1970.
    pub added: u64,
    pub files: u32,
}
#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct GraphicsInUse {
    pub set: GraphicsSet,
    pub chosen_by: GraphicsChooser,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum GraphicsSet {
    /// What the engine uses when nobody says anything.
    Usual,
    Compatible,
    Alternative,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum GraphicsChooser {
    /// Nobody: it is the usual one, or what the program needs by its files.
    Automatic,
    /// The program did not start with the usual one. The setting still says "automatic".
    AfterFailedStart,
    TryAFix,
    Person,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct SettingsView {
    pub graphics: String,
    pub maths: String,
    pub hide_direct3d12: bool,
    pub apple_opengl: bool,
    pub old_program_mode: bool,
    pub performance_overlay: bool,
    pub arguments: String,
    pub environment: Vec<String>,
    pub high_resolution: bool,
    pub fast_sync: bool,
    pub language: String,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct FolderView {
    pub letter: String,
    pub path: String,
    pub writable: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum UiJobKind {
    /** The engine itself. */
    Setup,
    Install,
    /** A Windows component for `program`. */
    Component,
    /// Files, a newer build or components that the person gave `program`.
    Addition,
}
/// The word for what a job does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum JobWork {
    Installing,
    Adding,
    Updating,
}
/// What a job waits to hear. `cancel` ends it as well.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum JobQuestion {
    /// It could belong to the program or be one of its own: `answer_drop`. `name`: the file name of what was dropped.
    Unclear { name: String },
    /// It looks like a program of its own: `answer_drop`. `name` as above.
    NewProgram { name: String },
    /// `answer_password`. `archive`: its file name. `wrong`: the last answer did not open it.
    Password { archive: String, wrong: bool },
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct JobView {
    pub id: String,
    pub kind: UiJobKind,
    /** The program it changes, when known. */
    pub program: Option<String>,
    pub title: String,
    pub icon_path: Option<String>,
    pub phase: JobPhase,
    pub fraction: Option<f64>,
    pub detail: String,
    pub can_cancel: bool,
    /// It was cancelled and is putting everything back.
    pub cancelling: bool,
    pub installer_visible: bool,
    pub quiet_minutes: u32,
    pub added: Vec<String>,
    pub message: Option<UiMessage>,
    /// Not empty: the job waits for `choose_programs`, or for `cancel`.
    pub choices: Vec<FoundProgram>,
    pub work: JobWork,
    /// It is done and has copied what the person gave: nothing here needs the original any more. False after an installer.
    #[uniffi(default = false)]
    pub copied: bool,
    #[uniffi(default = None)]
    pub question: Option<JobQuestion>,
}
/// What became of something that was dropped on a program.
#[derive(Clone, Debug, uniffi::Enum)]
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
#[derive(Clone, Debug, uniffi::Record)]
pub struct FoundProgram {
    /** Opaque: hand it back unchanged. */
    pub path: String,
    /// Its file name: several files can have the same title.
    pub name: String,
    /// What it calls itself, or what it is there for, like "Launcher". May be empty.
    #[uniffi(default = "")]
    pub description: String,
    /** Its folder, for display. */
    pub folder: String,
    pub icon_path: Option<String>,
    /// The one we would start. At most one is.
    #[uniffi(default = false)]
    pub is_best: bool,
    /// To be shown at once. The others are helpers and set-up files.
    #[uniffi(default = true)]
    pub is_likely: bool,
}
/// Something in a program's folder that installs what the program may need.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SetupFile {
    /** Opaque: hand it back unchanged. */
    pub path: String,
    /// In everyday words.
    pub name: String,
    /// The file and its place.
    pub description: String,
    /// It may help: ticked beforehand.
    pub is_likely: bool,
    pub was_run: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum OfferAction {
    Install,
    Open,
    AddSteam,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct Offer {
    pub path: String,
    pub title: String,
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
    /// The notice says it cannot work: "Try Anyway" instead of "Install".
    pub blocked: bool,
    /// `silent`: can install without showing its windows.
    pub needed_bytes: u64,
    pub silent: bool,
    /// Set when a whole folder will be copied, for example `“Game” (1.2 GB)`.
    pub copies_folder: Option<String>,
    /// Set for a game that does not start without Steam, only with `Open`: its step is the first choice, "Try Anyway" goes on as usual.
    #[uniffi(default = None)]
    pub steam: Option<SteamOffer>,
    /// It holds only Windows components from Microsoft: `install` needs the bottle of the program they are for.
    #[uniffi(default = false)]
    pub components_only: bool,
    /// IDs of programs that lack one of these components.
    #[uniffi(default = [])]
    pub needed_by: Vec<String>,
    /// Files that must lie beside this program and do not: it was taken out of its folder. It can be added, and the
    /// files later.
    #[uniffi(default = [])]
    pub missing: Vec<String>,
    /// The job will ask which program is meant, or may do so: it is an archive.
    #[uniffi(default = false)]
    pub asks_which: bool,
}
/// What something looks like while it is held over the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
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
#[derive(Clone, Debug, uniffi::Record)]
pub struct SteamOffer {
    pub explanation: String,
    pub step: SteamStep,
}
/// How the game gets into the library through Steam.
#[derive(Clone, Debug, uniffi::Enum)]
pub enum SteamStep {
    /// Steam comes first: `add_steam`.
    Add,
    /// `open_steam`, which shows the page of the game when its app ID is known.
    Install { app: Option<u32> },
    /// It is in the library already: `open_program`.
    Open { program: String },
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct BottleChoice {
    pub id: String,
    pub name: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WindowsTool {
    Settings,
    TaskManager,
    Controllers,
    Registry,
    Restart,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct FixOffer {
    pub id: String,
    pub title: String,
    pub explanation: String,
}
#[derive(Clone, Debug, uniffi::Enum)]
pub enum RetryWith {
    Same,
    ShowInstaller,
    StopFirst,
    LocalFile { path: String },
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct StorageView {
    pub engine_bytes: u64,
    pub downloads_bytes: u64,
    pub files_dir: String,
    pub launchers_dir: String,
    pub steam_dir: String,
    pub licences_dir: String,
}

/// What deleting a program is about: all of this goes, for good.
#[derive(Clone, Debug, uniffi::Record)]
pub struct RemoveOffer {
    pub name: String,
    /// Other programs that go with it, without Steam's games.
    pub programs: Vec<String>,
    /// Deleting ends what runs.
    pub running: bool,
    /// Where saved games and settings are.
    pub saves: Vec<PlaceView>,
    pub saves_bytes: u64,
    /// Files of the person's in the program's folder, besides those.
    pub documents: Option<DocumentsOffer>,
    /// Steam's.
    pub games: Option<GamesOffer>,
    /// What `save_copy` would not take because it looks like parts of a program. What is certain to be temporary, made again
    /// or Windows' own is not named here, only in the copy.
    pub left_out: Option<LeftOutOffer>,
    /// Folders that could not be looked into. There may be more than all of this says, and `save_copy` fails.
    pub unread: Vec<String>,
    /// The program itself, with Windows' files and what is kept for an undo.
    pub program_bytes: u64,
    /// All of it.
    pub total_bytes: u64,
    /// What `save_copy` would copy. Nothing of Steam's folder.
    pub copy_bytes: u64,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct DocumentsOffer {
    pub count: u64,
    pub bytes: u64,
    /// The folder that all of them are in.
    pub path: String,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct LeftOutOffer {
    pub count: u64,
    pub bytes: u64,
    /// The folders it is in, by their own names.
    pub names: Vec<String>,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct GamesOffer {
    /// The one in use now.
    pub path: String,
    /// Of all folders, with Steam itself.
    pub bytes: u64,
    pub names: Vec<String>,
    /// Steam keeps saved games there, and not all of them are in its cloud.
    pub has_saves: bool,
    /// All of them, also those from before the person chose another.
    pub folders: Vec<GamesFolder>,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct GamesFolder {
    pub path: String,
    pub bytes: u64,
    /// Names in it that are not Steam's. They stay.
    pub stays: Vec<String>,
    /// Its disk is not connected. The folder stays.
    pub away: bool,
}

/// A copy of what somebody has made with a program, as `save_copy` makes it.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SavesCopy {
    pub path: String,
    /// The program it is of.
    pub name: String,
    /// Seconds since 1970.
    pub made: u64,
    pub bytes: u64,
    /// Programs of the library it fits, by their IDs.
    pub programs: Vec<String>,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct SavesBack {
    pub files: u64,
    /// The folder with what was there and gave way.
    pub set_aside: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PlaceKind {
    /// Documents, downloads and saved games.
    Files,
    /// What it saves for itself, as most programs do.
    AppData,
    /// The program itself. Old ones save there too.
    OwnFolder,
    AllUsers,
    /// `path` is a key: the registry editor shows it.
    Registry,
    SteamGames,
    Elsewhere,
}
/// Where a program is, or has saved something.
#[derive(Clone, Debug, uniffi::Record)]
pub struct PlaceView {
    pub kind: PlaceKind,
    /// The last part of the path.
    pub title: String,
    pub path: String,
    pub bytes: u64,
}

/// What `remove_everything` would remove. Everything is named, and every byte counts once.
#[derive(Clone, Debug, uniffi::Record)]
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
#[derive(Clone, Debug, uniffi::Record)]
pub struct RemovalItem {
    pub kind: RemovalKind,
    /// The programs it is of; none when nobody knows. Of something unknown, its own name.
    pub names: Vec<String>,
    /// When it is in one place.
    pub path: Option<String>,
    /// How many programs, Mac apps, copies or files. 0 when that says nothing.
    pub count: u32,
    /// Nil when nobody knows.
    pub bytes: Option<u64>,
    /// `files` of a program whose data is damaged: the older copies of its saves stay with them.
    pub with_older_saves: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RemovalKind {
    /// Goes: the programs that share a place, with what belongs to them alone.
    Program,
    /// Goes: the engine, downloads and logs.
    Engine,
    /// Goes: Mac apps in our folder.
    Launchers,
    /// Goes: a Mac app that somebody has moved elsewhere.
    MovedLauncher,
    /// Goes: copies of saves from before an update, or before others were brought back.
    OlderSaves,
    /// Goes: files that a program has written and that are no saves as far as anybody can tell.
    NotKept,
    /// Goes: settings and preferences.
    Settings,
    /// Goes.
    Caches,
    /// Goes.
    CrashReports,
    /// Goes with the files: documents and saves.
    Files,
    /// Goes with the files: the same of a program that was deleted earlier.
    LeftFiles,
    /// Goes with the files.
    SteamGames,
    /// Stays: nothing of ours.
    Unknown,
    /// Stays: Steam in a folder that nobody knows to be ours.
    SteamFolder,
    /// Stays: caches of the engine that another app may use as well.
    SharedCaches,
}

/// Forgets the preferences of the app, once more when it ends after a removal of everything: the windows note their sizes until
/// they are closed. Can take 15 seconds, so not on the main thread. Does nothing in a copy for development.
#[uniffi::export]
pub fn forget_preferences() {
    oc_app::forget_preferences();
}

/// Endings of the files that can be added, in lower case and without the dot. Folders can be added as well.
#[uniffi::export]
pub fn supported_types() -> Vec<String> {
    oc_app::supported_types().map(str::to_owned).collect()
}

/// A copy of the log that `UiMessage.log_path` names, for the person: without their name, that of the Mac, and passwords. Also
/// when the core could not be created. Reads the whole log, so not on the main thread.
#[uniffi::export]
pub fn log_to_show(log: String) -> Result<String, CoreError> {
    Ok(oc_app::log_to_show(&log)?)
}

#[derive(uniffi::Object)]
pub struct CoreApi {
    app: oc_app::App,
}

/// For a service that was not opened in the usual way. Swift does not see it.
impl From<oc_app::App> for CoreApi {
    fn from(app: oc_app::App) -> Self {
        Self { app }
    }
}

#[uniffi::export]
impl CoreApi {
    /// `support_dir` nil means the standard place. Takes the single-instance lock.
    #[uniffi::constructor]
    pub fn new(support_dir: Option<String>, sink: Arc<dyn EventSink>) -> Result<Arc<Self>, CoreError> {
        let support = support_dir.as_deref().map(Path::new);
        let app = oc_app::App::open(support, events(sink))?;
        Ok(Arc::new(Self { app }))
    }
    /// Recover jobs, refresh the helper copy, remove launchers without a program. Stale launchers are rebuilt in the background
    /// afterwards. Call once, off the main thread.
    pub fn startup(&self) -> Result<(), CoreError> {
        Ok(self.app.startup()?)
    }
    /// Ends running commands and background work. The interface calls it when the app quits, because AppKit exits without dropping objects.
    /// Waits for changes that were begun, such as saves that are being brought back. Can take 23 seconds. Never call it from an
    /// event.
    pub fn close(&self) -> Result<(), CoreError> {
        Ok(self.app.close()?)
    }
    pub fn library(&self) -> Result<Library, CoreError> {
        Ok(self.app.library()?.into())
    }
    // Jobs return an ID at once and report through events.
    pub fn set_up_engine(&self, local_archive: Option<String>) -> Result<String, CoreError> {
        Ok(self.app.set_up_engine(local_archive.as_deref())?)
    }
    /// Quick, and never fails: for the words while something is dragged. Works before the engine is there.
    pub fn look(&self, paths: Vec<String>) -> DropLook {
        self.app.look(&paths).into()
    }
    /// `with`: files and folders that the person has picked because the program lacks something. Then `missing` is what it lacks
    /// even so. `not-in-it`, or `wrong-kind-of-file` for another processor, when none of them is of use.
    pub fn inspect(&self, path: String, with: Vec<String>) -> Result<Offer, CoreError> {
        Ok(self.app.inspect_with(&path, &with)?.into())
    }
    /// What the program lacks and is among `with` is copied beside it, in the same job.
    pub fn install(
        &self,
        path: String,
        bottle: Option<String>,
        show_installer: bool,
        with: Vec<String>,
    ) -> Result<String, CoreError> {
        Ok(self.app.install_with(&path, bottle.as_deref(), show_installer, &with)?)
    }
    pub fn add_steam(&self, local_installer: Option<String>) -> Result<String, CoreError> {
        Ok(self.app.add_steam(local_installer.as_deref())?)
    }
    /// Brings up Steam, with an app ID the page where it installs that game.
    pub fn open_steam(&self, app: Option<u32>) -> Result<(), CoreError> {
        Ok(self.app.open_steam(app)?)
    }
    pub fn choose_programs(&self, job: String, paths: Vec<String>) -> Result<(), CoreError> {
        Ok(self.app.choose_programs(&job, &paths)?)
    }
    /// For `Unclear` and `NewProgram`. With `false` the same job goes on as the installation of a new program.
    pub fn answer_drop(&self, job: String, add_to_program: bool) -> Result<(), CoreError> {
        Ok(self.app.answer_drop(&job, add_to_program)?)
    }
    /// It is used for this one archive and kept nowhere.
    pub fn answer_password(&self, job: String, password: String) -> Result<(), CoreError> {
        Ok(self.app.answer_password(&job, oc_app::Password::new(password))?)
    }
    pub fn cancel(&self, job: String) -> Result<(), CoreError> {
        Ok(self.app.cancel(&job)?)
    }
    /// Start a job again. Returns the new job. One that still runs is cancelled first.
    pub fn retry(&self, job: String, with: RetryWith) -> Result<String, CoreError> {
        Ok(self.app.retry(&job, with.into())?)
    }
    pub fn dismiss_job(&self, job: String) -> Result<(), CoreError> {
        Ok(self.app.dismiss_job(&job)?)
    }
    // Programs.
    pub fn open_program(&self, program: String) -> Result<(), CoreError> {
        Ok(self.app.open_program(&program)?)
    }
    /// Fails with code `no-access` when the program cannot see the file; then call again with `copy`.
    pub fn open_file(&self, program: String, file: String, copy: bool) -> Result<(), CoreError> {
        Ok(self.app.open_file(&program, &file, copy)?)
    }
    /// Finds out what the files are to this program, and begins at once when that is clear. An archive or disc image is only
    /// looked into by the job.
    pub fn drop_on(&self, program: String, paths: Vec<String>) -> Result<DropResult, CoreError> {
        Ok(self.app.drop_on(&program, &paths)?.into())
    }
    /// The person has said that they belong to this program. When it could not start for want of a file, it opens afterwards.
    pub fn add_to(&self, program: String, paths: Vec<String>) -> Result<String, CoreError> {
        Ok(self.app.add_to(&program, &paths)?)
    }
    /// What they replaced comes back. Fails with `bottle-busy` while the program is open.
    pub fn remove_additions(&self, program: String, ids: Vec<String>) -> Result<(), CoreError> {
        Ok(self.app.remove_additions(&program, &ids)?)
    }
    /// Its own files that could start it, the likely ones first. Can take a second, for the icons.
    pub fn start_files(&self, program: String) -> Result<Vec<FoundProgram>, CoreError> {
        Ok(self.app.start_files(&program)?.into_iter().map(Into::into).collect())
    }
    /// From now on this file starts the program. Its name, settings and saved files stay. Fails with `setting-refused` for a file
    /// outside of its folder, and with `bottle-busy` while it is open.
    pub fn set_start_file(&self, program: String, path: String) -> Result<(), CoreError> {
        Ok(self.app.set_start_file(&program, &path)?)
    }
    /// Another file of the program as a program of its own, not shown in the library. Returns its ID, for `open_program`.
    pub fn add_start_file(&self, program: String, path: String) -> Result<String, CoreError> {
        Ok(self.app.add_start_file(&program, &path)?)
    }
    /// Set-up files that came with the program, in the order in which they should run.
    pub fn setup_files(&self, program: String) -> Result<Vec<SetupFile>, CoreError> {
        Ok(self.app.setup_files(&program)?.into_iter().map(Into::into).collect())
    }
    /// Runs them one after the other in one job, which `undo_install` takes back as one, and then opens the program.
    pub fn run_setup_files(&self, program: String, paths: Vec<String>) -> Result<String, CoreError> {
        Ok(self.app.run_setup_files(&program, &paths)?)
    }
    pub fn stop(&self, program: String) -> Result<(), CoreError> {
        Ok(self.app.stop(&program)?)
    }
    /// Its start does not go on, and the person waits all the same.
    pub fn keep_waiting(&self, program: String) -> Result<(), CoreError> {
        Ok(self.app.keep_waiting(&program)?)
    }
    /// Closes it and opens it once more. When this returns, it is closed and starting.
    pub fn open_again(&self, program: String) -> Result<(), CoreError> {
        Ok(self.app.open_again(&program)?)
    }
    /// The person has read `news`.
    pub fn seen_news(&self, program: String) -> Result<(), CoreError> {
        Ok(self.app.seen_news(&program)?)
    }
    pub fn acknowledge(&self, program: String) -> Result<(), CoreError> {
        Ok(self.app.acknowledge(&program)?)
    }
    pub fn rename(&self, program: String, name: String) -> Result<(), CoreError> {
        Ok(self.app.rename(&program, &name)?)
    }
    pub fn set_shown(&self, program: String, shown: bool) -> Result<(), CoreError> {
        Ok(self.app.set_shown(&program, shown)?)
    }
    pub fn save_settings(&self, program: String, settings: SettingsView) -> Result<(), CoreError> {
        Ok(self.app.save_settings(&program, settings.into())?)
    }
    pub fn add_folder(&self, program: String, path: String, writable: bool) -> Result<(), CoreError> {
        Ok(self.app.add_folder(&program, &path, writable)?)
    }
    pub fn remove_folder(&self, program: String, letter: String) -> Result<(), CoreError> {
        Ok(self.app.remove_folder(&program, &letter)?)
    }
    /// Fails with `bottle-busy` while a program of the bottle runs or starts: a copy does not end the original unasked.
    pub fn duplicate(&self, program: String) -> Result<(), CoreError> {
        Ok(self.app.duplicate(&program)?)
    }
    pub fn undo_install(&self, program: String) -> Result<(), CoreError> {
        Ok(self.app.undo_install(&program)?)
    }
    /// Tries once more what `ProgramView.engine_notice` tells of, and returns at the end. Stops the program first.
    pub fn move_to_newest_engine(&self, program: String) -> Result<(), CoreError> {
        Ok(self.app.move_to_newest_engine(&program)?)
    }
    /// What `remove` is about. Measures now: call it when the question is about to be shown, off the main thread.
    pub fn before_remove(&self, program: String) -> Result<RemoveOffer, CoreError> {
        Ok(self.app.before_remove(&program)?.into())
    }
    /// Deletes the program with everything that was made with it, for good. The person has seen what `before_remove` says. A game
    /// of Steam's is removed by Steam, which asks for that itself.
    ///
    /// Fails with `setting-refused` when Steam's games folder is not there, for example on a disk that is not connected.
    pub fn remove(&self, program: String) -> Result<(), CoreError> {
        Ok(self.app.remove(&program)?)
    }
    /// Where the program is, and where it has saved something. Measures now.
    pub fn places(&self, program: String) -> Result<Vec<PlaceView>, CoreError> {
        Ok(self.app.places(&program)?.into_iter().map(Into::into).collect())
    }
    /// Copies saved games, settings and documents into a new folder in this one, and returns that. Off the main thread: it can
    /// take minutes on another disk. The folder is there completely or not at all. Fails with `bottle-busy` while a program of
    /// the bottle runs, and with `setting-refused` for a folder of ours.
    pub fn save_copy(&self, program: String, folder: String) -> Result<String, CoreError> {
        Ok(self.app.save_copy(&program, &folder)?)
    }
    /// The copy that this folder is. None when it is something else.
    pub fn saves_copy(&self, folder: String) -> Result<Option<SavesCopy>, CoreError> {
        Ok(self.app.saves_copy(&folder)?.map(Into::into))
    }
    /// Puts what is in a copy to where the program looks for it. The copy wins, and what was there and differs is set aside.
    /// Fails with `bottle-busy` while a program of the bottle runs, and with `setting-refused` when it is no such copy.
    pub fn bring_saves_back(&self, program: String, copy: String) -> Result<SavesBack, CoreError> {
        Ok(self.app.bring_saves_back(&program, &copy)?.into())
    }
    /// Makes one of `ProgramView.earlier_saves` the present saves of the program and of what is in the same place, and keeps
    /// those it had as another. Its documents stay as they are. Stops the program first and returns at the end. When it fails,
    /// nothing has changed: `bottle-busy` while a job works on it, `disk-full` with both amounts, others with `hint`.
    pub fn bring_earlier_saves_back(&self, program: String, id: String) -> Result<(), CoreError> {
        Ok(self.app.bring_earlier_saves_back(&program, &id)?)
    }
    // Help.
    pub fn next_fix(&self, program: String) -> Result<Option<FixOffer>, CoreError> {
        Ok(self.app.next_fix(&program)?.map(Into::into))
    }
    pub fn apply_fix(&self, program: String, fix: String) -> Result<Option<String>, CoreError> {
        Ok(self.app.apply_fix(&program, &fix)?)
    }
    pub fn undo_fixes(&self, program: String) -> Result<(), CoreError> {
        Ok(self.app.undo_fixes(&program)?)
    }
    /// Program or job ID. A copy for the person, like that of `log_to_show`.
    pub fn log_path(&self, program: String) -> Result<Option<String>, CoreError> {
        Ok(self.app.log_path(&program)?)
    }
    /// Program or job ID.
    pub fn report(&self, program: String) -> Result<String, CoreError> {
        Ok(self.app.report(&program)?)
    }
    // Advanced.
    /// Returns once the tool has started.
    pub fn run_tool(&self, program: String, tool: WindowsTool) -> Result<(), CoreError> {
        Ok(self.app.run_tool(&program, tool.into())?)
    }
    /// Returns the output, at most 1 MB, when the command has ended.
    pub fn run_command(&self, program: String, command: String) -> Result<String, CoreError> {
        Ok(self.app.run_command(&program, &command)?)
    }
    pub fn c_drive(&self, program: String) -> Result<String, CoreError> {
        Ok(self.app.c_drive(&program)?)
    }
    // Settings window.
    pub fn storage(&self) -> Result<StorageView, CoreError> {
        Ok(self.app.storage()?.into())
    }
    /// Moves nothing. Fails while Steam runs, or when the disk is not APFS.
    pub fn set_steam_dir(&self, folder: String) -> Result<(), CoreError> {
        Ok(self.app.set_steam_dir(&folder)?)
    }
    pub fn delete_downloads(&self) -> Result<(), CoreError> {
        Ok(self.app.delete_downloads()?)
    }
    pub fn export_engine(&self, folder: String) -> Result<(), CoreError> {
        Ok(self.app.export_engine(&folder)?)
    }
    /// Measures, which can take some seconds.
    pub fn removal(&self) -> Result<RemovalView, CoreError> {
        Ok(self.app.removal()?.into())
    }
    /// Ends all programs and removes everything of ours; can take a minute. When it returns, the app has to quit: this object is
    /// closed. The answer is what stays in our folders because it is not ours.
    ///
    /// `shown`: `goes` and `with_files` as the person has seen them. When more would go now, nothing does: `removal-changed`.
    /// Without `delete_files`, saves are copied out of all programs first. When a file cannot be copied, nothing is removed:
    /// `saves-not-copied` with `name`, `file` and `cause`, for a full disk also `need` and `free`.
    ///
    /// Fails with `not-removed` when something is left. Then the app has to quit as well, or to call this again; the next
    /// start goes on with it. After every other failure nothing was removed and the app goes on, for example
    /// `setting-refused` while something is being installed and `did-not-stop`.
    pub fn remove_everything(
        &self,
        delete_files: bool,
        shown: Vec<RemovalItem>,
    ) -> Result<Vec<RemovalItem>, CoreError> {
        let shown: Vec<_> = shown.into_iter().map(Into::into).collect();
        let stays = self.app.remove_everything(delete_files, Some(&shown))?;
        Ok(stays.into_iter().map(Into::into).collect())
    }
}
