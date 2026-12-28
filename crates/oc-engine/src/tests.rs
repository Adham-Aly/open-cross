//! Bottles for the tests of this crate, and plans.

use super::*;
use std::{collections::BTreeMap, fs, os::unix::fs::symlink};
use tempfile::TempDir;

/// A layout in a real temporary folder with an engine that only looks like one, and one bottle.
pub(crate) struct Sample {
    _dir: TempDir,
    pub l: Layout,
    pub b: BottleFile,
}

pub(crate) fn sample() -> Sample {
    let dir = TempDir::new().unwrap();
    let l = Layout::inside(&dir.path().canonicalize().unwrap());
    let b = bottle(vec![program(r"C:\Program Files\App\app.exe")]);
    let bin = l.engine(&engine_id()).join("wine/bin");
    fs::create_dir_all(&bin).unwrap();
    for name in ["wine", "wineserver"] {
        fs::write(bin.join(name), "").unwrap();
    }
    let drive_c = l.tree(b.id, 1).join("drive_c");
    fs::create_dir_all(drive_c.join("Program Files/App/data")).unwrap();
    fs::write(drive_c.join("Program Files/App/app.exe"), "MZ").unwrap();
    for name in oc_bottles::USER_FOLDERS {
        fs::create_dir_all(l.program_files("App").join(name)).unwrap();
        let user = drive_c.join("users/user");
        fs::create_dir_all(&user).unwrap();
        symlink(l.program_files("App").join(name), user.join(name)).unwrap();
    }
    Sample { _dir: dir, l, b }
}

pub(crate) fn bottle(programs: Vec<ProgramEntry>) -> BottleFile {
    BottleFile {
        engine: engine_id(),
        language: "ja_JP".into(),
        programs,
        ..oc_testkit::bottle("App")
    }
}

pub(crate) fn program(path: &str) -> ProgramEntry {
    oc_testkit::program("App", path)
}

pub(crate) fn share(b: &mut BottleFile, letter: char, path: &Path, writable: bool) {
    b.folders.push(SharedFolder {
        letter,
        path: path.into(),
        writable,
    });
}

fn plan(s: &Sample, program: &ProgramEntry, extra: &[&str], linger: Option<u32>) -> Result<LaunchPlan> {
    Mach9::new(s.l.clone(), engine_id(), server_base()).plan_program(&LaunchRequest {
        bottle: &s.b,
        program,
        extra_args: extra.iter().map(|&a| a.into()).collect(),
        linger_pid: linger,
    })
}

#[test]
fn a_program_gets_exactly_this_environment() {
    let s = sample();
    let mut plan = plan(&s, &s.b.programs[0], &[r"C:\a b.txt"], None).unwrap();
    let tree = s.l.tree(s.b.id, 1);
    let home = tree.join("drive_c/opencross/home");
    let home = home.to_str().unwrap();
    let expected: BTreeMap<String, String> = [
        ("PATH", "/usr/bin:/bin"),
        ("LANG", "ja_JP.UTF-8"),
        ("USER", "user"),
        ("LOGNAME", "user"),
        ("HOME", home),
        ("CFFIXED_USER_HOME", home),
        ("TMPDIR", &format!("{home}/tmp/")),
        ("WINEPREFIX", tree.to_str().unwrap()),
        (
            "WINEDLLPATH",
            s.l.engine(&engine_id())
                .join("wine/lib/wine/dxgi/dxmt")
                .to_str()
                .unwrap(),
        ),
        ("WINEMSYNC", "1"),
        (
            "WINEDEBUG",
            "fixme-all,trace+msgbox,-dbghelp_msc,-dbghelp_dwarf,-dbghelp_pdb,-dbghelp_macho",
        ),
        ("WINEDLLOVERRIDES", "winemenubuilder.exe,powershell.exe=d"),
        ("WINE_COMPATDB_FILE", s.l.rules(s.b.id).to_str().unwrap()),
        ("OPENCROSS_REQUESTS", s.l.requests(s.b.id).to_str().unwrap()),
    ]
    .map(|(name, value)| (name.into(), value.into()))
    .into();
    assert_eq!(std::mem::take(&mut plan.env), expected);
    let engine = s.l.engine(&engine_id()).join("wine");
    assert_eq!(
        plan,
        LaunchPlan {
            program: engine.join("bin/wine"),
            args: vec![r"C:\Program Files\App\app.exe".into(), r"C:\a b.txt".into()],
            env: BTreeMap::new(),
            cwd: tree.join("drive_c/Program Files/App"),
            sandbox: SandboxSpec {
                engine,
                tree,
                rules: s.l.rules(s.b.id),
                helper: s.l.helper(),
                requests: s.l.requests(s.b.id),
                read_only: Vec::new(),
                read_write: vec![s.l.program_files("App")],
                launcher: None,
                faces: Some(s.l.faces(s.b.id)),
                loader: None,
            },
        }
    );
}

