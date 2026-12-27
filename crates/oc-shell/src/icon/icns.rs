//! Mac icons. macOS puts everything that does not have its own rounded shape onto a grey plate and shrinks it, so a
//! Windows icon gets a plate made to suit it. An icon that already fills the shape becomes the plate.

use super::pixels;
use icns::{IconFamily, IconType, Image, PixelFormat};
use image::{Rgba, Rgba32FImage, RgbaImage, imageops::FilterType};
use oc_model::{Code, OcError, Result};
use std::collections::HashSet;

/// Up to 512 pixels: Windows icons have at most 256, so more would only take space. None below 128: macOS does not
/// recognise its shape in images of 16 and 32 pixels and puts them on a grey plate once more. It scales these down well.
const TYPES: [(u32, IconType); 5] = [
    (128, IconType::RGBA32_128x128),
    (256, IconType::RGBA32_128x128_2x),
    (256, IconType::RGBA32_256x256),
    (512, IconType::RGBA32_256x256_2x),
    (512, IconType::RGBA32_512x512),
];

/// A Mac icon file made from a PNG, with the Mac icon shape and margin.
pub fn icns(png: &[u8]) -> Result<Vec<u8>> {
    let icon = pixels::decode_png(png)
        .map_err(|e| OcError::new(Code::BadData, "the icon is not a readable PNG").caused_by(e))?;
    let mut file = Vec::new();
    family(&Artwork::new(icon))
        .and_then(|family| family.write(&mut file))
        .map_err(|e| OcError::new(Code::Internal, "cannot make a Mac icon").caused_by(e))?;
    Ok(file)
}

fn family(artwork: &Artwork) -> std::io::Result<IconFamily> {
    let mut family = IconFamily::new();
    let mut last: Option<Image> = None;
    for (side, kind) in TYPES {
        let image = match last.take() {
            Some(image) if image.width() == side => image,
            _ => Image::from_data(PixelFormat::RGBA, side, side, artwork.draw(side).into_raw())?,
        };
        family.add_icon_with_type(&image, kind)?;
        last = Some(image);
    }
    Ok(family)
}

/// The plate takes 824 of 1024 pixels in Apple's grid.
const PLATE: f32 = 824.0 / 1024.0;
/// How much of the plate a picture on it takes.
const PICTURE: f32 = 0.72;

struct Artwork {
    /// Without its empty border, multiplied by alpha.
    icon: Rgba32FImage,
    /// Covers the whole plate by itself.
    fills: bool,
    /// Mostly light, so it needs a dark plate.
    light: bool,
    /// Drawn pixel by pixel with few colours, as icons once were.
    pixel_art: bool,
}

impl Artwork {
    fn new(icon: RgbaImage) -> Self {
        let icon = trimmed(&icon);
        let side = icon.width();
        let inside = |(x, y): (u32, u32)| coverage(x, y, side, 1.0) >= 1.0;
        let (mut plate, mut solid) = (0_u32, 0_u32);
        let (mut weight, mut light) = (0.0, 0.0);
        for (x, y, pixel) in icon.enumerate_pixels() {
            let [r, g, b, a] = pixel.0.map(|v| f32::from(v) / 255.0);
            if inside((x, y)) {
                plate += 1;
                solid += u32::from(a > 0.95);
            }
            weight += a;
            if r.min(g).min(b) > 0.75 {
                light += a;
            }
        }
        Self {
            icon: pixels::multiplied(&icon),
            fills: f64::from(solid) >= 0.995 * f64::from(plate) && plate > 0,
            light: light > 0.8 * weight,
            pixel_art: icon.pixels().collect::<HashSet<_>>().len() <= 64,
        }
    }

    fn draw(&self, side: u32) -> RgbaImage {
        let share = if self.fills { 1.0 } else { PICTURE };
        let pixel = |part: f32| ((side as f32 * part / 2.0).round() as u32).max(1) * 2;
        let (plate, picture) = (pixel(PLATE), pixel(PLATE * share));
        let icon = self.scaled(picture);
        let start = (side - picture) / 2;
        let result = Rgba32FImage::from_fn(side, side, |x, y| {
            let shape = coverage(x, y, side, plate as f32 / side as f32);
            let background = self.background(y as f32 / side as f32);
            let icon = match (x.checked_sub(start), y.checked_sub(start)) {
                (Some(x), Some(y)) if x < picture && y < picture => icon.get_pixel(x, y).0,
                _ => [0.0; 4],
            };
            let through = 1.0 - icon[3].clamp(0.0, 1.0);
            Rgba([0, 1, 2, 3].map(|i| (icon[i].clamp(0.0, 1.0) + background[i] * through) * shape))
        });
        pixels::straight(&result)
    }

    fn background(&self, height: f32) -> [f32; 4] {
        let (top, bottom) = if self.light { (0.36, 0.22) } else { (1.0, 0.93) };
        let grey = top + (bottom - top) * height;
        [grey, grey, grey, 1.0]
    }

    fn scaled(&self, side: u32) -> Rgba32FImage {
        let own = self.icon.width();
        if side > own && self.pixel_art {
            // Whole steps first keep the pixels crisp; a smooth filter alone would blur them.
            let steps = pixels::resize(&self.icon, own * side.div_ceil(own), FilterType::Nearest);
            return pixels::resize(&steps, side, FilterType::CatmullRom);
        }
        let filter = if side > own {
            FilterType::CatmullRom
        } else {
            FilterType::Lanczos3
        };
        pixels::resize(&self.icon, side, filter)
    }
}

/// Cuts off empty rows and columns and centres the rest on a square.
fn trimmed(icon: &RgbaImage) -> RgbaImage {
    let seen = |(_, _, pixel): &(u32, u32, &Rgba<u8>)| pixel.0[3] > 8;
    let bounds = icon.enumerate_pixels().filter(seen).fold(None, |bounds, (x, y, _)| {
        let (left, top, right, bottom) = bounds.unwrap_or((x, y, x, y));
        Some((left.min(x), top.min(y), right.max(x), bottom.max(y)))
    });
    let (left, top, right, bottom) = bounds.unwrap_or((0, 0, icon.width() - 1, icon.height() - 1));
    pixels::square(image::imageops::crop_imm(icon, left, top, right - left + 1, bottom - top + 1).to_image())
}

/// How much of a pixel lies in the plate, `share` of the image wide. Its corners start gently, as those of macOS do.
fn coverage(x: u32, y: u32, side: u32, share: f32) -> f32 {
    const STEPS: u32 = 4;
    const CORNER: f32 = 0.6;
    let half = side as f32 * share / 2.0;
    // 0 along the straight part of an edge, 1 where the corner ends.
    let bend = |pixel: u32, step: u32| {
        let at = pixel as f32 + (step as f32 + 0.5) / STEPS as f32;
        let from_centre = (at - side as f32 / 2.0).abs() / half;
        ((from_centre - (1.0 - CORNER)).max(0.0) / CORNER).powf(2.7)
    };
    let hits = (0..STEPS * STEPS)
        .filter(|i| bend(x, i % STEPS) + bend(y, i / STEPS) <= 1.0)
        .count();
    hits as f32 / (STEPS * STEPS) as f32
}
