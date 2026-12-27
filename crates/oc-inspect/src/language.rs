//! The language of Windows that an old program was made for.
//!
//! Programs from before Unicode read and write text in the code page of the Windows they run on. On another one their texts
//! are unreadable, and they do not find files with names in their own script.

use crate::{pe::Image, source::Source};
use oc_model::Result;
use std::ops::RangeInclusive;
use std::path::Path;

/// Functions of `user32.dll` that make windows. A program that uses their `W` form works in Unicode.
const WINDOWS: [&str; 7] = [
    "RegisterClassW",
    "RegisterClassExW",
    "CreateWindowExW",
    "DialogBoxParamW",
    "DialogBoxIndirectParamW",
    "CreateDialogParamW",
    "CreateDialogIndirectParamW",
];
const HAN: RangeInclusive<char> = '\u{4e00}'..='\u{9fff}';
const KANA: RangeInclusive<char> = '\u{3041}'..='\u{30fe}';
const HANGUL: RangeInclusive<char> = '\u{ac00}'..='\u{d7a3}';
const CYRILLIC: RangeInclusive<char> = '\u{400}'..='\u{4ff}';
const GREEK: RangeInclusive<char> = '\u{370}'..='\u{3ff}';
const HEBREW: RangeInclusive<char> = '\u{5d0}'..='\u{5ea}';
const ARABIC: RangeInclusive<char> = '\u{620}'..='\u{6ff}';
const THAI: RangeInclusive<char> = '\u{e01}'..='\u{e5b}';
/// Windows' numbers for languages, the names, and the letters.
const LANGUAGES: [(u32, &str, &[RangeInclusive<char>]); 10] = [
    (0x11, "ja_JP", &[KANA, HAN]),
    (0x04, "zh_CN", &[HAN]),
    (0x12, "ko_KR", &[HANGUL]),
    (0x19, "ru_RU", &[CYRILLIC]),
    (0x22, "uk_UA", &[CYRILLIC]),
    (0x08, "el_GR", &[GREEK]),
    (0x0d, "he_IL", &[HEBREW]),
    (0x01, "ar_SA", &[ARABIC]),
    (0x1e, "th_TH", &[THAI]),
    (0x02, "bg_BG", &[CYRILLIC]),
];
/// Taiwan, Hong Kong and Macau write Chinese in the older way, in another code page.
const TRADITIONAL: [u32; 3] = [0x404, 0xc04, 0x1404];
/// Scripts that only one language uses, for names of files.
const OWN_SCRIPT: [(&str, RangeInclusive<char>); 3] = [("ja_JP", KANA), ("ko_KR", HANGUL), ("ru_RU", CYRILLIC)];
const MAX_NAMES: usize = 2000;

/// Like `ja_JP`, for a program that does not know Unicode and whose texts are all in one language that needs a code page of
/// its own. If it does not say its language, the names of the files beside it tell. None for all others.
pub fn language(program: &Path) -> Result<Option<&'static str>> {
    Ok(texts(program)?.and_then(|texts| of_texts(&texts, program)))
}

fn of_texts(texts: &[(u32, String)], program: &Path) -> Option<&'static str> {
    // 0 says that it is for all languages, 0x400 that it is for the one of the person.
    let mut spoken: Vec<u32> = texts.iter().map(|(id, _)| *id).filter(|id| id & 0x3ff != 0).collect();
    spoken.sort_unstable();
    spoken.dedup();
    match spoken.as_slice() {
        [] => of_names(program),
        [id] => {
            let (_, name, letters) = LANGUAGES.into_iter().find(|(primary, ..)| *primary == id & 0x3ff)?;
            // Many programs in English only carry the language of the computer they were made on.
            let is_native = texts.iter().any(|(_, text)| has_word(text, letters));
            is_native.then_some(if TRADITIONAL.contains(id) { "zh_TW" } else { name })
        }
        _ => None,
    }
}

