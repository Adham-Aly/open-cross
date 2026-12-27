//! The guard of a watcher: starts another one when it was killed. Without a watcher a log would grow without end, links
//! would lead nowhere, and nobody would write down how the program ended.

use crate::{support, watch};
use oc_model::*;
use std::{
    env,
    fs::File,
    os::unix::process::ExitStatusExt,
    process::Command,
    time::{Duration, Instant},
};

/// What a watcher ends with after a fault of its own.
pub const BROKEN: i32 = 101;
/// A new watcher that ends sooner fails for a reason of its own, and so would the next.
const SHORT: Duration = Duration::from_secs(1);

/// Stays until the watcher ends in the usual way. `args` are those of this process, which the watcher gets as they came.
pub fn guard(args: &watch::Args) -> Result<()> {
    let failed = |e| OcError::new(Code::Internal, "cannot start the watcher").caused_by(e);
    // SAFETY: no handler. A request to end is meant for the watcher, and this process ends with it.
    unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) };
    let own = support::own_program()?;
    let mut again = false;
    loop {
        let begun = Instant::now();
        let mut watcher = Command::new(&own)
            .arg("watch")
            .args(env::args_os().skip(2))
            .args(again.then_some("--again"))
            .spawn()
            .map_err(failed)?;
        if !again {
            // The first watcher keeps it. The launch waits for a word there, and has to learn of its end.
            File::open("/dev/null")
                .and_then(|nothing| Ok(rustix::stdio::dup2_stdout(nothing)?))
                .map_err(failed)?;
        }
        let status = watcher.wait().map_err(failed)?;
        if status.signal().is_none() && status.code() != Some(BROKEN) {
            return Ok(());
        }
        tracing::error!("the watcher of {} was ended: {status}", args.main);
        if again && begun.elapsed() < SHORT {
            return Err(OcError::new(Code::Internal, "the watcher does not stay"));
        }
        again = true;
    }
}
