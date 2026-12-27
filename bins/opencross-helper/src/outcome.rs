//! How a program ended, decided from what the watcher saw.

use oc_model::Outcome;
use std::{os::unix::process::ExitStatusExt, process::ExitStatus, time::Duration};

/// A program that ends sooner than this without a window did not work.
const QUICK_END: Duration = Duration::from_secs(20);
/// A crash is about the end only when its report was complete shortly before it. Many programs outlive a crash of one of
/// their helpers, and are closed normally later.
pub const CRASH_BEFORE_END: Duration = Duration::from_secs(15);
/// A program that breaks down so soon after its first window was not of any use yet.
const BARELY_OPEN: Duration = Duration::from_secs(30);
/// What a program ends with that has caught its own fault and gives up, -1 to Windows. Other codes than 0 say nothing: many
/// programs end with some number when the person closes them.
const GAVE_UP: i32 = 255;
/// The low 8 bits of Windows' numbers for a DLL that was not found (0xc0000135, 0xc06d007e) or did not start (0xc0000142).
const NOT_LOADED: [i32; 3] = [0x35, 0x7e, 0x42];
/// A program that shows a window for so long and then ends in order has worked, however short that was.
const SHORT_USE: Duration = Duration::from_secs(5);

/// What macOS ends a process with that has broken down. Not among them is how people and macOS end programs.
const FAULTS: [i32; 7] = [
    libc::SIGILL,
    libc::SIGTRAP,
    libc::SIGABRT,
    libc::SIGFPE,
    libc::SIGBUS,
    libc::SIGSEGV,
    libc::SIGSYS,
];

#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    /// Somebody asked for the end.
    pub stopped: bool,
    /// It never became an engine process.
    pub start_failed: bool,
    pub crashed: bool,
    /// It had shown a window, and none was left when it crashed.
    pub closed_before_crash: bool,
    /// The first process was ended from outside, and the programs it left behind had to be stopped.
    pub left_behind: bool,
    pub lived: Duration,
    pub window_seen: bool,
    /// Since its first window came. None when there was none, or nobody knows when.
    pub window_for: Option<Duration>,
    /// It showed a window and never drew into it.
    pub empty: bool,
    /// Nobody has seen it draw, although it is made to use the graphics chip.
    pub no_sign: bool,
    /// How the first process ended, if that is known.
    pub status: Option<ExitStatus>,
    /// Another program of the bottle still runs: this one may have handed its work over.
    pub others_run: bool,
    pub console: bool,
}

impl Facts {
    /// The person has closed the program, and it fell over on its way out: nothing to report. A program that has only just
    /// been started may have closed its splash screen instead.
    fn crashed_while_closing(&self) -> bool {
        self.closed_before_crash && self.lived >= QUICK_END
    }

    /// It ended by a fault before anybody could use it, so another start may go better.
    pub fn died_at_start(&self) -> bool {
        self.is_start() && !self.closed_too_late() && (self.crashed || self.has_fault() || self.is_not_loaded())
    }

    /// It ended soon and in silence, not as a program that had done its work. Only a known cause makes this a failure.
    pub fn gave_up_at_start(&self) -> bool {
        self.is_start()
            && !self.window_seen
            && self.lived < QUICK_END
            && self.status.is_some_and(|s| s.code().is_some_and(|code| code != 0))
    }

    /// The person had it on the screen, and it ended in order.
    pub fn was_used(&self) -> bool {
        !self.stopped
            && !self.crashed
            && !self.empty
            && !self.no_sign
            && self.window_for.is_some_and(|time| time >= SHORT_USE)
            && self.status.is_some_and(|s| s.code() == Some(0))
    }

    /// Its exit code says that a DLL was not there or did not work.
    pub fn is_not_loaded(&self) -> bool {
        let code = self.status.and_then(|s| s.code());
        !self.window_seen && code.is_some_and(|code| NOT_LOADED.contains(&code))
    }

