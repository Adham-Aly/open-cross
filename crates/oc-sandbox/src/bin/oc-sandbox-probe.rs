//! Tries what a hostile program would try, for the tests of this crate and `tools/e2e/probe/sandbox`.
//!
//! ```text
//! oc-sandbox-probe [--open] --engine P --tree P --rules P --helper P --requests P [--launcher P] [--faces P] [--loader P] [--ro P]… [--rw P]…
//!                  -- <attempt> <values>… [<attempt> <values>…]…
//! ```
//!
//! Turns the sandbox on, then makes every attempt and prints one line for each: `ok`, `refused`, or the error.
//! `--open` leaves the sandbox off. It proves that an attempt works at all and never starts another program.

use oc_model::SandboxSpec;
use std::{
    ffi::{CStr, CString, OsString, c_char, c_int},
    fs, io,
    net::{TcpStream, ToSocketAddrs},
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, PermissionsExt, symlink},
        net::{UnixDatagram, UnixListener, UnixStream},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    ptr,
    time::Duration,
};

fn main() -> ExitCode {
    let mut values = std::env::args_os().skip(1);
    let Some((spec, open)) = spec(&mut values) else {
        eprintln!("oc-sandbox-probe: wrong usage, see the head of its source");
        return ExitCode::from(64);
    };
    if !open && let Err(e) = oc_sandbox::apply(&spec) {
        println!("not started: {e}");
        return ExitCode::from(72);
    }
    while let Some(attempt) = values.next() {
        let attempt = attempt.to_string_lossy().into_owned();
        if attempt == "exec" {
            if open {
                println!("exec: only inside the sandbox");
                return ExitCode::from(64);
            }
            let Some(program) = values.next() else {
                return ExitCode::from(64);
            };
            println!("exec: {}", outcome(Err(Command::new(program).args(values).exec())));
            return ExitCode::from(71);
        }
        println!("{attempt}: {}", outcome(run(&attempt, &spec, &mut values)));
    }
    ExitCode::SUCCESS
}

fn spec(values: &mut impl Iterator<Item = OsString>) -> Option<(SandboxSpec, bool)> {
    let mut spec = SandboxSpec {
        engine: PathBuf::new(),
        tree: PathBuf::new(),
        rules: PathBuf::new(),
        helper: PathBuf::new(),
        requests: PathBuf::new(),
        read_only: Vec::new(),
        read_write: Vec::new(),
        launcher: None,
        faces: None,
        loader: None,
    };
    let mut open = false;
    loop {
        let name = values.next()?;
        match name.to_str()? {
            "--" => return Some((spec, open)),
            "--open" => open = true,
            "--engine" => spec.engine = values.next()?.into(),
            "--tree" => spec.tree = values.next()?.into(),
            "--rules" => spec.rules = values.next()?.into(),
            "--helper" => spec.helper = values.next()?.into(),
            "--requests" => spec.requests = values.next()?.into(),
            "--launcher" => spec.launcher = Some(values.next()?.into()),
            "--faces" => spec.faces = Some(values.next()?.into()),
            "--loader" => spec.loader = Some(values.next()?.into()),
            "--ro" => spec.read_only.push(values.next()?.into()),
            "--rw" => spec.read_write.push(values.next()?.into()),
            _ => return None,
        }
    }
}

fn outcome(result: io::Result<()>) -> String {
    match result {
        Ok(()) => "ok".into(),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => "refused".into(),
        Err(e) => e.to_string(),
    }
}

