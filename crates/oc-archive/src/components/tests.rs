use super::*;
use crate::{Choice, choose_program};
use oc_inspect::samples::{self, Pe, sign_as_microsoft};
use std::fs;

pub(crate) fn runtime(text: &str) -> Vec<u8> {
    let version = [
        ("CompanyName", "Microsoft Corporation"),
        ("FileDescription", text),
        ("ProductName", text),
    ];
    let pe = Pe {
        machine: 0x014c,
        extra_section: Some(".wixburn".into()),
        version: version.map(|(k, v)| (k.into(), v.into())).into(),
        ..Pe::default()
    };
    sign_as_microsoft(&pe.build(), text)
}

const NEW: &str = "Microsoft Visual C++ 2015-2022 Redistributable (x64) - 14.40.33810";
const OLD: &str = "Microsoft Visual C++ 2015-2022 Redistributable (x64) - 14.9.33130";
const DOTNET: &str = "Microsoft Windows Desktop Runtime - 8.0.4 (x64)";

struct Given(tempfile::TempDir);
impl Given {
    fn new(files: &[(&str, Vec<u8>)]) -> Self {
        let given = Self(tempfile::tempdir().unwrap());
        for (name, data) in files {
            fs::create_dir_all(given.path(name).parent().unwrap()).unwrap();
            fs::write(given.path(name), data).unwrap();
        }
        given
    }
    /// With links in it resolved: temporary folders are behind one.
    fn path(&self, name: &str) -> PathBuf {
        self.0.path().canonicalize().unwrap().join(name)
    }
    fn chosen(&self, folder: &str) -> Choice {
        choose_program(&self.path(folder), "").unwrap()
    }
    fn found(&self, program: &str) -> Vec<String> {
        let found = redistributables(&self.path(program), &self.path("Home")).unwrap();
        found.iter().map(|r| format!("{} {}", r.component, r.version)).collect()
    }
}

/// The program, its data, and Microsoft's installers in a folder of any name with files of any name.
fn program_with_runtimes(top: &str) -> Given {
    let at = |name: &str| format!("Home/Downloads/{top}{name}");
    let files = [
        (
            at("Rocket.exe"),
            Pe {
                icon: true,
                ..Pe::named("Rocket", "Rocket")
            }
            .build(),
        ),
        (at("Rocket_Data/a.assets"), vec![1]),
        (
            at("UnityPlayer.dll"),
            Pe {
                dll: true,
                ..Pe::default()
            }
            .build(),
        ),
        (at("UnityCrashHandler64.exe"), samples::program()),
        (at("put these on first/one.exe"), runtime(NEW)),
        (at("put these on first/two.exe"), runtime(DOTNET)),
        (at("put these on first/old/three.exe"), runtime(OLD)),
    ];
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(name, data)| (name.as_str(), data.clone())).collect();
    Given::new(&files)
}

#[test]
fn the_same_result_in_every_shape() {
    let all = ["dotnet8-x64 8.0.4", "vc2022 14.40.33810", "vc2022 14.9.33130"];
    for top in ["Rocket/", "Rocket 1.2/Rocket/", "files/", "files/Windows/x64/"] {
        let given = program_with_runtimes(top);
        let first = top.split('/').next().unwrap();
        let program = format!("Home/Downloads/{top}Rocket.exe");
        assert_eq!(
            given.chosen(&format!("Home/Downloads/{first}")),
            Choice::One(given.path(&program)),
            "{top}"
        );
        assert_eq!(given.found(&program), all, "{top}");
    }
}

