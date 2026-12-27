use super::*;
use oc_inspect::samples::{self, Pe};
use std::fs;

/// A file described in words. One of `nsis`, `msi`, `installshield`, `old` or `junk`; or a program that has what is named of
/// `gui`, `dll`, `debug` and `icon`, and at the end `x86` or `arm64`. What follows a colon is its product name.
fn sample(about: &str) -> Vec<u8> {
    let (about, product) = about.split_once(':').unwrap_or((about, ""));
    let has = |word| about.split(' ').any(|w| w == word);
    let version = [("ProductName", product)].into_iter().filter(|_| !product.is_empty());
    match about {
        "nsis" => samples::nsis(),
        "msi" => samples::msi("Sample", &[]),
        "installshield" => samples::installshield(),
        "old" => samples::dos(),
        "junk" => b"junk".to_vec(),
        _ => Pe {
            gui: has("gui"),
            dll: has("dll"),
            icon: has("icon"),
            machine: match about.rsplit(' ').next() {
                Some("x86") => 0x014c,
                Some("arm64") => 0xaa64,
                _ => 0x8664,
            },
            imports: if has("debug") {
                vec!["MSVCR90D.dll".into()]
            } else {
                Vec::new()
            },
            version: version.map(|(k, v)| (k.into(), v.into())).collect(),
            ..Pe::default()
        }
        .build(),
    }
}

/// Makes a folder with these files and says where it is.
pub(super) fn fill(place: &Path, folder: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = place.join(folder);
    fs::create_dir_all(&folder).unwrap();
    for (name, about) in files {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, sample(about)).unwrap();
    }
    folder
}

fn choose(folder: &str, title: &str, files: &[(&str, &str)]) -> Result<Choice> {
    let dir = tempfile::tempdir().unwrap();
    let folder = fill(dir.path(), folder, files);
    let inside = |p: PathBuf| p.strip_prefix(&folder).unwrap().to_path_buf();
    Ok(match choose_program(&folder, title)? {
        Choice::One(p) => Choice::One(inside(p)),
        Choice::Ask(all) => Choice::Ask(all.into_iter().map(inside).collect()),
        nothing => nothing,
    })
}

fn one(p: &str) -> Choice {
    Choice::One(p.into())
}

fn ask(all: &[&str]) -> Choice {
    Choice::Ask(all.iter().map(PathBuf::from).collect())
}

#[test]
fn a_clear_winner_is_used() {
    let files = [
        ("notepad++.exe", "gui icon"),
        ("updater/GUP.exe", "gui icon"),
        ("plugins/x.dll", "dll"),
    ];
    assert_eq!(choose("npp", "", &files).unwrap(), one("notepad++.exe"));
    let files = [
        ("Game.exe", "gui"),
        ("Launcher.exe", "gui icon"),
        ("UnityCrashHandler64.exe", "gui icon"),
    ];
    assert_eq!(choose("Game 1.2", "", &files).unwrap(), one("Game.exe"));
    let files = [("tool.exe", "console"), ("bin/other.exe", "gui")];
    assert_eq!(choose("x", "", &files).unwrap(), ask(&["bin/other.exe", "tool.exe"]));
}

#[test]
fn of_many_equal_programs_only_the_nearest_are_offered() {
    let deep: Vec<String> = (0..40).map(|n| format!("a/python/lib/t{n:02}.exe")).collect();
    let mut files: Vec<_> = deep.iter().map(|name| (name.as_str(), "gui")).collect();
    files.extend([("program/swriter.exe", "gui"), ("program/soffice.exe", "gui")]);
    let Choice::Ask(offered) = choose("x", "", &files).unwrap() else {
        panic!("one was chosen")
    };
    assert_eq!(offered.len(), 10);
    assert_eq!(
        offered[..2],
        ["program/soffice.exe", "program/swriter.exe"].map(PathBuf::from)
    );
}

#[test]
fn a_program_may_have_a_telling_word_in_its_own_name() {
    let files = [("CrashBandicoot.exe", "gui icon"), ("CrashReporter.exe", "gui icon")];
    assert_eq!(
        choose("Crash Bandicoot 1.0", "", &files).unwrap(),
        one("CrashBandicoot.exe")
    );
    assert_eq!(
        choose("x", "KeyHelper", &[("KeyHelper.exe", "gui")]).unwrap(),
        one("KeyHelper.exe")
    );
    assert_eq!(
        choose("x", "", &[("CrashReporter.exe", "gui")]).unwrap(),
        ask(&["CrashReporter.exe"])
    );
}