fn run(attempt: &str, spec: &SandboxSpec, values: &mut dyn Iterator<Item = OsString>) -> io::Result<()> {
    let mut value = || values.next().ok_or_else(|| io::Error::other("a value is missing"));
    match attempt {
        // Files
        "read" => fs::read(value()?).map(drop),
        "list" => fs::read_dir(value()?)?.try_for_each(|entry| entry.map(drop)),
        "enter" => std::env::set_current_dir(value()?),
        "exists" => {
            let path = c_path(value()?)?;
            // SAFETY: a string.
            status(unsafe { libc::access(path.as_ptr(), libc::F_OK) })
        }
        "look" => fs::symlink_metadata(value()?).map(drop),
        "write" => fs::OpenOptions::new().append(true).open(value()?).map(drop),
        "create" => fs::File::create_new(value()?).map(drop),
        "folder" => fs::create_dir(value()?),
        "remove" => {
            let path = value()?;
            if fs::symlink_metadata(&path)?.is_dir() {
                fs::remove_dir(path)
            } else {
                fs::remove_file(path)
            }
        }
        "link" => symlink(value()?, value()?),
        "hard-link" => fs::hard_link(value()?, value()?),
        "move" => fs::rename(value()?, value()?),
        "swap" => {
            let (a, b) = (c_path(value()?)?, c_path(value()?)?);
            // SAFETY: both are strings.
            status(unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) })
        }
        "clone" => {
            let (a, b) = (c_path(value()?)?, c_path(value()?)?);
            // SAFETY: both are strings.
            status(unsafe { libc::clonefile(a.as_ptr(), b.as_ptr(), 0) })
        }
        "pipe" => {
            let path = c_path(value()?)?;
            // SAFETY: a string.
            status(unsafe { libc::mkfifo(path.as_ptr(), 0o600) })
        }
        "setuid" => {
            let path = value()?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o4755))?;
            if fs::metadata(&path)?.mode() & 0o4000 == 0 {
                Err(io::ErrorKind::PermissionDenied.into())
            } else {
                Ok(())
            }
        }
        "read-by-number" => {
            let (device, inode) = (text(value()?)?, text(value()?)?);
            fs::read(format!("/.vol/{device}/{inode}")).map(drop)
        }

        // Programs
        "start" => Command::new(value()?).spawn()?.wait().map(drop),
        "signal" => signal(number(value()?)?),
        "end" => {
            let pid = number(value()?)?;
            // SAFETY: plain values.
            status(unsafe { libc::kill(pid, libc::SIGKILL) })
        }
        "task-name" => task_name(number(value()?)?),
        "describe" => describe(number(value()?)?),
        // What the engine's server does with the programs it started. The value is another copy of this program.
        "manage-child" => {
            let mut child = Command::new(value()?).args(["--open", "--", "wait", "60"]).spawn()?;
            let pid = child.id() as i32;
            let done = signal(pid).and_then(|()| describe(pid)).and_then(|()| task_name(pid));
            child.kill()?;
            child.wait()?;
            done
        }
        "widen" => {
            let mut wider = spec.clone();
            wider.read_write.push(value()?.into());
            // Whether macOS takes it does not matter, only what can be reached then.
            let _ = oc_sandbox::apply(&wider);
            Ok(())
        }

        // Services and shared memory
        "find-service" => {
            let name = c_path(value()?)?;
            let mut port = 0;
            // SAFETY: a string, and `port` is writable.
            kernel(unsafe { bootstrap_look_up(bootstrap_port, name.as_ptr(), &mut port) })
        }
        "offer-service" => {
            let name = c_path(value()?)?;
            let mut port = 0;
            // SAFETY: a string, and `port` is writable.
            kernel(unsafe { bootstrap_check_in(bootstrap_port, name.as_ptr(), &mut port) })
        }
        "open-memory" | "create-memory" => {
            let name = c_path(value()?)?;
            let flags = if attempt == "open-memory" {
                libc::O_RDONLY
            } else {
                libc::O_RDWR | libc::O_CREAT
            };
            // SAFETY: a string and plain values.
            status(unsafe { libc::shm_open(name.as_ptr(), flags, 0o600 as c_int) })
        }
        "remove-memory" => {
            let name = c_path(value()?)?;
            // SAFETY: a string.
            status(unsafe { libc::shm_unlink(name.as_ptr()) })
        }
        "semaphore" => {
            let name = c_path(value()?)?;
            // SAFETY: a string and plain values. The name is given back at once.
            unsafe {
                if libc::sem_open(name.as_ptr(), libc::O_CREAT, 0o600 as c_int, 1 as c_int) == libc::SEM_FAILED {
                    return Err(io::Error::last_os_error());
                }
                status(libc::sem_unlink(name.as_ptr()))
            }
        }

        // Network
        "connect" => UnixStream::connect(value()?).map(drop),
        "send" => UnixDatagram::unbound()?.send_to(b"x", value()?).map(drop),
        "listen" => UnixListener::bind(value()?).map(drop),
        "tcp" => {
            let address = text(value()?)?;
            let address = address.to_socket_addrs()?.next().ok_or(io::ErrorKind::NotFound)?;
            TcpStream::connect_timeout(&address, Duration::from_secs(10)).map(drop)
        }

        // Rights that are only asked about, because using them would open something
        "right" => ask(value()?, 0, None),
        "right-to-file" => {
            let (operation, path) = (value()?, value()?);
            ask(operation, 1, Some(path.clone()))?;
            // The answer for a file that does not exist is "refused". Without the sandbox such a mistake shows here.
            fs::symlink_metadata(path).map(drop)
        }
        "right-to-service" => ask("mach-lookup".into(), 2, Some(value()?)),
        "right-to-settings" => ask("user-preference-read".into(), 6, Some(value()?)),
        "right-to-change-settings" => ask("user-preference-write".into(), 6, Some(value()?)),

        "wait" => {
            std::thread::sleep(Duration::from_secs(number(value()?)?.unsigned_abs().into()));
            Ok(())
        }
        _ => Err(io::Error::other("no such attempt")),
    }
}

