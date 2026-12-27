//! 7-Zip, RAR and LHA archives: the same as a zip, also when they are hostile.

use crate::common::{Entry, Watch, crc32, file, inspection, listing, zip};
use oc_model::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Place {
    dir: tempfile::TempDir,
}

impl Place {
    fn new(name: &str, archive: &[u8]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(name), archive).unwrap();
        fs::write(dir.path().join("neighbour.txt"), "untouched").unwrap();
        fs::create_dir(dir.path().join("work")).unwrap();
        Self { dir }
    }

    fn inspect(&self) -> Result<Inspection> {
        let files = fs::read_dir(self.dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().path());
        let mut archives = files.filter(|path| path.is_file() && !path.ends_with("neighbour.txt"));
        oc_inspect::inspect(&archives.next().unwrap())
    }

    fn unpack_with(&self, watch: &Watch) -> Result<PathBuf> {
        let dest = self.dir.path().join("work/dest");
        oc_archive::stage(&self.inspect()?, Path::new("/nowhere"), &dest, &watch.cancel, watch)
    }
}

#[track_caller]
fn accepted(name: &str, archive: &[u8]) -> Vec<String> {
    let place = Place::new(name, archive);
    let dest = place.unpack_with(&Watch::default()).unwrap();
    let files = listing(&dest).into_iter();
    let found = files
        .map(|(path, what)| format!("{}: {what}", path.display()))
        .collect();
    assert_eq!(fs::read_dir(place.dir.path().join("work")).unwrap().count(), 1);
    found
}

#[track_caller]
fn refused(archive: &[u8]) -> Code {
    let place = Place::new("x.7z", archive);
    let before = listing(place.dir.path());
    let error = place.unpack_with(&Watch::default()).unwrap_err();
    assert_eq!(listing(place.dir.path()), before);
    error.code
}

/// macOS writes 7-Zip archives as well. It takes the entries of a zip as they are.
fn seven(entries: &[Entry]) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.zip"), zip(entries)).unwrap();
    let mut command = Command::new("/usr/bin/bsdtar");
    command.args(["-P", "--format", "7zip", "-cf", "a.7z", "@a.zip"]);
    let done = command
        .current_dir(dir.path())
        .env("LC_ALL", "en_US.UTF-8")
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    fs::read(dir.path().join("a.7z")).unwrap()
}

/// Version 4, not compressed.
fn rar4(files: &[(&str, &str)], flags: u16) -> Vec<u8> {
    let block = |kind: u8, flags: u16, body: &[u8]| {
        let size = (body.len() + 7) as u16;
        let block = [&[kind][..], &flags.to_le_bytes(), &size.to_le_bytes(), body].concat();
        [&(crc32(&block) as u16).to_le_bytes()[..], &block].concat()
    };
    let mut out = b"Rar!\x1a\x07\0".to_vec();
    out.extend(block(0x73, 0, &[0; 6]));
    for (name, data) in files {
        let size = (data.len() as u32).to_le_bytes();
        let crc = crc32(data.as_bytes()).to_le_bytes();
        let body = [
            &size[..],
            &size,
            &[2],
            &crc,
            &[0, 0, 0x21, 0x58, 20, 0x30],
            &(name.len() as u16).to_le_bytes(),
            &[0x20, 0, 0, 0],
            name.as_bytes(),
        ];
        out.extend(block(0x74, 0x8000 | flags, &body.concat()));
        out.extend(data.as_bytes());
    }
    out.extend(block(0x7b, 0x4000, &[]));
    out
}

/// Version 5, not compressed. All numbers are below 128, so each takes one byte.
fn rar5(files: &[(&str, &str)]) -> Vec<u8> {
    let block = |body: &[u8]| {
        let block = [&[body.len() as u8][..], body].concat();
        [&crc32(&block).to_le_bytes()[..], &block].concat()
    };
    let mut out = b"Rar!\x1a\x07\x01\0".to_vec();
    out.extend(block(&[1, 0, 0]));
    for (name, data) in files {
        let size = data.len() as u8;
        let crc = crc32(data.as_bytes()).to_le_bytes();
        let start = [2, 2, size, 4, size, 0x20];
        out.extend(block(
            &[&start[..], &crc, &[0, 0, name.len() as u8], name.as_bytes()].concat(),
        ));
        out.extend(data.as_bytes());
    }
    out.extend(block(&[5, 0, 0]));
    out
}

