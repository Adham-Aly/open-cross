use crate::runtimes::TABLE;
use oc_model::Arch;
use serde::{Deserialize, Deserializer, de::Error as _};
use std::str::FromStr;

/// Major, minor and patch. What follows a `-`, as in `10.0.0-rc.1`, is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Version([u32; 3]);
impl FromStr for Version {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        let numbers = text.split('-').next().unwrap_or_default().split('.').map(str::parse);
        let numbers: Result<Vec<u32>, _> = numbers.collect();
        numbers
            .ok()
            .and_then(|n| n.try_into().ok())
            .map(Self)
            .ok_or_else(|| format!("{text:?} is not a version"))
    }
}
impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(D::Error::custom)
    }
}

/// `<program>.runtimeconfig.json`, which .NET's build tools put beside each program.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    runtime_options: Options,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    /// Unknown words count as the default.
    #[serde(default)]
    roll_forward: String,
    framework: Option<Framework>,
    #[serde(default)]
    frameworks: Vec<Framework>,
}
#[derive(Deserialize)]
struct Framework {
    name: String,
    version: Version,
}

/// How far a newer version may be from the wanted one: https://learn.microsoft.com/dotnet/core/versions/selection
fn fits(wanted: Version, there: Version, roll_forward: &str) -> bool {
    let same = match roll_forward.to_ascii_lowercase().as_str() {
        "disable" => 3,
        "latestpatch" => 2,
        "major" | "latestmajor" => 0,
        _ => 1,
    };
    there >= wanted && there.0[..same] == wanted.0[..same]
}

/// Reads `<program>.runtimeconfig.json`. None when it cannot be read.
fn options(config: &str) -> Option<Options> {
    match serde_json::from_str::<Config>(config.trim_start_matches('\u{feff}')) {
        Ok(config) => Some(config.runtime_options),
        Err(e) => {
            tracing::info!("a .NET settings file could not be read: {e}");
            None
        }
    }
}

impl Options {
    fn wanted(&self) -> impl Iterator<Item = &Framework> {
        self.framework.iter().chain(&self.frameworks)
    }

    fn all_there(&self, arch: Arch, versions: &dyn Fn(&str) -> Vec<String>) -> bool {
        // The engine looks like Windows on an ARM processor. There .NET for x64 has a folder inside the one for ARM.
        let place = match arch {
            Arch::X86 => r"C:\Program Files (x86)\dotnet",
            Arch::X64 => r"C:\Program Files\dotnet\x64",
            Arch::Arm64 => r"C:\Program Files\dotnet",
        };
        self.wanted().all(|f| {
            versions(&format!(r"{place}\shared\{}", f.name))
                .iter()
                .filter_map(|v| v.parse().ok())
                .any(|v| fits(f.version, v, &self.roll_forward))
        })
    }
}

/// Whether every .NET is there that a program asks for in its `config`, also when it asks for none or cannot be read.
/// The arguments are those of [`missing_dotnet`].
pub fn has_dotnet(arch: Arch, config: &str, versions: &dyn Fn(&str) -> Vec<String>) -> bool {
    options(config).is_none_or(|o| o.all_there(arch, versions))
}

