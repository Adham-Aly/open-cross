use std::path::{Component, Path};

/// Characters of a line in a report.
const LINE: usize = 400;
/// And in a whole log, where the end of a long line can matter.
const LOG_LINE: usize = 4000;

/// Makes text fit to be shown to others.
pub struct Cleaner {
    /// In lower case: the person's short name and the names of this Mac.
    names: Vec<String>,
}

impl Cleaner {
    /// `file`: anything of ours in the person's home folder, whose name is the person's short name.
    pub fn new(file: &Path) -> Self {
        let person = match file.components().collect::<Vec<_>>()[..] {
            [
                Component::RootDir,
                Component::Normal(users),
                Component::Normal(name),
                ..,
            ] if users == "Users" => name.to_string_lossy().into_owned(),
            _ => String::new(),
        };
        Self::with_names(&person, &rustix::system::uname().nodename().to_string_lossy())
    }

    pub fn with_names(person: &str, mac: &str) -> Self {
        // Without `.local` or the name of a network.
        let mac = mac.split('.').next().unwrap_or_default();
        // Windows programs see at most 15 characters of it.
        let short: String = mac.chars().take(15).collect();
        let mut names: Vec<_> = [mac, &short, person].map(str::to_ascii_lowercase).into();
        // Every Windows program's user is called `user`, and a Mac without a network `localhost` or `Mac`.
        names.retain(|n| n.len() >= 2 && !["user", "localhost", "mac"].contains(&&**n));
        Self { names }
    }

    /// One line: no control characters but tabs, no name of a person or a Mac, no passwords, not too long.
    pub fn clean(&self, line: &str) -> String {
        self.clean_to(line, LINE)
    }
    /// The same for a line of a whole log.
    pub fn clean_long(&self, line: &str) -> String {
        self.clean_to(line, LOG_LINE)
    }

    fn clean_to(&self, line: &str, most: usize) -> String {
        let enough = line.chars().filter(|c| !c.is_control() || *c == '\t').take(most * 4);
        let mut line = self.without_names(&without_addresses(&without_secrets(&without_homes(
            &enough.collect::<String>(),
        ))));
        if let Some((end, _)) = line.char_indices().nth(most) {
            line.truncate(end);
            line.push('…');
        }
        line
    }

    fn without_names(&self, line: &str) -> String {
        let mut line = line.to_owned();
        for name in &self.names {
            let lower = line.to_ascii_lowercase(); // the same length, so positions fit both
            let mut out = String::new();
            let mut at = 0;
            for (found, _) in lower.match_indices(name.as_str()) {
                let end = found + name.len();
                let within_word =
                    lower[..found].ends_with(char::is_alphanumeric) || lower[end..].starts_with(char::is_alphanumeric);
                // Very short names are parts of many words.
                if name.len() < 4 && within_word {
                    continue;
                }
                out += &line[at..found];
                out.push('…');
                at = end;
            }
            line = out + &line[at..];
        }
        line
    }
}

/// `/Users/anna/x` becomes `~/x`, with one or more `\` as well. `C:\users\user` is every program's Windows home: it stays.
fn without_homes(line: &str) -> String {
    let separator = |c: char| c == '/' || c == '\\';
    let mut out = String::new();
    let mut rest = line;
    // Some programs write every path in lower or upper case.
    while let Some(at) = rest.to_ascii_lowercase().find("users") {
        let (before, tail) = rest.split_at(at);
        let tail = &tail["Users".len()..];
        let folder = before.trim_end_matches(separator);
        let name = tail.trim_start_matches(separator);
        let is_path = folder.len() < before.len() && name.len() < tail.len();
        let mut end = name
            .find(|c| separator(c) || "\"'<>|:;,)]".contains(c))
            .unwrap_or(name.len());
        // A name has a space only on Windows, and there we can tell only when the path goes on.
        if tail.starts_with('/') || !name[end..].starts_with(separator) {
            end = name[..end].find(' ').unwrap_or(end);
        }
        let (name, after) = name.split_at(end);
        let nobody = ["", "shared", "public"].iter().any(|n| name.eq_ignore_ascii_case(n))
            || (tail.starts_with('\\') && name.eq_ignore_ascii_case("user"));
        if is_path && !nobody {
            out.push_str(folder);
            out.push('~');
            rest = after;
        } else {
            out.push_str(&rest[..at + "Users".len()]);
            rest = tail;
        }
    }
    out + rest
}

/// Hides e-mail addresses. Names of functions such as `??0CString@@QAE@XZ` and `_probe@4.dll` stay.
fn without_addresses(line: &str) -> String {
    let mut out = String::new();
    for word in line.split_inclusive(|c: char| !(c.is_alphanumeric() || "@._%+-".contains(c))) {
        let end = word.trim_end_matches(|c: char| !c.is_alphanumeric()).len();
        let is_address = word[..end].split_once('@').is_some_and(|(person, place)| {
            !person.is_empty()
                && !place.contains('@')
                && place.rsplit_once('.').is_some_and(|(name, last)| {
                    !name.is_empty()
                        && last.len() >= 2
                        && last.bytes().all(|b| b.is_ascii_alphabetic())
                        && !["dll", "exe"].iter().any(|e| last.eq_ignore_ascii_case(e))
                })
        });
        if is_address {
            out.push('…');
            out.push_str(&word[end..]);
        } else {
            out.push_str(word);
        }
    }
    out
}

