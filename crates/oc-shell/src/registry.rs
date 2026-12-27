//! The engine's registry files: `system.reg` for all users, `user.reg` for the user.

use crate::{input, windows::same_name};
use oc_model::{Code, OcError, Result, bytes::utf16};
use std::path::Path;

/// A bottle full of programs has 10 to 50 MB.
const LARGEST: u64 = 256 << 20;
const HEADER: &[u8] = b"WINE REGISTRY Version 2";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegValue {
    Text(String),
    /// Text with `%variables%`, as stored.
    Expand(String),
    Number(u32),
    /// Lists, bytes and the like, which nothing here needs.
    Other,
}

/// One registry file. Damaged lines are left out, and keys are decoded only while walking over them.
pub struct Registry(Vec<u8>);

impl Registry {
    /// `file` lies directly in `tree`. Neither may be a link: programs control both.
    pub fn open(tree: &Path, file: &str) -> Result<Self> {
        Self::parse(input::read_all(&input::open_inside(tree, file)?, LARGEST)?)
    }

    fn parse(text: Vec<u8>) -> Result<Self> {
        if !text.starts_with(HEADER) {
            return Err(OcError::new(Code::BadData, "not a registry file of version 2"));
        }
        Ok(Self(text))
    }

    pub fn keys(&self) -> impl Iterator<Item = RegKey<'_>> {
        let mut rest = &self.0[..];
        std::iter::from_fn(move || {
            loop {
                let line = next_line(&mut rest)?;
                let Some((path, _)) = line.strip_prefix(b"[").and_then(|text| unescape(text, b']')) else {
                    continue;
                };
                let mut end = rest;
                while !end.is_empty() && !end.starts_with(b"[") {
                    next_line(&mut end);
                }
                let body = &rest[..rest.len() - end.len()];
                rest = end;
                return Some(RegKey {
                    path: text(&path),
                    body,
                });
            }
        })
    }
}

pub struct RegKey<'a> {
    /// Without the root: `Software\Wine`.
    pub path: String,
    body: &'a [u8],
}

impl RegKey<'_> {
    /// Name and value of each entry, in the order of the file.
    pub fn values(&self) -> impl Iterator<Item = (String, RegValue)> {
        let mut rest = self.body;
        std::iter::from_fn(move || {
            while !rest.is_empty() {
                let entry = next_value(&mut rest);
                if entry.is_some() {
                    return entry;
                }
            }
            None
        })
    }

    /// The name of the default value is empty.
    pub fn value(&self, name: &str) -> Option<RegValue> {
        self.values().find(|(n, _)| same_name(n, name)).map(|(_, value)| value)
    }
}

/// Takes one line, or several when a hexadecimal value goes on.
fn next_value(rest: &mut &[u8]) -> Option<(String, RegValue)> {
    let line = next_line(rest)?;
    let (name, data) = match line {
        [b'@', data @ ..] => (String::new(), data),
        [b'"', quoted @ ..] => {
            let (name, data) = unescape(quoted, b'"')?;
            (text(&name), data)
        }
        _ => return None,
    };
    let data = data.strip_prefix(b"=")?;
    if let Some(quoted) = data.strip_prefix(b"\"") {
        return Some((name, RegValue::Text(text(&unescape(quoted, b'"')?.0))));
    }
    let colon = data.iter().position(|b| *b == b':')?;
    let (kind, data) = (std::str::from_utf8(&data[..colon]).ok()?, &data[colon + 1..]);
    let number = |prefix: &str| {
        let digits = kind.strip_prefix(prefix)?.strip_prefix('(')?.strip_suffix(')')?;
        u32::from_str_radix(digits, 16).ok()
    };
    let value = if kind == "dword" {
        RegValue::Number(u32::from_str_radix(std::str::from_utf8(data).ok()?.trim_end(), 16).ok()?)
    } else if let Some(kind) = number("str") {
        let text = text(&unescape(data.strip_prefix(b"\"")?, b'"')?.0);
        match kind {
            2 => RegValue::Expand(text),
            7 => RegValue::Other,
            _ => RegValue::Text(text),
        }
    } else {
        let kind = if kind == "hex" { 3 } else { number("hex")? };
        let bytes = hex_bytes(data, rest)?;
        match kind {
            1 => RegValue::Text(utf16(&bytes)),
            2 => RegValue::Expand(utf16(&bytes)),
            _ => RegValue::Other,
        }
    };
    Some((name, value))
}

