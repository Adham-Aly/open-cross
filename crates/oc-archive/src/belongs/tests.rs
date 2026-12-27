use super::*;
use oc_inspect::samples::{self, Pe};
use std::fs;

/// What becomes of `program` when these files lie in a home: the folder that comes along, below it.
fn folder_of(program: &str, files: &[&str]) -> Option<String> {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    for name in files.iter().chain([&program]) {
        // After the bar: `installer`, `needs` with a library, or its maker and product.
        let mut words = name.split(" | ");
        let path = home.join(words.next().unwrap());
        let about = words.next().unwrap_or_default();
        let data = match about {
            _ if !["exe", "msi", "dll"].iter().any(|e| has_extension(&path, &[e])) => b"data".to_vec(),
            "installer" => samples::nsis(),
            "runtime" => crate::components::tests::runtime("Microsoft Windows Desktop Runtime - 8.0.4 (x64)"),
            "reads assets" => Pe {
                overlay: b"assets/logo.png".to_vec(),
                ..Pe::default()
            }
            .build(),
            "" => Pe::default().build(),
            _ => match about.strip_prefix("needs ") {
                Some(library) => Pe {
                    imports: vec![library.into()],
                    ..Pe::default()
                }
                .build(),
                None => Pe {
                    version: ["CompanyName", "ProductName"]
                        .map(|key| (key.into(), about.into()))
                        .into(),
                    ..Pe::default()
                }
                .build(),
            },
        };
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    let i = oc_inspect::inspect(&home.join(program.split(" | ").next().unwrap())).unwrap();
    let folder = program_folder(&i, &home)?;
    Some(folder.strip_prefix(&home).unwrap().to_str().unwrap().to_owned())
}

fn is(folder: &str) -> Option<String> {
    Some(folder.into())
}

#[test]
fn a_program_folder_comes_along() {
    assert_eq!(
        folder_of("Downloads/Game/game.exe", &["Downloads/Game/data.pak"]),
        is("Downloads/Game")
    );
    // Alone in its folder.
    assert_eq!(folder_of("Downloads/New/tool.exe", &[]), is("Downloads/New"));
    // Components, archives with data and helpers do not make it a store room.
    assert_eq!(
        folder_of(
            "stuff/game.exe | needs engine.dll",
            &[
                "stuff/engine.dll",
                "stuff/one.zip",
                "stuff/two.zip",
                "stuff/three.zip",
                "stuff/vcredist_x64.exe | installer",
                "stuff/DXSETUP.exe | installer",
                "stuff/unins000.exe",
            ]
        ),
        is("stuff")
    );
    // Microsoft's installers belong to it under any name.
    let runtimes = [
        "stuff/a.exe | runtime",
        "stuff/b.exe | runtime",
        "stuff/c.exe | runtime",
        "stuff/d.exe | runtime",
        "stuff/data.pak",
    ];
    assert_eq!(folder_of("stuff/game.exe", &runtimes), is("stuff"));
    // Named after the program: what else lies there does not matter.
    let kept = [
        "a/Cool Game/one.iso",
        "a/Cool Game/two.dmg",
        "a/Cool Game/other.exe | installer",
    ];
    assert_eq!(folder_of("a/Cool Game/coolgame.exe", &kept), is("a/Cool Game"));
}

#[test]
fn a_build_comes_with_the_project_it_reads_from() {
    let project = ["code/Rocket/assets/logo.png", "code/Rocket/src/main.cpp"];
    let build = "code/Rocket/x64/Release/Rocket.exe | reads assets";
    assert_eq!(folder_of(build, &project), is("code/Rocket"));
    let own = ["code/Rocket/x64/Release/assets/logo.png", project[0]];
    assert_eq!(folder_of(build, &own), is("code/Rocket"));
    assert_eq!(
        folder_of("Downloads/x64/Release/a.exe | reads assets", &["Downloads/assets/a"]),
        is("Downloads/x64/Release")
    );
}

#[test]
fn from_an_inner_folder_the_whole_comes_along() {
    let unreal = [
        "Games/WindowsNoEditor/Run.exe",
        "Games/WindowsNoEditor/Engine/x",
        "Games/WindowsNoEditor/Run/Content/x",
    ];
    assert_eq!(
        folder_of(
            "Games/WindowsNoEditor/Run/Binaries/Win64/Run-Win64-Shipping.exe",
            &unreal
        ),
        is("Games/WindowsNoEditor")
    );
    assert_eq!(
        folder_of("Games/Kingdom Saga 3/bin/x64/ks3.exe", &[]),
        is("Games/Kingdom Saga 3")
    );
    assert_eq!(
        folder_of("Games/odd/bin/thing.exe", &["Games/odd/data/x"]),
        is("Games/odd")
    );
    // Nothing says that the folder above has to do with it.
    assert_eq!(folder_of("work/bin/tool.exe", &["work/letter.txt"]), is("work/bin"));
    assert_eq!(
        folder_of("Downloads/bin/tool.exe", &["Downloads/data/x"]),
        is("Downloads/bin")
    );
}

#[test]
fn a_loose_program_comes_alone() {
    assert_eq!(
        folder_of(
            "Downloads/game.exe | needs a.dll",
            &["Downloads/a.dll", "Downloads/game_Data/x"]
        ),
        None
    );
    for (program, others) in [
        (
            "installers/putty.exe",
            &[
                "installers/vlc.exe | installer",
                "installers/npp.zip",
                "installers/a.txt",
            ][..],
        ),
        // One library does not make a room full of installers a program folder.
        (
            "installers/putty.exe | needs a.dll",
            &[
                "installers/a.dll",
                "installers/vlc.exe | installer",
                "installers/office.msi | installer",
                "installers/disc.iso",
            ],
        ),
        // Nothing there could be a part of it.
        (
            "tools/putty.exe | PuTTY",
            &["tools/calc.exe | Calculator", "tools/paint.exe | Paint"],
        ),
        // Each game in a folder of its own.
        (
            "Games/tetris.exe",
            &["Games/Doom/doom.exe", "Games/Quake/Quake.exe", "Games/Quake/pak0.pak"],
        ),
    ] {
        assert_eq!(folder_of(program, others), None, "{program}");
    }
    // The same maker: these belong together.
    assert_eq!(folder_of("tools/a.exe | Suite", &["tools/b.exe | Suite"]), is("tools"));
}