/// The path is written down in the table. Without this file 0.4.0 goes by the name of another app.
#[test]
fn only_a_loader_that_is_not_the_app_needs_its_identity() {
    let s = sample();
    let plist = |release: &Release| Mach9::new(s.l.clone(), release.id.clone(), server_base()).info_plist();
    let old = &releases()[1];
    let app = s.l.engine(&old.id).join("wine/lib/wine/aarch64-unix/wine.app");
    assert_eq!(
        [0, 1].map(|n| plist(&releases()[n])),
        [None, Some(app.join("Contents/Info.plist"))]
    );
}

/// Everything that starts without a name of its own: installers, tools and our own work.
#[test]
fn a_loader_that_is_not_the_app_starts_inside_it() {
    let s = sample();
    let wine = s.l.engine(&engine_id()).join("wine");
    let (link, app) = (wine.join("bin/wine"), wine.join("wine.app/Contents/MacOS/wine"));
    fs::create_dir_all(app.parent().unwrap()).unwrap();
    fs::rename(&link, &app).unwrap();
    symlink("../wine.app/Contents/MacOS/wine", &link).unwrap();
    let started = |release: &Release| {
        let folder = s.l.engine(&engine_id());
        let engine = Mach9::with_engine(s.l.clone(), release.id.clone(), server_base(), folder);
        engine.plan_command(&s.b, 1, &["cmd".into()], &[]).unwrap().program
    };
    assert_eq!([0, 1].map(|n| started(&releases()[n])), [link, app]);
}

/// What one engine needs, another does not get.
#[test]
fn variables_of_an_engine() {
    let s = sample();
    let shaders = |release: &Release| {
        let folder = s.l.engine(&engine_id());
        let engine = Mach9::with_engine(s.l.clone(), release.id.clone(), server_base(), folder);
        let plan = engine.plan_command(&s.b, 1, &["cmd".into()], &[]).unwrap();
        plan.env.get("DXMT_SHADER_CACHE_PATH").cloned()
    };
    let expected = [
        None,
        Some(s.l.tree(s.b.id, 1).join("shaders").to_str().unwrap().to_owned()),
    ];
    assert_eq!([0, 1].map(|n| shaders(&releases()[n])), expected);
}

#[test]
fn plans_hold_no_path_through_a_link() {
    let mut s = sample();
    let link = s.l.home.join("link");
    fs::create_dir_all(&s.l.home).unwrap();
    symlink(s.l.support.parent().unwrap(), &link).unwrap();
    let direct = plan(&s, &s.b.programs[0], &[], None).unwrap();
    s.l = Layout::inside(&link);
    let plan = plan(&s, &s.b.programs[0], &[], None).unwrap();
    assert_eq!(plan, direct);
    assert!(!serde_json::to_string(&plan).unwrap().contains("/link/"));
}

