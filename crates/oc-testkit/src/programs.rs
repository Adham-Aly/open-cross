//! The fake Windows programs: those of the engine, the app's runner, and files with a behaviour.

use crate::{
    behaviour::{Behaviour, Busy, RegistryValue, Spawn, TextOrNumber, Uninstall, Write},
    command_line, lnk,
    machine::{Halt, JobEvent, Look, Machine, Program, Run},
    pe::{self, Pe},
    registry::{Request, Value},
    tree,
};
use oc_model::Arch;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write as _},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const FOR_EVER: Duration = Duration::from_secs(365 * 24 * 3600);
const UNINSTALL: &str = "Microsoft\\Windows\\CurrentVersion\\Uninstall";
/// Windows' error numbers and exit codes that programs here end with.
const FILE_NOT_FOUND: u32 = 2;
const ASKS_FOR_MONO: u32 = 87;
const BAD_EXE_FORMAT: u32 = 193;
const INSTALL_PACKAGE_OPEN_FAILED: u32 = 1619;
const ACCESS_VIOLATION: u32 = 0xc000_0005;
const DLL_NOT_FOUND: u32 = 0xc000_0135;
/// What Microsoft's code for delayed loading raises.
const DELAYED_DLL_NOT_FOUND: u32 = 0xc06d_007e;

/// Finds the program a command names: a Windows path, a path on the Mac, or a name.
pub fn find(tree: &Path, folder: &Path, name: &str) -> Option<Program> {
    let at = |image: String| {
        let file = tree::to_mac(tree, &image)?;
        file.is_file().then_some(Program { image, file })
    };
    let either = |image: &str| at(image.into()).or_else(|| at(format!("{image}.exe")));
    if tree::split_drive(name).is_some() {
        return either(name);
    }
    if name.starts_with('/') {
        return either(&tree::to_windows(tree, Path::new(name))?);
    }
    let here =
        tree::to_windows(tree, folder).and_then(|here| either(&format!("{}\\{name}", here.trim_end_matches('\\'))));
    here.or_else(|| either(&format!("C:\\windows\\system32\\{name}")))
        .or_else(|| either(&format!("C:\\windows\\{name}")))
}

/// Runs a program to its end and returns its Windows exit code.
pub fn run(m: &dyn Machine, program: &Program, args: &[String]) -> Run<u32> {
    let head = start_of(&program.file)?;
    let name = tree::file_name(&program.image).to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    if head.get(0x40..0x50) == Some(b"Wine builtin DLL") {
        return builtin(m, name, args);
    }
    match Behaviour::read(&program.file)? {
        Some(behaviour) => act(m, program, &behaviour),
        None if name == "oc-runner" => runner(m, args),
        None => {
            m.log(&format!(
                "oc-fake-wine: nothing says what {} does, so it ends at once",
                program.image
            ))?;
            Ok(0)
        }
    }
}

fn start_of(file: &Path) -> Run<Vec<u8>> {
    let mut head = Vec::new();
    fs::File::open(file)?.take(4096).read_to_end(&mut head)?;
    Ok(head)
}

// ---- the engine's programs ----

fn builtin(m: &dyn Machine, name: &str, args: &[String]) -> Run<u32> {
    match name {
        "cmd" => cmd(m, args),
        "reg" => reg(m, args),
        "msiexec" => msiexec(m, args),
        // The server has made the tree by the time any program runs.
        // One that has a link to Mono and cannot follow it asks whether to install Mono, and nobody answers. This one ends.
        "wineboot" => {
            let mono = m.tree().join("drive_c/windows/mono/mono-2.0");
            let is_lost = mono.symlink_metadata().is_ok() && fs::read_dir(mono).is_err();
            Ok(if is_lost { ASKS_FOR_MONO } else { 0 })
        }
        "winebrowser" => args.first().map_or(Ok(1), |url| open_url(m, url)),
        "services" => {
            let device = find(m.tree(), m.folder(), "winedevice.exe");
            m.start(
                &device.ok_or(Halt::Failed("the tree has no winedevice.exe".into()))?,
                &[],
                m.folder(),
            )?;
            wait_for_ever(m)
        }
        "wineconsole" => console(m, args),
        "winedbg" if args == ["--command", "info wnd"] => {
            m.print("Window handle        Class Name        Style    WndProc          Thread   Text")?;
            m.print("00010020             #32769            96000000 0000000000000000 000000f8 -- Empty --")?;
            if m.has_windows()? {
                m.print(" 00010062            FIXTURE           14cf0000 0000000000000000 00000024 Fixture")?;
            }
            Ok(0)
        }
        "winedbg" | "start" => {
            m.log(&format!("oc-fake-wine: {name} is not imitated"))?;
            Ok(1)
        }
        // Settings and the like stay until somebody closes them.
        _ => wait_for_ever(m),
    }
}

