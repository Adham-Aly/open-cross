use crate::{dotnet::Version, pattern};
use oc_model::{Arch, Download, PeInfo};
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runtime {
    pub id: String,
    /// For “{program} needs {component}.”
    pub name: String,
    /// For “… can download it from {source}.”
    pub source: String,
    pub steps: Vec<RuntimeStep>,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RuntimeStep {
    #[serde(flatten)]
    pub file: Download,
    /// Command lines as separate arguments. `{file}` stands for the downloaded file's Windows path.
    #[serde(default)]
    pub commands: Vec<Vec<String>>,
    /// The file is an archive, and these are copied out of it: the path in it, and the one below drive C.
    #[serde(default)]
    pub files: Vec<(String, String)>,
}

#[derive(Deserialize)]
struct Table {
    runtime: Vec<Row>,
}
#[derive(Deserialize)]
pub(crate) struct Row {
    pub id: String,
    name: String,
    #[serde(default = "microsoft")]
    source: String,
    pub arch: Vec<Arch>,
    #[serde(default)]
    dlls: Vec<String>,
    #[serde(default)]
    dlls_in_log: Vec<String>,
    pub dotnet: Option<Version>,
    step: Vec<RuntimeStep>,
}

/// Offers most of them.
pub const MICROSOFT: &str = "Microsoft";
fn microsoft() -> String {
    MICROSOFT.into()
}

pub(crate) static TABLE: LazyLock<Vec<Row>> = LazyLock::new(|| {
    let table: Table = toml::from_str(include_str!("../data/runtimes.toml")).expect("tests read this file too");
    table.runtime
});

pub fn runtime(id: &str) -> Option<Runtime> {
    TABLE.iter().find(|r| r.id == id).map(|r| Runtime {
        id: r.id.clone(),
        name: r.name.clone(),
        source: r.source.clone(),
        steps: r.step.clone(),
    })
}

/// IDs of the components that would add a DLL the program imports or the log calls missing, minus DLLs for which `have`
/// is true. `have` gets names like `mfc140u.dll` and looks beside the program and in the bottle.
///
/// The caller decides with `have` what the engine's own stand-ins are worth:
/// - Installing without asking: a stand-in counts as there. Most programs run well with it, and some components are big.
/// - Try a Fix: only a real copy counts, because the stand-in may be the trouble.
///
/// .NET 6 and later leaves no trace in imports: ask [`missing_dotnet`](crate::missing_dotnet) as well.
pub fn missing_runtimes(pe: &PeInfo, missing_in_log: &[String], have: &dyn Fn(&str) -> bool) -> Vec<String> {
    let wanted = |dll: &str, fits: &dyn Fn(&str) -> bool| {
        let dll = dll.to_lowercase();
        let stem = dll.strip_suffix(".dll").unwrap_or(&dll);
        !is_debug(stem) && fits(stem) && !have(&format!("{stem}.dll"))
    };
    TABLE
        .iter()
        .filter(|r| r.arch.contains(&pe.arch))
        .filter(|r| {
            let imported = |stem: &str| pattern::any(&r.dlls, stem);
            let logged = |stem: &str| imported(stem) || pattern::any(&r.dlls_in_log, stem);
            pe.imports.iter().any(|dll| wanted(dll, &imported)) || missing_in_log.iter().any(|dll| wanted(dll, &logged))
        })
        .map(|r| r.id.clone())
        .collect()
}

/// Microsoft's debug versions end in a `d`, like `mfc140ud`. Only Visual Studio has them, no component.
fn is_debug(stem: &str) -> bool {
    stem.ends_with('d')
}

/// The component that brings this DLL for programs of this kind, whether or not the engine has a stand-in for it.
pub fn component_for(dll: &str, arch: Arch) -> Option<&'static str> {
    let dll = dll.to_lowercase();
    let stem = dll.strip_suffix(".dll").unwrap_or(&dll);
    if is_debug(stem) {
        return None;
    }
    let brings = |r: &&Row| pattern::any(&r.dlls, stem) || pattern::any(&r.dlls_in_log, stem);
    let row = TABLE.iter().filter(|r| r.arch.contains(&arch)).find(brings)?;
    Some(&row.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixes::{
        next_fix,
        tests::{bottle, pe, program},
    };
    use oc_model::{FixId, ProgramClass};
    use std::collections::BTreeSet;

    fn missing(arch: Arch, imports: &[&str], log: &[&str]) -> Vec<String> {
        let log: Vec<String> = log.iter().map(|s| s.to_string()).collect();
        missing_runtimes(&pe(arch, imports), &log, &|_| false)
    }

    #[test]
    fn table_is_sound() {
        let ids: Vec<&str> = TABLE.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "vc2022",
                "vc2013",
                "vc2012",
                "vc2010",
                "vc2008",
                "vc2005",
                "mfc42",
                "vb6",
                "directx",
                "openal",
                "dotnet6-x64",
                "dotnet6-x86",
                "dotnet8-x64",
                "dotnet8-x86",
                "dotnet10-x64",
                "dotnet10-x86"
            ]
        );
        let mut hashes = BTreeSet::new();
        for id in ids {
            let r = runtime(id).unwrap();
            assert!(!r.name.is_empty() && !r.steps.is_empty());
            for s in r.steps {
                let host = s.file.url.split('/').nth(2).unwrap();
                let expected = if r.source == MICROSOFT {
                    ".microsoft.com"
                } else {
                    &r.source
                };
                assert!(s.file.url.starts_with("https://") && host.ends_with(expected), "{host}");
                assert!(s.file.url.ends_with(&format!("/{}", s.file.file_name)));
                assert!(s.file.sha256.len() == 64 && s.file.sha256.bytes().all(|b| b"0123456789abcdef".contains(&b)));
                assert!(s.file.size > 1_000_000);
                assert!(s.commands.is_empty() != s.files.is_empty());
                assert!(s.commands.first().is_none_or(|c| c[0] == "{file}"));
                assert!(s.commands.iter().all(|c| c.len() >= 2));
                assert!(hashes.insert(s.file.sha256));
            }
        }
        assert_eq!(hashes.len(), 22);
        assert_eq!(runtime("nothing"), None);
    }

    #[test]
    fn directx_unpacks_and_then_installs() {
        let steps = runtime("directx").unwrap().steps;
        assert_eq!(
            steps[0].commands,
            [
                vec!["{file}", "/Q", r"/T:C:\opencross\dx"],
                vec![r"C:\opencross\dx\DXSETUP.exe", "/silent"]
            ]
        );
    }

    #[test]
    fn every_name_leads_to_its_component() {
        for (dll, id) in [
            ("mfc140u.dll", "vc2022"),
            ("MFC140.DLL", "vc2022"),
            ("vcomp140.dll", "vc2022"),
            ("concrt140", "vc2022"),
            ("mfc120.dll", "vc2013"),
            ("vcomp120.dll", "vc2013"),
            ("mfc110u.dll", "vc2012"),
            ("vcomp110.dll", "vc2012"),
            ("mfc100enu.dll", "vc2010"),
            ("vcomp100.dll", "vc2010"),
            ("mfc90.dll", "vc2008"),
            ("vcomp90.dll", "vc2008"),
            ("mfc80u.dll", "vc2005"),
            ("mfc42.dll", "mfc42"),
            ("mfc42u.dll", "mfc42"),
            ("msvbvm60.dll", "vb6"),
            ("d3dx9_43.dll", "directx"),
            ("d3dx10_43.dll", "directx"),
            ("d3dx11_43.dll", "directx"),
            ("d3dcompiler_43.dll", "directx"),
            ("xactengine3_7.dll", "directx"),
            ("x3daudio1_7.dll", "directx"),
            ("xaudio2_0.dll", "directx"),
            ("xaudio2_7.dll", "directx"),
            ("OpenAL32.dll", "openal"),
        ] {
            assert_eq!(missing(Arch::X86, &[dll], &[]), [id], "{dll} imported");
            assert_eq!(missing(Arch::X86, &[], &[dll]), [id], "{dll} in the log");
        }
        for dll in [
            "xaudio2_8.dll",
            "d3dcompiler_47.dll",
            "mfc71.dll",
            "msvcp90.dll",
            "kernel32.dll",
            "",
            ".dll",
            "mfc14",
        ] {
            assert!(missing(Arch::X86, &[dll], &[dll]).is_empty(), "{dll}");
        }
    }

    #[test]
    fn a_dll_leads_to_its_component() {
        for (dll, arch, id) in [
            ("MFC140u.dll", Arch::X64, Some("vc2022")),
            ("msvcp140.dll", Arch::X64, Some("vc2022")),
            ("vcamp120.dll", Arch::X64, Some("vc2013")),
            ("mfc90", Arch::X86, Some("vc2008")),
            ("mfc90.dll", Arch::Arm64, None),
            ("fmod.dll", Arch::X64, None),
            ("msvcp140d.dll", Arch::X64, None),
        ] {
            assert_eq!(component_for(dll, arch), id, "{dll}");
        }
    }

    #[test]
    fn names_the_engine_has_count_only_in_the_log() {
        for dll in ["vcruntime140_1.dll", "msvcp140.dll"] {
            assert!(missing(Arch::X64, &[dll], &[]).is_empty());
            assert_eq!(missing(Arch::X64, &[], &[dll]), ["vc2022"]);
        }
        assert!(missing(Arch::X86, &["msvcr80.dll"], &[]).is_empty());
        assert_eq!(missing(Arch::X86, &[], &["msvcr80.dll"]), ["vc2005"]);
    }

    #[test]
    fn dlls_that_are_there_are_not_missing() {
        let pe = pe(Arch::X64, &["MFC140U.dll", "d3dx9_43.dll", "mfc120.dll"]);
        let found = missing_runtimes(&pe, &["mfc100.dll".into()], &|dll| {
            dll == "mfc140u.dll" || dll == "mfc100.dll"
        });
        assert_eq!(found, ["vc2013", "directx"]);
    }

    /// The engine has a stand-in for `d3dx9_43.dll` and none for `mfc100.dll`.
    #[test]
    fn a_stand_in_is_enough_until_the_user_asks_for_a_fix() {
        let pe = pe(Arch::X86, &["d3dx9_43.dll", "mfc100.dll"]);
        let (exists, is_real) = (|dll: &str| dll == "d3dx9_43.dll", |_: &str| false);
        assert_eq!(missing_runtimes(&pe, &[], &exists), ["vc2010"]);

        let mut b = bottle(vec![program(ProgramClass::App, Arch::X86)]);
        b.runtimes.insert("vc2010".into(), 1);
        let fix = next_fix(&b, &b.programs[0], &pe, &missing_runtimes(&pe, &[], &is_real), &[]).unwrap();
        assert_eq!((fix.id, fix.runtime.as_deref()), (FixId::AddRuntime, Some("directx")));
    }

    #[test]
    fn only_components_with_the_right_architecture() {
        assert_eq!(missing(Arch::X64, &["mfc90.dll"], &[]), ["vc2008"]);
        assert!(missing(Arch::Arm64, &["mfc90.dll"], &["mfc90.dll"]).is_empty());
        assert_eq!(missing(Arch::Arm64, &["mfc140.dll", "mfc120.dll"], &[]), ["vc2022"]);
    }
}
