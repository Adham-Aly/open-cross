//! Windows program files: headers, sections, imports and resources.

use crate::{
    error,
    source::{Source, find, in_utf16},
    version,
};
use oc_model::{
    Arch, Code, OcError, PeInfo, Result, VersionStrings,
    bytes::{u16_at, u32_at, u64_at, utf16},
};
use std::ops::Range;

/// Windows refuses files with more.
const MAX_SECTIONS: usize = 96;
/// Some tools leave out the padding after the last piece of data, but count it.
const MISSING_PADDING: u64 = 4096;
const MAX_LIBRARIES: usize = 1024;
const MAX_NAME: usize = 256;
const MAX_RESOURCE_ENTRIES: usize = 4096;
const MAX_DOTNET_DATA: usize = 64 << 20;
const MAX_VERSION: usize = 64 << 10;
const MAX_MANIFEST: usize = 1 << 20;
const MAX_FUNCTIONS: usize = 4096;
/// Of each menu, dialog or table, and how many of each kind.
const MAX_TEXT: usize = 64 << 10;
const MAX_TEXTS: usize = 64;

const IMPORTS: usize = 1;
const RESOURCES: usize = 2;
const CERTIFICATES: usize = 4;
const SETTINGS: usize = 10;
const DELAYED_IMPORTS: usize = 13;
const DOTNET: usize = 14;

const RESOURCE_VERSION: u32 = 16;
/// Menus, dialogs, tables of texts and version information.
const RESOURCES_WITH_TEXT: [u32; 4] = [4, 5, 6, RESOURCE_VERSION];
const RESOURCE_ICON_GROUP: u32 = 14;
const RESOURCE_MANIFEST: u32 = 24;
/// Where the settings of a 64-bit file name the part that makes ARM code usable for x64 programs.
const ARM_WITH_X64: usize = 200;
/// What the header of a .NET file says about processors.
const ONLY_DOTNET: u32 = 1;
const NEEDS_32_BITS: u32 = 2;

pub(crate) const RESOURCE_DATA: u32 = 10;
const ENGLISH_US: u32 = 0x409;
/// Marks the place of a name where a number could be.
const NAMED: u32 = 0x8000_0000;

const SUBSYSTEM_WINDOWED: u16 = 2;
const SUBSYSTEM_CONSOLE: u16 = 3;

struct Section {
    name: [u8; 8],
    address: u32,
    size: u32,
    raw: u64,
    raw_size: u32,
}

impl Section {
    fn end(&self) -> u64 {
        self.raw + u64::from(self.raw_size)
    }
}

#[derive(Clone, Copy, Default)]
struct Directory {
    address: u32,
    size: u32,
}

pub(crate) struct Image<'a> {
    pub source: &'a Source<'a>,
    arch: Arch,
    subsystem: u16,
    is_dll: bool,
    base: u64,
    /// Places in the file: of the optional header, and of the list of directories in it.
    optional: u64,
    list: u64,
    headers: u32,
    sections: Vec<Section>,
    directories: Vec<Directory>,
}

/// Lower case, `.dll` included.
#[derive(Default)]
pub(crate) struct Libraries {
    /// Windows loads these with the file. Without one of them it does not start.
    pub normal: Vec<String>,
    /// Loaded when the program first uses them.
    pub delayed: Vec<String>,
}

impl<'a> Image<'a> {
    pub fn read(source: &'a Source<'a>) -> Result<Self> {
        let start = source.read(0, 0x40)?;
        if !start.starts_with(b"MZ") {
            return Err(error::not_windows("the file does not start with MZ"));
        }
        let new_header = u64::from(u32_at(&start, 0x3c).ok_or_else(cut_off)?);
        let head = source.read(new_header, 24)?;
        if !head.starts_with(b"PE\0\0") {
            // Programs for DOS keep their relocations before offset 0x40; everything newer declares a later place.
            let newer = u16_at(&start, 0x18).is_some_and(|at| at >= 0x40);
            let ends_before = newer && new_header + 4 > source.len();
            return Err(if ends_before {
                cut_off()
            } else {
                OcError::new(Code::Unsupported16Bit, "an MZ file without a PE header")
            });
        }
        Self::after_signature(source, new_header, &head)?.ok_or_else(cut_off)
    }

