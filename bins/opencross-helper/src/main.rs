//! Starts Windows programs in their sandbox, watches them, and passes on the web links they want to open.
//!
//! `launch` and `run` become the engine through `exec`.

mod cover;
mod engine_process;
mod face;
mod guard;
mod health;
mod icon;
mod in_session;
mod launch;
mod links;
mod mac;
mod outcome;
mod output;
mod recovery;
mod sessions;
mod sight;
mod steam;
mod support;
mod watch;

use clap::{Parser, Subcommand};
use oc_model::*;
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: u8 = 64;

#[derive(Parser)]
#[command(name = "opencross-helper", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Open a program of a bottle, or bring it forward.
    Launch(launch::Args),
    /// Become the engine process a plan describes.
    Run {
        /// A `LaunchPlan` as JSON, inside the support folder's `work`.
        #[arg(long)]
        plan: PathBuf,
    },
    /// Start `watch` with the same arguments, and once more whenever it is killed.
    Guard(watch::Args),
    /// Follow a program that `launch` is about to start.
    Watch {
        #[command(flatten)]
        args: watch::Args,
        /// In place of a watcher that was killed.
        #[arg(long)]
        again: bool,
    },
    /// Ask for a web page, from inside the sandbox.
    OpenUrl { address: String },
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            // Printing fails only when nobody listens.
            let _ = e.print();
            return ExitCode::from(if e.use_stderr() { USAGE } else { 0 });
        }
    };
    let result = match cli.command {
        Command::Launch(args) => in_support(|support| launch::launch(support, &args)),
        Command::Run { plan } => support::folder()
            .and_then(|support| engine_process::read_plan(&support, &plan))
            .and_then(|plan| Err(engine_process::become_engine(&plan))),
        Command::Guard(args) => in_support(|_| {
            guard::guard(&args).inspect_err(|e| tracing::error!("cannot guard {}: {}", args.main, support::describe(e)))
        }),
        Command::Watch { args, again } => in_support(|support| {
            let main = args.main;
            watch::watch(support, args, again)
                .inspect_err(|e| tracing::error!("cannot watch {main}: {}: {}", e.code, support::describe(e)))
        }),
        Command::OpenUrl { address } => return open_url(&address),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}", engine_process::failure_line(&e));
            ExitCode::from(support::exit_code(e.code))
        }
    }
}

fn in_support(work: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let support = support::folder()?;
    support::start_log(&support);
    work(&support)
}

/// Its output is part of the program's log, so its failure must not read like that of the program itself.
fn open_url(address: &str) -> ExitCode {
    let result = std::env::var_os("OPENCROSS_REQUESTS")
        .ok_or_else(|| OcError::new(Code::NotFound, "OPENCROSS_REQUESTS is not set"))
        .and_then(|folder| links::request(Path::new(&folder), address));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("web link not opened: {}", support::describe(&e));
            ExitCode::from(support::exit_code(e.code))
        }
    }
}
