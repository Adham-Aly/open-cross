//! Which programs of a bottle run now, and whether they are wanted.

use oc_bottles::Store;
use oc_model::*;
use std::{
    fs,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Sessions of `tree` whose first process still runs. A killed watcher leaves a file without an end, so the process itself
/// decides.
pub fn running(store: &Store, bottle: BottleId, tree: u32) -> Result<Vec<SessionFile>> {
    let mut sessions = store.sessions(bottle)?;
    sessions.retain(|s| s.tree == tree && s.ended.is_none() && oc_proc::start_time(s.main_pid) == Some(s.main_start));
    Ok(sessions)
}

/// When the app was last told to stop the bottle. It notes that in a file that stays.
pub fn last_stop(layout: &Layout, bottle: BottleId) -> Option<SystemTime> {
    fs::metadata(layout.stopping(bottle)).ok()?.modified().ok()
}

/// Is a stop meant for what the person asked for at `asked`? Not when it came before that, nor when it lies ahead: then it is
/// an old one, and the clock was set back since.
pub fn is_meant_for(stop: SystemTime, asked: u64) -> bool {
    stop <= SystemTime::now() && stop >= UNIX_EPOCH + Duration::from_micros(asked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_is_meant_for_what_was_asked_before_it() {
        let now = SystemTime::now();
        let micros = |t: SystemTime| t.duration_since(UNIX_EPOCH).unwrap().as_micros() as u64;
        let minute = Duration::from_secs(60);
        for (stop, asked, is_meant) in [
            (now - minute, now - 2 * minute, true),
            (now - 2 * minute, now - minute, false),
            (now + minute, now - minute, false),
        ] {
            assert_eq!(is_meant_for(stop, micros(asked)), is_meant);
        }
    }
}
