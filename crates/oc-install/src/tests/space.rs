//! What has to be free before anything is written.

use super::{
    brought::{lay_out, visual_c, works},
    other_work::inspected,
    *,
};
use crate::needed_space;

/// What Windows writes, and what stays free.
const ALWAYS: u64 = KEPT_FREE + 10_000_000;

struct Place {
    bench: Bench,
    folder: PathBuf,
}
impl Place {
    /// A program with a library, an installer in two parts, and what a program may lack.
    fn new() -> Self {
        let bench = Bench::new();
        let folder = bench.layout().home.join("Downloads/Given");
        let setup = [Pe::new(Arch::X86).build(), Behaviour::exits(0).trailer()].concat();
        lay_out(
            &folder,
            &[
                ("Fx/Fx.exe", Pe::new(Arch::X64).build()),
                ("Fx/data.pak", vec![1; 70_000]),
                ("Old/Old.exe", Pe::new(Arch::X64).imports("mfc140u.dll").build()),
                ("Setup/Big setup.exe", setup),
                ("Parts/engine.dll", vec![1; 5_000]),
                ("Parts/more/data", vec![1; 6_000]),
                ("Microsoft/vc.exe", visual_c("x64", &works())),
            ],
        );
        Self { bench, folder }
    }
    fn file(&self, name: &str) -> Inspection {
        oc_inspect::inspect(&self.folder.join(name)).unwrap()
    }
    /// The same library on a disk that nothing here lies on.
    fn elsewhere(&self) -> Layout {
        let mut l = self.bench.layout().clone();
        l.support = "/dev/not/there/yet".into();
        l
    }
    fn needs(&self, l: &Layout, what: &What) -> u64 {
        needed_space(l, self.bench.engine.id(), what).unwrap() - ALWAYS
    }
    fn needs_for(&self, l: &Layout, i: &Inspection) -> u64 {
        self.needs(l, &What::File(Box::new(i.clone())))
    }
}

#[test]
fn a_copy_takes_room_only_on_another_disk() {
    let place = Place::new();
    let (here, there) = (place.bench.layout(), &place.elsewhere());
    for name in ["Fx/Fx.exe", "Fx"] {
        assert_eq!(place.needs_for(here, &place.file(name)), 0, "{name}");
        assert_eq!(
            place.needs_for(there, &place.file(name)),
            place.file("Fx").size,
            "{name}"
        );
    }
    let what = What::Program {
        file: Box::new(place.file("Fx/Fx.exe")),
        parts: vec![place.folder.join("Parts/engine.dll"), place.folder.join("Parts/more")],
    };
    assert_eq!(place.needs(here, &what), 0);
    assert!(place.needs(there, &what) >= place.file("Fx").size + 11_000);
}

#[test]
fn an_installer_counts_twice_with_everything_that_belongs_to_it() {
    let place = Place::new();
    let (here, there) = (place.bench.layout(), &place.elsewhere());
    let mut setup = place.file("Setup/Big setup.exe");
    let alone = setup.size;
    assert_eq!(place.needs_for(here, &setup), 2 * alone);
    // It runs from where it is.
    assert_eq!(place.needs_for(there, &setup), 2 * alone);
    // The folder with nothing else in it means the same.
    assert_eq!(place.needs_for(here, &place.file("Setup")), 2 * alone);

    let more = place.folder.join("Setup/Big setup-1.bin");
    fs::write(&more, vec![1; 90_000]).unwrap();
    setup.companions = vec![more];
    assert_eq!(place.needs_for(here, &setup), 2 * (alone + 90_000));

    // Among unrelated files it is copied first.
    let downloads = here.home.join("Downloads/setup.exe");
    fs::copy(&setup.path, &downloads).unwrap();
    let setup = oc_inspect::inspect(&downloads).unwrap();
    assert_eq!(place.needs_for(here, &setup), 2 * alone);
    assert_eq!(place.needs_for(there, &setup), 3 * alone);
}

#[test]
fn a_component_counts_when_the_program_lacks_it() {
    let place = Place::new();
    let l = place.bench.layout();
    let old = place.file("Old/Old.exe");
    let of = |id: &str| -> u64 {
        let steps = oc_help::runtime(id).unwrap().steps;
        6 * steps.iter().map(|step| step.file.size).sum::<u64>()
    };
    assert_eq!(place.needs_for(l, &old), of("vc2022"));
    assert_eq!(place.needs_for(l, &place.file("Old")), of("vc2022"));
    let by_hand = What::Runtime {
        id: "vc2022".into(),
        by: AddedBy::Person,
    };
    assert_eq!(place.needs(l, &by_hand), of("vc2022"));

    let config = r#"{"runtimeOptions": {"framework": {"name": "Microsoft.WindowsDesktop.App", "version": "8.0.0"}}}"#;
    fs::write(place.folder.join("Fx/Fx.runtimeconfig.json"), config).unwrap();
    assert_eq!(place.needs_for(l, &place.file("Fx/Fx.exe")), of("dotnet8-x64"));

    // Beside the program it is there already.
    fs::write(place.folder.join("Old/mfc140u.dll"), Pe::new(Arch::X64).dll().build()).unwrap();
    assert_eq!(place.needs_for(l, &old), 0);
    fs::remove_file(place.folder.join("Old/mfc140u.dll")).unwrap();
    // And so it is in Windows.
    let windows = l.template(place.bench.engine.id()).join("drive_c/windows/system32");
    fs::create_dir_all(&windows).unwrap();
    fs::write(windows.join("mfc140u.dll"), "the engine's own").unwrap();
    assert_eq!(place.needs_for(l, &old), 0);

    // One of Microsoft's own installers, alone and for a program.
    let given = place.file("Microsoft/vc.exe");
    let for_a_program = What::Components {
        file: given.path.clone(),
        program: ProgramId::new(),
        by: AddedBy::Person,
    };
    assert_eq!(place.needs_for(l, &given), 5 * given.size);
    assert_eq!(place.needs(l, &for_a_program), 5 * given.size);
}

#[test]
fn too_little_room_is_said_before_anything_is_written() {
    let place = Place::new();
    let mut request = inspected(&place.folder.join("Setup/Big setup.exe"));
    let What::File(file) = &mut request.what else {
        unreachable!()
    };
    file.companions = vec![place.folder.join("Setup/huge.bin")];
    // Takes no room itself.
    let huge = fs::File::create(&file.companions[0]).unwrap();
    huge.set_len(4 << 40).unwrap();
    let need = needed_space(place.bench.layout(), place.bench.engine.id(), &request.what).unwrap();
    assert!(need > 8 << 40, "{need}");

    let e = place.bench.install(&request).unwrap_err();
    assert_eq!(e.code, Code::DiskFull);
    assert_eq!(e.params["need"], OcError::disk_full("", Some(need), 0).params["need"]);
    assert!(place.bench.bottles().is_empty());
    assert!(place.bench.engine.calls().is_empty(), "something ran");
    place.bench.assert_sound();
}
