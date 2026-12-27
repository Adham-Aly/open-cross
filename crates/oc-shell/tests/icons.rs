//! Icons in files made by `data/source/icons.py` and a real linker, and Mac icons made from them.

use icns::{IconFamily, IconType};
use image::{Rgba, RgbaImage};
use oc_model::Code;
use oc_shell::{icns, icon_from, icon_png, program_icon};
use proptest::prelude::*;
use std::{
    fs::{self, File},
    io::{Seek, Write},
    path::{Path, PathBuf},
};

const FILES: [&str; 3] = ["depths.ico", "icons.exe", "icons32.exe"];
const CLEAR: Rgba<u8> = Rgba([0; 4]);

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
}

/// The colour of pixels nobody sees does not count.
fn decoded(png: &[u8]) -> RgbaImage {
    let mut image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .unwrap()
        .into_rgba8();
    image.pixels_mut().filter(|p| p.0[3] == 0).for_each(|p| *p = CLEAR);
    image
}

fn encoded(image: &RgbaImage) -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    png.into_inner()
}

/// The picture `icons.py` draws at each size.
fn drawn(side: u32) -> RgbaImage {
    let alpha = if side == 40 { 128 } else { 255 };
    RgbaImage::from_fn(side, side, |x, y| {
        let (right, low) = (x >= side / 2, y >= side / 2);
        let [r, g, b] = match (side, right, low) {
            (16, false, _) => [0; 3],
            (16, true, _) | (_, true, true) => [255; 3],
            (_, false, false) => [255, 0, 0],
            (_, true, false) => [0, 255, 0],
            (_, false, true) => [0, 0, 255],
        };
        if x + y < side / 4 {
            CLEAR
        } else {
            Rgba([r, g, b, alpha])
        }
    })
}

#[test]
fn a_program_without_an_icon_takes_one_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let place = |name: &str| dir.path().join("Tiny Farm").join(name);
    fs::create_dir_all(place("bin/x64")).unwrap();
    // Neither has an icon.
    for name in ["TinyFarm.exe", "farm.bat", "bin/x64/TinyFarm.exe"] {
        fs::write(place(name), "MZ").unwrap();
    }
    let icon_of = |name: &str| {
        let png = program_icon(&place(name), 256).unwrap()?;
        Some(decoded(&png).width())
    };
    let ico = |side: u32| {
        let png = encoded(&drawn(side));
        let head = [
            &[0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0][..],
            &(png.len() as u32).to_le_bytes(),
            &[22, 0, 0, 0],
        ];
        [head.concat(), png].concat()
    };
    fs::write(dir.path().join("outside.ico"), ico(99)).unwrap();
    std::os::unix::fs::symlink(dir.path().join("outside.ico"), place("TinyFarm.ico")).unwrap();
    fs::write(place("uninstall.ico"), ico(98)).unwrap();
    assert_eq!(icon_of("TinyFarm.exe"), None);
    // Each is better than the one before.
    fs::write(place("abc.ico"), ico(20)).unwrap();
    assert_eq!(icon_of("TinyFarm.exe"), Some(20));
    fs::copy(data("icons.exe"), place("TinyFarmLauncher.exe")).unwrap();
    let sister = icon_of("TinyFarm.exe").unwrap();
    assert!(sister != 20, "{sister}");
    fs::write(place("icon.ico"), ico(24)).unwrap();
    assert_eq!(icon_of("TinyFarm.exe"), Some(24));
    assert_eq!(icon_of("bin/x64/TinyFarm.exe"), Some(24));
    assert_eq!(icon_of("farm.bat"), Some(24));
    fs::remove_file(place("TinyFarm.ico")).unwrap();
    fs::write(place("tinyfarm.ICO"), ico(28)).unwrap();
    assert_eq!(icon_of("TinyFarm.exe"), Some(28));
    // Its own comes first.
    fs::copy(data("icons.exe"), place("TinyFarm.exe")).unwrap();
    assert_eq!(icon_of("TinyFarm.exe"), Some(sister));
    assert!(program_icon(&place("gone.exe"), 256).is_err());
}

