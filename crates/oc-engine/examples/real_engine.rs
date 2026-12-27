//! The adapter on the real engine, without any window. Not part of `cargo test`: it needs the engine and some minutes.
//!
//!     tools/slot.sh engine <target>/debug/examples/real_engine <empty folder> <folder with the three downloads>
//!
//! `setup <folder> <downloads>` only makes a ready engine and template; `again <folder>` leaves the setup out.

mod shared;

use oc_engine::{Mach9, engine_id, paths, server_base, setup};
use oc_model::*;
use shared::{command, layout, stop};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    process::{Command, exit},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const CMD: &str = r"C:\windows\system32\cmd.exe";
const PING: [&str; 4] = [r"C:\windows\system32\ping.exe", "-n", "60", "127.0.0.1"];

fn main() {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let args: Vec<&Path> = args.iter().map(PathBuf::as_path).collect();
    match args[..] {
        [word, home, downloads] if word == Path::new("setup") => set_up(&layout(home), downloads),
        [word, home] if word == Path::new("again") => {
            saved_copy(&layout(home));
            bottles(&layout(home));
        }
        [home, downloads] => {
            let start = Instant::now();
            let layout = layout(home);
            interrupted_set_up(home, downloads, &layout);
            outdated(&layout);
            repaired(downloads, &layout);
            saved_copy(&layout);
            bottles(&layout);
            println!("all passed in {:?}", start.elapsed());
        }
        _ => {
            eprintln!("usage: real_engine <empty folder> <folder with the three downloads>");
            exit(64);
        }
    }
}

fn step<T>(name: &str, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = work();
    println!("{name}: {:.2} s", start.elapsed().as_secs_f64());
    result
}

/// Prints each step once, and ends this process hard when it reaches `die_at`.
struct Steps {
    last: Mutex<Option<(Step, u64)>>,
    die_at: Option<(Step, u64)>,
}
impl Progress for Steps {
    fn report(&self, step: Step, done: u64, total: Option<u64>) {
        let mut last = self.last.lock().unwrap();
        let part = if step == Step::Preparing { done } else { 0 };
        if *last != Some((step, part)) {
            println!("  {step:?} {done} of {total:?}");
            *last = Some((step, part));
        }
        if self.die_at.is_some_and(|(at, from)| at == step && done >= from) {
            println!("  dying here");
            // SAFETY: ends this process at once, which is the point.
            unsafe { libc::_exit(9) };
        }
    }
}

fn set_up(l: &Layout, downloads: &Path) {
    let steps = Steps {
        last: Mutex::new(None),
        die_at: death_from_environment(),
    };
    setup::set_up(
        l,
        &oc_fetch::Archive::new(l),
        Some(downloads),
        &steps,
        &CancelToken::default(),
    )
    .unwrap();
}
fn death_from_environment() -> Option<(Step, u64)> {
    let value = env::var("DIE_AT").ok()?;
    let (step, done) = value.split_once(' ')?;
    let step = [Step::Unpacking, Step::Preparing]
        .into_iter()
        .find(|s| format!("{s:?}") == step)?;
    Some((step, done.parse().unwrap()))
}

fn interrupted_set_up(home: &Path, downloads: &Path, l: &Layout) {
    for at in ["Unpacking 90000000", "Preparing 1", "Preparing 5"] {
        let status = step(&format!("setup that dies at {at}"), || {
            Command::new(env::current_exe().unwrap())
                .arg("setup")
                .args([home, downloads])
                .env("DIE_AT", at)
                .status()
                .unwrap()
        });
        assert_eq!(status.code(), Some(9));
        assert!(!setup::is_ready(l));
    }
    let tree = l.support.join(format!("work/template-{}/tree", engine_id().0));
    let done = AtomicBool::new(false);
    thread::scope(|s| {
        let windows = s.spawn(|| windows_until(l, &tree, &done));
        step("setup that finishes", || set_up(l, downloads));
        done.store(true, Ordering::Relaxed);
        // The setup must never take the focus.
        assert_eq!(windows.join().unwrap(), BTreeSet::new());
    });
    assert!(setup::is_ready(l));
    step("setup again", || set_up(l, downloads));
    let left: Vec<_> = fs::read_dir(l.support.join("work"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "left in work/: {left:?}");
    let template = l.template(&engine_id());
    let marks = Command::new("/usr/bin/xattr")
        .arg("-r")
        .arg(l.engine(&engine_id()))
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&marks.stdout).contains("quarantine"));
    assert_eq!(links(&template), ["c:", "y:"]);
    assert!(!template.join("drive_c/opencross/wine-gecko-2.47.4-x86.msi").exists());
    let lost = lost_fonts(&template);
    assert!(lost.is_empty(), "fonts that no program can open: {lost:?}");
}

