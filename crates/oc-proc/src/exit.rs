use crate::sys;
use oc_model::*;
use rustix::{
    event::kqueue::{Event, EventFilter, EventFlags, ProcessEvents, kevent, kqueue},
    io::Errno,
    process::Pid,
};
use std::{
    cell::Cell,
    io,
    os::{fd::OwnedFd, unix::process::ExitStatusExt},
    process::ExitStatus,
    ptr,
    time::{Duration, Instant},
};

/// Sends a signal to this process. When it has ended, nothing happens, even if its ID is in use again.
///
/// Between the look at the start time and the signal, the process would have to end and macOS to go through all 99,999 IDs for
/// another one to be hit. The kernel's own call without this gap is not public and would end all stopping if it changed.
pub fn kill(p: &EngineProcess, signal: i32) -> Result<()> {
    // To the system, 0 and below mean groups of processes.
    if p.pid <= 0 {
        return Ok(());
    }
    let send = || {
        if sys::start_time(p.pid)? == Some(p.start) {
            sys::signal(p.pid, signal)?;
        }
        Ok(())
    };
    send().map_err(|e: io::Error| {
        let what = format!("cannot send signal {signal} to process {}", p.pid);
        OcError::new(Code::Internal, what).caused_by(e)
    })
}

/// Notices the end of one process, which need not be a child of this one.
pub struct End {
    queue: OwnedFd,
    /// Once it has ended: how, or None when it had ended before anybody watched.
    seen: Cell<Option<Option<ExitStatus>>>,
}

impl End {
    /// Of the process with this ID and start time. It may go on as another program.
    pub fn of(pid: i32, start: u64) -> Result<Self> {
        let failed = |e: io::Error| OcError::new(Code::Internal, format!("cannot watch process {pid}")).caused_by(e);
        let queue = kqueue().map_err(|e| failed(e.into()))?;
        let gone = |queue| Self {
            queue,
            seen: Cell::new(Some(None)),
        };
        let Some(id) = (pid > 0).then(|| Pid::from_raw(pid)).flatten() else {
            return Ok(gone(queue));
        };
        let filter = EventFilter::Proc {
            pid: id,
            // The second one is macOS's own: how it ended comes along, for every process this one could end.
            flags: ProcessEvents::EXIT | ProcessEvents::from_bits_retain(libc::NOTE_EXITSTATUS),
        };
        let register = [Event::new(
            filter,
            EventFlags::ADD | EventFlags::ONESHOT,
            ptr::null_mut(),
        )];
        // SAFETY: a process filter refers to no file descriptor, and the queue is not shared.
        match unsafe { kevent(&queue, &register, &mut [] as &mut [Event], None) } {
            Err(Errno::SRCH) => return Ok(gone(queue)),
            other => other.map_err(|e| failed(e.into()))?,
        };
        // Only now: a process that ends after this look is reported by the queue.
        if sys::start_time(pid).map_err(failed)? != Some(start) {
            return Ok(gone(queue));
        }
        Ok(Self {
            queue,
            seen: Cell::new(None),
        })
    }

    /// Waits for the end. False when the process still runs after `limit`.
    pub fn wait(&self, limit: Duration) -> Result<bool> {
        let end = Instant::now() + limit;
        let mut events = Vec::with_capacity(1);
        while self.seen.get().is_none() {
            let rest = end.saturating_duration_since(Instant::now());
            // SAFETY: as in `of`.
            match unsafe {
                kevent(
                    &self.queue,
                    &[],
                    rustix::buffer::spare_capacity(&mut events),
                    Some(rest),
                )
            } {
                Ok(0) if rest.is_zero() => return Ok(false),
                Ok(0) | Err(Errno::INTR) => {}
                Ok(_) => {
                    let status = (events[0].data() & i64::from(libc::NOTE_PDATAMASK)) as i32;
                    self.seen.set(Some(Some(ExitStatus::from_raw(status))));
                }
                Err(e) => {
                    return Err(OcError::new(Code::Internal, "cannot wait for a process").caused_by(io::Error::from(e)));
                }
            }
        }
        Ok(true)
    }

    /// How it ended. None while it runs, and when it had ended before anybody watched.
    pub fn status(&self) -> Option<ExitStatus> {
        self.seen.get().flatten()
    }
}