    /// None when a header is cut off.
    fn after_signature(source: &'a Source<'a>, new_header: u64, head: &[u8]) -> Result<Option<Self>> {
        let (Some(machine), Some(count), Some(optional_size), Some(flags)) =
            (u16_at(head, 4), u16_at(head, 6), u16_at(head, 20), u16_at(head, 22))
        else {
            return Ok(None);
        };
        let arch = match machine {
            0x014c => Arch::X86,
            0x8664 => Arch::X64,
            0xaa64 => Arch::Arm64,
            0x01c0 | 0x01c2 | 0x01c4 => {
                return Err(OcError::new(
                    Code::UnsupportedArm32,
                    format!("made for 32-bit ARM ({machine:#06x})"),
                ));
            }
            _ => {
                return Err(error::not_windows(format!(
                    "made for an unknown processor ({machine:#06x})"
                )));
            }
        };
        let optional = source.read(new_header + 24, usize::from(optional_size))?;
        let table = source.read(
            new_header + 24 + u64::from(optional_size),
            usize::from(count).min(MAX_SECTIONS) * 40,
        )?;
        if table.len() < usize::from(count).min(MAX_SECTIONS) * 40 {
            return Ok(None);
        }
        // Where the directories start depends on whether addresses have 32 or 64 bits.
        let (base, first) = match u16_at(&optional, 0) {
            Some(0x10b) => (u32_at(&optional, 28).map(u64::from), 96),
            Some(0x20b) => (u64_at(&optional, 24), 112),
            Some(_) => return Err(error::not_windows("unknown kind of PE header")),
            None => return Ok(None),
        };
        let (Some(base), Some(headers), Some(subsystem), Some(declared)) = (
            base,
            u32_at(&optional, 60),
            u16_at(&optional, 68),
            u32_at(&optional, first - 4),
        ) else {
            return Ok(None);
        };
        let directories = (0..declared.min(16) as usize)
            .map_while(|i| {
                let at = first + i * 8;
                Some(Directory {
                    address: u32_at(&optional, at)?,
                    size: u32_at(&optional, at + 4)?,
                })
            })
            .collect();
        let sections: Vec<Section> = table.as_chunks::<40>().0.iter().filter_map(section).collect();
        let end = sections.iter().filter(|s| s.raw_size > 0).map(Section::end).max();
        if end.is_some_and(|end| end >= source.len() + MISSING_PADDING) {
            return Ok(None);
        }
        let is_dll = flags & 0x2000 != 0;
        Ok(Some(Self {
            source,
            arch,
            subsystem,
            is_dll,
            base,
            optional: new_header + 24,
            list: new_header + 24 + first as u64,
            headers,
            sections,
            directories,
        }))
    }

    /// Something a person can start: not a library, a driver or firmware.
    pub fn is_program(&self) -> bool {
        !self.is_dll && matches!(self.subsystem, SUBSYSTEM_WINDOWED | SUBSYSTEM_CONSOLE)
    }

    pub fn has_section(&self, name: &[u8; 8]) -> bool {
        self.sections.iter().any(|s| s.name == *name)
    }

    /// What follows the last section, without the certificates of a signed file.
    pub fn overlay(&self) -> Range<u64> {
        let end = self.source.len();
        let used = self.sections.iter().filter(|s| s.raw_size > 0).map(Section::end).max();
        let start = used.unwrap_or(u64::from(self.headers)).min(end);
        // Alone among the directories, this one holds a place in the file, not an address.
        let certificates = self.directory(CERTIFICATES);
        let place = u64::from(certificates.address);
        if certificates.size > 0 && (start..end).contains(&place) {
            start..place
        } else {
            start..end
        }
    }