/// The fonts that the registry names and that are not where it says. DirectWrite leaves them out, and Steam's window stays empty
/// without Tahoma.
fn lost_fonts(tree: &Path) -> Vec<String> {
    let registry = fs::read(tree.join("system.reg")).unwrap();
    let registry = String::from_utf8_lossy(&registry);
    let named: Vec<_> = registry
        .lines()
        .filter_map(|l| l.split_once(" (TrueType)\"=\"")?.1.strip_suffix('"'))
        // Those with a Japanese name, for example.
        .filter(|path| !path.contains(r"\x"))
        .map(|path| path.replace(r"\\", "/"))
        .collect();
    assert!(named.len() > 500, "only {} fonts", named.len());
    let is_there = |path: &String| match path.split_once(":/") {
        Some((drive, rest)) => tree
            .join(format!("dosdevices/{}:", drive.to_lowercase()))
            .join(rest)
            .is_file(),
        None => tree.join("drive_c/windows/Fonts").join(path).is_file(),
    };
    named.into_iter().filter(|path| !is_there(path)).collect()
}

/// A newer version of the app wants another template: only that is made, from what is in the archive, and bottles stay as
/// they are.
fn outdated(l: &Layout) {
    struct ArchiveOnly<'a>(&'a Layout, Mutex<Vec<String>>);
    impl Fetcher for ArchiveOnly<'_> {
        fn fetch(&self, d: &Download, p: &dyn Progress, c: &CancelToken) -> Result<PathBuf> {
            assert!(
                self.0.archive(&d.sha256, &d.file_name).is_file(),
                "{} is downloaded",
                d.file_name
            );
            // Programs that are installed open all the while, and an interrupted setup is known by it.
            assert!(self.0.engine_ready(&engine_id()).is_file());
            self.1.lock().unwrap().push(d.file_name.clone());
            oc_fetch::Archive::new(self.0).fetch(d, p, c)
        }
        fn import(&self, _: &Download, file: &Path) -> Result<PathBuf> {
            panic!("{} is imported", file.display())
        }
    }
    /// Every file with its content, or a link with its target.
    fn contents(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut found = BTreeMap::new();
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let (path, kind) = (entry.path(), entry.file_type().unwrap());
            if kind.is_dir() {
                found.extend(contents(&path));
            } else if kind.is_symlink() {
                let target = fs::read_link(&path).unwrap();
                found.insert(path, target.into_os_string().into_encoded_bytes());
            } else {
                found.insert(path.clone(), fs::read(path).unwrap());
            }
        }
        found
    }
    let id = engine_id();
    let engine = engine(l);
    let b = bottle(l, &engine, "Older");
    let folder = l.bottle(b.id);
    let made = |path: &Path| fs::metadata(path).unwrap().created().unwrap();
    let (bottle_before, wine_before) = (contents(&folder), made(&l.engine(&id).join("wine")));
    let template_before = made(&l.template(&id));
    // What was there before templates had numbers.
    fs::write(l.engine_ready(&id), &setup::downloads()[0].sha256).unwrap();
    assert!(!setup::is_ready(l));

    let files = ArchiveOnly(l, Mutex::default());
    let steps = Steps {
        last: Mutex::new(None),
        die_at: None,
    };
    step("setup with an older template", || {
        setup::set_up(l, &files, None, &steps, &CancelToken::default()).unwrap()
    });
    assert!(setup::is_ready(l));
    let gecko = setup::downloads()[1..]
        .iter()
        .map(|d| d.file_name.clone())
        .collect::<Vec<_>>();
    assert_eq!(files.1.into_inner().unwrap(), gecko);
    assert_eq!(made(&l.engine(&id).join("wine")), wine_before);
    assert_ne!(made(&l.template(&id)), template_before);
    assert!(contents(&folder) == bottle_before, "the bottle has changed");
}

