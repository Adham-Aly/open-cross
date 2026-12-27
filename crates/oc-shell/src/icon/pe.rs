//! Finding icons in the resources of a program. Only the tables on the way are read, however large the program is.

use super::{MOST_IMAGES, Place};
use crate::input::Pieces;
use oc_model::bytes::{u16_at, u32_at};

const ICON: u32 = 3;
const ICON_GROUP: u32 = 14;
const RESOURCES: u64 = 2;
/// Set in a number that names a string, and in an offset that leads to another table.
const HIGH: u32 = 1 << 31;

/// The images of one icon. `index` counts from 0, or is a negative resource number.
pub fn icon_places(pieces: &Pieces<'_>, index: i32) -> Option<Vec<Place>> {
    let resources = Resources::find(pieces)?;
    let types = resources.table(0)?;
    let groups = resources.table(child(&types, ICON_GROUP)?)?;
    let group = match usize::try_from(index) {
        Ok(position) => groups.get(position)?.1,
        Err(_) => child(&groups, index.unsigned_abs())?,
    };
    let group = resources.data(group)?;
    let group = pieces.read(group.at, group.len)?;
    let images = resources.table(child(&types, ICON)?)?;
    let numbers = group
        .get(6..)?
        .as_chunks::<14>()
        .0
        .iter()
        .filter_map(|entry| u16_at(entry, 12));
    Some(
        numbers
            .take(MOST_IMAGES)
            .filter_map(|n| resources.data(child(&images, n.into())?))
            .collect(),
    )
}

fn child(table: &[(u32, u32)], id: u32) -> Option<u32> {
    table.iter().find(|(name, _)| *name == id).map(|(_, offset)| *offset)
}

struct Resources<'a> {
    pieces: &'a Pieces<'a>,
    /// Address, size in memory, and size and place in the file of each section.
    sections: Vec<(u32, u32, u32, u32)>,
    start: u64,
}

impl<'a> Resources<'a> {
    fn find(pieces: &'a Pieces<'a>) -> Option<Self> {
        let pe = u64::from(u32_at(&pieces.read(0x3c, 4)?, 0)?);
        let header = pieces.read(pe, 26)?;
        if !header.starts_with(b"PE\0\0") {
            return None;
        }
        let directories = pe + 24 + if u16_at(&header, 24)? == 0x20b { 112 } else { 96 };
        let sections_at = pe + 24 + u64::from(u16_at(&header, 20)?);
        let table = pieces.read(sections_at, 40 * usize::from(u16_at(&header, 6)?))?;
        let sections = table.as_chunks::<40>().0.iter();
        let sections = sections
            .filter_map(|s| Some((u32_at(s, 12)?, u32_at(s, 8)?, u32_at(s, 16)?, u32_at(s, 20)?)))
            .collect();
        let mut resources = Self {
            pieces,
            sections,
            start: 0,
        };
        resources.start = resources.place(u32_at(&pieces.read(directories + 8 * RESOURCES, 4)?, 0)?)?;
        Some(resources)
    }

    /// From an address in memory to a place in the file.
    fn place(&self, address: u32) -> Option<u64> {
        let inside = |(start, size, in_file, at): &(u32, u32, u32, u32)| {
            // Some old linkers leave the size in memory at zero. Other programs keep more in the file than is loaded.
            let size = if *size == 0 { in_file } else { size.min(in_file) };
            address
                .checked_sub(*start)
                .filter(|offset| offset < size)
                .map(|offset| u64::from(*at) + u64::from(offset))
        };
        self.sections.iter().find_map(inside).filter(|_| address != 0)
    }

    /// Name and offset of each entry.
    fn table(&self, offset: u32) -> Option<Vec<(u32, u32)>> {
        let at = self.start + u64::from(offset & !HIGH);
        let header = self.pieces.read(at, 16)?;
        let count = usize::from(u16_at(&header, 12)?) + usize::from(u16_at(&header, 14)?);
        let entries = self.pieces.read(at + 16, 8 * count)?;
        Some(
            entries
                .as_chunks::<8>()
                .0
                .iter()
                .filter_map(|e| Some((u32_at(e, 0)?, u32_at(e, 4)?)))
                .collect(),
        )
    }

    /// The data of one resource in its first language.
    fn data(&self, offset: u32) -> Option<Place> {
        let leaf = if offset & HIGH != 0 {
            self.table(offset)?.first()?.1
        } else {
            offset
        };
        if leaf & HIGH != 0 {
            return None;
        }
        let entry = self.pieces.read(self.start + u64::from(leaf), 8)?;
        Some(Place {
            at: self.place(u32_at(&entry, 0)?)?,
            len: u32_at(&entry, 4)? as usize,
        })
    }
}
