use crate::failure::At;
use oc_model::{Code, OcError, Result};
use rustix::fd::{AsRawFd, OwnedFd};
use std::{ffi::CString, fs, io, os::unix::ffi::OsStrExt, path::Path};

/// One system call for the whole folder: it happens completely or not at all, also when we are killed, takes about a
/// second for 100,000 files, and copies links as links. A link in either path is refused, and so is an existing `to`.
pub(crate) fn clone(from: &Path, to: &Path) -> io::Result<()> {
    // From <sys/clonefile.h>.
    const NOOWNERCOPY: u32 = 0x0002;
    const NOFOLLOW_ANY: u32 = 0x0008;
    let kind = fs::symlink_metadata(from)?.file_type();
    if !kind.is_dir() {
        let error = if kind.is_symlink() { libc::ELOOP } else { libc::ENOTDIR };
        return Err(io::Error::from_raw_os_error(error));
    }
    let (from, to) = (c_path(from)?, c_path(to)?);
    // SAFETY: a system call that only reads the two paths, which end with a zero byte.
    result(unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), NOFOLLOW_ANY | NOOWNERCOPY) })
}

/// Waits until everything written to the disk with this folder is safe from a power failure.
pub(crate) fn flush(folder: &Path) -> io::Result<()> {
    unsafe extern "C" {
        fn sync_volume_np(path: *const libc::c_char, flags: libc::c_int) -> libc::c_int;
    }
    // From <unistd.h>.
    const FULLSYNC: libc::c_int = 0x01;
    const WAIT: libc::c_int = 0x02;
    let folder = c_path(folder)?;
    // SAFETY: a system call that only reads the path, which ends with a zero byte.
    result(unsafe { sync_volume_np(folder.as_ptr(), FULLSYNC | WAIT) })
}

/// The UUID of the disk that this folder is on. It stays the same on every Mac, and no other disk has it.
pub(crate) fn id(folder: &OwnedFd) -> io::Result<[u8; 16]> {
    /// The answer begins with its own length.
    const LENGTH: usize = size_of::<u32>();
    // From <sys/attr.h>.
    const VOLUME: u32 = 0x8000_0000;
    const VOLUME_UUID: u32 = 0x0004_0000;
    let mut wanted = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: 0,
        volattr: VOLUME | VOLUME_UUID,
        dirattr: 0,
        fileattr: 0,
        forkattr: 0,
    };
    let mut answer = [0_u8; LENGTH + 16];
    // SAFETY: the descriptor is open, and the answer has the size that is given with it.
    result(unsafe {
        libc::fgetattrlist(
            folder.as_raw_fd(),
            (&raw mut wanted).cast(),
            answer.as_mut_ptr().cast(),
            answer.len(),
            0,
        )
    })?;
    let mut id = [0; 16];
    id.copy_from_slice(&answer[LENGTH..]);
    Ok(id)
}

pub(crate) fn require_apfs_with_space(at: &Path, need: u64) -> Result<()> {
    let stat = rustix::fs::statfs(at).at("read the disk of", at)?;
    let kind = stat.f_fstypename.iter().take_while(|c| **c != 0);
    let kind = String::from_utf8_lossy(&kind.map(|c| *c as u8).collect::<Vec<_>>()).into_owned();
    if kind != "apfs" {
        return Err(OcError::new(
            Code::NotApfs,
            format!("{} is on a disk of type {kind}", at.display()),
        ));
    }
    require_space(at, need)
}

pub(crate) fn require_space(at: &Path, need: u64) -> Result<()> {
    let stat = rustix::fs::statfs(at).at("read the disk of", at)?;
    let free = stat.f_bavail.saturating_mul(u64::from(stat.f_bsize));
    if free < need {
        let detail = format!("{free} bytes free at {}, {need} needed", at.display());
        return Err(OcError::disk_full(detail, Some(need), free));
    }
    Ok(())
}

fn c_path(path: &Path) -> io::Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}

fn result(code: libc::c_int) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
