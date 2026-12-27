//! What a single file is.

use super::*;

#[test]
fn every_family_is_recognised() {
    use InstallerFamily::*;
    assert_eq!(family("a.exe", &samples::nsis()), Some(Nsis));
    assert_eq!(family("a.exe", &samples::inno()), Some(Inno));
    assert_eq!(family("a.exe", &samples::burn()), Some(Burn));
    assert_eq!(family("a.exe", &samples::installshield()), Some(InstallShield));
    assert_eq!(family("a.exe", &samples::seven_zip()), Some(SevenZip));
    let msi = check("a.msi", &samples::msi("Sample 1.2 (x64)", &["#inside.cab"])).unwrap();
    assert_eq!(
        msi.kind,
        FileKind::Installer {
            family: Some(Msi),
            pe: None
        }
    );
    assert_eq!(msi.title, "Sample");
}

#[test]
fn old_inno_setup_without_its_resource() {
    let mut old = samples::program();
    let place = 0x400u32;
    old[0x30..0x3c].copy_from_slice(&[*b"Inno", place.to_le_bytes(), (!place).to_le_bytes()].concat());
    assert_eq!(family("a.exe", &old), Some(InstallerFamily::Inno));
    old[0x38] ^= 1;
    assert!(is_program("a.exe", &old));
}

/// A wrong family would be started with switches that it does not know, and without a window to say so.
#[test]
fn installers_inside_other_installers_are_not_taken_for_the_whole() {
    let inner = [&[0; 100][..], &samples::nsis(), &samples::inno()].concat();
    let bundle = Pe {
        overlay: inner,
        ..Pe::named("Sample", "Sample Setup")
    };
    assert_eq!(family("a.exe", &bundle.build()), None);
}

#[test]
fn self_extractors() {
    let rar = |settings: &str| [b"Rar!\x1a\x07\x01\0\x12\0CMT;comment\r\n", settings.as_bytes()].concat();
    let seven = |settings: &str| {
        let settings = format!(";!@Install@!UTF-8!\n{settings}\n;!@InstallEnd@!");
        [settings.as_bytes(), b"7z\xbc\xaf\x27\x1c\0\x04"].concat()
    };
    let with = |overlay: Vec<u8>| {
        Pe {
            overlay,
            ..Pe::named("Sample", "Sample")
        }
        .build()
    };
    let seven_zip = Some(InstallerFamily::SevenZip);
    for (name, data, expected) in [
        ("plain rar", with(rar("")), None),
        ("rar", with(rar("Path=sample\r\nSetup=bin\\setup.exe /x\r\n")), None),
        ("plain 7z", with(b"7z\xbc\xaf\x27\x1c\0\x04".to_vec()), seven_zip),
        ("7z", with(seven("RunProgram=\"install.cmd\"")), seven_zip),
        ("7z msi", with(seven("RunProgram=\"msiexec /i sample.msi\"")), seven_zip),
        ("cabinet", samples::iexpress("msiexec /i vcredist.msi"), None),
        ("cabinet only", samples::iexpress("<None>"), None),
        ("other", Pe::named("Sample", "Self-Extracting Cabinet").build(), None),
        ("winrar", Pe::named("", "WinRAR self-extracting archive").build(), None),
    ] {
        assert_eq!(family("sample.exe", &data), expected, "{name}");
    }
    for (name, data) in [
        ("rar", with(rar("Setup=sample.exe\r\nSilent=1\r\n"))),
        ("7z", with(seven("RunProgram=\"bin/sample.exe\""))),
        ("cabinet", samples::iexpress("sample.exe")),
    ] {
        assert!(is_program("sample.exe", &data), "a portable program in {name}");
        assert!(!is_program("SampleSetup.exe", &data), "{name}");
    }
}