/// The component that brings the .NET a program needs, or None when it is there, when the program brings its own, or when
/// no component of ours would help. A program without its .NET cannot start at all.
///
/// `config`: the text of `<program>.runtimeconfig.json` beside the program, `<program>` being the file name without
/// `.exe`. Programs without this file need no .NET of this kind, or hide it inside themselves.
/// `versions`: the names of the folders in a Windows folder; empty when there is none.
pub fn missing_dotnet(arch: Arch, config: &str, versions: &dyn Fn(&str) -> Vec<String>) -> Option<String> {
    let options = options(config)?;
    if options.all_there(arch, versions) {
        return None;
    }
    // The Desktop Runtime holds these two. It has nothing for web servers.
    let brings = |f: &Framework, version| {
        ["Microsoft.NETCore.App", "Microsoft.WindowsDesktop.App"].contains(&f.name.as_str())
            && fits(f.version, version, &options.roll_forward)
    };
    TABLE
        .iter()
        .filter(|r| r.arch.contains(&arch))
        .find(|r| {
            r.dotnet
                .is_some_and(|version| options.wanted().all(|f| brings(f, version)))
        })
        .map(|r| r.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const DESKTOP: &str = "Microsoft.WindowsDesktop.App";

    fn config(name: &str, version: &str, more: &str) -> String {
        format!(
            r#"{{ "runtimeOptions": {{ "tfm": "net8.0", {more} "framework": {{ "name": "{name}", "version": "{version}" }},
            "configProperties": {{ "System.Runtime.TieredPGO": true }} }} }}"#
        )
    }
    fn on_a_new_bottle(arch: Arch, config: &str) -> Option<String> {
        missing_dotnet(arch, config, &|_| vec![])
    }

    #[test]
    fn finds_the_component_for_version_and_architecture() {
        for (arch, version, more, expected) in [
            (Arch::X64, "6.0.0", "", Some("dotnet6-x64")),
            (Arch::X86, "8.0.0", "", Some("dotnet8-x86")),
            (Arch::X64, "10.0.0", "", Some("dotnet10-x64")),
            (Arch::X64, "10.0.0-rc.2.25502.107", "", Some("dotnet10-x64")),
            (Arch::X64, "7.0.0", "", None),
            (Arch::X64, "7.0.0", r#""rollForward": "Major","#, Some("dotnet8-x64")),
            (
                Arch::X64,
                "3.1.0",
                r#""rollForward": "LatestMajor","#,
                Some("dotnet6-x64"),
            ),
            (
                Arch::X64,
                "8.0.0",
                r#""rollForward": "latestPatch","#,
                Some("dotnet8-x64"),
            ),
            (Arch::X64, "8.0.0", r#""rollForward": "Disable","#, None),
            (Arch::X64, "8.0.99", "", None),
            (Arch::X64, "12.0.0", r#""rollForward": "Major","#, None),
            (Arch::Arm64, "8.0.0", "", None),
        ] {
            for name in [DESKTOP, "Microsoft.NETCore.App"] {
                let found = on_a_new_bottle(arch, &config(name, version, more));
                assert_eq!(found.as_deref(), expected, "{arch:?} {version} {more}");
            }
        }
        assert_eq!(
            on_a_new_bottle(Arch::X64, &config("Microsoft.AspNetCore.App", "8.0.0", "")),
            None
        );
    }

    #[test]
    fn has_dotnet_only_says_no_when_something_asked_for_is_missing() {
        let nothing = |_: &str| vec![];
        assert!(has_dotnet(Arch::X64, "not a settings file", &nothing));
        assert!(has_dotnet(Arch::X64, r#"{"runtimeOptions":{}}"#, &nothing));
        // No component of ours brings this one, and still it is missing.
        let web = config("Microsoft.AspNetCore.App", "8.0.0", "");
        assert!(!has_dotnet(Arch::X64, &web, &nothing));
        assert!(has_dotnet(Arch::X64, &web, &|_| vec!["8.0.11".into()]));
        assert!(!has_dotnet(Arch::X64, &web, &|_| vec!["7.0.20".into()]));
    }

    #[test]
    fn several_frameworks_must_all_fit() {
        let both = |other: &str| {
            format!(
                "\u{feff}{{\"runtimeOptions\":{{\"frameworks\":[{{\"name\":\"Microsoft.NETCore.App\",\"version\":\"8.0.0\"}},\
                 {{\"name\":\"{other}\",\"version\":\"8.0.0\"}}]}}}}"
            )
        };
        assert_eq!(
            on_a_new_bottle(Arch::X64, &both(DESKTOP)).as_deref(),
            Some("dotnet8-x64")
        );
        assert_eq!(on_a_new_bottle(Arch::X64, &both("Microsoft.AspNetCore.App")), None);
        // Only one of the two is there.
        let one = |folder: &str| {
            if folder.ends_with("Microsoft.NETCore.App") {
                vec!["8.0.5".into()]
            } else {
                vec![]
            }
        };
        assert_eq!(
            missing_dotnet(Arch::X64, &both(DESKTOP), &one).as_deref(),
            Some("dotnet8-x64")
        );
    }

    #[test]
    fn dotnet_that_is_there_is_not_missing() {
        let there = |place: &'static str, version: &'static str| {
            move |folder: &str| -> Vec<String> {
                if folder == format!(r"{place}\shared\{DESKTOP}") {
                    vec!["x".into(), version.into()]
                } else {
                    vec![]
                }
            }
        };
        let config = config(DESKTOP, "8.0.4", "");
        for (arch, place, version, missing) in [
            (Arch::X64, r"C:\Program Files\dotnet\x64", "8.0.4", false),
            (Arch::X64, r"C:\Program Files\dotnet\x64", "8.0.34", false),
            (Arch::X64, r"C:\Program Files\dotnet\x64", "8.0.3", true),
            (Arch::X64, r"C:\Program Files\dotnet\x64", "9.0.0", true),
            (Arch::X64, r"C:\Program Files\dotnet", "8.0.34", true),
            (Arch::X64, r"C:\Program Files (x86)\dotnet", "8.0.34", true),
            (Arch::X86, r"C:\Program Files (x86)\dotnet", "8.0.34", false),
        ] {
            assert_eq!(
                missing_dotnet(arch, &config, &there(place, version)).is_some(),
                missing,
                "{arch:?} {place}"
            );
        }
    }

    #[test]
    fn programs_with_their_own_dotnet_need_none() {
        let own = r#"{ "runtimeOptions": { "tfm": "net8.0", "includedFrameworks": [
            { "name": "Microsoft.NETCore.App", "version": "8.0.1" } ] } }"#;
        assert_eq!(on_a_new_bottle(Arch::X64, own), None);
    }

    #[test]
    fn damaged_files_ask_for_nothing() {
        let version = config(DESKTOP, "8", "");
        for text in [
            "",
            "{}",
            "[]",
            "null",
            r#"{"runtimeOptions":{"framework":{}}}"#,
            &version,
        ] {
            assert_eq!(on_a_new_bottle(Arch::X64, text), None, "{text}");
        }
    }

    proptest! {
        #[test]
        fn never_fails_on_any_text(text in ".{0,200}", version in "[0-9.x-]{0,20}") {
            on_a_new_bottle(Arch::X64, &text);
            on_a_new_bottle(Arch::X64, &config(DESKTOP, &version, ""));
        }
    }
}
