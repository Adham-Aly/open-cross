mod common;

use common::*;
use oc_bottles::files;
use oc_model::*;
use std::{
    fs::{self, File},
    os::unix::fs::symlink,
    time::{Duration, Instant},
};

#[test]
fn every_value_comes_back() {
    let place = Place::new();
    let path = place.root.join("bottle.toml");
    let mut b = bottle("Größe \"x\" \\ 日本語");
    b.previous_tree = Some(7);
    b.runtimes.insert("vcrun2022".into(), 3);
    b.folders.push(SharedFolder {
        letter: 'M',
        path: "/Users/you/It's \"music\"".into(),
        writable: false,
    });
    b.programs[0].settings.env.insert("A".into(), "line\nline".into());
    b.programs.push(ProgramEntry {
        target: Target::SteamGame { app_id: 400 },
        ..program("Game")
    });
    files::write(&path, &b).unwrap();
    assert_eq!(files::read::<BottleFile>(&path).unwrap(), b);

    b.name = "short".into();
    b.programs.clear();
    files::write(&path, &b).unwrap();
    assert_eq!(files::read::<BottleFile>(&path).unwrap(), b);
    assert_eq!(
        fs::read_dir(&place.root).unwrap().count(),
        1,
        "a temporary file was left"
    );
}

#[test]
fn damaged_files_are_named() {
    let place = Place::new();
    let path = place.root.join("bottle.toml");
    let damaged = |bytes: &[u8]| {
        fs::write(&path, bytes).unwrap();
        let e = files::read::<BottleFile>(&path).unwrap_err();
        assert_eq!(
            (e.code, e.params["file"].as_str()),
            (Code::BadData, "bottle.toml"),
            "{e}"
        );
        assert!(e.detail.contains(path.to_str().unwrap()));
        e.detail
    };
    let good = toml::to_string(&bottle("x")).unwrap();
    assert!(damaged(b"schema = 1\nname = ").contains("line 2"));
    assert!(damaged(good.replace("schema = 1", "schema = 2\nnew = true").as_bytes()).contains("schema"));
    assert!(damaged(good.replace("schema = 1", "schema = 0").as_bytes()).contains("schema"));
    assert!(damaged(good.replace("live_tree = 1", "live_tree = -1").as_bytes()).contains("live_tree"));
    damaged(good.replace("schema = 1\n", "").as_bytes());
    damaged(b"");
    damaged(b"\xff\xfe\0");
    for length in 0..good.find("fast_sync").unwrap() {
        damaged(&good.as_bytes()[..length]);
    }
    assert!(damaged("x".repeat(1 << 20).as_bytes()).len() < 10_000);
    File::create(&path).unwrap().set_len(1 << 40).unwrap();
    assert!(files::read::<BottleFile>(&path).unwrap_err().detail.contains("larger"));

    fs::write(&path, good + "\n[unknown]\nx = 1\n").unwrap();
    files::read::<BottleFile>(&path).unwrap();
}

#[test]
fn only_a_regular_file_is_read() {
    let place = Place::new();
    let path = place.root.join("a.toml");
    assert_eq!(code(files::read::<BottleFile>(&path)), Code::NotFound);
    fs::write(place.root.join("real.toml"), "schema = 1").unwrap();
    symlink("real.toml", &path).unwrap();
    assert_eq!(code(files::read::<toml::Table>(&path)), Code::BadData);
    assert_eq!(code(files::read::<toml::Table>(&place.root)), Code::BadData);
}

#[test]
fn a_late_writer_does_not_bring_a_folder_back() {
    let place = Place::new();
    let gone = place.root.join("bottle/sessions/1.toml");
    assert_eq!(code(files::write_text(&gone, "x")), Code::NotFound);
    assert!(!place.root.join("bottle").exists());
    fs::create_dir(place.root.join("bottle")).unwrap();
    files::write_text(&gone, "x").unwrap();
    assert_eq!(fs::read_to_string(gone).unwrap(), "x");
}

#[test]
fn a_failed_write_changes_nothing() {
    let place = Place::new();
    let path = place.root.join("a");
    fs::create_dir(&path).unwrap();
    assert_eq!(code(files::write_text(&path, "x")), Code::Internal);
    assert_eq!(fs::read_dir(&place.root).unwrap().count(), 1);
    assert_eq!(code(files::write_text("/".as_ref(), "x")), Code::Internal);
}

/// Writers are killed at any moment while a reader looks: it always sees one whole version.
#[test]
fn a_killed_writer_never_leaves_a_mixture() {
    let version = |n: u64| {
        let mut b = bottle(&format!("version {n}"));
        b.id = BottleId::default();
        b.programs = (0..n % 300).map(|_| program(&format!("p{n}"))).collect();
        b.live_tree = u32::try_from(n % 300).unwrap();
        b
    };
    if let Some(path) = as_child() {
        let mut n = u64::from(std::process::id());
        loop {
            files::write(&path, &version(n * 7)).unwrap();
            n += 1;
        }
    }
    let place = Place::new();
    let path = place.root.join("bottle.toml");
    files::write(&path, &version(0)).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    let mut leftovers = 0;
    for round in 0..60u64 {
        let mut writer = start_child("a_killed_writer_never_leaves_a_mixture", &path);
        let first = fs::read(&path).unwrap();
        wait_for("the first write", || fs::read(&path).unwrap() != first);
        let end = Instant::now() + Duration::from_micros(round * 977 % 40_000);
        while Instant::now() < end {
            let b: BottleFile = files::read(&path).unwrap();
            assert_eq!(b.programs.len(), b.live_tree as usize);
            assert!(b.programs.iter().all(|p| b.name == format!("version {}", &p.name[1..])));
            seen.insert(b.name);
        }
        writer.kill().unwrap();
        writer.wait().unwrap();
        let b: BottleFile = files::read(&path).unwrap();
        assert_eq!(b.programs.len(), b.live_tree as usize);
        leftovers = fs::read_dir(&place.root).unwrap().count() - 1;
    }
    assert!(seen.len() > 5, "the reader saw too little: {seen:?}");
    assert!(
        leftovers > 0,
        "no writer was killed in the middle, so this proved nothing"
    );
}
