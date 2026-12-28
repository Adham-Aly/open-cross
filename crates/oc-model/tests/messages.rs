//! Every error has words, with and without its values.

use oc_model::*;
use std::collections::BTreeMap;

const CODES: [Code; 76] = {
    use Code::*;
    [
        EngineMissing,
        EngineDownload,
        EngineDamaged,
        EngineBlocked,
        MacTooOld,
        NotAppleSilicon,
        MacUnsuitable,
        FromNewer,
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
        DiskFull,
        NotApfs,
        FolderRefused,
        SettingRefused,
        NoAccess,
        InstallerFailed,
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
        SteamNotInstalled,
        NotRemoved,
        SavesNotCopied,
        RemovalChanged,
        Cancelled,
        BadData,
        Internal,
    ]
};

fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn the_list_is_complete() {
    for (i, code) in CODES.iter().enumerate() {
        assert_eq!(*code as usize, i);
        assert_eq!(code.to_string().parse(), Ok(*code));
    }
    assert_eq!(Code::Internal as usize + 1, CODES.len());
}

#[test]
fn an_old_mac_is_told_what_it_has_and_what_to_do() {
    let m = message(Code::MacTooOld, &params(&[("macos", "26.5.2")]));
    let minimum = brand::MINIMUM_MACOS;
    assert_eq!(
        m.body,
        format!(
            "OpenCross needs macOS {minimum} or later. This Mac has macOS 26.5.2. Update macOS, then open OpenCross again."
        )
    );
    assert_eq!(m.actions[0], Action::UpdateMac);
    assert!(
        !message(Code::NotAppleSilicon, &BTreeMap::new())
            .actions
            .contains(&Action::UpdateMac)
    );
}

#[test]
fn every_code_has_a_message() {
    let keys = [
        "name",
        "size",
        "need",
        "free",
        "folder",
        "exit",
        "file",
        "hint",
        "reason",
        "is",
        "wants",
        "component",
        "source",
    ];
    let all = params(&keys.map(|k| (k, "Value")));
    for code in CODES {
        for params in [&all, &BTreeMap::new()] {
            let m = message(code, params);
            assert!(!m.title.is_empty() && !m.actions.is_empty(), "{code}");
            assert!(!format!("{} {}", m.title, m.body).contains(['{', '}']), "{code}: {m:?}");
        }
        assert_eq!(
            message(code, &all).body.is_empty(),
            code == Code::AlreadyRunning,
            "{code}"
        );
    }
}

#[test]
fn values_are_filled_in() {
    let m = message(
        Code::DiskFull,
        &params(&[("name", "{need}"), ("need", "3 GB"), ("free", "1 GB")]),
    );
    assert_eq!(
        m.body,
        "{need} needs about 3 GB. 1 GB is free. Free up some space, then try again."
    );
    assert_eq!(m.actions, [Action::Retry]);
}

#[test]
fn missing_files_are_named() {
    let one = message(Code::MissingFile, &params(&[("name", "Fx"), ("file", "fmod.dll")]));
    assert_eq!(one.title, "Fx is missing a file");
    assert!(
        one.body
            .starts_with("“fmod.dll” did not come with it. Download Fx again")
    );
    let several = message(
        Code::MissingFile,
        &params(&[("name", "Fx"), ("file", "a.dll”, “Fx_Data"), ("count", "2")]),
    );
    // As the question before it was added.
    assert_eq!(several.title, "Fx is not complete");
    assert_eq!(
        several.body,
        "“a.dll”, “Fx_Data” did not come with it. It needs its whole folder: download Fx again, then drop the folder or archive \
         here."
    );
    let many = params(&[
        ("name", "Fx"),
        ("file", "a.dll”, “b.dll”, “c.dll"),
        ("count", "9"),
        ("others", "6"),
    ]);
    let many = message(Code::MissingFile, &many).body;
    assert!(
        many.starts_with("“a.dll”, “b.dll”, “c.dll” and 6 more did not come with it. It needs"),
        "{many}"
    );
    let unfit = params(&[("name", "Fx"), ("file", "fmod.dll"), ("is", "x64"), ("wants", "x86")]);
    let unfit = message(Code::WrongKindOfFile, &unfit);
    assert_eq!(unfit.title, "“fmod.dll” does not fit Fx");
    assert_eq!(
        unfit.body,
        "It was made for 64-bit programs, and Fx is a 32-bit program. Look for the 32-bit version."
    );
    // The first sentence only when something was tried.
    let name = [("name", "Fx")];
    let untried = message(Code::DidNotStart, &params(&name));
    assert_eq!(untried.body, "What to try next:");
    let tried = message(Code::DidNotStart, &params(&[name[0], ("tried", "OpenCross")]));
    assert_eq!(
        tried.body,
        "OpenCross tried to fix it, which did not help, and put your settings back. What to try next:"
    );
    let fixed = message(Code::DidNotStart, &params(&[name[0], ("fix", "Safer timing")]));
    assert_eq!(
        fixed.body,
        "Safer timing did not help, and your settings are as they were. What to try next:"
    );
    let busy = message(Code::BottleBusy, &params(&[name[0], ("file", "Sky.zip")]));
    assert_eq!(
        (busy.title.as_str(), busy.body.as_str()),
        (
            "Fx is running",
            "“Sky.zip” can be added once it has stopped. Unsaved work in it will be lost."
        )
    );
}

