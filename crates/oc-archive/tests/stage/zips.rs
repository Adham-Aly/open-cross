//! What comes out of a zip, and that a hostile one leaves nothing behind.

use crate::common::{Entry, Watch, crc32, file, inspection, listing, zip};
use oc_model::*;
use proptest::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};

struct Place {
    /// Holds the zip, a neighbour and later the destination.
    dir: tempfile::TempDir,
}

impl Place {
    fn new(zip: &[u8]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("x.zip"), zip).unwrap();
        fs::create_dir(dir.path().join("work")).unwrap();
        fs::write(dir.path().join("neighbour.txt"), "untouched").unwrap();
        fs::write(dir.path().join("work/evil.txt"), "untouched").unwrap();
        Self { dir }
    }

    fn unpack_with(&self, watch: &Watch) -> Result<PathBuf> {
        let kind = FileKind::Zip {
            entries: 0,
            unpacked: 0,
        };
        let zip = inspection(&self.dir.path().join("x.zip"), kind);
        let dest = self.dir.path().join("work/dest");
        oc_archive::stage(&zip, Path::new("/nowhere"), &dest, &watch.cancel, watch)
    }

    fn unpack(&self) -> Result<PathBuf> {
        self.unpack_with(&Watch::default())
    }
}

/// Unpacks, and returns what is in the destination.
#[track_caller]
fn accepted(entries: &[Entry]) -> Vec<String> {
    let place = Place::new(&zip(entries));
    let dest = place.unpack().unwrap();
    assert_eq!(dest, place.dir.path().join("work/dest"));
    listing(&dest)
        .into_iter()
        .map(|(path, what)| format!("{}: {what}", path.display()))
        .collect()
}

/// Checks that nothing at all has changed beside the zip.
#[track_caller]
fn refused(zip: &[u8]) -> OcError {
    let place = Place::new(zip);
    let before = listing(place.dir.path());
    let error = place.unpack().unwrap_err();
    assert_eq!(listing(place.dir.path()), before);
    error
}

#[track_caller]
fn assert_unsafe(entries: &[Entry]) {
    let name = String::from_utf8_lossy(&entries.last().unwrap().name).into_owned();
    let error = refused(&zip(entries));
    assert_eq!(error.code, Code::UnsafeArchive, "{name:?}: {error}");
}

#[test]
fn an_ordinary_zip() {
    let folder = Entry {
        mode: 0o040777,
        ..file("Game/empty/", "")
    };
    let program = Entry {
        mode: 0o106755,
        ..file("Game/game.exe", "MZ")
    };
    let entries = [
        folder,
        program,
        file("Game/data/a.txt", "a"),
        file("./Game//b.txt", "b"),
        file("./", ""),
    ];
    assert_eq!(
        accepted(&entries),
        [
            "Game: folder 755",
            "Game/b.txt: file 644 b",
            "Game/data: folder 755",
            "Game/data/a.txt: file 644 a",
            "Game/empty: folder 755",
            "Game/game.exe: file 644 MZ",
        ]
    );
}

#[test]
fn made_by_the_zip_crate_with_compression() {
    use std::io::Write;
    use zip::{CompressionMethod::*, ZipWriter, write::SimpleFileOptions};
    let text = "The same words again. ".repeat(100_000);
    let mut writer = ZipWriter::new(std::io::Cursor::new(vec![]));
    for method in [Stored, Deflated, Bzip2, Lzma, Xz] {
        let options = SimpleFileOptions::default().compression_method(method);
        // The crate reads LZMA but does not write it.
        if writer.start_file(format!("{method:?}.txt"), options).is_ok() {
            writer.write_all(text.as_bytes()).unwrap();
        }
    }
    let place = Place::new(&writer.finish().unwrap().into_inner());
    let watch = Watch::default();
    let dest = place.unpack_with(&watch).unwrap();
    let names: Vec<_> = listing(&dest).into_keys().collect();
    assert!(names.len() >= 4, "{names:?}");
    for name in &names {
        assert_eq!(fs::read_to_string(dest.join(name)).unwrap(), text, "{name:?}");
    }
    let total = (names.len() * text.len()) as u64;
    let reports = watch.reports.lock().unwrap();
    assert_eq!(reports.first(), Some(&(Step::Unpacking, 0, Some(total))));
    assert_eq!(reports.last(), Some(&(Step::Unpacking, total, Some(total))));
}