fn hex_bytes(first: &[u8], rest: &mut &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut line = first;
    loop {
        let (digits, more) = line.strip_suffix(b"\\").map_or((line, false), |digits| (digits, true));
        for pair in digits
            .split(|b| *b == b',')
            .map(<[u8]>::trim_ascii)
            .filter(|pair| !pair.is_empty())
        {
            bytes.push(u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?);
        }
        if !more {
            return Some(bytes);
        }
        line = next_line(rest)?;
    }
}

fn next_line<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    if rest.is_empty() {
        return None;
    }
    let end = rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len());
    let line = &rest[..end];
    *rest = rest.get(end + 1..).unwrap_or_default();
    Some(line.strip_suffix(b"\r").unwrap_or(line))
}

/// Text up to `end`, and what follows it. `None` when `end` is missing.
fn unescape(mut from: &[u8], end: u8) -> Option<(Vec<u16>, &[u8])> {
    let mut out = Vec::new();
    loop {
        // The engine escapes everything above ASCII. Other bytes can only be UTF-8 from an editor.
        let plain = from.iter().position(|b| *b == end || *b == b'\\')?;
        out.extend(String::from_utf8_lossy(&from[..plain]).encode_utf16());
        if from[plain] == end {
            return Some((out, &from[plain + 1..]));
        }
        let escaped = &from[plain + 1..];
        let (code, after) = escaped.split_first()?;
        from = after;
        out.push(match code {
            b'a' => 0x07,
            b'b' => 0x08,
            b'e' => 0x1b,
            b'f' => 0x0c,
            b'n' => u16::from(b'\n'),
            b'r' => u16::from(b'\r'),
            b't' => u16::from(b'\t'),
            b'v' => 0x0b,
            b'x' if from.first().is_some_and(u8::is_ascii_hexdigit) => character_code(&mut from, 16, 4),
            b'0'..=b'7' => {
                from = escaped;
                character_code(&mut from, 8, 3)
            }
            other => u16::from(*other),
        });
    }
}

