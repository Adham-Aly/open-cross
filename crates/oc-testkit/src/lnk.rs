//! Windows shortcuts.

use crate::behaviour::Shortcut;

/// The bytes of a `.lnk` file: header, target as local path, and the texts that are set, in Unicode.
pub fn build(s: &Shortcut) -> Vec<u8> {
    let mut texts = Vec::new();
    // HasLinkInfo and IsUnicode, then one bit for each text.
    let mut flags: u32 = 0x82;
    for (bit, text) in [
        (0x4, &s.description),
        (0x10, &s.work_dir),
        (0x20, &s.args),
        (0x40, &s.icon),
    ] {
        if !text.is_empty() {
            flags |= bit;
            let units: Vec<u16> = text.encode_utf16().collect();
            texts.extend((units.len() as u16).to_le_bytes());
            texts.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        }
    }
    let mut out = vec![0x4c, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46];
    out.extend(flags.to_le_bytes());
    out.extend(0x20_u32.to_le_bytes()); // an ordinary file
    out.resize(60, 0);
    out.extend(1_u32.to_le_bytes()); // a normal window
    out.resize(76, 0);

    // Volume, then the target twice: for old programs, and in Unicode.
    let volume: Vec<u8> = [0x11_u32, 3, 0, 0x10]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .chain([0])
        .collect();
    let plain: Vec<u8> = s
        .target
        .chars()
        .map(|c| u8::try_from(c).unwrap_or(b'?'))
        .chain([0])
        .collect();
    let wide: Vec<u8> = s.target.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    let header = 0x24;
    let path_at = header + volume.len();
    let suffix_at = path_at + plain.len();
    let wide_at = (suffix_at + 1).next_multiple_of(2);
    let wide_suffix_at = wide_at + wide.len();
    let size = wide_suffix_at + 2;
    let start = out.len();
    for value in [size, header, 1, header, path_at, 0, suffix_at, wide_at, wide_suffix_at] {
        out.extend((value as u32).to_le_bytes());
    }
    out.extend(volume);
    out.extend(plain);
    out.resize(start + wide_at, 0);
    out.extend(wide);
    out.resize(start + size, 0);
    out.extend(texts);
    out.extend([0; 4]);
    out
}
