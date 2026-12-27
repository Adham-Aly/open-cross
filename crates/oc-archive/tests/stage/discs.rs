//! Disc images made with `hdiutil makehybrid`.

use crate::common::{Watch, inspection, listing};
use oc_archive::{Choice, disc_start, mount, unmount};
use oc_model::*;
use std::fs::{self, File};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

struct Place {
    dir: tempfile::TempDir,
}

impl Place {
    fn new() -> Self {
        let place = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        for (path, content) in [
            (
                "disc/AUTORUN.INF",
                "[autorun]\r\nopen=\"Program Files\\Start Me.exe\" /disc\r\n",
            ),
            ("disc/Program Files/Start Me.exe", "MZ"),
            ("disc/Größe.txt", "text"),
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

    fn image(&self, name: &str, options: &[&str]) -> PathBuf {
        let image = self.at(name);
        let mut command = Command::new("/usr/bin/hdiutil");
        command
            .args(["makehybrid", "-quiet"])
            .args(options)
            .arg("-o")
            .arg(&image)
            .arg(self.at("disc"));
        assert!(command.status().unwrap().success());
        image
    }
}

fn is_mounted(at: &Path) -> bool {
    fs::metadata(at).is_ok_and(|about| about.dev() != fs::metadata(at.parent().unwrap()).unwrap().dev())
}

#[test]
fn every_kind_of_disc_starts_and_goes_away() {
    let place = Place::new();
    let at = place.at("work/disc");
    for (name, options) in [
        ("joliet.iso", &["-iso", "-joliet"][..]),
        ("udf.iso", &["-udf"]),
        ("both 'of' them.iso", &["-iso", "-joliet", "-udf"]),
        ("mac.iso", &["-iso", "-joliet", "-hfs", "-hide-hfs", "*/AUTORUN.INF"]),
    ] {
        let image = place.image(name, options);
        let disc = mount(&image, &at).unwrap();
        assert_eq!(disc.path, at);
        assert_eq!(
            disc_start(&at).unwrap(),
            Choice::One(at.join("Program Files/Start Me.exe")),
            "{name}"
        );
        assert_eq!(fs::read_to_string(at.join("Größe.txt")).unwrap(), "text", "{name}");
        assert!(File::create(at.join("new")).is_err(), "{name} is read-only");
        drop(disc);
        assert!(!at.exists(), "{name}");
        assert_eq!(listing(&place.at("work")).len(), 0, "{name}");
    }
}

#[test]
fn a_plain_iso_has_short_names_only() {
    let place = Place::new();
    fs::remove_dir_all(place.at("disc/Program Files")).unwrap();
    fs::write(place.at("disc/setup.exe"), "MZ").unwrap();
    let image = place.image("plain.iso", &["-iso"]);
    let disc = mount(&image, &place.at("work/disc")).unwrap();
    assert_eq!(
        disc_start(&disc.path).unwrap(),
        Choice::One(disc.path.join("SETUP.EXE"))
    );
}

#[test]
fn the_same_image_can_be_mounted_twice() {
    let place = Place::new();
    let image = place.image("x.iso", &["-iso", "-joliet"]);
    // Somebody else has it open already, as Finder would.
    let other = place.at("other");
    fs::create_dir(&other).unwrap();
    let mut attach = Command::new("/usr/bin/hdiutil");
    attach
        .args(["attach", "-quiet", "-readonly", "-nobrowse", "-mountpoint"])
        .arg(&other)
        .arg(&image);
    assert!(attach.status().unwrap().success());

    let first = mount(&image, &place.at("work/1"));
    let second = mount(&image, &place.at("work/2"));
    let good = first.is_ok() && second.is_ok();
    drop(first);
    let second_stays = place.at("work/2/AUTORUN.INF").exists();
    drop(second);
    let other_stays = other.join("AUTORUN.INF").exists();
    unmount(&other).unwrap();
    assert!(good && second_stays && other_stays);
    assert!(!is_mounted(&other) && other.exists());
}

#[test]
fn an_image_on_another_disk_can_be_mounted_twice_too() {
    let place = Place::new();
    let inner = place.image("inner.iso", &["-iso", "-joliet"]);
    fs::rename(inner, place.at("disc/inner.iso")).unwrap();
    let outer = place.image("outer.iso", &["-udf"]);
    let outer = mount(&outer, &place.at("work/outer")).unwrap();
    let image = outer.path.join("inner.iso");
    let first = mount(&image, &place.at("work/1"));
    let second = mount(&image, &place.at("work/2"));
    let good = first.is_ok() && second.is_ok();
    drop(first);
    let second_stays = place.at("work/2/AUTORUN.INF").exists();
    drop(second);
    drop(outer);
    assert!(good && second_stays);
    assert_eq!(listing(&place.at("work")).len(), 0);
}

#[test]
fn a_locked_image_leaves_no_locked_copy() {
    let place = Place::new();
    let image = place.image("x.iso", &["-udf"]);
    let chflags = |flag| {
        Command::new("/usr/bin/chflags")
            .arg(flag)
            .arg(&image)
            .status()
            .unwrap()
            .success()
    };
    assert!(chflags("uchg"));
    let mounted = mount(&image, &place.at("work/disc")).map(drop);
    assert!(chflags("nouchg"));
    mounted.unwrap();
    assert_eq!(listing(&place.at("work")).len(), 0);
}

#[test]
fn a_disc_left_by_a_killed_run_is_detached() {
    let place = Place::new();
    let image = place.image("x.iso", &["-udf"]);
    let at = place.at("work/disc");
    std::mem::forget(mount(&image, &at).unwrap());
    assert!(is_mounted(&at));
    unmount(&at).unwrap();
    assert!(!is_mounted(&at));
    // Nothing is there any more.
    unmount(&at).unwrap();
    unmount(&place.at("work/never")).unwrap();
}

#[test]
fn a_disc_in_use_is_taken_away_after_ten_seconds() {
    let place = Place::new();
    let image = place.image("x.iso", &["-udf"]);
    let disc = mount(&image, &place.at("work/disc")).unwrap();
    let held = File::open(disc.path.join("AUTORUN.INF")).unwrap();
    let start = Instant::now();
    drop(disc);
    assert!(start.elapsed() >= Duration::from_secs(10));
    drop(held);
    assert!(!place.at("work/disc").exists());
}

#[test]
fn a_damaged_image_leaves_no_trace() {
    let place = Place::new();
    let image = place.image("x.iso", &["-iso", "-joliet"]);
    let bytes = fs::read(&image).unwrap();
    // The descriptors are there, but nothing behind them, or nothing that makes sense.
    let cut = &bytes[..18 * 2048];
    let mut broken = bytes.clone();
    for sector in [16, 17, 18] {
        broken[sector * 2048 + 120..sector * 2048 + 1000].fill(0xff);
    }
    for (name, content) in [
        ("cut", cut),
        ("broken", &broken[..]),
        ("other", b"MZ no disc"),
        ("empty", b""),
    ] {
        let image = place.at(name);
        fs::write(&image, content).unwrap();
        let at = place.at("work/disc");
        let error = mount(&image, &at).map(drop).expect_err(name);
        assert_eq!(error.code, Code::DiscUnreadable, "{name}");
        assert_eq!(listing(&place.at("work")).len(), 0, "{name}");
    }
    assert_eq!(
        mount(&place.at("missing.iso"), &place.at("work/disc"))
            .unwrap_err()
            .code,
        Code::NotFound
    );
}

#[test]
fn only_an_empty_folder_is_covered() {
    let place = Place::new();
    let image = place.image("x.iso", &["-udf"]);
    fs::create_dir(place.at("work/full")).unwrap();
    fs::write(place.at("work/full/a.txt"), "mine").unwrap();
    std::os::unix::fs::symlink(place.at("disc"), place.at("work/link")).unwrap();
    let before = listing(&place.at("work"));
    for at in ["work/full", "work/full/a.txt", "work/link"] {
        assert!(mount(&image, &place.at(at)).is_err(), "{at}");
    }
    assert!(mount(&image, Path::new("relative")).is_err());
    assert_eq!(listing(&place.at("work")), before);

    // A folder that was there stays.
    fs::create_dir(place.at("work/empty")).unwrap();
    drop(mount(&image, &place.at("work/empty")).unwrap());
    assert!(place.at("work/empty").is_dir());
}

/// A mounted disc is another disk, so this also copies without cloning.
#[test]
fn a_program_on_a_disc_is_copied_whole() {
    let place = Place::new();
    fs::write(place.at("disc/big.dat"), vec![7; 3_000_000]).unwrap();
    let image = place.image("x.iso", &["-udf"]);
    let disc = mount(&image, &place.at("work/disc")).unwrap();
    let start = Some(disc.path.join("Program Files/Start Me.exe"));
    let watch = Watch::default();
    let about = inspection(&disc.path, FileKind::Disc { start });
    let copied = oc_archive::stage(&about, &place.at("home"), &place.at("work/dest"), &watch.cancel, &watch);
    // As a folder it is the root of a volume, and stays where it is.
    let folder = inspection(&disc.path, FileKind::Folder);
    let refused = oc_archive::stage(&folder, &place.at("home"), &place.at("work/no"), &watch.cancel, &watch);
    drop(disc);
    assert_eq!(copied.unwrap(), place.at("work/dest/Program Files/Start Me.exe"));
    assert_eq!(refused.unwrap_err().code, Code::FolderTooBig);
    // The disc spells the umlaut in another way, which the disk takes for the same name.
    let copy = place.at("work/dest");
    assert_eq!(fs::read_to_string(copy.join("Größe.txt")).unwrap(), "text");
    fs::remove_file(copy.join("Größe.txt")).unwrap();
    let mut copy = listing(&copy);
    assert_eq!(
        copy.remove(Path::new("big.dat")).as_deref(),
        Some("file 644 3000000 bytes")
    );
    let original = listing(&place.at("disc"));
    assert_eq!(copy.len(), original.len() - 2);
    for (path, what) in copy {
        assert_eq!(original.get(&path), Some(&what), "{path:?}");
    }

    let unmounted = inspection(&image, FileKind::Disc { start: None });
    assert!(
        oc_archive::stage(
            &unmounted,
            &place.at("home"),
            &place.at("work/no"),
            &watch.cancel,
            &watch
        )
        .is_err()
    );
}
