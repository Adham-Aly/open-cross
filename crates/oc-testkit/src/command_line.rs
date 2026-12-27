//! Windows command lines, by the rules of Microsoft's C library.

pub fn split(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut chars = line.trim_start().chars().peekable();
    if chars.peek().is_none() {
        return words;
    }
    // The program's name has simpler rules: a quote only starts or ends a part, and `\` means nothing.
    let (mut program, mut inside) = (String::new(), false);
    while let Some(c) = chars.next_if(|c| inside || !c.is_whitespace()) {
        if c == '"' { inside = !inside } else { program.push(c) }
    }
    words.push(program);
    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        if chars.peek().is_none() {
            return words;
        }
        let (mut word, mut inside) = (String::new(), false);
        while let Some(c) = chars.next_if(|c| inside || !c.is_whitespace()) {
            if c == '"' {
                if inside && chars.next_if_eq(&'"').is_some() {
                    word.push('"')
                } else {
                    inside = !inside
                }
                continue;
            }
            if c != '\\' {
                word.push(c);
                continue;
            }
            let mut slashes = 1;
            while chars.next_if_eq(&'\\').is_some() {
                slashes += 1;
            }
            let quote = chars.peek() == Some(&'"');
            word.extend(std::iter::repeat_n('\\', if quote { slashes / 2 } else { slashes }));
            if quote && slashes % 2 == 1 {
                word.push('"');
                chars.next();
            }
        }
        words.push(word);
    }
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn follows_the_rules() {
        for (line, words) in [
            (
                r#""C:\Program Files\a b.exe" /S"#,
                vec![r"C:\Program Files\a b.exe", "/S"],
            ),
            (
                r#"setup.exe "" "a b"c \\d "e\\" "f\"g""#,
                vec!["setup.exe", "", "a bc", r"\\d", r"e\", "f\"g"],
            ),
            (
                r#"msiexec /i "D:\x y.msi" /quiet"#,
                vec!["msiexec", "/i", r"D:\x y.msi", "/quiet"],
            ),
            (r"s.exe /S /D=G:\Steam", vec!["s.exe", "/S", r"/D=G:\Steam"]),
            ("  ", vec![]),
        ] {
            assert_eq!(split(line), words, "{line}");
        }
    }
}
