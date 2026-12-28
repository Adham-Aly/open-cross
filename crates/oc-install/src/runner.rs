//! Running one Windows command in the new tree through `oc-runner.exe`, and watching it.

use crate::{
    command::{self, INSTALLER_LOG},
    context::Context,
    fault,
    folders::{self, OWN_FOLDER, is_program_place},
    joblog::JobLog,
    naming,
    quiet::Quiet,
    report::Tail,
};
use oc_bottles::{if_there, safe_fs};
use oc_engine::paths::to_mac;
use oc_model::*;
use std::{
    fmt,
    io::Write,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

const RUNNER: &str = "oc-runner.exe";
const JOB: &str = "job.txt";
const REPORT: &str = "report.jsonl";

const POLL: Duration = Duration::from_millis(100);

pub(crate) struct Command<'a> {
    /// Its shared folders include the install source.
    pub bottle: &'a BottleFile,
    pub tree: u32,
    pub line: String,
    /// Where it starts, a Windows path.
    pub folder: String,
    pub silent: bool,
    /// Tell it that Windows is made for x64 processors.
    pub as_x64: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Ended {
    /// None when nobody knows: the runner was stopped.
    pub exit: Option<u32>,
    /// Installed programs that the installer started and left running. They have been stopped.
    pub launched: Vec<String>,
}

/// For the job log, which people see too.
impl fmt::Display for Ended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.exit {
            Some(code) => write!(f, "exit code {}", command::code_in_words(code))?,
            None => write!(f, "no exit code")?,
        }
        match self.launched.as_slice() {
            [] => Ok(()),
            programs => write!(f, ", it had started {}", programs.join(", ")),
        }
    }
}

/// Why the watching ends before the engine does.
enum Stop {
    Cancelled,
    /// All the work is done. By itself the engine would wait some seconds for more.
    Done,
    Launched,
}

/// Runs the command to its end. No process of the tree is left when this returns, unless the error is `did-not-stop`.
/// `installer-failed` when it could not be started.
/// Cancelling ends it with `cancelled`.
pub(crate) fn run(cx: &Context<'_>, command: &Command<'_>, log: &mut JobLog) -> Result<Ended> {
    let tree = cx.layout.tree(command.bottle.id, command.tree);
    let report = prepare(cx, &tree, command)?;
    let mut program = vec![format!("{OWN_FOLDER}\\{RUNNER}"), format!("{OWN_FOLDER}\\{JOB}")];
    program.extend(command.as_x64.then(|| "--as-x64".to_owned()));
    let plan = cx.engine.plan_command(command.bottle, command.tree, &program, &[])?;
    log.line(format_args!("> {}", command.line));
    tracing::info!(bottle = %command.bottle.id, tree = command.tree, line = %command.line, "running");

    let is_installed = |image: &str| {
        is_program_place(image)
            && !naming::is_setup_program(naming::file_of(image))
            && to_mac(command.bottle, &cx.layout, command.tree, image).is_some_and(|f| safe_fs::exists(&f))
    };
    let mut tail = Tail::new(report, command.silent);
    let Watched { output, why, stopped } = watch(cx, &tree, &plan, command.silent, &mut tail, &is_installed);
    // It may have said more before it ended by itself. After a stop that no longer counts.
    if why.is_none() {
        tail.follow(&is_installed);
    }
    // Again: the command may have reached the engine only after the first stop.
    let again = stop(cx, &tree, why.as_ref(), &tail);
    let stopped = match why {
        Some(Stop::Cancelled) => again,
        _ => stopped.and(again),
    };

    if let Ok(output) = &output {
        log.section("output", &output.output);
    }
    log_installer(&tree, log);
    stopped?;
    let mut ended = Ended {
        exit: tail.facts.exit,
        launched: Vec::new(),
    };
    match why {
        Some(Stop::Cancelled) => {
            log.line("cancelled");
            return Err(OcError::new(Code::Cancelled, "cancelled while running"));
        }
        Some(Stop::Launched) => ended.launched = tail.facts.launched,
        Some(Stop::Done) => {}
        None => {
            let output = output?;
            if let Some(error) = tail.facts.not_started {
                log.line(format_args!("Windows error {error}: it could not be started"));
                return Err(command::installer_failed(Some(error)));
            }
            // Something else ended the session. What the installer had started may not have been done.
            if !tail.facts.ended {
                log.line(format_args!("the runner ended early, with {}", output.exit));
                ended.exit = None;
            }
        }
    }
    log.line(format_args!("ended: {ended}"));
    Ok(ended)
}

/// What a cancelled installer wrote is of no use to anybody.
fn stop(cx: &Context<'_>, tree: &Path, why: Option<&Stop>, tail: &Tail) -> Result<()> {
    match why {
        Some(Stop::Cancelled) => cx.stop(tree),
        _ => cx.stop_saved(tree, tail.facts.mark.as_deref()),
    }
}