    /// Fails when the file ends before `end`, a place that data in it speaks of.
    pub fn reaches(&self, end: u64) -> Result<()> {
        if end <= self.source.len() {
            Ok(())
        } else {
            Err(cut_off())
        }
    }

    /// Where the signature is, which comes after everything else; empty and at 0 without one.
    pub fn certificates(&self) -> Range<u64> {
        let place = self.directory(CERTIFICATES);
        u64::from(place.address)..u64::from(place.address) + u64::from(place.size)
    }

    /// Places in the headers that are different after signing: the checksum, and where the signature is.
    pub fn changed_by_signing(&self) -> [Range<u64>; 2] {
        let (checksum, entry) = (self.optional + 64, self.list + 8 * CERTIFICATES as u64);
        [checksum..checksum + 4, entry..entry + 8]
    }

    /// The programs that can load this file as a library, by their processor.
    pub fn made_for(&self) -> Result<Vec<Arch>> {
        Ok(match self.arch {
            Arch::X86 if self.dotnet_flags()?.is_some_and(is_for_any_processor) => {
                vec![Arch::X86, Arch::X64, Arch::Arm64]
            }
            Arch::Arm64 if self.has_x64_part()? => vec![Arch::Arm64, Arch::X64],
            arch => vec![arch],
        })
    }

    /// Libraries for both kinds of programs on ARM processors say in their settings where the code for the other kind is.
    fn has_x64_part(&self) -> Result<bool> {
        let settings = self.directory(SETTINGS);
        if settings.address == 0 {
            return Ok(false);
        }
        let data = self.at(settings.address, ARM_WITH_X64 + 8)?;
        let size = u32_at(&data, 0).unwrap_or(0) as usize;
        Ok(size >= ARM_WITH_X64 + 8 && u64_at(&data, ARM_WITH_X64).is_some_and(|place| place > 0))
    }

    pub fn info(&self) -> Result<Details> {
        let libraries = self.libraries()?;
        let version = self
            .resource(RESOURCE_VERSION, Resource::First, MAX_VERSION)?
            .unwrap_or_default();
        let manifest = self
            .resource(RESOURCE_MANIFEST, Resource::First, MAX_MANIFEST)?
            .unwrap_or_default();
        let manifest = manifest_text(&manifest);
        let shield = "InstallShield";
        Ok(Details {
            says_installshield: manifest.contains(shield) || find(&version, &in_utf16(shield)).is_some(),
            pe: PeInfo {
                arch: if self.runs_with_64_bits()? {
                    Arch::X64
                } else {
                    self.arch
                },
                gui: self.subsystem == SUBSYSTEM_WINDOWED,
                is_dll: self.is_dll,
                dotnet: self.directory(DOTNET).size > 0 && self.directory(DOTNET).address > 0,
                imports: libraries.all(),
                delay_imports: libraries.delayed,
                version: if version.is_empty() {
                    VersionStrings::default()
                } else {
                    version::strings(&version)
                },
                wants_admin: wants_admin(&manifest),
            },
        })
    }

    /// .NET programs that are made for any processor are 32-bit files, and run with 64 bits where Windows has them.
    fn runs_with_64_bits(&self) -> Result<bool> {
        Ok(self.arch == Arch::X86 && self.dotnet_flags()?.is_some_and(is_for_any_processor))
    }

    /// None for a file that is not made with .NET.
    fn dotnet_flags(&self) -> Result<Option<u32>> {
        let header = self.directory(DOTNET);
        if header.address == 0 || header.size == 0 {
            return Ok(None);
        }
        Ok(Some(u32_at(&self.at(header.address, 20)?, 16).unwrap_or(0)))
    }

    /// All names in a file made with .NET: of what is in it, of the .NET libraries it uses, and of the ordinary DLLs that it calls.
    /// Empty for every other file.
    pub fn dotnet_names(&self) -> Result<Vec<String>> {
        let header = self.directory(DOTNET);
        if header.address == 0 || header.size == 0 {
            return Ok(Vec::new());
        }
        let header = self.at(header.address, 16)?;
        let (Some(address), Some(size)) = (u32_at(&header, 8), u32_at(&header, 12)) else {
            return Ok(Vec::new());
        };
        let data = self.at(address, (size as usize).min(MAX_DOTNET_DATA))?;
        let names = dotnet_name_list(&data).unwrap_or_default();
        let names = names.split(|b| *b == 0).filter(|name| !name.is_empty());
        Ok(names.map(|name| String::from_utf8_lossy(name).into_owned()).collect())
    }

