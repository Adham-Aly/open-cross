//! The system calls behind this crate, each in a small safe function.

use std::{
    ffi::{CStr, CString, OsStr, c_char, c_int, c_void},
    io, mem,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr,
};

/// `sandbox_check`: the argument is a path, and the question is not logged as a violation.
const PATH_WITHOUT_REPORT: c_int = 1 | 0x4000_0000;

unsafe extern "C" {
    /// Exported by libSystem, not in Apple's public headers. 0 means allowed.
    fn sandbox_check(pid: libc::pid_t, operation: *const c_char, filter: c_int, ...) -> c_int;
    fn mach_timebase_info(info: *mut Timebase) -> c_int;
}

#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}

/// Microseconds since 1970. None when there is no such process, when it has ended, and when it belongs to somebody else: any
/// process of this user may become `ps` or `sudo` at any moment, which run as root.
pub fn start_time(pid: i32) -> io::Result<Option<u64>> {
    let size = size_of::<libc::proc_bsdinfo>();
    // SAFETY: the structure consists of integers and arrays of integers, for which zero is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { mem::zeroed() };
    // SAFETY: the kernel writes at most `size` bytes to `info`, which is that large.
    let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size as c_int) };
    if got as usize == size {
        return Ok(Some(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec));
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ESRCH) => Ok(None),
        // The engine's processes are this user's: a refusal for one of those must not make it look as if it had ended.
        Some(libc::EPERM) if !own_user_pids()?.contains(&pid) => Ok(None),
        _ => Err(error),
    }
}

/// Sends a signal to one process. Nothing happens when there is none with this ID.
pub fn signal(pid: i32, signal: i32) -> io::Result<()> {
    // SAFETY: takes two numbers and touches no memory of this process.
    if unsafe { libc::kill(pid, signal) } == 0 {
        return Ok(());
    }
    match io::Error::last_os_error() {
        e if e.raw_os_error() == Some(libc::ESRCH) => Ok(()),
        e => Err(e),
    }
}

/// IDs of all processes of the user this process runs as.
pub fn own_user_pids() -> io::Result<Vec<i32>> {
    const PROC_UID_ONLY: u32 = 4;
    // SAFETY: takes nothing and cannot fail.
    let uid = unsafe { libc::geteuid() };
    let mut pids = vec![0i32; 1024];
    loop {
        let size = size_of_val(pids.as_slice());
        // SAFETY: the kernel writes at most `size` bytes, the length of the buffer.
        let got = unsafe { libc::proc_listpids(PROC_UID_ONLY, uid, pids.as_mut_ptr().cast(), size as c_int) };
        if got <= 0 {
            return Err(io::Error::last_os_error());
        }
        // A full buffer may have cut the list short.
        if (got as usize) < size {
            pids.truncate(got as usize / size_of::<i32>());
            return Ok(pids);
        }
        pids = vec![0; pids.len() * 2];
    }
}

/// The real path of the program a process runs. None when the process has ended or the file was deleted.
pub fn program(pid: i32) -> Option<PathBuf> {
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the kernel writes at most the given number of bytes, the length of the buffer.
    let got = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    let used = path.get(..usize::try_from(got).ok()?)?;
    (!used.is_empty()).then(|| OsStr::from_bytes(used).into())
}

/// How a process was started.
#[derive(Debug, PartialEq, Eq)]
pub struct StartedAs {
    /// The path as its parent wrote it. It stays when the file is deleted.
    pub program: PathBuf,
    /// Those of the start, or what the process has put in their place since.
    pub arguments: Vec<String>,
}

/// None when the kernel does not say, for example because the process is ending.
pub fn started_as(pid: i32) -> Option<StartedAs> {
    let mut limit: c_int = 0;
    sysctl(
        &mut [libc::CTL_KERN, libc::KERN_ARGMAX],
        (&raw mut limit).cast(),
        size_of::<c_int>(),
    )
    .ok()?;
    // A smaller buffer would receive the end of the arguments instead of their beginning.
    let mut area = vec![0u8; usize::try_from(limit).ok()?];
    let used = sysctl(
        &mut [libc::CTL_KERN, libc::KERN_PROCARGS2, pid],
        area.as_mut_ptr().cast(),
        area.len(),
    )
    .ok()?;
    parse_start(area.get(..used)?)
}

/// Reads one value into `to`, which must have room for `size` bytes. Returns how many bytes were written.
fn sysctl(name: &mut [c_int], to: *mut c_void, size: usize) -> io::Result<usize> {
    let mut used = size;
    // SAFETY: both callers pass a buffer of `size` bytes, and the kernel writes no more than that.
    let result = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            name.len() as u32,
            to,
            &raw mut used,
            ptr::null_mut(),
            0,
        )
    };
    if result == 0 {
        Ok(used)
    } else {
        Err(io::Error::last_os_error())
    }
}

