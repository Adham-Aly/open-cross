use crate::{Code, FixId, brand};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a person sees when something went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub title: String,
    pub body: String,
    pub actions: Vec<Action>,
}

/// Buttons a message offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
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
    /// Stop the program.
    Stop,
    /// Choose or drop the file it lacks.
    AddFile,
    /// Choose something else to add.
    ChooseFile,
    /// Run set-up files that came with the program.
    RunSetupFiles,
    /// Open Software Update in System Settings.
    UpdateMac,
    /// Hide the question until there is a new one.
    KeepWaiting,
    /// Stop the program and open it once more.
    OpenAgain,
}

const ADDED_LATER: &str = "{file} can be added once it has stopped. Unsaved work in it will be lost.";
const SOME_MISSING: &str = "{file} did not come with it. It needs its whole folder: download {name} again, then drop the folder or archive here.";
const MANY_MISSING: &str = "{file} and {others} more did not come with it. It needs its whole folder: download {name} again, then drop the folder \
                            or archive here.";

/// The words for `code`, with `params` filled in. Without a value, `{name}` reads "this program", and a sentence
/// with any other missing value is left out. `bottle-busy` takes `file` when something is to be added. `engine-missing` takes `newer` when an earlier one is there. `missing-file` takes `count` when it is about several, and `others` for those
/// that `file` does not name. `installer-failed` takes `program` when it was to help that one. `said` is what a program that ended badly has told the person last.
pub fn message(code: Code, params: &BTreeMap<String, String>) -> Message {
    let (mut title, mut body, actions) = template(code);
    if code == Code::BottleBusy && params.contains_key("file") {
        body = ADDED_LATER;
    }
    if code == Code::EngineMissing && params.contains_key("newer") {
        // The app gets it by itself. The jobs wait for that.
        title = "{name} needs the newer Windows engine";
        body = "It was used with a newer one than there is now. {app} downloads that again, which needs the internet. Try again \
                when that is done. Until then nothing in it is changed.";
    }
    if code == Code::MissingFile && params.contains_key("count") {
        // The words of the question before it was added.
        title = "{name} is not complete";
        body = match params.contains_key("others") {
            true => MANY_MISSING,
            false => SOME_MISSING,
        };
    }
    if code == Code::StartStalled && params.contains_key("updating") {
        body = "{name} is updating itself, and nothing has moved for some minutes. On a slow connection that can take long, so it is \
                best to keep waiting.";
    } else if code == Code::StartStalled && !params.contains_key("tried") {
        body = "Nothing has happened for some minutes. You can keep waiting or open it again.";
    }
    let mut body = fill(body, params);
    let is_bad_end = matches!(
        code,
        Code::NoWindow | Code::Crashed | Code::DidNotStart | Code::NoFixHelped | Code::WrongProgram
    );
    // What the program itself had to say helps more than anything that can be said about it.
    if let Some(said) = params.get("said").filter(|_| is_bad_end) {
        let stop = if said.ends_with(['.', '!', '?', '…']) {
            ""
        } else {
            "."
        };
        body = format!("Its last message was: “{said}{stop}” {body}");
    }
    Message {
        title: fill(title, params),
        body,
        actions: actions.to_vec(),
    }
}

/// The words for something worth knowing about an install that succeeded.
pub fn note(code: Code, params: &BTreeMap<String, String>) -> Message {
    if code != Code::InstallerFailed {
        return Message {
            actions: vec![Action::Dismiss],
            ..message(code, params)
        };
    }
    Message {
        title: fill("{name} may not be complete", params),
        body: "Its installer reported a problem, but the program is there. Try it. If it does not work, remove it and install \
               it again."
            .into(),
        actions: vec![Action::CopyReport, Action::ShowLog, Action::Dismiss],
    }
}

/// The program goes on with the engine from before an update, because the newer one could not take it over for this reason.
pub fn stays_behind(code: Code, params: &BTreeMap<String, String>) -> Message {
    let reason = match code {
        Code::DiskFull => {
            "It needs about {need} of free space, and {free} is free. Free up some space, then try again."
        }
        _ => "{hint}",
    };
    let body = "It could not go on with the newer part that runs Windows programs. Nothing in it was changed.";
    Message {
        title: fill("{name} runs as it did before the update", params),
        body: format!("{body} {}", fill(reason, params)).trim_end().to_owned(),
        actions: vec![Action::Retry, Action::CopyReport],
    }
}

