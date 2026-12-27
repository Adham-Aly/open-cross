//! The fake engine from outside, without a sandbox.

use oc_model::*;
use oc_testkit::{
    Behaviour, ENGINE_VERSION, TestHome,
    behaviour::{Busy, RegistryValue, Spawn, TextOrNumber},
    lay_out_engine, registry, wait_until, write_program,
};
use std::{
    fs,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(10);

struct Bench {
    home: TestHome,
    engine: PathBuf,
    tree: PathBuf,
}

impl Bench {
    /// With a tree.
    fn new() -> Self {
        let bench = Self::without_tree();
        oc_testkit::tree::create(&bench.tree).unwrap();
        bench
    }
    fn without_tree() -> Self {
        let home = TestHome::new();
        let engine = home.layout.engine(&oc_testkit::engine_id());
        lay_out_engine(&engine, Path::new(env!("CARGO_BIN_EXE_oc-fake-wine"))).unwrap();
        let tree = home.layout.support.join("tree");
        Self { home, engine, tree }
    }
    /// Puts a program with this behaviour in the tree.
    fn program(&self, name: &str, behaviour: &Behaviour) -> String {
        write_program(&self.tree.join("drive_c/Fx").join(name), behaviour);
        format!("C:\\Fx\\{name}")
    }
    fn engine_command(&self, name: &str) -> Command {
        let mut command = Command::new(self.engine.join("wine/bin").join(name));
        command.env_clear().env("WINEPREFIX", &self.tree).stdin(Stdio::null());
        command.current_dir(self.home.path());
        command
    }
    fn wine(&self, args: &[&str]) -> Command {
        let mut command = self.engine_command("wine");
        command.args(args);
        command
    }
    /// Runs to the end. The output goes to files: the session keeps a pipe open for longer.
    fn run(&self, args: &[&str]) -> Done {
        run(&mut self.wine(args), self.home.path())
    }
    fn start(&self, args: &[&str]) -> Child {
        self.wine(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }
    fn server(&self, arg: &str) -> Output {
        self.engine_command("wineserver").arg(arg).output().unwrap()
    }
    fn stop(&self) {
        assert!(self.server("-k").status.success());
        assert!(!self.lock_is_held());
    }
    fn lock(&self) -> PathBuf {
        oc_testkit::tree::server_folder(&self.tree).unwrap().join("lock")
    }
    /// As the engine's adapter asks it.
    fn lock_is_held(&self) -> bool {
        use std::os::fd::AsRawFd;
        let Ok(file) = fs::File::open(self.lock()) else {
            return false;
        };
        // SAFETY: all zero is a valid value of this type.
        let mut range: libc::flock = unsafe { std::mem::zeroed() };
        range.l_type = libc::F_WRLCK;
        range.l_len = 1;
        // SAFETY: the descriptor is open and the pointer is to a value of the right type.
        assert_eq!(unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut range) }, 0);
        range.l_type != libc::F_UNLCK
    }
    /// First arguments of the engine's processes, as other programs see them.
    fn processes(&self) -> Vec<String> {
        let pids = oc_testkit::processes_in(&self.engine);
        pids.iter().filter_map(|pid| arguments(*pid)).collect()
    }
    fn runs(&self, image: &str) -> bool {
        self.processes().iter().any(|args| args.starts_with(image))
    }
}

fn arguments(pid: i32) -> Option<String> {
    let output = Command::new("/bin/ps")
        .args(["-o", "args=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    (!text.is_empty()).then(|| text.trim_end().to_string())
}

struct Done {
    exit: i32,
    output: String,
    log: String,
}

fn run(command: &mut Command, folder: &Path) -> Done {
    let (out, err) = (folder.join("out.txt"), folder.join("err.txt"));
    command
        .stdout(fs::File::create(&out).unwrap())
        .stderr(fs::File::create(&err).unwrap());
    let status = command.status().unwrap();
    Done {
        exit: status.code().unwrap_or(-1),
        output: fs::read_to_string(out).unwrap(),
        log: fs::read_to_string(err).unwrap(),
    }
}

#[test]
fn version_and_missing_prefix() {
    let b = Bench::without_tree();
    let version = run(b.wine(&["--version"]).env_clear(), b.home.path());
    assert_eq!((version.exit, version.output.trim()), (0, ENGINE_VERSION));
    let refused = run(b.wine(&["cmd"]).env_clear(), b.home.path());
    assert_eq!(refused.exit, 1);
    assert!(refused.log.contains("WINEPREFIX"));
    assert!(!b.server("-k").status.success(), "there is no server to stop");
}

#[test]
fn makes_an_engine() {
    let b = Bench::without_tree();
    let folder = b.home.path().join("made here");
    let make = |folder: &Path| {
        Command::new(env!("CARGO_BIN_EXE_oc-fake-wine"))
            .arg("--make-engine")
            .arg(folder)
            .status()
    };
    assert!(make(&folder).unwrap().success());
    assert!(!make(Path::new("/dev/null/x")).unwrap().success());
    let output = Command::new(folder.join("wine/bin/wine"))
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), ENGINE_VERSION);
    for path in [
        "wine/bin/wineserver",
        "wine/wine.app/Contents/Info.plist",
        "wine/share/wine/mono/wine-mono-11.3.0",
    ] {
        assert!(folder.join(path).exists(), "{path}");
    }
}