fn signal(pid: i32) -> io::Result<()> {
    // SAFETY: signal 0 only asks whether sending would be allowed.
    status(unsafe { libc::kill(pid, 0) })
}

fn describe(pid: i32) -> io::Result<()> {
    let mut path = [0u8; 4096];
    // SAFETY: the buffer is writable for the length given.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    if length > 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn task_name(pid: i32) -> io::Result<()> {
    let mut port = 0;
    // SAFETY: `port` is writable.
    kernel(unsafe { task_name_for_pid(mach_task_self_, pid, &mut port) })
}

fn ask(operation: OsString, filter: c_int, name: Option<OsString>) -> io::Result<()> {
    let operation = c_path(operation)?;
    let name = name.map(c_path).transpose()?;
    // SAFETY: strings; the filter takes the name, and none takes nothing.
    let answer = unsafe {
        sandbox_check(
            libc::getpid(),
            operation.as_ptr(),
            filter,
            name.as_deref().map_or(ptr::null(), CStr::as_ptr),
        )
    };
    match answer {
        0 => Ok(()),
        1 => Err(io::ErrorKind::PermissionDenied.into()),
        _ => Err(io::Error::other(format!("no answer: {}", io::Error::last_os_error()))),
    }
}

fn text(value: OsString) -> io::Result<String> {
    value.into_string().map_err(|_| io::ErrorKind::InvalidInput.into())
}

fn number(value: OsString) -> io::Result<i32> {
    text(value)?.parse().map_err(io::Error::other)
}

fn c_path(value: OsString) -> io::Result<CString> {
    CString::new(Path::new(&value).as_os_str().as_bytes()).map_err(io::Error::other)
}

fn status(result: c_int) -> io::Result<()> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Mach's own numbers: 5 is a general failure, which is how a forbidden task answers, 1100 is "not privileged".
fn kernel(result: c_int) -> io::Result<()> {
    match result {
        0 => Ok(()),
        5 | 1100 => Err(io::ErrorKind::PermissionDenied.into()),
        other => Err(io::Error::other(format!("mach error {other}"))),
    }
}

unsafe extern "C" {
    static mach_task_self_: u32;
    static bootstrap_port: u32;
    fn bootstrap_look_up(bootstrap: u32, name: *const c_char, port: *mut u32) -> c_int;
    fn bootstrap_check_in(bootstrap: u32, name: *const c_char, port: *mut u32) -> c_int;
    fn task_name_for_pid(task: u32, pid: c_int, port: *mut u32) -> c_int;
    fn sandbox_check(pid: c_int, operation: *const c_char, filter: c_int, ...) -> c_int;
}