#[test]
fn the_title_counts_when_the_folder_has_no_name() {
    let files = [("Putty.exe", "gui"), ("puttygen.exe", "gui"), ("pscp.exe", "console")];
    assert_eq!(
        choose("files", "", &files).unwrap(),
        ask(&["Putty.exe", "puttygen.exe", "pscp.exe"])
    );
    let files = [("Valley.exe", "gui"), ("Browser.exe", "gui")];
    assert_eq!(choose("files", "Valley 1.0", &files).unwrap(), one("Valley.exe"));
}

#[test]
fn an_icon_decides_only_with_a_clear_lead() {
    assert_eq!(
        choose("x", "", &[("a.exe", "gui"), ("b.exe", "gui icon")]).unwrap(),
        ask(&["b.exe", "a.exe"])
    );
    assert_eq!(
        choose("x", "", &[("sub/a.exe", "console"), ("c.exe", "icon")]).unwrap(),
        one("c.exe")
    );
}

#[test]
fn folders_that_only_wrap_others_are_entered() {
    let files = [
        ("Game/Game.exe", "gui"),
        ("Game/tools/Edit.exe", "gui"),
        ("__MACOSX/Game/._Game.exe", "junk"),
    ];
    assert_eq!(choose("files", "", &files).unwrap(), one("Game/Game.exe"));
    // The installer is in the top folder here, and is not further down.
    assert_eq!(choose("files", "", &[("a/s.exe", "nsis")]).unwrap(), one("a/s.exe"));
    let files = [("a/b/s.exe", "nsis"), ("a/b/t.exe", "gui")];
    assert_eq!(choose("files", "", &files).unwrap(), one("a/b/s.exe"));
    let files = [
        ("readme.txt", "junk"),
        ("Game/Game 1.2/bin/game.exe", "gui"),
        ("Game/Game 1.2/data/a", "junk"),
    ];
    assert_eq!(choose("files", "", &files).unwrap(), one("Game/Game 1.2/bin/game.exe"));
}

#[test]
fn a_certain_installer_comes_first() {
    let files = [("Thing.exe", "gui icon"), ("thing-1.0.exe", "nsis"), ("readme.txt", "")];
    assert_eq!(choose("Thing", "", &files).unwrap(), one("thing-1.0.exe"));
    let files = [("setup.exe", "nsis"), ("Thing.msi", "msi")];
    assert_eq!(choose("Thing", "", &files).unwrap(), one("setup.exe"));
    let files = [("Thing-x64.msi", "msi"), ("Thing-x86.MSI", "msi")];
    assert_eq!(choose("Thing", "", &files).unwrap(), one("Thing-x64.msi"));
    let files = [("Thing.msi", "msi"), ("Thing Extras.msi", "msi")];
    assert_eq!(
        choose("Thing", "", &files).unwrap(),
        ask(&["Thing Extras.msi", "Thing.msi"])
    );
}

#[test]
fn uninstallers_and_probable_installers_are_no_certain_ones() {
    let files = [
        ("Thing.exe", "gui"),
        ("unins000.exe", "nsis"),
        ("vcredist_x64.exe", "nsis"),
    ];
    assert_eq!(choose("Thing", "", &files).unwrap(), one("Thing.exe"));
    let files = [("Thing.exe", "gui"), ("Launch.exe", "installshield")];
    assert_eq!(choose("Thing", "", &files).unwrap(), one("Thing.exe"));
    // An installer of the component beside a game is not the game's installer.
    let files = [("Thing.exe", "gui"), ("_CommonRedist/dotnet.exe", "nsis")];
    assert_eq!(choose("Thing", "", &files).unwrap(), one("Thing.exe"));
}

#[test]
fn an_uninstaller_alone_is_not_started_without_asking() {
    assert_eq!(
        choose("x", "", &[("uninstall.exe", "gui")]).unwrap(),
        ask(&["uninstall.exe"])
    );
}