/// The layout of `KERN_PROCARGS2`: number of arguments, path of the program, zeros, then the arguments, each ending in zero.
fn parse_start(area: &[u8]) -> Option<StartedAs> {
    let (count, rest) = area.split_first_chunk::<4>()?;
    let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
    let (program, rest) = rest.split_at(rest.iter().position(|&b| b == 0)?);
    let rest = &rest[rest.iter().position(|&b| b != 0)?..];
    Some(StartedAs {
        program: OsStr::from_bytes(program).into(),
        arguments: rest
            .split(|&b| b == 0)
            .take(count)
            .map(|a| String::from_utf8_lossy(a).into_owned())
            .collect(),
    })
}

/// Would the sandbox of `pid` let it read the contents of `path`? A process without a sandbox may read everything.
/// False when the process has ended.
pub fn sandbox_allows_reading(pid: i32, path: &Path) -> io::Result<bool> {
    const READ: &CStr = c"file-read-data";
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: with this filter the function takes exactly one more argument, a C string; both strings outlive the call.
    match unsafe { sandbox_check(pid, READ.as_ptr(), PATH_WITHOUT_REPORT, path.as_ptr()) } {
        0 => Ok(true),
        1 => Ok(false),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Processor time in nanoseconds and bytes read from and written to disks. None when the process has ended.
pub fn resources(pid: i32) -> Option<(u64, u64)> {
    // SAFETY: the structure consists of integers and arrays of integers, for which zero is a valid value.
    let mut info: libc::rusage_info_v4 = unsafe { mem::zeroed() };
    // SAFETY: for this flavor the kernel writes one `rusage_info_v4`. The parameter's type is a historical mistake.
    let result = unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, (&raw mut info).cast()) };
    (result == 0).then(|| {
        let time = info.ri_user_time.saturating_add(info.ri_system_time);
        (
            nanoseconds(time),
            info.ri_diskio_bytesread.saturating_add(info.ri_diskio_byteswritten),
        )
    })
}

/// The kernel counts processor time in units of its own clock, 24 MHz on Apple silicon.
fn nanoseconds(ticks: u64) -> u64 {
    let mut base = Timebase { numer: 1, denom: 1 };
    // SAFETY: the function fills in the structure it is given.
    unsafe { mach_timebase_info(&raw mut base) };
    (u128::from(ticks) * u128::from(base.numer) / u128::from(base.denom.max(1))) as u64
}

/// Process ID that holds an `fcntl` lock on the first byte of an open file. It is -1 for the other kinds of locks.
pub fn first_byte_lock(file: &std::fs::File) -> io::Result<Option<i32>> {
    use std::os::fd::AsRawFd;
    // SAFETY: the structure consists of integers, for which zero is a valid value.
    let mut lock: libc::flock = unsafe { mem::zeroed() };
    lock.l_type = libc::F_WRLCK as _;
    lock.l_whence = libc::SEEK_SET as _;
    lock.l_len = 1;
    // SAFETY: the descriptor is open for as long as `file` lives, and F_GETLK reads and writes one `flock`.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &raw mut lock) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok((lock.l_type != libc::F_UNLCK as _).then_some(lock.l_pid))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(count: i32, text: &str) -> Vec<u8> {
        [&count.to_ne_bytes()[..], text.as_bytes()].concat()
    }

    #[test]
    fn reads_arguments_and_not_the_environment() {
        let area = area(3, "/engine/wine\0\0\0\0C:\\a b\\game.exe\0-x\0\0HOME=/x\0");
        let started = parse_start(&area).unwrap();
        assert_eq!(started.program, Path::new("/engine/wine"));
        assert_eq!(started.arguments, ["C:\\a b\\game.exe", "-x", ""]);
    }

    #[test]
    fn damaged_arguments_are_no_arguments() {
        for bad in [
            &b""[..],
            &[1, 0],
            &area(-1, "/x\0a\0"),
            &area(1, ""),
            &area(1, "/x"),
            &area(1, "/x\0\0\0"),
        ] {
            assert_eq!(parse_start(bad), None, "{bad:?}");
        }
        // The count is larger than what follows.
        assert_eq!(parse_start(&area(i32::MAX, "/x\0a")).unwrap().arguments, ["a"]);
    }

    #[test]
    fn own_arguments_are_right() {
        let own: Vec<String> = std::env::args().collect();
        assert_eq!(started_as(std::process::id() as i32).unwrap().arguments, own);
    }

    #[test]
    fn a_process_without_sandbox_may_read_everything() {
        let own = std::process::id() as i32;
        assert!(sandbox_allows_reading(own, Path::new("/private/tmp")).unwrap());
    }
}
