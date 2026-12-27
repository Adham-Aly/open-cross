//! The bitmaps inside icons: colours, then a one-bit mask of what is see-through, both stored from the bottom up.

use image::{Rgba, RgbaImage};
use oc_model::bytes::{u16_at, u32_at};

/// Width, height and bits per pixel.
pub fn header(bytes: &[u8]) -> Option<(u32, u32, u16)> {
    let (size, compression) = (u32_at(bytes, 0)?, u32_at(bytes, 16)?);
    let (width, depth) = (u32_at(bytes, 4)?, u16_at(bytes, 14)?);
    let known = (40..=124).contains(&size) && compression == 0 && matches!(depth, 1 | 4 | 8 | 16 | 24 | 32);
    // The height counts colours and mask together.
    known.then_some((width, u32_at(bytes, 8)? / 2, depth))
}

/// The caller has checked the size in the header against its limits.
pub fn decode(bytes: &[u8]) -> Option<RgbaImage> {
    let (width, height, depth) = header(bytes)?;
    let palette_len = match (depth, u32_at(bytes, 32)?) {
        (16.., used) => used.min(256),
        (_, 0) => 1 << depth,
        (_, used) => used.min(1 << depth),
    };
    let palette = bytes.get(u32_at(bytes, 0)? as usize..)?;
    let (palette, data) = palette.split_at_checked(4 * palette_len as usize)?;
    let row = |bits: usize| (width as usize * bits).div_ceil(32) * 4;
    let (colour_row, mask_row) = (row(depth.into()), row(1));
    let (colours, masks) = data.split_at_checked(colour_row * height as usize)?;

    let has_alpha = depth == 32 && colours.iter().skip(3).step_by(4).any(|alpha| *alpha != 0);
    let mut image = RgbaImage::new(width, height);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let (x, line) = (x as usize, (height - 1 - y) as usize);
        let colours = &colours[line * colour_row..][..colour_row];
        // Some files end before their mask does; what is missing counts as solid.
        let hidden = masks
            .get(line * mask_row + x / 8)
            .is_some_and(|bits| bits << (x % 8) & 0x80 != 0);
        let (bgr, alpha) = match depth {
            1 | 4 | 8 => {
                let depth = usize::from(depth);
                let bit = x * depth;
                let index = colours[bit / 8] >> (8 - depth - bit % 8) & (0xff >> (8 - depth));
                // Numbers past the palette are black, as on Windows.
                (
                    palette
                        .get(4 * usize::from(index)..)
                        .and_then(<[u8]>::first_chunk)
                        .copied()
                        .unwrap_or_default(),
                    0,
                )
            }
            16 => {
                let value = u16_at(colours, 2 * x)?;
                let five = |shift: u32| ((value >> shift & 31) * 255 / 31) as u8;
                ([five(0), five(5), five(10)], 0)
            }
            24 => (*colours.get(3 * x..)?.first_chunk()?, 0),
            _ => (*colours.get(4 * x..)?.first_chunk()?, colours[4 * x + 3]),
        };
        let alpha = match (has_alpha, hidden) {
            (true, _) => alpha,
            (false, true) => 0,
            (false, false) => 255,
        };
        // Without colour where nothing shows, so that scaling cannot bring it back.
        *pixel = if alpha == 0 {
            Rgba([0; 4])
        } else {
            Rgba([bgr[2], bgr[1], bgr[0], alpha])
        };
    }
    Some(image)
}