/// Hides what follows words like `token=`, and in web addresses the user's name and everything after `?`.
fn without_secrets(line: &str) -> String {
    const WORDS: [&str; 9] = [
        "password",
        "passwd",
        "pwd",
        "token",
        "secret",
        "apikey",
        "api_key",
        "sessionid",
        "auth",
    ];
    let until = |text: &str, stop: &str| text.find(|c| stop.contains(c)).unwrap_or(text.len());
    let lower = line.to_ascii_lowercase(); // the same length, so positions fit both
    let mut out = String::new();
    let mut at = 0;
    while let Some(c) = line[at..].chars().next() {
        let rest = &lower[at..];
        if let Some(address) = rest.strip_prefix("://") {
            let address = &address[..until(address, " \"'<>")];
            let host = &address[..until(address, "/?")];
            let start = at + "://".len();
            let shown = start + host.rfind('@').map_or(0, |i| i + 1);
            let end = start + until(address, "?");
            out.push_str("://");
            out.push_str(&line[shown..end]);
            at = start + address.len();
            if end < at {
                out.push_str("?…");
            }
        } else if let Some(word) = WORDS.iter().find(|w| rest.starts_with(**w)) {
            let name = word.len()
                + rest[word.len()..]
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || b"_-".contains(b))
                    .count();
            let value = rest[name..].trim_start_matches([' ', '"', '\'']);
            let length = match value.chars().next() {
                Some('=') => Some(until(value, " \"'&;,")),
                Some(':') => Some(value.len()),
                _ => None,
            };
            out.push_str(&line[at..at + name]);
            at += name;
            if let Some(length) = length {
                out.push_str("=…");
                at = lower.len() - value.len() + length;
            }
        } else {
            out.push(c);
            at += c.len_utf8();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn clean(line: &str) -> String {
        Cleaner { names: vec![] }.clean(line)
    }

    #[test]
    fn names_are_hidden_wherever_they_are() {
        let cleaner = Cleaner::with_names("anna", "Annas-MacBook-Pro.local");
        for (line, expected) in [
            ("err: user Anna, host ANNAS-MACBOOK-PRO", "err: user …, host …"),
            ("COMPUTERNAME=ANNAS-MACBOOK-P not found", "COMPUTERNAME=… not found"),
            (
                "file%3A%2F%2FUsers%2Fanna%2Fx not found",
                "file%3A%2F%2FUsers%2F…%2Fx not found",
            ),
            (r"C:\users\user\x not found", r"C:\users\user\x not found"),
        ] {
            assert_eq!(cleaner.clean(line), expected);
        }
        let short = Cleaner::with_names("jo", "localhost");
        assert_eq!(short.clean("err: Jo has no job"), "err: … has no job");
        assert_eq!(Cleaner::with_names("", "").clean("a b"), "a b");
    }

    #[test]
    fn the_persons_name_comes_from_the_path() {
        let cleaner = Cleaner::new(Path::new("/Users/anna/Library/logs/1.log"));
        assert_eq!(cleaner.clean("hello anna"), "hello …");
        let elsewhere = Cleaner::new(Path::new("/private/x/anna"));
        assert_eq!(elsewhere.clean("hello anna"), "hello anna");
    }

    #[test]
    fn a_name_at_the_cut_does_not_stay() {
        let line = format!("{}/Users/annabelle/x", "x".repeat(LINE - 10));
        assert!(!clean(&line).contains("ann"));
    }

    #[test]
    fn homes_become_a_tilde() {
        for (line, expected) in [
            ("/Users/anna/OpenCross/x not found", "~/OpenCross/x not found"),
            ("/Users/anna not found", "~ not found"),
            ("from file:///Users/anna/a and '/Users/ben'", "from file:~/a and '~'"),
            (r#"L"\\??\\unix\\Users\\anna\\x""#, r#"L"\\??\\unix~\\x""#),
            (r"D:\Users\Anna Lee\x", r"D:~\x"),
            (r"C:\users\user\Documents", r"C:\users\user\Documents"),
            (r"C:\Users\user\Documents", r"C:\Users\user\Documents"),
            ("/Users/Shared/x", "/Users/Shared/x"),
            ("/Users/", "/Users/"),
            (r"z:\users\anna\x and Z:\USERS\ANNA", r"z:~\x and Z:~"),
            (
                r"c:\USERS\USER\x and C:\users\Public",
                r"c:\USERS\USER\x and C:\users\Public",
            ),
            ("3 Users/minute, Users", "3 Users/minute, Users"),
        ] {
            assert_eq!(clean(line), expected);
        }
    }

    #[test]
    fn secrets_are_hidden() {
        for (line, expected) in [
            ("err: password=abc, user=x", "err: password=…, user=x"),
            ("err: Access_Token = \"abc\" bad", "err: Access_Token=… \"abc\" bad"),
            ("Authorization: Bearer abc def", "Authorization=…"),
            ("{\"secret\":\"abc\"}", "{\"secret=…"),
            ("https://a.b/c?key=1&x=2 not found", "https://a.b/c?… not found"),
            ("http://me:pw@a.b/c not found", "http://a.b/c not found"),
            ("err:token not valid", "err:token not valid"),
            ("err: <anna.lee@mail.example.org>, not found", "err: <…>, not found"),
            ("anna@example.org not found.", "… not found."),
            (
                "err: ??0CString@@QAE@XZ in _probe@4.dll",
                "err: ??0CString@@QAE@XZ in _probe@4.dll",
            ),
            ("mfc42.dll.6883@8 not found", "mfc42.dll.6883@8 not found"),
        ] {
            assert_eq!(clean(line), expected);
        }
    }

    #[test]
    fn long_lines_are_cut() {
        assert_eq!(clean(&"ü".repeat(1000)).chars().count(), LINE + 1);
    }

    proptest! {
        #[test]
        fn works_on_any_text(line in ".{0,200}", name in "[a-z]{8,12}") {
            clean(&line);
            let text = clean(&format!("{line} /Users/{name}/x token={name} x"));
            prop_assert!(line.contains(&name) || !text.contains(&name));
        }
    }
}
