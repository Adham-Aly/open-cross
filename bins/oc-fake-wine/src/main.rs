//! Stands in for the engine's programs in tests: `wine`, `wineserver` and every Windows program. Which one it is depends on the
//! name it was started with, as for the real engine.
//!
//! `wine <program> <arguments>` finds the server of the tree or starts it, and becomes the program: the same process, whose
//! first argument is then the program's Windows path. What programs do is in `oc_testkit::programs`.

mod compat;
mod process;
mod program;
mod protocol;
mod server;
mod window;

use oc_testkit::{ENGINE_VERSION, lay_out_engine, programs, tree};
use protocol::ServerFolder;
use std::{
    env, fs,
    io::Write,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

/// `wine` cannot open the program: the low 8 bits of Windows' status for it.
const NOT_OPENED: u8 = 53;
const WRONG_USAGE: u8 = 64;

fn main() -> ExitCode {
    process::blocked_signals();
    let mut args = env::args();
    let me = args.next().unwrap_or_default();
    let args: Vec<_> = args.collect();
    if tree::split_drive(&me).is_some() {
        return program::main(&me, &args);
    }
    let name = Path::new(&me)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    let result = match (name.as_str(), words.as_slice()) {
        ("oc-fake-wine", ["--make-engine", folder]) => make_engine(Path::new(folder)),
        ("oc-fake-wine", _) => {
            log("usage: oc-fake-wine --make-engine <folder>");
            return WRONG_USAGE.into();
        }
        ("wineserver", words) => server::main(words),
        (_, ["--version"]) => {
            print(ENGINE_VERSION);
            return ExitCode::SUCCESS;
        }
        ("wine", _) => wine(&args),
        // The engine has links such as `msiexec`, which name the program.
        (program, _) => wine(&[&[program.to_string()], &args[..]].concat()),
    };
    result.unwrap_or_else(|why| {
        log(&format!("wine: {why}"));
        ExitCode::FAILURE
    })
}

fn make_engine(folder: &Path) -> Result<ExitCode, String> {
    let me = env::current_exe().map_err(|e| e.to_string())?;
    lay_out_engine(folder, &me)
        .map(|()| ExitCode::SUCCESS)
        .map_err(|e| format!("{e}: {:?}", e.source))
}

/// Writes to standard output. Windows programs do not notice when nobody reads it any more.
fn print(text: &str) {
    write(std::io::stdout(), text);
}
/// The same for messages of the engine, on standard error.
fn log(text: &str) {
    write(std::io::stderr(), text);
}
fn write(mut to: impl Write, text: &str) {
    // In one piece, because other programs write to the same place.
    let _ = to.write_all(format!("{text}\n").as_bytes());
}

/// The folder in `WINEPREFIX`. The real engine falls back to one in the home folder, which must never happen here.
fn prefix() -> Result<PathBuf, String> {
    let path = env::var_os("WINEPREFIX")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    let path = path.ok_or("the fake engine needs WINEPREFIX, an absolute path")?;
    match fs::create_dir(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(format!("{}: {e}", path.display())),
        _ => path.canonicalize().map_err(|e| format!("{}: {e}", path.display())),
    }
}

fn wine(args: &[String]) -> Result<ExitCode, String> {
    let Some((name, args)) = args.split_first() else {
        log("Usage: wine PROGRAM [ARGUMENTS...]");
        return Ok(ExitCode::FAILURE);
    };
    let tree = prefix()?;
    ServerFolder::of(&tree)
        .map_err(|e| e.to_string())?
        .connect_or_start(&tree)?;
    let folder = env::current_dir().map_err(|e| format!("the current folder: {e}"))?;
    let Some(program) = programs::find(&tree, &folder, name) else {
        log(&format!("wine: failed to open {name:?}"));
        return Ok(NOT_OPENED.into());
    };
    let me = process::own_file()?;
    Err(format!(
        "{}: {}",
        me.display(),
        Command::new(&me).arg0(&program.image).args(args).exec()
    ))
}
