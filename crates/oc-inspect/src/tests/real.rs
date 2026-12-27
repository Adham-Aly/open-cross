//! Files of others, where they lie in the workspace.

use super::*;
use std::io::Read;

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Files below a folder with this ending; empty when there is no such folder.
fn below(folder: &Path, ending: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut waiting = vec![folder.to_path_buf()];
    while let Some(folder) = waiting.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                waiting.push(entry.path());
            } else if kind.is_file() && entry.path().extension().is_some_and(|e| e == ending) {
                found.push(entry.path());
            }
        }
    }
    found
}

/// Runs only where the engine lies in the workspace.
#[test]
fn the_engines_own_programs_are_read() {
    let engine = workspace().join(".engine");
    for path in [below(&engine, "exe"), below(&engine, "dll")].concat() {
        let info = pe_info(&path);
        assert!(info.is_ok(), "{}: {info:?}", path.display());
    }
}

/// The test programs of `win/`, where they have been built.
#[test]
fn built_fixtures_are_recognised() {
    use InstallerFamily::*;
    let folder = workspace().join(".build/win");
    let expected = [
        ("x86/fx-setup.exe", Some(None)),
        ("x86/fx-setup-admin.exe", Some(None)),
        ("x86/fx-setup-nsis.exe", Some(Some(Nsis))),
        ("x86/fx-setup-inno.exe", Some(Some(Inno))),
        ("x86/fx-setup-burn.exe", Some(Some(Burn))),
        ("x86/fx-setup-installshield.exe", Some(Some(InstallShield))),
        ("x86/fx-setup-7z.exe", Some(Some(SevenZip))),
        ("x64/fx-hello.msi", Some(Some(Msi))),
        ("x86/fx-hello.exe", None),
        ("x64/fx-hello.exe", None),
        ("arm64/fx-hello.exe", None),
        ("x64/fx-d3d11.exe", None),
    ];
    for (name, installer) in expected {
        let path = folder.join(name);
        if !path.exists() {
            continue;
        }
        let found = inspect(&path).unwrap();
        assert!(name.ends_with("msi") || crate::has_icon(&path).unwrap(), "{name}");
        assert_eq!(family_of(&found), installer, "{name}");
        if name.contains("setup") || name.contains("hello") {
            assert_eq!(found.title, "Fx Hello", "{name}");
        }
        if let FileKind::Installer { pe: Some(pe), .. } = &found.kind {
            assert_eq!(pe.wants_admin, name.contains("admin"), "{name}");
        }
    }
}

/// The publishers' own files, where they have been downloaded.
#[test]
fn real_programs_are_recognised() {
    use InstallerFamily::*;
    let folder = workspace().join("test-programs");
    let expected = [
        ("7z2606-x64.exe", Some(Some(SevenZip)), "7-Zip"),
        ("7z2606.exe", Some(Some(SevenZip)), "7-Zip"),
        ("7z2606-x64.msi", Some(Some(Msi)), "7-Zip"),
        ("npp.8.9.9.1.Installer.x64.exe", Some(Some(Nsis)), "Notepad++"),
        ("npp.8.9.9.1.portable.x64.zip", None, "npp"),
        ("putty.exe", None, "PuTTY suite"),
        ("audacity-win-3.7.9-64bit.exe", Some(Some(Inno)), "Audacity"),
        ("python-3.15.3-amd64.exe", Some(Some(Burn)), "Python"),
        ("LibreOffice_26.8.4_Win_x86-64.msi", Some(Some(Msi)), "LibreOffice"),
        ("vlc-3.0.24-win64.exe", Some(Some(Nsis)), "vlc"),
        ("SumatraPDF-3.6.1-64-install.exe", Some(None), "SumatraPDF"),
        ("SumatraPDF-3.6.1-64.zip", None, "SumatraPDF"),
        ("paint.net.5.2.1.install.x64.zip", None, "paint.net"),
        ("Unigine_Valley-1.0.exe", Some(Some(Inno)), "Unigine Valley Benchmark"),
        (
            "DB.Browser.for.SQLite-v3.13.1-win64.msi",
            Some(Some(Msi)),
            "DB Browser for SQLite",
        ),
        (
            "VSCodeUserSetup-x64-1.151.1.exe",
            Some(Some(Inno)),
            "Visual Studio Code",
        ),
    ];
    for (name, installer, title) in expected {
        let path = folder.join(name);
        if path.exists() {
            let found = inspect(&path).unwrap();
            assert_eq!((family_of(&found), found.title.as_str()), (installer, title), "{name}");
            assert_eq!(found.companions, Vec::<PathBuf>::new(), "{name}");
            if !name.ends_with("zip") {
                let mut start = Vec::new();
                fs::File::open(&path)
                    .unwrap()
                    .take(1 << 20)
                    .read_to_end(&mut start)
                    .unwrap();
                assert_eq!(code(name, &start), Code::DamagedFile, "{name}, cut off");
            }
        }
    }
}