#[test]
fn settings_that_change_a_plan() {
    let mut s = sample();
    let (music, movies, gone) = (s.l.home.join("Music"), s.l.home.join("Movies"), s.l.home.join("gone"));
    fs::create_dir_all(&music).unwrap();
    fs::create_dir_all(&movies).unwrap();
    share(&mut s.b, 'M', &music, false);
    share(&mut s.b, 'N', &movies, true);
    share(&mut s.b, 'O', &gone, true);
    share(&mut s.b, 'C', &music, true);
    s.b.fast_sync = false;
    s.b.programs[0].args = vec!["-x".into()];
    s.b.programs[0].work_dir = r"c:\program files\app\DATA".into();
    let plan = plan(&s, &s.b.programs[0], &["last"], Some(42)).unwrap();
    assert_eq!(plan.env["WINEMSYNC"], "0");
    assert_eq!(plan.env["WINE_COMPATDB_APP_PID"], "42");
    assert_eq!(plan.args[1..], ["-x", "last"]);
    assert!(plan.cwd.is_dir() && plan.cwd.to_str().unwrap().to_lowercase().ends_with("/app/data"));
    assert_eq!(plan.sandbox.read_only, [music]);
    assert_eq!(plan.sandbox.read_write, [movies, s.l.program_files("App")]);
}

#[test]
fn a_link_put_in_the_way_to_a_shared_folder_shares_nothing() {
    let mut s = sample();
    let (above, other) = (s.l.home.join("a/b"), s.l.home.join("other"));
    let shared = above.join("c");
    for folder in [&shared, &other.join("c")] {
        fs::create_dir_all(folder).unwrap();
    }
    share(&mut s.b, 'M', &shared, false);
    let read_only = |s: &Sample| plan(s, &s.b.programs[0], &[], None).unwrap().sandbox.read_only;
    assert_eq!(read_only(&s), [shared]);
    fs::rename(&above, s.l.home.join("a/old")).unwrap();
    symlink(&other, &above).unwrap();
    assert_eq!(read_only(&s), Vec::<PathBuf>::new());
}

#[test]
fn a_command_runs_in_the_given_tree() {
    let s = sample();
    fs::create_dir_all(s.l.tree(s.b.id, 2).join("drive_c")).unwrap();
    let engine = Mach9::new(s.l.clone(), engine_id(), server_base());
    let source = s.l.home.join("Downloads");
    let plan = engine
        .plan_command(
            &s.b,
            2,
            &["wineboot".into(), "-r".into()],
            std::slice::from_ref(&source),
        )
        .unwrap();
    assert_eq!(plan.args, ["wineboot", "-r"]);
    assert_eq!(plan.cwd, s.l.tree(s.b.id, 2).join("drive_c"));
    assert_eq!(plan.sandbox.tree, s.l.tree(s.b.id, 2));
    assert_eq!(plan.sandbox.read_only, [source]);
    assert_eq!(engine.plan_command(&s.b, 3, &[], &[]).unwrap_err().code, Code::NotFound);
}

#[test]
fn missing_parts_are_named() {
    let mut s = sample();
    let gone = program(r"C:\gone.exe");
    let e = plan(&s, &gone, &[], None).unwrap_err();
    assert_eq!((e.code, e.params["name"].as_str()), (Code::NotFound, "App"));
    let tree = s.l.tree(s.b.id, 1);
    symlink("/bin/ls", tree.join("drive_c/link.exe")).unwrap();
    assert_eq!(
        plan(&s, &program(r"C:\link.exe"), &[], None).unwrap_err().code,
        Code::NotFound
    );
    s.b.live_tree = 7;
    assert_eq!(plan(&s, &s.b.programs[0], &[], None).unwrap_err().code, Code::NotFound);
    s.b.live_tree = 1;
    fs::remove_file(s.l.engine(&engine_id()).join("wine/bin/wine")).unwrap();
    assert_eq!(
        plan(&s, &s.b.programs[0], &[], None).unwrap_err().code,
        Code::EngineMissing
    );
}

#[test]
fn steam_games_start_through_steam() {
    let mut s = sample();
    s.b.kind = BottleKind::Steam;
    let mut game = program("");
    game.target = Target::SteamGame { app_id: 440 };
    assert_eq!(plan(&s, &game, &[], None).unwrap_err().code, Code::SteamNotInstalled);
    fs::create_dir_all(s.l.steam.join("Steam")).unwrap();
    fs::write(s.l.steam.join("Steam/steam.exe"), "MZ").unwrap();
    s.b.programs.push(program(r"G:\Steam\steam.exe"));
    let plan = plan(&s, &game, &["-novid"], None).unwrap();
    assert_eq!(plan.args, [r"G:\Steam\steam.exe", "-applaunch", "440", "-novid"]);
    assert_eq!(plan.cwd, s.l.steam.join("Steam"));
    assert!(plan.sandbox.read_write.contains(&s.l.steam));
}

