//! Programs without an installer, in the folders that game engines and their tools make.

use super::*;
use crate::{batch_program, batch_with_arguments, whole_info};

fn silent() -> Vec<u8> {
    Pe::default().build()
}

fn importing(names: &[&str], dll: bool) -> Vec<u8> {
    Pe {
        dll,
        imports: names.iter().map(|n| n.to_string()).collect(),
        ..Pe::default()
    }
    .build()
}

type Files<'a> = &'a [(&'a str, &'a [u8])];

fn title(files: Files, program: &str) -> String {
    let dir = folder(files);
    inspect(&dir.path().join(program)).unwrap().title
}

#[test]
fn titles_that_engines_keep_in_files() {
    let program = silent();
    let engine = Pe::named("nwjs", "nwjs").build();
    let cases: [(Files, &str); 7] = [
        (
            &[("New Folder/Game_Data/app.info", b"Studio\nLost Island")],
            "Lost Island",
        ),
        // Nothing useful in it.
        (&[("Cool Game/Game_Data/app.info", b"DefaultCompany\n")], "Cool Game"),
        (
            &[(
                "mq/Game.ini",
                b"[Game]\r\nLibrary=x\r\nTitle=Old Moon\r\n[Other]\r\nTitle=No",
            )],
            "Old Moon",
        ),
        // An old character set.
        (&[("Old Moon/Game.ini", b"[Game]\r\nTitle=\x8c\x8e")], "Old Moon"),
        (
            &[
                ("mq/package.json", br#"{"window": {"title": "No"}}"#),
                (
                    "mq/www/data/System.json",
                    "\u{feff}{\"gameTitle\": \"Moon Quest\"}".as_bytes(),
                ),
            ],
            "Moon Quest",
        ),
        (
            &[(
                "mq/package.json",
                br#"{"name": "rmmz-game", "window": {"title": "Moon Quest"}}"#,
            )],
            "Moon Quest",
        ),
        (&[("Moon Quest/package.json", b"{broken")], "Moon Quest"),
    ];
    for (files, wanted) in cases {
        let place = files[0].0.split('/').next().unwrap();
        for exe in [&program, &engine] {
            let path = format!("{place}/Game.exe");
            let all = [files, &[(path.as_str(), exe)]].concat();
            assert_eq!(title(&all, &path), wanted, "{files:?}");
        }
    }
}

#[test]
fn a_batch_file_is_the_program_it_starts() {
    let console = Pe {
        machine: 0x014c,
        ..Pe::default()
    }
    .build();
    let dir = folder(&[
        (
            "Valley View 1.0/valley.bat",
            b"@echo off\ncd %~dp0/bin\nstart browser.exe -config x",
        ),
        ("Valley View 1.0/bin/Browser.exe", &console),
        ("Valley View 1.0/broken.bat", b"start gone.exe"),
        ("Valley View 1.0/readme.bat", b""),
    ]);
    let found = inspect(&dir.path().join("Valley View 1.0/valley.bat")).unwrap();
    assert_eq!(found.title, "Valley View");
    let FileKind::Program(pe) = found.kind else {
        panic!("{:?}", found.kind)
    };
    assert_eq!(pe.arch, Arch::X86);
    assert_eq!(found.companions, [dir.path().join("Valley View 1.0/bin")]);
    for none in ["broken.bat", "readme.bat"] {
        let e = inspect(&dir.path().join("Valley View 1.0").join(none)).unwrap_err();
        assert_eq!(e.code, Code::NotAWindowsFile);
    }
}

#[test]
fn a_note_of_the_shop_names_the_game() {
    let note = |name: &str, path: &str| format!(r#"{{"name": "{name}", "playTasks": [{{"path": "{path}"}}]}}"#);
    let (game, extra) = (
        note("Old Quest 2", r"DOSBOX\\DOSBox.exe"),
        note("Soundtrack", "music.mp3"),
    );
    let files: Files = &[
        ("oq/DOSBOX/dosbox.exe", &Pe::named("DOSBox", "DOSBox").build()),
        ("oq/other.exe", &silent()),
        ("oq/goggame-1.info", extra.as_bytes()),
        ("oq/goggame-2.info", game.as_bytes()),
    ];
    assert_eq!(title(files, "oq/DOSBOX/dosbox.exe"), "Old Quest 2");
    assert_eq!(title(files, "oq/other.exe"), "other");
}

#[test]
fn what_a_batch_file_adds() {
    let for_arch = |machine| {
        Pe {
            machine,
            ..Pe::default()
        }
        .build()
    };
    let dir = folder(&[
        ("a/game.exe", &for_arch(0xaa64)),
        ("b/game.exe", &for_arch(0x8664)),
        ("c/game.exe", &for_arch(0x014c)),
        ("setup.exe", &silent()),
        (
            "run.bat",
            b"start /wait setup.exe /quiet\r\npushd b\r\n\"game.exe\"\r\npopd",
        ),
        ("with.bat", b"start game.exe -config x"),
        ("set.bat", b"@SET LANG=en\ngame.exe"),
    ]);
    let game = Some(dir.path().join("b/game.exe"));
    for (batch, adds) in [("run.bat", false), ("with.bat", true), ("set.bat", true)] {
        let batch = dir.path().join(batch);
        assert_eq!(batch_program(&batch), game);
        assert_eq!(batch_with_arguments(&batch), game.clone().filter(|_| adds), "{batch:?}");
    }
    assert_eq!(batch_program(&dir.path().join("setup.exe")), None);
}

#[test]
fn what_the_engine_of_a_game_imports_counts() {
    let dir = folder(&[
        ("Game.exe", &importing(&["UnityPlayer.dll"], false)),
        ("UnityPlayer.dll", &importing(&["d3d11.dll", "inner.dll"], true)),
        ("inner.dll", &importing(&["mfc140u.dll", "unityplayer.dll"], true)),
        ("unused.dll", &importing(&["d3d9.dll"], true)),
        ("Fight.exe", &importing(&["kernel32.dll"], false)),
        (
            "Fight/Binaries/Win64/Fight-Win64-Shipping.exe",
            &importing(&["dxgi.dll", "ogg.dll"], false),
        ),
        ("Fight/Binaries/Win64/ogg.dll", &importing(&["vcomp140.dll"], true)),
        ("start.bat", b"start Game.exe"),
    ]);
    let imports = |name| {
        let mut imports = whole_info(&dir.path().join(name)).unwrap().imports;
        imports.sort();
        imports
    };
    let game = ["d3d11.dll", "inner.dll", "mfc140u.dll", "unityplayer.dll"];
    assert_eq!(imports("Game.exe"), game);
    assert_eq!(imports("start.bat"), game);
    assert_eq!(
        imports("Fight.exe"),
        ["dxgi.dll", "kernel32.dll", "ogg.dll", "vcomp140.dll"]
    );
}

#[test]
fn an_installed_old_game_is_no_disc() {
    let (program, setup) = (silent(), Pe::named("Old Game Setup", "").build());
    let autorun: &[u8] = b"[autorun]\nopen=AUTORUN.EXE";
    let kind = |more: &[(&str, &[u8])]| {
        let files = [
            &[
                ("D/AUTORUN.INF", autorun),
                ("D/AUTORUN.EXE", &program),
                ("D/SETUP.EXE", &setup),
            ],
            more,
        ]
        .concat();
        inspect(&folder(&files).path().join("D")).unwrap().kind
    };
    assert_eq!(kind(&[("D/GAME.EXE", &program)]), FileKind::Folder);
    // There is still something to install, or nothing else to start.
    for more in [("D/data1.cab", &b""[..]), ("D/_SETUP.1", b""), ("D/readme.txt", b"")] {
        let game = [("D/GAME.EXE", program.as_slice()), more];
        let files = if more.0 == "D/readme.txt" { &game[1..] } else { &game };
        assert!(matches!(kind(files), FileKind::Disc { start: Some(_) }), "{more:?}");
    }
}

#[test]
fn programs_that_steam_has_wrapped() {
    let with_section = |name: &str| {
        Pe {
            extra_section: Some(name.into()),
            ..Pe::default()
        }
        .build()
    };
    let dir = folder(&[
        ("wrapped.exe", &with_section(".bind")),
        ("free.exe", &with_section(".tls")),
    ]);
    assert!(crate::is_wrapped_by_steam(&dir.path().join("wrapped.exe")).unwrap());
    assert!(!crate::is_wrapped_by_steam(&dir.path().join("free.exe")).unwrap());
}

#[test]
fn dotnet_programs_for_any_processor_run_with_64_bits() {
    let arch = |machine: u16, dotnet_flags: u32| {
        let program = Pe {
            machine,
            dotnet: true,
            dotnet_flags,
            ..Pe::default()
        };
        let dir = folder(&[("a.exe", &program.build())]);
        pe_info(&dir.path().join("a.exe")).unwrap().arch
    };
    assert_eq!(arch(0x014c, 1), Arch::X64);
    assert_eq!(arch(0x014c, 3), Arch::X86);
    assert_eq!(arch(0x014c, 0x2_0003), Arch::X86, "prefers 32 bits");
    assert_eq!(arch(0x014c, 0), Arch::X86, "with machine code inside");
    assert_eq!(arch(0x8664, 1), Arch::X64);
}