/// Runs the program that the arguments name, and ends with its code. The program prints to the same place.
fn console(m: &dyn Machine, args: &[String]) -> Run<u32> {
    let Some(program) = args.first().and_then(|name| find(m.tree(), m.folder(), name)) else {
        return Ok(FILE_NOT_FOUND);
    };
    let mut job = m.start_job(&program, &args[1..], m.folder())?;
    let mut main = None;
    loop {
        match job.next(Duration::from_millis(100))? {
            Some(JobEvent::Started { pid, .. }) => _ = main.get_or_insert(pid),
            Some(JobEvent::Ended { pid, code }) if main == Some(pid) => return Ok(code),
            _ => {}
        }
    }
}

fn wait_for_ever(m: &dyn Machine) -> Run<u32> {
    m.sleep(FOR_EVER)?;
    Ok(0)
}

fn cmd(m: &dyn Machine, args: &[String]) -> Run<u32> {
    let Some(start) = args
        .iter()
        .position(|a| matches!(a.to_lowercase().as_str(), "/c" | "/s/c"))
    else {
        return Ok(0);
    };
    let line = args[start + 1..].join(" ");
    if let Some(batch) = args.get(start + 1).filter(|a| a.to_lowercase().ends_with(".bat")) {
        return batch_file(m, batch);
    }
    let (command, rest) = line.split_once(' ').unwrap_or((&line, ""));
    match command.to_lowercase().as_str() {
        "exit" => Ok(rest.trim_start_matches("/b ").trim().parse::<i32>().unwrap_or(0) as u32),
        "echo" => m.print(rest).map(|()| 0),
        "type" => match tree::to_mac(m.tree(), rest.trim_matches('"')).and_then(|file| fs::read_to_string(file).ok()) {
            Some(text) => m.print(&text).map(|()| 0),
            None => m.print("File not found.").map(|()| 1),
        },
        _ => {
            m.print(&format!(
                "Can't recognize '{line}' as an internal or external command, or batch script."
            ))?;
            Ok(1)
        }
    }
}

/// Its commands one after another, as far as this `cmd` knows them.
fn batch_file(m: &dyn Machine, windows: &str) -> Run<u32> {
    let text = tree::to_mac(m.tree(), windows).and_then(|file| fs::read_to_string(file).ok());
    let Some(text) = text else {
        m.print(&format!(
            "Can't recognize '{windows}' as an internal or external command, or batch script."
        ))?;
        return Ok(1);
    };
    let mut code = 0;
    for line in text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('@'))
    {
        code = cmd(m, &["/c".into(), line.into()])?;
        if line.starts_with("exit") {
            break;
        }
    }
    Ok(code)
}