    pub fn has_icon(&self) -> Result<bool> {
        Ok(self.resource(RESOURCE_ICON_GROUP, Resource::First, 0)?.is_some())
    }

    fn directory(&self, index: usize) -> Directory {
        self.directories.get(index).copied().unwrap_or_default()
    }

    /// Bytes at an address of the loaded program, at most `limit`; empty where no file content belongs to it.
    fn at(&self, address: u32, limit: usize) -> Result<Vec<u8>> {
        for s in &self.sections {
            let Some(inside) = address.checked_sub(s.address) else {
                continue;
            };
            // Some old linkers leave the loaded size at zero.
            if inside < if s.size == 0 { s.raw_size } else { s.size } {
                let left = s.raw_size.saturating_sub(inside) as usize;
                return self.source.read(s.raw + u64::from(inside), limit.min(left));
            }
        }
        let left = self.headers.saturating_sub(address) as usize;
        self.source.read(u64::from(address), limit.min(left))
    }

    pub fn libraries(&self) -> Result<Libraries> {
        let mut found = Libraries::default();
        let normal = self.directory(IMPORTS);
        if normal.address > 0 {
            for entry in self.at(normal.address, MAX_LIBRARIES * 20)?.as_chunks::<20>().0 {
                match u32_at(entry, 12) {
                    Some(name) if name > 0 => self.add_library(name, &mut found.normal)?,
                    _ => break,
                }
            }
        }
        let delayed = self.directory(DELAYED_IMPORTS);
        if delayed.address > 0 {
            for entry in self.at(delayed.address, MAX_LIBRARIES * 32)?.as_chunks::<32>().0 {
                let (Some(flags), Some(name)) = (u32_at(entry, 0), u32_at(entry, 4)) else {
                    break;
                };
                if name == 0 {
                    break;
                }
                // Visual C++ 6 stored full addresses here.
                let name = if flags & 1 == 1 {
                    Some(name)
                } else {
                    u64::from(name).checked_sub(self.base).map(|n| n as u32)
                };
                if let Some(name) = name {
                    self.add_library(name, &mut found.delayed)?;
                }
            }
        }
        Ok(found)
    }

    /// Names of the functions that are taken from a library when the program is loaded.
    pub fn functions_of(&self, library: &str) -> Result<Vec<String>> {
        let mut functions = Vec::new();
        let table = self.directory(IMPORTS);
        if table.address == 0 {
            return Ok(functions);
        }
        for entry in self.at(table.address, MAX_LIBRARIES * 20)?.as_chunks::<20>().0 {
            let (Some(names), Some(name), Some(loaded)) = (u32_at(entry, 0), u32_at(entry, 12), u32_at(entry, 16))
            else {
                break;
            };
            if name == 0 {
                break;
            }
            if !self.name_at(name)?.eq_ignore_ascii_case(library) {
                continue;
            }
            // Borland's linker only fills the second list.
            let list = if names == 0 { loaded } else { names };
            if list == 0 {
                continue;
            }
            let step = if self.arch == Arch::X86 { 4 } else { 8 };
            for thunk in self.at(list, MAX_FUNCTIONS * step)?.chunks_exact(step) {
                let is_number = thunk[step - 1] & 0x80 != 0;
                match u32_at(thunk, 0) {
                    Some(0) | None => break,
                    Some(_) if is_number => {}
                    // Two bytes with a number come before the name.
                    Some(place) => functions.push(self.name_at(place.saturating_add(2))?),
                }
            }
        }
        Ok(functions)
    }

