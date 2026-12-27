use crate::sys;
use oc_model::*;
use std::{
    collections::HashSet,
    io,
    path::{Component, Path, PathBuf},
};

/// A folder that every sandbox of ours hides, and that everybody else may read.
const HIDDEN: &str = "/private/tmp";

/// Wine's own programs that run in every session or only start another program. A session with nothing else is idle.
const SYSTEM: [&str; 17] = [
    "services",
    "winedevice",
    "plugplay",
    "svchost",
    "rpcss",
    "conhost",
    "tabtip",
    "wineboot",
    "start",
    "explorer",
    // Services that programs start, for example an installer Windows' own one. They end with the session.
    "msiexec",
    "spoolsv",
    "termsv",
    "winmgmt",
    "wuauserv",
    "lsass",
    // Only while it lists the windows for us. After a crash it belongs to the program.
    "winedbg",
];

/// Every process of the engine at `engine` that belongs to `tree`.
///
/// These are the processes that run a program from the engine's folder in a sandbox that may read the tree. An engine
/// process without a sandbox could read every tree, so it belongs to none. They are found as well when the engine has been
/// moved or deleted since they started.
///
/// An empty list means that there was a moment at which no such process existed. Processes in a list may have ended or
/// started others since: whoever ends processes lists them again until none is left.
pub fn processes_of(engine: &Path, tree: &Path) -> Result<Vec<EngineProcess>> {
    let search = Search {
        engine_as_given: engine,
        engine: engine_folder(engine)?,
        faces: tree.ancestors().nth(2).map(|bottle| bottle.join("faces")),
        tree: folder(tree)?,
    };
    let failed = |e: io::Error| OcError::new(Code::Internal, "cannot list the processes").caused_by(e);
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    loop {
        let before = seen.len();
        for pid in sys::own_user_pids().map_err(failed)? {
            if seen.insert(pid) {
                found.extend(search.look_at(pid).map_err(failed)?);
            }
        }
        // A program may start another and end before it is looked at. The other one is then missing in the IDs, so they are
        // read again until they name nobody new.
        if seen.len() == before {
            return Ok(found);
        }
    }
}

struct Search<'a> {
    engine_as_given: &'a Path,
    engine: PathBuf,
    tree: PathBuf,
    /// Programs of the bottle are started through links in here, which lead to the engine.
    faces: Option<PathBuf>,
}

impl Search<'_> {
    /// None when the process is not one of those searched for, or has ended.
    fn look_at(&self, pid: i32) -> io::Result<Option<EngineProcess>> {
        let Some(start) = sys::start_time(pid)? else {
            return Ok(None);
        };
        if !sys::sandbox_allows_reading(pid, &self.tree)? || sys::sandbox_allows_reading(pid, Path::new(HIDDEN))? {
            return Ok(None);
        }
        let started = sys::started_as(pid);
        // Where the file is now, and where it was at the start.
        let paths = [
            sys::program(pid),
            started.as_ref().map(|started| without_dots(&started.program)),
        ];
        let in_engine = |path: &PathBuf| {
            let through_face = self.faces.as_ref().is_some_and(|faces| path.starts_with(faces));
            path.starts_with(&self.engine) || path.starts_with(self.engine_as_given) || through_face
        };
        let Some(program) = paths.into_iter().flatten().find(in_engine) else {
            return Ok(None);
        };
        let native = program.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        let (image, system) = match started {
            Some(started) => describe(&native, &started.arguments),
            // It is starting or ending. Taking it for a program of the user is the safe mistake: nobody ends a session
            // with one.
            None => (native.into_owned(), false),
        };
        // Everything above was read by ID. If another process has it by now, the answers may be a mixture of both.
        Ok((sys::start_time(pid)? == Some(start)).then_some(EngineProcess {
            pid,
            start,
            image,
            system,
        }))
    }
}

/// Resolves `..` in a path the kernel only remembers as text: the engine starts itself as `lib/wine/../../bin/wine`.
fn without_dots(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                plain.pop();
            }
            other => plain.push(other),
        }
    }
    plain
}

/// Of an engine that is gone, the real path of what is left, and the rest as it was given.
fn engine_folder(path: &Path) -> Result<PathBuf> {
    match folder(path) {
        Err(e) if e.code == Code::NotFound => {
            let left = path.ancestors().find_map(|p| Some((p, p.canonicalize().ok()?)));
            let Some((parent, real)) = left else { return Err(e) };
            Ok(real.join(path.strip_prefix(parent).unwrap_or(Path::new(""))))
        }
        found => found,
    }
}

/// The real path, as the kernel reports it for processes and compares it in sandboxes.
fn folder(path: &Path) -> Result<PathBuf> {
    let failed = |e: io::Error| {
        let code = if e.kind() == io::ErrorKind::NotFound {
            Code::NotFound
        } else {
            Code::Internal
        };
        OcError::new(code, format!("cannot open {}", path.display())).caused_by(e)
    };
    // A link in the place of a tree would make somebody else's folder the tree.
    if !path.symlink_metadata().map_err(failed)?.is_dir() {
        return Err(OcError::new(
            Code::BadData,
            format!("{} is not a folder", path.display()),
        ));
    }
    path.canonicalize().map_err(failed)
}