fn reg(m: &dyn Machine, args: &[String]) -> Run<u32> {
    let wrong = |m: &dyn Machine| {
        m.log(&format!("reg: Invalid syntax: {args:?}"))?;
        Ok(1)
    };
    let [action, key, options @ ..] = args else {
        return wrong(m);
    };
    let (mut name, mut kind, mut data, mut all) = (None, "REG_SZ".to_string(), String::new(), false);
    let mut options = options.iter();
    while let Some(option) = options.next() {
        match option.to_lowercase().as_str() {
            "/f" => {}
            "/ve" => name = Some(String::new()),
            "/s" => all = true,
            with_value @ ("/v" | "/t" | "/d") => {
                let Some(value) = options.next() else { return wrong(m) };
                match with_value {
                    "/v" => name = Some(value.clone()),
                    "/t" => kind = value.to_uppercase(),
                    _ => data = value.clone(),
                }
            }
            _ => return wrong(m),
        }
    }
    let request = match (action.to_lowercase().as_str(), &name) {
        ("add", None) => Request::AddKey { key: key.clone() },
        ("add", Some(name)) => {
            let number = |text: &str| match text.to_lowercase().strip_prefix("0x") {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => text.parse(),
            };
            let value = match (kind.as_str(), number(&data)) {
                ("REG_SZ", _) => Value::Text(data),
                ("REG_EXPAND_SZ", _) => Value::Expand(data),
                ("REG_DWORD", Ok(number)) => Value::Dword(number),
                _ => return wrong(m),
            };
            Request::Set {
                key: key.clone(),
                name: name.clone(),
                value,
            }
        }
        ("delete", None) => Request::DeleteKey { key: key.clone() },
        ("delete", Some(name)) => Request::DeleteValue {
            key: key.clone(),
            name: name.clone(),
        },
        ("query", _) if !all => Request::Read { key: key.clone() },
        _ => return wrong(m),
    };
    let reads = matches!(request, Request::Read { .. });
    let values = match m.registry(request)? {
        Ok(values) => values,
        Err(why) => return m.log(&why).map(|()| 1),
    };
    if !reads {
        m.print("reg: The operation completed successfully")?;
        return Ok(0);
    }
    let wanted = |value: &str| name.as_ref().is_none_or(|n| n.to_lowercase() == value.to_lowercase());
    let lines: Vec<_> = values
        .iter()
        .filter(|(n, _)| wanted(n))
        .map(|(n, value)| query_line(n, value))
        .collect();
    if name.is_some() && lines.is_empty() {
        return m.log("reg: Unable to find the specified registry value").map(|()| 1);
    }
    m.print(&format!("\n{key}\n{}\n", lines.join("\n"))).map(|()| 0)
}

fn query_line(name: &str, value: &Value) -> String {
    let (kind, text) = match value {
        Value::Text(text) => ("REG_SZ", text.clone()),
        Value::Expand(text) => ("REG_EXPAND_SZ", text.clone()),
        Value::Dword(number) => ("REG_DWORD", format!("0x{number:x}")),
        Value::Raw(raw) => ("REG_BINARY", raw.clone()),
    };
    format!(
        "    {}    {kind}    {text}",
        if name.is_empty() { "(Default)" } else { name }
    )
}

/// Installs a package: what it does stands behind the end of the `.msi` file. Without that it only succeeds.
fn msiexec(m: &dyn Machine, args: &[String]) -> Run<u32> {
    let after = |test: &dyn Fn(&str) -> bool| {
        let at = args.iter().position(|a| test(&a.to_lowercase()))?;
        args.get(at + 1)
    };
    if let Some(file) = after(&|a| a.starts_with("/l")).and_then(|log| tree::to_mac(m.tree(), log)) {
        write(&file, b"=== Logging started ===\n")?;
    }
    let Some(package) = after(&|a| a == "/i" || a == "/package") else {
        return Ok(0);
    };
    let Some(file) = tree::to_mac(m.tree(), package).filter(|file| file.is_file()) else {
        return Ok(INSTALL_PACKAGE_OPEN_FAILED);
    };
    match Behaviour::read(&file)? {
        Some(behaviour) => act(
            m,
            &Program {
                image: package.clone(),
                file,
            },
            &behaviour,
        ),
        None => Ok(0),
    }
}

/// As the engine does it: the first command of the list in the registry that can be started gets the address.
fn open_url(m: &dyn Machine, url: &str) -> Run<u32> {
    let values = m
        .registry(Request::Read {
            key: "HKCU\\Software\\Wine\\WineBrowser".into(),
        })?
        .unwrap_or_default();
    let Some((_, Value::Text(commands))) = values.iter().find(|(name, _)| name == "Browsers") else {
        m.log("oc-fake-wine: the registry names no program for links")?;
        return Ok(1);
    };
    for command in commands.split(',') {
        let mut words = command_line::split(command);
        words.push(url.into());
        if words.len() > 1 && m.run_on_mac(&words).is_ok() {
            return Ok(0);
        }
    }
    m.log(&format!("winebrowser: none of these could be started: {commands}"))?;
    Ok(1)
}

// ---- programs with a behaviour ----

