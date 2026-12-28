//! Set-up files that a person picks because a program does not start.

use super::{
    brought::{lay_out, visual_c, works},
    other_work::inspected,
    *,
};
use oc_testkit::behaviour::Write;

/// A game with a folder of set-up files, which stays with it.
pub(super) fn game(bench: &Bench) -> BottleFile {
    let folder = bench.layout().home.join("Downloads/Cave");
    let setup = |does: &Behaviour| [Pe::new(Arch::X86).build(), does.trailer()].concat();
    let extra = Behaviour {
        writes: vec![Write::from(r"C:\Program Files\Codec\codec.dll")],
        ..Behaviour::default()
    };
    lay_out(
        &folder,
        &[
            ("Cave.exe", Pe::new(Arch::X64).build()),
            ("Extras/vc.exe", visual_c("x64", &works())),
            ("Extras/vc x86.exe", visual_c("x86", &works())),
            ("Extras/codec setup.exe", setup(&extra)),
            ("Extras/broken setup.exe", setup(&Behaviour::exits(7))),
            ("Extras/first.bat", b"@echo off\r\nexit 0\r\n".to_vec()),
        ],
    );
    let id = bench.install(&inspected(&folder.join("Cave.exe"))).unwrap().bottle;
    bench.assert_sound();
    bench.store.load(id).unwrap()
}

pub(super) fn request(b: &BottleFile, files: &[PathBuf]) -> Request {
    Request {
        job: JobId::new(),
        what: What::SetUp {
            files: files.to_vec(),
            program: b.programs[0].id,
        },
        bottle: Some(b.id),
        visible: false,
    }
}
fn run(bench: &Bench, b: &BottleFile, files: &[PathBuf]) -> Result<Installed> {
    bench.install(&request(b, files))
}

#[test]
fn they_run_one_after_another_with_one_restore_point() {
    let bench = Bench::new();
    let b = game(&bench);
    let kept = bench.tree(&b).join("drive_c/Programs/Cave/Extras");
    let order = ["codec setup.exe", "broken setup.exe", "vc.exe", "first.bat"];
    let done = run(&bench, &b, &order.map(|name| kept.join(name))).unwrap();
    bench.assert_sound();
    let after = bench.only_bottle();
    assert_eq!((after.live_tree, after.previous_tree), (2, Some(1)));
    assert_eq!(after.programs, b.programs, "no new card");
    let failed: Vec<_> = done.failed.iter().map(|f| (f.name.as_str(), f.code)).collect();
    assert_eq!(failed, [("broken setup.exe", Code::InstallerFailed)]);
    let kinds: Vec<_> = after.additions.iter().map(|a| (a.kind, a.by, a.program)).collect();
    let is = |kind| (kind, AddedBy::Person, Some(b.programs[0].id));
    assert_eq!(
        kinds,
        [
            is(AdditionKind::Installer),
            is(AdditionKind::Component),
            is(AdditionKind::Installer)
        ]
    );
    let drive = bench.tree(&after).join("drive_c");
    assert!(drive.join("windows/system32/mfc140u.dll").exists());
    assert!(drive.join("Program Files/Codec/codec.dll").exists());
    let logs = bench.logs();
    let at = |name: &str| logs.find(name).unwrap_or_else(|| panic!("{name} did not run: {logs}"));
    assert!(at("codec setup.exe") < at("vc.exe") && at("vc.exe") < at("first.bat"));

    bench.undo(b.id).unwrap();
    bench.assert_sound();
    assert_eq!(bench.only_bottle(), b);
    assert!(!bench.tree(&b).join("drive_c/Program Files/Codec").exists());
}

/// Microsoft calls both the same. Only one has run, so only one is listed.
#[test]
fn the_component_for_other_programs_has_another_name() {
    let bench = Bench::new();
    let b = game(&bench);
    let kept = bench.tree(&b).join("drive_c/Programs/Cave/Extras");
    run(&bench, &b, &["vc x86.exe", "vc.exe"].map(|name| kept.join(name))).unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    let names: Vec<_> = b.additions.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Visual C++ 2022 (x86)", "Visual C++ 2022"]);
}