/// Name and `system` flag from the Mac program's name and the arguments. Wine puts the Windows command line, as its parent
/// wrote it, in the place of the Mac one, so the first argument is a Windows path or a bare name. Until it has done so, the
/// Windows program is the second argument.
fn describe(native: &str, arguments: &[String]) -> (String, bool) {
    let windows = match arguments {
        [first, rest @ ..] if first.starts_with('/') || first == native => rest,
        all => all,
    };
    match windows {
        [image, rest @ ..] if !image.is_empty() && !image.starts_with('-') => (image.clone(), is_system(image, rest)),
        // The server, or the engine asked for its version.
        _ => (native.to_owned(), true),
    }
}

fn is_system(image: &str, arguments: &[String]) -> bool {
    let image = image.to_ascii_lowercase().replace('/', "\\");
    let (folder, file) = image.rsplit_once('\\').unwrap_or(("", &image));
    let name = file.strip_suffix(".exe").unwrap_or(file);
    let has = |switch: &str| arguments.iter().any(|a| a.eq_ignore_ascii_case(switch));
    // Our own helper looks after a program that runs, and must not be taken for one. As an installer's runner it is given a file.
    if (folder, name) == ("c:\\opencross", "oc-runner") {
        return has("--to-window") || has("--let-go");
    }
    // Games have files called start.exe and services.exe too: outside the Windows folder the name says nothing.
    let known_place = match folder.split_once(":\\").map(|(_, f)| f) {
        Some("windows" | "windows\\system32" | "windows\\syswow64") => true,
        Some(_) => false,
        // Wine starts its own `start.exe /exec` like this for a command without a path.
        None => folder.is_empty() && (name != "start" || has("/exec")),
    };
    let known_use = match name {
        "explorer" => arguments.iter().any(|a| is_desktop(a)),
        "msiexec" => has("/v"),
        "winedbg" => arguments.join(" ").contains("info wnd"),
        // Any other one shows the window of a console program, which ends with that program.
        "conhost" => has("--headless") || has("--unix"),
        _ => true,
    };
    known_place && known_use && SYSTEM.contains(&name)
}

/// `/desktop`, or `/desktop=name,800x600`.
fn is_desktop(argument: &str) -> bool {
    argument.get(..8).is_some_and(|a| a.eq_ignore_ascii_case("/desktop"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(native: &str, arguments: &[&str], image: &str, system: bool) {
        let arguments: Vec<String> = arguments.iter().map(|&a| a.into()).collect();
        assert_eq!(describe(native, &arguments), (image.into(), system), "{arguments:?}");
    }

    #[test]
    fn names_the_engines_own_programs() {
        check(
            "wineserver",
            &["/e/wine/lib/wine/../../bin/wineserver"],
            "wineserver",
            true,
        );
        check("wineserver", &["wineserver"], "wineserver", true);
        check("wineserver", &[], "wineserver", true);
        check("wine", &["/e/wine/bin/wine", "--version"], "wine", true);
        for name in ["services", "winedevice", "plugplay", "tabtip", "rpcss"] {
            let image = format!("C:\\windows\\system32\\{name}.exe");
            check("wine", &[&image, ""], &image, true);
        }
        let host = "C:\\windows\\system32\\svchost.exe";
        check("wine", &[host, "-k", "LocalServiceNetworkRestricted", ""], host, true);
        // A console without a window, and one that uses the terminal the engine was started in.
        let console = "C:\\windows\\system32\\conhost.exe";
        check("wine", &[console, "--server", "0x5c", "--headless"], console, true);
        let size = ["--width", "80", "--height", "25", "--server", "0x5c"];
        for kind in ["--headless", "--unix"] {
            check("wine", &[&[console, kind], &size[..]].concat(), console, true);
        }
        let installer = "C:\\windows\\system32\\msiexec.exe";
        check("wine", &[installer, "/V"], installer, true);
        check("wine", &["start.exe", "/exec", "cmd"], "start.exe", true);
        check("wine", &["/e/bin/wine", "wineboot", "-i"], "wineboot", true);
        check(
            "wine",
            &["C:\\Windows\\SysWOW64\\Explorer.EXE", "/Desktop"],
            "C:\\Windows\\SysWOW64\\Explorer.EXE",
            true,
        );
        check("wine", &["explorer", "/desktop=shell,800x600"], "explorer", true);
        let debugger = "C:\\windows\\system32\\winedbg.exe";
        check("wine", &[debugger, "--command", "info wnd"], debugger, true);
        check("wine", &[debugger, "--auto", "32", "96"], debugger, false);
        let ours = "C:\\opencross\\oc-runner.exe";
        check("wine", &[ours, "--to-window"], ours, true);
        check("wine", &[ours, "--let-go"], ours, true);
        check("wine", &[ours, "C:\\opencross\\job.txt"], ours, false);
    }

    #[test]
    fn everything_else_belongs_to_the_user() {
        let game = "C:\\Program Files\\Größe & Co\\game.exe";
        check("wine", &["/e/wine/bin/wine", game, "-x"], game, false);
        check("wine", &[game, "-x", ""], game, false);
        check("wine", &["ping", "-n", "6"], "ping", false);
        for image in [
            "C:\\Game\\start.exe",
            "D:\\services.exe",
            "start.exe",
            "C:\\windows\\explorer.exe",
            "C:\\windows\\system32\\msiexec.exe",
            "bin\\start.exe",
        ] {
            check("wine", &[image, "/x"], image, false);
        }
        // It owns the window of a console program.
        let console = "C:\\windows\\system32\\conhost.exe";
        check("wine", &[console, "--server", "0x5c"], console, false);
    }
}