fn act(m: &dyn Machine, me: &Program, b: &Behaviour) -> Run<u32> {
    let image = me.image.replace('\\', "\\\\");
    let mut absent = Vec::new();
    for need in &b.needs {
        if !has_dll(m, me, &need.dll)? {
            absent.push(need);
        }
    }
    let at_load = absent.iter().find(|n| !n.delayed).map(|n| &n.dll);
    if let Some(dll) = b.missing_dll.as_ref().or(at_load) {
        m.log(&format!(
            "0024:err:module:import_dll Library {dll} (which is needed by L\"{image}\") not found"
        ))?;
        m.log(&format!(
            "0024:err:module:loader_init Importing dlls for L\"{image}\" failed, status {DLL_NOT_FOUND:x}"
        ))?;
        return Ok(DLL_NOT_FOUND);
    }
    if !b.crash_on.is_empty() && b.crash_on.contains(&m.graphics()?) {
        return crash(m, b, ACCESS_VIOLATION);
    }
    if b.window {
        pass_time(m, Duration::from_millis(b.window_after_ms), b.busy)?;
        m.window(match b.empty_on.contains(&m.graphics()?) {
            _ if b.covers_screen && b.covers_after_ms > 0 => Look::Windowed,
            _ if b.covers_screen => Look::Covering,
            // A game that depends on its graphics draws.
            _ if b.empty_on.is_empty() && b.crash_on.is_empty() => Look::Tiny,
            true => Look::Empty,
            false => Look::Drawn,
        })?;
        if b.window_for_ms > 0 {
            pass_time(m, Duration::from_millis(b.window_for_ms), b.busy)?;
            m.hide_window(b.minimises)?;
        }
    }
    if let Some(film) = &b.film {
        let graphics = m.graphics()?;
        let line = match () {
            () if film.no_device_on.contains(&graphics) => "InitializeEngineGraphics failed\n",
            () if film.missing_on.contains(&graphics) => "Got null handle from IDXGIResource::GetSharedHandle.\n",
            () => "",
        };
        write(&on_mac(m, &film.log)?, format!("Initialize engine\n{line}").as_bytes())?;
    }
    if !absent.is_empty() {
        pass_time(m, Duration::from_millis(b.sleep_ms), b.busy)?;
        // The engine does not say which one it was.
        return crash(m, b, DELAYED_DLL_NOT_FOUND);
    }
    if let Some(text) = &b.prints {
        m.print(text)?;
    }
    for child in b.spawn.iter().filter(|c| c.at_start) {
        start_child(m, me, child)?;
    }
    if b.window && b.covers_screen {
        play_in_full_screen(m, b)?;
    } else {
        pass_time(m, Duration::from_millis(b.sleep_ms), b.busy)?;
    }
    for file in &b.writes {
        match file {
            Write::File(path) => write_windows(m, path, None)?,
            Write::Program { path, program } => write_windows(m, path, Some(program))?,
        };
    }
    for RegistryValue { key, name, value } in &b.registry {
        let value = match value {
            TextOrNumber::Text(text) => Value::Text(text.clone()),
            TextOrNumber::Number(number) => Value::Dword(*number),
        };
        set(m, key, name, value)?;
    }
    for shortcut in &b.shortcut {
        write(&on_mac(m, &shortcut.path)?, &lnk::build(shortcut))?;
    }
    for entry in &b.uninstall {
        add_uninstall_entry(m, me, entry)?;
    }
    if let Some(url) = &b.open_url {
        open_url(m, url)?;
    }
    for child in b.spawn.iter().filter(|c| !c.at_start) {
        start_child(m, me, child)?;
    }
    if b.crash {
        return crash(m, b, ACCESS_VIOLATION);
    }
    Ok(b.exit)
}

/// Where a game finds that `oc-runner.exe` asks it to go into a window. It takes the file away when it does.
fn asked_to_leave(m: &dyn Machine) -> PathBuf {
    m.tree().join("drive_c/opencross/alt-enter")
}

