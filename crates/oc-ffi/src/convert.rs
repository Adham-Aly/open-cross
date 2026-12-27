//! Between the types of `oc-app` and those Swift sees. Every field and case is named here, so the compiler finds a new one
//! that was forgotten.

use crate::*;
use oc_app as app;
use oc_model::{Action, OcError};
use std::sync::Arc;

/// Records with the same fields on both sides. Behind a name: how its value is converted, when it is.
macro_rules! record {
    ($from:ty => $to:ty { $($field:ident $(: $how:ident)?),* $(,)? }) => {
        impl From<$from> for $to {
            fn from(from: $from) -> Self {
                Self { $($field: record!(@$($how)? from.$field)),* }
            }
        }
    };
    (@ $value:expr) => { $value };
    (@into $value:expr) => { $value.into() };
    (@option $value:expr) => { $value.map(Into::into) };
    (@list $value:expr) => { $value.into_iter().map(Into::into).collect() };
}
/// Enumerations with the same names on both sides.
macro_rules! names {
    ($from:ty => $to:ty { $($name:ident),* $(,)? }) => {
        impl From<$from> for $to {
            fn from(from: $from) -> Self {
                match from { $(<$from>::$name => Self::$name),* }
            }
        }
    };
}

// ---- to Swift ----

record!(app::UiMessage => UiMessage { code, title, body, actions: list, detail, log_path, missing });
names!(Action => UiAction {
    Retry, ShowInstaller, ChooseProgram, TryFix, StopAndContinue, AddFolder, OpenCopy, UseLocalFile, RemoveProgram,
    ShowLog, CopyReport, Dismiss, Stop, AddFile, ChooseFile, RunSetupFiles, UpdateMac, KeepWaiting, OpenAgain,
});
record!(app::Library => Library { engine: into, programs: list, jobs: list });
names!(app::RunState => RunState { Idle, Starting, Running });
record!(app::ProgramView => ProgramView {
    id, bottle, name, icon_path, state: into, is_main, is_game, is_steam, steam_app, shown, launcher_path, bottle_name, bottle_programs,
    size_bytes, last_opened, notice, engine_notice: option, problem: option, fixing, reopening, not_responding: option, ways: list, can_fix,
    graphics_in_use: option, has_alternative_graphics, news,
    additions: list, opens_archives, installs_others, main_file, setup_files, can_undo_install, earlier_saves: list, files_path, files_bytes, fixes, restart_needed,
    settings: into, folders: list,
});
record!(app::EarlierSaves => EarlierSaves { id, from, bytes, kind: into, brought_back, updated_since });
names!(app::EarlierKind => EarlierKind { BeforeMacosUpdate, BeforeAppUpdate, BeforeBringingBack });
record!(app::AdditionView => AdditionView { id, title, added, files });
record!(app::GraphicsInUse => GraphicsInUse { set: into, chosen_by: into });
names!(app::GraphicsSet => GraphicsSet { Usual, Compatible, Alternative });
names!(app::GraphicsChooser => GraphicsChooser { Automatic, AfterFailedStart, TryAFix, Person });
record!(app::SettingsView => SettingsView {
    graphics, maths, hide_direct3d12, apple_opengl, old_program_mode, performance_overlay, arguments, environment,
    high_resolution, fast_sync, language,
});
record!(app::FolderView => FolderView { letter, path, writable });
names!(app::JobPhase => JobPhase { Waiting, Downloading, Preparing, Installing, Finishing, Done, Failed, Cancelled });
names!(app::UiJobKind => UiJobKind { Setup, Install, Component, Addition });
names!(app::JobWork => JobWork { Installing, Adding, Updating });
record!(app::JobView => JobView {
    id, kind: into, program, title, icon_path, phase: into, fraction, detail, can_cancel, cancelling, installer_visible, quiet_minutes,
    added, message: option, choices: list, work: into, copied, question: option,
});
record!(app::FoundProgram => FoundProgram { path, name, description, folder, icon_path, is_best, is_likely });
record!(app::SetupFile => SetupFile { path, name, description, is_likely, was_run });
names!(app::OfferAction => OfferAction { Install, Open, AddSteam });
record!(app::Offer => Offer {
    path, title, icon_png, action: into, detail, size_bytes, suggested_bottle, bottles: list, notice, blocked,
    needed_bytes, silent, copies_folder, steam: option, components_only, needed_by, missing, asks_which,
});
names!(app::DropLook => DropLook { Game, App, Installer, Components, Unknown, UnusableFile, UnusableFolder });
record!(app::SteamOffer => SteamOffer { explanation, step: into });
record!(app::BottleChoice => BottleChoice { id, name });
record!(app::RemoveOffer => RemoveOffer {
    name, programs, running, saves: list, saves_bytes, documents: option, games: option, left_out: option,
    unread, program_bytes, total_bytes, copy_bytes,
});
record!(app::DocumentsOffer => DocumentsOffer { count, bytes, path });
record!(app::SavesCopy => SavesCopy { path, name, made, bytes, programs });
record!(app::SavesBack => SavesBack { files, set_aside });
record!(app::LeftOutOffer => LeftOutOffer { count, bytes, names });
record!(app::GamesOffer => GamesOffer { path, bytes, names, has_saves, folders: list });
record!(app::GamesFolder => GamesFolder { path, bytes, stays, away });
names!(app::PlaceKind => PlaceKind { Files, AppData, OwnFolder, AllUsers, Registry, SteamGames, Elsewhere });
record!(app::PlaceView => PlaceView { kind: into, title, path, bytes });
record!(app::FixOffer => FixOffer { id, title, explanation });
record!(app::StorageView => StorageView {
    engine_bytes, downloads_bytes, files_dir, launchers_dir, steam_dir, licences_dir,
});
record!(app::RemovalView => RemovalView {
    goes: list, goes_bytes, with_files: list, with_files_bytes, stays: list, running,
});
record!(app::RemovalItem => RemovalItem { kind: into, names, path, count, bytes, with_older_saves });
record!(RemovalItem => app::RemovalItem { kind: into, names, path, count, bytes, with_older_saves });
names!(app::RemovalKind => RemovalKind {
    Program, Engine, Launchers, MovedLauncher, OlderSaves, NotKept, Settings, Caches, CrashReports, Files, LeftFiles, SteamGames,
    Unknown, SteamFolder, SharedCaches,
});
names!(RemovalKind => app::RemovalKind {
    Program, Engine, Launchers, MovedLauncher, OlderSaves, NotKept, Settings, Caches, CrashReports, Files, LeftFiles, SteamGames,
    Unknown, SteamFolder, SharedCaches,
});

