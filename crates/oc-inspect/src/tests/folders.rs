//! What travels with a file, and what a folder or disc is.

use super::*;
use std::os::unix::fs::symlink;

#[test]
fn companions_of_a_lone_installer() {
    let library = Pe {
        dll: true,
        imports: vec!["second.dll".into()],
        ..Pe::default()
    }
    .build();
    let setup = Pe {
        imports: vec!["First.dll".into()],
        manifest: "Sample.MSI".into(),
        ..Pe::default()
    }
    .build();
    let msi = samples::msi("Sample", &["Files.cab", "#inside.cab"]);
    let all: [(&str, &[u8]); 14] = [
        ("setup.exe", &setup),
        ("Setup.ini", b""),
        ("setup-1.bin", b""),
        ("data1.cab", b""),
        ("data1.hdr", b""),
        ("0x0409.ini", b""),
        ("sample.msi", &msi),
        ("files.cab", b""),
        ("inside.cab", b""),
        ("first.dll", &library),
        ("second.dll", &library),
        ("other.msi", b""),
        ("setup-other.exe", b""),
        ("photo.jpg", b""),
    ];
    let dir = folder(&all);
    symlink("/etc/hosts", dir.path().join("setup-2.bin")).unwrap();
    assert_eq!(
        companions(&dir, "setup.exe"),
        [
            "0x0409.ini",
            "data1.cab",
            "data1.hdr",
            "files.cab",
            "first.dll",
            "sample.msi",
            "second.dll",
            "setup-1.bin",
            "Setup.ini"
        ]
    );
    assert_eq!(companions(&dir, "sample.msi"), ["files.cab"]);
}

#[test]
fn folders_of_a_loose_game() {
    let program = samples::program();
    let dir = folder(&[
        ("Cool Game.exe", &program),
        ("Cool Game_Data/level0", b""),
        ("GameAssembly.dll", b""),
        ("MonoBleedingEdge/x", b""),
        ("D3D12/x", b""),
        ("Other.exe", &program),
        ("Other/readme.txt", b""),
        ("Other_Data_old/x", b""),
        ("Fight.exe", &program),
        ("Fight/Content/x", b""),
        ("Engine/Binaries/x", b""),
        ("Linked.exe", &program),
        ("FightSetup.exe", &program),
        ("FightSetup_Data/x", b""),
    ]);
    symlink(dir.path().join("Other"), dir.path().join("Linked_Data")).unwrap();
    assert_eq!(
        companions(&dir, "Cool Game.exe"),
        ["Cool Game_Data", "D3D12", "GameAssembly.dll", "MonoBleedingEdge"]
    );
    assert_eq!(companions(&dir, "Fight.exe"), ["Engine", "Fight"]);
    for none in ["Other.exe", "Linked.exe", "FightSetup.exe"] {
        assert!(
            companions(&dir, none).is_empty(),
            "{none}: {:?}",
            companions(&dir, none)
        );
    }
}

#[test]
fn volumes_of_a_self_extractor() {
    let volume = Pe {
        overlay: b"Rar!\x1a\x07\x01\0".to_vec(),
        ..Pe::default()
    }
    .build();
    let dir = folder(&[
        ("Game.part1.exe", &volume),
        ("Game.part2.rar", b""),
        ("game.part10.rar", b""),
        ("Game 2.part2.rar", b""),
        ("game.partial.rar", b""),
        ("game.rar", b""),
        ("old.exe", &volume),
        ("old.r00", b""),
        ("old.part2.rar", b""),
    ]);
    assert_eq!(
        companions(&dir, "Game.part1.exe"),
        ["game.part10.rar", "Game.part2.rar"]
    );
    assert_eq!(companions(&dir, "old.exe"), ["old.r00"]);
}

#[test]
fn libraries_beside_a_self_contained_installer_stay() {
    let dir = folder(&[("a.exe", &samples::nsis()), ("kernel32.dll", &samples::program())]);
    assert_eq!(companions(&dir, "a.exe"), [""; 0]);
    let dir = folder(&[
        ("a.exe", &samples::program()),
        ("kernel32.dll", &samples::program()),
        ("a.pak", b""),
    ]);
    assert_eq!(companions(&dir, "a.exe"), ["a.pak", "kernel32.dll"]);
}

