use super::super::tests::fill;
use super::*;
use oc_inspect::samples::Pe;

/// The files in their order: the best one in brackets, a word for what speaks against each, and a line before the rest.
fn own(folder: &str, title: &str, files: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().unwrap();
    let folder = fill(dir.path(), folder, files);
    let mut text = String::new();
    let mut is_likely = true;
    for p in own_programs(&folder, title).unwrap() {
        if is_likely && !p.is_likely {
            text += "| ";
        }
        is_likely = p.is_likely;
        let name = p.path.strip_prefix(&folder).unwrap().display();
        let name = if p.is_best {
            format!("[{name}]")
        } else {
            name.to_string()
        };
        let purpose = p.purpose.map(|p| format!(" {p:?}")).unwrap_or_default();
        text += &format!("{name}{purpose}, ");
    }
    text.trim_end_matches([',', ' ']).to_owned()
}

#[test]
fn likely_ones_come_first_and_none_is_missing() {
    let files = [
        ("unins000.exe", "gui icon"),
        ("Saga.exe", "gui icon"),
        ("Saga32.exe", "gui icon x86"),
        ("SagaServer.exe", "gui icon"),
        ("Launcher.exe", "gui icon"),
        ("config.exe", "gui"),
        ("Bonus.exe", "gui"),
        ("dump.exe", "console"),
        ("Sagad.exe", "gui debug"),
        ("setup.exe", "nsis"),
        ("tools/updater/get.exe", "gui"),
        ("saga.dll", "dll"),
        ("broken.exe", "junk"),
    ];
    assert_eq!(
        own("Saga", "", &files),
        "[Saga.exe], Bonus.exe, Launcher.exe Launcher, | config.exe Settings, Saga32.exe Variant, \
         SagaServer.exe Server, dump.exe Console, Sagad.exe Testing, unins000.exe Uninstaller, setup.exe Installer, \
         tools/updater/get.exe Updater, broken.exe Unusable"
    );
}

#[test]
fn the_best_guess_is_what_we_would_start() {
    // Nothing but a launcher, a program without windows, and a question.
    assert_eq!(own("x", "", &[("Launcher.exe", "gui")]), "[Launcher.exe] Launcher");
    assert_eq!(own("x", "", &[("tool.exe", "console")]), "[tool.exe] Console");
    assert_eq!(own("x", "", &[("a.exe", "gui"), ("b.exe", "gui")]), "a.exe, b.exe");
    // Nothing that one would start.
    assert_eq!(
        own("x", "", &[("CrashSender.exe", "gui")]),
        "| CrashSender.exe CrashReporter"
    );
    assert_eq!(own("x", "", &[]), "");
}

#[test]
fn a_batch_file_that_we_would_start_stands_beside_its_program() {
    let dir = tempfile::tempdir().unwrap();
    let files = [("bin/Valley.exe", "gui icon"), ("bin/browser.exe", "gui")];
    let folder = fill(dir.path(), "Valley 1.0", &files);
    std::fs::write(folder.join("valley.bat"), "start bin/browser.exe -config x").unwrap();
    let all = own_programs(&folder, "").unwrap();
    let names: Vec<_> = all.iter().map(|p| (name_of(&p.path), p.is_best)).collect();
    assert_eq!(
        names,
        [("valley.bat", true), ("Valley.exe", false), ("browser.exe", false)]
    );
}

#[test]
fn what_a_question_shows() {
    let dir = tempfile::tempdir().unwrap();
    let files = [("One.exe", "gui icon:First Part"), ("Two.exe", "gui")];
    let folder = fill(dir.path(), "x", &files);
    let paths = files.map(|(name, _)| folder.join(name));
    let shown = offered(&paths, &folder, "");
    let about: Vec<_> = shown
        .iter()
        .map(|p| (p.title.as_str(), p.has_icon, p.is_best))
        .collect();
    assert_eq!(about, [("First Part", true, true), ("Two", false, false)]);
    // Of helpers none is a good guess.
    let files = [("CrashSender.exe", "gui"), ("unins000.exe", "gui")];
    let folder = fill(dir.path(), "y", &files);
    let paths = files.map(|(name, _)| folder.join(name));
    assert!(offered(&paths, &folder, "").iter().all(|p| !p.is_best));
}

