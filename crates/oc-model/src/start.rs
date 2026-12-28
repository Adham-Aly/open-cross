//! Why a program did not start, and what was tried about it.

use crate::{Code, FixId, Graphics};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

/// What the log and the program's files say about a program that ended at its start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartFailure {
    /// Windows' number for the fault, for example 0xc06d007e.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exception: Option<u32>,
    /// Where it happened, like `unityplayer.dll+0x1c2f30`, when the engine could tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    pub cause: Cause,
    /// The last message that a program of the session has shown in a window of its own, as one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}
/// DLLs are in lower case, `.dll` included. `needed_by` is the file that asked, when that is known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Cause {
    /// `delayed`: asked for while the program ran, not when it was loaded.
    MissingDll {
        dll: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        needed_by: Option<String>,
        delayed: bool,
    },
    MissingFunction {
        dll: String,
        function: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        needed_by: Option<String>,
    },
    WrongArchitecture {
        dll: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        needed_by: Option<String>,
    },
    /// The first line of a .NET exception that nobody caught.
    DotNet { message: String },
    /// It has a window and never draws anything into it.
    ShowsNothing,
    /// It runs, but cannot show its films.
    NoFilm,
    /// A fault, and nothing more is known.
    Crash,
}

/// One change that may help a program.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Remedy {
    pub id: FixId,
    /// The component to install, for `AddRuntime` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<String>,
}

/// What a session file says about one start, beyond how it ended.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartNotes {
    /// When the person asked for the program, in microseconds since 1970. All starts of one opening have the same. 0: unknown.
    pub opening: u64,
    /// What the program was started with, as a short text to compare. Empty: unknown.
    pub settings: String,
    /// It has broken down or shows nothing, but its process stays.
    pub stuck: bool,
    /// The person has closed its window, and it goes on without one.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_window: bool,
    /// Its window may be empty: nobody can tell, and it does nothing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_picture: bool,
    /// The app has closed it, because it hung, to open it once more.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hung: bool,
    /// The app has opened it once more, because the start before hung.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub again: bool,
    /// Its start does not go on, and the person is to say what happens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stalled: Option<Stall>,
    /// The change that this start was to try.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remedy: Option<Remedy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<StartFailure>,
    /// Files that the program lacks and that only its maker has.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// Why the component that it lacks could not be added.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_added: Option<NotAdded>,
}
/// What a program was doing when its start came to a halt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stall {
    /// Nobody knows.
    Quiet,
    /// It was in the middle of an update of its own.
    Updating,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotAdded {
    pub code: Code,
    /// As in `OcError`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

/// `bottles/<id>/starts/<program>.toml`: what is known about the starts of a program. Without it everything is as if the
/// program was new.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartFile {
    pub schema: u32,
    /// The program's own files and the engine, as a short text to compare. With others, nothing here counts any more.
    pub files: String,
    /// The settings it has run normally with, as in `StartNotes`.
    #[serde(default)]
    pub proven: Vec<String>,
    /// The person has not been told yet that the graphics setting was changed for the program: which one it is now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub announce: Option<Graphics>,
    /// The person was asked whether it shows a picture. Not again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked_for_picture: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trial: Option<Trial>,
    /// To be tried when the person opens the program again: the last time it showed nothing, and the person has closed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wish: Option<Remedy>,
    /// Did not help.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<Remedy>,
    /// Helped once, but the person took it back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub declined: Vec<Remedy>,
    /// Did it cover the whole screen when it was last seen? None: never seen. Stays when the program's files change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_screen: Option<bool>,
    /// It is not asked to be a window: the person has chosen full screen while it ran, or it does not let go of that. Until it was
    /// seen in a window again. Stays like `full_screen`, which also says what a game does without being told.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeps_full_screen: bool,
    /// Main files that were replaced because the program did not start with them, as Windows paths. Stays like `full_screen`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrong: Vec<String>,
    /// When the person last chose the main file, in microseconds since 1970. Earlier starts are about another one. Stays as well.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub chosen_at: u64,
    /// What the person has tried with Try a Fix, also when it was taken back, the oldest first. Stays as well.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried: Vec<Tried>,
    /// Of these, what did not help and was taken back, until everything was tried. Then it begins again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub no_help: Vec<FixId>,
    /// The settings, as in `StartNotes`, for which no fix is left. Empty: there may be some.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub used_up: String,
}
fn is_zero(n: &u64) -> bool {
    *n == 0
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tried {
    pub remedy: Remedy,
    /// In microseconds since 1970.
    pub at: u64,
    /// What the program is started with since then, as in `StartNotes`.
    pub settings: String,
}
/// A change that is being tried. It is not in `bottle.toml` until the program has run with it: whatever happens meanwhile, that
/// file holds what the person had.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trial {
    /// As in `StartNotes`.
    pub opening: u64,
    /// The first or second of this opening.
    pub number: u32,
    pub step: TrialStep,
    /// When this step began, in microseconds since 1970.
    pub since: u64,
    pub remedy: Remedy,
    /// What the program is to open, on the Mac.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<PathBuf>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrialStep {
    /// The program is about to be started with it.
    Planned,
    /// The app installs the component first.
    Installing,
    Running,
}
