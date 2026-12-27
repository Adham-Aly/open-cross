//! Running a plan through our helper, which turns the sandbox on and becomes the engine.

use crate::{Mach9, STOP_LIMIT, io_error, output, work_folder};
use oc_model::*;
use rustix::fs::{OFlags, fcntl_setfl};
use std::{
    fs::File,
    io::{self, ErrorKind, Write},
    os::unix::{fs::FileExt, process::ExitStatusExt},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

const PAUSE: Duration = Duration::from_millis(20);
/// What is printed beyond this is dropped.
const OUTPUT_LIMIT: usize = 4 << 20;

impl Mach9 {
    pub(crate) fn run_plan(&self, plan: &LaunchPlan, limit: Option<Duration>, c: &CancelToken) -> Result<RunOutput> {
        let done = self.start_and_wait(plan, limit, c)?;
        self.answer(done)
    }

    /// Asks the engine something in a bottle whose programs go on. Only the question ends when it is cancelled, and it has when
    /// this returns. A session that it has begun by then stays.
    pub fn ask(&self, plan: &LaunchPlan, c: &CancelToken) -> Result<RunOutput> {
        let done = self.start_and(plan, None, c, |child| {
            // Whatever it has become by now has the same process ID.
            let _ = child.kill();
            child
                .wait()
                .map_err(|e| io_error("waiting for the helper", e))
                .map(drop)
        })?;
        self.answer(done)
    }

    fn answer(&self, (status, output): (ExitStatus, String)) -> Result<RunOutput> {
        // A stop kills with the same signal as macOS does when it refuses the engine. But then nothing was printed.
        if status.signal() == Some(libc::SIGKILL) && output.is_empty() {
            self.version()?;
        }
        Ok(RunOutput {
            exit: status
                .code()
                .unwrap_or_else(|| 128 + status.signal().unwrap_or_default()),
            output,
        })
    }

    /// Fails when the command ends with another code, with the end of what it printed in the detail.
    pub(crate) fn expect(&self, plan: &LaunchPlan, exit: i32, limit: Duration, c: &CancelToken) -> Result<()> {
        let done = self.run_plan(plan, Some(limit), c)?;
        if done.exit == exit {
            return Ok(());
        }
        let lines: Vec<_> = done.output.lines().filter(|l| !output::is_from_engine(l)).collect();
        let tail = lines[lines.len().saturating_sub(20)..].join("\n");
        let command = plan.args.join(" ");
        Err(OcError::new(
            Code::Internal,
            format!("{command} ended with {}, not {exit}:\n{tail}", done.exit),
        ))
    }

    pub(crate) fn start_and_wait(
        &self,
        plan: &LaunchPlan,
        limit: Option<Duration>,
        c: &CancelToken,
    ) -> Result<(ExitStatus, String)> {
        self.start_and(plan, limit, c, |child| self.end(child, &plan.sandbox.tree))
    }

    /// `end` ends what was started, when it takes too long or is cancelled.
    fn start_and(
        &self,
        plan: &LaunchPlan,
        limit: Option<Duration>,
        c: &CancelToken,
        end: impl Fn(&mut Child) -> Result<()>,
    ) -> Result<(ExitStatus, String)> {
        c.check()?;
        let mut file = self.work_file("plan-")?;
        let json = serde_json::to_vec(plan).map_err(|e| OcError::new(Code::Internal, "writing a plan").caused_by(e))?;
        file.write_all(&json).map_err(|e| io_error("writing a plan file", e))?;
        // Opened here, because the sandbox lets programs open no file of ours. Not a pipe: Wine shows one to programs as a
        // named pipe, and nothing built on Node.js or Electron starts with that as its output.
        let printed = self.work_file("output-")?;
        let mut child = self.start(file.path(), printed.as_file())?;

        let started = Instant::now();
        let mut output = Output::new(printed.as_file());
        let status = loop {
            // Asked first: what the process wrote before it ended is then in the file.
            let ended = child.try_wait().map_err(|e| io_error("waiting for the helper", e))?;
            output.read().map_err(|e| io_error("reading the program's output", e))?;
            if let Some(status) = ended {
                break status;
            }
            let late = limit.is_some_and(|limit| started.elapsed() >= limit);
            if late || c.check().is_err() {
                end(&mut child)?;
                c.check()?;
                let command = plan.args.join(" ");
                return Err(OcError::new(
                    Code::Internal,
                    format!("{command} took too long and was stopped"),
                ));
            }
            thread::sleep(PAUSE);
        };
        let output = output.finish();
        match helper_error(status, &output) {
            Some(e) => Err(e),
            None => Ok((status, output)),
        }
    }

    fn work_file(&self, prefix: &str) -> Result<NamedTempFile> {
        tempfile::Builder::new()
            .prefix(prefix)
            .tempfile_in(work_folder(&self.layout)?)
            .map_err(|e| io_error("creating a work file", e))
    }

    /// The helper, with `printed` as its standard output and error.
    fn start(&self, plan: &Path, printed: &File) -> Result<Child> {
        let helper = self.layout.helper();
        if !helper.is_file() {
            return Err(OcError::new(
                Code::HelperMissing,
                format!("{} is missing", helper.display()),
            ));
        }
        let start = || {
            fcntl_setfl(printed, OFlags::APPEND)?;
            Command::new(&helper)
                .args(["run", "--plan"])
                .arg(plan)
                .env_clear()
                .envs(offline())
                .stdin(Stdio::null())
                .stdout(printed.try_clone()?)
                .stderr(printed.try_clone()?)
                .spawn()
        };
        start().map_err(|e| io_error("starting the helper", e))
    }

    fn end(&self, child: &mut Child, tree: &Path) -> Result<()> {
        let stopped = self.stop(tree, STOP_LIMIT);
        let _ = child.kill();
        child.wait().map_err(|e| io_error("waiting for the helper", e))?;
        // It may have become the engine only after the stop.
        stopped.and_then(|_| self.stop(tree, STOP_LIMIT)).map(drop)
    }
}

/// The helper reports its own failure with one of its exit codes and a last line `opencross-helper: <code>: <detail>`.
/// Without the line, the code is the Windows program's.
fn helper_error(status: ExitStatus, output: &str) -> Option<OcError> {
    if !matches!(status.code()?, 64..=72) {
        return None;
    }
    let line = output.trim_end().lines().next_back()?;
    let (code, detail) = line.strip_prefix("opencross-helper: ")?.split_once(": ")?;
    Some(OcError::new(code.parse().ok()?, detail))
}

struct Output<'a> {
    file: &'a File,
    bytes: Vec<u8>,
}
impl<'a> Output<'a> {
    fn new(file: &'a File) -> Self {
        Self {
            file,
            bytes: Vec::new(),
        }
    }
    /// Takes what is there now.
    fn read(&mut self) -> io::Result<()> {
        let mut buffer = [0; 16 << 10];
        while self.bytes.len() < OUTPUT_LIMIT {
            match self.file.read_at(&mut buffer, self.bytes.len() as u64) {
                Ok(0) => return Ok(()),
                Ok(n) => self.bytes.extend_from_slice(&buffer[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        self.bytes.truncate(OUTPUT_LIMIT);
        // What still comes must not fill the disk.
        self.file.set_len(0)
    }
    fn finish(self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exit(code: i32) -> ExitStatus {
        ExitStatus::from_raw(code << 8)
    }

    #[test]
    fn helper_failures_are_told_from_program_codes() {
        let e = helper_error(exit(72), "noise\nopencross-helper: sandbox-failed: no: really\n").unwrap();
        assert_eq!((e.code, e.detail.as_str()), (Code::SandboxFailed, "no: really"));
        assert!(helper_error(exit(72), "").is_none());
        assert!(helper_error(exit(72), "opencross-helper: nonsense: x").is_none());
        assert!(helper_error(exit(3), "opencross-helper: internal: x").is_none());
        assert!(helper_error(ExitStatus::from_raw(9), "opencross-helper: internal: x").is_none());
    }

    #[test]
    fn output_is_limited() {
        let file = tempfile::tempfile().unwrap();
        fcntl_setfl(&file, OFlags::APPEND).unwrap();
        let mut output = Output::new(&file);
        output.read().unwrap();
        assert!(output.bytes.is_empty());
        for part in ["one\n", "two\n"] {
            (&file).write_all(part.as_bytes()).unwrap();
            output.read().unwrap();
        }
        assert_eq!(output.bytes, b"one\ntwo\n");
        for _ in 0..3 {
            (&file).write_all(&vec![b'x'; OUTPUT_LIMIT]).unwrap();
            output.read().unwrap();
            assert_eq!(file.metadata().unwrap().len(), 0);
        }
        assert_eq!(output.finish().len(), OUTPUT_LIMIT);
    }
}