/// The whole way of a zip that is dropped on the app: recognised, unpacked, its program found.
#[test]
fn the_program_of_a_zip_is_found() {
    use oc_archive::{Choice, choose_program};
    use oc_inspect::samples;
    let with = |name: &str, content: Vec<u8>| Entry {
        data: content,
        ..file(name, "")
    };
    let program = with("Game 1.2/game.exe", samples::program());
    let crash = with("Game 1.2/CrashReporter.exe", samples::program());
    let redist = with("Game 1.2/redist/vcredist_x64.exe", samples::burn());
    for (last, expected) in [
        (with("Game 1.2/launcher.exe", samples::program()), "Game 1.2/game.exe"),
        (
            with("Game 1.2/install-game.exe", samples::nsis()),
            "Game 1.2/install-game.exe",
        ),
    ] {
        let place = Place::new(&zip(&[program.clone(), crash.clone(), redist.clone(), last]));
        let about = oc_inspect::inspect(&place.dir.path().join("x.zip")).unwrap();
        assert!(matches!(about.kind, FileKind::Zip { entries: 4, .. }));
        let dest = place.unpack().unwrap();
        assert_eq!(
            choose_program(&dest, &about.title).unwrap(),
            Choice::One(dest.join(expected))
        );
    }
}

#[test]
fn a_zip_that_only_holds_a_zip() {
    let inner = zip(&[file("Game/game.exe", "MZ")]);
    let around = |name: &str, data: Vec<u8>| Entry { data, ..file(name, "") };
    let game = ["Game: folder 755", "Game/game.exe: file 644 MZ"];
    let twice = zip(&[around("inner.zip", inner.clone())]);
    assert_eq!(
        accepted(&[around("out/game-win64.ZIP", inner.clone()), file("__MACOSX/x", "x")]),
        game
    );
    assert_eq!(accepted(&[around("two.zip", twice.clone())]), game);
    // Deeper, or with something else beside it, it stays as it is.
    let four = zip(&[around("three.zip", zip(&[around("two.zip", twice)]))]);
    assert!(accepted(&[around("four.zip", four)])[0].starts_with("two.zip: "));
    assert_eq!(accepted(&[around("data.zip", inner), file("game.exe", "MZ")]).len(), 2);

    // A fault of the inner one is a fault, and leaves nothing.
    assert_eq!(
        refused(&zip(&[around("a.zip", zip(&[file("../x", "x")]))])).code,
        Code::UnsafeArchive
    );
    assert_eq!(refused(&zip(&[file("a.zip", "no zip")])).code, Code::ArchiveUnreadable);
}

