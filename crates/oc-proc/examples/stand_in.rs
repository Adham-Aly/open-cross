//! Stands in for a program of the engine in this crate's tests: takes any arguments, says `ready` and ends when its standard
//! input is closed, so nothing stays behind when a test fails.
//!
//! `--as <argument>...` makes it execute itself once more with exactly these arguments, the first in the place of its own
//! name, which is what the engine does. `--relay <file> <times>` starts itself again and ends at once, as long as the file
//! exists and at most so many times. The variable `STAND_IN_LOCK` names a file whose first byte it locks.

use std::{env, fs::File, io::Read, os::unix::process::CommandExt, path::Path, process::Command};

fn main() -> std::io::Result<()> {
    let own = env::current_exe()?;
    let mut arguments = env::args().skip(1);
    match arguments.next().as_deref() {
        Some("--as") => {
            let name = arguments.next().unwrap_or_default();
            return Err(Command::new(own).arg0(name).args(arguments).exec());
        }
        Some("--relay") => {
            let file = arguments.next().unwrap_or_default();
            let left: u32 = arguments.next().and_then(|n| n.parse().ok()).unwrap_or_default();
            if left > 0 && Path::new(&file).exists() {
                Command::new(own)
                    .args(["--relay", &file, &(left - 1).to_string()])
                    .spawn()?;
            }
            return Ok(());
        }
        _ => {}
    }
    let mut locked = None;
    if let Some(path) = env::var_os("STAND_IN_LOCK") {
        let file = File::options().read(true).write(true).open(path)?;
        rustix::fs::fcntl_lock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive)?;
        locked = Some(file);
    }
    println!("ready");
    std::io::stdin().read_to_end(&mut Vec::new())?;
    drop(locked);
    Ok(())
}