/// Not compressed.
fn lha(files: &[(&[u8], &str)]) -> Vec<u8> {
    let crc16 = |data: &[u8]| {
        data.iter().fold(0u16, |crc, byte| {
            (0..8).fold(crc ^ u16::from(*byte), |c, _| {
                if c & 1 == 1 { (c >> 1) ^ 0xa001 } else { c >> 1 }
            })
        })
    };
    let mut out = vec![];
    for (name, data) in files {
        let size = (data.len() as u32).to_le_bytes();
        let crc = crc16(data.as_bytes()).to_le_bytes();
        let start = [
            &b"-lh0-"[..],
            &size,
            &size,
            &[0, 0, 0x21, 0x58, 0x20, 0, name.len() as u8],
        ];
        let body = [&start.concat()[..], name, &crc].concat();
        out.extend([body.len() as u8, body.iter().fold(0, |sum: u8, b| sum.wrapping_add(*b))]);
        out.extend(body);
        out.extend(data.as_bytes());
    }
    out.push(0);
    out
}

#[test]
fn every_kind_comes_out_whole() {
    let game = [
        "Game: folder 755",
        "Game/data.txt: file 644 two words",
        "Game/empty: file 644 ",
        "Game/game.exe: file 644 MZ",
    ];
    let files = [
        ("Game/game.exe", "MZ"),
        ("Game/empty", ""),
        ("Game/data.txt", "two words"),
    ];
    let entries = files.map(|(name, data)| file(name, data));
    let named = files.map(|(name, data)| (name.as_bytes(), data));
    assert_eq!(accepted("a.7z", &seven(&entries)), game);
    assert_eq!(accepted("a.rar", &rar4(&files, 0)), game);
    assert_eq!(accepted("a.rar", &rar5(&files)), game);
    assert_eq!(accepted("a.lzh", &lha(&named)), game);
    // 7-Zip's own self-extractor: its program is left out.
    let mut sfx = oc_inspect::samples::Pe::named("7-Zip", "7z SFX");
    sfx.version.retain(|(key, _)| key != "OriginalFilename");
    sfx.version.push(("OriginalFilename".into(), "7z.sfx.exe".into()));
    sfx.overlay = seven(&entries);
    assert_eq!(accepted("a.exe", &sfx.build()), game);
    // The content counts, not the ending.
    assert_eq!(accepted("a.zip", &rar5(&files)), game);
}

#[test]
fn names_of_all_languages() {
    let names = ["Größe.txt", "ゲーム 漢字.exe", r"dir\sub.txt", "a ' \" -> b.txt"];
    let found = accepted("a.7z", &seven(&names.map(|name| file(name, "x"))));
    let expected = ["Größe.txt", "a ' \" -> b.txt", "dir/sub.txt", "ゲーム 漢字.exe"];
    let files: Vec<_> = found
        .iter()
        .filter_map(|line| line.strip_suffix(": file 644 x"))
        .collect();
    assert_eq!(files, expected);
    // Shift JIS, with a `\` in the second character of the file's name.
    let japanese = b"\x83Q\x81[\x83\x80\\\x95\\.txt";
    assert_eq!(
        accepted("a.lzh", &lha(&[(japanese, "x")])),
        ["ゲーム: folder 755", "ゲーム/表.txt: file 644 x"]
    );
}

#[test]
fn what_finder_leaves_does_not_shift_the_contents() {
    let entries = [
        file("a.txt", "first"),
        file("__MACOSX/._a.txt", "clutter"),
        file("sub/.DS_Store", "more"),
        file("z.txt", "last"),
    ];
    let found = accepted("a.7z", &seven(&entries));
    assert_eq!(found, ["a.txt: file 644 first", "z.txt: file 644 last"]);
}

