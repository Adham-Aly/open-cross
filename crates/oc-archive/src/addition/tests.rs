use super::*;
use crate::components::tests::runtime;
use oc_inspect::samples::{self, Pe};
use std::fs;

const VC: &str = "Microsoft Visual C++ 2015-2022 Redistributable (x64) - 14.40.33810";

/// Two places: `drive`, with a program in it, and `given`, with what is dropped.
struct Bottle {
    dir: tempfile::TempDir,
    program: &'static str,
}

fn game(version: &str) -> Vec<u8> {
    let version = [("ProductName", "Rocket"), ("ProductVersion", version)];
    Pe {
        version: version.map(|(k, v)| (k.into(), v.into())).into(),
        ..Pe::default()
    }
    .build()
}
fn dll(machine: u16) -> Vec<u8> {
    Pe {
        dll: true,
        machine,
        ..Pe::default()
    }
    .build()
}
const X64: u16 = 0x8664;
const X86: u16 = 0x014c;

impl Bottle {
    fn new(program: &'static str, there: &[(&str, Vec<u8>)]) -> Self {
        let bottle = Self {
            dir: tempfile::tempdir().unwrap(),
            program,
        };
        for (name, data) in there {
            bottle.write(&format!("drive/Programs/Rocket/{name}"), data);
        }
        bottle
    }
    /// Unity's folders, with two levels and a plug-in.
    fn unity() -> Self {
        Self::new(
            "Rocket.exe",
            &[
                ("Rocket.exe", game("1.0")),
                ("UnityPlayer.dll", dll(X64)),
                ("config.ini", b"old".to_vec()),
                ("Rocket_Data/Plugins/x86_64/fmod.dll", dll(X64)),
                ("Rocket_Data/Levels/one.lvl", vec![1]),
                ("Rocket_Data/Levels/two.lvl", vec![2]),
                ("Mods/readme.txt", vec![]),
            ],
        )
    }
    fn write(&self, name: &str, data: &[u8]) {
        let path = self.dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    fn given(&self, name: &str) -> PathBuf {
        self.dir.path().join("given").join(name)
    }
    fn give(&self, files: &[(&str, Vec<u8>)]) -> &Self {
        for (name, data) in files {
            self.write(&format!("given/{name}"), data);
        }
        self
    }
    fn with<T>(&self, dropped: &[&str], sort: impl Fn(&[PathBuf], &Receiver) -> Result<T>) -> T {
        let drive = self.dir.path().join("drive");
        let program = drive.join("Programs/Rocket").join(self.program);
        let root = root_of(&program, &drive);
        assert_eq!(root, drive.join("Programs/Rocket"));
        let receiver = Receiver {
            program: &program,
            root: &root,
            title: "Rocket",
        };
        let dropped: Vec<PathBuf> = dropped.iter().map(|name| self.given(name)).collect();
        sort(&dropped, &receiver).unwrap()
    }
    fn sort(&self, dropped: &[&str]) -> Addition {
        self.with(dropped, sort_addition)
    }
    /// What goes where; one that replaces something has a mark.
    fn files(&self, dropped: &[&str]) -> Vec<String> {
        match self.sort(dropped) {
            Addition::Files(files) => short(&files),
            other => panic!("{other:?}"),
        }
    }
    fn build(&self, dropped: &[&str]) -> (Vec<String>, String, String) {
        match self.sort(dropped) {
            Addition::Build {
                files,
                program,
                from,
                to,
            } => (short(&files), text(&program), format!("{from} -> {to}")),
            other => panic!("{other:?}"),
        }
    }
}
fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}
fn short(files: &[Placed]) -> Vec<String> {
    let mark = |placed: &Placed| if placed.replaces { "!" } else { "" };
    let mut short: Vec<String> = files.iter().map(|p| text(&p.to) + mark(p)).collect();
    short.sort();
    short
}