impl From<app::JobQuestion> for JobQuestion {
    fn from(from: app::JobQuestion) -> Self {
        match from {
            app::JobQuestion::Unclear { name } => Self::Unclear { name },
            app::JobQuestion::NewProgram { name } => Self::NewProgram { name },
            app::JobQuestion::Password { archive, wrong } => Self::Password { archive, wrong },
        }
    }
}
impl From<app::DropResult> for DropResult {
    fn from(from: app::DropResult) -> Self {
        match from {
            app::DropResult::Working { job } => Self::Working { job },
            app::DropResult::Opened => Self::Opened,
            app::DropResult::NewProgram => Self::NewProgram,
            app::DropResult::Unclear => Self::Unclear,
        }
    }
}
impl From<app::SteamStep> for SteamStep {
    fn from(from: app::SteamStep) -> Self {
        match from {
            app::SteamStep::Add => Self::Add,
            app::SteamStep::Install { app } => Self::Install { app },
            app::SteamStep::Open { program } => Self::Open { program },
        }
    }
}
impl From<app::EngineView> for EngineView {
    fn from(from: app::EngineView) -> Self {
        match from {
            app::EngineView::Missing {
                download_bytes,
                disk_bytes,
            } => Self::Missing {
                download_bytes,
                disk_bytes,
            },
            app::EngineView::Ready { version } => Self::Ready { version },
            app::EngineView::Broken { message } => Self::Broken {
                message: message.into(),
            },
        }
    }
}

impl From<OcError> for CoreError {
    fn from(e: OcError) -> Self {
        Self::Failed {
            message: Box::new(app::UiMessage::of_failed_call(&e).into()),
        }
    }
}

/// Swift's receiver of events, for `oc_app`.
pub fn events(sink: Arc<dyn EventSink>) -> Arc<dyn app::Events> {
    Arc::new(Sink(sink))
}
struct Sink(Arc<dyn EventSink>);
impl app::Events for Sink {
    fn event(&self, event: app::Event) {
        self.0.on_event(match event {
            app::Event::LibraryChanged => CoreEvent::LibraryChanged,
            app::Event::Job(job) => CoreEvent::Job {
                job: Box::new((*job).into()),
            },
            app::Event::Problem { program, message } => CoreEvent::Problem {
                program,
                message: (*message).into(),
            },
        });
    }
}

// ---- from Swift ----

record!(SettingsView => app::SettingsView {
    graphics, maths, hide_direct3d12, apple_opengl, old_program_mode, performance_overlay, arguments, environment,
    high_resolution, fast_sync, language,
});
names!(WindowsTool => app::WindowsTool { Settings, TaskManager, Controllers, Registry, Restart });

impl From<RetryWith> for app::RetryWith {
    fn from(from: RetryWith) -> Self {
        match from {
            RetryWith::Same => Self::Same,
            RetryWith::ShowInstaller => Self::ShowInstaller,
            RetryWith::StopFirst => Self::StopFirst,
            RetryWith::LocalFile { path } => Self::LocalFile { path },
        }
    }
}