#[test]
fn a_console_program_gets_a_window() {
    let mut s = sample();
    s.b.programs[0].class = ProgramClass::Console;
    s.b.programs[0].args = vec!["a b".into()];
    let plan = plan(&s, &s.b.programs[0], &["c"], None).unwrap();
    let app = r"C:\Program Files\App\app.exe";
    assert_eq!(plan.args, [r"C:\windows\system32\wineconsole.exe", app, "a b", "c"]);
}

#[test]
fn a_program_among_the_documents_starts_on_a_drive() {
    let mut s = sample();
    fs::write(s.l.program_files("App").join("Documents/tool.exe"), "MZ").unwrap();
    s.b.programs[0] = program(r"C:\users\user\Documents\tool.exe");
    let plan = plan(&s, &s.b.programs[0], &[], None).unwrap();
    assert_eq!(plan.cwd, s.l.tree(s.b.id, 1).join("drive_c"));
}

#[test]
fn builtin_dlls() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().canonicalize().unwrap().join("x.dll");
    for (mark, expected) in [
        ("Wine builtin DLL", true),
        ("Wine placeholder DLL", true),
        ("This program", false),
    ] {
        fs::write(&file, [&[0; 0x40], mark.as_bytes(), &[0; 40]].concat()).unwrap();
        assert_eq!(is_builtin(&file), expected);
    }
    fs::write(&file, "MZ").unwrap();
    assert!(!is_builtin(&file));
    assert!(!is_builtin(&file.with_extension("none")));
}

#[test]
fn log_lines() {
    assert!(output::is_crash(
        "wine: Unhandled page fault on write access to 00000010 at address 0016149A (thread 0024), starting debugger..."
    ));
    assert!(output::is_crash(
        "wine: Unimplemented function msvcp140.dll.probe called at address 7B012345 (thread 0024), starting debugger..."
    ));
    assert!(output::is_crash(
        "[ERROR] FATAL UNHANDLED EXCEPTION: System.Exception: x"
    ));
    // What a program may say and go on.
    assert!(!output::is_crash("Unhandled exception: ignored, trying again"));
    assert!(output::ends_crash_report("System information:"));
    assert!(!output::is_crash(
        "0144:fixme:dbghelp_dwarf:compute_location Unhandled attr op: 9c"
    ));
    for noise in [
        "compatdb: cmd.exe [aarch64]",
        "msync: up and running.",
        r#"00c4:err:ntoskrnl:ZwLoadDriver failed to create driver L"\\Registry\\Services\\winebth": c00000e5"#,
    ] {
        assert!(output::is_from_engine(noise), "{noise}");
    }
    for real in [
        "hello",
        "0024:err:module:loader_init x",
        "wine: failed to open \"x\"",
        "",
    ] {
        assert!(!output::is_from_engine(real), "{real}");
    }
    let line =
        r#"0024:err:module:import_dll Library X3DAUDIO1_7.dll (which is needed by L"C:\\Game\\game.exe") not found"#;
    assert_eq!(output::missing_dll(line).as_deref(), Some("x3daudio1_7.dll"));
    assert_eq!(output::missing_dll("0024:err:module:import_dll Library "), None);
    assert_eq!(output::missing_dll("nothing"), None);
}