/// After the graphics setting was changed because the program did not start.
pub fn graphics_changed(is_game: bool) -> String {
    let what = if is_game { "game" } else { "app" };
    format!("{} changed the graphics setting so this {what} can start.", brand::NAME)
}

/// Title and explanation of a fix. `component` is the Windows component `AddRuntime` installs.
pub fn fix_words(fix: FixId, program: &str, component: &str, source: &str) -> (String, String) {
    let (title, explanation) = match fix {
        FixId::AddRuntime => (
            "Add a missing Windows component",
            "{name} needs {component}. {app} can download it from {source}.",
        ),
        FixId::UseDirect3d11 => ("Older graphics version", "Many games run better with it."),
        FixId::CompatibleGraphics => (
            "Compatible graphics",
            "Slower, but draws some programs correctly that otherwise look wrong or stay black.",
        ),
        FixId::AlternativeGraphics => (
            "Other graphics engine",
            "Draws newer games in another way. Still experimental.",
        ),
        FixId::ExactMaths => (
            "More exact calculations",
            "Fixes wrong positions or numbers in some older programs. Can be much slower.",
        ),
        FixId::OldProgramMode => (
            "Older-program mode",
            "Allows some old launchers and setup tools to start.",
        ),
        FixId::StandardSync => ("Safer timing", "Can stop random freezes. Can make games slower."),
    };
    let params = [("name", program), ("component", component), ("source", source)]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .into();
    (title.to_owned(), fill(explanation, &params))
}

