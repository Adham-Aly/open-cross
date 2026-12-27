//! What a fake Windows program does when it runs: JSON behind the end of any file, then the JSON's length and a mark.
//!
//! It acts in this order: loading problems, `crash_on`, `window`, `film`, `prints`, children with `at_start`, `sleep_ms` (with `busy`),
//! `writes`, `registry`, `shortcut`, `uninstall`, `open_url`, the other children, `crash`, end with `exit`.

use serde::{Deserialize, Deserializer, Serialize, de};
use std::{
    fs, io,
    io::{Read, Seek, SeekFrom, Write as _},
    path::Path,
};

const MARK: &[u8; 8] = b"OCFAKE01";
const MAX_JSON: u64 = 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Behaviour {
    /// Text on standard output.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prints: Option<String>,
    /// Shows a tiny window for as long as it runs.
    #[serde(skip_serializing_if = "is_default")]
    pub window: bool,
    /// The window comes this late. Until then it does what `busy` says, like a first start that prepares everything.
    #[serde(skip_serializing_if = "is_default")]
    pub window_after_ms: u64,
    /// The window leaves the screen this long after it came, and the program goes on. 0: it stays.
    #[serde(skip_serializing_if = "is_default")]
    pub window_for_ms: u64,
    /// The window is then minimised, not closed.
    #[serde(skip_serializing_if = "is_default")]
    pub minimises: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub sleep_ms: u64,
    /// What it does meanwhile. Nothing when left out, like an installer that waits for an answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub busy: Option<Busy>,
    /// Files on Windows paths.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub writes: Vec<Write>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub registry: Vec<RegistryValue>,
    #[serde(deserialize_with = "one_or_many", skip_serializing_if = "Vec::is_empty")]
    pub shortcut: Vec<Shortcut>,
    #[serde(deserialize_with = "one_or_many", skip_serializing_if = "Vec::is_empty")]
    pub uninstall: Vec<Uninstall>,
    /// Opens a web link the way Windows programs do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_url: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub spawn: Vec<Spawn>,
    /// Does not start, because this DLL is not there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing_dll: Option<String>,
    /// DLLs that have to be beside it or in Windows' folder.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<Need>,
    /// Ends with an access violation, and the engine's report of it.
    #[serde(skip_serializing_if = "is_default")]
    pub crash: bool,
    /// The same, but at once, and only with these kinds of graphics: values of the rule `dxgi`, or `default` without one.
    /// With others its window is large, and it draws into it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub crash_on: Vec<String>,
    /// Its window is large, and with these kinds of graphics it never draws into it. With others it does.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub empty_on: Vec<String>,
    /// Its window is as large as the screen, but it does not use the graphics chip. Nobody sees it.
    #[serde(skip_serializing_if = "is_default")]
    pub covers_screen: bool,
    /// With `covers_screen`: it opens in a large window, and covers the screen only after this time, as games do that apply their
    /// own settings when they have loaded.
    #[serde(skip_serializing_if = "is_default")]
    pub covers_after_ms: u64,
    /// With `covers_screen`: how many times it goes into a window when it is asked to.
    #[serde(skip_serializing_if = "is_default")]
    pub leaves_full_screen: u32,
    /// With `leaves_full_screen`: it covers the screen again so long after that.
    #[serde(skip_serializing_if = "is_default")]
    pub covers_again_after_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub film: Option<Film>,
    /// The file in which it crashes. Left out: the report has no backtrace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crash_in: Option<String>,
    /// After the report it goes on running and does nothing, as some programs with a crash handler of their own do.
    #[serde(skip_serializing_if = "is_default")]
    pub hang_after_crash: bool,
    /// The Windows exit code: 32 bits. Negative numbers are accepted.
    #[serde(deserialize_with = "exit_code", skip_serializing_if = "is_default")]
    pub exit: u32,
    /// Survives SIGTERM and the end of its server, so that only SIGKILL ends it.
    #[serde(skip_serializing_if = "is_default")]
    pub ignore_term: bool,
}

/// A film in a game made with Unity.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Film {
    /// Unity's own log, on a Windows path. It is written at each start.
    pub log: String,
    /// The kinds of graphics with which no picture comes.
    pub missing_on: Vec<String>,
    /// Those with which the whole game has no graphics: it only shows a message.
    pub no_device_on: Vec<String>,
}

/// A DLL that a program uses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Need {
    pub dll: String,
    /// Loaded only when it is used for the first time: the program has shown its window and lived for `sleep_ms` by then, and
    /// crashes.
    #[serde(skip_serializing_if = "is_default")]
    pub delayed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Busy {
    /// Writes to the disk all the time.
    Disk,
    /// Keeps a processor core partly busy.
    Cpu,
}

