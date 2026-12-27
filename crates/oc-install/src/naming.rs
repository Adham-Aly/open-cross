//! Names of programs and shortcuts: which one is the program itself, which are its uninstaller, manual or website.

/// Lower-case words. Versions, kinds of processor and punctuation say nothing about the product.
fn words(name: &str) -> Vec<String> {
    const NOISE: [&str; 13] = [
        "x64", "x86", "amd64", "arm64", "win32", "win64", "bit", "32bit", "64bit", "the", "for", "windows", "version",
    ];
    let lower = name.to_lowercase();
    lower
        .split(|c: char| !c.is_alphanumeric() && c != '+' && c != '#')
        .filter(|w| !w.is_empty() && !NOISE.contains(w))
        .filter(|w| !w.strip_prefix('v').unwrap_or(w).chars().all(|c| c.is_ascii_digit()))
        .map(String::from)
        .collect()
}

/// The same program under another version number?
pub(crate) fn same_product(a: &str, b: &str) -> bool {
    let (a, b) = (words(a), words(b));
    !a.is_empty() && a == b
}

/// How well a shortcut's name fits the product, from 0 to 100.
pub(crate) fn likeness(name: &str, product: &str) -> u32 {
    let (name, product) = (words(name), words(product));
    if name.is_empty() || product.is_empty() {
        return 0;
    }
    if name.concat() == product.concat() {
        return 100;
    }
    let shared = name.iter().filter(|w| product.contains(w)).count();
    // Both ways, so that "App" fits "App" better than "App Safe Mode" does.
    (shared * 2 * 90 / (name.len() + product.len())) as u32
}

/// Does a file or shortcut name belong to something other than the program: uninstaller, manual, website and so on?
/// A word that is part of the product's own name does not count against it.
pub(crate) fn is_side_matter(name: &str, product: &str) -> bool {
    /// Whole words.
    const WORDS: [&str; 34] = [
        "help",
        "readme",
        "manual",
        "documentation",
        "docs",
        "faq",
        "license",
        "licence",
        "changelog",
        "changes",
        "website",
        "homepage",
        "web",
        "online",
        "support",
        "forum",
        "register",
        "registration",
        "donate",
        "feedback",
        "eula",
        "credits",
        "tutorial",
        "guide",
        "hilfe",
        "handbuch",
        "anleitung",
        "lizenz",
        "aide",
        "ayuda",
        "remove",
        "redist",
        "redistributable",
        "crashpad",
    ];
    /// Beginnings of words, for names like `unins000` and `UninstallTool`.
    const STARTS: [&str; 9] = [
        "uninst",
        "unins",
        "deinst",
        "désinst",
        "desinst",
        "vcredist",
        "dxsetup",
        "crashreport",
        "crashhandler",
    ];
    /// Several words.
    const PHRASES: [&str; 9] = [
        "read me",
        "release notes",
        "web site",
        "home page",
        "on the web",
        "user guide",
        "what s new",
        "whats new",
        "report a bug",
    ];
    let own = words(product);
    let named = words(name);
    let text = named.join(" ");
    named
        .iter()
        .filter(|w| !own.contains(w))
        .any(|w| WORDS.contains(&w.as_str()) || STARTS.iter().any(|s| w.starts_with(s)) || w.ends_with("uninstaller"))
        || PHRASES.iter().any(|p| text.contains(p) && !own.join(" ").contains(p))
}

/// Is this the file of an installer or updater that is still at work, by its name?
pub(crate) fn is_setup_program(file_name: &str) -> bool {
    let name = file_name.to_lowercase();
    ["setup", "install", "unins", "update", "msiexec", "redist", "patch"]
        .iter()
        .any(|part| name.contains(part))
}

/// "7-Zip 26.00 (x64)" is called "7-Zip".
pub(crate) fn without_version(name: &str) -> String {
    let mut name = name.trim();
    loop {
        let before = name;
        if let Some((front, _)) = name.strip_suffix(')').and_then(|n| n.rsplit_once('(')) {
            name = front.trim_end();
        }
        if let Some((front, last)) = name.rsplit_once(' ') {
            let last = last.to_lowercase();
            let number = last.strip_prefix('v').unwrap_or(&last);
            // One number alone is often part of a name: "Portal 2", "Civilization 6".
            let version =
                number.contains('.') && number.chars().all(|c| c.is_ascii_digit() || c == '.') && number.len() > 1;
            if version || ["version", "x64", "x86", "-", "64-bit", "32-bit"].contains(&last.as_str()) {
                name = front.trim_end();
            }
        }
        if name.is_empty() {
            return before.to_owned();
        }
        if name == before {
            return name.to_owned();
        }
    }
}

/// `C:\Game` of `C:\Game\game.exe`; empty for a name alone.
pub(crate) fn folder_of(windows: &str) -> &str {
    windows.rsplit_once('\\').map_or("", |(folder, _)| folder)
}

/// `game.exe` of `C:\Game\game.exe`.
pub(crate) fn file_of(windows: &str) -> &str {
    windows.rsplit(['\\', '/']).next().unwrap_or(windows)
}

/// The name without `.exe` or `.lnk`.
pub(crate) fn stem(file: &str) -> &str {
    match file.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => file,
    }
}

pub(crate) fn same_text(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_matter() {
        for name in [
            "Uninstall 7-Zip",
            "unins000",
            "UninstallTool",
            "7-Zip Help",
            "Read Me",
            "README",
            "VLC media player - Documentation",
            "Release notes",
            "Audacity Website",
            "Notepad++ deinstallieren",
            "Désinstaller Notepad++",
            "User Guide",
            "vcredist_x64",
        ] {
            assert!(is_side_matter(name, "Audacity"), "{name}");
        }
        for name in [
            "7-Zip File Manager",
            "Helper Tool",
            "Notepad++",
            "Webcam Studio",
            "LibreOffice Writer",
            "Removed",
            "Game",
        ] {
            assert!(!is_side_matter(name, "Audacity"), "{name}");
        }
        assert!(!is_side_matter("Revo Uninstaller", "Revo Uninstaller 2.5"));
        assert!(is_side_matter("Uninstall Revo Uninstaller", "Revo Uninstaller"));
        assert!(!is_side_matter("Help & Manual", "Help & Manual 9"));
    }

    #[test]
    fn best_name() {
        let fits = |name| likeness(name, "VLC media player 3.0.24 (64-bit)");
        assert_eq!(fits("VLC media player"), 100);
        assert!(fits("VLC media player") > fits("VLC media player skinned"));
        assert!(fits("VLC media player skinned") > fits("Calculator"));
        assert_eq!(likeness("", "x"), 0);
        assert_eq!(likeness("NotePad", "Note Pad"), 100);
    }

    #[test]
    fn versions() {
        for (long, short) in [
            ("7-Zip 26.00 (x64)", "7-Zip"),
            ("Python 3.15.3 (64-bit)", "Python"),
            ("Portal 2", "Portal 2"),
            ("Game v1.2", "Game"),
            ("Inkscape version 1.4", "Inkscape"),
            ("(x64)", "(x64)"),
            ("1.0", "1.0"),
        ] {
            assert_eq!(without_version(long), short);
        }
        assert!(same_product("App 1.0", "App 2.1"));
        assert!(!same_product("App", "App Tool"));
        assert!(!same_product("1.0", "2.0"));
        assert_eq!(stem("a.b.exe"), "a.b");
        assert_eq!(file_of(r"C:\x\y.exe"), "y.exe");
    }
}
