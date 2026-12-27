use crate::sys;

/// Resource use since the processes started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Processor time of all threads.
    pub cpu_ns: u64,
    /// Read and written, without what came from the system's file cache.
    pub disk_bytes: u64,
}

/// The sum over these processes. One that has ended counts nothing, so the sum can become smaller. A session that does
/// nothing still uses about ten milliseconds of processor time a second, but no disk.
pub fn usage(pids: &[i32]) -> Usage {
    pids.iter()
        .filter_map(|&pid| sys::resources(pid))
        .fold(Usage::default(), |sum, (cpu, disk)| Usage {
            cpu_ns: sum.cpu_ns.saturating_add(cpu),
            disk_bytes: sum.disk_bytes.saturating_add(disk),
        })
}