#[test]
fn hostile_ones_leave_nothing() {
    let link = Entry {
        mode: 0o120777,
        ..file("Game/link", "/etc/hosts")
    };
    for bad in [
        seven(&[file("ok.txt", "x"), file("../evil.txt", "x")]),
        seven(&[file("/evil.txt", "x")]),
        seven(&[file("ok.txt", "x"), link]),
        seven(&[file("Game/a.txt", "x"), file("game/A.TXT", "y")]),
        rar5(&[("a/../../evil.txt", "x")]),
        rar4(&[("..\\evil.txt", "x")], 0),
        lha(&[(b"..\\evil.txt", "x")]),
        lha(&[(b"C:\\evil.txt", "x")]),
    ] {
        assert_eq!(refused(&bad), Code::UnsafeArchive);
    }
}

#[test]
fn locked_and_damaged_ones_say_so() {
    let files = [("Game/game.exe", "MZ and more"), ("Game/b", "x")];
    assert_eq!(refused(&rar4(&files, 4)), Code::ArchiveLocked);

    let whole = [
        seven(&files.map(|(name, data)| file(name, data))),
        rar4(&files, 0),
        rar5(&files),
    ];
    for archive in whole {
        for keep in [9, archive.len() / 2, archive.len() - 12, archive.len() - 9] {
            let error = refused(&archive[..keep]);
            assert_eq!(error, Code::ArchiveUnreadable, "{keep} of {}", archive.len());
        }
    }
    assert_eq!(refused(b"no archive"), Code::ArchiveUnreadable);
}

#[test]
fn archives_in_each_other() {
    let inner = rar5(&[("Game/game.exe", "MZ")]);
    let around = |name: &str, data: Vec<u8>| Entry { data, ..file(name, "") };
    let game = ["Game: folder 755", "Game/game.exe: file 644 MZ"];
    let seven = seven(&[around("game.rar", inner)]);
    assert_eq!(accepted("a.7z", &seven), game);
    assert_eq!(accepted("a.zip", &zip(&[around("all.7z", seven)])), game);
}

#[test]
fn it_can_be_cancelled_and_tells_how_far_it_is() {
    let large = Entry {
        data: vec![7; 5_000_000],
        ..file("large.bin", "")
    };
    let archive = seven(&[large, file("small.txt", "x")]);
    let place = Place::new("a.7z", &archive);
    let inspection = place.inspect().unwrap();
    let dest = place.dir.path().join("work/dest");
    let space = oc_archive::stage_space(&inspection, Path::new("/nowhere"), &dest).unwrap();
    assert_eq!(space, 5_000_001);

    let watch = Watch::default();
    watch.cancel.cancel();
    assert_eq!(place.unpack_with(&watch).unwrap_err().code, Code::Cancelled);
    let watch = Watch {
        cancel_at: Some(1),
        ..Watch::default()
    };
    assert_eq!(place.unpack_with(&watch).unwrap_err().code, Code::Cancelled);
    assert_eq!(fs::read_dir(place.dir.path().join("work")).unwrap().count(), 0);

    let watch = Watch::default();
    place.unpack_with(&watch).unwrap();
    let last = watch.reports.lock().unwrap().last().copied();
    assert_eq!(last, Some((Step::Unpacking, 5_000_001, Some(5_000_001))));
}

#[test]
fn a_file_with_a_wrong_kind_is_not_taken_for_an_archive() {
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("a.7z");
    fs::write(&text, "no archive").unwrap();
    let kind = FileKind::Zip {
        entries: 0,
        unpacked: 0,
    };
    let dest = dir.path().join("dest");
    let watch = Watch::default();
    let result = oc_archive::stage(
        &inspection(&text, kind),
        Path::new("/nowhere"),
        &dest,
        &watch.cancel,
        &watch,
    );
    assert_eq!(result.unwrap_err().code, Code::ArchiveUnreadable);
}
