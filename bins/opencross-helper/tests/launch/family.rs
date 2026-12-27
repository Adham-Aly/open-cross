//! Who started whom. Also used by the example `real_launch`.

use oc_testkit::processes_in;
use std::path::Path;

/// Watchers whose program lies in this folder. Each has a guard, which started it.
pub fn watchers_in(folder: &Path) -> Vec<i32> {
    let all = processes_in(folder);
    all.iter().copied().filter(|pid| all.contains(&parent(*pid))).collect()
}

/// 0 when the process has ended.
pub fn parent(pid: i32) -> i32 {
    // SAFETY: a struct of numbers, for which zero is valid.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = size_of_val(&info) as i32;
    // SAFETY: the kernel writes at most `size` bytes.
    let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    if got == size { info.pbi_ppid as i32 } else { 0 }
}