#[test]
fn backslashes_separate_folders() {
    let entries = [
        file(r"Game\", ""),
        file(r"Game\bin\a.txt", "a"),
        file("Game/bin/b.txt", "b"),
    ];
    let expected = [
        "Game: folder 755",
        "Game/bin: folder 755",
        "Game/bin/a.txt: file 644 a",
        "Game/bin/b.txt: file 644 b",
    ];
    assert_eq!(accepted(&entries), expected);
}

#[test]
fn names_that_are_not_utf8_are_code_page_437() {
    assert_eq!(accepted(&[file(b"gr\x94\xe1e.txt", "")]), ["größe.txt: file 644 "]);
    let japanese = [
        file(b"\x83Q\x81[\x83\x80\x95\\.txt", ""),
        file("größe.txt", ""),
        file("a.txt", ""),
    ];
    assert_eq!(
        accepted(&japanese),
        ["a.txt: file 644 ", "größe.txt: file 644 ", "ゲーム表.txt: file 644 "],
        "unless they are clearly in another one"
    );
    assert_eq!(
        accepted(&[file("größe.txt", "")]),
        ["größe.txt: file 644 "],
        "UTF-8 without its flag"
    );
    assert_eq!(
        accepted(&[Entry {
            flags: 0x800,
            ..file("größe.txt", "")
        }]),
        ["größe.txt: file 644 "]
    );
}

/// 255 characters, which take 765 bytes. Windows and APFS count characters.
#[test]
fn long_names_in_other_scripts() {
    let name = "漢".repeat(255);
    assert_eq!(accepted(&[file(&name, "a")]), [format!("{name}: file 644 a")]);
}

#[test]
fn data_descriptors_and_zip64() {
    let descriptor = Entry {
        descriptor: true,
        ..file("descriptor.txt", "one")
    };
    let zip64 = Entry {
        zip64: true,
        ..file("zip64.txt", "two")
    };
    assert_eq!(
        accepted(&[descriptor, zip64, file("last.txt", "three")]),
        [
            "descriptor.txt: file 644 one",
            "last.txt: file 644 three",
            "zip64.txt: file 644 two"
        ]
    );
}

#[test]
fn what_finder_adds_is_left_out() {
    let entries = [
        file("__MACOSX/Game/._a.txt", ""),
        file("Game/.DS_Store", ""),
        file("Game/Icon\r", ""),
        file("__MACOSX/Game/._Icon\r", ""),
        file("Game/a.txt", "a"),
    ];
    assert_eq!(accepted(&entries), ["Game: folder 755", "Game/a.txt: file 644 a"]);
}

#[test]
fn folders_that_differ_in_case_are_one() {
    let entries = [
        file("Data/a.txt", "a"),
        file("DATA/b.txt", "b"),
        file("data/", ""),
        file("data/c.txt", "c"),
    ];
    assert_eq!(
        accepted(&entries),
        [
            "Data: folder 755",
            "Data/a.txt: file 644 a",
            "Data/b.txt: file 644 b",
            "Data/c.txt: file 644 c"
        ]
    );
}

#[test]
fn names_that_lead_elsewhere() {
    for name in [
        "../evil.txt",
        r"..\evil.txt",
        "a/../../evil.txt",
        r"a\..\..\evil.txt",
        "a/..",
        "..",
        ".. /evil.txt",
        ".../evil.txt",
        "/tmp/evil.txt",
        r"\evil.txt",
        r"\\server\share\evil.txt",
        r"\\?\C:\evil.txt",
        r"C:\evil.txt",
        "C:evil.txt",
        "c:/evil.txt",
        "a.txt:evil",
        "a/b.txt::$DATA",
        "evil\0.txt",
        "NUL",
        "a/con.txt",
        "COM1",
        "",
    ] {
        assert_unsafe(&[file("good.txt", "good"), file(name, "evil")]);
    }
    let dest_too = "x/".repeat(490) + "evil.txt";
    assert_unsafe(&[file("good.txt", "good"), file(dest_too, "evil")]);
}

#[test]
fn a_second_name_in_the_unicode_field_is_checked_too() {
    let evil = b"../evil.txt";
    // The field counts only when it carries the checksum of the plain name.
    let mut extra = [
        &0x7075u16.to_le_bytes()[..],
        &(5 + evil.len() as u16).to_le_bytes(),
        &[1],
    ]
    .concat();
    extra.extend_from_slice(&crc32(b"good.txt").to_le_bytes());
    extra.extend_from_slice(evil);
    assert_unsafe(&[Entry {
        extra,
        ..file("good.txt", "good")
    }]);
}

#[test]
fn links_and_devices() {
    for (kind, mode) in [
        ("link", 0o120777),
        ("character", 0o020666),
        ("block", 0o060666),
        ("pipe", 0o010666),
        ("socket", 0o140666),
    ] {
        assert_unsafe(&[Entry {
            mode,
            ..file(kind, "../neighbour.txt")
        }]);
    }
    // Through a link that would be made first.
    let link = Entry {
        mode: 0o120777,
        ..file("a", "..")
    };
    assert_unsafe(&[link, file("a/evil.txt", "evil")]);

    let unix = |id: u16, body: &[u8]| [&id.to_le_bytes()[..], &(body.len() as u16).to_le_bytes(), body].concat();
    let hard = [&[0; 12][..], b"../neighbour.txt"].concat();
    assert_unsafe(&[
        file("good.txt", ""),
        Entry {
            extra: unix(0x000d, &hard),
            ..file("hard", "")
        },
    ]);
    let asi = [&[0; 14][..], b"../neighbour.txt"].concat();
    assert_unsafe(&[
        file("good.txt", ""),
        Entry {
            extra: unix(0x756e, &asi),
            ..file("asi", "")
        },
    ]);
}

#[test]
fn names_that_collide() {
    for (first, second) in [
        ("a.txt", "a.txt"),
        ("a.txt", "A.TXT"),
        ("größe.txt", "GRÖSSE.txt".replace("SS", "ß").as_str()),
        ("a.txt", "a.txt."),
        ("a.txt", "a.txt "),
        ("a.txt", "./a.txt"),
        ("d/a.txt", "D/A.txt"),
        ("a", "a/b"),
        ("a/b", "A"),
        ("a/", "a "),
        // One is written with a single character, the other with two.
        ("caf\u{e9}.txt", "cafe\u{301}.txt"),
        ("caf\u{e9}.txt", "CAFE\u{301}.txt"),
        ("caf\u{e9}", "cafe\u{301}/a.txt"),
    ] {
        assert_unsafe(&[file(first, "good"), file(second, "evil")]);
    }
}

#[test]
fn encrypted_zips_say_so() {
    let error = refused(&zip(&[
        file("a.txt", "a"),
        Entry {
            flags: 1,
            ..file("b.txt", "?????????????")
        },
    ]));
    assert_eq!(error.code, Code::ArchiveLocked, "{error}");
}

#[test]
fn damaged_zips() {
    let good = zip(&[file("a.txt", "some text"), file("b.txt", "more text")]);
    let mut wrong = good.clone();
    let at = wrong.windows(4).position(|w| w == b"more").unwrap();
    wrong[at] = b'M';
    for bytes in [
        &wrong[..],
        &good[..good.len() - 30],
        b"PK\x03\x04",
        b"",
        b"no zip at all",
    ] {
        assert_eq!(refused(bytes).code, Code::ArchiveUnreadable);
    }
    let missing = inspection(
        Path::new("/nowhere/x.zip"),
        FileKind::Zip {
            entries: 0,
            unpacked: 0,
        },
    );
    let dir = tempfile::tempdir().unwrap();
    let watch = Watch::default();
    let error = oc_archive::stage(&missing, dir.path(), &dir.path().join("x"), &watch.cancel, &watch).unwrap_err();
    assert_eq!(error.code, Code::NotFound);
}

#[test]
fn bombs() {
    // Claims 2 GB, and is refused before anything is written.
    assert_unsafe(&[Entry {
        claim: Some(2_000_000_000),
        ..file("a", "small")
    }]);
    // Many claims that only together are too much.
    let claim = Entry {
        claim: Some(u32::MAX),
        ..Entry::default()
    };
    let many: Vec<Entry> = (0..30)
        .map(|n| Entry {
            name: format!("{n}").into(),
            ..claim.clone()
        })
        .collect();
    assert_unsafe(&many);
    // Holds more than it claims.
    let liar = Entry {
        claim: Some(3),
        ..file("a", "much more than three bytes")
    };
    assert_eq!(refused(&zip(&[liar])).code, Code::ArchiveUnreadable);
}

#[test]
fn too_many_entries() {
    let mut entries = vec![Entry::default(); 200_001];
    for (n, entry) in entries.iter_mut().enumerate() {
        entry.name = format!("{n:x}").into();
    }
    assert_unsafe(&entries);
    // Folders that are not listed count too: 400 entries with 600 folders each.
    let deep: Vec<Entry> = (0..400)
        .map(|n| file(format!("{n:03}/{}f", "d/".repeat(400)), ""))
        .collect();
    let deeper: Vec<Entry> = (400..999)
        .map(|n| file(format!("{n:03}/{}f", "e/".repeat(400)), ""))
        .collect();
    assert_unsafe(&[deep, deeper].concat());
}

#[test]
fn cancelling_leaves_nothing() {
    let entries: Vec<Entry> = (0..50).map(|n| file(format!("{n}"), "x")).collect();
    let place = Place::new(&zip(&entries));
    let before = listing(place.dir.path());
    let watch = Watch {
        cancel_at: Some(1),
        ..Watch::default()
    };
    assert_eq!(place.unpack_with(&watch).unwrap_err().code, Code::Cancelled);
    assert_eq!(listing(place.dir.path()), before);
}

#[test]
fn a_destination_that_is_a_link_or_full_is_refused() {
    let place = Place::new(&zip(&[file("a.txt", "a")]));
    let dest = place.dir.path().join("work/dest");
    let other = place.dir.path().join("other");
    fs::create_dir(&other).unwrap();
    std::os::unix::fs::symlink(&other, &dest).unwrap();
    let before = listing(place.dir.path());
    assert!(place.unpack().is_err());
    assert_eq!(listing(place.dir.path()), before);

    fs::remove_file(&dest).unwrap();
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("mine.txt"), "mine").unwrap();
    let before = listing(place.dir.path());
    assert!(place.unpack().is_err());
    assert_eq!(listing(place.dir.path()), before);
}

