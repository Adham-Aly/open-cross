//! Shortcuts, `.lnk`: the parts of [MS-SHLLINK] that say what to start.

use crate::{
    input,
    windows::{View, expand, is_full_path},
};
use oc_model::{
    Code, OcError, Result,
    bytes::{u16_at, u32_at, utf16, western},
};
use std::fs::File;

/// Real ones have a few thousand bytes.
const LARGEST: u64 = 4 << 20;

const LINK_CLASS: [u8; 16] = guid(0x0002_1401, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
const THIS_PC: [u8; 16] = guid(
    0x20d0_4fe0,
    0x3aea,
    0x1069,
    [0xa2, 0xd8, 0x08, 0, 0x2b, 0x30, 0x30, 0x9d],
);
/// Stands in front of a Windows Installer product, in place of a file.
const INSTALLER: [u8; 16] = guid(
    0x9db1_186e,
    0x40df,
    0x11d1,
    [0xaa, 0x8c, 0, 0xc0, 0x4f, 0xb6, 0x78, 0x63],
);

const HAS_ID_LIST: u32 = 1;
const HAS_LINK_INFO: u32 = 1 << 1;
const HAS_DESCRIPTION: u32 = 1 << 2;
const HAS_RELATIVE_PATH: u32 = 1 << 3;
const HAS_WORK_DIR: u32 = 1 << 4;
const HAS_ARGS: u32 = 1 << 5;
const HAS_ICON: u32 = 1 << 6;
const IS_UNICODE: u32 = 1 << 7;
const IGNORE_LINK_INFO: u32 = 1 << 8;
const HAS_INSTALLER_ID: u32 = 1 << 12;
const FOLDER_ATTRIBUTE: u32 = 0x10;

const VARIABLES_BLOCK: u32 = 0xa000_0001;
const INSTALLER_BLOCK: u32 = 0xa000_0006;
const ICON_VARIABLES_BLOCK: u32 = 0xa000_0007;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    /// `C:\…\x.exe` with variables filled in, whether or not it exists. Only when the shortcut names nothing better, a
    /// path relative to the shortcut's own folder.
    pub target: String,
    pub args: String,
    /// Empty when the shortcut names none.
    pub work_dir: String,
    /// File, and the number [`icon_from`](crate::icon_from) takes.
    pub icon: Option<(String, i32)>,
}

/// Fails with `not-a-windows-file` for other files and for shortcuts that lead to no program: folders, parts of Windows,
/// network places and products the Windows Installer would still have to install.
///
/// The engine does not mark shortcuts to folders, so the caller still checks that the target is a file. The caller also
/// opens the file, because one inside a bottle must be opened without following links.
pub fn shortcut_from(file: &File) -> Result<Shortcut> {
    parse(&input::read_all(file, LARGEST)?)
}

fn parse(bytes: &[u8]) -> Result<Shortcut> {
    if u32_at(bytes, 0) != Some(0x4c) || bytes.get(4..20) != Some(&LINK_CLASS) {
        return Err(unusable("is not a shortcut"));
    }
    let link = Link::read(bytes).ok_or_else(|| OcError::new(Code::BadData, "the shortcut is cut off"))?;
    if link.installer {
        return Err(unusable("leads to a Windows Installer product, not to a file"));
    }
    if link.folder {
        return Err(unusable("leads to a folder"));
    }
    let full = |path: Option<String>| path.map(|p| engine_expand(&p)).filter(|p| is_full_path(p));
    let (items, local, variables) = (full(link.items), full(link.local), full(link.variables));
    // Only the item list keeps letters outside the maker's code page, but the engine can name a folder twice in it. A code
    // page changes letters, never the number of folders.
    let depth = |path: &str| path.split('\\').filter(|part| !part.is_empty()).count();
    let items = items.filter(|i| local.as_ref().is_none_or(|l| depth(i) == depth(l)));
    // Both were true where the shortcut was made; variables are the maker's second choice.
    let target = items.or(local).or(variables).or(link.relative);
    let target = target.filter(|path| !path.is_empty());
    let target = target.ok_or_else(|| unusable("does not lead to a file"))?;
    let icon = [link.icon, link.icon_variables]
        .into_iter()
        .flatten()
        .find(|file| !file.is_empty());
    Ok(Shortcut {
        target,
        args: link.args,
        work_dir: expand(&link.work_dir, View::Bits64),
        icon: icon.map(|file| (expand(&file, View::Bits64), link.icon_index)),
    })
}

fn unusable(detail: &str) -> OcError {
    OcError::new(Code::NotAWindowsFile, format!("the shortcut {detail}"))
}

/// The engine stores `%windir%\x.exe` as `C:\%windir%\x.exe`.
fn engine_expand(path: &str) -> String {
    let inner = path
        .get(3..)
        .filter(|inner| is_full_path(path) && inner.starts_with('%'));
    let inner = inner
        .map(|inner| expand(inner, View::Bits64))
        .filter(|inner| is_full_path(inner));
    inner.unwrap_or_else(|| expand(path, View::Bits64))
}

#[derive(Default)]
struct Link {
    installer: bool,
    folder: bool,
    items: Option<String>,
    local: Option<String>,
    variables: Option<String>,
    relative: Option<String>,
    work_dir: String,
    args: String,
    icon: Option<String>,
    icon_variables: Option<String>,
    icon_index: i32,
}