/// `{app}` is the product's name, and so is `{tried}` when remedies were tried. `{fix}` is the one that the person has tried last. `{file}` gets its quotation marks here. Titles use
/// no value except `{name}` and `{file}`, which have words of their own when they are missing.
fn template(code: Code) -> (&'static str, &'static str, &'static [Action]) {
    use Action::*;
    match code {
        Code::EngineMissing => (
            "{app} needs its Windows engine",
            "It is downloaded once, {size}.",
            &[Retry],
        ),
        Code::EngineDownload => (
            "The download did not finish",
            "Check your internet connection. What was downloaded is kept.",
            &[Retry, UseLocalFile],
        ),
        Code::EngineDamaged => (
            "The engine file is damaged",
            "It does not match the expected file, so it was not used.",
            &[Retry, UseLocalFile],
        ),
        Code::EngineBlocked => (
            "macOS stopped the Windows engine",
            "macOS no longer accepts this engine. Programs cannot run until a newer engine is available.",
            &[ShowLog, Dismiss],
        ),
        Code::MacTooOld => (
            "This Mac needs a newer macOS",
            "{app} needs macOS {minimum} or later. This Mac has macOS {macos}. Update macOS, then open {app} again.",
            &[UpdateMac, Dismiss],
        ),
        Code::NotAppleSilicon => (
            "This Mac is not supported",
            "{app} needs a Mac with Apple silicon. This one has an Intel processor, and no update can change that.",
            &[Dismiss],
        ),
        Code::MacUnsuitable => (
            "This Mac cannot run Windows programs",
            "macOS says that a part {app} needs is missing here. Install all updates of macOS, restart the Mac and open {app} again.",
            &[UpdateMac, Dismiss],
        ),
        Code::FromNewer => (
            "{name} comes from a newer Mac",
            "It was last used with a newer macOS or a newer {app}. Update both here, then it opens again. Until then nothing in it \
             is changed.",
            &[UpdateMac, Dismiss],
        ),
        Code::NotFound => (
            "{name} is no longer there",
            "It may have been moved or deleted.",
            &[RemoveProgram, Dismiss],
        ),
        Code::NotAWindowsFile => (
            "{app} can’t use this file",
            "Add a game or app: its whole folder, an archive or an installer.",
            &[ChooseFile, Dismiss],
        ),
        Code::OtherSystem => (
            "This is not for Windows",
            "It was made for another system. Look for the Windows version.",
            &[ChooseFile, Dismiss],
        ),
        Code::Unfinished => (
            "{file} is not completely downloaded",
            "Wait until it is complete, then add it.",
            &[Retry, Dismiss],
        ),
        Code::Library => (
            "This is only a part of a program",
            "Drop it on the program that needs it.",
            &[Dismiss],
        ),
        Code::Driver => (
            "This is a Windows driver",
            "Windows drivers cannot run on a Mac.",
            &[Dismiss],
        ),
        Code::Unreadable => (
            "{file} could not be opened",
            "{app} may not read it, or it is on a disk that is gone. Copy it to your Downloads folder, then add it from there.",
            &[Retry, Dismiss],
        ),
        Code::MacApp => (
            "This is for the Mac already",
            "Open it from Finder. It does not need {app}.",
            &[Dismiss],
        ),
        Code::MacVersion => (
            "This is the Mac version",
            "Open it from Finder. It does not need {app}.",
            &[Dismiss],
        ),
        Code::Shortcut => (
            "This is only a shortcut",
            "It points to a program on a Windows PC. Add the folder that program is in, or ask whoever sent it for the whole folder.",
            &[ChooseFile, Dismiss],
        ),
        Code::NoProgramInFolder => (
            "No Windows program in this folder",
            "Choose the folder that has the game’s .exe file in it.",
            &[ChooseFile, Dismiss],
        ),
        Code::DamagedFile => (
            "{file} is damaged or incomplete",
            "Download it again, then open the new file.",
            &[Dismiss],
        ),
        Code::UnsupportedStorePackage => (
            "Windows Store packages do not work here",
            "Look for a normal installer, usually an .exe or .msi file.",
            &[Dismiss],
        ),
        Code::Unsupported16Bit => (
            "This program is too old",
            "It was made for 16-bit Windows, which does not run here.",
            &[Dismiss],
        ),
        Code::UnsupportedArm32 => (
            "This program does not work here",
            "It was made for an old kind of Windows phone or tablet.",
            &[Dismiss],
        ),
        Code::UnsafeArchive => (
            "{file} was not opened",
            "It is built in a way that could damage other files. Download it again from its publisher.",
            &[Dismiss],
        ),
        Code::ArchiveLocked => (
            "{file} needs a password",
            "Unpack it yourself, then open the folder.",
            &[Dismiss],
        ),
        Code::ArchiveUnreadable => (
            "{file} is damaged",
            "Download it again, then add the new file.",
            &[Dismiss],
        ),
        Code::ArchivePartMissing => (
            "A part of this archive is missing",
            "{file} is not there. Put all parts into the same folder, then try again.",
            &[Retry, Dismiss],
        ),
        Code::ArchiveUnsupported => (
            "{file} cannot be opened here",
            "Unpack it with the program that made it, then open the folder.",
            &[ChooseFile, Dismiss],
        ),
        Code::FolderTooBig => (
            "This folder was not copied",
            "It is too big or holds other things as well. Choose the program inside it, or a smaller folder.",
            &[Dismiss],
        ),
        Code::DiscUnreadable => (
            "{file} could not be read",
            "It may be damaged or incomplete. Download or copy it again.",
            &[Dismiss],
        ),
        Code::DiskFull => (
            "There is not enough space",
            "{name} needs about {need}. {free} is free. Free up some space, then try again.",
            &[Retry],
        ),
        Code::NotApfs => (
            "This disk cannot be used",
            "Programs need a disk in Apple’s APFS format. Choose another folder.",
            &[Dismiss],
        ),
        Code::FolderRefused => (
            "This folder cannot be used",
            "It holds {app}’s own files, or too much of your Mac. Choose another folder.",
            &[Dismiss],
        ),
        Code::SettingRefused => ("This cannot be used", "{hint}", &[Dismiss]),
        Code::NoAccess => (
            "{name} cannot see that file",
            "Open a copy, or let it use the folder “{folder}”.",
            &[OpenCopy, AddFolder],
        ),
        Code::InstallerFailed => (
            "{name} was not installed",
            "Its installer stopped with error {exit}. Nothing was changed. {program} may work without it, so you can open it all the same.",
            &[ShowInstaller, Retry, CopyReport, ShowLog],
        ),
        Code::InstallNotSaved => (
            "{name} was not installed",
            "Its installer finished, but not everything it had set up was saved. So all of it was taken back, and nothing was \
             changed. Restart your Mac, then try again.",
            &[Retry, CopyReport, ShowLog],
        ),
        Code::InstallerCancelled => ("Installation canceled", "Nothing was changed.", &[Retry, Dismiss]),
        Code::NothingInstalled => (
            "Nothing new was found",
            "The installer finished, but no new program appeared. If this is a part that another program needs, drop it on \
             that program instead.",
            &[ChooseProgram, ShowInstaller, RemoveProgram],
        ),
        Code::NeedsDriver => (
            "This needs a Windows driver",
            "Windows drivers cannot run on a Mac, so parts of it will not work.",
            &[Dismiss],
        ),
        Code::ComponentsOnly => (
            "Add your program first",
            "{file} only holds Windows components. {app} installs what a program needs when you add it.",
            &[Dismiss],
        ),
        Code::WrongKindOfFile => (
            "{file} does not fit {name}",
            "It was made for {is} programs, and {name} is a {wants} program. Look for the {wants} version.",
            &[Dismiss],
        ),
        Code::NotInIt => ("{file} is not in it", "Nothing was added.", &[AddFile, Dismiss]),
        Code::NothingNew => (
            "Nothing new was added",
            "{name} already has these files. Nothing was changed.",
            &[CopyReport, Dismiss],
        ),
        Code::NothingForIt => (
            "Nothing was added",
            "There is nothing in {file} that belongs to {name}.",
            &[CopyReport, Dismiss],
        ),
        Code::KeptItsOwn => (
            "Nothing was added",
            "{name} has its own {file}, which stays.",
            &[CopyReport, Dismiss],
        ),
        Code::SetupIncomplete => (
            "Part of the set-up did not work",
            "{file} reported a problem. Everything else ran. If {name} works, nothing is left to do.",
            &[RunSetupFiles, CopyReport, ShowLog, Dismiss],
        ),
        Code::DownloadFailed => (
            "{name} could not be downloaded",
            "Check your internet connection, or choose the file yourself.",
            &[Retry, UseLocalFile],
        ),
        Code::HashMismatch => (
            "The download of {name} has changed",
            "Its publisher may have replaced it. It was not used.",
            &[UseLocalFile, Dismiss],
        ),
        Code::BottleBusy => (
            "{name} is running",
            "It has to stop first. Unsaved work in it will be lost.",
            &[StopAndContinue, Dismiss],
        ),
        Code::BottleChanging => (
            "{name} is being changed",
            "Wait until the installation is finished, then open it again.",
            &[Dismiss],
        ),
        Code::AlreadyRunning => ("{name} is already open", "", &[Dismiss]),
        Code::NoWindow => (
            "{name} closed without opening a window",
            "What to try next:",
            &[TryFix, CopyReport, ShowLog],
        ),
        Code::Crashed => (
            "{name} stopped unexpectedly",
            "Open it again. If it happens again, this may help:",
            &[TryFix, CopyReport, ShowLog],
        ),
        Code::MissingFile => (
            "{name} is missing a file",
            "{file} did not come with it. Download {name} again and drop the whole folder or archive here, or only the file.",
            &[AddFile, CopyReport, ShowLog],
        ),
        Code::NeedsComponent => (
            "{name} needs {component}",
            "{app} could not add it. Check your internet connection, then try again. Or download it from {source} and \
             drop the file here.",
            &[Retry, AddFile, CopyReport, ShowLog],
        ),
        Code::NeedsDebugFiles => (
            "{name} is a test version",
            "It needs {file}, which comes only with Microsoft’s Visual Studio. Ask the developer for the finished (Release) \
             version. If you have Visual Studio, add the file here.",
            &[AddFile, CopyReport, ShowLog],
        ),
        Code::DidNotStart => (
            "{name} does not start yet",
            "{tried} tried to fix it, which did not help, and put your settings back. {fix} did not help, and your settings are as they were. What to try next:",
            &[TryFix, CopyReport, ShowLog],
        ),
        Code::NoFixHelped => (
            "{name} does not start yet",
            "Every fix was tried, and none of them helped. Your settings are as they were. What you can still do:",
            &[CopyReport, ShowLog],
        ),
        Code::WrongProgram => (
            "{file} closed at once",
            "It may only be a helper of {name}. Another file may be the right one.",
            &[ChooseProgram, TryFix, CopyReport, ShowLog],
        ),
        Code::NotResponding => (
            "{name} is not responding",
            "It may only be busy. If nothing changes, stop it. Unsaved work in it will be lost.",
            &[Stop, TryFix, CopyReport],
        ),
        Code::NoPicture => (
            "Does {name} show a picture?",
            "If its window stays empty, another graphics setting may help.",
            &[TryFix, CopyReport, ShowLog],
        ),
        Code::OpenWithoutWindow => (
            "{name} is running without a window",
            "It may be finishing its work, or waiting in the background. If you no longer need it, stop it.",
            &[Stop, CopyReport],
        ),
        Code::StartStalled => (
            "{name} does not finish opening",
            "Nothing has happened for some minutes, and {tried} has already opened it again once. You can keep waiting or open it \
             again yourself.",
            &[KeepWaiting, OpenAgain, CopyReport],
        ),
        Code::DidNotStop => (
            "{name} could not be stopped",
            "Restart your Mac, then try again.",
            &[Retry, Dismiss],
        ),
        // It was closed all the same, so the next try is not kept from anything.
        Code::SettingsNotSaved => (
            "{name} had to be closed by force",
            "Its last settings may not have been saved. Try again to go on without them.",
            &[Retry, Dismiss],
        ),
        Code::HelperMissing => (
            "{app} needs to be opened once",
            "Open {app}, then try {name} again.",
            &[Dismiss],
        ),
        Code::AppIncomplete => (
            "{app} is not complete",
            "A part of it is missing. Try again. If that does not help, download {app} again and replace this copy.",
            &[Retry, CopyReport, ShowLog],
        ),
        Code::SandboxFailed => (
            "{name} was not started",
            "The protection around it could not be turned on, so it was not run. Restart your Mac, then try again.",
            &[ShowLog, Dismiss],
        ),
        Code::SteamNotInstalled => (
            "Steam is not installed",
            "Add Steam first, then open this game.",
            &[Dismiss],
        ),
        Code::NotRemoved => ("Not everything was removed", "{hint}", &[Retry, Dismiss]),
        Code::SavesNotCopied => (
            "The saves of “{name}” could not be copied",
            "{reason} No program and no saves were deleted.",
            &[Retry, Dismiss],
        ),
        Code::RemovalChanged => (
            "Something has changed",
            "There is more to delete than was listed. Nothing was deleted. Look at the list again.",
            &[Dismiss],
        ),
        Code::Cancelled => ("Canceled", "Nothing was changed.", &[Dismiss]),
        Code::BadData => (
            "One of {app}’s files is damaged",
            "It could not be read. Your programs’ own files are not affected.",
            &[ShowLog, Dismiss],
        ),
        Code::Internal => ("Something went wrong", "{hint}", &[ShowLog, CopyReport, Dismiss]),
    }
}