    /// Could this still be about the start? Nobody knows when a window came that another watcher has seen.
    fn is_start(&self) -> bool {
        let early = match self.window_for {
            Some(time) => time < BARELY_OPEN || self.empty,
            None => !self.window_seen,
        };
        early && !self.stopped && !self.start_failed && !self.others_run && !self.console
    }

    fn closed_too_late(&self) -> bool {
        self.crashed && self.crashed_while_closing()
    }

    fn has_fault(&self) -> bool {
        self.status.is_some_and(|status| match status.signal() {
            Some(signal) => FAULTS.contains(&signal),
            None => status.code() == Some(GAVE_UP),
        })
    }

    /// It vanished under the person's eyes, and the engine printed nothing about that: a .NET program catches its fault and
    /// ends, or the engine itself broke down. A console program has told the person why.
    fn vanished(&self) -> bool {
        self.has_fault() && self.window_for.is_some_and(|time| time < BARELY_OPEN) && !self.others_run && !self.console
    }
}

pub fn outcome(f: &Facts) -> Outcome {
    if f.stopped {
        Outcome::Stopped
    } else if f.start_failed {
        Outcome::NoWindow
    } else if f.crashed && !f.crashed_while_closing() {
        Outcome::Crashed
    } else if f.left_behind {
        Outcome::Stopped
    } else if f.vanished() || (f.is_not_loaded() && f.died_at_start()) {
        Outcome::Crashed
    } else if f.lived < QUICK_END && !f.window_seen && !f.others_run && !f.console {
        Outcome::NoWindow
    } else {
        Outcome::Ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule() {
        type Change = fn(&mut Facts);
        // Seconds it lived, what else is true, the outcome.
        let table: &[(u64, Change, Outcome)] = &[
            (3, |_| (), Outcome::NoWindow),
            (20, |_| (), Outcome::Ended),
            (3, |f| f.window_seen = true, Outcome::Ended),
            (3, |f| f.others_run = true, Outcome::Ended),
            (3, |f| f.console = true, Outcome::Ended),
            (3, |f| f.crashed = true, Outcome::Crashed),
            (20, |f| (f.crashed, f.window_seen) = (true, true), Outcome::Crashed),
            (
                3,
                |f| (f.crashed, f.console, f.others_run) = (true, true, true),
                Outcome::Crashed,
            ),
            (20, |f| (f.crashed, f.left_behind) = (true, true), Outcome::Crashed),
            (
                20,
                |f| (f.crashed, f.window_seen, f.closed_before_crash) = (true, true, true),
                Outcome::Ended,
            ),
            (
                3,
                |f| (f.crashed, f.window_seen, f.closed_before_crash) = (true, true, true),
                Outcome::Crashed,
            ),
            (3, |f| f.left_behind = true, Outcome::Stopped),
            (3, |f| (f.start_failed, f.others_run) = (true, true), Outcome::NoWindow),
            (3, |f| (f.start_failed, f.console) = (true, true), Outcome::NoWindow),
            (3, |f| f.stopped = true, Outcome::Stopped),
            (20, |f| (f.stopped, f.crashed) = (true, true), Outcome::Stopped),
        ];
        for (seconds, change, expected) in table {
            let mut facts = Facts {
                lived: Duration::from_secs(*seconds),
                ..Facts::default()
            };
            change(&mut facts);
            assert_eq!(outcome(&facts), *expected, "{facts:?}");
        }
    }

    #[test]
    fn what_counts_as_a_failed_start() {
        let code = |code: i32| Some(ExitStatus::from_raw(code << 8));
        let seconds = Duration::from_secs;
        // What is true, died, gave up, was used.
        type Row = (&'static str, Facts, bool, bool, bool);
        let without_window = |status| Facts {
            lived: seconds(4),
            status,
            ..Facts::default()
        };
        let with_window = |time, status| Facts {
            lived: seconds(90),
            window_seen: true,
            window_for: Some(seconds(time)),
            status,
            ..Facts::default()
        };
        let crashed = |f: Facts| Facts { crashed: true, ..f };
        let table: &[Row] = &[
            ("crash", crashed(without_window(code(5))), true, true, false),
            (
                "late crash without a window",
                Facts {
                    lived: seconds(300),
                    ..crashed(without_window(code(5)))
                },
                true,
                false,
                false,
            ),
            ("missing DLL", without_window(code(0x35)), true, true, false),
            (
                "fault signal",
                without_window(Some(ExitStatus::from_raw(libc::SIGBUS))),
                true,
                false,
                false,
            ),
            ("done", without_window(code(0)), false, false, false),
            ("error of its own", without_window(code(1)), false, true, false),
            (
                "crash after the window",
                crashed(with_window(3, code(5))),
                true,
                false,
                false,
            ),
            (
                "crash while it was used",
                crashed(with_window(31, code(5))),
                false,
                false,
                false,
            ),
            (
                "missing DLL with a window is its own number",
                with_window(3, code(0x35)),
                false,
                false,
                false,
            ),
            (
                "gave up after its window",
                with_window(3, code(255)),
                true,
                false,
                false,
            ),
            ("closed at once", with_window(2, code(0)), false, false, false),
            ("closed", with_window(6, code(0)), false, false, true),
            ("closed with a number", with_window(6, code(1)), false, false, false),
            (
                "stopped",
                Facts {
                    stopped: true,
                    ..crashed(without_window(code(5)))
                },
                false,
                false,
                false,
            ),
            (
                "handed over",
                Facts {
                    others_run: true,
                    ..without_window(code(0x35))
                },
                false,
                false,
                false,
            ),
            (
                "console",
                Facts {
                    console: true,
                    ..crashed(without_window(code(5)))
                },
                false,
                false,
                false,
            ),
            (
                "another watcher saw the window",
                Facts {
                    window_for: None,
                    ..crashed(with_window(0, code(5)))
                },
                false,
                false,
                false,
            ),
        ];
        for (name, f, died, gave_up, used) in table {
            let found = (f.died_at_start(), f.gave_up_at_start(), f.was_used());
            assert_eq!(found, (*died, *gave_up, *used), "{name}");
        }
    }

    #[test]
    fn a_program_that_vanishes_soon_after_its_window() {
        let ended = |code: i32| ExitStatus::from_raw(code << 8);
        let facts = Facts {
            lived: Duration::from_secs(40),
            window_seen: true,
            window_for: Some(Duration::from_secs(5)),
            status: Some(ended(255)),
            ..Facts::default()
        };
        type Change = fn(&mut Facts);
        let table: &[(Change, Outcome)] = &[
            (|_| (), Outcome::Crashed),
            (
                |f| f.status = Some(ExitStatus::from_raw(libc::SIGSEGV)),
                Outcome::Crashed,
            ),
            // A force quit, and other numbers.
            (|f| f.status = Some(ExitStatus::from_raw(libc::SIGKILL)), Outcome::Ended),
            (|f| f.status = Some(ExitStatus::from_raw(1 << 8)), Outcome::Ended),
            (|f| f.status = Some(ExitStatus::from_raw(0)), Outcome::Ended),
            (|f| f.status = None, Outcome::Ended),
            (|f| f.window_for = Some(BARELY_OPEN), Outcome::Ended),
            (|f| f.window_for = None, Outcome::Ended),
            (|f| f.others_run = true, Outcome::Ended),
            (|f| f.console = true, Outcome::Ended),
            (|f| f.stopped = true, Outcome::Stopped),
            (|f| f.left_behind = true, Outcome::Stopped),
        ];
        for (change, expected) in table {
            let mut facts = facts;
            change(&mut facts);
            assert_eq!(outcome(&facts), *expected, "{facts:?}");
        }
    }
}
