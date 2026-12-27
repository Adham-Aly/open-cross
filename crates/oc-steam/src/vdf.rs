//! Valve's text format, used by `.vdf` and `.acf` files: `"key" "value"` and `"key" { … }`.

/// Real files nest five deep.
const DEPTH: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Map(Map),
}
impl Value {
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(t) => Some(t),
            Self::Map(_) => None,
        }
    }
    pub fn as_map(&self) -> Option<&Map> {
        match self {
            Self::Map(m) => Some(m),
            Self::Text(_) => None,
        }
    }
}

/// In the order of the file. Keys differ in case between versions of Steam, so looking one up ignores it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Map(Vec<(String, Value)>);
impl Map {
    pub fn entries(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }
    pub fn text(&self, key: &str) -> Option<&str> {
        self.get(key)?.as_text()
    }
    pub fn map(&self, key: &str) -> Option<&Map> {
        self.get(key)?.as_map()
    }
    fn get(&self, key: &str) -> Option<&Value> {
        self.0.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }
}

/// None when the file is not complete: empty, cut off, or not in this format.
pub fn parse(bytes: &[u8]) -> Option<Map> {
    let text = String::from_utf8_lossy(bytes);
    let mut rest = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut root = Map::default();
    // The open groups with their keys, the innermost last.
    let mut open: Vec<(String, Map)> = vec![];
    let mut key: Option<String> = None;
    while let Some(token) = next(&mut rest)? {
        match (token, key.take()) {
            (Token::Text(t), None) => key = Some(t),
            (Token::Text(t), Some(k)) => {
                open.last_mut()
                    .map_or(&mut root, |(_, m)| m)
                    .0
                    .push((k, Value::Text(t)));
            }
            (Token::Open, Some(k)) if open.len() < DEPTH => open.push((k, Map::default())),
            (Token::Close, None) => {
                let (k, map) = open.pop()?;
                open.last_mut()
                    .map_or(&mut root, |(_, m)| m)
                    .0
                    .push((k, Value::Map(map)));
            }
            (Token::Open | Token::Close, _) => return None,
        }
    }
    (open.is_empty() && key.is_none() && !root.0.is_empty()).then_some(root)
}

enum Token {
    Text(String),
    Open,
    Close,
}

/// The outer None stands for a text without its closing quote, the inner one for the end of the file.
fn next(rest: &mut &str) -> Option<Option<Token>> {
    loop {
        *rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '\0');
        // Remarks, and conditions like `[$WIN32]`.
        if rest.starts_with("//") {
            *rest = rest.split_once('\n').map_or("", |(_, after)| after);
        } else if rest.starts_with('[') {
            *rest = rest.split_once(']')?.1;
        } else {
            break;
        }
    }
    let Some(first) = rest.chars().next() else {
        return Some(None);
    };
    let token = match first {
        '{' => Token::Open,
        '}' => Token::Close,
        '"' => {
            let (text, after) = quoted(&rest[1..])?;
            *rest = after;
            return Some(Some(Token::Text(text)));
        }
        _ => {
            let end = rest
                .find(|c: char| c.is_whitespace() || "{}\"".contains(c))
                .unwrap_or(rest.len());
            let (text, after) = rest.split_at(end);
            *rest = after;
            return Some(Some(Token::Text(text.into())));
        }
    };
    *rest = &rest[1..];
    Some(Some(token))
}

/// The text up to the closing quote, and what follows it.
fn quoted(rest: &str) -> Option<(String, &str)> {
    let mut text = String::new();
    let mut chars = rest.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return Some((text, &rest[at + 1..])),
            '\\' => match chars.next()?.1 {
                'n' => text.push('\n'),
                't' => text.push('\t'),
                c @ ('\\' | '"') => text.push(c),
                c => text.extend(['\\', c]),
            },
            c => text.push(c),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn reads_groups_escapes_and_remarks() {
        let text = "\u{feff}// made by hand\r\n\"A\"\r\n{\r\n\t\"path\"\t\t\"G:\\\\Steam \\\"x\\\"\\n\\q\" [$WIN32]\r\n\tplain word{ \"e\" \"\" }\n}\n";
        // `plain word` is a pair, so the brace after it has no key.
        assert_eq!(parse(text.as_bytes()), None);
        let text = text.replace("word{", "word sub{");
        let root = parse(text.as_bytes()).unwrap();
        let a = root.map("a").unwrap();
        assert_eq!(a.text("PATH"), Some("G:\\Steam \"x\"\n\\q"));
        assert_eq!(a.text("plain"), Some("word"));
        assert_eq!(a.map("sub").unwrap().text("e"), Some(""));
        assert_eq!((a.map("path"), a.text("sub"), a.text("none")), (None, None, None));
        assert_eq!(a.entries().count(), 3);
    }

    #[test]
    fn nesting_has_a_limit() {
        let nested = |n: usize| "a{".repeat(n) + &"}".repeat(n);
        assert!(parse(nested(DEPTH).as_bytes()).is_some());
        assert_eq!(parse(nested(DEPTH + 1).as_bytes()), None);
        assert_eq!(parse(nested(500_000).as_bytes()), None);
    }

    #[test]
    fn broken_files_are_incomplete() {
        for text in [
            "", " \n", "}", "{", "\"a\"", "a b }", "a {", "a { b }", "a \"b", "a \"b\\", "[$x", "\0\0\0\0",
        ] {
            assert_eq!(parse(text.as_bytes()), None, "{text:?}");
        }
    }

    proptest! {
        #[test]
        fn never_fails_on_any_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..500)) {
            parse(&bytes);
        }

        #[test]
        fn never_fails_on_any_tokens(text in r#"[a{}"\\\[\]/ \n]{0,60}"#) {
            parse(text.as_bytes());
        }

        #[test]
        fn keeps_any_text(value in ".{0,40}") {
            let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
            let root = parse(format!("\"k\" \"{escaped}\"").as_bytes()).unwrap();
            prop_assert_eq!(root.text("k"), Some(value.as_str()));
        }
    }
}
