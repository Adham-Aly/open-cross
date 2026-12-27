//! The engine's registry files, as text: one section for each key.

use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Value {
    Text(String),
    /// With variables like `%ProgramFiles%`.
    Expand(String),
    Dword(u32),
    /// Any other type, as it is written in the file.
    Raw(String),
}

/// One of the files.
#[derive(Clone, Debug)]
pub struct Hive {
    head: Vec<String>,
    keys: Vec<Section>,
}
#[derive(Clone, Debug)]
struct Section {
    /// `Software\Wine`, not escaped.
    path: String,
    time: String,
    /// `#time=…`, `#class=…`, `#link`.
    notes: Vec<String>,
    values: Vec<(String, Value)>,
}

impl Section {
    /// Notes that it was changed now.
    fn touch(&mut self) {
        let seconds = crate::now();
        self.time = seconds.to_string();
        self.notes.retain(|n| !n.starts_with("#time="));
        // The same moment in Windows' units: 100 ns since 1601.
        let exact = (seconds + 11_644_473_600) * 10_000_000;
        self.notes.insert(0, format!("#time={exact:x}"));
    }
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}
fn below(path: &str, key: &str) -> bool {
    let (path, key) = (path.to_lowercase(), key.to_lowercase());
    path == key || path.strip_prefix(&key).is_some_and(|rest| rest.starts_with('\\'))
}

impl Hive {
    pub fn new(relative_to: &str) -> Self {
        let head = [
            "WINE REGISTRY Version 2",
            &format!(";; All keys relative to {relative_to}"),
            "",
            "#arch=win64",
            "",
        ];
        Self {
            head: head.map(String::from).to_vec(),
            keys: Vec::new(),
        }
    }

    pub fn parse(text: &str) -> Self {
        let mut hive = Self {
            head: Vec::new(),
            keys: Vec::new(),
        };
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            let mut line = line.to_string();
            // Long binary values go on over several lines.
            while line.ends_with('\\') && line.contains("=hex") {
                line.pop();
                line.push_str(lines.next().unwrap_or_default().trim_start());
            }
            if let Some((path, time)) = line.strip_prefix('[').and_then(|l| l.rsplit_once(']')) {
                hive.keys.push(Section {
                    path: unescape(path),
                    time: time.trim().into(),
                    notes: Vec::new(),
                    values: Vec::new(),
                });
            } else if let Some(section) = hive.keys.last_mut() {
                if line.starts_with('#') {
                    section.notes.push(line);
                } else if let Some((name, value)) = split_value(&line) {
                    section.values.push((name, value));
                }
            } else {
                hive.head.push(line);
            }
        }
        hive
    }

    pub fn to_text(&self) -> String {
        let mut out = self.head.join("\n") + "\n";
        for key in &self.keys {
            out += &format!("[{}] {}\n", escape(&key.path, "[]"), key.time);
            for note in &key.notes {
                out += &format!("{note}\n");
            }
            for (name, value) in &key.values {
                match name.is_empty() {
                    true => out.push('@'),
                    false => out += &format!("\"{}\"", escape(name, "\"")),
                }
                out += &match value {
                    Value::Text(text) => format!("=\"{}\"\n", escape(text, "\"")),
                    Value::Expand(text) => format!("=str(2):\"{}\"\n", escape(text, "\"")),
                    Value::Dword(number) => format!("=dword:{number:08x}\n"),
                    Value::Raw(raw) => format!("={raw}\n"),
                };
            }
            out.push('\n');
        }
        out
    }

    pub fn has(&self, key: &str) -> bool {
        self.keys.iter().any(|k| below(&k.path, key))
    }
    pub fn get(&self, key: &str, name: &str) -> Option<&Value> {
        let values = &self.keys.iter().find(|k| same(&k.path, key))?.values;
        values.iter().find(|(n, _)| same(n, name)).map(|(_, value)| value)
    }
    /// All values of a key; the unnamed one has an empty name.
    pub fn values(&self, key: &str) -> &[(String, Value)] {
        self.keys.iter().find(|k| same(&k.path, key)).map_or(&[], |k| &k.values)
    }
    pub fn add_key(&mut self, key: &str) {
        self.section(key);
    }
    pub fn set(&mut self, key: &str, name: &str, value: Value) {
        let section = self.section(key);
        section.touch();
        match section.values.iter_mut().find(|(n, _)| same(n, name)) {
            Some(found) => found.1 = value,
            None => section.values.push((name.into(), value)),
        }
    }
    /// False when it was not there.
    pub fn delete_value(&mut self, key: &str, name: &str) -> bool {
        let Some(section) = self.keys.iter_mut().find(|k| same(&k.path, key)) else {
            return false;
        };
        let before = section.values.len();
        section.values.retain(|(n, _)| !same(n, name));
        let was_there = section.values.len() != before;
        if was_there {
            section.touch();
        }
        was_there
    }
    /// With everything below it.
    pub fn delete_key(&mut self, key: &str) -> bool {
        let before = self.keys.len();
        self.keys.retain(|k| !below(&k.path, key));
        self.keys.len() != before
    }

    fn section(&mut self, key: &str) -> &mut Section {
        let at = self.keys.iter().position(|k| same(&k.path, key)).unwrap_or_else(|| {
            let mut section = Section {
                path: key.into(),
                time: String::new(),
                notes: Vec::new(),
                values: Vec::new(),
            };
            section.touch();
            self.keys.push(section);
            self.keys.len() - 1
        });
        &mut self.keys[at]
    }
}

