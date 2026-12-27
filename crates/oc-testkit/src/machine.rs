//! What a fake Windows program can do, whether it is a process of the fake engine or a thread of the mock one.

use crate::registry::{Answer, Request};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

/// Why a program does not go on.
#[derive(Debug)]
pub enum Halt {
    /// Its session was stopped.
    Stopped,
    /// The test asked for something that cannot be done.
    Failed(String),
}
pub type Run<T> = Result<T, Halt>;

impl From<io::Error> for Halt {
    fn from(e: io::Error) -> Self {
        Self::Failed(e.to_string())
    }
}

/// A program found on a Windows path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// `C:\…\name.exe`
    pub image: String,
    pub file: PathBuf,
}

/// Something that happened to a process that a job started, directly or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobEvent {
    Started { pid: u32, image: String },
    Ended { pid: u32, code: u32 },
}

pub trait Job {
    /// None when nothing happened in that time.
    fn next(&mut self, wait: Duration) -> Run<Option<JobEvent>>;
}

/// What a window is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Tiny,
    /// Large. The graphics chip is ready, and nothing was ever drawn.
    Empty,
    /// Large and drawn into.
    Drawn,
    /// As large as the screen, and filled without the graphics chip.
    Covering,
    /// Large, not drawn into, and able to cover the screen later.
    Windowed,
}

pub trait Machine {
    fn tree(&self) -> &Path;
    /// Current folder, on the Mac.
    fn folder(&self) -> &Path;
    /// The value of the rule `dxgi` for the program that runs, `default` when there is none or nobody reads the rules.
    fn graphics(&self) -> Run<String> {
        Ok("default".into())
    }
    /// Standard output.
    fn print(&self, text: &str) -> Run<()>;
    /// The engine's own messages.
    fn log(&self, text: &str) -> Run<()>;
    /// Shows the window; it stays until the end.
    fn window(&self, look: Look) -> Run<()>;
    /// Takes the window off the screen. For Windows a minimised one is still there.
    fn hide_window(&self, _minimised: bool) -> Run<()> {
        Ok(())
    }
    /// Of a window that was `Covering` or `Windowed`: the one or the other from now on.
    fn cover_screen(&self, _covers: bool) -> Run<()> {
        Ok(())
    }
    /// Does any program of the session have a window that Windows calls visible?
    fn has_windows(&self) -> Run<bool> {
        Ok(false)
    }
    fn sleep(&self, time: Duration) -> Run<()>;
    fn registry(&self, request: Request) -> Run<Answer>;
    /// Returns when the new process is part of the session.
    fn start(&self, program: &Program, args: &[String], folder: &Path) -> Run<()>;
    fn start_job(&self, program: &Program, args: &[String], folder: &Path) -> Run<Box<dyn Job + '_>>;
    /// A Mac program, for web links. Waits for its end.
    fn run_on_mac(&self, command: &[String]) -> Run<()>;
}