#[test]
fn when_none_works_nothing_has_happened() {
    let bench = Bench::new();
    let b = game(&bench);
    let kept = bench.tree(&b).join("drive_c/Programs/Cave/Extras");
    let e = run(&bench, &b, &[kept.join("broken setup.exe")]).unwrap_err();
    assert_eq!(
        (e.code, e.params["name"].as_str(), e.params["exit"].as_str()),
        (Code::InstallerFailed, "broken setup.exe", "7")
    );
    assert_eq!(run(&bench, &b, &[]).unwrap_err().code, Code::NotFound);
    bench.assert_sound();
    assert_eq!(bench.only_bottle(), b);
}

/// Such as one that was damaged on its way.
#[test]
fn a_component_whose_installer_fails_comes_from_microsoft() {
    let bench = Bench::new();
    let b = game(&bench);
    let vc = bench.tree(&b).join("drive_c/Programs/Cave/Extras/vc.exe");
    fs::write(&vc, visual_c("x64", &Behaviour::exits(1603))).unwrap();
    // Without the internet it is the failure of the file that counts.
    let e = run(&bench, &b, std::slice::from_ref(&vc)).unwrap_err();
    assert_eq!(
        (e.code, e.params["name"].as_str(), e.params["exit"].as_str()),
        (Code::InstallerFailed, "vc.exe", "1603")
    );
    bench.assert_sound();
    assert_eq!(bench.only_bottle(), b);

    let ours = [Pe::new(Arch::X86).build(), works().trailer()].concat();
    for file in ["VC_redist.x86.exe", "VC_redist.x64.exe"] {
        bench.fetcher.serve(file, ours.clone());
    }
    let done = run(&bench, &b, &[vc]).unwrap();
    bench.assert_sound();
    assert_eq!(done.failed.len(), 0);
    let after = bench.only_bottle();
    assert_eq!(after.additions[0].name, "Visual C++ 2022");
    assert!(bench.tree(&after).join("drive_c/windows/system32/mfc140u.dll").exists());
    assert!(bench.logs().contains("Now the one from Microsoft"), "{}", bench.logs());
}

/// The others would have been put on top of a tree whose registry does not fit its files.
#[test]
fn when_the_registry_is_lost_all_of_them_run_again() {
    let bench = Bench::new();
    let b = game(&bench);
    let kept = bench.tree(&b).join("drive_c/Programs/Cave/Extras");
    let files = ["vc x86.exe", "vc.exe"].map(|name| kept.join(name));
    bench.engine.kill_next_server();
    run(&bench, &b, &files).unwrap();
    bench.assert_sound();
    let after = bench.only_bottle();
    assert_eq!((after.live_tree, after.additions.len()), (2, 2));
    assert_eq!(bench.logs().matches("Once more from the beginning").count(), 1);

    bench.undo(b.id).unwrap();
    bench.engine.kill_next_servers(2);
    let e = run(&bench, &b, &files).unwrap_err();
    assert_eq!(
        (e.code, e.params["name"].as_str()),
        (Code::InstallNotSaved, "vc x86.exe")
    );
    bench.assert_sound();
    assert_eq!(bench.only_bottle(), b);
}

/// One from anywhere on the Mac, which brings a program of its own.
#[test]
fn an_installer_from_elsewhere() {
    let bench = Bench::new();
    let b = game(&bench);
    let file = bench.download("Launcher Setup.exe", &app());
    let done = run(&bench, &b, &[file]).unwrap();
    bench.assert_sound();
    let after = bench.only_bottle();
    assert_eq!((done.programs.len(), done.added.len()), (1, 1));
    assert_eq!(after.programs[0], b.programs[0]);
    assert!(after.programs.iter().any(|p| p.name == "App"));
}
