use super::*;
use crate::fixes::tests::{bottle, pe, program};
use oc_model::ProgramClass;

const IMPORT: &str = r#"0024:err:module:import_dll Library fmod.dll (which is needed by L"C:\\Game\\Sound.dll") not found
0024:err:module:import_dll Library Sound.dll (which is needed by L"C:\\Game\\game.exe") not found
0024:err:module:loader_init Importing dlls for L"C:\\Game\\game.exe" failed, status c0000135"#;
/// What a Unity 6 game left when it asked for a DLL that was not there.
const DELAYED: &str = "\
wine: Unhandled exception 0xc06d007e in thread 24 at address 00006F8E9904EB38 (thread 0024), starting debugger...
Unhandled exception: 0xc06d007e in 64-bit code (0x006f8e9904eb38).
Backtrace:
=>0 0x006f8e9904eb38 in kernelbase (+0x8eb38) (0x00000f7063eeb0)
  1 0x006f8e9940f28c in ntdll (+0xcf28c) (0x00000f7063eeb0)
  2 0x006f8e96769d2c in unityplayer (+0x2159d2c) (0x00000f7063eeb0)
";

fn late(name: &str, delayed: &[&str]) -> (String, PeInfo) {
    let mut info = pe(Arch::X64, delayed);
    info.delay_imports = info.imports.clone();
    (name.into(), info)
}
fn missing(dll: &str, by: &str, delayed: bool) -> Cause {
    Cause::MissingDll {
        dll: dll.into(),
        needed_by: Some(by.into()),
        delayed,
    }
}

#[test]
fn the_first_missing_dll_is_the_cause() {
    let f = failure(IMPORT, &[]).unwrap();
    assert_eq!(f.cause, missing("fmod.dll", "sound.dll", false));
    assert_eq!((f.exception, f.place), (None, None));
}