    fn name_at(&self, address: u32) -> Result<String> {
        let data = self.at(address, MAX_NAME)?;
        let name = data.split(|b| *b == 0).next().unwrap_or_default();
        Ok(String::from_utf8_lossy(name).into_owned())
    }

    /// Everything that may be text for people, with the number of its language.
    pub fn texts(&self) -> Result<Vec<(u32, String)>> {
        let root = self.directory(RESOURCES).address;
        let mut texts = Vec::new();
        if root == 0 {
            return Ok(texts);
        }
        let entries = |at: u32| self.resource_entries(root.saturating_add(at & !NAMED));
        for (_, kind) in entries(0)?
            .into_iter()
            .filter(|(kind, _)| RESOURCES_WITH_TEXT.contains(kind))
        {
            for (_, resource) in entries(kind)?.into_iter().take(MAX_TEXTS) {
                for (language, place) in entries(resource)?.into_iter().take(MAX_TEXTS) {
                    let entry = self.at(root.saturating_add(place), 16)?;
                    if let (Some(address), Some(size)) = (u32_at(&entry, 0), u32_at(&entry, 4)) {
                        let units = self.at(address, MAX_TEXT.min(size as usize))?;
                        let units: Vec<u16> = units
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|u| u16::from_le_bytes(*u))
                            .collect();
                        texts.push((language, String::from_utf16_lossy(&units)));
                    }
                }
            }
        }
        Ok(texts)
    }

    fn add_library(&self, address: u32, names: &mut Vec<String>) -> Result<()> {
        let data = self.at(address, MAX_NAME)?;
        let Some(end) = data.iter().position(|b| *b == 0) else {
            return Ok(());
        };
        let Ok(name) = str::from_utf8(&data[..end]) else {
            return Ok(());
        };
        if name.is_empty() || name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':')) {
            return Ok(());
        }
        let mut name = name.to_lowercase();
        if !name.contains('.') {
            name.push_str(".dll");
        }
        if !names.contains(&name) {
            names.push(name);
        }
        Ok(())
    }

    /// One resource of a type, in English if there is a choice.
    pub fn resource(&self, kind: u32, which: Resource, limit: usize) -> Result<Option<Vec<u8>>> {
        let root = self.directory(RESOURCES);
        if root.address == 0 {
            return Ok(None);
        }
        // Always three levels: type, number, language. Fixed depth, so entries that point back do no harm.
        let mut at = 0;
        for (wanted, or_first) in [
            (Resource::Number(kind), false),
            (which, false),
            (Resource::Number(ENGLISH_US), true),
        ] {
            let entries = self.resource_entries(root.address.saturating_add(at))?;
            let mut found = entries
                .first()
                .filter(|_| or_first || matches!(wanted, Resource::First));
            for entry in &entries {
                let matches = match wanted {
                    Resource::First => false,
                    Resource::Number(number) => entry.0 == number,
                    Resource::Name(name) => entry.0 & NAMED != 0 && self.resource_name(entry.0 & !NAMED)? == name,
                };
                if matches {
                    found = Some(entry);
                    break;
                }
            }
            match found {
                Some((_, next)) => at = next & !NAMED,
                None => return Ok(None),
            }
        }
        let entry = self.at(root.address.saturating_add(at), 16)?;
        match (u32_at(&entry, 0), u32_at(&entry, 4)) {
            (Some(address), Some(size)) => Ok(Some(self.at(address, limit.min(size as usize))?)),
            _ => Ok(None),
        }
    }

    /// `at` counts from the start of all resources, as every place inside them does.
    fn resource_name(&self, at: u32) -> Result<String> {
        let start = self.directory(RESOURCES).address.saturating_add(at);
        let length = u16_at(&self.at(start, 2)?, 0).unwrap_or(0);
        let text = self.at(start.saturating_add(2), (usize::from(length) * 2).min(MAX_NAME))?;
        Ok(utf16(&text))
    }

    /// Number or name offset, and place of what it names.
    fn resource_entries(&self, address: u32) -> Result<Vec<(u32, u32)>> {
        let head = self.at(address, 16)?;
        let (Some(named), Some(numbered)) = (u16_at(&head, 12), u16_at(&head, 14)) else {
            return Ok(Vec::new());
        };
        let count = (usize::from(named) + usize::from(numbered)).min(MAX_RESOURCE_ENTRIES);
        let table = self.at(address.saturating_add(16), count * 8)?;
        Ok(table
            .as_chunks::<8>()
            .0
            .iter()
            .filter_map(|e| Some((u32_at(e, 0)?, u32_at(e, 4)?)))
            .collect())
    }
}

