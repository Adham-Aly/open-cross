//! The few fields needed from a Windows Installer database: a property and the names of cabinet files.

use crate::{compound::Compound, source::Source};
use oc_model::{
    Result,
    bytes::{u16_at, u32_at, western},
};

const MAX_POOL: usize = 16 << 20;
const MAX_TEXT: usize = 64 << 20;
const MAX_TABLE: usize = 1 << 20;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Msi {
    /// Empty when it is written in a code page this module does not read.
    pub product: String,
    /// Cabinet files that lie beside the package instead of inside it.
    pub cabinets: Vec<String>,
}

/// None when it is no installer package: patches, transforms and other compound files such as old Office documents.
pub(crate) fn read(source: &Source) -> Result<Option<Msi>> {
    let Some(file) = Compound::read(source)? else {
        return Ok(None);
    };
    let Some(database) = Database::read(&file)? else {
        return Ok(None);
    };
    let properties = database.table("Property", &["Property", "Value"])?;
    let Some(product) = properties.iter().find(|row| database.is(row[0], "ProductName")) else {
        return Ok(None);
    };
    let product = database.text(product[1]).unwrap_or_default();
    let cabinets = database.table("Media", &["Cabinet"])?;
    // "#name" lies inside the package.
    let cabinets = cabinets
        .iter()
        .filter_map(|row| database.text(row[0]))
        .filter(|name| !name.is_empty() && !name.starts_with('#'));
    Ok(Some(Msi {
        product,
        cabinets: cabinets.collect(),
    }))
}

struct Database<'a> {
    file: &'a Compound<'a>,
    code_page: u32,
    /// Place and length in `text`, by number.
    places: Vec<(usize, usize)>,
    text: Vec<u8>,
    columns: Vec<Column>,
}

struct Column {
    table: u32,
    number: u32,
    name: u32,
    width: usize,
}

impl<'a> Database<'a> {
    fn read(file: &'a Compound<'a>) -> Result<Option<Self>> {
        let (Some(pool), Some(text)) = (
            file.stream(&stored_name("_StringPool"), MAX_POOL)?,
            file.stream(&stored_name("_StringData"), MAX_TEXT)?,
        ) else {
            return Ok(None);
        };
        let Some(first) = u32_at(&pool, 0) else { return Ok(None) };
        // Bytes of a reference to a text. Large databases need more.
        let reference = if first & 0x8000_0000 == 0 { 2 } else { 3 };
        let mut database = Self {
            file,
            code_page: first & 0x7fff_ffff,
            places: places(&pool),
            text,
            columns: Vec::new(),
        };
        let table = file.stream(&stored_name("_Columns"), MAX_TABLE)?.unwrap_or_default();
        let columns = split(&table, &[reference, 2, reference, 2]);
        database.columns = columns
            .iter()
            .map(|row| Column {
                table: row[0],
                number: row[1],
                name: row[2],
                width: width(row[3], reference),
            })
            .collect();
        Ok(Some(database))
    }

    /// The named columns of every row.
    fn table(&self, table: &str, wanted: &[&str]) -> Result<Vec<Vec<u32>>> {
        let mut columns: Vec<&Column> = self.columns.iter().filter(|c| self.is(c.table, table)).collect();
        columns.sort_by_key(|c| c.number);
        let places: Option<Vec<usize>> = wanted
            .iter()
            .map(|name| columns.iter().position(|c| self.is(c.name, name)))
            .collect();
        let Some(places) = places else { return Ok(Vec::new()) };
        let data = self.file.stream(&stored_name(table), MAX_TABLE)?.unwrap_or_default();
        let widths: Vec<usize> = columns.iter().map(|c| c.width).collect();
        Ok(split(&data, &widths)
            .into_iter()
            .map(|row| places.iter().map(|p| row[*p]).collect())
            .collect())
    }

    fn bytes(&self, number: u32) -> Option<&[u8]> {
        let (start, len) = *self.places.get(number as usize)?;
        self.text.get(start..start.checked_add(len)?)
    }

    fn is(&self, number: u32, name: &str) -> bool {
        self.bytes(number) == Some(name.as_bytes())
    }

    fn text(&self, number: u32) -> Option<String> {
        let bytes = self.bytes(number)?;
        match str::from_utf8(bytes) {
            Ok(text) => Some(text.into()),
            Err(_) if matches!(self.code_page, 0 | 1252) => Some(western(bytes)),
            Err(_) => None,
        }
    }
}

/// Entry 0 is the code page. A length of zero with a use count means that the next four bytes are the length.
fn places(pool: &[u8]) -> Vec<(usize, usize)> {
    let mut places = vec![(0, 0)];
    let mut start = 0usize;
    let mut at = 4;
    while let (Some(len), Some(uses)) = (u16_at(pool, at), u16_at(pool, at + 2)) {
        let mut len = usize::from(len);
        at += 4;
        if len == 0 && uses != 0 {
            len = u32_at(pool, at).unwrap_or(0) as usize;
            at += 4;
        }
        places.push((start, len));
        start = start.saturating_add(len);
    }
    places
}

/// Rows of a table, which is stored column after column.
fn split(data: &[u8], widths: &[usize]) -> Vec<Vec<u32>> {
    let row: usize = widths.iter().sum();
    let rows = data.len().checked_div(row).unwrap_or(0);
    let mut result = vec![Vec::with_capacity(widths.len()); rows];
    let mut at = 0;
    for width in widths {
        for row in &mut result {
            let bytes = data.get(at..at + width).unwrap_or_default();
            row.push(bytes.iter().rev().fold(0, |value, b| value << 8 | u32::from(*b)));
            at += width;
        }
    }
    result
}

/// Bytes of one value of a column, from its type. Tables with columns of other kinds are not read here.
fn width(kind: u32, reference: usize) -> usize {
    const TEXT: u32 = 0x800;
    match kind {
        _ if kind & TEXT != 0 => reference,
        _ if kind & 0xff == 4 => 4,
        _ => 2,
    }
}

/// Tables are streams whose names are packed two letters to one character, after a mark.
pub(crate) fn stored_name(table: &str) -> String {
    let code = |c: u8| match c {
        b'0'..=b'9' => Some(u32::from(c - b'0')),
        b'A'..=b'Z' => Some(u32::from(c - b'A') + 10),
        b'a'..=b'z' => Some(u32::from(c - b'a') + 36),
        b'.' => Some(62),
        b'_' => Some(63),
        _ => None,
    };
    let letters: Vec<u32> = table.bytes().filter_map(code).collect();
    let packed = letters.chunks(2).map(|pair| match pair {
        [a, b] => 0x3800 + a + b * 64,
        [a, ..] => 0x4800 + a,
        [] => 0,
    });
    std::iter::once(0x4840)
        .chain(packed)
        .filter_map(char::from_u32)
        .collect()
}
