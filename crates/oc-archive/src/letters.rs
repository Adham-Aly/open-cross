//! How the names in a zip are written that has no mark for it: in the code page of the Windows it was made on. Only the
//! names themselves show which one that was.

use objc2_core_foundation::CFString;
use std::ops::RangeInclusive;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodePage {
    Japanese,
    Korean,
    Chinese,
    Russian,
}

impl CodePage {
    /// As macOS counts them: code pages 932, 949, 936 and, for the names of files only, 866.
    fn number(self) -> u32 {
        match self {
            Self::Japanese => 0x420,
            Self::Korean => 0x422,
            Self::Chinese => 0x421,
            Self::Russian => 0x41b,
        }
    }

    pub fn decode(self, name: &[u8]) -> Option<String> {
        let length = isize::try_from(name.len()).ok()?;
        // SAFETY: the pointer and the length are those of a slice, which is only read.
        let text = unsafe { CFString::with_bytes(None, name.as_ptr(), length, self.number(), false) };
        text.map(|text| text.to_string())
    }
}

const HAN: RangeInclusive<char> = '\u{4e00}'..='\u{9fff}';
const KANA: RangeInclusive<char> = '\u{3041}'..='\u{30fe}';
const HANGUL: RangeInclusive<char> = '\u{ac00}'..='\u{d7a3}';
const CYRILLIC: RangeInclusive<char> = '\u{400}'..='\u{4ff}';
/// Punctuation, and letters and digits as wide as the others.
const WIDE: [RangeInclusive<char>; 2] = ['\u{3000}'..='\u{303f}', '\u{ff01}'..='\u{ff5e}'];

/// Looks at all names together: one alone may make sense in more than one code page. None if there is no good sign, as for
/// the few letters with accents in names of Western Europe.
pub(crate) fn guess(names: &[&[u8]]) -> Option<CodePage> {
    let bytes = || names.iter().copied().flatten().filter(|b| !b.is_ascii());
    // Both bytes of a sign are above this one in the older Korean and Chinese code pages, and hardly ever in others.
    let is_high = bytes().all(|b| *b >= 0xa1);
    let is = |page: CodePage, letters: &[RangeInclusive<char>], word: usize| {
        let texts: Option<Vec<String>> = names.iter().map(|name| page.decode(name)).collect();
        texts.is_some_and(|texts| are_words(&texts, letters, word))
    };
    if is(CodePage::Japanese, &[KANA, HAN], 2) {
        Some(CodePage::Japanese)
    } else if is_high && is(CodePage::Korean, &[HANGUL], 2) {
        Some(CodePage::Korean)
    } else if is_high && is(CodePage::Chinese, &[HAN], 2) {
        Some(CodePage::Chinese)
    } else if is(CodePage::Russian, &[CYRILLIC], 3) {
        Some(CodePage::Russian)
    } else {
        None
    }
}

/// Whether there is a word of at least `length` such letters, and nothing foreign.
fn are_words(texts: &[String], letters: &[RangeInclusive<char>], length: usize) -> bool {
    let is_letter = |c: char| letters.iter().any(|range| range.contains(&c));
    let is_known = |c: char| c.is_ascii() || is_letter(c) || WIDE.iter().any(|range| range.contains(&c));
    let has_word = |text: &String| text.split(|c| !is_letter(c)).any(|word| word.chars().count() >= length);
    texts.iter().all(|text| text.chars().all(is_known)) && texts.iter().any(has_word)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names, their code page and what the first one means.
    type Case<'a> = (&'a [&'a [u8]], Option<CodePage>, &'a str);

    #[test]
    fn names_of_many_languages() {
        let cases: [Case; 10] = [
            // ゲーム/説明表.txt
            (
                &[b"\x83Q\x81[\x83\x80/\x90\xe0\x96\xbe\x95\\.txt"],
                Some(CodePage::Japanese),
                "ゲーム/説明表.txt",
            ),
            (
                &[b"\x93\xb4\x8cA\x95\xa8\x8c\xea"],
                Some(CodePage::Japanese),
                "洞窟物語",
            ),
            (&[b"\xb1\xd7\xb8\xb2.dat"], Some(CodePage::Korean), "그림.dat"),
            (
                &[b"\xcf\xc9\xbd\xa3\xc6\xe6\xcf\xc0"],
                Some(CodePage::Chinese),
                "仙剑奇侠",
            ),
            (
                &[b"\x8d\xa0\xe1\xe2\xe0\xae\xa9\xaa\xa0.ini"],
                Some(CodePage::Russian),
                "Настройка.ini",
            ),
            (&[b"gr\x94\xe1e.txt"], None, ""),
            (&[b"ch\x83teau.txt"], None, ""),
            (&[b"\x82t\x82.txt"], None, ""),
            (&[b"ma\xa4ana.txt"], None, ""),
            (&[b"\xff\xff"], None, ""),
        ];
        for (names, page, text) in cases {
            assert_eq!(guess(names), page, "{names:?}");
            if let Some(page) = page {
                assert_eq!(page.decode(names[0]).as_deref(), Some(text));
            }
        }
    }

    #[test]
    fn one_name_that_does_not_fit_is_enough() {
        let japanese = b"\x93\xb4\x8cA";
        assert_eq!(guess(&[japanese]), Some(CodePage::Japanese));
        assert_eq!(guess(&[japanese, b"\x8d\xa0\xe1\xe2\xe0"]), None);
    }
}
