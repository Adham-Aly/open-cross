//! The language and region programs see. Wine takes them from `LANG`, and only when macOS knows that name.

use objc2_core_foundation::{CFArray, CFLocale, CFRetained, CFString};
use std::{fs, path::Path};

const LOCALES: &str = "/usr/share/locale";

/// The value of `LANG` for a bottle's language, which is empty when it follows the Mac.
pub(crate) fn lang(bottle: &str) -> String {
    if !bottle.is_empty() {
        if let Some(name) = closest(bottle) {
            return name;
        }
        tracing::warn!(language = bottle, "unknown language; following the Mac");
    }
    // The current locale has the language that this app is translated to. What a person speaks is in the list.
    let spoken = CFLocale::preferred_languages().and_then(|all| {
        // SAFETY: the array is documented to hold strings.
        let all: CFRetained<CFArray<CFString>> = unsafe { CFRetained::cast_unchecked(all) };
        all.get(0).map(|name| name.to_string())
    });
    let current = CFLocale::current().and_then(|locale| locale.identifier().map(|id| id.to_string()));
    of_mac(&spoken.unwrap_or_default(), &current.unwrap_or_default())
}

/// `spoken` is like `fr-CA`, `current` like `en_CA@calendar=gregorian`. The region somebody chose for dates and numbers may
/// be another one than that of their language.
fn of_mac(spoken: &str, current: &str) -> String {
    let both = || {
        let language = Name::read(spoken)?;
        let region = Name::read(current)?.region;
        closest_to(&Name { region, ..language }, false)
    };
    both()
        .or_else(|| closest(spoken))
        .or_else(|| closest(current))
        .unwrap_or_else(|| "en_US.UTF-8".into())
}

/// `ja_JP`, `ja`, `zh-Hans_CN` or `ja_CA@calendar=gregorian` as a name macOS has data for. The language matters more than
/// the region: Japanese in Canada becomes `ja_JP`.
fn closest(id: &str) -> Option<String> {
    closest_to(&Name::read(id)?, true)
}

struct Name<'a> {
    language: &'a str,
    script: &'a str,
    region: &'a str,
}
impl<'a> Name<'a> {
    fn read(id: &'a str) -> Option<Self> {
        let mut parts = id.split('@').next()?.split(['_', '-']);
        let mut name = Self {
            language: parts.next().filter(|l| matches!(l.len(), 2 | 3))?,
            script: "",
            region: "",
        };
        for part in parts {
            match part.len() {
                4 => name.script = part,
                _ => name.region = part,
            }
        }
        let plain = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric());
        (plain(name.language) && plain(name.script) && plain(name.region)).then_some(name)
    }
}

fn closest_to(name: &Name<'_>, other_regions: bool) -> Option<String> {
    let Name { language, region, .. } = *name;
    if matches!(language, "zh" | "yue") {
        // The two ways of writing it are different code pages for Windows, whatever the region.
        let traditional = match name.script {
            "" => matches!(region, "TW" | "HK" | "MO") || language == "yue",
            script => script == "Hant",
        };
        return known(match (traditional, region) {
            (false, _) => "zh_CN",
            (true, "HK" | "MO") => "zh_HK",
            (true, _) => "zh_TW",
        });
    }
    let usual = match language {
        "en" => "US".into(),
        other => other.to_uppercase(),
    };
    known(&format!("{language}_{region}"))
        .or_else(|| other_regions.then(|| known(&format!("{language}_{usual}")).or_else(|| first_of(language)))?)
}

fn first_of(language: &str) -> Option<String> {
    let prefix = format!("{language}_");
    fs::read_dir(LOCALES)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with(&prefix) && name.ends_with(".UTF-8"))
        .min()
}

/// `ja_JP` as `ja_JP.UTF-8`, when macOS has it. Looks for its folder instead of asking `newlocale`, which damages memory when
/// two threads use it at the same time.
fn known(language: &str) -> Option<String> {
    let name = format!("{language}.UTF-8");
    Path::new(LOCALES).join(&name).is_dir().then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bottle_language_wins() {
        for (language, expected) in [
            ("ja_JP", "ja_JP"),
            ("ja", "ja_JP"),
            ("zh_Hans_CN", "zh_CN"),
            ("de", "de_DE"),
        ] {
            assert_eq!(lang(language), format!("{expected}.UTF-8"));
        }
    }

    #[test]
    fn a_wrong_language_follows_the_mac() {
        for wrong in ["xx_YY", "ja_JP.UTF-8\nPATH=x", "/etc", "../..", "fil_PH"] {
            assert_eq!(lang(wrong), lang(""));
        }
    }

    #[test]
    fn mac_identifiers() {
        for (id, expected) in [
            ("en_CA", "en_CA"),
            ("en_US@rg=cazzzz", "en_US"),
            ("zh-Hans_CN", "zh_CN"),
            ("zh-Hant_TW", "zh_TW"),
            ("zh-Hant-CA", "zh_TW"),
            ("zh-Hans-HK", "zh_CN"),
            ("zh_HK", "zh_HK"),
            ("yue-Hant-HK", "zh_HK"),
            ("ja_CA", "ja_JP"),
            ("en_AE", "en_US"),
            ("es-419", "es_ES"),
            ("ko", "ko_KR"),
            ("de", "de_DE"),
        ] {
            assert_eq!(closest(id), Some(format!("{expected}.UTF-8")), "{id}");
        }
        for unknown in ["", "tlh_QO", "e", "en/../x"] {
            assert_eq!(closest(unknown), None, "{unknown}");
        }
    }

    /// What macOS loads at the first use only goes wrong once in each process, so it takes many of them.
    #[test]
    fn many_threads_may_ask_at_once() {
        const CHILD: &str = "OC_TEST_ASKS_AT_ONCE";
        if std::env::var_os(CHILD).is_some() {
            let start = std::sync::Barrier::new(8);
            std::thread::scope(|threads| {
                for _ in 0..2 {
                    for languages in [["xx", "ja"], ["en_CA", "zh_TW"], ["fr", "de_AT"], ["ko", "zh_CN"]] {
                        let start = &start;
                        threads.spawn(move || {
                            start.wait();
                            languages.map(lang)
                        });
                    }
                }
            });
            return;
        }
        for _ in 0..30 {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "language::tests::many_threads_may_ask_at_once"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(child.status.success(), "{child:?}");
        }
    }

    #[test]
    fn language_and_region_of_the_mac() {
        for (spoken, current, expected) in [
            ("en-CA", "en_CA", "en_CA"),
            // An app without French says that the locale is English.
            ("fr-FR", "en_FR", "fr_FR"),
            ("fr", "en_CA", "fr_CA"),
            ("en-GB", "en_AE", "en_GB"),
            ("ja-CA", "en_CA", "ja_JP"),
            ("zh-Hant-CA", "en_CA", "zh_TW"),
            ("tlh", "de_AT", "de_AT"),
            ("", "", "en_US"),
        ] {
            assert_eq!(
                of_mac(spoken, current),
                format!("{expected}.UTF-8"),
                "{spoken} {current}"
            );
        }
    }
}