/// 7-Zip's own self-extractor only asks for a folder. There is nothing to install.
#[test]
fn a_self_extractor_that_only_unpacks_is_an_archive() {
    let kind = |name: &str, original: &str, overlay: &[u8]| {
        let mut pe = Pe {
            overlay: overlay.to_vec(),
            ..Pe::named("7-Zip", "7z SFX")
        };
        pe.version.retain(|(key, _)| key != "OriginalFilename");
        pe.version.push(("OriginalFilename".into(), original.into()));
        let dir = tempdir().unwrap();
        let path = dir.path().join(name);
        fs::write(&path, pe.build()).unwrap();
        let start = crate::archive_start(&path).unwrap();
        let i = inspect(&path).unwrap();
        (matches!(i.kind, FileKind::Zip { .. }), start > 0, i.title)
    };
    let data = b"7z\xbc\xaf\x27\x1c\0\x04";
    let settings = [
        b";!@Install@!UTF-8!\nRunProgram=\"setup.exe\"\n;!@InstallEnd@!".as_slice(),
        data,
    ]
    .concat();
    assert_eq!(
        kind("Some Tool.7z.exe", "7z.sfx.exe", data),
        (true, true, "Some Tool".into())
    );
    assert_eq!(
        kind("Some Tool.exe", "7zCon.sfx.exe", data),
        (true, true, "Some Tool".into())
    );
    for (original, overlay) in [
        ("7zipInstall.exe", data.as_slice()),
        ("7z.sfx.exe", &settings),
        ("7z.sfx.exe", b"something else"),
    ] {
        let (is_archive, has_start, _) = kind("Some Tool.exe", original, overlay);
        assert!(!is_archive && !has_start, "{original}");
    }
}

#[test]
fn markers_inside_the_program_itself_mean_nothing() {
    let text = "Inno Setup Setup Data 7z\u{bc} NullsoftInst".to_string();
    let program = Pe {
        manifest: text,
        ..Pe::named("Unpacker", "Unpacker")
    }
    .build();
    assert!(is_program("unpacker.exe", &program));
}

#[test]
fn nsis_uninstallers_and_starters_are_programs() {
    for flags in [1u32, 2] {
        // Electron's portable programs carry an archive of 7-Zip.
        let overlay = [
            &flags.to_le_bytes(),
            b"\xef\xbe\xad\xdeNullsoftInst 7z\xbc\xaf\x27\x1c".as_slice(),
        ]
        .concat();
        let program = Pe {
            overlay,
            ..Pe::named("Sample Portable", "Sample Portable")
        }
        .build();
        assert!(is_program("sample.exe", &program), "{flags}");
    }
}

#[test]
fn a_signature_is_not_searched() {
    let mut program = Pe {
        overlay: b"7z\xbc\xaf\x27\x1c certificates".to_vec(),
        ..Pe::default()
    }
    .build();
    let start = (program.len() - 19) as u32;
    let directory = 0x40 + 24 + 112 + 4 * 8;
    program[directory..directory + 8].copy_from_slice(&[start.to_le_bytes(), 19u32.to_le_bytes()].concat());
    assert!(is_program("a.exe", &program));
}

#[test]
fn installers_by_name_have_no_family() {
    let program = Pe::default().build();
    for name in ["setup.exe", "Foo-Installer.exe", "FooSetup.exe", "foo_update_2.exe"] {
        assert_eq!(family(name, &program), None, "{name}");
    }
    for name in ["Setupper.exe", "uninstall.exe", "foo.exe"] {
        assert!(is_program(name, &program), "{name}");
    }
    assert_eq!(family("foo.exe", &Pe::named("Foo", "Foo Setup").build()), None);
    let mut renamed = Pe::named("Foo", "Foo");
    renamed.version.retain(|(name, _)| name != "OriginalFilename");
    renamed.version.push(("OriginalFilename".into(), "setup.exe".into()));
    assert_eq!(family("foo.exe", &renamed.build()), None);
    // Inno Setup's own, and one that kept its installer's description.
    for (name, description) in [("unins000.exe", "Setup/Uninstall"), ("uninstall.exe", "Foo Setup")] {
        assert!(is_program(name, &Pe::named("Foo", description).build()), "{name}");
    }
}

#[test]
fn details_of_a_program() {
    let asks = "<requestedExecutionLevel level=\"requireAdministrator\"/>";
    let pe = Pe {
        machine: 0x014c,
        gui: false,
        dll: true,
        dotnet: true,
        imports: vec!["KERNEL32.dll".into(), "D3D9".into(), "kernel32.DLL".into()],
        delayed_imports: vec!["XInput1_4.dll".into()],
        manifest: asks.into(),
        ..Pe::named("Größe™", "A library")
    };
    let dir = folder(&[("a.dll", &pe.build())]);
    let info = pe_info(&dir.path().join("a.dll")).unwrap();
    assert_eq!(
        (info.arch, info.gui, info.is_dll, info.dotnet, info.wants_admin),
        (Arch::X86, false, true, true, true)
    );
    assert_eq!(info.imports, ["kernel32.dll", "d3d9.dll", "xinput1_4.dll"]);
    assert_eq!(info.version.product, "Größe™");
    assert_eq!(info.version.description, "A library");
    assert_eq!(info.version.company, "Sample Company");
    assert_eq!(info.version.original_filename, "sample.exe");
    assert_eq!(info.version.version, "1.2.3");
    for (machine, arch) in [(0x8664, Arch::X64), (0xaa64, Arch::Arm64)] {
        let inspection = check(
            "a.exe",
            &Pe {
                machine,
                ..Pe::default()
            }
            .build(),
        )
        .unwrap();
        let FileKind::Program(info) = inspection.kind else {
            panic!("{:?}", inspection.kind)
        };
        assert_eq!(
            (info.arch, info.gui, info.dotnet, info.wants_admin),
            (arch, true, false, false)
        );
    }
}