/// What a clean-up may do.
fn repaired(downloads: &Path, l: &Layout) {
    let id = engine_id();
    let part = l.template(&id).join("drive_c/windows/syswow64/cmd.exe");
    fs::remove_file(&part).unwrap();
    step("setup without a part of the template", || set_up(l, downloads));
    assert!(part.is_file() && setup::is_ready(l));

    let engine = engine(l);
    let b = bottle(l, &engine, "Survivor");
    let library = l.engine(&id).join("wine/lib/wine/aarch64-windows/kernel32.dll");
    fs::remove_file(&library).unwrap();
    assert_eq!(engine.check().unwrap_err().code, Code::EngineDamaged);
    step("setup without a part of the engine", || set_up(l, downloads));
    assert!(library.is_file() && setup::is_ready(l));
    engine.apply_settings(&b, 1).unwrap();
    assert_eq!(command(&engine, &b, &[CMD, "/c", "exit 9"]).exit, 9);
    stop(&engine, &l.tree(b.id, 1));
}

fn saved_copy(l: &Layout) {
    let folder = l.home.join("Engine copy");
    step("saving a copy", || setup::export(l, &folder).unwrap());
    let check = Command::new("/usr/bin/shasum")
        .args(["-a", "256", "-c", "SHA256SUMS"])
        .current_dir(&folder)
        .status()
        .unwrap();
    assert!(check.success());
    fs::remove_dir_all(&folder).unwrap();
}

fn windows_until(l: &Layout, tree: &Path, done: &AtomicBool) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    while !done.load(Ordering::Relaxed) {
        let all = oc_proc::processes_of(&l.engine(&engine_id()), tree).unwrap_or_default();
        seen.extend(
            all.into_iter()
                .filter(|p| oc_proc::has_window(&[p.pid]))
                .map(|p| p.image),
        );
        thread::sleep(Duration::from_millis(20));
    }
    seen
}

