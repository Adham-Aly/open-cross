//! Copying programs with what lies beside them.

use crate::common::{Watch, inspection, listing, program};
use oc_model::*;
use std::fs::{self, File};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

struct Place {
    dir: tempfile::TempDir,
}

impl Place {
    /// A home with a game in a folder, and next to it things that are none of its business.
    fn new() -> Self {
        let place = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        for (path, content) in [
            ("home/Downloads/Game/game.exe", "MZ"),
            ("home/Downloads/Game/data/level.dat", "level"),
            ("home/Downloads/Game/.DS_Store", "finder"),
            ("home/Downloads/Game/Icon\r", "finder"),
            ("home/Downloads/tool.exe", "MZ"),
            ("home/Downloads/tool.dll", "dll"),
            ("home/Downloads/parts/data1.cab", "cab"),
            ("home/Downloads/letter.txt", "private"),
        ] {
            let path = place.at(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        fs::create_dir(place.at("work")).unwrap();
        place
    }

    fn at(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    fn stage_with(&self, i: &Inspection, watch: &Watch) -> Result<PathBuf> {
        oc_archive::stage(i, &self.at("home"), &self.at("work/dest"), &watch.cancel, watch)
    }

    fn stage(&self, i: &Inspection) -> Result<PathBuf> {
        self.stage_with(i, &Watch::default())
    }

    fn staged(&self) -> Vec<String> {
        listing(&self.at("work"))
            .into_iter()
            .map(|(path, what)| format!("{}: {what}", path.display()))
            .collect()
    }
}

const GAME: [&str; 4] = [
    "dest: folder 755",
    "dest/data: folder 755",
    "dest/data/level.dat: file 644 level",
    "dest/game.exe: file 644 MZ",
];

#[test]
fn a_program_brings_its_folder() {
    let place = Place::new();
    let game = inspection(&place.at("home/Downloads/Game/game.exe"), program());
    let (folder, bytes) = oc_archive::whole_folder(&game, &place.at("home")).unwrap().unwrap();
    assert_eq!((folder.file_name().unwrap().to_str(), bytes), (Some("Game"), 7));
    let watch = Watch::default();
    assert_eq!(place.stage_with(&game, &watch).unwrap(), place.at("work/dest/game.exe"));
    assert_eq!(place.staged(), GAME);
    assert_eq!(watch.reports.lock().unwrap().last(), Some(&(Step::Copying, 7, Some(7))));
}

#[test]
fn an_alias_of_a_program_brings_the_folder_of_the_program() {
    let place = Place::new();
    symlink(
        place.at("home/Downloads/Game/game.exe"),
        place.at("home/Downloads/alias.exe"),
    )
    .unwrap();
    let game = inspection(&place.at("home/Downloads/alias.exe"), program());
    assert_eq!(place.stage(&game).unwrap(), place.at("work/dest/game.exe"));
    assert_eq!(place.staged(), GAME);
}

#[test]
fn from_a_general_place_only_the_file_and_its_companions_travel() {
    let place = Place::new();
    let mut tool = inspection(&place.at("home/Downloads/tool.exe"), program());
    symlink(
        place.at("home/Downloads/letter.txt"),
        place.at("home/Downloads/linked.dll"),
    )
    .unwrap();
    tool.companions = [
        "tool.dll",
        "parts/data1.cab",
        "tool.dll",
        "linked.dll",
        "../outside.dll",
    ]
    .map(|name| place.at("home/Downloads").join(name))
    .into();
    tool.companions.push("/etc/hosts".into());
    assert!(oc_archive::whole_folder(&tool, &place.at("home")).unwrap().is_none());
    let expected = [
        "dest: folder 755",
        "dest/parts: folder 755",
        "dest/parts/data1.cab: file 644 cab",
        "dest/tool.dll: file 644 dll",
        "dest/tool.exe: file 644 MZ",
    ];
    assert_eq!(place.stage(&tool).unwrap(), place.at("work/dest/tool.exe"));
    assert_eq!(place.staged(), expected);

    // An installer never brings its folder: that stays readable where it is.
    fs::remove_dir_all(place.at("work/dest")).unwrap();
    let kind = FileKind::Installer { family: None, pe: None };
    let installer = inspection(&place.at("home/Downloads/Game/game.exe"), kind);
    assert_eq!(place.stage(&installer).unwrap(), place.at("work/dest/game.exe"));
    assert_eq!(place.staged(), ["dest: folder 755", "dest/game.exe: file 644 MZ"]);
}

#[test]
fn a_companion_that_is_a_folder_brings_everything_in_it() {
    let place = Place::new();
    let downloads = place.at("home/Downloads");
    fs::create_dir_all(downloads.join("tool_Data/Managed")).unwrap();
    for (name, content) in [("a.bin", "a"), ("Managed/b.dll", "b"), (".DS_Store", "finder")] {
        fs::write(downloads.join("tool_Data").join(name), content).unwrap();
    }
    symlink(downloads.join("letter.txt"), downloads.join("tool_Data/link")).unwrap();
    symlink("Game", downloads.join("linked")).unwrap();
    let mut tool = inspection(&downloads.join("tool.exe"), program());
    tool.companions = [
        "tool_Data/a.bin",
        "tool_Data",
        "linked",
        "linked/game.exe",
        "tool.dll",
        "tool.exe",
    ]
    .map(|name| downloads.join(name))
    .into();
    let watch = Watch::default();
    assert_eq!(place.stage_with(&tool, &watch).unwrap(), place.at("work/dest/tool.exe"));
    let expected = [
        "dest: folder 755",
        "dest/tool.dll: file 644 dll",
        "dest/tool.exe: file 644 MZ",
        "dest/tool_Data: folder 755",
        "dest/tool_Data/Managed: folder 755",
        "dest/tool_Data/Managed/b.dll: file 644 b",
        "dest/tool_Data/a.bin: file 644 a",
    ];
    assert_eq!(place.staged(), expected);
    assert_eq!(watch.reports.lock().unwrap().last(), Some(&(Step::Copying, 7, Some(7))));
}

#[test]
fn a_missing_companion_or_program_is_an_error() {
    let place = Place::new();
    let mut tool = inspection(&place.at("home/Downloads/tool.exe"), program());
    tool.companions = vec![place.at("home/Downloads/gone.dll")];
    let error = place.stage(&tool).unwrap_err();
    assert_eq!(
        (error.code, error.params["name"].as_str()),
        (Code::NotFound, "gone.dll")
    );
    let gone = inspection(&place.at("home/Downloads/gone.exe"), program());
    assert_eq!(place.stage(&gone).unwrap_err().code, Code::NotFound);
    let folder = inspection(
        &place.at("home/Downloads/parts"),
        FileKind::Installer { family: None, pe: None },
    );
    assert!(place.stage(&folder).is_err());
    assert_eq!(place.staged(), [""; 0]);
}

#[test]
fn a_dropped_folder() {
    let place = Place::new();
    let game = inspection(&place.at("home/Downloads/Game"), FileKind::Folder);
    assert_eq!(place.stage(&game).unwrap(), place.at("work/dest"));
    assert_eq!(place.staged(), GAME);
}

#[test]
fn general_places_are_never_copied() {
    let place = Place::new();
    for folder in ["home/Downloads", "home", "."] {
        let folder = inspection(&place.at(folder), FileKind::Folder);
        assert_eq!(place.stage(&folder).unwrap_err().code, Code::FolderTooBig);
    }
    let root = inspection(Path::new("/"), FileKind::Folder);
    assert_eq!(place.stage(&root).unwrap_err().code, Code::FolderTooBig);
    assert_eq!(place.staged(), [""; 0]);
}

#[test]
fn a_folder_cannot_be_copied_into_itself() {
    let place = Place::new();
    let game = inspection(&place.at("home/Downloads/Game"), FileKind::Folder);
    let before = listing(place.dir.path());
    let watch = Watch::default();
    let dest = place.at("home/Downloads/Game/data/dest");
    let error = oc_archive::stage(&game, &place.at("home"), &dest, &watch.cancel, &watch).unwrap_err();
    assert_eq!(error.code, Code::FolderTooBig);
    assert_eq!(listing(place.dir.path()), before);
}

#[test]
fn the_size_does_not_matter_on_the_same_disk() {
    let place = Place::new();
    // Takes no space: nothing is ever written to it, and a clone shares it.
    let huge = File::create(place.at("home/Downloads/Game/huge.dat")).unwrap();
    huge.set_len(200_000_000_000).unwrap();
    let game = place.at("home/Downloads/Game");
    let folder = oc_inspect::inspect(&game).unwrap();
    let program = inspection(&game.join("game.exe"), program());
    let space =
        |i: &Inspection| oc_archive::stage_space(i, &place.at("home"), &place.at("work/not/there/yet")).unwrap();
    assert_eq!((space(&folder), space(&program)), (0, 0));
    let zip = FileKind::Zip {
        entries: 1,
        unpacked: 5,
    };
    assert_eq!(space(&inspection(&game.join("game.exe"), zip)), 5);
    // Another disk.
    let elsewhere = oc_archive::stage_space(&folder, &place.at("home"), Path::new("/dev")).unwrap();
    assert_eq!(elsewhere, folder.size);
    let elsewhere = oc_archive::stage_space(&program, &place.at("home"), Path::new("/dev")).unwrap();
    assert_eq!(elsewhere, 200_000_000_007);

    assert_eq!(place.stage(&program).unwrap(), place.at("work/dest/game.exe"));
    assert_eq!(
        fs::metadata(place.at("work/dest/huge.dat")).unwrap().len(),
        200_000_000_000
    );
}

#[test]
fn a_program_in_an_inner_folder_brings_everything() {
    let place = Place::new();
    let game = place.at("home/Downloads/Game");
    fs::create_dir_all(game.join("bin/x64")).unwrap();
    fs::rename(game.join("game.exe"), game.join("bin/x64/game.exe")).unwrap();
    let i = inspection(&game.join("bin/x64/game.exe"), program());
    assert_eq!(place.stage(&i).unwrap(), place.at("work/dest/bin/x64/game.exe"));
    assert!(place.at("work/dest/data/level.dat").exists());
}

#[test]
fn thousands_of_files() {
    let place = Place::new();
    let data = place.at("home/Downloads/Game/data");
    (0..5000).for_each(|n| fs::write(data.join(format!("{n} Größe.dat")), "x").unwrap());
    place
        .stage(&inspection(&place.at("home/Downloads/Game"), FileKind::Folder))
        .unwrap();
    assert_eq!(fs::read_dir(place.at("work/dest/data")).unwrap().count(), 5001);
}

#[test]
fn links_and_special_files_stay_behind() {
    let place = Place::new();
    let game = place.at("home/Downloads/Game");
    symlink("../letter.txt", game.join("letter.txt")).unwrap();
    symlink(place.at("home"), game.join("data/home")).unwrap();
    symlink("game.exe", game.join("again.exe")).unwrap();
    symlink("nowhere", game.join("dangling")).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(game.join("s")).unwrap();
    place.stage(&inspection(&game, FileKind::Folder)).unwrap();
    assert_eq!(place.staged(), GAME);
}

#[test]
fn copies_can_be_changed_and_deleted_whatever_the_original_was() {
    let place = Place::new();
    let game = place.at("home/Downloads/Game");
    let level = game.join("data/level.dat");
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    File::options()
        .write(true)
        .open(&level)
        .unwrap()
        .set_modified(long_ago)
        .unwrap();
    fs::set_permissions(game.join("game.exe"), fs::Permissions::from_mode(0o6755)).unwrap();
    fs::set_permissions(&level, fs::Permissions::from_mode(0o444)).unwrap();
    fs::set_permissions(game.join("data"), fs::Permissions::from_mode(0o555)).unwrap();
    let chflags = |flag: &str| {
        let done = std::process::Command::new("/usr/bin/chflags")
            .arg(flag)
            .arg(&level)
            .status()
            .unwrap();
        assert!(done.success());
    };
    let chmod = |arguments: &[&str]| {
        let done = std::process::Command::new("/bin/chmod")
            .args(arguments)
            .arg(&level)
            .status()
            .unwrap();
        assert!(done.success());
    };
    chmod(&["+a", "everyone deny delete,write"]);
    chflags("uchg");
    let staged = place.stage(&inspection(&game, FileKind::Folder));
    chflags("nouchg");
    chmod(&["-N"]);
    fs::set_permissions(game.join("data"), fs::Permissions::from_mode(0o755)).unwrap();
    let copy = staged.unwrap();
    assert_eq!(place.staged(), GAME);
    assert_eq!(
        fs::metadata(copy.join("data/level.dat")).unwrap().modified().unwrap(),
        long_ago
    );
    fs::write(copy.join("data/level.dat"), "changed").unwrap();
    assert_eq!(fs::read_to_string(&level).unwrap(), "level");
    fs::remove_dir_all(copy).unwrap();
}

#[test]
fn copies_on_the_same_disk_take_no_space() {
    let place = Place::new();
    // A gap in a file stays one in a clone. A copy that is written would fill it with zeros.
    let gap = File::create(place.at("home/Downloads/Game/gap.dat")).unwrap();
    gap.set_len(1_000_000_000).unwrap();
    place
        .stage(&inspection(&place.at("home/Downloads/Game"), FileKind::Folder))
        .unwrap();
    let copy = fs::metadata(place.at("work/dest/gap.dat")).unwrap();
    assert_eq!(copy.len(), 1_000_000_000);
    assert!(copy.blocks() * 512 < 1_000_000, "{} blocks", copy.blocks());
}

#[test]
fn cancelling_leaves_nothing() {
    let place = Place::new();
    for what in [
        inspection(&place.at("home/Downloads/Game"), FileKind::Folder),
        inspection(&place.at("home/Downloads/Game/game.exe"), program()),
        inspection(&place.at("home/Downloads/tool.exe"), program()),
    ] {
        let watch = Watch {
            cancel_at: Some(1),
            ..Watch::default()
        };
        assert_eq!(place.stage_with(&what, &watch).unwrap_err().code, Code::Cancelled);
        assert_eq!(place.staged(), [""; 0]);
    }
}