#[test]
fn unitys_log_tells_the_place_and_the_missing_film() {
    let (ours, unitys) = DELAYED.split_at(DELAYED.find("Unhandled exception:").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    let (ours, unitys) = (write("ours", ours), write("Player.log", unitys));
    let f = start_failure(&[&ours, &unitys], &[]).unwrap();
    assert_eq!(f.place.as_deref(), Some("unityplayer+0x2159d2c"));
    assert_eq!(start_failure(&[&ours], &[]).unwrap().place, None);

    let line = "Got null handle from IDXGIResource::GetSharedHandle.\r\n";
    let film = write("film", &format!("UnloadTime: 5.1 ms\r\n{line}{line}"));
    assert_eq!(
        start_failure(&[&dir.path().join("none"), &film], &[]).unwrap().cause,
        Cause::NoFilm
    );
    let none = write("none.log", "InitializeEngineGraphics failed\r\n");
    assert_eq!(start_failure(&[&none], &[]).unwrap().cause, Cause::ShowsNothing);
    // What ended the program counts more.
    assert_eq!(start_failure(&[&ours, &film], &[]).unwrap().cause, Cause::Crash);
}

#[test]
fn a_dll_for_another_processor_is_told_from_a_missing_one() {
    let line = r#"0024:err:module:import_dll Loading library ocarch.dll (which is needed by L"C:\\t\\a.exe") failed (error c000007b)."#;
    let cause = Cause::WrongArchitecture {
        dll: "ocarch.dll".into(),
        needed_by: Some("a.exe".into()),
    };
    assert_eq!(failure(line, &[]).unwrap().cause, cause);
}

#[test]
fn the_files_name_a_dll_that_is_asked_for_late() {
    let files = [
        late("Game.exe", &["fmod.dll"]),
        late("UnityPlayer.dll", &["d3d12.dll", "api-ms-win-core-a.dll"]),
    ];
    let f = failure(DELAYED, &files[1..]).unwrap();
    assert_eq!(f.cause, missing("d3d12.dll", "unityplayer.dll", true));
    assert_eq!(f.exception, Some(0xc06d_007e));
    assert_eq!(f.place.as_deref(), Some("unityplayer+0x2159d2c"));
    // Two that could be it, and none.
    assert_eq!(failure(DELAYED, &files).unwrap().cause, Cause::Crash);
    assert_eq!(failure(DELAYED, &[]).unwrap().cause, Cause::Crash);
    let own = [late("Game.exe", &["fmod.dll"]), late("fmod.dll", &["d3d12.dll"])];
    assert_eq!(
        failure(DELAYED, &own).unwrap().cause,
        missing("d3d12.dll", "fmod.dll", true)
    );
}

#[test]
fn a_real_crash_is_read() {
    let log = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/logs/crash-x86.log");
    let f = start_failure(&[&log], &[]).unwrap();
    assert_eq!((f.cause, f.exception), (Cause::Crash, Some(ACCESS_VIOLATION)));
    assert_eq!(f.place.as_deref(), Some("x87-x86 printf+0x31"));
}

#[test]
fn functions_and_dotnet_are_named() {
    let text = "wine: Unimplemented function msvcp140.dll.?probe@@YAXXZ called at address 00F1 (thread 0024), starting debugger...";
    let f = failure(text, &[]).unwrap();
    let cause = Cause::MissingFunction {
        dll: "msvcp140.dll".into(),
        function: "?probe@@YAXXZ".into(),
        needed_by: None,
    };
    assert_eq!(f.cause, cause);
    let text = "[ERROR] FATAL UNHANDLED EXCEPTION: System.IO.FileNotFoundException: Could not load file\n  at A.B ()";
    let Cause::DotNet { message } = failure(text, &[]).unwrap().cause else {
        panic!()
    };
    assert_eq!(message, "System.IO.FileNotFoundException: Could not load file");
    for name in ["OpenAL32.dll", "openal32", "./openal32.dll"] {
        let text = format!(
            "[ERROR] FATAL UNHANDLED EXCEPTION: System.DllNotFoundException: {name} assembly:<unknown assembly> type:<unknown type> member:(null)"
        );
        let cause = Cause::MissingDll {
            dll: "openal32.dll".into(),
            needed_by: None,
            delayed: true,
        };
        assert_eq!(failure(&text, &[]).unwrap().cause, cause);
    }
}

#[test]
fn a_quiet_log_names_nothing() {
    assert_eq!(failure("fx-hello: ending\n0024:err:something else", &[]), None);
    assert_eq!(start_failure(&[Path::new("/nowhere")], &[]), None);
}

#[test]
fn remedies_end() {
    let crash = |exception, cause| StartFailure {
        exception,
        place: None,
        cause,
    };
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let steps = |class, arch, imports: &[&str], text: &str, why: &StartFailure, components: &[&str]| {
        std::fs::write(&log, text).unwrap();
        let components: Vec<String> = components.iter().map(|c| c.to_string()).collect();
        let mut b = bottle(vec![program(class, arch)]);
        let id = b.programs[0].id;
        let (mut steps, mut tried) = (Vec::new(), Vec::new());
        while let Some(r) = remedy(
            &b,
            (&b.programs[0], &tried),
            &pe(arch, imports),
            &[],
            &[&log],
            why,
            &components,
        ) {
            assert!(steps.len() < 9, "{steps:?}");
            steps.push(r.runtime.clone().unwrap_or_else(|| r.id.to_string()));
            crate::apply(&r, &mut b, id, &tried);
            // As the caller does it: a change that did not help is gone, but noted as tried.
            crate::undo_all(&mut b, id);
            tried.push(r.id);
            if let Some(id) = r.runtime {
                b.runtimes.insert(id, 1);
            }
        }
        steps
    };
    use ProgramClass::*;
    let fault = crash(Some(ACCESS_VIOLATION), Cause::Crash);
    assert_eq!(
        steps(Game, Arch::X64, &["unityplayer.dll"], "", &fault, &[]),
        ["alternative-graphics", "compatible-graphics"]
    );
    let twelve = "0024:info:vkd3d-proton:dxgi_vk_swap_chain_init: Creating swapchain (1 x 1), BufferCount = 2.";
    assert_eq!(
        steps(Game, Arch::X64, &["unityplayer.dll"], twelve, &fault, &[]),
        ["use-direct3d11", "alternative-graphics", "compatible-graphics"]
    );
    assert_eq!(
        steps(App, Arch::X64, &["d3d9.dll"], "", &fault, &["vc2010"]),
        ["vc2010", "compatible-graphics"]
    );
    let data = "wine: Unhandled page fault on execute access to 00F10000 at address 00F10000 (thread 0024), starting debugger...";
    assert_eq!(
        steps(App, Arch::X86, &["user32.dll"], data, &fault, &[]),
        ["old-program-mode"]
    );
    assert_eq!(steps(App, Arch::X86, &["user32.dll"], "", &fault, &[]), [""; 0]);
    assert_eq!(steps(App, Arch::X64, &["user32.dll"], data, &fault, &[]), [""; 0]);
    assert_eq!(
        steps(
            Game,
            Arch::X64,
            &[],
            "",
            &crash(None, missing("fmod.dll", "a.exe", false)),
            &[]
        ),
        [""; 0]
    );
}

#[test]
fn a_choice_of_the_person_stays() {
    let mut b = bottle(vec![program(ProgramClass::Game, Arch::X64)]);
    b.programs[0].settings.graphics = Graphics::Compatible;
    let why = StartFailure {
        exception: None,
        place: None,
        cause: Cause::ShowsNothing,
    };
    assert_eq!(
        remedy(
            &b,
            (&b.programs[0], &[]),
            &pe(Arch::X64, &["d3d11.dll"]),
            &[],
            &[],
            &why,
            &[]
        ),
        None
    );
}