#[test]
fn installers_and_components() {
    let bottle = Bottle::unity();
    bottle.give(&[
        ("patch.exe", samples::nsis()),
        ("dlc.msi", samples::msi("Rocket DLC", &[])),
        ("a.exe", runtime(VC)),
        ("Expansion/setup.exe", samples::nsis()),
        ("Expansion/readme.txt", vec![]),
        ("stuff/a.exe", runtime(VC)),
        ("parts/setup.exe", samples::installshield()),
        ("parts/data1.cab", vec![]),
        ("mod.zip", samples::zip(&[("a", b"")])),
    ]);
    assert_eq!(
        bottle.sort(&["patch.exe"]),
        Addition::Installer(bottle.given("patch.exe"))
    );
    assert_eq!(bottle.sort(&["dlc.msi"]), Addition::Installer(bottle.given("dlc.msi")));
    let setup = Addition::Installer(bottle.given("Expansion/setup.exe"));
    assert_eq!(bottle.sort(&["Expansion"]), setup);
    let setup = Addition::Installer(bottle.given("parts/setup.exe"));
    assert_eq!(bottle.sort(&["parts/setup.exe", "parts/data1.cab"]), setup);
    for dropped in [&["a.exe"][..], &["stuff"], &["a.exe", "stuff/a.exe"]] {
        let sorted = bottle.sort(dropped);
        assert!(matches!(sorted, Addition::Components(found) if found[0].component == "vc2022"));
    }
    assert_eq!(bottle.sort(&["mod.zip"]), Addition::Packed(bottle.given("mod.zip")));
    assert_eq!(bottle.sort(&["mod.zip", "patch.exe"]), Addition::Unclear);
}

#[test]
fn libraries_go_where_that_name_is_or_beside_the_program() {
    let bottle = Bottle::unity();
    bottle.give(&[
        ("FMOD.dll", dll(X64)),
        ("missing.dll", dll(X64)),
        ("libs/unityplayer.dll", dll(X64)),
        ("libs/missing.dll", dll(X64)),
        ("libs/read me.txt", vec![]),
    ]);
    assert_eq!(bottle.files(&["FMOD.dll"]), ["Rocket_Data/Plugins/x86_64/fmod.dll!"]);
    assert_eq!(bottle.files(&["missing.dll"]), ["missing.dll"]);
    assert_eq!(bottle.files(&["missing.dll", "FMOD.dll"]).len(), 2);
    // A folder with nothing but libraries is only a wrapping.
    bottle.give(&[("only/dlls/missing.dll", dll(X64)), ("only/read me.txt", vec![])]);
    assert_eq!(bottle.files(&["only"]), ["missing.dll"]);
}

#[test]
fn a_folder_around_a_library_is_only_a_wrapping() {
    let bottle = Bottle::unity();
    bottle.give(&[
        ("a/Pack/missing.dll", dll(X64)),
        ("a/Pack/textures/sky.png", vec![]),
        ("b/missing.dll", dll(X86)),
        ("b/textures/sky.png", vec![]),
        ("c/patch/Mods/a.cfg", vec![]),
        ("c/patch/missing.dll", dll(X86)),
    ]);
    assert_eq!(bottle.files(&["a"]), ["missing.dll", "textures/sky.png"]);
    for (folder, name) in [("b", "b/missing.dll"), ("c", "c/patch/missing.dll")] {
        let unfit = Addition::Unfit(vec![(bottle.given(name), vec![Arch::X86])]);
        assert_eq!(bottle.sort(&[folder]), unfit);
    }
}

#[test]
fn a_library_has_to_fit() {
    let bottle = Bottle::unity();
    bottle.give(&[
        ("missing.dll", dll(X86)),
        ("fmod.dll", dll(X86)),
        ("arm.dll", dll(0xaa64)),
        ("both/x86/missing.dll", dll(X86)),
        ("both/x64/missing.dll", dll(X64)),
    ]);
    for (name, arch) in [
        ("missing.dll", Arch::X86),
        ("fmod.dll", Arch::X86),
        ("arm.dll", Arch::Arm64),
    ] {
        assert_eq!(
            bottle.sort(&[name]),
            Addition::Unfit(vec![(bottle.given(name), vec![arch])])
        );
    }
    // Of a set for several processors the right one is taken.
    let Addition::Files(files) = bottle.sort(&["both"]) else {
        panic!()
    };
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].from, bottle.given("both/x64/missing.dll"));

    let small = Pe {
        machine: X86,
        ..Pe::default()
    };
    let bottle = Bottle::new(
        "Rocket.exe",
        &[("Rocket.exe", small.build()), ("helper64/hook.dll", dll(X64))],
    );
    bottle.give(&[("missing.dll", dll(X64)), ("hook.dll", dll(X64))]);
    assert!(matches!(bottle.sort(&["missing.dll"]), Addition::Unfit(_)));
    // This one is for another program in the same folder.
    assert_eq!(bottle.files(&["hook.dll"]), ["helper64/hook.dll!"]);
}