/// The texts in menus, dialogs, tables and version information. None if it knows Unicode or shows no windows.
fn texts(program: &Path) -> Result<Option<Vec<(u32, String)>>> {
    let file = crate::open(program)?;
    let source = Source::new(&file)?;
    let image = Image::read(&source)?;
    let functions = image.functions_of("user32.dll")?;
    if functions.is_empty() || functions.iter().any(|name| WINDOWS.contains(&name.as_str())) {
        return Ok(None);
    }
    image.texts().map(Some)
}

fn of_names(program: &Path) -> Option<&'static str> {
    let entries = std::fs::read_dir(program.parent()?).ok()?;
    let names = entries
        .flatten()
        .take(MAX_NAMES)
        .map(|e| e.file_name().to_string_lossy().into_owned());
    let names: Vec<String> = names.collect();
    let is = |letters: &RangeInclusive<char>| names.iter().any(|name| has_word(name, std::slice::from_ref(letters)));
    OWN_SCRIPT
        .iter()
        .find(|(_, letters)| is(letters))
        .map(|(name, _)| *name)
}

/// Single letters may be numbers of a dialog, taken for text.
fn has_word(text: &str, letters: &[RangeInclusive<char>]) -> bool {
    let mut run = 0;
    text.chars().any(|c| {
        run = if letters.iter().any(|range| range.contains(&c)) {
            run + 1
        } else {
            0
        };
        run == 2
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::Pe;

    fn sample(language: u32, name: &str) -> Pe {
        Pe {
            machine: 0x014c,
            imports: vec!["USER32.dll".into(), "KERNEL32.dll".into()],
            functions: vec!["LoadIconA".into(), "CreateWindowExA".into()],
            language,
            ..Pe::named(name, "")
        }
    }

    fn of(pe: &Pe, others: &[&str]) -> Option<&'static str> {
        let dir = tempfile::tempdir().unwrap();
        for name in others {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let program = dir.path().join("a.exe");
        std::fs::write(&program, pe.build()).unwrap();
        language(&program).unwrap()
    }

    #[test]
    fn old_programs_in_one_language() {
        for (id, name, expected) in [
            (0x411, "洞窟物語", Some("ja_JP")),
            (0x411, "どうくつ", Some("ja_JP")),
            (0x804, "仙剑奇侠传", Some("zh_CN")),
            (0x404, "仙劍奇俠傳", Some("zh_TW")),
            (0x412, "바람의 나라", Some("ko_KR")),
            (0x419, "Космические рейнджеры", Some("ru_RU")),
            // Made in Japan, but in English.
            (0x411, "Cave Story", None),
            (0x409, "Cave Story", None),
            (0x407, "Größe", None),
        ] {
            assert_eq!(of(&sample(id, name), &[]), expected, "{name}");
            let wide = Pe {
                machine: 0x8664,
                ..sample(id, name)
            };
            assert_eq!(of(&wide, &[]), expected, "{name} with 64 bits");
        }
    }

    #[test]
    fn programs_that_need_none() {
        let japanese = || sample(0x411, "洞窟物語");
        let unicode = Pe {
            functions: vec!["RegisterClassExW".into()],
            ..japanese()
        };
        let without_windows = Pe {
            functions: vec![],
            ..japanese()
        };
        assert_eq!(of(&unicode, &["ゲーム.dat"]), None);
        assert_eq!(of(&without_windows, &["ゲーム.dat"]), None);
    }

    #[test]
    fn names_tell_when_the_program_does_not() {
        assert_eq!(of(&sample(0, "Game"), &["データ.dat"]), Some("ja_JP"));
        assert_eq!(of(&sample(0, "Game"), &["그림.dat"]), Some("ko_KR"));
        assert_eq!(of(&sample(0, "Game"), &["Настройка.ini"]), Some("ru_RU"));
        assert_eq!(
            of(&sample(0, "Game"), &["data.dat", "洞窟.txt"]),
            None,
            "Chinese or Japanese"
        );
        assert_eq!(of(&sample(0x409, "Game"), &["データ.dat"]), None);
    }
}