/// Puts the runner and its job into the tree. Returns where the report will be.
fn prepare(cx: &Context<'_>, tree: &Path, command: &Command<'_>) -> Result<PathBuf> {
    let runner = cx.layout.runner();
    if !runner.is_file() {
        return Err(OcError::new(
            Code::HelperMissing,
            format!("{} is missing", runner.display()),
        ));
    }
    let job = format!("{}\n{}\n{OWN_FOLDER}\\{REPORT}\n", command.folder, command.line);
    if job.matches('\n').count() != 3 || job.contains(['\r', '\0']) {
        return Err(
            OcError::new(Code::BadData, format!("a name does not fit in a job: {job:?}")).with("file", "The installer"),
        );
    }
    fault::point()?;
    let folder = folders::own_folder(tree);
    safe_fs::create_dir_all(&folder)?;
    for old in [RUNNER, JOB, REPORT, naming::file_of(INSTALLER_LOG)] {
        safe_fs::remove_tree(&folder.join(old))?;
    }
    safe_fs::copy_in(&runner, &folder.join(RUNNER))?;
    let path = folder.join(JOB);
    safe_fs::create(&path)?
        .write_all(job.as_bytes())
        .map_err(|e| crate::context::io_error("write", &path, e))?;
    Ok(folder.join(REPORT))
}

/// Removes everything from our folder of the tree except the engine's home.
pub(crate) fn clean(tree: &Path) -> Result<()> {
    let folder = folders::own_folder(tree);
    let entries = if_there(safe_fs::list(&folder))?.unwrap_or_default();
    for (name, _) in entries.iter().filter(|(name, _)| name != "home") {
        safe_fs::remove_tree(&folder.join(name))?;
    }
    Ok(())
}

/// Ends the command when the watching ends in any way, so that the other thread can end too.
struct EndsWithUs(CancelToken);
impl Drop for EndsWithUs {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

struct Watched {
    output: Result<RunOutput>,
    /// None: the engine has ended by itself.
    why: Option<Stop>,
    /// How the first stop went, if there was one.
    stopped: Result<()>,
}

fn watch(
    cx: &Context<'_>,
    tree: &Path,
    plan: &LaunchPlan,
    silent: bool,
    tail: &mut Tail,
    is_installed: &dyn Fn(&str) -> bool,
) -> Watched {
    let token = CancelToken::default();
    let mut quiet = Quiet::new(cx.host.now());
    thread::scope(|scope| {
        let end = EndsWithUs(token.clone());
        let engine = cx.engine;
        let running = scope.spawn(|| engine.run_until(plan, None, &token));
        let mut why = None;
        while why.is_none() && !running.is_finished() {
            tail.follow(is_installed);
            if cx.cancel.check().is_err() {
                why = Some(Stop::Cancelled);
            } else if tail.facts.ended {
                why = Some(Stop::Done);
            } else if !tail.facts.launched.is_empty() {
                why = Some(Stop::Launched);
            } else {
                if silent && quiet.is_due(cx.host.now()) {
                    look(cx, tree, &mut quiet);
                }
                cx.host.sleep(POLL);
            }
        }
        // The session first, in the way that keeps its registry. When the installer had done its work, that ends the command
        // as well, and what it printed is kept. Otherwise the command may not have reached the engine yet.
        let stopped = if why.is_some() {
            stop(cx, tree, why.as_ref(), tail)
        } else {
            Ok(())
        };
        if stopped.is_err() || !matches!(why, Some(Stop::Done | Stop::Launched)) {
            end.0.cancel();
        }
        match running.join() {
            Ok(output) => Watched { output, why, stopped },
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

fn look(cx: &Context<'_>, tree: &Path, quiet: &mut Quiet) {
    let processes = match cx.engine.session(tree) {
        Ok(session) => session.map(|s| s.processes).unwrap_or_default(),
        Err(e) => {
            tracing::warn!("cannot look at the installer's processes: {e}");
            return;
        }
    };
    if let Some(minutes) = quiet.look(cx.host.now(), &processes, |pids| cx.host.usage(pids)) {
        cx.sink.quiet(minutes);
    }
}

/// Keeps the end of what the installer wrote about itself, because the tree is deleted when an install fails.
fn log_installer(tree: &Path, log: &mut JobLog) {
    const LARGEST: u64 = 32 << 20;
    const KEPT: usize = 200;
    let path = folders::own_folder(tree).join(naming::file_of(INSTALLER_LOG));
    let Ok(bytes) = safe_fs::read(&path, LARGEST) else {
        return;
    };
    let text = match bytes.strip_prefix(&[0xff, 0xfe]) {
        Some(wide) => {
            let units: Vec<u16> = wide
                .as_chunks()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            String::from_utf16_lossy(&units)
        }
        None => String::from_utf8_lossy(&bytes)
            .trim_start_matches('\u{feff}')
            .to_owned(),
    };
    let lines: Vec<&str> = text.lines().collect();
    log.section(
        "the installer's log",
        &lines[lines.len().saturating_sub(KEPT)..].join("\n"),
    );
}

/// `wineboot -r`: what an installer asked to be done at the next start of Windows. That it fails is only logged, but what
/// it writes to the registry may not be lost.
pub(crate) fn restart(cx: &Context<'_>, bottle: &BottleFile, tree: u32, log: &mut JobLog) -> Result<()> {
    const LIMIT: Duration = Duration::from_secs(300);
    log.line("> restart");
    let folder = cx.layout.tree(bottle.id, tree);
    let command = ["wineboot", "-r"].map(String::from);
    let done = cx
        .engine
        .plan_command(bottle, tree, &command, &[])
        .and_then(|plan| cx.engine.run_until(&plan, Some(LIMIT), cx.cancel));
    match done {
        Ok(output) => log.section("output", &output.output),
        Err(e) => {
            tracing::warn!("the restart failed: {e}");
            log.line(e);
        }
    }
    cx.stop_saved(&folder, None)
}
