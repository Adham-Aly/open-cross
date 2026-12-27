use crate::pattern;
use oc_model::{FileKind, Inspection};
use serde::Deserialize;
use std::sync::LazyLock;

/// A program that is known not to work, or that may do harm to the user's account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// With the address of a page that helps, when there is one, at its end.
    pub text: String,
    /// The user may still try.
    pub blocked: bool,
    pub source: String,
    /// When the source was read, like `2026-12-24`.
    pub date: String,
}

#[derive(Deserialize)]
struct Table {
    notice: Vec<Row>,
}
#[derive(Deserialize)]
struct Row {
    steam: Vec<u32>,
    files: Vec<String>,
    companies: Vec<String>,
    level: Level,
    text: String,
    /// Where the maker offers something that works.
    page: Option<String>,
    source: String,
    date: String,
}
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Level {
    Blocked,
    Warning,
}

static TABLE: LazyLock<Vec<Row>> = LazyLock::new(|| {
    let table: Table = toml::from_str(include_str!("../data/notices.toml")).expect("tests read this file too");
    table.notice
});

fn first(fits: impl Fn(&Row) -> bool) -> Option<Notice> {
    TABLE.iter().find(|r| fits(r)).map(|r| Notice {
        text: r.page.iter().fold(r.text.clone(), |text, page| text + " " + page),
        blocked: r.level == Level::Blocked,
        source: r.source.clone(),
        date: r.date.clone(),
    })
}

/// Goes by the file's name and, for a program, by what it says about itself. A folder's name is the person's own.
pub fn notice_for(i: &Inspection) -> Option<Notice> {
    let version = match &i.kind {
        FileKind::Program(pe) | FileKind::Installer { pe: Some(pe), .. } => Some(&pe.version),
        FileKind::Installer { pe: None, .. } | FileKind::Disc { .. } | FileKind::Zip { .. } => None,
        FileKind::Folder => return None,
    };
    let name = i.path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let (original, company) = version.map_or_else(Default::default, |v| {
        (
            v.original_filename.trim().to_lowercase(),
            v.company.trim().to_lowercase(),
        )
    });
    first(|r| {
        pattern::any(&r.files, &name) || pattern::any(&r.files, &original) || pattern::any(&r.companies, &company)
    })
}

pub fn steam_notice(app_id: u32) -> Option<Notice> {
    first(|r| r.steam.contains(&app_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixes::tests::pe;
    use oc_model::{Arch, VersionStrings};

    fn file(name: &str, company: &str, original: &str) -> Inspection {
        let mut pe = pe(Arch::X64, &[]);
        pe.version = VersionStrings {
            company: company.into(),
            original_filename: original.into(),
            ..Default::default()
        };
        Inspection {
            path: format!("/x/{name}").into(),
            kind: FileKind::Installer {
                family: None,
                pe: Some(pe),
            },
            title: String::new(),
            size: 1,
            companions: vec![],
            icon_png: None,
        }
    }

    #[test]
    fn table_is_sound() {
        assert!(!TABLE.is_empty() && TABLE.len() < 10);
        for r in TABLE.iter() {
            assert!(!(r.steam.is_empty() && r.files.is_empty() && r.companies.is_empty()));
            for p in r.files.iter().chain(&r.companies) {
                assert_eq!(*p, p.to_lowercase());
                assert!(p.trim_end_matches('*').len() > 5, "{p} fits too much");
            }
            assert!(r.source.starts_with("https://"));
            assert!(
                r.page
                    .iter()
                    .all(|page| page.starts_with("https://") && !page.contains(' '))
            );
            assert!(r.date.len() == 10 && r.date.starts_with("20"));
            assert!(r.text.ends_with('.') && !r.text.contains(['!', '\'']) && r.text.len() < 160);
            for word in ["Wine", "bottle", "prefix", "kernel", ".dll"] {
                assert!(!r.text.contains(word), "{}", r.text);
            }
        }
    }

    #[test]
    fn finds_programs_by_name_company_and_original_name() {
        assert!(notice_for(&file("Install VALORANT (1).exe", "", "")).unwrap().blocked);
        assert!(
            notice_for(&file("Install League of Legends euw.exe", "", ""))
                .unwrap()
                .text
                .contains("version for the Mac")
        );
        assert!(
            notice_for(&file("setup.exe", "Roblox Corporation", ""))
                .unwrap()
                .blocked
        );
        assert!(
            notice_for(&file("setup.exe", "", "RobloxPlayerInstaller.exe"))
                .unwrap()
                .blocked
        );
        for name in [
            "paint.net.5.2.1.install.x64.exe",
            "paint.net.5.1.12.winmsi.x64.zip",
            "PaintDotNet_x64.msi",
            "paint.net.5.201.9838.36058.portable.x64.wine.EXPERIMENTAL.zip",
        ] {
            let notice = notice_for(&file(name, "dotPDN LLC", "")).unwrap();
            assert!(!notice.blocked);
            assert!(
                notice
                    .text
                    .ends_with(" https://github.com/paintdotnet/Paint.NET-on-Wine")
            );
        }
        assert_eq!(
            notice_for(&file("paint.net.4.3.12.install.x64.exe", "dotPDN LLC", "")),
            None
        );
        assert_eq!(notice_for(&file("npp.Installer.x64.exe", "Don HO", "npp.exe")), None);
        assert_eq!(notice_for(&file("setup.exe", "", "")), None);
    }

    #[test]
    fn archives_and_discs_are_known_by_their_name() {
        for kind in [
            FileKind::Zip {
                entries: 1,
                unpacked: 1,
            },
            FileKind::Disc { start: None },
        ] {
            let with_name = |name| Inspection {
                kind: kind.clone(),
                ..file(name, "", "")
            };
            assert!(
                !notice_for(&with_name("paint.net.5.2.1.install.x64.zip"))
                    .unwrap()
                    .blocked
            );
            assert_eq!(notice_for(&with_name("npp.portable.x64.zip")), None);
        }
    }

    #[test]
    fn a_folder_is_not_judged_by_its_name() {
        let mut i = file("Valorant wallpapers", "", "");
        i.kind = FileKind::Folder;
        assert_eq!(notice_for(&i), None);
    }

    #[test]
    fn finds_steam_games() {
        for (id, blocked) in [
            (553850, false),
            (2767030, false),
            (1172470, true),
            (2807960, true),
            (1938090, true),
        ] {
            assert_eq!(steam_notice(id).unwrap().blocked, blocked, "{id}");
        }
        assert_eq!(steam_notice(1289310), None);
        assert_eq!(steam_notice(0), None);
    }
}
