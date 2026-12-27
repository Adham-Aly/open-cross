//! Icons of Windows programs, and Mac icons made from them.

mod beside;
mod dib;
mod icns;
mod pe;
mod pixels;

pub use beside::program_icon;
pub use icns::icns;

use crate::input::{self, Pieces};
use image::RgbaImage;
use oc_model::{
    Result,
    bytes::{u16_at, u32_at},
};
use std::{cmp::Reverse, fs::File, path::Path};

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// Windows draws none above 256; some files carry larger ones all the same.
const LARGEST_SIDE: u32 = 1024;
/// Ordinary icons have up to 20 images.
const MOST_IMAGES: usize = 200;

/// The first icon of a program or `.ico` file as a square PNG, transparency kept.
///
/// It has `size` pixels a side, or fewer when the file has only smaller images: enlarging is left to whoever draws it.
/// `None` when the file has no icon that can be read.
pub fn icon_png(exe_or_ico: &Path, size: u32) -> Result<Option<Vec<u8>>> {
    icon_from(&input::open(exe_or_ico)?, 0, size)
}

/// The same for a file that is already open, as files inside a bottle should be so that no link is followed, and for any
/// of its icons: `index` counts from 0, or is a negative resource number, as in [`icon_location`](crate::icon_location).
pub fn icon_from(file: &File, index: i32, size: u32) -> Result<Option<Vec<u8>>> {
    let pieces = Pieces::new(file)?;
    let places = match pieces.read(0, 4).as_deref() {
        Some([b'M', b'Z', ..]) => pe::icon_places(&pieces, index),
        Some([0, 0, 1, 0]) => ico_places(&pieces),
        _ => None,
    };
    let Some(image) = best_image(&pieces, &places.unwrap_or_default(), size) else {
        return Ok(None);
    };
    pixels::encode_png(&pixels::shrink(&pixels::square(image), size)).map(Some)
}

/// Where one image of an icon lies in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    at: u64,
    len: usize,
}

fn ico_places(pieces: &Pieces<'_>) -> Option<Vec<Place>> {
    let count = usize::from(u16_at(&pieces.read(4, 2)?, 0)?).min(MOST_IMAGES);
    // One entry at a time, so that a wrong count loses nothing.
    let entries = (0..count).map_while(|i| pieces.read(6 + 16 * i as u64, 16));
    let places = entries.filter_map(|e| {
        Some(Place {
            at: u32_at(&e, 12)?.into(),
            len: u32_at(&e, 8)? as usize,
        })
    });
    Some(places.collect())
}

/// Smallest image that is large enough, else the largest; the one with more colours when sizes are equal. Sizes come
/// from the images, because lists of icons are often wrong. Damaged images give way to the next best.
fn best_image(pieces: &Pieces<'_>, places: &[Place], size: u32) -> Option<RgbaImage> {
    let measured = places.iter().filter_map(|place| {
        let head = pieces.read(place.at, place.len.min(40))?;
        let (width, height, depth) = png_header(&head).or_else(|| dib::header(&head))?;
        let side = width.max(height);
        let usable = width > 0 && height > 0 && side <= LARGEST_SIDE;
        usable.then_some((
            if side >= size { (0, side) } else { (1, u32::MAX - side) },
            Reverse(depth),
            place,
        ))
    });
    let mut images: Vec<_> = measured.collect();
    images.sort_by_key(|(side, depth, _)| (*side, *depth));
    images.iter().find_map(|(.., place)| {
        let bytes = pieces.read(place.at, place.len)?;
        let image = if bytes.starts_with(PNG_SIGNATURE) {
            pixels::decode_png(&bytes).ok()?
        } else {
            dib::decode(&bytes)?
        };
        image.pixels().any(|p| p.0[3] > 0).then_some(image)
    })
}

/// Width, height and bits per pixel. PNG images count as full colour.
fn png_header(head: &[u8]) -> Option<(u32, u32, u16)> {
    let big = |at: usize| Some(u32::from_be_bytes(*head.get(at..)?.first_chunk()?));
    if head.starts_with(PNG_SIGNATURE) {
        Some((big(16)?, big(20)?, 32))
    } else {
        None
    }
}