#[test]
fn a_session_from_nothing_to_its_own_end() {
    let b = Bench::without_tree();
    let began = Instant::now();
    let boot = b.run(&[r"C:\windows\system32\wineboot.exe", "-i"]);
    assert_eq!(boot.exit, 0, "{}", boot.log);
    assert!(began.elapsed() < Duration::from_secs(2), "{:?}", began.elapsed());
    for path in [
        "drive_c/windows/syswow64/cmd.exe",
        "dosdevices/c:",
        "dosdevices/z:",
        "system.reg",
        "user.reg",
        "userdef.reg",
    ] {
        assert!(b.tree.join(path).symlink_metadata().is_ok(), "{path}");
    }
    assert!(b.lock_is_held());
    assert!(boot.log.contains("msync: up and running."), "{}", boot.log);
    wait_until("the services", LIMIT, || {
        b.runs(r"C:\windows\system32\services.exe") && b.runs(r"C:\windows\explorer.exe /desktop")
    });

    let idle = Instant::now();
    assert!(b.server("-w").status.success());
    let waited = idle.elapsed();
    assert!((3..6).contains(&waited.as_secs()), "{waited:?}");
    wait_until("the end of all processes", LIMIT, || b.processes().is_empty());

    let quiet = run(b.wine(&["cmd"]).env("WINEMSYNC", "0"), b.home.path());
    assert!(!quiet.log.contains("msync"), "{}", quiet.log);
    b.stop();
}