#[test]
fn why_one_is_only_a_helper() {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("SagaLauncher.exe", "gui"),
        ("Saga.exe", "gui"),
        ("SagaHelper.exe", "gui"),
    ];
    let folder = fill(dir.path(), "Saga", &files);
    let purpose = |name: &str| about_program(&folder.join(name), &folder, "Saga").unwrap().purpose;
    assert_eq!(purpose("SagaLauncher.exe"), Some(Purpose::Launcher));
    assert_eq!(purpose("SagaHelper.exe"), Some(Purpose::Helper));
    assert_eq!(purpose("Saga.exe"), None);
}

#[test]
fn the_words_of_a_framework_are_no_description() {
    let dir = tempfile::tempdir().unwrap();
    let version = |product: &str, description: &str| Pe {
        gui: true,
        version: vec![
            ("ProductName".into(), product.into()),
            ("FileDescription".into(), description.into()),
        ],
        ..Pe::default()
    };
    for (product, description, shown) in [
        ("BootstrapPackagedGame", "BootstrapPackagedGame", "Program"),
        ("RGSS3 Player", "RGSS3 Player", "Program"),
        ("Sky Run", "Sky Run", "Program"),
        ("Sky Run", "Level Editor", "Level Editor"),
    ] {
        let file = dir.path().join("Sky Run.exe");
        std::fs::write(&file, version(product, description).build()).unwrap();
        let about = about_program(&file, dir.path(), "").unwrap();
        assert_eq!((about.title.as_str(), about.description.as_str()), ("Sky Run", shown));
    }
}

fn pick(folder: &str, files: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().unwrap();
    let folder = fill(dir.path(), folder, files);
    match programs_to_pick(&folder, "").unwrap() {
        Pick::One(path) => name_of(&path).into(),
        Pick::Ask(rows) => format!("{} rows", rows.len()),
        other => format!("{other:?}"),
    }
}

#[test]
fn a_folder_asks_unless_it_holds_a_single_program() {
    assert_eq!(pick("x", &[("Game.exe", "gui"), ("readme.txt", "junk")]), "Game.exe");
    assert_eq!(pick("x", &[("setup.exe", "gui"), ("data.msi", "msi")]), "setup.exe");
    assert_eq!(pick("x", &[("bin/thing.msi", "msi")]), "thing.msi");
    assert_eq!(pick("x", &[("CrashSender.exe", "gui")]), "CrashSender.exe");
    assert_eq!(pick("x", &[("readme.txt", "junk")]), "None");
    // However clear it is to us.
    let files = [("Game.exe", "gui icon"), ("UnityCrashHandler64.exe", "gui")];
    assert_eq!(pick("Game", &files), "2 rows");
    assert_eq!(pick("x", &[("a.msi", "msi"), ("b.msi", "msi")]), "2 rows");
}

#[test]
fn every_file_is_there_with_its_place_and_what_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("Saga.exe", "gui icon"),
        ("bin/x86/Saga.exe", "gui x86"),
        ("extra/other.msi", "msi"),
        ("extra/old.exe", "old"),
        ("extra/bad.exe", "junk"),
        ("UnityCrashHandler64.exe", "gui"),
        ("unins000.exe", "gui:Setup/Uninstall"),
        ("config.exe", "gui"),
    ];
    let folder = fill(dir.path(), "Saga", &files);
    let text = "Microsoft Visual C++ 2015-2022 Redistributable (x64) - 14.40.33810";
    std::fs::write(folder.join("any.exe"), crate::components::tests::runtime(text)).unwrap();
    let Pick::Ask(rows) = programs_to_pick(&folder, "").unwrap() else {
        panic!("not asked")
    };
    let shown: Vec<_> = rows
        .iter()
        .map(|p| (name_of(&p.path), p.place.as_str(), p.description.as_str(), p.is_likely))
        .collect();
    assert_eq!(
        shown,
        [
            ("Saga.exe", "", "Program", true),
            ("config.exe", "", "Settings", false),
            ("Saga.exe", "bin/x86", "The same program for 32-bit Windows", false),
            ("UnityCrashHandler64.exe", "", "Crash reporter", false),
            ("unins000.exe", "", "Uninstaller", false),
            ("any.exe", "", "Set-up for Microsoft Visual C++ 2022 (64-bit)", false),
            ("other.msi", "extra", "Set-up for Sample", false),
            ("bad.exe", "extra", "Damaged, or not a Windows program", false),
            (
                "old.exe",
                "extra",
                "Made for DOS or an early Windows, cannot be opened",
                false
            ),
        ]
    );
}

