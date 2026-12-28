//! Turning this process into an engine process.

use crate::support::describe;
use oc_model::*;
use std::{
    fs::{self, File},
    io::Read,
    os::unix::process::CommandExt,
    path::Path,
    process::Command,
};

const PLAN_LIMIT: u64 = 1 << 20;
const LINE_START: &str = "opencross-helper: ";

/// The last line of a process that could not become the engine. Whoever reads its output finds the reason there.
pub fn failure_line(e: &OcError) -> String {
    format!("{LINE_START}{}: {}", e.code, describe(e)).replace(['\n', '\r'], " ")
}

/// The opposite of `failure_line`.
pub fn read_failure(line: &str) -> Option<OcError> {
    let (code, detail) = line.strip_prefix(LINE_START)?.split_once(": ")?;
    let error = OcError::new(code.parse().ok()?, detail);
    Some(error.with("hint", "The Windows engine could not be started."))
}

/// Plans are accepted only from `<support>/work`, which no Windows program can write to: a plan decides its own sandbox.
pub fn read_plan(support: &Path, path: &Path) -> Result<LaunchPlan> {
    let bad = |why: &str| OcError::new(Code::BadData, format!("{}: {why}", path.display())).with("file", "plan");
    let real = fs::canonicalize(path).map_err(|e| bad("cannot be read").caused_by(e))?;
    if !real.starts_with(support.join("work")) {
        return Err(bad("plans are only read from the work folder"));
    }
    let mut text = String::new();
    File::open(&real)
        .and_then(|f| f.take(PLAN_LIMIT + 1).read_to_string(&mut text))
        .map_err(|e| bad("cannot be read").caused_by(e))?;
    if text.len() as u64 > PLAN_LIMIT {
        return Err(bad("too large"));
    }
    serde_json::from_str(&text).map_err(|e| bad("not a plan").caused_by(e))
}

/// Turns the sandbox on and replaces this process with the engine. Standard input and output pass through; nothing else does.
/// Returns only on failure, and then the sandbox may already be on.
pub fn become_engine(plan: &LaunchPlan) -> OcError {
    if let Err(e) = hear_all_signals() {
        return e;
    }
    if let Err(e) = keep_only_standard_files() {
        return e;
    }
    if let Err(e) = oc_sandbox::apply(&plan.sandbox) {
        return e;
    }
    // Separate from `exec`, so that the reason is known. After the sandbox, because the folder may be the program's own.
    if let Err(e) = std::env::set_current_dir(&plan.cwd) {
        return OcError::new(Code::NotFound, format!("cannot use the folder {}", plan.cwd.display())).caused_by(e);
    }
    let error = Command::new(&plan.program)
        .args(&plan.args)
        .env_clear()
        .envs(&plan.env)
        .exec();
    let code = match error.kind() {
        std::io::ErrorKind::NotFound => Code::EngineMissing,
        _ => Code::Internal,
    };
    OcError::new(code, format!("cannot start {}", plan.program.display())).caused_by(error)
}

/// The app works in threads for which macOS blocks most signals, and whatever is started from one inherits that. The engine
/// never looks at it: its server would not hear that it has to save the registry and go, and its programs would not hear the
/// server.
fn hear_all_signals() -> Result<()> {
    let mut none = 0;
    // SAFETY: plain system calls on a local value. SIGUSR2 is the last signal. Two can never be ignored: that error does not
    // matter.
    let done = unsafe {
        (1..=libc::SIGUSR2).for_each(|signal| {
            libc::signal(signal, libc::SIG_DFL);
        });
        libc::sigemptyset(&mut none);
        libc::pthread_sigmask(libc::SIG_SETMASK, &none, std::ptr::null_mut())
    };
    match done {
        0 => Ok(()),
        error => Err(OcError::new(Code::Internal, "cannot let the engine hear signals")
            .caused_by(std::io::Error::from_raw_os_error(error))),
    }
}

/// Files somebody else opened before us must not reach a Windows program: it could use them past its sandbox.
pub fn keep_only_standard_files() -> Result<()> {
    let open: Vec<i32> = fs::read_dir("/dev/fd")
        .map_err(|e| OcError::new(Code::Internal, "cannot list open files").caused_by(e))?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter(|fd| *fd > 2)
        .collect();
    for fd in open {
        // SAFETY: only sets a flag. The number of the listing itself is closed by now: that error does not matter.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_survives_the_way_through_the_log() {
        let cause = std::io::Error::other("no\nluck");
        let line = failure_line(&OcError::new(Code::SandboxFailed, "macOS refused").caused_by(cause));
        assert_eq!(line, "opencross-helper: sandbox-failed: macOS refused: no luck");
        let error = read_failure(&line).unwrap();
        assert_eq!(
            (error.code, error.detail.as_str()),
            (Code::SandboxFailed, "macOS refused: no luck")
        );
        for other in [
            "",
            "opencross-helper: ",
            "opencross-helper: nonsense: x",
            "wine: Unhandled page fault",
        ] {
            assert!(read_failure(other).is_none(), "{other}");
        }
    }
}