#[test]
fn folders_lie_where_their_content_is_known() {
    let bottle = Bottle::unity();
    bottle.give(&[
        ("patch/rocket_data/levels/two.lvl", vec![]),
        ("patch/rocket_data/levels/three.lvl", vec![]),
        ("patch/notes.txt", vec![]),
        ("wrapped/mod 1.2/Mods/fast/a.cfg", vec![]),
        ("Levels/four.lvl", vec![]),
        ("Skins/red.png", vec![]),
    ]);
    assert_eq!(
        bottle.files(&["patch"]),
        [
            "Rocket_Data/Levels/three.lvl",
            "Rocket_Data/Levels/two.lvl!",
            "notes.txt"
        ]
    );
    assert_eq!(bottle.files(&["wrapped"]), ["Mods/fast/a.cfg"]);
    assert_eq!(bottle.files(&["Levels"]), ["Rocket_Data/Levels/four.lvl"]);
    assert_eq!(bottle.files(&["Skins"]), ["Skins/red.png"]);
}

#[test]
fn other_files_have_a_place_only_when_the_person_says_so() {
    let bottle = Bottle::unity();
    bottle.give(&[
        ("config.ini", vec![]),
        ("five.lvl", vec![]),
        ("song.ogg", vec![]),
        ("a.zip", samples::zip(&[("a", b"")])),
        ("Tool.exe", samples::program()),
    ]);
    let forced = |name: &str| bottle.with(&[name], as_files);
    for (name, place) in [
        ("config.ini", "config.ini!"),
        ("five.lvl", "Rocket_Data/Levels/five.lvl"),
        ("song.ogg", "song.ogg"),
        ("Tool.exe", "Tool.exe"),
    ] {
        let Addition::Files(files) = forced(name) else {
            panic!("{name}")
        };
        assert_eq!(short(&files), [place]);
    }
    assert_eq!(bottle.sort(&["song.ogg"]), Addition::Document(bottle.given("song.ogg")));
    assert_eq!(
        bottle.sort(&["config.ini"]),
        Addition::Document(bottle.given("config.ini"))
    );
    assert_eq!(bottle.files(&["config.ini", "five.lvl"]).len(), 2);
    assert!(matches!(forced("a.zip"), Addition::Packed(_)));
    assert_eq!(bottle.sort(&["Tool.exe"]), Addition::Unclear);
}

#[test]
fn a_game_opens_no_unknown_files() {
    let drawing = Pe {
        imports: vec!["d3d11.dll".into()],
        ..Pe::default()
    };
    let game = Bottle::new("Rocket.exe", &[("Rocket.exe", drawing.build())]);
    let editor = Bottle::new("Rocket.exe", &[("Rocket.exe", samples::program())]);
    for bottle in [&game, &editor] {
        bottle.give(&[("levels.pak", vec![]), ("film.MKV", vec![])]);
        // A player draws like a game.
        assert_eq!(bottle.sort(&["film.MKV"]), Addition::Document(bottle.given("film.MKV")));
    }
    assert_eq!(game.sort(&["levels.pak"]), Addition::Unclear);
    assert_eq!(
        editor.sort(&["levels.pak"]),
        Addition::Document(editor.given("levels.pak"))
    );
}

#[test]
fn another_build_of_the_program() {
    let bottle = Bottle::unity();
    let new = [
        ("Rocket 1.1/Rocket.exe", game("1.1")),
        ("Rocket 1.1/unityplayer.dll", dll(X64)),
        ("Rocket 1.1/Rocket_Data/Levels/two.lvl", vec![]),
        ("Rocket 1.1/Rocket_Data/new.bin", vec![]),
        ("Rocket 1.1/redist/a.exe", runtime(VC)),
    ];
    bottle.give(&new);
    let wrapped: Vec<(String, Vec<u8>)> = new.iter().map(|(n, d)| (format!("wrap/{n}"), d.clone())).collect();
    let wrapped: Vec<(&str, Vec<u8>)> = wrapped.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
    bottle.give(&wrapped);
    for dropped in ["Rocket 1.1", "wrap"] {
        let (files, program, versions) = bottle.build(&[dropped]);
        assert_eq!((program.as_str(), versions.as_str()), ("Rocket.exe", "1.0 -> 1.1"));
        let expected = [
            "Rocket.exe!",
            "Rocket_Data/Levels/two.lvl!",
            "Rocket_Data/new.bin",
            "UnityPlayer.dll!",
            "redist/a.exe",
        ];
        assert_eq!(files, expected, "{dropped}");
    }
    // The program alone, as a developer builds it, and one with its version in the name.
    let (files, ..) = bottle.build(&["Rocket 1.1/Rocket.exe"]);
    assert_eq!(files, ["Rocket.exe!"]);
    bottle.give(&[("Rocket-1.2.exe", game("1.2"))]);
    let (files, program, _) = bottle.build(&["Rocket-1.2.exe"]);
    assert_eq!(
        (files[0].as_str(), program.as_str()),
        ("Rocket-1.2.exe", "Rocket-1.2.exe")
    );
}

