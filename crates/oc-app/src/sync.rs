//! Values that threads share. A panic while one was locked has not spoiled it: every change here is a single step.

use std::{
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

pub(crate) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A value that threads change and wait for.
#[derive(Default)]
pub(crate) struct Watched<T> {
    value: Mutex<T>,
    changed: Condvar,
}
impl<T> Watched<T> {
    /// To read it, or to change what nobody waits for.
    pub fn lock(&self) -> MutexGuard<'_, T> {
        lock(&self.value)
    }
    /// Wakes everybody who waits.
    pub fn change<R>(&self, change: impl FnOnce(&mut T) -> R) -> R {
        let done = change(&mut self.lock());
        self.changed.notify_all();
        done
    }
    pub fn wait_while(&self, waits: impl FnMut(&mut T) -> bool) -> MutexGuard<'_, T> {
        self.changed
            .wait_while(self.lock(), waits)
            .unwrap_or_else(PoisonError::into_inner)
    }
    /// The same, but not longer than `until`.
    pub fn wait_while_until(&self, until: Instant, waits: impl FnMut(&mut T) -> bool) -> MutexGuard<'_, T> {
        let left = until.saturating_duration_since(Instant::now());
        self.changed
            .wait_timeout_while(self.lock(), left, waits)
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }
}
