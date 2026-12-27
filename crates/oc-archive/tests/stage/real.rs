//! Archives that 7-Zip and WinRAR made, whole, in parts, locked and damaged.

use crate::common::{Watch, listing};
use oc_archive::{AskPassword, Password};
use oc_model::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

const RAR: &str = "../../third_party/rar-reader/tests/fixtures";

fn sample(name: &str) -> PathBuf {
    let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files").join(name);
    if ours.exists() {
        return ours;
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join(RAR).join(name)
}

/// Somebody who gives these answers, one after the other, and then gives up.
#[derive(Default)]
struct Person {
    answers: Mutex<Vec<&'static str>>,
    asked: Mutex<Vec<(String, bool)>>,
    /// Where nothing may be while they are asked.
    dest: PathBuf,
}

impl AskPassword for Person {
    fn password(&self, archive: &str, again: bool) -> Result<Password> {
        assert_eq!(fs::read_dir(self.dest.parent().unwrap()).unwrap().count(), 0);
        self.asked.lock().unwrap().push((archive.into(), again));
        let mut answers = self.answers.lock().unwrap();
        if answers.is_empty() {
            return Err(OcError::new(Code::Cancelled, "enough"));
        }
        Ok(Password::new(answers.remove(0).into()))
    }
}

struct Place {
    dir: tempfile::TempDir,
}

impl Place {
    /// Files by their names here, in a folder of their own.
    fn new(files: &[(&str, Vec<u8>)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("in")).unwrap();
        fs::create_dir(dir.path().join("out")).unwrap();
        for (name, data) in files {
            fs::write(dir.path().join("in").join(name), data).unwrap();
        }
        Self { dir }
    }

    /// Copies samples, which keep their file names.
    fn of(samples: &[&str]) -> Self {
        let files = samples.iter().map(|name| {
            let short = name.rsplit('/').next().unwrap();
            (short, fs::read(sample(name)).unwrap())
        });
        Self::new(&files.collect::<Vec<_>>())
    }

    fn dest(&self) -> PathBuf {
        self.dir.path().join("out/dest")
    }

    fn open(&self, given: &str, answers: &[&'static str]) -> (Result<PathBuf>, Vec<(String, bool)>) {
        let person = Person {
            answers: Mutex::new(answers.to_vec()),
            dest: self.dest(),
            ..Person::default()
        };
        let watch = Watch::default();
        let inspected = oc_inspect::inspect(&self.dir.path().join("in").join(given));
        let result = inspected.and_then(|i| {
            oc_archive::stage_locked(&i, Path::new("/nowhere"), &self.dest(), &watch.cancel, &watch, &person)
        });
        let left = fs::read_dir(self.dir.path().join("out")).unwrap().count();
        assert_eq!(left, usize::from(result.is_ok()), "{given}: {result:?}");
        (result, person.asked.into_inner().unwrap())
    }

    /// Paths and contents, or sizes when they are long.
    #[track_caller]
    fn content(&self, given: &str, answers: &[&'static str]) -> Vec<String> {
        let dest = self.open(given, answers).0.unwrap();
        let files = listing(&dest).into_iter();
        let found = files
            .map(|(path, what)| format!("{}: {what}", path.display()))
            .collect();
        fs::remove_dir_all(dest).unwrap();
        found
    }

    #[track_caller]
    fn code(&self, given: &str, answers: &[&'static str]) -> Code {
        self.open(given, answers).0.unwrap_err().code
    }
}

fn game() -> Vec<String> {
    let text = "two words ".repeat(40);
    vec![
        "Game: folder 755".into(),
        "Game/Größe 漢字: folder 755".into(),
        "Game/Größe 漢字/ß.txt: file 644 x".into(),
        format!("Game/data.txt: file 644 {text}"),
        "Game/empty: file 644 ".into(),
        "Game/game.exe: file 644 2702 bytes".into(),
        "Game/saves: folder 755".into(),
    ]
}

/// 03:04:06 on 2 January 2020 in Greenwich.
fn made() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_577_934_246)
}

#[test]
fn every_method_and_the_dates() {
    for name in ["bcj2.7z", "ppmd.7z", "lzma2.7z", "lzma.zip"] {
        let place = Place::of(&[name]);
        assert_eq!(place.content(name, &[]), game(), "{name}");
        let dest = place.open(name, &[]).0.unwrap();
        let program = fs::read(dest.join("Game/game.exe")).unwrap();
        let calls = (0..300).flat_map(|i: i32| {
            let distance = (0x4000 - 9 * i).to_le_bytes();
            [&b"\x55\x8b\xec\xe8"[..], &distance, b"\x5d"].concat()
        });
        assert_eq!(program[2..], calls.collect::<Vec<_>>(), "{name}");
        let date = fs::metadata(dest.join("Game/data.txt")).unwrap().modified().unwrap();
        assert_eq!(date, made(), "{name}");
    }
    // One of the test files of libarchive, under its BSD licence.
    let place = Place::of(&["libarchive-zstd.7z"]);
    assert_eq!(place.content("libarchive-zstd.7z", &[]).len(), 5);
}

#[test]
fn rar_of_every_version() {
    for (name, files) in [
        ("rarfile/rar202-comment-nopsw.rar", 2),
        ("rarfile/rar3-solid.rar", 2),
        ("libarchive/test_read_format_rar_multi_lzss_blocks.rar", 1),
        ("libarchive/test_read_format_rar_ppmd_lzss_conversion.rar", 1),
        ("libarchive/test_read_format_rar_filter.rar", 1),
        ("libarchive/test_read_format_rar5_solid.rar", 7),
        ("libarchive/test_read_format_rar5_win32.rar", 7),
    ] {
        let place = Place::of(&[name]);
        let given = name.rsplit('/').next().unwrap();
        let found = place.content(given, &[]);
        assert_eq!(
            found.iter().filter(|line| line.contains(": file")).count(),
            files,
            "{name}: {found:?}"
        );
    }
}

#[test]
fn a_password_is_asked_for_until_it_is_right() {
    for name in [
        "locked.7z",
        "locked-stored.7z",
        "locked-names.7z",
        "locked-aes.zip",
        "locked-old.zip",
    ] {
        let place = Place::of(&[name]);
        let (result, asked) = place.open(name, &["wrong", "", "Secret", "secret"]);
        let dest = result.unwrap();
        let expected = [false, true, true, true].map(|again| (name.to_string(), again));
        assert_eq!(asked, expected, "{name}");
        assert_eq!(listing(&dest).len(), 7, "{name}");
        fs::remove_dir_all(dest).unwrap();
        assert_eq!(place.content(name, &["secret"]), game(), "{name}");

        let (result, asked) = place.open(name, &[]);
        assert_eq!((result.unwrap_err().code, asked.len()), (Code::Cancelled, 1), "{name}");
    }
    for name in [
        "rar3-comment-hpsw.rar",
        "rar5-psw.rar",
        "rar5-psw-blake.rar",
        "rar5-hpsw.rar",
    ] {
        let place = Place::of(&[&format!("rarfile/{name}")]);
        let (result, asked) = place.open(name, &["wrong", "password"]);
        assert!(result.is_ok(), "{name}: {result:?}");
        assert_eq!(asked.iter().map(|(_, again)| *again).collect::<Vec<_>>(), [false, true]);
    }
}

#[test]
fn a_wrong_password_never_opens_anything() {
    let words: Vec<String> = (0..700).map(|i| format!("wrong {i}")).collect();
    let words: Vec<&'static str> = words.into_iter().map(|w| &*w.leak()).collect();
    // Only one byte of the old kind of zip tells, so that one of 256 wrong words seems right at first.
    let (result, asked) = Place::of(&["locked-old.zip"]).open("locked-old.zip", &words);
    assert_eq!((result.unwrap_err().code, asked.len()), (Code::Cancelled, 701));
}

#[test]
fn nobody_to_ask() {
    let name = "locked-names.7z";
    let place = Place::of(&[name]);
    let inspection = oc_inspect::inspect(&place.dir.path().join("in").join(name)).unwrap();
    let watch = Watch::default();
    let e = oc_archive::stage(&inspection, Path::new("/nowhere"), &place.dest(), &watch.cancel, &watch).unwrap_err();
    assert_eq!(e.code, Code::ArchiveLocked);
    let space = |i: &Inspection| oc_archive::stage_space(i, Path::new("/nowhere"), &place.dest()).unwrap();
    assert_eq!(space(&inspection), 719, "the size of the archive");
    let open = oc_inspect::inspect(&sample("locked.7z")).unwrap();
    assert_eq!(space(&open), 3103, "what it lists");
}

#[test]
fn the_password_shows_nowhere() {
    let mut archive = fs::read(sample("locked.7z")).unwrap();
    archive[40] ^= 1;
    let place = Place::new(&[("a.7z", archive)]);
    let (result, _) = place.open("a.7z", &["secret"]);
    let e = result.unwrap_err();
    assert!(!format!("{e:?} {e}").contains("secret"));
}

#[test]
fn an_archive_inside_takes_the_same_password() {
    let inner = fs::read(sample("locked-names.7z")).unwrap();
    let key = "secret".into();
    let aes = sevenz_rust2::encoder_options::AesEncoderOptions::new(key);
    let place = Place::new(&[("a.7z", seven(&[("game.7z", inner)], vec![aes.into(), lzma()]))]);
    let (result, asked) = place.open("a.7z", &["secret"]);
    assert_eq!(listing(&result.unwrap()).len(), 7);
    assert_eq!(asked, [("a.7z".to_string(), false)]);
}

fn lzma() -> sevenz_rust2::EncoderConfiguration {
    sevenz_rust2::EncoderMethod::LZMA2.into()
}

fn seven(files: &[(&str, Vec<u8>)], methods: Vec<sevenz_rust2::EncoderConfiguration>) -> Vec<u8> {
    let mut writer = sevenz_rust2::ArchiveWriter::new(std::io::Cursor::new(vec![])).unwrap();
    writer.set_content_methods(methods);
    for (name, data) in files {
        let entry = sevenz_rust2::ArchiveEntry::new_file(name);
        writer.push_archive_entry(entry, Some(&**data)).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// Cut through into parts, as 7-Zip does.
fn cut(name: &str, archive: &[u8], size: usize) -> Vec<(String, Vec<u8>)> {
    let parts = archive.chunks(size).enumerate();
    parts
        .map(|(i, part)| (format!("{name}.{:03}", i + 1), part.to_vec()))
        .collect()
}

#[test]
fn parts_open_from_each_of_them() {
    for (name, size) in [("lzma2.7z", 100), ("locked-names.7z", 200), ("lzma.zip", 300)] {
        let parts = cut("Game.7z", &fs::read(sample(name)).unwrap(), size);
        // The ending is only a name, and that of the first part counts.
        let place = Place::new(&parts.iter().map(|(n, d)| (&**n, d.clone())).collect::<Vec<_>>());
        assert_eq!(place.content("Game.7z.001", &["secret"]), game(), "{name}");
        assert_eq!(place.content("Game.7z.003", &["secret"]), game(), "{name}");
    }
    for set in ["rarfile/rar3-vols.part", "rarfile/rar5-vols.part"] {
        let names = [1, 2, 3].map(|n| format!("{set}{n}.rar"));
        let place = Place::of(&names.each_ref().map(|n| &**n));
        let first = place.content(names[0].rsplit('/').next().unwrap(), &[]);
        assert!(!first.is_empty());
        assert_eq!(place.content(names[2].rsplit('/').next().unwrap(), &[]), first);
    }
    let place = Place::of(&["rarfile/rar3-old.rar", "rarfile/rar3-old.r00", "rarfile/rar3-old.r01"]);
    assert_eq!(place.content("rar3-old.rar", &[]), place.content("rar3-old.r01", &[]));
}

#[test]
fn a_missing_part_is_named() {
    let missing = |files: &[(&str, Vec<u8>)], given: &str| {
        let e = Place::new(files).open(given, &[]).0.unwrap_err();
        assert_eq!(e.code, Code::ArchivePartMissing, "{given}: {e}");
        e.params["file"].clone()
    };
    for name in ["lzma2.7z", "lzma.zip"] {
        let parts = cut(name, &fs::read(sample(name)).unwrap(), 300);
        let parts: Vec<_> = parts.iter().map(|(n, d)| (&**n, d.clone())).collect();
        let last = parts.len();
        assert_eq!(missing(&parts[1..], &format!("{name}.002")), format!("{name}.001"));
        assert_eq!(
            missing(&[parts[0].clone(), parts[2].clone()], &format!("{name}.001")),
            format!("{name}.002")
        );
        assert_eq!(
            missing(&parts[..last - 1], &format!("{name}.001")),
            format!("{name}.{last:03}")
        );
    }
    let of = |name: &str| (name.to_string(), fs::read(sample(&format!("rarfile/{name}"))).unwrap());
    for (there, given, expected) in [
        (["rar3-vols.part1.rar", "rar3-vols.part2.rar"], 0, "rar3-vols.part3.rar"),
        (["rar3-vols.part2.rar", "rar3-vols.part3.rar"], 1, "rar3-vols.part1.rar"),
        (["rar5-vols.part1.rar", "rar5-vols.part3.rar"], 0, "rar5-vols.part2.rar"),
        (["rar5-vols.part1.rar", "rar5-vols.part2.rar"], 1, "rar5-vols.part3.rar"),
        (["rar3-old.rar", "rar3-old.r00"], 0, "rar3-old.r01"),
        (["rar3-old.r00", "rar3-old.r01"], 0, "rar3-old.rar"),
    ] {
        let files = there.map(of);
        let files = files.each_ref().map(|(n, d)| (&**n, d.clone()));
        assert_eq!(missing(&files, there[given]), expected);
    }
    // Renamed by a browser, so that the names of the others are not known.
    let first = of("rar5-vols.part1.rar").1;
    assert_eq!(missing(&[("Game (1)", first)], "Game (1)"), "The part after “Game (1)”");
}

#[test]
fn a_whole_archive_may_be_called_a_part() {
    let archive = fs::read(sample("rarfile/rar3-solid.rar")).unwrap();
    let other = fs::read(sample("libarchive/test_read_format_rar5_solid.rar")).unwrap();
    let alone = Place::new(&[("Tools.part2.rar", archive.clone())]).content("Tools.part2.rar", &[]);
    let place = Place::new(&[("Tools.part1.rar", other), ("Tools.part2.rar", archive)]);
    assert_eq!(place.content("Tools.part2.rar", &[]), alone);
    let given = ["Tools.part1.rar", "Tools.part2.rar"].map(|n| place.dir.path().join("in").join(n));
    assert_eq!(oc_archive::without_other_parts(given.to_vec()), given);
}

#[test]
fn parts_that_were_taken_together_count_once() {
    let place = Place::of(&["rarfile/rar5-vols.part1.rar", "rarfile/rar5-vols.part2.rar", "lzma2.7z"]);
    let at = |name: &str| place.dir.path().join("in").join(name);
    let given = vec![at("rar5-vols.part2.rar"), at("lzma2.7z"), at("rar5-vols.part1.rar")];
    let left = oc_archive::without_other_parts(given);
    assert_eq!(left, [at("rar5-vols.part2.rar"), at("lzma2.7z")]);
}

#[test]
fn an_archive_in_parts_inside_another() {
    let parts = cut("Game.7z", &fs::read(sample("lzma2.7z")).unwrap(), 200);
    let parts: Vec<_> = parts.iter().map(|(n, d)| (&**n, d.clone())).collect();
    let place = Place::new(&[
        ("all.7z", seven(&parts, vec![lzma()])),
        ("some.7z", seven(&parts[..2], vec![lzma()])),
    ]);
    assert_eq!(place.content("all.7z", &[]), game());
    let e = place.open("some.7z", &[]).0.unwrap_err();
    assert_eq!((e.code, &*e.params["file"]), (Code::ArchivePartMissing, "Game.7z.003"));
}

#[test]
fn what_cannot_be_read_says_so() {
    // Encrypted by RAR 2, which nobody has described.
    let old = Place::of(&["rarfile/rar202-comment-psw.rar"]);
    assert_eq!(
        old.code("rar202-comment-psw.rar", &["password"]),
        Code::ArchiveUnsupported
    );
    // The parts that some programs make of a zip.
    let mut split = fs::read(sample("lzma.zip")).unwrap();
    let end = split.windows(4).rposition(|w| w == b"PK\x05\x06").unwrap();
    split[end + 4..end + 8].copy_from_slice(&[1, 0, 1, 0]);
    let place = Place::new(&[("Game.zip", split)]);
    assert_eq!(place.code("Game.zip", &[]), Code::ArchiveUnsupported);
}

#[test]
fn links_are_refused_and_copies_are_made() {
    for name in [
        "test_read_format_rar5_symlink.rar",
        "test_read_format_rar_symlink_huge.rar",
    ] {
        let place = Place::of(&[&format!("libarchive/{name}")]);
        let code = place.code(name, &[]);
        assert!(
            [Code::UnsafeArchive, Code::ArchiveUnreadable].contains(&code),
            "{name}: {code:?}"
        );
    }
    let name = "test_read_format_rar5_hardlink.rar";
    let found = Place::of(&[&format!("libarchive/{name}")]).content(name, &[]);
    assert_eq!(found, ["file.txt: file 644 1234\n", "hardlink.txt: file 644 1234\n"]);
}

#[test]
fn a_damaged_one_leaves_nothing_and_ends() {
    for name in [
        "bcj2.7z",
        "ppmd.7z",
        "lzma2.7z",
        "lzma.zip",
        "rarfile/rar3-solid.rar",
        "libarchive/test_read_format_rar5_solid.rar",
    ] {
        let whole = fs::read(sample(name)).unwrap();
        let ending = name.rsplit('.').next().unwrap();
        let given = format!("a.{ending}");
        let undamaged = Place::new(&[(&given, whole.clone())]).content(&given, &[]);
        // Cut off anywhere but in the last bytes, which may only fill it up. RAR 3 marks its end, but RAR 2 did not, so that
        // nothing tells when the last file is missing with all that belongs to it.
        let between_files = |keep: &usize| name.contains("rar3") && *keep == 156;
        for keep in (12..whole.len() - 8)
            .step_by(whole.len() / 23)
            .filter(|k| !between_files(k))
        {
            let code = Place::new(&[(&given, whole[..keep].to_vec())]).code(&given, &[]);
            assert_eq!(code, Code::ArchiveUnreadable, "{name} {keep}");
        }
        for at in (8..whole.len()).step_by(whole.len() / 61) {
            let mut damaged = whole.clone();
            damaged[at] ^= 0x55;
            let place = Place::new(&[(&given, damaged)]);
            // Some bytes only fill up. Names and dates in a zip have no checksum.
            if place.open(&given, &[]).0.is_ok() && ending != "zip" {
                fs::remove_dir_all(place.dest()).unwrap();
                assert_eq!(place.content(&given, &[]), undamaged, "{name} {at}");
            }
        }
    }
}

#[test]
fn small_archives_that_claim_much_are_refused() {
    let zeros = vec![0; 1 << 20];
    let archive = seven(&[("a", zeros)], vec![lzma()]);
    let place = Place::new(&[("a.7z", archive)]);
    assert_eq!(place.content("a.7z", &[]), ["a: file 644 1048576 bytes"]);
}

#[test]
fn cancelling_leaves_nothing() {
    let noise: Vec<u8> = (0..6_000_000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let place = Place::new(&[("a.7z", seven(&[("a", noise.clone()), ("b", noise)], vec![lzma()]))]);
    let inspection = oc_inspect::inspect(&place.dir.path().join("in/a.7z")).unwrap();
    for at in [1, 2, 3] {
        let watch = Watch {
            cancel_at: Some(at),
            ..Watch::default()
        };
        let result = oc_archive::stage(&inspection, Path::new("/nowhere"), &place.dest(), &watch.cancel, &watch);
        if let Err(e) = result {
            assert_eq!(e.code, Code::Cancelled);
            assert_eq!(fs::read_dir(place.dir.path().join("out")).unwrap().count(), 0);
        } else {
            assert!(watch.reports.lock().unwrap().len() < at);
            fs::remove_dir_all(place.dest()).unwrap();
        }
    }
}
