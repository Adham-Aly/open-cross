//! Work on pixels. Scaling happens on colours multiplied by their alpha, or edges would take on the colour of pixels
//! nobody sees.

use super::LARGEST_SIDE;
use image::{
    ImageEncoder, ImageResult, Limits, Rgba, Rgba32FImage, RgbaImage,
    codecs::png::{PngDecoder, PngEncoder},
    imageops::{self, FilterType},
};
use oc_model::{Code, OcError, Result};
use std::io::Cursor;

pub fn decode_png(bytes: &[u8]) -> ImageResult<RgbaImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(LARGEST_SIDE);
    limits.max_image_height = Some(LARGEST_SIDE);
    limits.max_alloc = Some(64 << 20);
    let decoder = PngDecoder::with_limits(Cursor::new(bytes), limits)?;
    Ok(image::DynamicImage::from_decoder(decoder)?.into_rgba8())
}

pub fn encode_png(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(image, image.width(), image.height(), image::ExtendedColorType::Rgba8)
        .map_err(|e| OcError::new(Code::Internal, "cannot write an icon").caused_by(e))?;
    Ok(png)
}

/// Centres the image on a transparent square.
pub fn square(image: RgbaImage) -> RgbaImage {
    let (width, height) = image.dimensions();
    if width == height {
        return image;
    }
    let side = width.max(height);
    let mut canvas = RgbaImage::new(side, side);
    imageops::replace(
        &mut canvas,
        &image,
        ((side - width) / 2).into(),
        ((side - height) / 2).into(),
    );
    canvas
}

/// Makes a square image smaller, never larger.
pub fn shrink(image: &RgbaImage, side: u32) -> RgbaImage {
    if image.width() <= side {
        image.clone()
    } else {
        straight(&resize(&multiplied(image), side.max(1), FilterType::Lanczos3))
    }
}

pub fn resize(image: &Rgba32FImage, side: u32, filter: FilterType) -> Rgba32FImage {
    imageops::resize(image, side, side, filter)
}

pub fn multiplied(image: &RgbaImage) -> Rgba32FImage {
    Rgba32FImage::from_fn(image.width(), image.height(), |x, y| {
        let [r, g, b, a] = image.get_pixel(x, y).0.map(|v| f32::from(v) / 255.0);
        Rgba([r * a, g * a, b * a, a])
    })
}

pub fn straight(image: &Rgba32FImage) -> RgbaImage {
    RgbaImage::from_fn(image.width(), image.height(), |x, y| {
        let [r, g, b, a] = image.get_pixel(x, y).0;
        // Half a step or less would round to nothing.
        if a < 0.5 / 255.0 {
            return Rgba([0; 4]);
        }
        Rgba([r / a, g / a, b / a, a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8))
    })
}