/// Lives for `sleep_ms`, and changes between a window and the whole screen. A file tells `oc-runner.exe` which it is.
fn play_in_full_screen(m: &dyn Machine, b: &Behaviour) -> Run<()> {
    let sign = asked_to_leave(m).with_file_name("covers");
    if b.covers_after_ms == 0 {
        write(&sign, b"")?;
    }
    let (began, life) = (Instant::now(), Duration::from_millis(b.sleep_ms));
    let mut cover_at = (b.covers_after_ms > 0).then(|| Duration::from_millis(b.covers_after_ms));
    let mut left = 0;
    while began.elapsed() < life {
        if cover_at.is_some_and(|at| began.elapsed() >= at) {
            m.cover_screen(true)?;
            write(&sign, b"")?;
            cover_at = None;
        }
        if left < b.leaves_full_screen && cover_at.is_none() && fs::remove_file(asked_to_leave(m)).is_ok() {
            m.cover_screen(false)?;
            fs::remove_file(&sign)?;
            left += 1;
            if b.covers_again_after_ms > 0 {
                cover_at = Some(began.elapsed() + Duration::from_millis(b.covers_again_after_ms));
            }
        }
        m.sleep(Duration::from_millis(20))?;
    }
    let _ = fs::remove_file(sign);
    Ok(())
}

/// `oc-runner.exe --to-window` and `--let-go`. Each call leaves a line in `services.txt` beside it.
fn in_session(m: &dyn Machine, service: &str) -> Run<u32> {
    const STAYS: u32 = 3;
    const NOTHING_TO_DO: u32 = 4;
    let calls = asked_to_leave(m).with_file_name("services.txt");
    let mut calls = fs::File::options().create(true).append(true).open(calls)?;
    writeln!(calls, "{service}")?;
    if service == "--let-go" {
        return Ok(0);
    }
    let question = asked_to_leave(m);
    if !question.with_file_name("covers").exists() {
        return Ok(NOTHING_TO_DO);
    }
    write(&question, b"")?;
    for _ in 0..25 {
        if !question.exists() {
            return Ok(0);
        }
        m.sleep(Duration::from_millis(20))?;
    }
    Ok(if fs::remove_file(question).is_ok() { STAYS } else { 0 })
}