#[test]
fn zip_is_counted_not_unpacked() {
    let mut zip = samples::zip(&[("a.exe", &[0; 100]), ("b/c.dll", &[0; 28])]);
    let inspection = check("Cool_Game-1.2-win64.zip", &zip).unwrap();
    assert_eq!(
        inspection.kind,
        FileKind::Zip {
            entries: 2,
            unpacked: 128
        }
    );
    assert_eq!(
        (inspection.title.as_str(), inspection.size),
        ("Cool Game", zip.len() as u64)
    );
    // A comment that looks like the end record itself.
    let end = zip.len() - 2;
    zip[end] = 30;
    zip.extend(b"PK\x05\x06 not the real end record");
    zip.truncate(end + 2 + 30);
    zip.resize(end + 2 + 30, b' ');
    assert_eq!(
        check("a.zip", &zip).unwrap().kind,
        FileKind::Zip {
            entries: 2,
            unpacked: 128
        }
    );
}

#[test]
fn large_zip_records() {
    // One file of 5 GB by its own words, and the end records of a large archive.
    let mut zip = b"PK\x03\x04".to_vec();
    zip.resize(100, 0);
    let mut entry = b"PK\x01\x02".to_vec();
    entry.resize(24, 0);
    entry.extend([0xff; 4]);
    entry.extend([5, 0, 12, 0]);
    entry.resize(46, 0);
    entry.extend(b"a.exe\x01\0\x08\0");
    entry.extend((5u64 << 30).to_le_bytes());
    zip.extend(&entry);
    let record = zip.len() as u64;
    zip.extend(b"PK\x06\x06");
    zip.resize(zip.len() + 36, 0);
    zip.extend((entry.len() as u64).to_le_bytes());
    zip.extend(100u64.to_le_bytes());
    zip.extend(b"PK\x06\x07\0\0\0\0");
    zip.extend(record.to_le_bytes());
    zip.extend([0; 4]);
    zip.extend(b"PK\x05\x06\0\0\0\0\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\0\0");
    assert_eq!(
        check("a.zip", &zip).unwrap().kind,
        FileKind::Zip {
            entries: 1,
            unpacked: 5 << 30
        }
    );
}

#[test]
fn disc_images() {
    let image = check("Cool Game.iso", &samples::iso("COOL_DISC")).unwrap();
    assert_eq!(
        (image.kind, image.title.as_str()),
        (FileKind::Disc { start: None }, "Cool Game")
    );
    assert_eq!(
        check("setup.iso", &samples::iso("COOL_DISC")).unwrap().title,
        "COOL DISC"
    );
}

#[test]
fn parts_of_an_archive_count_as_the_archive() {
    let dir = folder(&[
        ("My Game.7z.001", b"7z\xbc\xaf\x27\x1c\0\x04"),
        // What is in the other parts can look like anything.
        ("My Game.7z.002", b"MZ and more"),
        ("Other.zip.001", b"PK\x03\x04 cut off"),
        ("Old.rar", b"Rar!\x1a\x07\0"),
        ("Old.r00", b"Rar!\x1a\x07\0 more"),
        ("New.part1.rar", b"Rar!\x1a\x07\x01\0"),
    ]);
    for (name, title, size) in [
        ("My Game.7z.001", "My Game", 19),
        ("My Game.7z.002", "My Game", 19),
        ("Other.zip.001", "Other", 12),
        ("Old.rar", "Old", 19),
        ("Old.r00", "Old", 19),
        ("New.part1.rar", "New", 8),
    ] {
        let found = inspect(&dir.path().join(name)).unwrap();
        let kind = FileKind::Zip {
            entries: 0,
            unpacked: size,
        };
        assert_eq!(
            (found.kind, found.title.as_str(), found.size),
            (kind, title, size),
            "{name}"
        );
    }
    assert_eq!(code("Game.001", b"any"), Code::NotAWindowsFile);
}
