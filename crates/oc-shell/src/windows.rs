//! Windows path conventions that several formats share.

/// Which half of Windows a text belongs to: 32-bit programs see other program folders under the same names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Bits64,
    Bits32,
}

/// The variables every bottle has, as the engine reports them to its programs.
fn variable(name: &str, view: View) -> Option<&'static str> {
    let programs = ["C:\\Program Files", "C:\\Program Files (x86)"];
    let common = [
        "C:\\Program Files\\Common Files",
        "C:\\Program Files (x86)\\Common Files",
    ];
    Some(match name.to_ascii_lowercase().as_str() {
        "programfiles" => programs[view as usize],
        "programfiles(x86)" => programs[1],
        "programw6432" => programs[0],
        "commonprogramfiles" => common[view as usize],
        "commonprogramfiles(x86)" => common[1],
        "commonprogramw6432" => common[0],
        "systemroot" | "windir" => "C:\\windows",
        "systemdrive" | "homedrive" => "C:",
        "programdata" | "allusersprofile" => "C:\\ProgramData",
        "public" => "C:\\users\\Public",
        "userprofile" => "C:\\users\\user",
        "homepath" => "\\users\\user",
        "username" => "user",
        "appdata" => "C:\\users\\user\\AppData\\Roaming",
        "localappdata" => "C:\\users\\user\\AppData\\Local",
        "temp" | "tmp" => "C:\\users\\user\\AppData\\Local\\Temp",
        "comspec" => "C:\\windows\\system32\\cmd.exe",
        _ => return None,
    })
}

/// Replaces `%name%`. As on Windows, unknown names and single percent signs stay as they are.
pub fn expand(text: &str, view: View) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        match after
            .split_once('%')
            .and_then(|(name, tail)| Some((variable(name, view)?, tail)))
        {
            Some((value, tail)) => {
                out.push_str(value);
                rest = tail;
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out + rest
}

/// `C:\…`, and more than the drive alone.
pub fn is_full_path(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', b'\\', _, ..] if letter.is_ascii_alphabetic())
}

/// Splits `"C:\Program\x.exe",-101`, the way Windows writes where an icon is, into the file and the number for
/// [`icon_from`](crate::icon_from). Without a number it is 0.
pub fn icon_location(text: &str) -> (String, i32) {
    let text = text.trim();
    let (file, index) = match text.rsplit_once(',') {
        Some((file, number)) => match number.trim().parse() {
            Ok(index) => (file, index),
            Err(_) => (text, 0),
        },
        None => (text, 0),
    };
    (file.trim().trim_matches('"').to_owned(), index)
}

/// Names compare without case, in keys, values and paths.
pub fn same_name(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || (!(a.is_ascii() && b.is_ascii()) && a.to_lowercase() == b.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn variables() {
        let both = |text| (expand(text, View::Bits64), expand(text, View::Bits32));
        assert_eq!(
            both("%ProgramFiles%\\X"),
            ("C:\\Program Files\\X".into(), "C:\\Program Files (x86)\\X".into())
        );
        assert_eq!(both("%PROGRAMFILES(X86)%").0, "C:\\Program Files (x86)");
        assert_eq!(
            both("100% %nothing% %%windir%\\x%").0,
            "100% %nothing% %C:\\windows\\x%"
        );
        assert_eq!(both("%SystemDrive%%HomePath%").0, "C:\\users\\user");
    }

    #[test]
    fn icon_locations() {
        let is = |text, file: &str, index| assert_eq!(icon_location(text), (file.to_owned(), index), "{text}");
        is("C:\\a\\b.exe,0", "C:\\a\\b.exe", 0);
        is("\"C:\\a b\\c.exe\",-101", "C:\\a b\\c.exe", -101);
        is("\"C:\\a b\\c.exe,2\"", "C:\\a b\\c.exe,2", 0);
        is(" C:\\one, two.ico ", "C:\\one, two.ico", 0);
        is("C:\\x.exe,99999999999", "C:\\x.exe,99999999999", 0);
        is("", "", 0);
    }

    proptest! {
        #[test]
        fn any_text(text in any::<String>()) {
            expand(&text, View::Bits32);
            icon_location(&text);
        }
        #[test]
        fn text_without_percent_is_kept(text in "[^%]*") {
            prop_assert_eq!(expand(&text, View::Bits64), text);
        }
    }
}