#[test]
fn a_build_of_a_program_further_down() {
    let plain = || Pe::default().build();
    let there = [
        ("bin/Rocket.exe", plain()),
        ("bin/core.dll", dll(X64)),
        ("data/a.pak", vec![]),
    ];
    let bottle = Bottle::new("bin/Rocket.exe", &there);
    bottle.give(&[
        ("new/bin/Rocket.exe", plain()),
        ("new/data/a.pak", vec![]),
        ("x64/Release/Rocket.exe", plain()),
        ("x64/Release/core.dll", dll(X64)),
    ]);
    assert_eq!(bottle.build(&["new"]).0, ["bin/Rocket.exe!", "data/a.pak!"]);
    assert_eq!(bottle.build(&["x64"]).0, ["bin/Rocket.exe!", "bin/core.dll!"]);
    let both = ["x64/Release/Rocket.exe", "x64/Release/core.dll"];
    assert_eq!(bottle.build(&both).0, ["bin/Rocket.exe!", "bin/core.dll!"]);
}

#[test]
fn another_program() {
    let bottle = Bottle::unity();
    bottle.give(&[
        // Another game of the same engine.
        ("Boat/Boat.exe", Pe::named("Boat", "Boat").build()),
        ("Boat/Boat_Data/a", vec![]),
        ("Boat/UnityPlayer.dll", dll(X64)),
        // The same file name, and another product.
        ("Other/Rocket.exe", Pe::named("Submarine", "x").build()),
        ("Other/Rocket.pak", vec![]),
        ("Second/Rocket.exe", Pe::named("Rocket 2: Return", "x").build()),
        ("Second/Rocket_Data/a", vec![]),
        ("Tools/tool.exe", samples::program()),
    ]);
    assert_eq!(
        bottle.sort(&["Boat"]),
        Addition::NewProgram(bottle.given("Boat/Boat.exe"))
    );
    let other = Addition::NewProgram(bottle.given("Other/Rocket.exe"));
    assert_eq!(bottle.sort(&["Other"]), other);
    assert_eq!(bottle.sort(&["Second"]), Addition::Unclear);
    assert_eq!(bottle.sort(&["Tools"]), Addition::Unclear);
    // A program that brings what belongs into the folders of this one.
    bottle.give(&[("Mod/loader.exe", samples::program()), ("Mod/Mods/x.cfg", vec![])]);
    assert_eq!(bottle.files(&["Mod"]), ["Mods/x.cfg", "loader.exe"]);
}

/// Folders with names like "data" are in most programs, and two that have them have nothing to do with each other.
#[test]
fn another_program_with_folders_of_the_same_names() {
    let valley = Bottle::new(
        "Rocket.exe",
        &[("Rocket.exe", game("1.0")), ("data/levels.pak", vec![1])],
    );
    let garden = Pe::named("Moss Garden", "Moss Garden").build();
    valley.give(&[
        ("Moss Garden/MossGarden.exe", garden.clone()),
        ("Moss Garden/data/moss.pak", vec![]),
        // As an archive with this folder in it is unpacked.
        ("given-0/Moss Garden/MossGarden.exe", garden.clone()),
        ("given-0/Moss Garden/data/moss.pak", vec![]),
        // Even a file of the same name makes it no part of this one.
        ("Same/MossGarden/MossGarden.exe", garden.clone()),
        ("Same/MossGarden/data/levels.pak", vec![]),
        // Two programs: which one is meant is asked later.
        ("Set/Moss Garden/MossGarden.exe", garden.clone()),
        ("Set/Moss Garden/MossGardenPlus.exe", garden.clone()),
        ("Set/Moss Garden/data/moss.pak", vec![]),
        // Without a name of its own nobody can tell what it is for.
        ("given-1/tool.exe", garden.clone()),
        ("given-1/data/moss.pak", vec![]),
        // No program in it: a mod.
        ("Mod/data/new.pak", vec![]),
    ]);
    for (dropped, program) in [
        ("Moss Garden", "Moss Garden/MossGarden.exe"),
        ("given-0", "given-0/Moss Garden/MossGarden.exe"),
        ("Same", "Same/MossGarden/MossGarden.exe"),
        ("Set", "Set/Moss Garden/MossGarden.exe"),
    ] {
        assert_eq!(
            valley.sort(&[dropped]),
            Addition::NewProgram(valley.given(program)),
            "{dropped}"
        );
    }
    assert_eq!(valley.sort(&["given-1"]), Addition::Unclear);
    assert_eq!(valley.files(&["Mod"]), ["data/new.pak"]);
}

