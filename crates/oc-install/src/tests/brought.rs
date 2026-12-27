//! Microsoft's installers that come with a program, in every shape in which a person can get such a program.

use super::{
    other_work::{inspected, zip},
    *,
};
use crate::How;
use oc_inspect::samples;
use oc_testkit::behaviour::Write;

/// Microsoft's installer of Visual C++ for these programs, by its version details and signature, whatever its file is called.
pub(super) fn visual_c(arch: &str, does: &Behaviour) -> Vec<u8> {
    let name = format!("Microsoft Visual C++ 2015-2022 Redistributable ({arch}) - 14.38.33130");
    let mut file = samples::Pe::named(&name, &name);
    file.version
        .push(("CompanyName".into(), "Microsoft Corporation".into()));
    samples::sign_as_microsoft(&[file.build(), does.trailer()].concat(), &name)
}
/// Puts the DLL that programs of the tests need into Windows' folder.
pub(super) fn works() -> Behaviour {
    Behaviour {
        writes: vec![Write::from(r"C:\windows\system32\mfc140u.dll")],
        ..Behaviour::default()
    }
}

fn game() -> Vec<u8> {
    Pe::new(Arch::X64).imports("mfc140u.dll").build()
}

/// The folder a person has downloaded: the game, its files, and Microsoft's installers in a folder of any name.
fn content(installer: &Behaviour) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("Cave.exe", game()),
        ("data/level.pak", b"level".to_vec()),
        ("Extras/first.exe", visual_c("x86", &Behaviour::exits(99))),
        ("Extras/second.exe", visual_c("x64", installer)),
    ]
}
pub(super) fn lay_out(folder: &Path, files: &[(&str, Vec<u8>)]) {
    for (name, bytes) in files {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

/// Packs a folder with macOS's own tool.
fn seven(folder: &Path) -> PathBuf {
    let archive = folder.with_extension("7z");
    let (beside, name) = (folder.parent().unwrap(), folder.file_name().unwrap());
    let mut tool = std::process::Command::new("/usr/bin/bsdtar");
    let tool = tool.args(["--format", "7zip", "-cf"]).arg(&archive);
    assert!(tool.arg("-C").arg(beside).arg(name).status().unwrap().success());
    archive
}

/// The program is there, with what it needs, and nothing was downloaded: the fetcher of a new bench has nothing.
#[track_caller]
fn assert_complete(bench: &Bench, installed: &Installed) -> BottleFile {
    bench.assert_sound();
    assert_eq!(installed.programs.len(), 1, "cards");
    let (b, at) = bench.store.find(installed.programs[0]).unwrap();
    assert!(target(&b.programs[at]).ends_with(r"\Cave.exe"), "{:?}", b.programs);
    assert_eq!(b.programs.len(), 1, "{:?}", b.programs);
    assert!(
        bench.tree(&b).join("drive_c/windows/system32/mfc140u.dll").exists(),
        "{}",
        bench.logs()
    );
    let kinds: Vec<_> = b.additions.iter().map(|a| (a.kind, a.by, a.program)).collect();
    assert_eq!(
        kinds,
        [(AdditionKind::Component, AddedBy::Automatic, Some(b.programs[at].id))]
    );
    assert!(!bench.logs().contains("first.exe"), "{}", bench.logs());
    b
}

#[test]
fn every_shape_gives_the_same() {
    for shape in [
        "folder",
        "zip",
        "7z",
        "7z in parts",
        "one level deeper",
        "the .exe alone",
        "its crash handler",
        "beside the folder",
    ] {
        let bench = Bench::new();
        let downloads = bench.layout().home.join("Downloads");
        let folder = downloads.join("Cave");
        let files = content(&works());
        let given = match shape {
            "folder" => {
                lay_out(&folder, &files);
                folder
            }
            "zip" => {
                let archive = downloads.join("Cave.zip");
                let files: Vec<_> = files.iter().map(|(n, b)| (format!("Cave/{n}"), b.clone())).collect();
                let files: Vec<_> = files.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
                fs::write(&archive, zip(&files)).unwrap();
                archive
            }
            "7z" => {
                lay_out(&folder, &files);
                let archive = seven(&folder);
                fs::remove_dir_all(&folder).unwrap();
                archive
            }
            "7z in parts" => {
                lay_out(&folder, &files);
                let archive = seven(&folder);
                let bytes = fs::read(&archive).unwrap();
                fs::remove_dir_all(&folder).unwrap();
                fs::remove_file(&archive).unwrap();
                let parts = bytes.chunks(bytes.len() / 3 + 1).enumerate();
                let name = |number: usize| downloads.join(format!("Cave.7z.{number:03}"));
                parts.for_each(|(i, part)| fs::write(name(i + 1), part).unwrap());
                name(2)
            }
            "one level deeper" => {
                lay_out(&folder.join("Cave v1.0"), &files);
                folder
            }
            "the .exe alone" => {
                lay_out(&folder, &files);
                folder.join("Cave.exe")
            }
            "its crash handler" => {
                lay_out(&folder, &files);
                let handler = folder.join("UnityCrashHandler64.exe");
                fs::write(&handler, Pe::new(Arch::X64).build()).unwrap();
                handler
            }
            _ => {
                lay_out(&folder.join("Game"), &files[..2]);
                lay_out(&folder, &files[2..]);
                folder.join("Game/Cave.exe")
            }
        };
        println!("{shape}");
        let installed = bench.install(&inspected(&given)).unwrap();
        let b = assert_complete(&bench, &installed);
        // Which program it is, is asked for every folder, whatever it came in.
        let asked: Vec<usize> = bench.sink.asked.lock().unwrap().iter().map(Vec::len).collect();
        let is_folder = ["folder", "zip", "7z", "7z in parts", "one level deeper"].contains(&shape);
        assert_eq!(asked, if is_folder { vec![3] } else { vec![] }, "{shape}");
        assert_eq!((&*b.name, &*b.programs[0].name), ("Cave", "Cave"));
        assert_eq!(target(&b.programs[0]), r"C:\Programs\Cave\Cave.exe");
    }
}

/// Built by its makers and not packed: it lies deep in the project, and looks for its data from the project's folder.
#[test]
fn a_build_in_its_project() {
    for given in ["", "build/Release/Cave.exe"] {
        let bench = Bench::new();
        let project = bench.layout().home.join("Downloads/Cave");
        let program = [game(), b"assets/level.pak".to_vec()].concat();
        lay_out(
            &project,
            &[
                ("build/Release/Cave.exe", program),
                ("assets/level.pak", b"level".to_vec()),
                ("Extras/second.exe", visual_c("x64", &works())),
            ],
        );
        bench.install(&inspected(&project.join(given))).unwrap();
        bench.assert_sound();
        let b = bench.only_bottle();
        assert_eq!(target(&b.programs[0]), r"C:\Programs\Cave\build\Release\Cave.exe");
        assert_eq!(b.programs[0].work_dir, r"C:\Programs\Cave");
        assert!(bench.tree(&b).join("drive_c/Programs/Cave/assets/level.pak").exists());
    }
}

#[test]
fn only_what_is_needed_runs_and_a_failure_is_none_of_the_install() {
    // It needs nothing.
    let bench = Bench::new();
    let folder = bench.layout().home.join("Downloads/Cave");
    let mut files = content(&works());
    files[0].1 = Pe::new(Arch::X64).build();
    lay_out(&folder, &files);
    bench.install(&inspected(&folder)).unwrap();
    bench.assert_sound();
    assert_eq!(bench.only_bottle().additions, []);
    assert!(!bench.logs().contains("second.exe"), "{}", bench.logs());

    // The one that came along does not work, or not enough: Microsoft's own is downloaded.
    for broken in [Behaviour::exits(5), Behaviour::default()] {
        let bench = Bench::new();
        let folder = bench.layout().home.join("Downloads/Cave");
        lay_out(&folder, &content(&broken));
        for step in oc_help::runtime("vc2022").unwrap().steps {
            let file = [Pe::new(Arch::X86).build(), works().trailer()].concat();
            bench.fetcher.serve(&step.file.file_name, file);
        }
        let installed = bench.install(&inspected(&folder)).unwrap();
        let b = assert_complete(&bench, &installed);
        assert_eq!(b.runtimes.get("vc2022"), Some(&1));
    }

    // Nothing works, and there is no internet. The program is there all the same.
    let bench = Bench::new();
    let folder = bench.layout().home.join("Downloads/Cave");
    lay_out(&folder, &content(&Behaviour::exits(5)));
    assert_eq!(bench.install(&inspected(&folder)).unwrap().programs.len(), 1);
    bench.assert_sound();
    assert_eq!(bench.only_bottle().additions, []);
}

/// Its maker offers an archive in place of an installer.
#[test]
fn a_component_without_an_installer_is_copied_into_place() {
    let step = oc_help::runtime("openal").unwrap().steps.remove(0);
    let sounds = ["for 64 bits", "for 32 bits"];
    let archive = || {
        let files: Vec<_> = step.files.iter().map(|(from, _)| from.as_str()).zip(sounds).collect();
        zip(&files
            .iter()
            .map(|(name, data)| (*name, data.as_bytes().to_vec()))
            .collect::<Vec<_>>())
    };
    let calls = samples::Pe {
        dotnet: true,
        dotnet_names: vec!["OpenAL32.dll".into()],
        ..samples::Pe::default()
    };
    // One loads it as every program does, the other with .NET.
    for game in [Pe::new(Arch::X64).imports("OpenAL32.dll").build(), calls.build()] {
        let bench = Bench::new();
        let folder = bench.layout().home.join("Downloads/Cave");
        lay_out(&folder, &[("Cave.exe", game)]);
        bench.fetcher.serve(&step.file.file_name, archive());
        bench.install(&inspected(&folder)).unwrap();
        bench.assert_sound();
        let b = bench.only_bottle();
        assert_eq!(b.runtimes.get("openal"), Some(&1), "{}", bench.logs());
        assert_eq!(b.additions.len(), 1);
        let drive = bench.layout().tree(b.id, b.live_tree).join("drive_c");
        for ((_, to), sound) in step.files.iter().zip(sounds) {
            assert_eq!(fs::read_to_string(drive.join(to)).unwrap(), sound);
        }
        assert!(!drive.join("opencross/component").exists());
    }
}

#[test]
fn one_that_only_calls_itself_microsofts_does_not_run() {
    let bench = Bench::new();
    let folder = bench.layout().home.join("Downloads/Cave");
    let mut files = content(&works());
    let name = "Microsoft Visual C++ 2015-2022 Redistributable (x64) - 14.38.33130";
    let mut false_one = samples::Pe::named(name, name);
    false_one
        .version
        .push(("CompanyName".into(), "Microsoft Corporation".into()));
    files[3].1 = [false_one.build(), works().trailer()].concat();
    lay_out(&folder, &files);
    assert_eq!(bench.install(&inspected(&folder)).unwrap().programs.len(), 1);
    bench.assert_sound();
    assert!(!bench.logs().contains("second.exe"), "{}", bench.logs());
}

/// A program of an earlier version of OpenCross, before its first start or after it could not start.
#[test]
fn a_program_that_is_there_gets_what_it_lacks() {
    let bench = Bench::new();
    let folder = bench.layout().home.join("Downloads/Cave");
    lay_out(&folder, &content(&Behaviour::exits(5)));
    let installed = bench.install(&inspected(&folder)).unwrap();
    let request = |what| Request {
        job: JobId::new(),
        what,
        bottle: Some(installed.bottle),
        visible: false,
    };
    let program = installed.programs[0];
    let complete = || {
        request(What::Complete {
            program,
            by: AddedBy::Automatic,
        })
    };
    let before = bench.only_bottle();
    assert_eq!(bench.install(&complete()).unwrap_err().code, Code::NothingInstalled);
    assert_eq!(bench.only_bottle(), before);

    // By a folder that only holds Microsoft's installers. As a program of its own it is none.
    let tools = bench.layout().home.join("Downloads/Redist");
    lay_out(&tools, &content(&works())[2..]);
    let alone = file_request(oc_testkit::inspection(&tools, FileKind::Folder), None);
    assert_eq!(bench.install(&alone).unwrap_err().code, Code::ComponentsOnly);
    let given = request(What::Components {
        file: tools,
        program,
        by: AddedBy::Person,
    });
    let done = bench.install(&given).unwrap();
    bench.assert_sound();
    assert_eq!((done.programs.len(), done.added.len()), (0, 1));
    let b = bench.only_bottle();
    assert!(bench.tree(&b).join("drive_c/windows/system32/mfc140u.dll").exists());
    assert_eq!((b.additions[0].by, b.programs.len()), (AddedBy::Person, 1));
    // Now it lacks nothing.
    assert_eq!(bench.install(&complete()).unwrap_err().code, Code::NothingInstalled);

    bench.undo(b.id).unwrap();
    bench.assert_sound();
    assert_eq!(bench.only_bottle(), before);
}

/// One that this app does not offer itself, in two installers, both needed.
#[test]
fn the_dotnet_that_came_with_it() {
    let shared = |name: &str| format!(r"C:\Program Files\dotnet\x64\shared\{name}\host.dll");
    let installer = |name: &str, folder: &str| {
        let puts = Behaviour {
            writes: vec![Write::from(shared(folder).as_str())],
            ..Behaviour::default()
        };
        let mut file = samples::Pe::named(name, name);
        file.version
            .push(("CompanyName".into(), "Microsoft Corporation".into()));
        samples::sign_as_microsoft(&[file.build(), puts.trailer()].concat(), name)
    };
    let config = r#"{"runtimeOptions":{"frameworks":[
        {"name":"Microsoft.NETCore.App","version":"9.0.0"},{"name":"Microsoft.AspNetCore.App","version":"9.0.0"}]}}"#;
    let core = installer("Microsoft .NET Runtime - 9.0.1 (x64)", r"Microsoft.NETCore.App\9.0.1");
    let web = installer(
        "Microsoft ASP.NET Core 9.0.1 - Shared Framework (x64)",
        r"Microsoft.AspNetCore.App\9.0.1",
    );
    let older = installer("Microsoft .NET Runtime - 7.0.20 (x64)", r"Microsoft.NETCore.App\7.0.20");
    let bench = Bench::new();
    let folder = bench.layout().home.join("Downloads/Cave");
    lay_out(
        &folder,
        &[
            ("Cave.exe", Pe::new(Arch::X64).build()),
            ("Cave.runtimeconfig.json", config.into()),
            ("Needs/core.exe", core),
            ("Needs/web.exe", web),
            ("Needs/older.exe", older),
        ],
    );
    bench.install(&inspected(&folder)).unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    let drive = bench.tree(&b).join("drive_c/Program Files/dotnet/x64/shared");
    let there = ["Microsoft.NETCore.App/9.0.1", "Microsoft.AspNetCore.App/9.0.1"].map(|f| drive.join(f).is_dir());
    assert_eq!(there, [true, true], "{}", bench.logs());
    assert!(!drive.join("Microsoft.NETCore.App/7.0.20").exists());
    assert_eq!((b.additions.len(), b.runtimes.len()), (2, 0));
}

