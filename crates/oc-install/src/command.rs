//! Windows command lines: quoting by the rules of Microsoft's C library, and what each kind of installer is told.

use oc_model::{Code, InstallerFamily, OcError};

/// Where installers that can tell what they do write it.
pub(crate) const INSTALLER_LOG: &str = r"C:\opencross\installer.log";

/// One argument, quoted only when it has to be.
fn quote(arg: &str, out: &mut String) {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\u{b}', '"']) {
        out.push_str(arg);
        return;
    }
    out.push('"');
    let mut slashes = 0;
    for c in arg.chars() {
        if c == '"' {
            // Backslashes before a quote count double, and one more keeps the quote itself.
            out.extend(std::iter::repeat_n('\\', slashes + 1));
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes));
    out.push('"');
}

/// A command line from which a Windows program reads exactly `args`.
pub fn join<S: AsRef<str>>(args: &[S]) -> String {
    let mut line = String::new();
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            line.push(' ');
        }
        quote(arg.as_ref(), &mut line);
    }
    line
}

/// The arguments in the text of a shortcut, which has no program name in front.
pub fn split(text: &str) -> Vec<String> {
    let blank = |c: &char| matches!(c, ' ' | '\t');
    let mut args = Vec::new();
    let mut chars = text.chars().peekable();
    loop {
        while chars.next_if(blank).is_some() {}
        if chars.peek().is_none() {
            return args;
        }
        let (mut arg, mut inside) = (String::new(), false);
        while let Some(c) = chars.next_if(|c| inside || !blank(c)) {
            match c {
                '\\' => {
                    let mut slashes = 1;
                    while chars.next_if_eq(&'\\').is_some() {
                        slashes += 1;
                    }
                    let quoted = chars.peek() == Some(&'"');
                    arg.extend(std::iter::repeat_n('\\', if quoted { slashes / 2 } else { slashes }));
                    if quoted && slashes % 2 == 1 {
                        arg.push('"');
                        chars.next();
                    }
                }
                '"' if inside && chars.next_if_eq(&'"').is_some() => arg.push('"'),
                '"' => inside = !inside,
                c => arg.push(c),
            }
        }
        args.push(arg);
    }
}

/// Can this kind work without its windows?
pub(crate) fn can_be_silent(family: Option<InstallerFamily>) -> bool {
    family.is_some_and(InstallerFamily::can_be_silent)
}

/// How to run the installer at the Windows path `file`.
pub(crate) fn installer(family: Option<InstallerFamily>, file: &str, silent: bool) -> String {
    use InstallerFamily::{Burn, Inno, Msi, Nsis};
    let mut line = String::new();
    if family == Some(Msi) {
        line.push_str("msiexec /i ");
    }
    // Always in quotes: old installers look for them. A file name never holds one.
    line.extend(["\"", file, "\""]);
    line.push_str(match family {
        Some(Msi) if silent => " /quiet /norestart",
        Some(Nsis) if silent => " /S",
        Some(Inno) if silent => " /SP- /VERYSILENT /SUPPRESSMSGBOXES /NORESTART",
        Some(Burn) if silent => " /quiet /norestart",
        _ => "",
    });
    match family {
        Some(Msi) => line.extend([" /l*v ", INSTALLER_LOG]),
        Some(Inno) => line.extend([" /LOG=", INSTALLER_LOG]),
        _ => {}
    }
    line
}

/// Did the person close the installer? Windows has two codes for it; the families below have their own, which mean it
/// only when there was a window to close.
pub(crate) fn is_cancelled(exit: u32, family: Option<InstallerFamily>, silent: bool) -> bool {
    match exit {
        1602 | 1223 => true,
        1 => !silent && family == Some(InstallerFamily::Nsis),
        2 | 5 => !silent && family == Some(InstallerFamily::Inno),
        _ => false,
    }
}

pub(crate) fn wants_restart(exit: Option<u32>) -> bool {
    matches!(exit, Some(1641 | 3010))
}

pub(crate) fn is_success(exit: Option<u32>) -> bool {
    exit == Some(0) || wants_restart(exit)
}

/// Another version is there already.
pub(crate) const OTHER_VERSION: u32 = 1638;

/// Codes that Windows writes in hexadecimal are easier to look up that way.
pub(crate) fn installer_failed(exit: Option<u32>) -> OcError {
    let error = OcError::new(Code::InstallerFailed, format!("the installer ended with {exit:?}"));
    match exit {
        Some(code) if code >= 0x8000_0000 => error.with("exit", format!("0x{code:08X}")),
        Some(code) => error.with("exit", code.to_string()),
        None => error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn quoting() {
        let is = |args: &[&str], line: &str| assert_eq!(join(args), line);
        is(&["C:\\a b\\c.exe", "/S"], r#""C:\a b\c.exe" /S"#);
        is(&["", "a\"b", r"c\", r"d e\"], r#""" "a\"b" c\ "d e\\""#);
        is(&[r#"\""#], r#""\\\"""#);
        assert_eq!(
            split(r#" "a b"c \\d  "e\\" "f\"g" "" "h""i""#),
            ["a bc", r"\\d", r"e\", "f\"g", "", "h\"i"]
        );
        assert_eq!(split("  "), Vec::<String>::new());
    }

    #[test]
    fn installers() {
        use InstallerFamily::*;
        let line = |family, silent| installer(family, r"D:\my setup.exe", silent);
        assert_eq!(line(Some(Nsis), true), r#""D:\my setup.exe" /S"#);
        assert_eq!(
            line(Some(Inno), true),
            r#""D:\my setup.exe" /SP- /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /LOG=C:\opencross\installer.log"#
        );
        assert_eq!(line(Some(Burn), true), r#""D:\my setup.exe" /quiet /norestart"#);
        assert_eq!(line(Some(InstallShield), true), r#""D:\my setup.exe""#);
        assert_eq!(line(None, false), r#""D:\my setup.exe""#);
        let msi = |silent| installer(Some(Msi), r"D:\x.msi", silent);
        assert_eq!(
            msi(true),
            r#"msiexec /i "D:\x.msi" /quiet /norestart /l*v C:\opencross\installer.log"#
        );
        assert_eq!(msi(false), r#"msiexec /i "D:\x.msi" /l*v C:\opencross\installer.log"#);
    }

    #[test]
    fn exit_codes() {
        for code in [0, 1641, 3010] {
            assert!(is_success(Some(code)));
        }
        assert!(!is_success(None) && !is_success(Some(1)) && !is_success(Some(OTHER_VERSION)));
        assert!(!wants_restart(Some(0)));
        assert!(is_cancelled(1602, None, true) && is_cancelled(1223, None, false));
        assert!(is_cancelled(2, Some(InstallerFamily::Inno), false));
        assert!(!is_cancelled(2, Some(InstallerFamily::Inno), true));
        assert!(!is_cancelled(1, Some(InstallerFamily::Msi), false));
    }

    proptest! {
        #[test]
        fn every_argument_arrives(args in proptest::collection::vec(any::<String>(), 0..6)) {
            prop_assert_eq!(split(&join(&args)), args);
        }
        #[test]
        fn any_text_splits(text in any::<String>()) {
            split(&text);
        }
    }
}