fn hostile_name() -> impl Strategy<Value = Vec<u8>> {
    let part = prop::sample::select(vec![
        "..",
        ".",
        "/",
        "/",
        "\\",
        "\\",
        ":",
        "a",
        "A",
        "b",
        " ",
        "C:",
        "NUL",
        "\0",
        "\n",
        "é",
        "e\u{301}",
        "ß",
        "evil.txt",
        "work",
        "neighbour.txt",
        "~",
        "%2e",
        "\u{2024}",
        "\u{ff0f}",
        "?",
    ]);
    prop_oneof![
        4 => prop::collection::vec(part, 0..8).prop_map(|parts| parts.concat().into_bytes()),
        1 => prop::collection::vec(any::<u8>(), 0..12),
    ]
}

/// After any attempt: either nothing has changed, or exactly the destination is new and holds plain files.
fn check(place: &Place) -> Result<(), TestCaseError> {
    let before = listing(place.dir.path());
    let result = place.unpack();
    let mut after = listing(place.dir.path());
    if result.is_ok() {
        let dest = Path::new("work/dest");
        prop_assert!(after.get(dest).is_some_and(|what| what == "folder 755"));
        for (path, what) in after.extract_if(.., |path, _| path.starts_with(dest)) {
            prop_assert!(what.starts_with("file 644") || what == "folder 755", "{path:?}: {what}");
        }
    }
    prop_assert_eq!(after, before);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn random_names_never_reach_outside(names in prop::collection::vec(hostile_name(), 1..5)) {
        let entries: Vec<Entry> = names.iter().map(|name| file(name, "evil")).collect();
        check(&Place::new(&zip(&entries)))?;
    }

    #[test]
    fn damage_never_panics_or_reaches_outside(
        damage in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..6),
        cut in prop::option::of(any::<prop::sample::Index>()),
    ) {
        let mut bytes = zip(&[
            file("a/b.txt", "text"),
            Entry { descriptor: true, ..file("c.txt", "text") },
            Entry { zip64: true, ..file("d.txt", "text") },
        ]);
        for (at, value) in damage {
            let at = at.index(bytes.len());
            bytes[at] = value;
        }
        if let Some(cut) = cut {
            bytes.truncate(cut.index(bytes.len()));
        }
        check(&Place::new(&bytes))?;
    }
}
