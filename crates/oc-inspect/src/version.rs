//! The version resource: nested blocks of length, value length, kind, name, value and children, each on a 4-byte step.

use crate::title::tidy;
use oc_model::{
    VersionStrings,
    bytes::{u16_at, u32_at, utf16},
};
use std::ops::Range;

struct Block {
    name: String,
    /// Value and children.
    body: Range<usize>,
    value_len: usize,
}

pub(crate) fn strings(data: &[u8]) -> VersionStrings {
    let Some(root) = block(data, 0, data.len()) else {
        return VersionStrings::default();
    };
    let after_numbers = step(root.body.start + root.value_len)..root.body.end;
    let mut tables: Vec<Block> = blocks(data, after_numbers)
        .filter(|b| b.name == "StringFileInfo")
        .flat_map(|info| blocks(data, info.body))
        .collect();
    // One name for a program whatever the first language happens to be.
    tables.sort_by_key(|t| !t.name.starts_with("0409"));
    let values: Vec<(String, String)> = tables
        .into_iter()
        .flat_map(|table| blocks(data, table.body))
        .map(|b| (b.name, tidy(&utf16(data.get(b.body).unwrap_or_default()))))
        .filter(|(_, value)| !value.is_empty())
        .collect();
    let value = |name: &str| {
        values
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let version = [
        value("ProductVersion"),
        value("FileVersion"),
        fixed(data, root.body.start),
    ];
    VersionStrings {
        product: value("ProductName"),
        description: value("FileDescription"),
        company: value("CompanyName"),
        original_filename: value("OriginalFilename"),
        version: version
            .into_iter()
            .find(|v| !v.is_empty())
            .map(dotted)
            .unwrap_or_default(),
    }
}

/// The file version in numbers, for files without text.
fn fixed(data: &[u8], at: usize) -> String {
    match (u32_at(data, at), u32_at(data, at + 8), u32_at(data, at + 12)) {
        (Some(0xfeef_04bd), Some(high), Some(low)) if (high, low) != (0, 0) => {
            format!("{}.{}.{}.{}", high >> 16, high & 0xffff, low >> 16, low & 0xffff)
        }
        _ => String::new(),
    }
}

/// `3, 7, 9, 0` is a common way to write 3.7.9.0.
fn dotted(version: String) -> String {
    let commas = version.contains(',') && version.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | ' '));
    if commas {
        version.replace(' ', "").replace(',', ".")
    } else {
        version
    }
}

fn blocks(data: &[u8], range: Range<usize>) -> impl Iterator<Item = Block> {
    let mut at = range.start;
    std::iter::from_fn(move || {
        let found = block(data, at, range.end)?;
        at = step(found.body.end);
        Some(found)
    })
}

/// None at the end and where the lengths make no sense. A block is never empty, so a walk always ends.
fn block(data: &[u8], at: usize, limit: usize) -> Option<Block> {
    let limit = limit.min(data.len());
    let end = at.checked_add(usize::from(u16_at(data, at)?))?.min(limit);
    let name = data.get(at + 6..end)?;
    let name_len = name.as_chunks::<2>().0.iter().position(|c| *c == [0, 0])?;
    let start = step(at + 6 + name_len * 2 + 2).min(end);
    Some(Block {
        name: utf16(name),
        body: start..end,
        value_len: usize::from(u16_at(data, at + 2)?),
    })
}

fn step(at: usize) -> usize {
    at.next_multiple_of(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commas_become_dots_only_in_plain_numbers() {
        assert_eq!(dotted("3, 7,9,0".into()), "3.7.9.0");
        assert_eq!(dotted("1,5 beta".into()), "1,5 beta");
    }
}
