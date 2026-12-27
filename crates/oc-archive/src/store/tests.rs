use super::*;
use oc_inspect::samples::{self, Pe};
use std::fs;

fn library(company: &str) -> Vec<u8> {
    Pe {
        dll: true,
        version: vec![("CompanyName".into(), company.into())],
        ..Pe::default()
    }
    .build()
}

/// What a folder with these files is, and what a zip of it and the program in it are.
fn stores(files: &[(&str, &[u8])]) -> Option<Store> {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("Game");
    let program = samples::program();
    let all = [files, &[("Game.exe", &program[..])]].concat();
    for (name, data) in &all {
        fs::create_dir_all(game.join(name).parent().unwrap()).unwrap();
        fs::write(game.join(name), data).unwrap();
    }
    let store = |path: &Path| store_of(&oc_inspect::inspect(path).unwrap(), dir.path());
    let found = store(&game);
    assert_eq!(store(&game.join("Game.exe")), found);
    assert_eq!(store_beside(&game.join("Game.exe")), found);
    found
}

const NO_NUMBER: Option<Store> = Some(Store::Steam { app: None });

#[test]
fn valves_own_library_or_number_shows_steam() {
    let valve = library("Valve Corporation");
    assert_eq!(stores(&[("steam_api64.dll", &valve)]), NO_NUMBER);
    assert_eq!(
        stores(&[("Game_Data/Plugins/x86_64/Steam_API64.dll", &valve)]),
        NO_NUMBER
    );
    let number = [("steam_appid.txt", &b"1234560\r\n"[..])];
    assert_eq!(stores(&number), Some(Store::Steam { app: Some(1234560) }));
    // The number of Valve's example says nothing about the game.
    assert_eq!(stores(&[("steam_appid.txt", b"480")]), NO_NUMBER);
    // Somebody else's library, and no number.
    assert_eq!(stores(&[("steam_api.dll", &library("Somebody"))]), None);
    assert_eq!(stores(&[("steam_appid.txt", b"none"), ("steam.dll", &valve)]), None);
    assert_eq!(stores(&[]), None);
}

#[test]
fn other_shops() {
    let valve = library("Valve Corporation");
    assert_eq!(stores(&[(".egstore/x.manifest", b"")]), Some(Store::Epic));
    assert_eq!(stores(&[("goggame-1.info", b"{}"), ("steam_api64.dll", &valve)]), None);
}

#[test]
fn in_a_zip_and_in_a_general_place() {
    let dir = tempfile::tempdir().unwrap();
    let valve = library("Valve Corporation");
    let program = Pe {
        imports: vec!["steam_api64.dll".into()],
        ..Pe::default()
    }
    .build();
    for (files, wanted) in [
        (
            vec![("G/steam_api64.dll", &valve[..]), ("G/g.exe", &program)],
            NO_NUMBER,
        ),
        (
            vec![("G/steam_appid.txt", b"77"), ("G/g.exe", &program)],
            Some(Store::Steam { app: Some(77) }),
        ),
        (vec![("G/steam_api64.dll", &program[..])], None),
    ] {
        let zip = dir.path().join("g.zip");
        fs::write(&zip, zipped(&files)).unwrap();
        assert_eq!(store_of(&oc_inspect::inspect(&zip).unwrap(), dir.path()), wanted);
    }

    let downloads = dir.path().join("Downloads");
    fs::create_dir(&downloads).unwrap();
    fs::write(downloads.join("g.exe"), &program).unwrap();
    fs::write(downloads.join("other.exe"), samples::program()).unwrap();
    fs::write(downloads.join("steam_api64.dll"), &valve).unwrap();
    let store = |name: &str| store_of(&oc_inspect::inspect(&downloads.join(name)).unwrap(), dir.path());
    assert_eq!((store("g.exe"), store("other.exe")), (NO_NUMBER, None));
}

fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
