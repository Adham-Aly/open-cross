//! `ocx`: everything OpenCross does, from the command line, for developers and tests.
//!
//! Prints one JSON value. Ends with 0 and the result, or with 1 and `{"code": …, "detail": …}`. Works only in the folder
//! `OPENCROSS_HOME` names, never with the programs of a real user.

mod commands;
mod waiting;

use clap::{Parser, Subcommand, ValueEnum};
use std::{path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(
    name = "ocx",
    version,
    about = "OpenCross for developers. P is a program's ID or name"
)]
struct Cli {
    /// The folder with opencross-helper, opencross-launcher and oc-runner.exe. Default: the one ocx is in.
    #[arg(long, global = true)]
    bin_dir: Option<PathBuf>,
    /// Programs open behind the app that is in front, and do not take the keyboard from it.
    #[arg(long, global = true)]
    background: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Gets the engine ready.
    Setup {
        /// The engine's archive, or a folder with it. Default: `.engine/downloads` of the workspace, if it is there.
        #[arg(long)]
        engine_file: Option<PathBuf>,
    },
    /// Looks at a file without running it.
    Inspect {
        file: PathBuf,
        /// A file or folder for a program that lacks some. Can be given several times.
        #[arg(long)]
        with: Vec<PathBuf>,
    },
    /// Installs or takes over files, and waits for the end. Interrupting it cancels.
    Install {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Into this one instead of a new one.
        #[arg(long)]
        bottle: Option<String>,
        /// Shows the installer's windows.
        #[arg(long)]
        show: bool,
        /// Which program to take when the job asks: its name, its path, or `suggested`. Without this, `params.rows` of the error
        /// are what it asks about.
        #[arg(long)]
        choose: Option<String>,
        /// A file or folder for a program that lacks some. Can be given several times.
        #[arg(long)]
        with: Vec<PathBuf>,
        /// Always so: the work ends with ocx.
        #[arg(long)]
        wait: bool,
    },
    /// Adds Steam, and waits for the end.
    AddSteam {
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Brings up Steam.
    OpenSteam {
        /// The app ID of a game, for the page where Steam installs it.
        #[arg(long)]
        install: Option<u32>,
    },
    /// The library.
    List,
    /// Opens a program and waits until it shows a window, or for some seconds. While the app tries to repair it, for the end of that.
    Open {
        program: String,
        #[arg(long)]
        file: Option<PathBuf>,
        /// Opens a copy that the program can see.
        #[arg(long, requires = "file")]
        copy: bool,
    },
    Stop {
        program: String,
    },
    /// Waits for the newest session of a program.
    Wait {
        program: String,
        #[arg(long, value_enum)]
        until: Until,
        /// Seconds.
        #[arg(long, default_value_t = 55)]
        limit: u64,
    },
    /// Gives a program files, a newer build or an installer, as a drop on its card does, and waits for the end.
    Add {
        program: String,
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// The answer when it is not clear what they are.
        #[arg(long = "as", value_enum)]
        sort: Option<Sort>,
        /// The password of a locked archive.
        #[arg(long)]
        password: Option<String>,
    },
    /// What was added to a program and can be removed again.
    Additions {
        program: String,
        #[arg(long, num_args = 1.., value_name = "ID")]
        remove: Vec<String>,
    },
    /// What the library says about a program that did not start, with everything that the person can do. null: nothing.
    Problem {
        program: String,
    },
    /// Libraries that a program asks for and nobody has.
    Needs {
        program: String,
    },
    /// The files that could start a program, or a change of that.
    Main {
        program: String,
        /// Its file name, or its path.
        #[arg(long)]
        set: Option<String>,
    },
    /// Set-up files that came with a program. With files: runs them, and opens the program.
    SetupFiles {
        program: String,
        #[arg(long, num_args = 1.., value_name = "FILE")]
        run: Vec<String>,
    },
    /// Hides the problem of a program.
    Acknowledge {
        program: String,
    },
    Duplicate {
        program: String,
    },
    /// Tries once more to bring a program to the newest engine, after that has failed.
    MoveEngine {
        program: String,
    },
    /// Undoes the last install.
    Undo {
        program: String,
    },
    /// Deletes a program with everything that was made with it, for good.
    Remove {
        program: String,
    },
    /// What `remove` would be about.
    BeforeRemove {
        program: String,
    },
    /// Copies what was made with a program into a new folder in this one.
    SaveCopy {
        program: String,
        folder: PathBuf,
    },
    /// Says what a folder that `save-copy` has made is of.
    SavesCopy {
        folder: PathBuf,
    },
    BringSavesBack {
        program: String,
        folder: PathBuf,
    },
    /// Makes one of a program's earlier saves the present ones. `list` names them.
    BringEarlierSavesBack {
        program: String,
        id: String,
    },
    /// Where a program is, and where it has saved something.
    Places {
        program: String,
    },
    /// Shows the next step of Try a Fix, or applies one.
    Fix {
        program: String,
        #[arg(long)]
        apply: Option<String>,
        #[arg(long, conflicts_with = "apply")]
        undo: bool,
    },
    /// Changes settings: the names `list` shows, `name`, `shown`, and `env=NAME=value`, where no value removes it.
    Set {
        program: String,
        #[arg(required = true, value_name = "KEY=VALUE")]
        changes: Vec<String>,
    },
    /// Folders of the Mac that the program can see.
    Folder {
        program: String,
        #[command(subcommand)]
        change: FolderChange,
    },
    /// Starts one of Windows' own tools.
    Tool {
        program: String,
        #[arg(value_enum)]
        tool: Tool,
    },
    /// Runs a Windows command and prints its output.
    Run {
        program: String,
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// The newest log of a program: its path and its last lines.
    Log {
        program: String,
    },
    Report {
        program: String,
    },
    /// The folder that is drive C:.
    CDrive {
        program: String,
    },
    Storage,
    SteamDir {
        folder: PathBuf,
    },
    DeleteDownloads,
    /// Removes everything but the person's files, or shows what that would be.
    RemoveEverything {
        /// Documents, saved games and Steam's games as well.
        #[arg(long)]
        files: bool,
        #[arg(long, conflicts_with = "files")]
        show: bool,
    },
    ExportEngine {
        folder: PathBuf,
    },
    /// What is there: folders, the engine's state, open sessions, processes, unfinished jobs.
    Doctor,
}

#[derive(Subcommand)]
enum FolderChange {
    Add {
        folder: PathBuf,
        #[arg(long)]
        write: bool,
    },
    Remove {
        letter: String,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Sort {
    /// Files, or another build of the program.
    Files,
    Build,
    /// A program of its own.
    Program,
}

#[derive(Clone, Copy, ValueEnum)]
enum Until {
    Running,
    Window,
    Ended,
}

#[derive(Clone, Copy, ValueEnum)]
enum Tool {
    Settings,
    Tasks,
    Controllers,
    Registry,
    Restart,
}

fn main() -> ExitCode {
    // Wrong usage ends with 2, before anything is touched.
    let cli = Cli::parse();
    let (answer, code) = match commands::run(cli) {
        Ok(answer) => (answer, 0),
        Err(e) => (e.0, 1),
    };
    println!("{answer:#}");
    ExitCode::from(code)
}