#[test]
fn one_is_suggested_unless_it_is_a_tie() {
    // A little speaks for the first of them: too little to take it without a word.
    let files = [("One.exe", "gui icon"), ("Two.exe", "gui")];
    assert_eq!(own("x", "", &files), "[One.exe], Two.exe");
    assert_eq!(
        own("x", "", &[("One.exe", "gui"), ("Two.exe", "gui")]),
        "One.exe, Two.exe"
    );
    // Of installers the one for this processor.
    let files = [("thing-x86.msi", "msi"), ("thing-x64.msi", "msi")];
    assert_eq!(
        own("x", "", &files),
        "[thing-x64.msi] Installer, | thing-x86.msi Installer"
    );
    let files = [("one.msi", "msi"), ("two.msi", "msi")];
    assert_eq!(own("x", "", &files), "one.msi Installer, two.msi Installer");
}

/// Real folders that an installer leaves: here what its shortcuts lead to counts, and this is only the suggestion.
#[test]
fn real_programs_that_say_the_same_about_themselves() {
    let sqlite = "gui icon:DB Browser for SQLite";
    let files = [
        ("DB Browser for SQLCipher.exe", sqlite),
        ("DB Browser for SQLite.exe", sqlite),
    ];
    assert_eq!(
        own("DB Browser for SQLite", "DB Browser (SQLite)", &files),
        "[DB Browser for SQLite.exe], DB Browser for SQLCipher.exe"
    );
    let files = [
        ("7z.exe", "console:7-Zip"),
        ("7zG.exe", "gui icon:7-Zip"),
        ("7zFM.exe", "gui icon:7-Zip"),
        ("Uninstall.exe", "gui icon:7-Zip"),
    ];
    assert_eq!(
        own("7-Zip", "7-Zip File Manager", &files),
        "[7zFM.exe], 7zG.exe, | 7z.exe Console, Uninstall.exe Uninstaller"
    );
}

#[test]
fn what_microsofts_installers_are_called() {
    let called = |name: &str, arch| {
        set_up_for(&Redistributable {
            path: "a.exe".into(),
            component: String::new(),
            name: name.into(),
            arch,
            version: String::new(),
            frameworks: vec![],
            commands: vec![],
        })
    };
    assert_eq!(
        called("Visual C++ 2013", Some(Arch::X86)),
        "Set-up for Microsoft Visual C++ 2013 (32-bit)"
    );
    assert_eq!(
        called("Microsoft® DirectX® 9.0 Web setup", None),
        "Set-up for Microsoft DirectX 9.0"
    );
    assert_eq!(
        called("Microsoft .NET Framework 4.8 Setup", None),
        "Set-up for Microsoft .NET Framework 4.8"
    );
}

#[test]
fn only_a_game_is_called_one() {
    let called = |imports: &[&str], beside: &str| {
        let dir = tempfile::tempdir().unwrap();
        let program = Pe {
            gui: true,
            imports: imports.iter().map(|dll| dll.to_string()).collect(),
            ..Pe::default()
        };
        let file = dir.path().join("Sky.exe");
        std::fs::write(&file, program.build()).unwrap();
        std::fs::write(dir.path().join(beside), "x").unwrap();
        about_program(&file, dir.path(), "").unwrap().description
    };
    assert_eq!(called(&["d3d11.dll"], "data.pak"), "Game");
    assert_eq!(called(&["user32.dll"], "data.pak"), "Program");
    // MuseScore and DB Browser, and VS Code: they draw their windows with Direct3D.
    assert_eq!(called(&["Qt6Gui.dll", "d3d11.dll"], "data.pak"), "Program");
    assert_eq!(called(&["d3d11.dll"], "chrome_100_percent.pak"), "Program");
}