/// Reads up to `most` digits.
fn character_code(from: &mut &[u8], radix: u32, most: usize) -> u16 {
    let mut code = 0;
    for _ in 0..most {
        let Some(digit) = from.first().and_then(|b| char::from(*b).to_digit(radix)) else {
            break;
        };
        code = code * radix as u16 + digit as u16;
        *from = &from[1..];
    }
    code
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|unit| *unit == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const SAMPLE: &[u8] = include_bytes!("../tests/data/tree/system.reg");
    const EVERY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Every [Kind] 日本";

    fn sample() -> Registry {
        Registry::parse(SAMPLE.to_vec()).unwrap()
    }

    #[test]
    fn every_type_the_engine_writes() {
        let registry = sample();
        let key = registry.keys().find(|key| same_name(&key.path, EVERY)).unwrap();
        let text = |s: &str| Some(RegValue::Text(s.into()));
        for (name, expected) in [
            ("", text("the default")),
            (
                "displayNAME",
                text("Café \"Quoted\" \\ back\ttab\nline \u{1}\u{1b}7 日本語ab 🎮"),
            ),
            ("DisplayVersion", text("1.0 é0f")),
            ("name \"with\" \\ = quotes", text("")),
            ("OddText", text("no end")),
            (
                "InstallLocation",
                Some(RegValue::Expand("%ProgramFiles%\\Every Kind".into())),
            ),
            ("Dword", Some(RegValue::Number(0xffff_fffe))),
            ("Multi", Some(RegValue::Other)),
            ("Binary", Some(RegValue::Other)),
            ("Empty", Some(RegValue::Other)),
            ("None", Some(RegValue::Other)),
            ("BadDword", Some(RegValue::Other)),
            ("Quad", Some(RegValue::Other)),
            ("missing", None),
        ] {
            assert_eq!(key.value(name), expected, "{name}");
        }
    }

    #[test]
    fn text_types_written_as_bytes() {
        let file = b"WINE REGISTRY Version 2\r\n\r\n[A\\\\B] 1\r\n\"e\"=hex(2):25,00,61,00,\\\r\n  25,00,00,00\r\n\
            bad line\n\"open\n\"x\"=what:1\n\"y\"=hex:zz\n\"n\"=dword:00000007\r\n";
        let registry = Registry::parse(file.to_vec()).unwrap();
        let key = registry.keys().next().unwrap();
        assert_eq!(key.path, "A\\B");
        let expected = vec![
            ("e".to_owned(), RegValue::Expand("%a%".into())),
            ("n".to_owned(), RegValue::Number(7)),
        ];
        assert_eq!(key.values().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn not_a_registry() {
        for text in [&b""[..], b"WINE REGISTRY Version 1\n", b"REGEDIT4\n"] {
            assert_eq!(
                Registry::parse(text.to_vec()).err().map(|e| e.code),
                Some(Code::BadData)
            );
        }
    }

    #[test]
    fn every_truncated_prefix() {
        let whole: Vec<_> = sample().keys().map(|k| k.path).collect();
        assert!(whole.len() >= 9, "{whole:?}");
        for end in 0..SAMPLE.len() {
            let Ok(registry) = Registry::parse(SAMPLE[..end].to_vec()) else {
                assert!(end < HEADER.len());
                continue;
            };
            let keys: Vec<_> = registry.keys().map(|k| (k.values().count(), k.path).1).collect();
            assert!(whole.starts_with(&keys), "{end}");
        }
    }

    /// What the engine's `dump_strW` does with a text.
    fn escaped(text: &str) -> String {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut out = String::new();
        for (i, unit) in units.iter().enumerate() {
            let next = units.get(i + 1).and_then(|n| char::from_u32(u32::from(*n)));
            match unit {
                0x80.. if next.is_some_and(|c| c.is_ascii_hexdigit()) => out += &format!("\\x{unit:04x}"),
                0x80.. => out += &format!("\\x{unit:x}"),
                0..0x20 if next.is_some_and(|c| c.is_digit(8)) => out += &format!("\\{unit:03o}"),
                0..0x20 => out += &format!("\\{unit:o}"),
                0x22 | 0x5b..=0x5d => out.extend(['\\', *unit as u8 as char]),
                _ => out.push(*unit as u8 as char),
            }
        }
        out
    }

    proptest! {
        #[test]
        fn texts_survive(key in "[^\0]{1,20}", name in "[^\0]{0,20}", value in "[^\0]{0,40}", number: u32) {
            let file = format!(
                "WINE REGISTRY Version 2\n\n[{}] 5\n#time=1\n\"{}\"=\"{}\"\n\"\\0\"=dword:{number:08x}\n\n",
                escaped(&key), escaped(&name), escaped(&value)
            );
            let registry = Registry::parse(file.into_bytes()).unwrap();
            let key_read = registry.keys().next().unwrap();
            prop_assert_eq!(&key_read.path, &key);
            let expected = vec![(name, RegValue::Text(value)), (String::new(), RegValue::Number(number))];
            prop_assert_eq!(key_read.values().collect::<Vec<_>>(), expected);
        }

        #[test]
        fn any_bytes(noise in proptest::collection::vec(prop_oneof![
            any::<u8>().boxed(), proptest::sample::select(b"[]\"\\=:@,(x0\n".to_vec()).boxed()
        ], 0..600)) {
            let file = [HEADER, b"\n", &noise].concat();
            for key in Registry::parse(file).unwrap().keys() {
                key.values().count();
            }
        }
    }
}