/// A file to create. `.exe` and `.dll` files are small but valid; others hold their own name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Write {
    File(String),
    Program { path: String, program: Box<Behaviour> },
}

/// `key` as in `reg add`, for example `HKCU\Software\Fx`. Text, or a number for a DWORD.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryValue {
    pub key: String,
    pub name: String,
    pub value: TextOrNumber,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TextOrNumber {
    Number(u32),
    Text(String),
}

/// A `.lnk` file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shortcut {
    pub path: String,
    pub target: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub args: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub work_dir: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// An entry in the list of installed programs. A 32-bit installer writes to the 32-bit part of the registry.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Uninstall {
    pub key: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub location: String,
    pub command: String,
    pub icon: String,
}

/// A program to start. With `path` alone: that file. With a behaviour alone: a copy of the parent in the temporary folder,
/// as installers do. With both: the file is written first.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Spawn {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Before the parent sleeps, not after.
    #[serde(skip_serializing_if = "is_default")]
    pub at_start: bool,
    #[serde(flatten)]
    pub behaviour: Option<Behaviour>,
}

impl<'de> Deserialize<'de> for Spawn {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut all = serde_json::Map::deserialize(d)?;
        // Not with `flatten`: it would accept misspelled names.
        let mut take = |name: &str| all.remove(name).unwrap_or(serde_json::Value::Null);
        let (path, args, at_start) = (take("path"), take("args"), take("at_start"));
        Ok(Self {
            path: serde_json::from_value(path).map_err(de::Error::custom)?,
            args: serde_json::from_value::<Option<_>>(args)
                .map_err(de::Error::custom)?
                .unwrap_or_default(),
            at_start: serde_json::from_value::<Option<_>>(at_start)
                .map_err(de::Error::custom)?
                .unwrap_or_default(),
            behaviour: match all.is_empty() {
                true => None,
                false => Some(serde_json::from_value(all.into()).map_err(de::Error::custom)?),
            },
        })
    }
}

impl From<&str> for Write {
    fn from(path: &str) -> Self {
        Self::File(path.into())
    }
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn one_or_many<'de, D: Deserializer<'de>, T: de::DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let list = if value.is_array() { value } else { vec![value].into() };
    serde_json::from_value(list).map_err(de::Error::custom)
}

fn exit_code<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let code = i64::deserialize(d)?;
    u32::try_from(code)
        .or_else(|_| i32::try_from(code).map(|c| c as u32))
        .map_err(|_| de::Error::custom("an exit code has 32 bits"))
}

impl Behaviour {
    /// Runs until it is stopped.
    pub fn hangs() -> Self {
        Self {
            sleep_ms: 600_000,
            ..Self::default()
        }
    }

    pub fn exits(code: u32) -> Self {
        Self {
            exit: code,
            ..Self::default()
        }
    }

    /// An installer: a program in `C:\Program Files\<name>\<name>.exe`, a shortcut on the desktop and an uninstall entry.
    pub fn installs(name: &str, program: Self) -> Self {
        let folder = format!("C:\\Program Files\\{name}");
        let target = format!("{folder}\\{name}.exe");
        Self {
            writes: vec![
                Write::Program {
                    path: target.clone(),
                    program: Box::new(program),
                },
                Write::File(format!("{folder}\\uninstall.exe")),
            ],
            shortcut: vec![Shortcut {
                path: format!("C:\\users\\Public\\Desktop\\{name}.lnk"),
                target,
                work_dir: folder.clone(),
                ..Shortcut::default()
            }],
            uninstall: vec![Uninstall {
                key: name.into(),
                name: name.into(),
                version: "1.0".into(),
                command: format!("\"{folder}\\uninstall.exe\""),
                location: folder,
                ..Uninstall::default()
            }],
            ..Self::default()
        }
    }

    /// The bytes that go behind the end of a file.
    pub fn trailer(&self) -> Vec<u8> {
        let mut out = serde_json::to_vec(self).expect("a behaviour is plain data");
        let length = u32::try_from(out.len()).expect("a behaviour is short");
        out.extend(length.to_le_bytes());
        out.extend(MARK);
        out
    }

    pub fn append_to(&self, file: &Path) -> io::Result<()> {
        fs::OpenOptions::new()
            .append(true)
            .open(file)?
            .write_all(&self.trailer())
    }