fn fill(template: &str, params: &BTreeMap<String, String>) -> String {
    let sentences: Vec<String> = template
        .split_inclusive(". ")
        .filter_map(|s| fill_sentence(s, params))
        .collect();
    sentences.concat().trim_end().to_owned()
}

/// Goes through the text once, so braces inside a value stay as they are.
fn fill_sentence(sentence: &str, params: &BTreeMap<String, String>) -> Option<String> {
    let mut out = String::new();
    let mut rest = sentence;
    while let Some((before, tail)) = rest.split_once('{') {
        let (key, after) = tail.split_once('}')?;
        out.push_str(before);
        match (key, params.get(key)) {
            ("file", Some(name)) => out.push_str(&format!("“{name}”")),
            ("is" | "wants", Some(arch)) => out.push_str(match arch.as_str() {
                "x86" => "32-bit",
                "x64" => "64-bit",
                _ => "ARM",
            }),
            ("file", None) => out.push_str(if out.is_empty() { "This file" } else { "a file" }),
            (_, Some(value)) => out.push_str(value),
            ("component", None) => out.push_str("a Windows component"),
            ("app", None) => out.push_str(brand::NAME),
            ("minimum", None) => out.push_str(brand::MINIMUM_MACOS),
            ("name", None) => out.push_str(if out.is_empty() { "This program" } else { "this program" }),
            _ => return None,
        }
        rest = after;
    }
    out.push_str(rest);
    Some(out)
}