#[test]
fn a_folder_beside_that_of_the_program() {
    let given = Given::new(&[
        ("Home/Downloads/Disk/Rocket/Rocket.exe", samples::program()),
        ("Home/Downloads/Disk/Rocket/Rocket.pak", vec![]),
        ("Home/Downloads/Disk/needed/a.exe", runtime(NEW)),
        ("Home/Downloads/Disk/b.exe", runtime(DOTNET)),
        ("Home/Downloads/Disk/Other game/c.exe", runtime(OLD)),
        ("Home/Downloads/Disk/Other game/Other.exe", samples::program()),
        ("Home/Downloads/not mine/d.exe", runtime(OLD)),
    ]);
    assert_eq!(
        given.found("Home/Downloads/Disk/Rocket/Rocket.exe"),
        ["dotnet8-x64 8.0.4", "vc2022 14.40.33810"]
    );
}

#[test]
fn a_program_alone_among_other_things() {
    let given = Given::new(&[
        ("Home/Downloads/tool.exe", samples::program()),
        ("Home/Downloads/VC_redist.x64.exe", runtime(NEW)),
        ("Home/Downloads/Redist/d.exe", runtime(OLD)),
    ]);
    assert_eq!(given.found("Home/Downloads/tool.exe"), ["vc2022 14.40.33810"]);
}

#[test]
fn nothing_but_installers_of_microsoft() {
    let given = Given::new(&[
        ("Redist/a.exe", runtime(NEW)),
        ("Redist/net/b.exe", runtime(DOTNET)),
        ("Redist/readme.txt", vec![]),
        ("Mixed/a.exe", runtime(NEW)),
        ("Mixed/Tool.exe", samples::program()),
        ("Setup/a.exe", runtime(NEW)),
        ("Deep/a.exe", runtime(NEW)),
        ("Deep/Rocket/Rocket.exe", samples::nsis()),
        ("Setup/Rocket.exe", samples::nsis()),
    ]);
    let Choice::Components(found) = given.chosen("Redist") else {
        panic!()
    };
    let found: Vec<&str> = found.iter().map(|r| r.component.as_str()).collect();
    assert_eq!(found, ["vc2022", "dotnet8-x64"]);
    assert_eq!(given.chosen("Mixed"), Choice::One(given.path("Mixed/Tool.exe")));
    assert_eq!(given.chosen("Setup"), Choice::One(given.path("Setup/Rocket.exe")));
    assert_eq!(given.chosen("Deep"), Choice::One(given.path("Deep/Rocket/Rocket.exe")));
}

/// Its own installer beside the program, which is there already.
#[test]
fn a_setup_file_and_the_installed_program() {
    let dll = Pe {
        dll: true,
        ..Pe::default()
    }
    .build();
    let rocket = Pe {
        imports: vec!["fly.dll".into()],
        ..Pe::named("Rocket", "Rocket")
    }
    .build();
    let setup = |product: &str| samples::msi(product, &[]);
    let given = Given::new(&[
        ("A/Rocket Setup.msi", setup("Rocket")),
        ("A/App/Rocket.exe", rocket.clone()),
        ("A/App/fly.dll", dll.clone()),
        ("B/Rocket.msi", setup("Rocket")),
        ("B/Rocket.exe", rocket.clone()),
        ("B/fly.dll", dll.clone()),
        ("B/net/a.exe", runtime(DOTNET)),
        // Both may be meant: the folder is called like the program, and the installer like something else.
        ("Rocket/Station.msi", setup("Station")),
        ("Rocket/App/Rocket.exe", rocket.clone()),
        ("Rocket/App/fly.dll", dll.clone()),
        // An extra of what is to be installed.
        ("C/Station.msi", setup("Station")),
        ("C/Extras/Rocket.exe", rocket),
        ("C/Extras/fly.dll", dll),
    ]);
    assert_eq!(given.chosen("A"), Choice::One(given.path("A/App/Rocket.exe")));
    assert_eq!(given.chosen("B"), Choice::One(given.path("B/Rocket.exe")));
    let both = ["Rocket/App/Rocket.exe", "Rocket/Station.msi"].map(|name| given.path(name));
    assert_eq!(given.chosen("Rocket"), Choice::Ask(both.into()));
    assert_eq!(given.chosen("C"), Choice::One(given.path("C/Station.msi")));
}
