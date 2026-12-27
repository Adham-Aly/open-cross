//! Which programs need all 64 bits of the old arithmetic unit (x87)?
//!
//! The engine calculates it with 53 bits unless told otherwise. That gives the right digits for everything made with
//! Microsoft's tools, whose programs ask for 53 bits themselves, and after Direct3D 9 has set it to 24. The start code of
//! other tools asks for 64. There, sums of money and whole numbers above 2^53 would come out wrong and nobody would notice.

use crate::{
    libraries, open,
    pe::Image,
    source::{Source, in_utf16},
};
use oc_model::{Result, bytes::u32_at};
use std::path::Path;

/// Far more than programs hold; the rest is pictures and sounds.
const SEARCHED: usize = 64 << 20;
/// Lies between the header for DOS and the real one.
const MICROSOFTS_LINKER: &[u8] = b"Rich";
const STARTS_WITH_64_BITS: [&[u8]; 5] = [
    // Delphi and C++Builder: fninit, fwait, fldcw.
    b"\xdb\xe3\x9b\xd9\x2d",
    b"FPC 2.",
    b"FPC 3.",
    b"Mingw-w64 runtime failure",
    b"Mingw runtime failure",
];
/// Many games load them only while they run, so their names count anywhere in the file.
const DRAWS_IN_3D: [&str; 5] = ["ddraw.dll", "d3d8.dll", "d3d9.dll", "d3d11.dll", "opengl32.dll"];
const GAME_LIBRARIES: [&str; 14] = [
    "sdl",
    "allegro",
    "glfw",
    "sfml",
    "raylib",
    "openal",
    "fmod",
    "dinput",
    "xinput",
    "d3d",
    "ddraw",
    "dxgi",
    "opengl32",
    "unityplayer",
];

pub(crate) fn needs_exact(program: &Path) -> Result<bool> {
    let file = open(program)?;
    let source = Source::new(&file)?;
    let image = Image::read(&source)?;
    let new_header = u32_at(&source.read(0x3c, 4)?, 0).unwrap_or(0) as usize;
    let before = source.read(0, new_header.min(0x1000))?;
    if before.windows(4).any(|w| w == MICROSOFTS_LINKER) || !says_so(&source, &image)? {
        return Ok(false);
    }
    let info = libraries::whole_info(program)?;
    let game = |dll: &String| GAME_LIBRARIES.iter().any(|name| dll.starts_with(name));
    Ok(!info.dotnet && !info.imports.iter().any(game))
}

/// One pass: is there a mark of such start code, and no name of a library that draws in 3D?
fn says_so(source: &Source, image: &Image) -> Result<bool> {
    let end = usize::try_from(image.overlay().start).unwrap_or(usize::MAX);
    let data = source.read(0, end.min(SEARCHED))?;
    let draws: Vec<Vec<u8>> = DRAWS_IN_3D
        .iter()
        .flat_map(|name| [name.as_bytes().to_vec(), in_utf16(name)])
        .collect();
    let mut first = [false; 256];
    for word in STARTS_WITH_64_BITS.into_iter().chain(draws.iter().map(Vec::as_slice)) {
        first[usize::from(word[0].to_ascii_lowercase())] = true;
        first[usize::from(word[0].to_ascii_uppercase())] = true;
    }
    let mut found = false;
    for (at, byte) in data.iter().enumerate() {
        if !first[usize::from(*byte)] {
            continue;
        }
        let rest = &data[at..];
        let is_here = |word: &[u8]| {
            rest.get(..word.len())
                .is_some_and(|there| there.eq_ignore_ascii_case(word))
        };
        if draws.iter().any(|name| is_here(name)) {
            return Ok(false);
        }
        found = found || STARTS_WITH_64_BITS.into_iter().any(is_here);
    }
    Ok(found)
}