#[test]
fn a_full_disk_never_has_what_is_needed() {
    for (bytes, needed, free) in [
        (0, "0 KB", "0 KB"),
        (1, "1 KB", "0 KB"),
        (999_000, "999 KB", "999 KB"),
        (999_001, "1 MB", "999 KB"),
        (185_761_888, "186 MB", "185 MB"),
        (999_999_999, "1 GB", "999 MB"),
        (3_150_000_000, "3.2 GB", "3.1 GB"),
        (999_950_000_000, "1 TB", "999.9 GB"),
        (2_000_000_000_000, "2 TB", "2 TB"),
    ] {
        let e = OcError::disk_full("x", Some(bytes), bytes);
        let said = [&e.params["need"], &e.params["free"]];
        assert_eq!(said, [needed, free].map(|text| text.replace(' ', "\u{a0}")).each_ref());
    }
    let e = OcError::disk_full("x", None, u64::MAX);
    assert!(e.code == Code::DiskFull && !e.params.contains_key("need") && e.params["free"].ends_with("\u{a0}TB"));
}

#[test]
fn a_program_that_ended_badly_speaks_for_itself() {
    let said = |text: &str| params(&[("name", "Game"), ("said", text)]);
    let body = |code, text: &str| message(code, &said(text)).body;
    let about_it = "Open it again. If it happens again, this may help:";
    assert_eq!(
        body(Code::Crashed, "Please install the game again"),
        format!("Its last message was: “Please install the game again.” {about_it}")
    );
    assert!(body(Code::NoWindow, "What now?").starts_with("Its last message was: “What now?” "));
    // Here the cause is known.
    assert!(!body(Code::MissingFile, "What now?").contains("What now?"));
}

#[test]
fn a_note_does_not_call_an_install_failed() {
    let name = params(&[("name", "Game")]);
    let failed = note(Code::InstallerFailed, &name);
    assert_eq!(failed.title, "Game may not be complete");
    assert_eq!(failed.actions, [Action::CopyReport, Action::ShowLog, Action::Dismiss]);
    let driver = note(Code::NeedsDriver, &name);
    assert_eq!(driver.title, message(Code::NeedsDriver, &name).title);
    assert_eq!(driver.actions, [Action::Dismiss]);
}

#[test]
fn fixes_name_the_program_and_the_component() {
    let (title, explanation) = fix_words(FixId::AddRuntime, "Game", "DirectX", "Microsoft");
    assert_eq!(title, "Add a missing Windows component");
    assert_eq!(
        explanation,
        "Game needs DirectX. OpenCross can download it from Microsoft."
    );
}

#[test]
fn a_program_that_stays_behind() {
    let words = |code, params: &[(&str, &str)]| {
        let params = params.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
        let m = stays_behind(code, &params);
        assert_eq!(m.actions, [Action::Retry, Action::CopyReport]);
        (m.title, m.body)
    };
    let body = "It could not go on with the newer part that runs Windows programs. Nothing in it was changed.";
    let title = || "Ember runs as it did before the update".to_owned();
    assert_eq!(words(Code::Internal, &[("name", "Ember")]), (title(), body.to_owned()));
    let full = words(
        Code::DiskFull,
        &[("name", "Ember"), ("need", "3 GB"), ("free", "1.2 GB")],
    );
    let reason = "It needs about 3 GB of free space, and 1.2 GB is free. Free up some space, then try again.";
    assert_eq!(full.1, format!("{body} {reason}"));
    let unread = words(Code::Internal, &[("hint", "The folder “Saves” cannot be read.")]);
    assert_eq!(unread.1, format!("{body} The folder “Saves” cannot be read."));

    let newer = message(Code::EngineMissing, &[("newer".into(), "yes".into())].into());
    assert_eq!(newer.title, "This program needs the newer Windows engine");
    assert!(newer.body.ends_with("Until then nothing in it is changed."));
}

#[test]
fn missing_values_leave_readable_words() {
    let none = BTreeMap::new();
    assert_eq!(
        message(Code::InstallerFailed, &none).title,
        "This program was not installed"
    );
    assert_eq!(message(Code::InstallerFailed, &none).body, "Nothing was changed.");
    assert_eq!(
        message(Code::HelperMissing, &none).body,
        "Open OpenCross, then try this program again."
    );
    assert_eq!(
        message(Code::EngineMissing, &none).title,
        "OpenCross needs its Windows engine"
    );
}