fn escape(text: &str, also: &str) -> String {
    let mut out = String::new();
    for unit in text.encode_utf16() {
        match char::from_u32(u32::from(unit)) {
            Some('\n') => out += "\\n",
            Some('\r') => out += "\\r",
            Some('\t') => out += "\\t",
            Some(c) if c == '\\' || also.contains(c) => out.extend(['\\', c]),
            Some(c) if (' '..='~').contains(&c) => out.push(c),
            _ => out += &format!("\\x{unit:04x}"),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.extend(c.encode_utf16(&mut [0; 2]).iter());
            continue;
        }
        match chars.next() {
            Some('n') => out.push(10),
            Some('r') => out.push(13),
            Some('t') => out.push(9),
            Some('x') => {
                let mut unit = 0;
                for _ in 0..4 {
                    let Some(digit) = chars.peek().and_then(|c| c.to_digit(16)) else {
                        break;
                    };
                    unit = unit * 16 + digit as u16;
                    chars.next();
                }
                out.push(unit);
            }
            Some(c) => out.extend(c.encode_utf16(&mut [0; 2]).iter()),
            None => {}
        }
    }
    String::from_utf16_lossy(&out)
}

/// The text up to the closing quote, and the rest.
fn quoted(text: &str) -> Option<(String, &str)> {
    let text = text.strip_prefix('"')?;
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return Some((unescape(&text[..at]), &text[at + 1..])),
            _ => {}
        }
    }
    None
}

fn split_value(line: &str) -> Option<(String, Value)> {
    let (name, rest) = match line.strip_prefix('@') {
        Some(rest) => (String::new(), rest),
        None => quoted(line)?,
    };
    let raw = rest.strip_prefix('=')?;
    let value = if let Some((text, _)) = quoted(raw) {
        Value::Text(text)
    } else if let Some((text, _)) = raw.strip_prefix("str(2):").and_then(quoted) {
        Value::Expand(text)
    } else if let Some(number) = raw.strip_prefix("dword:").and_then(|n| u32::from_str_radix(n, 16).ok()) {
        Value::Dword(number)
    } else {
        Value::Raw(raw.into())
    };
    Some((name, value))
}

/// The registry of a tree. The engine's server keeps it in memory and writes it when the session ends.
#[derive(Clone, Debug)]
pub struct Registry {
    pub system: Hive,
    pub user: Hive,
    pub default_user: Hive,
}

/// One thing a program asks the registry to do. Keys are as in `reg add`: `HKCU\…`, `HKLM\…`, `HKCR\…`, or the long names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    AddKey { key: String },
    Set { key: String, name: String, value: Value },
    DeleteValue { key: String, name: String },
    DeleteKey { key: String },
    Read { key: String },
}
/// The values that were asked for, or why not.
pub type Answer = Result<Vec<(String, Value)>, String>;

impl Registry {
    pub fn load(tree: &Path) -> io::Result<Self> {
        let hive = |name| fs::read_to_string(tree.join(name)).map(|text| Hive::parse(&text));
        Ok(Self {
            system: hive("system.reg")?,
            user: hive("user.reg")?,
            default_user: hive("userdef.reg")?,
        })
    }

    pub fn save(&self, tree: &Path) -> io::Result<()> {
        for (name, hive) in [
            ("system.reg", &self.system),
            ("user.reg", &self.user),
            ("userdef.reg", &self.default_user),
        ] {
            let new = tree.join(format!("{name}.tmp"));
            fs::write(&new, hive.to_text())?;
            fs::rename(new, tree.join(name))?;
        }
        Ok(())
    }

    fn hive(&mut self, key: &str) -> Result<(&mut Hive, String), String> {
        let (root, rest) = key.split_once('\\').unwrap_or((key, ""));
        match root.to_uppercase().as_str() {
            "HKCU" | "HKEY_CURRENT_USER" => Ok((&mut self.user, rest.into())),
            "HKLM" | "HKEY_LOCAL_MACHINE" => Ok((&mut self.system, rest.into())),
            "HKCR" | "HKEY_CLASSES_ROOT" => Ok((&mut self.system, format!("Software\\Classes\\{rest}"))),
            _ => Err("reg: Invalid system key".into()),
        }
    }

