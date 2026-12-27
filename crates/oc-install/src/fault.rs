//! Places where a test lets the app die or the disk fill up. Outside tests they do nothing.

#[cfg(not(test))]
use oc_model::Result;

/// Stands before every change on the disk.
#[cfg(not(test))]
#[inline(always)]
pub(crate) fn point() -> Result<()> {
    Ok(())
}

#[cfg(test)]
pub(crate) use testing::point;

#[cfg(test)]
pub(crate) mod testing {
    use oc_model::{Code, OcError, Result};
    use std::cell::Cell;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Fault {
        /// The process is gone: no clean-up of ours runs any more.
        Kill,
        /// The disk is full from here on, for this one change.
        DiskFull,
    }

    /// What a simulated kill unwinds with.
    pub(crate) struct Killed;

    thread_local! {
        static PLAN: Cell<Option<(u32, Fault)>> = const { Cell::new(None) };
        static PASSED: Cell<u32> = const { Cell::new(0) };
    }

    /// The `nth` point from now on, counted from 1, fails on this thread. None: never. Also starts counting anew.
    pub(crate) fn plan(fault: Option<(u32, Fault)>) {
        PLAN.set(fault);
        PASSED.set(0);
    }

    pub(crate) fn passed() -> u32 {
        PASSED.get()
    }

    pub(crate) fn point() -> Result<()> {
        PASSED.set(PASSED.get() + 1);
        match PLAN.get() {
            Some((nth, Fault::Kill)) if nth == PASSED.get() => std::panic::resume_unwind(Box::new(Killed)),
            Some((nth, Fault::DiskFull)) if nth == PASSED.get() => {
                Err(OcError::new(Code::DiskFull, "simulated: no space left"))
            }
            _ => Ok(()),
        }
    }
}