#[test]
fn a_template_without_its_registry_is_not_complete() {
    let s = sample();
    let tree = s.l.tree(s.b.id, 1);
    let write = |path: &str, text: &str| {
        let path = tree.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    for file in [
        "user.reg",
        "userdef.reg",
        "dosdevices/c:",
        "drive_c/windows/mono/mono-2.0",
    ] {
        write(file, "");
    }
    for file in ["kernel32.dll", "cmd.exe", "reg.exe"] {
        write(&format!("drive_c/windows/system32/{file}"), "");
        write(&format!("drive_c/windows/syswow64/{file}"), "");
    }
    fs::create_dir_all(tree.join("drive_c/opencross/home/tmp")).unwrap();
    // As the engine writes it.
    let keys = [
        "[Software\\\\Microsoft\\\\Windows\\\\CurrentVersion] 1\n\"ProgramFilesDir\"=\"C:\\\\Program Files\"\n",
        "[Software\\\\Microsoft\\\\Windows NT\\\\CurrentVersion] 1\n\"RegisteredOwner\"=\"User\"\n",
        "[Software\\\\Wine\\\\MSHTML\\\\2.47.4] 1\n",
        "[Software\\\\Wow6432Node\\\\Wine\\\\MSHTML\\\\2.47.4] 1\n",
        "[System\\\\ControlSet001\\\\Services\\\\RpcSs] 1\n",
    ];
    let engine = Mach9::new(s.l.clone(), engine_id(), server_base());
    write("system.reg", &keys.concat());
    engine.check_tree(&tree).unwrap();
    for lost in keys {
        write("system.reg", &keys.concat().replace(lost, ""));
        engine.check_tree(&tree).unwrap_err();
    }
}

/// Alone and from Steam, whose games have no path in the bottle's file.
#[test]
fn a_game_shows_beside_it_that_rpg_maker_vx_ace_made_it() {
    let mut s = sample();
    let engine = Mach9::new(s.l.clone(), releases()[0].id.clone(), server_base());
    let checks = "env=FEX_SMCCHECKS=full";
    let settings = "[Game]\r\nLibrary=System\\RGSS301.dll\r\n";
    assert!(!engine.rules_text(&s.b).unwrap().contains(checks));
    let folder = s.l.tree(s.b.id, 1).join("drive_c/Program Files/App");
    fs::write(folder.join("App.ini"), settings).unwrap();
    let text = engine.rules_text(&s.b).unwrap();
    assert!(text.ends_with(&format!("\nexe=app.exe;{checks}")), "{text}");

    let apps = s.l.tree(s.b.id, 1).join("drive_c/Program Files (x86)/Steam/steamapps");
    let game = apps.join("common/Quest");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("Game.exe"), "MZ").unwrap();
    let manifest =
        "\"AppState\"\n{\n\"appid\" \"440\"\n\"name\" \"Quest\"\n\"StateFlags\" \"4\"\n\"installdir\" \"Quest\"\n}\n";
    fs::write(apps.join("appmanifest_440.acf"), manifest).unwrap();
    s.b.kind = BottleKind::Steam;
    s.b.programs[0].target = Target::SteamGame { app_id: 440 };
    assert!(!engine.rules_text(&s.b).unwrap().contains(checks));
    fs::write(game.join("Game.ini"), settings).unwrap();
    let text = engine.rules_text(&s.b).unwrap();
    assert!(text.ends_with(&format!("\nexe=steam:440;{checks}")), "{text}");
}

/// Every bottle gets this, however old it is: what its programs need is read from their files, not from `bottle.toml`.
#[test]
fn a_program_shows_in_its_file_that_it_needs_exact_arithmetic() {
    let s = sample();
    let engine = Mach9::new(s.l.clone(), engine_id(), server_base());
    let file = s.l.tree(s.b.id, 1).join("drive_c/Program Files/App/app.exe");
    let rule = "\nexe=app.exe;env=FEX_X87REDUCEDPRECISION=";
    let has_rule = || engine.rules_text(&s.b).unwrap().ends_with(rule);
    assert!(!has_rule(), "a file that cannot be read");
    let mut program = oc_inspect::samples::Pe {
        data: vec![("A".into(), b"Mingw-w64 runtime failure:".into())],
        ..Default::default()
    };
    fs::write(&file, program.build()).unwrap();
    assert!(has_rule() && has_rule());
    program.microsofts_linker = true;
    fs::write(&file, program.build()).unwrap();
    assert!(!has_rule(), "it was replaced by another one");
}