    /// The behaviour at the end of `file`, or before the signature that follows it; None for an ordinary file.
    pub fn read(file: &Path) -> io::Result<Option<Self>> {
        let mut file = fs::File::open(file)?;
        let size = file.metadata()?.len();
        for end in [Some(size), signature_at(&mut file, size)?].into_iter().flatten() {
            if let Some(found) = Self::read_before(&mut file, end)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    fn read_before(file: &mut fs::File, end: u64) -> io::Result<Option<Self>> {
        let Some(tail_at) = end.checked_sub(12) else {
            return Ok(None);
        };
        let mut tail = [0; 12];
        file.seek(SeekFrom::Start(tail_at))?;
        file.read_exact(&mut tail)?;
        let (length, mark) = tail.split_at(4);
        if mark != MARK {
            return Ok(None);
        }
        let length = u64::from(u32::from_le_bytes(length.try_into().expect("four bytes")));
        if length > MAX_JSON.min(tail_at) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the behaviour is longer than the file",
            ));
        }
        file.seek(SeekFrom::Start(tail_at - length))?;
        let mut json = vec![0; length as usize];
        file.read_exact(&mut json)?;
        Ok(Some(serde_json::from_slice(&json)?))
    }
}

/// Where what is signed of a program ends, without the zeros that fill it up.
fn signature_at(file: &mut fs::File, size: u64) -> io::Result<Option<u64>> {
    /// Of the directory that names the signature, from the start of the optional header: 32 bits and 64.
    const DIRECTORY: [(u16, usize); 2] = [(0x10b, 128), (0x20b, 144)];
    let mut head = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    (&*file).take(4096).read_to_end(&mut head)?;
    let u32_at = |at: usize| Some(u32::from_le_bytes(head.get(at..at + 4)?.try_into().ok()?));
    let place = || {
        let optional = u32_at(0x3c).filter(|_| head.starts_with(b"MZ"))? as usize + 24;
        let kind = u16::from_le_bytes(head.get(optional..optional + 2)?.try_into().ok()?);
        let (_, at) = DIRECTORY.iter().find(|(k, _)| *k == kind)?;
        u32_at(optional + at).map(u64::from).filter(|at| (8..size).contains(at))
    };
    let Some(end) = place() else { return Ok(None) };
    let mut last = [0; 8];
    file.seek(SeekFrom::Start(end - 8))?;
    file.read_exact(&mut last)?;
    let zeros = last.iter().rev().take_while(|b| **b == 0).count();
    Ok(Some(end - zeros as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_scenarios_write() {
        let text = r#"{"window":false,"sleep_ms":200,"exit":-1,
            "writes":[{"path":"C:\\P\\p.exe","program":{"window":true}},"C:\\P\\uninstall.exe"],
            "shortcut":{"path":"C:\\P.lnk","target":"C:\\P\\p.exe"},"uninstall":{"key":"P","name":"P"},
            "spawn":[{"sleep_ms":5},{"path":"C:\\P\\p.exe"}]}"#;
        let read: Behaviour = serde_json::from_str(text).unwrap();
        assert_eq!(read.exit, u32::MAX);
        assert_eq!(read.writes[1], "C:\\P\\uninstall.exe".into());
        assert_eq!(read.shortcut.len(), 1);
        assert_eq!(read.spawn[0].behaviour.as_ref().unwrap().sleep_ms, 5);
        assert_eq!(
            (read.spawn[1].path.as_deref(), &read.spawn[1].behaviour),
            (Some("C:\\P\\p.exe"), &None)
        );
        let again: Behaviour = serde_json::from_slice(&serde_json::to_vec(&read).unwrap()).unwrap();
        assert_eq!(again, read);
    }

    #[test]
    fn misspelled_names_are_refused() {
        assert!(serde_json::from_str::<Behaviour>(r#"{"slep_ms":1}"#).is_err());
        assert!(serde_json::from_str::<Behaviour>(r#"{"spawn":[{"slep_ms":1}]}"#).is_err());
        assert!(serde_json::from_str::<Behaviour>(r#"{"exit":4294967296}"#).is_err());
    }

    #[test]
    fn follows_any_file() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("setup.exe");
        fs::write(&file, "MZ and more").unwrap();
        assert_eq!(Behaviour::read(&file).unwrap(), None);
        let behaviour = Behaviour::installs("Fx", Behaviour::hangs());
        behaviour.append_to(&file).unwrap();
        assert_eq!(Behaviour::read(&file).unwrap(), Some(behaviour));
        // Signed afterwards: the signature follows, at a multiple of eight.
        for arch in [oc_model::Arch::X86, oc_model::Arch::X64] {
            let mut program = [crate::Pe::new(arch).build(), Behaviour::exits(7).trailer()].concat();
            program.resize(program.len().next_multiple_of(8), 0);
            let place = 0x98 + if arch == oc_model::Arch::X86 { 128 } else { 144 };
            let end = program.len() as u32;
            program[place..place + 4].copy_from_slice(&end.to_le_bytes());
            program.extend([1; 64]);
            fs::write(&file, program).unwrap();
            assert_eq!(Behaviour::read(&file).unwrap(), Some(Behaviour::exits(7)));
        }
        fs::write(&file, [&u32::MAX.to_le_bytes()[..], MARK].concat()).unwrap();
        assert!(Behaviour::read(&file).is_err());
    }
}