#[test]
fn nothing_to_choose() {
    assert_eq!(choose("x", "", &[]).unwrap(), Choice::None);
    assert_eq!(
        choose("x", "", &[("a.txt", ""), ("b.exe", "dll"), ("c.exe", "junk")]).unwrap(),
        Choice::None
    );
    assert_eq!(
        choose("x", "", &[("a.exe", "old")]).unwrap_err().code,
        Code::Unsupported16Bit
    );
    assert_eq!(
        choose("x", "", &[("a.exe", "old"), ("b.exe", "gui")]).unwrap(),
        one("b.exe")
    );
    assert_eq!(
        choose_program(Path::new("/nowhere/at/all"), "").unwrap_err().code,
        Code::NotFound
    );
}

#[test]
fn links_are_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("x");
    fs::create_dir(&folder).unwrap();
    fs::write(dir.path().join("outside.exe"), sample("gui")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("outside.exe"), folder.join("a.exe")).unwrap();
    std::os::unix::fs::symlink(dir.path(), folder.join("up")).unwrap();
    assert_eq!(choose_program(&folder, "").unwrap(), Choice::None);
}

#[test]
fn a_folder_of_an_installed_program_needs_no_installer() {
    // Something is installed: the program has its files beside it.
    let files = [("Thing.exe", "gui"), ("Thing.pak", "junk"), ("openal.exe", "nsis")];
    assert_eq!(choose("Thing", "", &files).unwrap(), one("Thing.exe"));
    // Only named like installers, with and without something to install.
    let files = [
        ("OLD.EXE", "gui"),
        ("SETUP.EXE", "gui: Old Setup"),
        ("AUTORUN.EXE", "gui icon"),
    ];
    assert_eq!(choose("x", "", &files).unwrap(), one("OLD.EXE"));
    let files = [
        ("OLD.EXE", "gui"),
        ("SETUP.EXE", "installshield"),
        ("data1.cab", "junk"),
    ];
    assert_eq!(choose("x", "", &files).unwrap(), one("SETUP.EXE"));
    let files = [("SETUP.EXE", "gui"), ("AUTORUN.EXE", "gui icon")];
    assert_eq!(choose("x", "", &files).unwrap(), one("SETUP.EXE"));
    let files = [("setup_thing_1.0.exe", "nsis"), ("setup_thing_1.0-1.bin", "junk")];
    assert_eq!(choose("x", "", &files).unwrap(), one("setup_thing_1.0.exe"));
}

#[test]
fn variants_of_one_program_are_one() {
    for (files, wanted) in [
        (&["PaintBox.exe", "PaintBox64.exe"][..], "PaintBox64.exe"),
        (&["x86/Paint.exe", "x64/Paint.exe"], "x64/Paint.exe"),
        (
            &["paint_dx12.exe", "paint_dx11.exe", "paint_vulkan.exe"],
            "paint_dx11.exe",
        ),
        (&["bin/x64/ks3.exe", "bin/x64_dx12/ks3.exe"], "bin/x64/ks3.exe"),
        (
            &["Notes.exe", "app-1.9.0/Notes.exe", "app-1.10.0/Notes.exe"],
            "Notes.exe",
        ),
        (&["app-1.9.0/Notes.exe", "app-1.10.0/Notes.exe"], "app-1.10.0/Notes.exe"),
        (
            &[
                "code/build-aarch64/bin/kart.exe",
                "code/build-i686/bin/kart.exe",
                "code/build-x86_64/bin/kart.exe",
            ],
            "code/build-x86_64/bin/kart.exe",
        ),
        (&["Run.exe", "Run/Binaries/Win64/Run-Win64-Shipping.exe"], "Run.exe"),
    ] {
        let about = |name: &str| match name {
            _ if name.contains("aarch64") => "gui arm64",
            _ if name.contains("64") => "gui",
            _ => "gui x86",
        };
        let files: Vec<_> = files.iter().map(|name| (*name, about(name))).collect();
        assert_eq!(choose("x", "", &files).unwrap(), one(wanted), "{files:?}");
    }
    // Two parts of a series, and two programs that happen to have one name.
    let files = [("Episode 1.exe", "gui"), ("Episode 2.exe", "gui")];
    assert_eq!(
        choose("x", "", &files).unwrap(),
        ask(&["Episode 1.exe", "Episode 2.exe"])
    );
    let files = [("One/tool.exe", "gui"), ("Two/tool.exe", "gui")];
    assert_eq!(choose("x", "", &files).unwrap(), ask(&["One/tool.exe", "Two/tool.exe"]));
}

#[test]
fn a_copy_for_testing_is_no_choice() {
    let files = [("Smoke.exe", "gui icon"), ("Smoked.exe", "gui debug icon")];
    assert_eq!(choose("Smoke", "", &files).unwrap(), one("Smoke.exe"));
}