    pub fn answer(&mut self, request: &Request) -> Answer {
        let (Request::AddKey { key }
        | Request::Set { key, .. }
        | Request::DeleteValue { key, .. }
        | Request::DeleteKey { key }
        | Request::Read { key }) = request;
        let (hive, key) = self.hive(key)?;
        let found = |found: bool, what: &str| match found {
            true => Ok(Vec::new()),
            false => Err(format!("reg: Unable to find the specified registry {what}")),
        };
        match request {
            Request::AddKey { .. } => {
                hive.add_key(&key);
                Ok(Vec::new())
            }
            Request::Set { name, value, .. } => {
                hive.set(&key, name, value.clone());
                Ok(Vec::new())
            }
            Request::DeleteValue { name, .. } => found(hive.delete_value(&key, name), "value"),
            Request::DeleteKey { .. } => found(hive.delete_key(&key), "key"),
            Request::Read { .. } if hive.has(&key) => Ok(hive.values(&key).to_vec()),
            Request::Read { .. } => found(false, "key"),
        }
    }
}

/// Without any key.
impl Default for Registry {
    fn default() -> Self {
        Self {
            system: Hive::new("\\\\Registry\\\\Machine"),
            user: Hive::new("\\\\Registry\\\\User\\\\S-1-5-21-0-0-0-1000"),
            default_user: Hive::new("\\\\Registry\\\\User\\\\.Default"),
        }
    }
}

/// A value in the files of a stopped tree. `key` as in `reg add`.
pub fn value(tree: &Path, key: &str, name: &str) -> Option<Value> {
    let values = Registry::load(tree)
        .ok()?
        .answer(&Request::Read { key: key.into() })
        .ok()?;
    values.into_iter().find(|(n, _)| same(n, name)).map(|(_, value)| value)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"WINE REGISTRY Version 2
;; All keys relative to \\Machine

#arch=win64

[Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\7-Zip] 1798163470
#time=1dc7f0a1b2c3d4e
"DisplayName"="7-Zip \"26.00\" (x64) \x00e9"
"NoModify"=dword:00000001
"UninstallString"=str(2):"%ProgramFiles%\\7-Zip\\Uninstall.exe"
@="x"
"Blob"=hex(3):01,02,\
  03

"#;

    #[test]
    fn round_trip() {
        let hive = Hive::parse(SAMPLE);
        let key = r"software\microsoft\windows\CurrentVersion\Uninstall\7-zip";
        assert_eq!(
            hive.get(key, "displayname"),
            Some(&Value::Text("7-Zip \"26.00\" (x64) é".into()))
        );
        assert_eq!(hive.get(key, "NoModify"), Some(&Value::Dword(1)));
        assert_eq!(
            hive.get(key, "UninstallString"),
            Some(&Value::Expand(r"%ProgramFiles%\7-Zip\Uninstall.exe".into()))
        );
        assert_eq!(hive.get(key, ""), Some(&Value::Text("x".into())));
        assert_eq!(hive.get(key, "Blob"), Some(&Value::Raw("hex(3):01,02,03".into())));
        assert_eq!(hive.to_text(), SAMPLE.replace(",\\\n  ", ","));
        assert_eq!(Hive::parse(&hive.to_text()).to_text(), hive.to_text());
    }

    #[test]
    fn changes() {
        let mut registry = Registry::default();
        let mut ask = |request| registry.answer(&request);
        let key = || r"HKCU\Software\Wine\Mac Driver".to_string();
        let value = || Value::Text("Y".into());
        assert!(ask(Request::Read { key: key() }).is_err());
        ask(Request::Set {
            key: key(),
            name: "RetinaMode".into(),
            value: value(),
        })
        .unwrap();
        assert_eq!(
            ask(Request::Read { key: key() }),
            Ok(vec![("RetinaMode".into(), value())])
        );
        assert_eq!(
            ask(Request::Read {
                key: r"HKEY_CURRENT_USER\software\wine".into()
            }),
            Ok(vec![])
        );
        assert!(
            ask(Request::DeleteValue {
                key: key(),
                name: "x".into()
            })
            .is_err()
        );
        ask(Request::DeleteValue {
            key: key(),
            name: "retinamode".into(),
        })
        .unwrap();
        ask(Request::DeleteKey {
            key: r"HKCU\Software\Wine".into(),
        })
        .unwrap();
        assert!(ask(Request::Read { key: key() }).is_err());
        assert!(ask(Request::AddKey { key: "HKXX\\a".into() }).is_err());
    }
}
