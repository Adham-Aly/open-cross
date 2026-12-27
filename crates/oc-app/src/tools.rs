//! Windows' own tools and commands, run in a program's bottle.

use crate::{
    App, Core,
    app::spawn,
    failure::refused,
    sync::Watched,
    views::{WindowsTool, path_text},
};
use oc_bottles::Shared;
use oc_engine::output::is_from_engine;
use oc_model::*;
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

const OUTPUT_LIMIT: usize = 1 << 20;
/// A tool that has not failed after this time has started.
const FAILS_WITHIN: Duration = Duration::from_secs(2);

/// Commands and tools that run now.
#[derive(Default)]
pub(crate) struct Commands(Watched<Vec<Arc<Running>>>);
struct Running {
    bottle: BottleId,
    cancel: CancelToken,
    /// The person waits for the end of this one. A tool with a window stays when the app ends, like any program.
    waited_for: bool,
}

impl App {
    /// Returns once the tool has started.
    pub fn run_tool(&self, program: &str, tool: WindowsTool) -> Result<()> {
        let command: &[&str] = match tool {
            WindowsTool::Settings => &[r"C:\windows\system32\winecfg.exe"],
            WindowsTool::TaskManager => &[r"C:\windows\system32\taskmgr.exe"],
            WindowsTool::Controllers => &[r"C:\windows\system32\control.exe", "joy.cpl"],
            WindowsTool::Registry => &[r"C:\windows\regedit.exe"],
            WindowsTool::Restart => &[r"C:\windows\system32\wineboot.exe", "-r"],
        };
        self.core.with(program, |b, _| {
            if tool == WindowsTool::Restart {
                self.core.stop(b)?;
            }
            self.core
                .start_command(b.id, command.iter().map(ToString::to_string).collect())
        })
    }

    /// Runs a command to its end and returns the first megabyte of what it printed.
    pub fn run_command(&self, program: &str, command: &str) -> Result<String> {
        let command = oc_install::split(command);
        if command.is_empty() {
            return Err(refused("Type a command, for example cmd /c dir."));
        }
        let core = &self.core;
        let RunOutput { exit, output } =
            core.with(program, |b, _| core.run_in(core.hold(b.id)?, b.id, &command, true))?;
        // Before the cut, or the engine's own lines could be all that is left.
        let of_program = output.split_inclusive('\n').filter(|line| !is_from_engine(line));
        let mut output: String = of_program.collect();
        output.truncate(output.floor_char_boundary(OUTPUT_LIMIT));
        if exit != 0 {
            // Often nothing else tells that it failed.
            if !output.is_empty() && !output.ends_with('\n') {
                output.push('\n');
            }
            output += &format!("Ended with code {exit}.\n");
        }
        Ok(output)
    }

    /// The Mac folder that is drive C:.
    pub fn c_drive(&self, program: &str) -> Result<String> {
        self.core.with(program, |b, _| {
            let folder = self.core.to_mac(b, r"C:\").filter(|folder| folder.is_dir());
            folder
                .map(|f| path_text(&f))
                .ok_or_else(|| OcError::new(Code::NotFound, "the tree has no drive C:"))
        })
    }
}

impl Core {
    /// Runs a Windows command in the live tree, which nobody changes as long as it is `held`.
    fn run_in(&self, held: Shared, bottle: BottleId, command: &[String], waited_for: bool) -> Result<RunOutput> {
        // Read with the lock: it may have changed until then.
        let b = self.store.load(bottle)?;
        let p = self.place();
        let plan = p.engine.plan_command(&b, b.live_tree, command, &[])?;
        let listed = self.commands.list(bottle, waited_for);
        if self.is_closing() {
            return Err(OcError::new(Code::Cancelled, "the app ends"));
        }
        let done = p.engine.run_until(&plan, None, &listed.running.cancel);
        drop(held);
        done
    }

    /// The same without waiting for the end.
    pub fn start_command(self: &Arc<Self>, bottle: BottleId, command: Vec<String>) -> Result<()> {
        let (tell, told) = mpsc::channel();
        let (core, held) = (self.clone(), self.hold(bottle)?);
        spawn("command", move || {
            let done = core.run_in(held, bottle, &command, false).map(drop);
            if let Err(e) = &done {
                tracing::warn!("{command:?}: {e}");
            }
            // Nobody listens any more when it has run for a while.
            let _ = tell.send(done);
        })?;
        told.recv_timeout(FAILS_WITHIN).unwrap_or(Ok(()))
    }

    /// Ends the commands somebody waits for, and with them their bottle, unless a program is open in it.
    pub fn end_commands(&self, until: Instant) {
        let running = self.commands.0.lock().clone();
        for r in running.iter().filter(|r| r.waited_for) {
            if self.is_open(r.bottle).is_ok_and(|open| !open) {
                r.cancel.cancel();
            }
        }
        let ends = |r: &Arc<Running>| r.cancel.check().is_err();
        drop(self.commands.0.wait_while_until(until, |r| r.iter().any(ends)));
    }
}

impl Commands {
    /// Does one of ours run in this bottle?
    pub fn any_in(&self, bottle: BottleId) -> bool {
        self.0.lock().iter().any(|r| r.bottle == bottle)
    }
    fn list(&self, bottle: BottleId, waited_for: bool) -> Listed<'_> {
        let running = Arc::new(Running {
            bottle,
            cancel: CancelToken::default(),
            waited_for,
        });
        self.0.change(|list| list.push(running.clone()));
        Listed {
            commands: self,
            running,
        }
    }
}

/// Leaves the list when dropped.
struct Listed<'a> {
    commands: &'a Commands,
    running: Arc<Running>,
}
impl Drop for Listed<'_> {
    fn drop(&mut self) {
        self.commands
            .0
            .change(|list| list.retain(|r| !Arc::ptr_eq(r, &self.running)));
    }
}