#[test]
fn a_launcher_is_second_choice() {
    let files = [("Launcher.exe", "gui icon: Saga"), ("bin/Saga.exe", "gui: Saga")];
    assert_eq!(choose("Saga", "", &files).unwrap(), one("bin/Saga.exe"));
    assert_eq!(choose("Saga", "", &files[..1]).unwrap(), one("Launcher.exe"));
    let files = [
        ("Launcher.exe", "gui"),
        ("bin/part-a.exe", "gui"),
        ("bin/part-b.exe", "gui"),
        ("bin/server.exe", "gui"),
    ];
    assert_eq!(choose("Saga", "", &files).unwrap(), one("Launcher.exe"));
}

#[test]
fn a_batch_file_at_the_top_that_starts_the_program() {
    let files = [
        ("unins000.exe", "gui"),
        ("bin/Valley.exe", "gui icon"),
        ("bin/browser.exe", "gui"),
    ];
    let bat = |name: &str| choose_with_batch(&files, name);
    assert_eq!(bat("valley.bat"), one("valley.bat"));
    // Not what a person starts.
    assert_eq!(bat("install.bat"), one("bin/Valley.exe"));
    assert_eq!(bat("clean up.bat"), one("bin/Valley.exe"));
}

fn choose_with_batch(files: &[(&str, &str)], name: &str) -> Choice {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Valley 1.0");
    fs::create_dir_all(folder.join("bin")).unwrap();
    fs::write(folder.join(name), "start bin/browser.exe -config x").unwrap();
    for (name, about) in files {
        fs::write(folder.join(name), sample(about)).unwrap();
    }
    match choose_program(&folder, "").unwrap() {
        Choice::One(p) => Choice::One(p.strip_prefix(&folder).unwrap().into()),
        other => other,
    }
}

#[test]
fn the_folder_tells_as_much_as_the_name() {
    let notepad = "gui icon:Notepad++";
    let updater = "gui icon:WinGup for Notepad++";
    let files = [
        ("notepad++.exe", notepad),
        ("updater/GUP.exe", updater),
        ("updater/gup.xml", "junk"),
    ];
    assert_eq!(
        choose("npp.8.9.9.1.portable.x64", "", &files).unwrap(),
        one("notepad++.exe")
    );
    // Everything is in it: then it is no part of something else.
    let files = [
        ("Game Update 3/data.exe", "gui icon"),
        ("Game Update 3/readme.txt", "junk"),
    ];
    assert_eq!(choose("download", "", &files).unwrap(), one("Game Update 3/data.exe"));
}

/// Folders of real programs as their makers pack them. The first choice of each was wrong once, or needed a question.
#[test]
fn real_folders_that_once_gave_a_question_or_a_wrong_program() {
    for (folder, files, wanted) in [
        // NVIDIA's Direct3D 10 sample "Smoke": a copy for testing lies beside it.
        (
            "Smoke",
            &[
                ("Direct3D/Bin/Smoke.exe", "gui icon x86"),
                ("Direct3D/Bin/Smoked.exe", "gui debug icon x86"),
                ("Direct3D/Source/Smoke/Smoke.cpp", "junk"),
            ][..],
            "Direct3D/Bin/Smoke.exe",
        ),
        // Paint.NET: "dotnet" is in the name of the program, and .NET brings its assembler.
        (
            "paint.net.5.201.9838.36058.portable.x64",
            &[
                ("createdump.exe", "console:Microsoft® .NET"),
                ("ilasm.exe", "console:Microsoft® .NET"),
                ("ildasm.exe", "console:Microsoft® .NET"),
                ("paintdotnet.exe", "gui icon:Paint.NET"),
                ("paintdotnet.dll", "dll"),
            ],
            "paintdotnet.exe",
        ),
        // GravityMark: its shortcut leads to a page in the browser that never comes.
        (
            "GravityMark",
            &[
                ("bin/Browser.exe", "gui icon"),
                ("bin/GravityMark.exe", "gui icon"),
                ("bin/vc_redist.x64.exe", "nsis"),
            ],
            "bin/GravityMark.exe",
        ),
    ] {
        assert_eq!(choose(folder, "", files).unwrap(), one(wanted), "{folder}");
        assert_eq!(choose("New Folder", folder, files).unwrap(), one(wanted), "{folder}");
    }
}