/// Beside the program, or in Windows' folder for programs of its kind.
fn has_dll(m: &dyn Machine, me: &Program, dll: &str) -> Run<bool> {
    let system = match pe::arch_of(&start_of(&me.file)?) {
        Some(Arch::X86) => "syswow64",
        _ => "system32",
    };
    let beside = me.image.rsplit_once('\\').map_or("", |(folder, _)| folder);
    for folder in [beside, &format!("C:\\windows\\{system}")] {
        if on_mac(m, &format!("{folder}\\{dll}"))?.is_file() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The engine's report of an exception that nobody has handled.
fn crash(m: &dyn Machine, b: &Behaviour, exception: u32) -> Run<u32> {
    let what = match exception {
        ACCESS_VIOLATION => "page fault on write access to 0x00000010",
        _ => &format!("0x{exception:08x}"),
    };
    let mut lines = match exception {
        ACCESS_VIOLATION => vec![
            "wine: Unhandled page fault on write access to 00000010 at address 0016149A (thread 0024), starting debugger...".to_owned(),
            "WineDbg attached to pid 0020".to_owned(),
            format!("Unhandled exception: {what} in wow64 32-bit code (0x0016149a)."),
        ],
        _ => vec![
            format!("wine: Unhandled exception {what} in thread 24 at address 0016149A (thread 0024), starting debugger..."),
            "WineDbg attached to pid 0020".to_owned(),
            format!("Unhandled exception: {what} in thread 24 (0x0016149a)."),
        ],
    };
    lines.push("Register dump:".into());
    lines.push(" EIP:0016149a ESP:0026f9cc EBP:0026f9cc EFLAGS:20000286(   - --  I S - -P- )".into());
    lines.push("Backtrace:".into());
    if let Some(module) = &b.crash_in {
        lines.push(format!("=>0 0x0016149a in {module} (+0x149a) (0x0026f9cc)"));
    }
    lines.push("System information:".into());
    for line in &lines {
        m.log(line)?;
    }
    if b.hang_after_crash {
        wait_for_ever(m)?;
    }
    Ok(exception)
}

fn pass_time(m: &dyn Machine, time: Duration, busy: Option<Busy>) -> Run<()> {
    let Some(busy) = busy else { return m.sleep(time) };
    let end = Instant::now() + time;
    let file = on_mac(m, "C:\\users\\user\\AppData\\Local\\Temp\\busy.tmp")?;
    while Instant::now() < end {
        match busy {
            Busy::Disk => {
                write(&file, &[1; 256 * 1024])?;
                fs::File::open(&file)?.sync_all()?;
            }
            Busy::Cpu => {
                let spin = Instant::now() + Duration::from_millis(20);
                while Instant::now() < spin {
                    std::hint::spin_loop();
                }
            }
        }
        m.sleep(Duration::from_millis(30))?;
    }
    if busy == Busy::Disk {
        fs::remove_file(file)?;
    }
    Ok(())
}

fn start_child(m: &dyn Machine, me: &Program, child: &Spawn) -> Run<()> {
    let program = match (&child.path, &child.behaviour) {
        (Some(path), Some(behaviour)) => {
            let file = write_windows(m, path, Some(behaviour))?;
            Program {
                image: path.clone(),
                file,
            }
        }
        (Some(path), None) => find(m.tree(), m.folder(), path)
            .ok_or_else(|| Halt::Failed(format!("{path} is not there to be started")))?,
        (None, behaviour) => {
            let folder = "C:\\users\\user\\AppData\\Local\\Temp";
            let name = tree::file_name(&me.image);
            let image = (1..)
                .map(|n| format!("{folder}\\fx-{n}.tmp\\{name}"))
                .find(|image| tree::to_mac(m.tree(), image).is_some_and(|file| !file.exists()));
            let image = image.ok_or_else(|| Halt::Failed("the tree has no drive C:".into()))?;
            let nothing = Behaviour::default();
            let file = write_windows(m, &image, Some(behaviour.as_ref().unwrap_or(&nothing)))?;
            Program { image, file }
        }
    };
    m.start(&program, &child.args, m.folder())
}

fn add_uninstall_entry(m: &dyn Machine, me: &Program, entry: &Uninstall) -> Run<()> {
    let part = if pe::arch_of(&start_of(&me.file)?) == Some(Arch::X86) {
        "Software\\Wow6432Node"
    } else {
        "Software"
    };
    let key = format!("HKLM\\{part}\\{UNINSTALL}\\{}", entry.key);
    for (name, value) in [
        ("DisplayName", &entry.name),
        ("DisplayVersion", &entry.version),
        ("Publisher", &entry.publisher),
        ("InstallLocation", &entry.location),
        ("UninstallString", &entry.command),
        ("DisplayIcon", &entry.icon),
    ] {
        if !value.is_empty() {
            set(m, &key, name, Value::Text(value.clone()))?;
        }
    }
    Ok(())
}

fn set(m: &dyn Machine, key: &str, name: &str, value: Value) -> Run<()> {
    m.registry(Request::Set {
        key: key.into(),
        name: name.into(),
        value,
    })?
    .map(|_| ())
    .map_err(Halt::Failed)
}

fn on_mac(m: &dyn Machine, windows: &str) -> Run<PathBuf> {
    tree::to_mac(m.tree(), windows).ok_or_else(|| Halt::Failed(format!("{windows} is on no drive of the tree")))
}

fn write_windows(m: &dyn Machine, path: &str, behaviour: Option<&Behaviour>) -> Run<PathBuf> {
    let file = on_mac(m, path)?;
    let mut content = match path.to_lowercase().rsplit_once('.') {
        Some((_, "exe")) => Pe::new(Arch::X64).build(),
        Some((_, "dll")) => Pe::new(Arch::X64).dll().build(),
        _ => path.as_bytes().to_vec(),
    };
    content.extend(behaviour.map(Behaviour::trailer).unwrap_or_default());
    write(&file, &content)?;
    Ok(file)
}

fn write(file: &Path, content: &[u8]) -> Run<()> {
    let result = fs::create_dir_all(file.parent().unwrap_or(file)).and_then(|()| fs::write(file, content));
    result.map_err(|e| Halt::Failed(format!("{}: {e}", file.display())))
}

// ---- the app's runner ----

#[derive(Default, Serialize)]
struct Line<'a> {
    t: u64,
    ev: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    mark: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    main: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    procs: Option<Vec<Process<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<u32>,
}
#[derive(Serialize)]
struct Process<'a> {
    pid: u32,
    image: &'a str,
}