#[test]
fn a_section_may_have_more_in_the_file_than_in_memory() {
    // As games made with Godot have it: the section before the resources holds all data of the game.
    let mut file = fs::read(data("icons.exe")).unwrap();
    let at = |file: &[u8], at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    let pe = at(&file, 0x3c);
    let count = usize::from(file[pe + 6]);
    let sections = pe + 24 + usize::from(u16::from_le_bytes([file[pe + 20], file[pe + 21]]));
    let resources = (0..count)
        .position(|n| file[sections + 40 * n..].starts_with(b".rsrc"))
        .unwrap();
    assert!(resources > 0);
    let before = sections + 40 * (resources - 1);
    file[before + 8..before + 12].copy_from_slice(&8u32.to_le_bytes());
    file[before + 16..before + 20].copy_from_slice(&0x0100_0000u32.to_le_bytes());
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("game.exe"), file).unwrap();
    assert_eq!(
        icon_png(&dir.path().join("game.exe"), 64).unwrap(),
        icon_png(&data("icons.exe"), 64).unwrap()
    );
}

#[test]
fn every_way_to_store_pixels() {
    for name in FILES {
        for side in [16, 20, 24, 28, 32, 40, 44, 64] {
            let png = icon_png(&data(name), side).unwrap().unwrap();
            let (image, expected) = (decoded(&png), drawn(side));
            assert_eq!(image.dimensions(), expected.dimensions(), "{name}");
            for (x, y, pixel) in image.enumerate_pixels() {
                assert_eq!(pixel, expected.get_pixel(x, y), "{name} {side}: {x}, {y}");
            }
        }
        // There is nothing larger to offer.
        assert!(
            decoded(&icon_png(&data(name), 256).unwrap().unwrap()) == drawn(64),
            "{name}"
        );
    }
}

#[test]
fn icons_by_number() {
    for name in ["icons.exe", "icons32.exe"] {
        let file = File::open(data(name)).unwrap();
        let first = |index, side| {
            icon_from(&file, index, side)
                .unwrap()
                .map(|png| *decoded(&png).get_pixel(9, 9))
        };
        let (red, blue) = (Some(Rgba([255, 0, 0, 255])), Some(Rgba([0, 0, 255, 255])));
        assert_eq!([0, 1, 2].map(|i| first(i, 32)), [red, blue, None], "{name}");
        assert_eq!([-7, -8, i32::MIN].map(|i| first(i, 32)), [blue, None, None], "{name}");
    }
}

#[test]
fn smaller_sizes_keep_transparency_and_edges() {
    let small = decoded(&icon_png(&data("depths.ico"), 10).unwrap().unwrap());
    assert_eq!(small.dimensions(), (10, 10));
    assert_eq!(*small.get_pixel(0, 0), CLEAR);
    assert!(small.get_pixel(9, 9).0.iter().all(|v| *v > 240));

    // A white disc on see-through black stays white up to its edge.
    let disc = RgbaImage::from_fn(200, 200, |x, y| {
        let inside = x.abs_diff(100).pow(2) + y.abs_diff(100).pow(2) < 90 * 90;
        Rgba(if inside { [255; 4] } else { [0; 4] })
    });
    let folder = tempfile::tempdir().unwrap();
    let ico = folder.path().join("disc.ico");
    let png = encoded(&disc);
    let mut bytes = vec![0, 0, 1, 0, 1, 0, 200, 200, 0, 0, 1, 0, 32, 0];
    bytes.extend((png.len() as u32).to_le_bytes());
    bytes.extend(22_u32.to_le_bytes());
    fs::write(&ico, [bytes, png].concat()).unwrap();
    let small = decoded(&icon_png(&ico, 48).unwrap().unwrap());
    assert!(small.pixels().any(|p| (1..255).contains(&p.0[3])));
    assert!(
        small
            .pixels()
            .filter(|p| p.0[3] > 0)
            .all(|p| p.0[..3].iter().all(|v| *v > 250))
    );
}

#[test]
fn files_without_icons() {
    for name in ["lnk/full.lnk", "tree/user.reg"] {
        assert_eq!(icon_png(&data(name), 256).unwrap(), None);
    }
    assert_eq!(icon_png(&data("missing.exe"), 256).unwrap_err().code, Code::NotFound);
    assert_eq!(icon_png(&data("tree"), 256).unwrap_err().code, Code::BadData);
}