fn links(tree: &Path) -> Vec<String> {
    let entries = fs::read_dir(tree.join("dosdevices"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = entries.collect();
    names.sort();
    names
}

fn engine(l: &Layout) -> Mach9 {
    Mach9::new(l.clone(), engine_id(), server_base())
}

/// With one program, which says where it runs.
fn bottle(l: &Layout, engine: &Mach9, name: &str) -> BottleFile {
    let mut b = shared::bottle(l, engine, name);
    b.programs = vec![ProgramEntry {
        args: vec!["/c".into(), "echo [%CD%] [%HOMEPATH%] & exit 42".into()],
        work_dir: r"C:\Windows\System32".into(),
        ..oc_testkit::program("Command", CMD)
    }];
    b
}

fn says(engine: &Mach9, b: &BottleFile, line: &str) -> String {
    let done = command(engine, b, &[CMD, "/c", line]);
    done.output
        .lines()
        .filter(|l| !l.starts_with("compatdb:") && !l.starts_with("msync:"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One value of the registry, as `reg` prints it.
fn value(engine: &Mach9, b: &BottleFile, key: &str, name: &str, view: &str) -> String {
    let reg = r"C:\windows\system32\reg.exe";
    command(engine, b, &[reg, "query", key, "/v", name, view]).output
}

fn bottles(l: &Layout) {
    let engine = &engine(l);
    let mut a = step("bottle", || bottle(l, engine, "First"));
    let b = bottle(l, engine, "Second");
    let (tree_a, tree_b) = (l.tree(a.id, 1), l.tree(b.id, 1));

    high_resolution(engine, &mut a, &tree_a);
    install_source(l, engine, &a, &tree_a);
    programs(l, engine, &mut a, &tree_a);
    registry(engine, &mut a, &tree_a);
    side_by_side(engine, &a, &b, &tree_a, &tree_b);
    limits(engine, &a, &tree_a);

    let file = paths::to_mac(&a, l, 1, r"C:\windows\system32\kernel32.dll").unwrap();
    assert!(oc_engine::is_builtin(&file));
    for tree in [&tree_a, &tree_b] {
        assert!(oc_proc::processes_of(&l.engine(&engine_id()), tree).unwrap().is_empty());
        assert!(!tree.join("drive_c/unix").exists() && !tree.join("drive_c/opencross/home/unix").exists());
    }
}

fn high_resolution(engine: &Mach9, b: &mut BottleFile, tree: &Path) {
    let changed = || fs::metadata(tree.join("user.reg")).and_then(|m| m.modified()).unwrap();
    let before = changed();
    step("settings that are right already", || {
        engine.apply_settings(b, 1).unwrap()
    });
    assert_eq!(changed(), before);

    for (high, dpi, mode) in [(true, "0xc0", "Y"), (false, "0x60", "N")] {
        b.high_resolution = high;
        step(&format!("high resolution {high}"), || {
            engine.apply_settings(b, 1).unwrap()
        });
        assert!(engine.session(tree).unwrap().is_none());
        let said = value(engine, b, r"HKCU\Control Panel\Desktop", "LogPixels", "/reg:64")
            + &value(engine, b, r"HKCU\Software\Wine\Mac Driver", "RetinaMode", "/reg:64");
        assert!(
            said.contains(dpi) && said.contains(&format!("REG_SZ    {mode}")),
            "{said}"
        );
        stop(engine, tree);
    }
}

/// `D:` during an install: programs read from it and cannot write.
fn install_source(l: &Layout, engine: &Mach9, b: &BottleFile, tree: &Path) {
    let source = l.home.join("Install CD");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("readme.txt"), "from the disc").unwrap();
    let mut during = b.clone();
    during.folders.push(SharedFolder {
        letter: 'D',
        path: source.clone(),
        writable: false,
    });
    engine.apply_settings(&during, 1).unwrap();
    assert_eq!(links(tree), ["c:", "d:", "y:"]);
    let line = r#"type D:\readme.txt & echo x> D:\new.txt & dir /b C:\users"#;
    let said = says(engine, &during, line);
    assert!(said.contains("from the disc") && said.contains("user"), "{said}");
    assert!(!source.join("new.txt").exists());
    stop(engine, tree);
    engine.apply_settings(b, 1).unwrap();
    assert_eq!(links(tree), ["c:", "y:"]);
}

fn programs(l: &Layout, engine: &Mach9, b: &mut BottleFile, tree: &Path) {
    let request = LaunchRequest {
        bottle: b,
        program: &b.programs[0],
        extra_args: Vec::new(),
        linger_pid: None,
    };
    let plan = engine.plan_program(&request).unwrap();
    let limit = Some(Duration::from_secs(60));
    let done = step("a program", || engine.run(&plan, limit).unwrap());
    assert_eq!(done.exit, 42);
    let said = done.output.to_lowercase();
    assert!(said.contains(r"[c:\windows\system32]"), "{said}");

    // A .NET program finds Wine Mono without drive Z:.
    let compiler = r"C:\windows\mono\mono-2.0\lib\mono\4.5\csc.exe";
    let done = step("a .NET program", || command(engine, b, &[compiler, "/version"]));
    assert_eq!(done.exit, 0, "{}", done.output);

    // What a program starts gets its settings too.
    b.programs[0].settings.graphics = Graphics::Compatible;
    fs::write(l.rules(b.id), engine.rules_text(b).unwrap()).unwrap();
    let drive_c = tree.join("drive_c");
    fs::copy(drive_c.join("windows/system32/cmd.exe"), drive_c.join("child.exe")).unwrap();
    let said = command(engine, b, &[CMD, "/c", r"C:\child.exe /c exit"]).output;
    let (_, child) = said.split_once("compatdb: child.exe").unwrap();
    assert!(child.contains("dxgi = wined3d"), "{child}");
    stop(engine, tree);
}

fn registry(engine: &Mach9, b: &mut BottleFile, tree: &Path) {
    // What a power failure may leave of it.
    for damaged in [None, Some("")] {
        let file = tree.join("user.reg");
        fs::remove_file(&file).unwrap();
        if let Some(text) = damaged {
            fs::write(&file, text).unwrap();
        }
        step("settings after a lost registry", || {
            engine.apply_settings(b, 1).unwrap()
        });
    }

    b.language = "ja_JP".into();
    stop(engine, tree);
    let (nt, old) = (
        r"HKLM\Software\Microsoft\Windows NT\CurrentVersion",
        r"HKLM\Software\Microsoft\Windows\CurrentVersion",
    );
    let code_page = r"HKLM\System\CurrentControlSet\Control\Nls\CodePage";
    for (key, name, view, expected) in [
        (r"HKCU\Control Panel\International", "LocaleName", "/reg:64", "ja-JP"),
        (code_page, "ACP", "/reg:64", "932"),
        (nt, "RegisteredOwner", "/reg:64", "REG_SZ    User"),
        (nt, "RegisteredOwner", "/reg:32", "REG_SZ    User"),
        (old, "RegisteredOwner", "/reg:64", "REG_SZ    User"),
        (old, "RegisteredOwner", "/reg:32", "REG_SZ    User"),
    ] {
        let said = value(engine, b, key, name, view);
        assert!(said.contains(expected), "{key} {name} {view}: {said}");
    }
    stop(engine, tree);
}

fn wait_for(engine: &Mach9, tree: &Path, image: &str) -> Session {
    let end = Instant::now() + Duration::from_secs(30);
    while Instant::now() < end {
        if let Some(session) = engine.session(tree).unwrap()
            && session
                .processes
                .iter()
                .any(|p| p.image.to_lowercase().ends_with(image) && !p.system)
        {
            return session;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("{image} never appeared");
}

fn side_by_side(engine: &Mach9, a: &BottleFile, b: &BottleFile, tree_a: &Path, tree_b: &Path) {
    thread::scope(|s| {
        let first = s.spawn(|| command(engine, a, &PING));
        let second = s.spawn(|| command(engine, b, &PING));
        let sessions = [
            wait_for(engine, tree_a, "ping.exe"),
            wait_for(engine, tree_b, "ping.exe"),
        ];
        for session in &sessions {
            for p in &session.processes {
                println!("  {} {} system {}", p.pid, p.image, p.system);
            }
            assert_eq!(session.processes.iter().filter(|p| !p.system).count(), 1);
        }
        assert!(sessions[0].processes.iter().all(|p| !sessions[1].processes.contains(p)));
        assert_eq!(engine.apply_settings(a, 1).unwrap_err().code, Code::BottleBusy);
        step("stop", || stop(engine, tree_a));
        println!("  stopped: exit {}", first.join().unwrap().exit);
        assert!(engine.session(tree_a).unwrap().is_none());
        wait_for(engine, tree_b, "ping.exe");
        stop(engine, tree_b);
        second.join().unwrap();
    });
}

fn limits(engine: &Mach9, a: &BottleFile, tree: &Path) {
    let plan = engine.plan_command(a, 1, &PING.map(str::to_owned), &[]).unwrap();
    let e = step("a time limit of 4 s", || {
        engine.run(&plan, Some(Duration::from_secs(4))).unwrap_err()
    });
    assert!(e.detail.contains("too long"), "{e}");
    assert!(engine.session(tree).unwrap().is_none());

    let cancel = CancelToken::default();
    thread::scope(|s| {
        let running = s.spawn(|| engine.run_until(&plan, None, &cancel));
        wait_for(engine, tree, "ping.exe");
        cancel.cancel();
        assert_eq!(running.join().unwrap().unwrap_err().code, Code::Cancelled);
    });
    assert!(engine.session(tree).unwrap().is_none());
}