impl Libraries {
    /// Both kinds, each name once.
    fn all(&self) -> Vec<String> {
        let more = self.delayed.iter().filter(|name| !self.normal.contains(name));
        self.normal.iter().chain(more).cloned().collect()
    }
}

/// Its data begins with a table of the parts: place, size, and a name filled up to four bytes.
fn dotnet_name_list(data: &[u8]) -> Option<&[u8]> {
    if !data.starts_with(b"BSJB") {
        return None;
    }
    let version = u32_at(data, 12)? as usize;
    let mut at = version.checked_add(20)?;
    for _ in 0..u16_at(data, version.checked_add(18)?)? {
        let (start, size) = (u32_at(data, at)? as usize, u32_at(data, at + 4)? as usize);
        let name = data.get(at + 8..)?;
        let length = name.iter().take(32).position(|b| *b == 0)?;
        if &name[..length] == b"#Strings" {
            return data.get(start..start.checked_add(size)?.min(data.len()));
        }
        at += 8 + (length + 1).next_multiple_of(4);
    }
    None
}

fn is_for_any_processor(dotnet_flags: u32) -> bool {
    dotnet_flags & (ONLY_DOTNET | NEEDS_32_BITS) == ONLY_DOTNET
}

/// Which resource of a type.
#[derive(Clone, Copy)]
pub(crate) enum Resource<'a> {
    First,
    Number(u32),
    Name(&'a str),
}

pub(crate) struct Details {
    pub pe: PeInfo,
    pub says_installshield: bool,
}

fn cut_off() -> OcError {
    error::damaged("the program file is shorter than its headers say")
}

fn section(entry: &[u8; 40]) -> Option<Section> {
    Some(Section {
        name: *entry.first_chunk()?,
        size: u32_at(entry, 8)?,
        address: u32_at(entry, 12)?,
        raw_size: u32_at(entry, 16)?,
        // Windows ignores the low bits.
        raw: u64::from(u32_at(entry, 20)? & !0x1ff),
    })
}

/// Without comments: Visual Studio's template lists every level inside one.
fn manifest_text(data: &[u8]) -> String {
    let text = match data {
        [0xff, 0xfe, rest @ ..] => utf16(rest),
        [_, 0, ..] => utf16(data),
        _ => String::from_utf8_lossy(data).into_owned(),
    };
    let mut kept = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some((before, comment)) = rest.split_once("<!--") {
        kept.push_str(before);
        rest = comment.split_once("-->").map_or("", |(_, after)| after);
    }
    kept + rest
}

fn wants_admin(manifest: &str) -> bool {
    manifest
        .split("requestedExecutionLevel")
        .skip(1)
        .filter_map(|element| {
            element
                .split('>')
                .next()?
                .split_once("level")?
                .1
                .split(['"', '\''])
                .nth(1)
        })
        .any(|level| matches!(level.trim(), "requireAdministrator" | "highestAvailable"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_is_read_from_the_element_not_from_comments() {
        let asks = r#"<v3:requestedExecutionLevel uiAccess='false' level = 'requireAdministrator' />"#;
        assert!(wants_admin(&manifest_text(asks.as_bytes())));
        assert!(wants_admin(&manifest_text(&in_utf16(asks))));
        let template = format!("<!-- {asks} --><requestedExecutionLevel level=\"asInvoker\"/>");
        assert!(!wants_admin(&manifest_text(template.as_bytes())));
        assert!(!wants_admin(&manifest_text(
            b"<!-- requestedExecutionLevel level='highestAvailable'"
        )));
    }
}