#[test]
fn folders_and_discs() {
    let program = samples::program();
    let dir = folder(&[
        ("Cool Game v1.2/game.exe", &program),
        ("Cool Game v1.2/data/a.pak", &[0; 100]),
    ]);
    let plain = inspect(&dir.path().join("Cool Game v1.2")).unwrap();
    assert_eq!((plain.kind, plain.title.as_str()), (FileKind::Folder, "Cool Game"));
    assert_eq!(plain.size, program.len() as u64 + 100);

    let setup = Pe::default().build();
    for (autorun, start) in [
        (
            "[AutoRun]\r\nopen=Bin\\My Setup.EXE /auto\r\nicon=x.ico",
            Some("bin/My Setup.exe"),
        ),
        (
            "[autorun]\nshellexecute = \".\\bin\\my setup.exe\" -x",
            Some("bin/My Setup.exe"),
        ),
        ("[autorun]\nopen=..\\..\\outside.exe", Some("setup.exe")),
        ("[other]\nopen=bin\\my setup.exe", Some("setup.exe")),
        ("[autorun]\nopen=readme.txt", Some("setup.exe")),
        ("", Some("setup.exe")),
    ] {
        let dir = folder(&[
            ("GAME_DISC/Autorun.inf", autorun.as_bytes()),
            ("GAME_DISC/bin/My Setup.exe", &setup),
            ("GAME_DISC/setup.exe", &setup),
            ("GAME_DISC/readme.txt", b""),
        ]);
        let disc = dir.path().join("GAME_DISC");
        let inspection = inspect(&disc).unwrap();
        assert_eq!(
            inspection.kind,
            FileKind::Disc {
                start: start.map(|s| disc.join(s))
            },
            "{autorun}"
        );
    }
    let dir = folder(&[
        ("D/autorun.inf", b"[autorun]\nlabel=Old Game\nopen=none.exe"),
        ("D/play.exe", &program),
        ("D/b.exe", b""),
    ]);
    let disc = inspect(&dir.path().join("D")).unwrap();
    assert_eq!((disc.kind, disc.title.as_str()), (FileKind::Folder, "Old Game"));
}

#[test]
fn start_files_as_discs_write_them() {
    let setup = Pe::default().build();
    let dir = folder(&[
        ("D/Bin Files/Start.exe", &setup),
        ("D/größe.exe", &setup),
        ("D/readme.htm", b""),
        ("outside/a.exe", &setup),
    ]);
    let disc = dir.path().join("D");
    symlink(dir.path().join("outside"), disc.join("linked")).unwrap();
    symlink(dir.path().join("outside/a.exe"), disc.join("link.exe")).unwrap();
    let start = |autorun: &[u8]| {
        fs::write(disc.join("autorun.inf"), autorun).unwrap();
        match inspect(&disc).unwrap().kind {
            FileKind::Disc { start } => start.map(|s| s.strip_prefix(&disc).unwrap().to_str().unwrap().to_string()),
            other => panic!("{other:?}"),
        }
    };
    for text in [
        "[autorun]\nopen=D:\\Bin Files\\Start.exe",
        "[autorun]\nopen=\"D:\\Bin Files\\Start.exe\" /x",
        "[autorun]\nopen=.\\bin files\\start",
        "[autorun]\nopen=.\\bin files\\start /quiet",
        "[autorun]\nopen=readme.htm\nshellexecute=\\Bin Files\\Start.exe",
        "\u{feff}[autorun]\nopen=Bin Files\\Start.exe",
    ] {
        assert_eq!(start(text.as_bytes()).as_deref(), Some("Bin Files/Start.exe"), "{text}");
    }
    assert_eq!(start(b"[autorun]\nopen=gr\xf6\xdfe.exe").as_deref(), Some("größe.exe"));
    for refused in ["..\\outside\\a.exe", "linked\\a.exe", "link.exe", "D:", "", "\"", "é:x"] {
        // The root's only program is the fallback.
        assert_eq!(
            start(format!("[autorun]\nopen={refused}").as_bytes()).as_deref(),
            Some("größe.exe"),
            "{refused}"
        );
    }
}