#[test]
fn exit_codes_have_eight_bits() {
    let b = Bench::new();
    for folder in ["syswow64", "system32"] {
        let cmd = format!("C:\\windows\\{folder}\\cmd.exe");
        assert_eq!(b.run(&[&cmd, "/c", "exit", "3"]).exit, 3);
    }
    assert_eq!(b.run(&[&b.program("setup.exe", &Behaviour::exits(3010))]).exit, 194);
    let missing = b.run(&[r"C:\Fx\missing.exe"]);
    assert_eq!(missing.exit, 53);
    assert!(
        missing.log.contains(r#"wine: failed to open "C:\\Fx\\missing.exe""#),
        "{}",
        missing.log
    );
    let missing = b.run(&[&b.program(
        "g.exe",
        &Behaviour {
            missing_dll: Some("MFC140u.dll".into()),
            ..Behaviour::default()
        },
    )]);
    assert_eq!(missing.exit, 53);
    let line = r#"err:module:import_dll Library MFC140u.dll (which is needed by L"C:\\Fx\\g.exe") not found"#;
    assert!(missing.log.contains(line), "{}", missing.log);
    let crash = b.run(&[&b.program(
        "c.exe",
        &Behaviour {
            crash: true,
            ..Behaviour::default()
        },
    )]);
    assert_eq!(crash.exit, 5);
    assert!(crash.log.contains("\nUnhandled exception: page fault"), "{}", crash.log);
    let broken = b.tree.join("drive_c/Fx/broken.exe");
    fs::write(&broken, b"MZ{\"slep\":1}\x0a\0\0\0OCFAKE01").unwrap();
    let broken = b.run(&[r"C:\Fx\broken.exe"]);
    assert_eq!(broken.exit, 1);
    assert!(broken.log.contains("slep"), "{}", broken.log);
    b.stop();
}

#[test]
fn programs_run_side_by_side_and_are_stopped_together() {
    let b = Bench::new();
    let child = Spawn {
        args: vec!["a b".into()],
        at_start: true,
        behaviour: Some(Behaviour::hangs()),
        ..Spawn::default()
    };
    let first = b.program(
        "first.exe",
        &Behaviour {
            spawn: vec![child],
            ..Behaviour::hangs()
        },
    );
    let second = b.program("second.exe", &Behaviour::hangs());
    let (mut one, mut two) = (b.start(&[&first, "x"]), b.start(&[&second]));
    let copy = r"C:\users\user\AppData\Local\Temp\fx-1.tmp\first.exe";
    wait_until("three programs", LIMIT, || {
        [&*first, &second, copy].iter().all(|image| b.runs(image))
    });
    assert_eq!(arguments(one.id() as i32).unwrap(), format!("{first} x"));
    assert!(b.runs(&format!("{copy} a b")));

    // Force Quit: the others go on.
    one.kill().unwrap();
    one.wait().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(b.runs(copy) && b.runs(&second));

    b.stop();
    assert_eq!(two.wait().unwrap().code(), Some(1));
    wait_until("the end of all processes", LIMIT, || b.processes().is_empty());
}

#[test]
fn the_app_process_lingers() {
    let b = Bench::new();
    let child = Spawn {
        behaviour: Some(Behaviour {
            sleep_ms: 1000,
            ..Behaviour::default()
        }),
        ..Spawn::default()
    };
    let launcher = b.program(
        "launcher.exe",
        &Behaviour {
            exit: 7,
            spawn: vec![child],
            ..Behaviour::default()
        },
    );
    let took = |command: &mut Command| {
        let began = Instant::now();
        assert_eq!(run(command, b.home.path()).exit, 7);
        began.elapsed()
    };
    took(&mut b.wine(&[&launcher])); // starts the session
    assert!(took(&mut b.wine(&[&launcher])) < Duration::from_millis(900));
    // As the helper does it: the process sets its own ID, then becomes the engine.
    let mut shell = Command::new("/bin/sh");
    shell
        .args(["-c", r#"WINE_COMPATDB_APP_PID=$$ exec "$0" "$@""#])
        .arg(b.engine.join("wine/bin/wine"))
        .arg(&launcher);
    shell.env_clear().env("WINEPREFIX", &b.tree).current_dir(b.home.path());
    assert!(took(&mut shell) >= Duration::from_millis(1000));
    b.stop();
}

#[test]
fn nobody_has_to_read_the_output() {
    let b = Bench::new();
    let image = b.program(
        "talks.exe",
        &Behaviour {
            prints: Some("hello".into()),
            exit: 7,
            ..Behaviour::default()
        },
    );
    let (out, err) = (std::io::pipe().unwrap().1, std::io::pipe().unwrap().1);
    let status = b.wine(&[&image]).stdout(out).stderr(err).status().unwrap();
    assert_eq!(status.code(), Some(7));
    b.stop();
}

#[test]
fn a_stubborn_program_needs_sigkill() {
    let b = Bench::new();
    let image = b.program(
        "stubborn.exe",
        &Behaviour {
            ignore_term: true,
            ..Behaviour::hangs()
        },
    );
    let mut process = b.start(&[&image]);
    wait_until("the program", LIMIT, || b.runs(&image));
    std::thread::sleep(Duration::from_millis(200));
    // SAFETY: a plain system call about our own child.
    unsafe { libc::kill(process.id() as i32, libc::SIGTERM) };
    b.stop();
    std::thread::sleep(Duration::from_millis(200));
    assert!(process.try_wait().unwrap().is_none());
    process.kill().unwrap();
    process.wait().unwrap();
}

#[test]
fn an_installer_through_the_runner() {
    let b = Bench::new();
    let setup = Behaviour {
        sleep_ms: 100,
        exit: 3010,
        spawn: vec![Spawn {
            path: Some(r"C:\Program Files\Fx\Fx.exe".into()),
            ..Spawn::default()
        }],
        ..Behaviour::installs(
            "Fx",
            Behaviour {
                sleep_ms: 1200,
                ..Behaviour::default()
            },
        )
    };
    b.program("setup.exe", &setup);
    fs::write(
        b.tree.join("drive_c/opencross/oc-runner.exe"),
        oc_testkit::Pe::new(Arch::X64).console().build(),
    )
    .unwrap();
    let job = |command: &str| {
        let text = format!("C:\\opencross\n{command}\nC:\\opencross\\report.jsonl\n");
        fs::write(b.tree.join("drive_c/opencross/job.txt"), text).unwrap();
        let done = b.run(&[r"C:\opencross\oc-runner.exe", r"C:\opencross\job.txt"]);
        let report = fs::read_to_string(b.tree.join("drive_c/opencross/report.jsonl")).unwrap();
        let report: Vec<serde_json::Value> = report.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        (done.exit, report)
    };
    let (exit, report) = job(r#""C:\Fx\setup.exe" /S"#);
    let events: Vec<_> = report.iter().map(|line| line["ev"].as_str().unwrap()).collect();
    assert_eq!(
        (exit, events),
        (0, vec!["start", "new", "exit", "alive", "alive", "exit", "end"])
    );
    assert_eq!(
        (&report[0]["image"], &report[1]["image"]),
        (&r"C:\Fx\setup.exe".into(), &r"C:\Program Files\Fx\Fx.exe".into())
    );
    assert_eq!(report[6]["code"], 3010);
    let (exit, report) = job(r"C:\Fx\missing.exe");
    assert_eq!(
        (exit, &report[0]["ev"], &report[0]["error"]),
        (1, &"failed".into(), &2.into())
    );
    b.stop();

    let entries = oc_shell::uninstall_entries(&b.tree).unwrap();
    let entry = entries.iter().find(|e| e.name == "Fx").unwrap();
    assert_eq!(
        (&*entry.version, &*entry.command),
        ("1.0", r#""C:\Program Files\Fx\uninstall.exe""#)
    );
    let shortcut = fs::File::open(b.tree.join("drive_c/users/Public/Desktop/Fx.lnk")).unwrap();
    let shortcut = oc_shell::shortcut_from(&shortcut).unwrap();
    assert_eq!(
        (&*shortcut.target, &*shortcut.work_dir),
        (r"C:\Program Files\Fx\Fx.exe", r"C:\Program Files\Fx")
    );
    let pe = oc_inspect::pe_info(&b.tree.join("drive_c/Program Files/Fx/Fx.exe")).unwrap();
    assert_eq!((pe.arch, pe.gui, pe.is_dll), (Arch::X64, true, false));
}

/// macOS can leave a connection open for ever, without an answer, when it was made in the moment the server ended.
#[test]
fn a_socket_without_a_server_is_no_server() {
    let b = Bench::new();
    let image = b.program("quick.exe", &Behaviour::exits(7));
    let lock = b.lock();
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let deaf = std::os::unix::net::UnixListener::bind(lock.with_file_name("socket")).unwrap();
    let ends = |mut process: Child| {
        let mut status = None;
        wait_until("the process to end", LIMIT, || {
            status = process.try_wait().unwrap();
            status.is_some()
        });
        status.unwrap().code()
    };
    // A program that belongs to the session that has ended.
    let mut late = b.wine(&[]);
    late.arg0(&image).stderr(Stdio::null());
    assert_eq!(ends(late.spawn().unwrap()), Some(1));
    // A new one gets a new server.
    assert_eq!(ends(b.start(&[&image])), Some(7));
    drop(deaf);
    b.stop();
}

#[test]
fn small_programs_are_valid() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("a.exe");
    for arch in [Arch::X86, Arch::X64, Arch::Arm64] {
        let pe = oc_testkit::Pe::new(arch)
            .console()
            .imports("MFC140u.dll")
            .imports("KERNEL32.dll");
        fs::write(&file, pe.build()).unwrap();
        let info = oc_inspect::pe_info(&file).unwrap();
        assert_eq!((info.arch, info.gui, info.is_dll), (arch, false, false));
        assert_eq!(info.imports, ["mfc140u.dll", "kernel32.dll"]);
        fs::write(&file, oc_testkit::Pe::new(arch).dll().build()).unwrap();
        assert!(oc_inspect::pe_info(&file).unwrap().is_dll);
    }
}

#[test]
fn packages_and_registry() {
    let b = Bench::new();
    let package = b.home.path().join("package.msi");
    fs::write(&package, "not a real package").unwrap();
    let registry = RegistryValue {
        key: r"HKLM\Software\Fx".into(),
        name: "Size".into(),
        value: TextOrNumber::Number(5),
    };
    Behaviour {
        exit: 1602,
        registry: vec![registry],
        ..Behaviour::default()
    }
    .append_to(&package)
    .unwrap();
    std::os::unix::fs::symlink(b.home.path(), b.tree.join("dosdevices/d:")).unwrap();
    let msiexec = |file| {
        b.run(&[
            r"C:\windows\system32\msiexec.exe",
            "/i",
            file,
            "/quiet",
            "/l*v",
            r"C:\msi.log",
        ])
        .exit
    };
    assert_eq!(msiexec(r"D:\package.msi"), 1602 & 0xff);
    assert_eq!(msiexec(r"D:\missing.msi"), 1619 & 0xff);
    assert!(b.tree.join("drive_c/msi.log").is_file());

    let reg = |args: &[&str]| b.run(&[&[r"C:\windows\system32\reg.exe"], args].concat());
    let key = r"HKCU\Software\Wine\Mac Driver";
    assert_eq!(
        reg(&["add", key, "/v", "RetinaMode", "/t", "REG_SZ", "/d", "Y", "/f"]).exit,
        0
    );
    assert_eq!(
        reg(&["add", key, "/v", "Gone", "/t", "REG_DWORD", "/d", "192", "/f"]).exit,
        0
    );
    assert!(reg(&["query", key]).output.contains("    Gone    REG_DWORD    0xc0"));
    assert_eq!(reg(&["delete", key, "/v", "Gone", "/f"]).exit, 0);
    assert_eq!(reg(&["query", key, "/v", "Gone"]).exit, 1);
    assert_eq!(reg(&["import", "x"]).exit, 1);
    assert_eq!(
        registry::value(&b.tree, key, "RetinaMode"),
        None,
        "the server writes the files at its end"
    );
    b.stop();
    assert_eq!(
        registry::value(&b.tree, key, "RetinaMode"),
        Some(registry::Value::Text("Y".into()))
    );
    assert_eq!(registry::value(&b.tree, key, "Gone"), None);
    assert_eq!(
        registry::value(&b.tree, r"HKLM\Software\Fx", "Size"),
        Some(registry::Value::Dword(5))
    );
    let text = fs::read_to_string(b.tree.join("user.reg")).unwrap();
    assert!(
        text.contains("[Software\\\\Wine\\\\Mac Driver] ") && text.contains("\n\"RetinaMode\"=\"Y\"\n"),
        "{text}"
    );
}

#[test]
fn rules_are_in_the_log() {
    let b = Bench::new();
    let rules = b.home.path().join("rules.txt");
    fs::write(
        &rules,
        "exe=*;env=FEX_X87REDUCEDPRECISION=\nexe=old.exe;d3d9=wined3d;force_nx=false\n",
    )
    .unwrap();
    let log = run(
        b.wine(&[&b.program("Old.exe", &Behaviour::default())])
            .env("WINE_COMPATDB_FILE", &rules),
        b.home.path(),
    )
    .log;
    for line in [
        "compatdb: old.exe [x86_64 (arm64ec)]",
        "compatdb:   dxgi = dxmt, built-in",
        "compatdb:   d3d9 = wined3d, WINE_COMPATDB_FILE line 2",
        "compatdb:   force_nx = false, WINE_COMPATDB_FILE line 2",
        "compatdb:   env FEX_X87REDUCEDPRECISION=, WINE_COMPATDB_FILE line 1: removes the value from built-in",
    ] {
        assert!(log.lines().any(|l| l == line), "{line} is missing:\n{log}");
    }
    b.stop();
}

#[test]
fn links_go_to_the_program_in_the_registry() {
    let b = Bench::new();
    let (helper, seen) = (b.home.path().join("a helper"), b.home.path().join("seen.txt"));
    fs::write(&helper, "#!/bin/sh\necho \"$@\" > \"$SEEN\"\n").unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();
    let image = b.program(
        "web.exe",
        &Behaviour {
            open_url: Some("https://example.com/?a=1&b".into()),
            ..Behaviour::default()
        },
    );
    let nobody = b.run(&[&image]);
    assert!(nobody.log.contains("no program for links"), "{}", nobody.log);
    let value = format!("\"{}\" open-url", helper.display());
    b.run(&[
        "reg",
        "add",
        r"HKCU\Software\Wine\WineBrowser",
        "/v",
        "Browsers",
        "/d",
        &value,
        "/f",
    ]);
    run(b.wine(&[&image]).env("SEEN", &seen), b.home.path());
    assert_eq!(
        fs::read_to_string(&seen).unwrap(),
        "open-url https://example.com/?a=1&b\n"
    );
    b.stop();
}

#[test]
fn busy_programs_use_the_disk_or_the_processor() {
    let b = Bench::new();
    for (busy, file) in [(Busy::Disk, "disk.exe"), (Busy::Cpu, "cpu.exe")] {
        let image = b.program(
            file,
            &Behaviour {
                busy: Some(busy),
                ..Behaviour::hangs()
            },
        );
        let mut process = b.start(&[&image]);
        wait_until(&format!("{busy:?} to be used"), LIMIT, || {
            // SAFETY: all zero is a valid value, and the size of the buffer belongs to this flavour.
            let usage = unsafe {
                let mut usage: libc::rusage_info_v2 = std::mem::zeroed();
                let buffer = (&raw mut usage).cast();
                assert_eq!(
                    libc::proc_pid_rusage(process.id() as i32, libc::RUSAGE_INFO_V2, buffer),
                    0
                );
                usage
            };
            match busy {
                Busy::Disk => usage.ri_diskio_byteswritten > 1024 * 1024,
                Busy::Cpu => usage.ri_user_time > 5_000_000,
            }
        });
        process.kill().unwrap();
        process.wait().unwrap();
    }
    b.stop();
}