/// Whatever is left of the icon has to be one of its images.
fn check_every_prefix(name: &str) {
    let bytes = fs::read(data(name)).unwrap();
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&bytes).unwrap();
    // Every length up to where the tables end, then every seventh.
    for len in (0..bytes.len() as u64).rev().filter(|len| *len < 2048 || len % 7 == 0) {
        file.set_len(len).unwrap();
        if let Some(png) = icon_from(&file, 0, 16).unwrap() {
            let side = decoded(&png).width();
            assert!([16, 20, 24, 28, 32, 40, 44, 64].contains(&side), "{name} {len}: {side}");
        }
    }
    assert_eq!(icon_from(&file, 0, 16).unwrap(), None);
}

#[test]
fn every_truncated_icon_file() {
    check_every_prefix("depths.ico");
}

#[test]
fn every_truncated_program() {
    check_every_prefix("icons.exe");
}

proptest! {
    #[test]
    fn any_damage(
        name in proptest::sample::select(&FILES[..]),
        // Tables lie in the first 1024 bytes of both kinds of files, and at the start of the resources.
        changes in proptest::collection::vec((any::<proptest::sample::Index>(), 0..3_usize, any::<u8>()), 1..12),
        index in prop_oneof![Just(0), Just(1), Just(-7), any::<i32>()],
        size in 0..600_u32,
    ) {
        let mut bytes = fs::read(data(name)).unwrap();
        let resources = bytes.windows(4).position(|w| w == b"\x03\0\0\0").unwrap_or(0);
        for (at, place, value) in changes {
            let at = match place {
                0 => at.index(1024),
                1 => (resources + at.index(2048)).min(bytes.len() - 1),
                _ => at.index(bytes.len()),
            };
            bytes[at] = value;
        }
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&bytes).unwrap();
        file.rewind().unwrap();
        if let Some(png) = icon_from(&file, index, size).unwrap() {
            let image = decoded(&png);
            prop_assert!(image.width() == image.height() && image.width() <= size.max(1));
        }
    }
}

fn mac_icon(image: &RgbaImage) -> IconFamily {
    IconFamily::read(&icns(&encoded(image)).unwrap()[..]).unwrap()
}

fn picture(family: &IconFamily, kind: IconType) -> RgbaImage {
    let image = family
        .get_icon_with_type(kind)
        .unwrap()
        .convert_to(icns::PixelFormat::RGBA);
    RgbaImage::from_raw(image.width(), image.height(), image.into_data().into_vec()).unwrap()
}

#[test]
fn mac_icons_have_shape_and_margin() {
    let blue = Rgba([0, 0, 255, 255]);
    let own_shape = RgbaImage::from_fn(48, 48, |x, y| if x > y { blue } else { CLEAR });
    let family = mac_icon(&own_shape);
    // macOS puts smaller ones on a plate of its own.
    let smallest = family.available_icons().iter().map(|kind| kind.pixel_width()).min();
    assert_eq!((family.available_icons().len(), smallest), (5, Some(128)));
    for kind in family.available_icons() {
        let image = picture(&family, kind);
        let side = image.width();
        assert_eq!(image.get_pixel(0, 0).0[3], 0, "{kind:?}");
        assert_eq!(image.get_pixel(side / 2, 0).0[3], 0, "{kind:?}");
        // The plate shows where the icon is empty, and the icon on top of it.
        let plate = image.get_pixel(side * 3 / 10, side * 7 / 10).0;
        assert!(
            plate[3] == 255 && plate[..3].iter().all(|v| *v > 200),
            "{kind:?} {plate:?}"
        );
        assert_eq!(*image.get_pixel(side * 7 / 10, side * 3 / 10), blue, "{kind:?}");
    }
}

#[test]
fn plates_suit_the_icon() {
    let at = |image: &RgbaImage, x, y| *picture(&mac_icon(image), IconType::RGBA32_256x256).get_pixel(x, y);
    // An icon that fills its square becomes the plate, to its very edge.
    let green = Rgba([0, 200, 0, 255]);
    assert_eq!(at(&RgbaImage::from_pixel(256, 256, green), 128, 28), green);
    // A white one needs a dark plate.
    let white = RgbaImage::from_fn(64, 64, |x, _| if x < 20 { Rgba([255; 4]) } else { CLEAR });
    assert!(at(&white, 128, 30).0[0] < 100);
    // Nothing at all still gives a plate.
    assert_eq!(at(&RgbaImage::new(1, 1), 128, 128).0[3], 255);
}

#[test]
fn only_a_picture_becomes_a_mac_icon() {
    assert_eq!(icns(b"no picture").unwrap_err().code, Code::BadData);
}