/// The person adds the game's folder to the game, because something was missing.
#[test]
fn a_newer_build_brings_what_it_needs() {
    let bench = Bench::new();
    let folder = bench.layout().home.join("Downloads/Cave");
    let mut files = content(&works());
    files[0].1 = Pe::new(Arch::X64).build();
    lay_out(&folder, &files[..2]);
    let id = bench.install(&inspected(&folder)).unwrap().bottle;
    let newer = bench.layout().home.join("Downloads/new/Cave");
    lay_out(&newer, &content(&works()));
    additions::add(&bench, id, How::Build, &newer).unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    assert!(bench.tree(&b).join("drive_c/windows/system32/mfc140u.dll").exists());
    let kinds: Vec<_> = b.additions.iter().map(|a| a.kind).collect();
    assert_eq!(kinds, [AdditionKind::Build, AdditionKind::Component]);
}

/// Some engines need all of Microsoft's Visual C++ runtime where a program counts on it. The engine's own `msvcp140.dll` bears
/// the version of Microsoft's, whose installer then leaves it where it is.
#[test]
fn a_part_of_visual_cpp_is_completed_for_an_engine_that_needs_it() {
    let system = |name: &str| Write::from(format!(r"C:\windows\system32\{name}.dll").as_str());
    let mut installer = app();
    installer.writes.push(system("vcruntime140"));
    // What the bottle has afterwards: is the component noted, and is `msvcp140.dll` the engine's?
    let install = |lacks: bool, brings: &[&str], exit: u32| {
        let bench = Bench::new();
        bench.engine.lacks_visual_cpp.store(lacks, SeqCst);
        let behaviour = Behaviour {
            writes: brings.iter().map(|name| system(name)).collect(),
            exit,
            ..Behaviour::default()
        };
        for step in oc_help::runtime("vc2022").unwrap().steps {
            let file = [Pe::new(Arch::X86).build(), behaviour.trailer()].concat();
            bench.fetcher.serve(&step.file.file_name, file);
        }
        bench.install_app(&installer, None).unwrap();
        bench.assert_sound();
        let b = bench.only_bottle();
        let tree = bench.tree(&b);
        assert!(!tree.join("drive_c/opencross/stand-ins").exists());
        assert_eq!(
            bench.logs().contains("VC_redist.x64.exe /quiet /norestart /repair"),
            lacks && exit == 0
        );
        let msvcp140 = tree.join("drive_c/windows/system32/msvcp140.dll");
        assert!(msvcp140.exists(), "{}", bench.logs());
        (b.runtimes.contains_key("vc2022"), oc_engine::is_builtin(&msvcp140))
    };
    let all = ["vcruntime140_1", "msvcp140", "msvcp140_1", "msvcp140_2"];
    assert_eq!(install(true, &all, 0), (true, false));
    assert_eq!(install(false, &all, 0), (false, true), "this engine's own is good");
    // Nothing of the engine is lost where Microsoft's installer brings no file for it, or fails. The program stays then.
    assert_eq!(install(true, &all[..1], 0), (true, true));
    assert_eq!(install(true, &[], 1603), (false, true));
}