/// `oc-runner.exe`: starts one command and reports every process of it. Of `--as-x64` it only says that it was there.
fn runner(m: &dyn Machine, args: &[String]) -> Run<u32> {
    const BAD_JOB: u32 = 2;
    if let [service] = args
        && service.starts_with("--")
    {
        return in_session(m, service);
    }
    let job = args
        .first()
        .and_then(|file| tree::to_mac(m.tree(), file))
        .and_then(|file| fs::read_to_string(file).ok());
    let lines: Vec<_> = job.as_deref().unwrap_or_default().lines().collect();
    let [folder, command, report] = lines[..] else {
        m.log("oc-runner: the job file does not have three lines")?;
        return Ok(BAD_JOB);
    };
    match args.get(1..).unwrap_or_default() {
        [] => {}
        [switch] if switch == "--as-x64" => m.log("oc-runner: the installer is told that Windows is x64")?,
        _ => return Ok(BAD_JOB),
    }
    let report = on_mac(m, report)?;
    let Ok(mut report) = fs::File::create(&report) else {
        m.log("oc-runner: the report cannot be created")?;
        return Ok(BAD_JOB);
    };
    let began = Instant::now();
    let mut tell = |line: Line| -> Run<()> {
        let mut text = serde_json::to_vec(&Line {
            t: began.elapsed().as_millis() as u64,
            ..line
        })
        .map_err(|e| Halt::Failed(e.to_string()))?;
        text.push(b'\n');
        Ok(report.write_all(&text)?)
    };

    let words = command_line::split(command);
    let folder = tree::to_mac(m.tree(), folder).filter(|folder| folder.is_dir());
    let program = words.first().and_then(|name| find(m.tree(), folder.as_deref()?, name));
    let (Some(folder), Some(program)) = (folder, program) else {
        tell(Line {
            ev: "failed",
            error: Some(FILE_NOT_FOUND),
            ..Line::default()
        })?;
        return Ok(1);
    };
    if !start_of(&program.file)?.starts_with(b"MZ") {
        tell(Line {
            ev: "failed",
            error: Some(BAD_EXE_FORMAT),
            ..Line::default()
        })?;
        return Ok(1);
    }

    let mut job = m.start_job(&program, &words[1..], &folder)?;
    let mut running = BTreeMap::new();
    let mut main = None;
    let mut result = None;
    let mut next_sign = Instant::now();
    let run = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    let (mut count, mut mark) = (0, String::new());
    loop {
        match job.next(Duration::from_millis(100))? {
            Some(JobEvent::Started { pid, image }) => {
                let ev = if main.is_none() { "start" } else { "new" };
                main.get_or_insert(pid);
                tell(Line {
                    ev,
                    pid: Some(pid),
                    image: Some(&image),
                    ..Line::default()
                })?;
                running.insert(pid, image);
            }
            Some(JobEvent::Ended { pid, code }) => {
                running.remove(&pid);
                let is_main = main == Some(pid);
                if is_main {
                    result = Some(code);
                    next_sign = Instant::now();
                }
                tell(Line {
                    ev: "exit",
                    pid: Some(pid),
                    code: Some(code),
                    main: Some(is_main),
                    ..Line::default()
                })?;
            }
            None => {}
        }
        let Some(code) = result else { continue };
        let is_time = Instant::now() >= next_sign;
        if running.is_empty() || is_time {
            count += 1;
            mark = format!("{run:x}.{count}");
            for root in ["HKLM", "HKCU"] {
                let (key, name) = (format!(r"{root}\Software\Wine\OpenCross"), "Saved".to_owned());
                let value = Value::Text(mark.clone());
                let _ = m.registry(Request::Set { key, name, value })?;
            }
        }
        if running.is_empty() {
            tell(Line {
                ev: "end",
                mark: Some(&mark),
                code: Some(code),
                ..Line::default()
            })?;
            return Ok(0);
        }
        if is_time {
            next_sign += Duration::from_secs(1);
            let procs = running.iter().map(|(&pid, image)| Process { pid, image }).collect();
            tell(Line {
                ev: "alive",
                mark: Some(&mark),
                procs: Some(procs),
                ..Line::default()
            })?;
        }
    }
}
