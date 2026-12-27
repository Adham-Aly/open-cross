//! Microsoft's installers for the components that programs need, which many programs bring along.
//!
//! They are recognised by what they are, whatever the file and its folder are called. What they say about themselves is
//! enough to know that they are not the program a person means. Before one is run without a word, Microsoft's signature has to
//! be right as well. The installers of some years say what they are only in that signature.

use crate::{
    compound, folder, msi, open,
    pe::{Image, RESOURCE_DATA, Resource},
    signature,
    source::{Source, find},
};
use oc_model::{Arch, Result};
use std::path::{Path, PathBuf};

/// The start of a cabinet names its files.
const CABINET_START: usize = 64 << 10;
/// Components that the engine has in its own way, and those that would be downloaded.
const LEFT_ALONE: [&str; 7] = [
    ".net framework",
    "xna framework",
    "directx",
    "webview2",
    "gameinput",
    "games for windows",
    "visual basic",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Redistributable {
    pub path: PathBuf,
    /// The ID of the component in the table of oc-help, or one formed like those there, as `dotnet9-x64`. Empty for a component
    /// that programs do not need here.
    pub component: String,
    /// For people: “Visual C++ 2022”.
    pub name: String,
    /// The programs it is for. None: for all, or it does not say.
    pub arch: Option<Arch>,
    /// Of what it installs. Empty when it does not say.
    pub version: String,
    /// What a .NET installer brings, as `Microsoft.WindowsDesktop.App`.
    pub frameworks: Vec<String>,
    /// Installs it without windows: command lines as separate arguments, with `{file}` for its Windows path. Empty when it must
    /// not run by itself: its signature is not Microsoft's, or the component is not needed here.
    pub commands: Vec<Vec<String>>,
}

/// None for everything else. The insides of a file that calls itself such an installer are read once, whatever its size.
pub fn redistributable(file: &Path) -> Result<Option<Redistributable>> {
    let opened = open(file)?;
    let source = Source::new(&opened)?;
    let start = source.read(0, 8)?;
    if start == compound::SIGNATURE {
        // Signed in a way of their own, which nothing here checks.
        let product = msi::read(&source)?.map(|package| package.product).unwrap_or_default();
        let known = product.starts_with("Microsoft ").then(|| Kind::of(&product)).flatten();
        return Ok(known.map(|kind| kind.found(file, &product, false)));
    }
    if !start.starts_with(b"MZ") {
        return Ok(None);
    }
    let image = Image::read(&source)?;
    if !image.is_program() {
        return Ok(None);
    }
    let details = image.info()?;
    let version = &details.pe.version;
    let is_theirs = version.company.trim() == "Microsoft Corporation";
    let signed = signature::by_microsoft(&image)?;
    if !is_theirs && signed.is_none() {
        return Ok(None);
    }
    // IExpress keeps the name of what it installs in its own title.
    let title = image
        .resource(RESOURCE_DATA, Resource::Name("TITLE"), 256)?
        .unwrap_or_default();
    let title = String::from_utf8_lossy(&title).trim_end_matches('\0').to_owned();
    let signed_name = signed.as_ref().map(|s| s.program_name.as_str()).unwrap_or_default();
    let mut texts = [version.product.as_str(), &version.description, &title, signed_name].into_iter();
    let known = match directx(&image, file, &version.original_filename)? {
        Some(kind) => Some((kind, "")),
        None => texts.find_map(|text| Some((Kind::of(text)?, text))),
    };
    let Some((kind, text)) = known else { return Ok(None) };
    let is_real = match &signed {
        Some(signed) => signed.is_for(&image)?,
        None => false,
    };
    Ok(Some(kind.found(file, text, is_real)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    VisualC(u16),
    /// All of DirectX in one file, to be unpacked first.
    DirectXPackage,
    DirectXSetup,
    /// The same without its parts.
    DirectXAlone,
    Dotnet(&'static [&'static str], &'static str),
    LeftAlone,
}

const CORE: &str = "Microsoft.NETCore.App";
const DESKTOP: Kind = Kind::Dotnet(&[CORE, "Microsoft.WindowsDesktop.App"], "dotnet");
const RUNTIME: Kind = Kind::Dotnet(&[CORE], "dotnet-runtime");
const WEB: Kind = Kind::Dotnet(&["Microsoft.AspNetCore.App"], "aspnet");

impl Kind {
    fn of(text: &str) -> Option<Self> {
        let text = text.to_lowercase();
        let has = |part: &str| text.contains(part);
        if has("visual c++") && has("redistributable") {
            let old = [2005, 2008, 2010, 2012, 2013]
                .into_iter()
                .find(|year| has(&year.to_string()));
            let is_new = ["2015", "2017", "2019", "2022", "2026", " v14"].into_iter().any(has);
            return old.or(is_new.then_some(2022)).map(Self::VisualC);
        }
        if has("windows desktop runtime") {
            Some(DESKTOP)
        } else if has("asp.net core") && has("shared framework") {
            Some(WEB)
        } else if has("microsoft .net runtime") || has("microsoft .net core runtime") {
            Some(RUNTIME)
        } else {
            LEFT_ALONE.into_iter().any(has).then_some(Self::LeftAlone)
        }
    }

    /// `text` is where it says what it is.
    fn found(self, file: &Path, text: &str, is_real: bool) -> Redistributable {
        let version = version_in(text);
        // Those of 2008 do not say it anywhere but in the name of the file.
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let arch = arch_in(text).or_else(|| arch_in(&name));
        let major = version.split('.').next().unwrap_or_default();
        let (component, name, commands): (String, String, &[&[&str]]) = match self {
            Self::VisualC(year) => (
                format!("vc{year}"),
                format!("Visual C++ {year}"),
                match year {
                    2005 | 2008 => &[&["{file}", "/q"]],
                    2010 => &[&["{file}", "/q", "/norestart"]],
                    _ => &[&["{file}", "/install", "/quiet", "/norestart"]],
                },
            ),
            Self::DirectXPackage => (
                "directx".into(),
                "DirectX".into(),
                &[
                    &["{file}", "/Q", r"/T:C:\opencross\dx"],
                    &[r"C:\opencross\dx\DXSETUP.exe", "/silent"],
                ],
            ),
            Self::DirectXSetup => ("directx".into(), "DirectX".into(), &[&["{file}", "/silent"]]),
            Self::Dotnet(_, id) => (
                match arch {
                    Some(arch) => format!("{id}{major}-{}", arch_name(arch)),
                    None => format!("{id}{major}"),
                },
                format!(".NET {major}"),
                &[&["{file}", "/install", "/quiet", "/norestart"]],
            ),
            Self::LeftAlone => (String::new(), text.trim().to_owned(), &[]),
            Self::DirectXAlone => (String::new(), "DirectX".into(), &[]),
        };
        let commands = if is_real { commands } else { &[] };
        Redistributable {
            path: file.to_owned(),
            component,
            name,
            arch: arch.filter(|_| matches!(self, Self::VisualC(_) | Self::Dotnet(..))),
            version,
            frameworks: match self {
                Self::Dotnet(frameworks, _) => frameworks.iter().map(|f| f.to_string()).collect(),
                _ => Vec::new(),
            },
            commands: commands
                .iter()
                .map(|line| line.iter().map(|word| word.to_string()).collect())
                .collect(),
        }
    }
}

/// Its texts are in the language of whoever made the copy, but the names of files are not.
fn directx(image: &Image, file: &Path, original_name: &str) -> Result<Option<Kind>> {
    let name = original_name.trim().to_ascii_lowercase();
    if name == "dxsetup.exe" {
        // Without this file beside it there is nothing to install.
        let has_parts = file
            .parent()
            .is_some_and(|f| folder::files(f).contains_key("dxupdate.cab"));
        return Ok(Some(if has_parts {
            Kind::DirectXSetup
        } else {
            Kind::DirectXAlone
        }));
    }
    if !name.starts_with("wextract") {
        return Ok(None);
    }
    let cabinet = image.resource(RESOURCE_DATA, Resource::Name("CABINET"), CABINET_START)?;
    Ok(cabinet
        .is_some_and(|names| find(&names, b"DXSETUP.exe\0").is_some())
        .then_some(Kind::DirectXPackage))
}

/// The first number with two dots in it at least: “14.38.33130” in “… Redistributable (x64) - 14.38.33130”.
fn version_in(text: &str) -> String {
    let mut words = text
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .map(|w| w.trim_matches('.'));
    words
        .find(|w| w.matches('.').count() >= 2)
        .unwrap_or_default()
        .to_owned()
}

fn arch_in(text: &str) -> Option<Arch> {
    let text = text.to_lowercase();
    let mut words = text.split(|c: char| !c.is_alphanumeric());
    words.find_map(|word| match word {
        "x86" => Some(Arch::X86),
        "x64" | "amd64" => Some(Arch::X64),
        "arm64" => Some(Arch::Arm64),
        _ => None,
    })
}

fn arch_name(arch: Arch) -> &'static str {
    match arch {
        Arch::X86 => "x86",
        Arch::X64 => "x64",
        Arch::Arm64 => "arm64",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{self, Pe, sign_as_microsoft};
    use std::fs;

    fn by_microsoft(description: &str, original: &str) -> Pe {
        let version = [
            ("CompanyName", "Microsoft Corporation"),
            ("FileDescription", description),
            ("OriginalFilename", original),
            ("ProductName", description),
        ];
        Pe {
            machine: 0x014c,
            version: version.map(|(k, v)| (k.into(), v.into())).into(),
            ..Pe::default()
        }
    }
    fn of(name: &str, data: &[u8], beside: &[&str]) -> Option<Redistributable> {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(name), data).unwrap();
        for name in beside {
            fs::write(dir.path().join(name), "").unwrap();
        }
        redistributable(&dir.path().join(name)).unwrap()
    }
    fn line(found: &Redistributable) -> String {
        let lines: Vec<String> = found.commands.iter().map(|words| words.join(" ")).collect();
        lines.join(" && ")
    }

    #[test]
    fn those_that_describe_themselves() {
        for (text, component, arch, version) in [
            (
                "Microsoft Visual C++ v14 Redistributable (x64) - 14.51.36247",
                "vc2022",
                Arch::X64,
                "14.51.36247",
            ),
            (
                "Microsoft Visual C++ 2015-2022 Redistributable (x86) - 14.38.33130",
                "vc2022",
                Arch::X86,
                "14.38.33130",
            ),
            (
                "Microsoft Visual C++ 2015 Redistributable (x64) - 14.0.24215",
                "vc2022",
                Arch::X64,
                "14.0.24215",
            ),
            (
                "Microsoft Visual C++ 2013 Redistributable (x86) - 12.0.30501",
                "vc2013",
                Arch::X86,
                "12.0.30501",
            ),
            (
                "Microsoft Windows Desktop Runtime - 8.0.34 (x64)",
                "dotnet8-x64",
                Arch::X64,
                "8.0.34",
            ),
            (
                "Microsoft Windows Desktop Runtime 10.0.16 (x86)",
                "dotnet10-x86",
                Arch::X86,
                "10.0.16",
            ),
            (
                "Microsoft .NET Runtime - 9.0.1 (x64)",
                "dotnet-runtime9-x64",
                Arch::X64,
                "9.0.1",
            ),
            (
                "Microsoft ASP.NET Core 8.0.1 - Shared Framework (x64)",
                "aspnet8-x64",
                Arch::X64,
                "8.0.1",
            ),
        ] {
            let file = sign_as_microsoft(&by_microsoft(text, "").build(), text);
            let found = of("anything.exe", &file, &[]).unwrap();
            assert_eq!(
                (found.component.as_str(), found.arch, found.version.as_str()),
                (component, Some(arch), version),
                "{text}"
            );
            assert_eq!(line(&found), "{file} /install /quiet /norestart", "{text}");
            assert_eq!(found.frameworks.is_empty(), component.starts_with("vc"), "{text}");
        }
    }

    #[test]
    fn those_that_only_their_signature_describes() {
        let sfx = by_microsoft("Self-Extracting Cabinet", "SFXCAB.EXE").build();
        let found = |name: &str, signed_name: &str| of(name, &sign_as_microsoft(&sfx, signed_name), &[]).unwrap();
        let old = found("a.exe", "Microsoft Visual C++ 2010  x64 Redistributable Setup");
        assert_eq!((old.component.as_str(), old.arch), ("vc2010", Some(Arch::X64)));
        assert_eq!(line(&old), "{file} /q /norestart");
        let old = found("vcredist_x86.exe", "Microsoft Visual C++ 2008 Redistributable Setup");
        assert_eq!((old.component.as_str(), old.arch), ("vc2008", Some(Arch::X86)));
        assert_eq!(
            found("a.exe", "Microsoft Visual C++ 2008 Redistributable Setup").arch,
            None
        );
        assert_eq!(of("vcredist_x86.exe", &sfx, &[]), None);
    }

    #[test]
    fn those_that_windows_packed() {
        let packed = |title: &str, files: &[u8]| {
            let mut pe = by_microsoft("Win32 Cabinet Self-Extractor", "WEXTRACT.EXE            ");
            pe.data = vec![
                ("CABINET".into(), [b"MSCF\0\0\0\0", files].concat()),
                ("TITLE".into(), format!("{title}\0").into_bytes()),
            ];
            of("a.exe", &sign_as_microsoft(&pe.build(), "Microsoft DirectX"), &[])
        };
        let old = packed("Microsoft Visual C++ 2005 Redistributable (x64)", b"vcredist.msi\0").unwrap();
        assert_eq!((old.component.as_str(), old.arch), ("vc2005", Some(Arch::X64)));
        let directx = packed("", b"Jun2010_x86.cab\0DXSETUP.exe\0").unwrap();
        assert_eq!((directx.component.as_str(), directx.arch), ("directx", None));
        assert!(line(&directx).contains(r"DXSETUP.exe /silent"));
    }

    #[test]
    fn directx_needs_its_parts() {
        let setup = sign_as_microsoft(&by_microsoft("Instalación", "dxsetup.exe").build(), "DirectX SDK");
        assert_eq!(line(&of("a.exe", &setup, &["DXUPDATE.cab"]).unwrap()), "{file} /silent");
        assert_eq!(line(&of("a.exe", &setup, &[]).unwrap()), "");
        let web = by_microsoft("DirectX 9.0 Web setup", "dxwebsetup.exe").build();
        let web = of("a.exe", &sign_as_microsoft(&web, "DirectX SDK"), &[]).unwrap();
        assert_eq!((web.component.as_str(), line(&web).as_str()), ("", ""));
    }

    #[test]
    fn nothing_runs_by_itself_without_microsofts_signature() {
        let text = "Microsoft Visual C++ 2013 Redistributable (x86) - 12.0.30501";
        let plain = by_microsoft(text, "").build();
        let signed = sign_as_microsoft(&plain, text);
        let mut changed = signed.clone();
        changed[0x500] ^= 1;
        let longer = [&signed[..], b"more"].concat();
        for (file, why) in [(&plain, "unsigned"), (&changed, "changed"), (&longer, "longer")] {
            let found = of("vcredist_x86.exe", file, &[]).unwrap();
            assert_eq!(
                (found.component.as_str(), line(&found).as_str()),
                ("vc2013", ""),
                "{why}"
            );
        }
        assert_ne!(line(&of("vcredist_x86.exe", &signed, &[]).unwrap()), "");
    }

    #[test]
    fn what_is_left_alone_and_what_is_something_else() {
        let framework = by_microsoft("Microsoft .NET Framework 4.8 Setup", "").build();
        let found = of("a.exe", &sign_as_microsoft(&framework, ""), &[]).unwrap();
        assert_eq!((found.component.as_str(), line(&found).as_str()), ("", ""));
        let xna = samples::msi("Microsoft XNA Framework Redistributable 4.0 Refresh", &[]);
        assert_eq!(line(&of("a.msi", &xna, &[]).unwrap()), "");

        let code = by_microsoft("Visual Studio Code Setup", "").build();
        assert_eq!(of("a.exe", &sign_as_microsoft(&code, "Visual Studio Code"), &[]), None);
        // The game that says what it needs is no such installer.
        let game = Pe::named("Visual C++ Redistributable 2013 Simulator", "Game");
        assert_eq!(of("vc_redist.x64.exe", &game.build(), &[]), None);
        assert_eq!(of("a.msi", &samples::msi("Sample", &[]), &[]), None);
        assert_eq!(of("a.exe", b"nothing", &[]), None);
    }
}
