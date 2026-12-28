//! The few registry values we set. The engine's own `reg` writes them. Those of the user are read back from `user.reg` of a
//! stopped tree.

use crate::{
    io_error,
    links::{self, Font},
};
use oc_bottles::safe_fs;
use oc_model::*;
use std::{io::Read, path::Path};

pub(crate) const LIMIT: u64 = 256 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Data {
    Text(String),
    Number(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Value {
    key: &'static str,
    name: &'static str,
    data: Data,
}

impl Value {
    /// The `reg` command that sets it.
    pub(crate) fn command(&self) -> Vec<String> {
        let (kind, data) = match &self.data {
            Data::Text(text) => ("REG_SZ", text.clone()),
            Data::Number(number) => ("REG_DWORD", number.to_string()),
        };
        [
            r"C:\windows\system32\reg.exe",
            "add",
            self.key,
            "/v",
            self.name,
            "/t",
            kind,
            "/d",
            &data,
            "/f",
        ]
        .map(str::to_owned)
        .into()
    }
}

/// Installers offer the owner's name and may insist on one. Programs look in either place, and 32-bit ones below
/// `Wow6432Node`. It is the same for everybody: the name of the Mac's user is nobody's business.
pub(crate) fn owner() -> [Value; 4] {
    [
        r"HKLM\Software\Microsoft\Windows NT\CurrentVersion",
        r"HKLM\Software\Microsoft\Windows\CurrentVersion",
        r"HKLM\Software\Wow6432Node\Microsoft\Windows NT\CurrentVersion",
        r"HKLM\Software\Wow6432Node\Microsoft\Windows\CurrentVersion",
    ]
    .map(|key| Value {
        key,
        name: "RegisteredOwner",
        data: Data::Text("User".into()),
    })
}

/// What a bottle's user has. `RetinaMode` and `LogPixels` belong together: one without the other gives tiny or huge windows.
pub(crate) fn wanted(high_resolution: bool, helper: &Path) -> Vec<Value> {
    let (retina, dpi) = if high_resolution { ("Y", 192) } else { ("N", 96) };
    let mut values = vec![
        Value {
            key: r"HKCU\Software\Wine\Mac Driver",
            name: "RetinaMode",
            data: Data::Text(retina.into()),
        },
        Value {
            key: r"HKCU\Control Panel\Desktop",
            name: "LogPixels",
            data: Data::Number(dpi),
        },
        Value {
            key: r"HKCU\Software\Wine\WineDbg",
            name: "ShowCrashDialog",
            data: Data::Number(0),
        },
    ];
    match link_command(helper) {
        Some(command) => values.push(Value {
            key: r"HKCU\Software\Wine\WineBrowser",
            name: "Browsers",
            data: Data::Text(command),
        }),
        None => tracing::warn!(helper = %helper.display(), "web links stay off: Wine cannot hold this path"),
    }
    values
}

/// Wine splits the value at commas and keeps at most 255 characters.
fn link_command(helper: &Path) -> Option<String> {
    let command = format!("\"{}\" open-url", helper.to_str()?);
    (!command.contains(',') && command.encode_utf16().count() < 255).then_some(command)
}

/// The values that a stopped tree does not hold yet.
pub(crate) fn missing(tree: &Path, wanted: Vec<Value>) -> Result<Vec<Value>> {
    match safe_fs::read(&tree.join("user.reg"), LIMIT) {
        // The engine makes a new one.
        Err(e) if e.code == Code::NotFound => Ok(wanted),
        bytes => Ok(not_in(&String::from_utf8_lossy(&bytes?), wanted)),
    }
}

/// Does a stopped tree hold what its programs had written to the registry before `oc-runner.exe` left this mark there? It counts
/// its marks, and puts each into both of these files. The server writes a file as a whole, beside the old one, so a mark in it
/// answers for everything before.
pub fn has_saved(tree: &Path, mark: &str) -> Result<bool> {
    for file in ["system.reg", "user.reg"] {
        let text = match safe_fs::read(&tree.join(file), LIMIT) {
            Err(e) if e.code == Code::NotFound => return Ok(false),
            text => text?,
        };
        if !has_mark(&String::from_utf8_lossy(&text), mark) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn has_mark(text: &str, wanted: &str) -> bool {
    let parts = |mark: &str| {
        let (run, count) = mark.split_once('.')?;
        Some((run.to_owned(), count.parse::<u32>().ok()?))
    };
    let own = text
        .lines()
        .skip_while(|line| !line.starts_with(r"[Software\\Wine\\OpenCross]"))
        .skip(1)
        .take_while(|line| !line.starts_with('['));
    let noted = own.filter_map(value).find_map(|(name, data)| match data {
        Some(Data::Text(mark)) if name == "Saved" => parts(&mark),
        _ => None,
    });
    let is_there = |((run, count), (wanted, least)): (_, (String, u32))| run == wanted && count >= least;
    noted.zip(parts(wanted)).is_some_and(is_there)
}

/// The keys in which Windows' programs look for fonts, DirectWrite among them.
const FONTS: [&str; 2] = [
    r"HKEY_LOCAL_MACHINE\Software\Microsoft\Windows NT\CurrentVersion\Fonts",
    r"HKEY_LOCAL_MACHINE\Software\Microsoft\Windows\CurrentVersion\Fonts",
];
/// What Wine itself goes by. It fills the others from here, and never changes an entry that it finds.
const NOTED_FONTS: &str = r"Software\Wine\Fonts\External Fonts";

/// Wine notes a font with the path at the end of its link: one of its own, or one of macOS's when `C:\windows\Fonts` had the
/// link before Wine first saw the font. Neither path is on a drive, so nothing can open the font, and Steam's sign-in window
/// stays empty. This names the links that `links::link_fonts` makes.
pub(crate) fn fonts_file(lost: &[Font]) -> String {
    let mut text = "Windows Registry Editor Version 5.00\n".to_owned();
    let mut section = |key: &str, value: &dyn Fn(&Font) -> String| {
        let lines: String = lost
            .iter()
            .map(|font| format!("\"{}\"={}\n", font.entry(), value(font)))
            .collect();
        text += &format!("\n[{key}]\n{lines}");
    };
    for key in FONTS {
        section(key, &|font| format!("\"{}\"", font.file));
    }
    section(&format!(r"HKEY_CURRENT_USER\{NOTED_FONTS}"), &|_| "-".into());
    text
}

/// Those that a stopped tree has on no drive.
pub(crate) fn lost_fonts(tree: &Path) -> Result<Vec<Font>> {
    match safe_fs::read(&tree.join("user.reg"), LIMIT) {
        Err(e) if e.code == Code::NotFound => Ok(Vec::new()),
        bytes => Ok(lost_in(&String::from_utf8_lossy(&bytes?))),
    }
}

fn lost_in(text: &str) -> Vec<Font> {
    let key = format!("[{}]", NOTED_FONTS.replace('\\', r"\\"));
    let drive = format!(r"{}:\", links::FONTS.0);
    let noted: Vec<_> = text
        .lines()
        .skip_while(|line| !line.starts_with(&key))
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(value)
        .filter(|(_, path)| !matches!(path, Some(Data::Text(path)) if path.starts_with(&drive)))
        .collect();
    let is_noted = |font: &Font| noted.iter().any(|(name, _)| *name == font.entry());
    links::fonts().filter(is_noted).collect()
}

/// `user.reg` holds everything below `HKCU`. The engine never again writes to one without its first line, which
/// is what a power failure may leave. When there is none it makes a new one.
pub(crate) fn remove_damaged(tree: &Path) -> Result<()> {
    const START: &[u8] = b"WINE REGISTRY Version";
    let file = tree.join("user.reg");
    let mut start = Vec::new();
    match safe_fs::open_read(&file) {
        Err(e) if e.code == Code::NotFound => return Ok(()),
        open => open?
            .take(START.len() as u64)
            .read_to_end(&mut start)
            .map_err(|e| io_error("reading user.reg", e))?,
    };
    if start == START {
        return Ok(());
    }
    tracing::warn!(tree = %tree.display(), "user.reg is damaged and starts anew");
    safe_fs::remove(&file)
}

fn not_in(text: &str, mut wanted: Vec<Value>) -> Vec<Value> {
    let mut key = String::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix('[') {
            key = unescape(rest, ']').map_or_else(String::new, |(name, _)| format!("HKCU\\{name}"));
        } else if let Some((name, data)) = value(line) {
            wanted.retain(|v| {
                !(v.key.eq_ignore_ascii_case(&key)
                    && v.name.eq_ignore_ascii_case(&name)
                    && data.as_ref() == Some(&v.data))
            });
        }
    }
    wanted
}

/// One line of a key. The data is None for a kind we never write.
fn value(line: &str) -> Option<(String, Option<Data>)> {
    let (name, rest) = unescape(line.strip_prefix('"')?, '"')?;
    let rest = rest.strip_prefix('=')?;
    let data = if let Some(number) = rest.strip_prefix("dword:") {
        u32::from_str_radix(number.trim_end(), 16).ok().map(Data::Number)
    } else {
        rest.strip_prefix('"')
            .and_then(|text| unescape(text, '"'))
            .map(|(text, _)| Data::Text(text))
    };
    Some((name, data))
}

/// Reads up to `end` and returns what follows it. Wine writes every character above 127 as `\x` and up to four digits.
fn unescape(text: &str, end: char) -> Option<(String, &str)> {
    let mut units = Vec::new();
    let mut chars = text.chars();
    let mut buffer = [0; 2];
    loop {
        match chars.next()? {
            c if c == end => return Some((String::from_utf16_lossy(&units), chars.as_str())),
            '\\' => match chars.next()? {
                'x' => {
                    let rest = chars.as_str();
                    let digits = rest.bytes().take(4).take_while(u8::is_ascii_hexdigit).count();
                    units.push(u16::from_str_radix(&rest[..digits], 16).ok()?);
                    chars = rest[digits..].chars();
                }
                'n' => units.push(u16::from(b'\n')),
                'r' => units.push(u16::from(b'\r')),
                't' => units.push(u16::from(b'\t')),
                c => units.extend_from_slice(c.encode_utf16(&mut buffer)),
            },
            c => units.extend_from_slice(c.encode_utf16(&mut buffer)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const REG: &str = concat!(
        "WINE REGISTRY Version 2\n;; All keys relative to \\\\User\\\\S-1-5-21-0-0-0-1000\n\n",
        "[Control Panel\\\\Desktop] 1798163470\n#time=1dc7f0a1b2c3d4e\n\"LogPixels\"=dword:00000060\n",
        "\"Wallpaper\"=hex(2):43,00,\\\n  3a,00\n\n",
        "[Software\\\\Wine\\\\Mac Driver] 1798163470\n\"RetinaMode\"=\"N\"\n\n",
        "[Software\\\\Wine\\\\WineBrowser] 1798163470\n",
        "\"Browsers\"=\"\\\"/Users/j\\xf6rg/a\\\\b/opencross-helper\\\" open-url\"\n\n",
        "[Software\\\\Wine\\\\WineDbg] 1798163470\n\"ShowCrashDialog\"=dword:00000000\n",
    );

    #[test]
    fn finds_what_is_there() {
        let helper = Path::new("/Users/jörg/a\\b/opencross-helper");
        assert_eq!(not_in(REG, wanted(false, helper)), []);
        let names: Vec<_> = not_in(REG, wanted(true, helper)).iter().map(|v| v.name).collect();
        assert_eq!(names, ["RetinaMode", "LogPixels"]);
        let other = not_in(REG, wanted(false, Path::new("/other/helper")));
        assert_eq!(other.iter().map(|v| v.name).collect::<Vec<_>>(), ["Browsers"]);
        assert_eq!(not_in("", wanted(false, helper)).len(), 4);
    }

    #[test]
    fn sees_fonts_on_no_drive_only_where_wine_goes_by_them() {
        let noted = |name: &str, path: &str| {
            format!(
                "{REG}\n[Software\\\\Wine\\\\Fonts\\\\External Fonts] 1\n#time=1\n\"Al Nile (TrueType)\"=\"Y:\\\\a.ttc\"\n\"{name}\"=\"{path}\"\n"
            )
        };
        let lost = |text: &str| lost_in(text).iter().map(|f| f.file).collect::<Vec<_>>();
        let engines = r"\\??\\unix\\a\\marlett.ttf";
        assert_eq!(lost(&noted("Marlett (TrueType)", engines)), ["marlett.ttf"]);
        assert_eq!(lost(&noted("Symbols (TrueType)", engines)), ["uno-fluentui-assets.ttf"]);
        let macs = r"Z:\\System\\Library\\Fonts\\Supplemental\\Tahoma Bold.ttf";
        assert_eq!(lost(&noted("Tahoma Bold (TrueType)", macs)), ["tahomabd.ttf"]);
        assert_eq!(
            lost(&noted("Tahoma Bold (TrueType)", r"Y:\\Supplemental\\Tahoma Bold.ttf")),
            [""; 0]
        );
        // One of the person's own is not ours to change.
        assert_eq!(lost(&noted("Symbola (TrueType)", macs)), [""; 0]);
        assert_eq!(lost(REG), [""; 0]);
        let elsewhere = format!(
            "{}\n[Elsewhere] 1\n\"Marlett (TrueType)\"=\"{engines}\"\n",
            noted("x", "x")
        );
        assert_eq!(lost(&elsewhere), [""; 0]);
    }

    #[test]
    fn names_a_font_by_its_link() {
        let tahoma = links::fonts().find(|f| f.file == "tahoma.ttf").unwrap();
        let text = fonts_file(&[tahoma]);
        assert_eq!(text.matches("\"Tahoma (TrueType)\"=\"tahoma.ttf\"\n").count(), 2);
        assert!(
            text.ends_with("[HKEY_CURRENT_USER\\Software\\Wine\\Fonts\\External Fonts]\n\"Tahoma (TrueType)\"=-\n"),
            "{text}"
        );
    }

    #[test]
    fn a_damaged_file_goes_and_a_good_one_stays() {
        let dir = tempfile::TempDir::new().unwrap();
        let tree = dir.path().canonicalize().unwrap();
        let file = tree.join("user.reg");
        for damaged in ["", "\0\0\0\0", "WINE REG"] {
            std::fs::write(&file, damaged).unwrap();
            remove_damaged(&tree).unwrap();
            assert!(!file.exists(), "{damaged:?}");
        }
        remove_damaged(&tree).unwrap();
        assert_eq!(missing(&tree, wanted(false, Path::new("/h"))).unwrap().len(), 4);
        std::fs::write(&file, REG).unwrap();
        remove_damaged(&tree).unwrap();
        assert!(file.exists());
    }

    #[test]
    fn a_mark_answers_for_what_came_before_it() {
        let with =
            |mark: &str| format!("{REG}\n[Software\\\\Wine\\\\OpenCross] 1\n#time=1\n\"Saved\"=\"{mark}\"\n\n[Z] 1\n");
        assert!(has_mark(&with("1dc7f.4"), "1dc7f.4") && has_mark(&with("1dc7f.10"), "1dc7f.4"));
        for (there, wanted) in [
            ("1dc7f.3", "1dc7f.4"),
            ("1dc7e.9", "1dc7f.4"),
            ("", "1dc7f.1"),
            ("1dc7f.4", ""),
        ] {
            assert!(!has_mark(&with(there), wanted), "{there:?} {wanted:?}");
        }
        let elsewhere = "[Software\\\\Other] 1\n\"Saved\"=\"1dc7f.4\"\n";
        assert!(!has_mark(elsewhere, "1dc7f.4") && !has_mark(REG, "1dc7f.4"));

        let dir = tempfile::TempDir::new().unwrap();
        let tree = dir.path().canonicalize().unwrap();
        std::fs::write(tree.join("system.reg"), with("a.2")).unwrap();
        assert!(!has_saved(&tree, "a.2").unwrap(), "the user's part is missing");
        std::fs::write(tree.join("user.reg"), with("a.1")).unwrap();
        assert!(!has_saved(&tree, "a.2").unwrap(), "the user's part is older");
        std::fs::write(tree.join("user.reg"), with("a.2")).unwrap();
        assert!(has_saved(&tree, "a.2").unwrap());
    }

    #[test]
    fn a_value_in_another_key_does_not_count() {
        let text = "[Elsewhere] 1\n\"RetinaMode\"=\"N\"\n\"LogPixels\"=dword:00000060\n";
        assert_eq!(not_in(text, wanted(false, Path::new("/h"))).len(), 4);
    }

    #[test]
    fn commands() {
        let commands: Vec<_> = wanted(true, Path::new("/a b/h"))
            .iter()
            .map(|v| v.command().join("|"))
            .collect();
        assert_eq!(
            commands,
            [
                r"C:\windows\system32\reg.exe|add|HKCU\Software\Wine\Mac Driver|/v|RetinaMode|/t|REG_SZ|/d|Y|/f",
                r"C:\windows\system32\reg.exe|add|HKCU\Control Panel\Desktop|/v|LogPixels|/t|REG_DWORD|/d|192|/f",
                r"C:\windows\system32\reg.exe|add|HKCU\Software\Wine\WineDbg|/v|ShowCrashDialog|/t|REG_DWORD|/d|0|/f",
                r#"C:\windows\system32\reg.exe|add|HKCU\Software\Wine\WineBrowser|/v|Browsers|/t|REG_SZ|/d|"/a b/h" open-url|/f"#,
            ]
        );
    }

    #[test]
    fn links_need_a_path_wine_can_hold() {
        assert_eq!(wanted(false, Path::new("/a,b/helper")).len(), 3);
        assert_eq!(wanted(false, Path::new(&format!("/{}", "x".repeat(250)))).len(), 3);
    }

    proptest! {
        #[test]
        fn never_panics(text in ".*", end in any::<char>()) {
            let _ = unescape(&text, end);
            not_in(&format!("[{text}\n\"{text}\n\"a\"={text}"), wanted(true, Path::new("/h")));
        }
    }
}