/// Two games of one maker are two games. A tool of the maker for this one names it.
#[test]
fn another_program_of_the_same_maker() {
    let of = |product: &str| {
        let version = [("CompanyName", "Small Hours"), ("ProductName", product)];
        let version = version.into_iter().filter(|(_, text)| !text.is_empty());
        Pe {
            version: version.map(|(k, v)| (k.into(), v.into())).collect(),
            ..Pe::default()
        }
        .build()
    };
    let valley = Bottle::new(
        "Valley.exe",
        &[("Valley.exe", of("Lantern Valley")), ("data/a.pak", vec![1])],
    );
    valley.give(&[
        ("Moss Garden/MossGarden.exe", of("Moss Garden")),
        ("Moss Garden/data/moss.pak", vec![]),
        ("Editor/edit.exe", of("Lantern Valley Editor")),
        ("Editor/data/brushes.pak", vec![]),
        ("Nameless/fix.exe", of("")),
        ("Nameless/data/fix.pak", vec![]),
    ]);
    let garden = valley.given("Moss Garden/MossGarden.exe");
    assert_eq!(valley.sort(&["Moss Garden"]), Addition::NewProgram(garden));
    assert_eq!(valley.sort(&["Moss Garden/MossGarden.exe"]), Addition::Unclear);
    assert_eq!(valley.files(&["Editor"]), ["data/brushes.pak", "edit.exe"]);
    assert_eq!(valley.files(&["Nameless"]), ["data/fix.pak", "fix.exe"]);
}

/// A loader for mods says with the place of its files where it belongs.
#[test]
fn a_foreign_tool_with_files_of_this_program() {
    let valley = Bottle::new(
        "Rocket.exe",
        &[
            ("Rocket.exe", game("1.0")),
            ("data/levels.pak", vec![1]),
            ("readme.txt", vec![]),
            ("SDL2.dll", dll(X64)),
        ],
    );
    let tool = samples::program();
    valley.give(&[
        ("Patch/patcher.exe", tool.clone()),
        ("Patch/data/levels.pak", vec![2]),
        ("Other/patcher.exe", tool.clone()),
        ("Other/readme.txt", vec![]),
        ("Other/SDL2.dll", dll(X64)),
    ]);
    assert_eq!(valley.files(&["Patch"]), ["data/levels.pak!", "patcher.exe"]);
    assert_eq!(valley.sort(&["Other"]), Addition::Unclear);
}

#[test]
fn the_folder_of_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let drive = dir.path().join("c");
    for (program, root) in [
        ("Program Files/Rocket/Rocket.exe", "Program Files/Rocket"),
        ("Program Files/Rocket/bin/x64/Rocket.exe", "Program Files/Rocket"),
        ("Program Files/Maker/Rocket/Rocket.exe", "Program Files/Maker/Rocket"),
        ("Program Files/bin/Rocket.exe", "Program Files/bin"),
        ("Programs/Shooter/Shooter/Binaries/Win64/S.exe", "Programs/Shooter"),
        ("Rocket.exe", ""),
        (
            "users/user/AppData/Local/Programs/Rocket/Rocket.exe",
            "users/user/AppData/Local/Programs/Rocket",
        ),
    ] {
        fs::create_dir_all(drive.join(program).parent().unwrap()).unwrap();
        fs::create_dir_all(drive.join("Programs/Shooter/Engine")).unwrap();
        assert_eq!(root_of(&drive.join(program), &drive), drive.join(root), "{program}");
    }
}