impl Link {
    /// `None` when the file ends too early.
    fn read(bytes: &[u8]) -> Option<Self> {
        let flags = u32_at(bytes, 20)?;
        let has = |flag| flags & flag != 0;
        let mut link = Link {
            installer: has(HAS_INSTALLER_ID),
            folder: u32_at(bytes, 24)? & FOLDER_ATTRIBUTE != 0,
            icon_index: u32_at(bytes, 56)?.cast_signed(),
            ..Self::default()
        };
        let mut rest = bytes.get(0x4c..)?;
        if has(HAS_ID_LIST) {
            let len = u16_at(rest, 0)?.into();
            link.read_items(rest.get(2..)?.get(..len)?);
            rest = &rest[2 + len..];
        }
        if has(HAS_LINK_INFO) {
            let len = usize::try_from(u32_at(rest, 0)?).ok()?.max(4);
            let info = rest.get(..len)?;
            if !has(IGNORE_LINK_INFO) {
                link.local = local_path(info);
                link.folder |= link
                    .local
                    .as_ref()
                    .is_some_and(|path| path.len() <= 3 && path.ends_with([':', '\\']));
            }
            rest = &rest[len..];
        }
        let mut string = |flag| -> Option<Option<String>> {
            if !has(flag) {
                return Some(None);
            }
            let count = usize::from(u16_at(rest, 0)?);
            let len = if has(IS_UNICODE) { count * 2 } else { count };
            let text = rest.get(2..)?.get(..len)?;
            rest = &rest[2 + len..];
            Some(Some(if has(IS_UNICODE) { utf16(text) } else { old_text(text) }))
        };
        string(HAS_DESCRIPTION)?;
        link.relative = string(HAS_RELATIVE_PATH)?;
        link.work_dir = string(HAS_WORK_DIR)?.unwrap_or_default();
        link.args = string(HAS_ARGS)?.unwrap_or_default();
        link.icon = string(HAS_ICON)?;
        link.read_blocks(rest);
        Some(link)
    }

    /// The target as the chain of folders the Windows shell walks. It is the only place with the full name when the
    /// engine meets one outside its code page.
    fn read_items(&mut self, mut list: &[u8]) {
        let mut path = String::new();
        let mut folder = false;
        let mut complete = true;
        while let Some(len) = u16_at(list, 0).map(usize::from).filter(|len| *len > 2) {
            let Some(item) = list.get(..len) else { return };
            list = &list[len..];
            let class = item.get(4..20);
            match item[2] {
                0x1f if path.is_empty() && class == Some(&INSTALLER) => self.installer = true,
                0x1f if path.is_empty() && class == Some(&THIS_PC) => {}
                kind if kind & 0x70 == 0x20 && path.is_empty() => {
                    path = old_text(&item[3..]).trim_end_matches('\\').to_owned();
                    folder = true;
                }
                kind if kind & 0x70 == 0x30 && !path.is_empty() => match file_name(item) {
                    Some(name) => {
                        path = path + "\\" + &name;
                        folder = kind & 0b11 == 0b01;
                    }
                    None => complete = false,
                },
                _ => complete = false,
            }
        }
        if complete && !path.is_empty() {
            self.items = Some(path);
            self.folder |= folder;
        }
    }

    /// Optional blocks at the end. Damage here costs only what they would add.
    fn read_blocks(&mut self, mut rest: &[u8]) {
        while let Some(len) = u32_at(rest, 0)
            .and_then(|len| usize::try_from(len).ok())
            .filter(|len| *len >= 8)
        {
            let Some(block) = rest.get(..len) else { return };
            rest = &rest[len..];
            // 260 bytes in the old code page, then the same in UTF-16.
            let text = || {
                let wide = block.get(268..).map(utf16).filter(|text| !text.is_empty());
                wide.or_else(|| block.get(8..268).map(old_text))
            };
            match u32_at(block, 4) {
                Some(VARIABLES_BLOCK) => self.variables = text(),
                Some(ICON_VARIABLES_BLOCK) => self.icon_variables = text(),
                Some(INSTALLER_BLOCK) => self.installer = true,
                _ => {}
            }
        }
    }
}

/// The long name of one file or folder. The short one in front is a DOS name on Windows.
fn file_name(item: &[u8]) -> Option<String> {
    let extension = u16_at(item, item.len() - 2)
        .and_then(|at| item.get(at.into()..))
        .and_then(|extension| {
            match (u16_at(extension, 2)?, u32_at(extension, 4)?) {
                (0, 0) => extension.get(20..), // the engine's own layout
                (3.., 0xbeef_0004) => extension.get(u16_at(extension, 16)?.into()..),
                _ => None,
            }
        });
    let long = extension.map(utf16).filter(|name| !name.is_empty());
    let short = || {
        let name = item.get(14..)?;
        Some(if item[2] & 4 != 0 { utf16(name) } else { old_text(name) }).filter(|name| !name.is_empty())
    };
    // A question mark is a letter that did not fit into the code page.
    long.or_else(short).filter(|name| !name.contains('?'))
}

fn local_path(info: &[u8]) -> Option<String> {
    let field = |at| u32_at(info, at).and_then(|value| usize::try_from(value).ok());
    if field(8)? & 1 == 0 {
        return None;
    }
    let text = |offset, read: fn(&[u8]) -> String| Some(read(info.get(field(offset)?..)?));
    let wide = || (field(4)? >= 0x24).then(|| Some(text(28, utf16)? + &text(32, utf16)?))?;
    let old = || Some(text(16, old_text)? + &text(24, old_text)?);
    let usable = |path: &String| !path.is_empty() && !path.contains('?');
    wide().filter(usable).or_else(|| old().filter(usable))
}

/// Text up to the first zero in the maker's code page, which the file does not name.
fn old_text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    str::from_utf8(&bytes[..end]).map_or_else(|_| western(&bytes[..end]), str::to_owned)
}

const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> [u8; 16] {
    let ([a0, a1, a2, a3], [b0, b1], [c0, c1]) = (a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes());
    [
        a0, a1, a2, a3, b0, b1, c0, c1, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7],
    ]
}

#[cfg(test)]
mod tests;
