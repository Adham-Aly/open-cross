//! Starting processes as the engine does: they are nobody's children, so nobody has to wait for them.

use std::{
    env,
    ffi::{CString, c_char},
    io::{self, Read},
    os::{fd::AsRawFd, unix::ffi::OsStringExt},
    path::{Path, PathBuf},
    ptr,
    sync::OnceLock,
};

/// The signals that were blocked when this process was started, which the engine passes on to all its processes and never
/// changes. Asked for the first time before anything here blocks one.
pub fn blocked_signals() -> libc::sigset_t {
    static GIVEN: OnceLock<libc::sigset_t> = OnceLock::new();
    *GIVEN.get_or_init(|| {
        let mut given = 0;
        // SAFETY: only reads the mask of this thread into a local value.
        unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, ptr::null(), &mut given) };
        given
    })
}

/// The file this process runs, with its real path.
pub fn own_file() -> Result<PathBuf, String> {
    env::current_exe()
        .and_then(|file| file.canonicalize())
        .map_err(|e| format!("the engine's own file: {e}"))
}

pub struct Start<'a> {
    pub file: &'a Path,
    /// The first argument.
    pub name: &'a str,
    pub args: &'a [String],
    pub folder: &'a Path,
    /// One more variable for the environment, or another value for one.
    pub variable: Option<(&'a str, String)>,
    /// In a session of its own, without standard input and output. Standard error stays: the engine's messages go there.
    pub apart: bool,
}

impl Start<'_> {
    /// Returns the process ID.
    pub fn run(&self) -> io::Result<i32> {
        // Other threads may run, so everything that needs memory happens before `fork`.
        let text = |bytes: Vec<u8>| CString::new(bytes).map_err(io::Error::from);
        let file = text(self.file.as_os_str().to_owned().into_vec())?;
        let folder = text(self.folder.as_os_str().to_owned().into_vec())?;
        let words = [self.name].into_iter().chain(self.args.iter().map(String::as_str));
        let args = words.map(|word| text(word.into())).collect::<io::Result<Vec<_>>>()?;
        let own = self
            .variable
            .as_ref()
            .map(|(name, value)| ((*name).into(), value.into()));
        let inherited = env::vars_os().filter(|(name, _)| self.variable.as_ref().is_none_or(|(own, _)| name != own));
        let variables = inherited
            .chain(own)
            .map(|(name, value)| text([name.into_vec(), b"=".to_vec(), value.into_vec()].concat()));
        let variables = variables.collect::<io::Result<Vec<_>>>()?;
        let (args, variables) = (pointers(&args), pointers(&variables));
        let nothing = std::fs::File::options().read(true).write(true).open("/dev/null")?;
        let (mut reader, writer) = io::pipe()?;
        let signals = blocked_signals();

        // SAFETY: between `fork` and `execve` or `_exit` there are only calls that are allowed there; all pointers are to
        // data that lives until the end of this function.
        let child = unsafe {
            let child = libc::fork();
            if child == 0 {
                let pid = libc::fork();
                if pid == 0 {
                    libc::sigprocmask(libc::SIG_SETMASK, &signals, ptr::null_mut());
                    libc::signal(libc::SIGTERM, libc::SIG_DFL);
                    libc::chdir(folder.as_ptr());
                    if self.apart {
                        libc::setsid();
                        libc::dup2(nothing.as_raw_fd(), 0);
                        libc::dup2(nothing.as_raw_fd(), 1);
                    }
                    libc::execve(file.as_ptr(), args.as_ptr(), variables.as_ptr());
                    libc::_exit(127);
                }
                let bytes = pid.to_ne_bytes();
                libc::write(writer.as_raw_fd(), bytes.as_ptr().cast(), bytes.len());
                libc::_exit(0);
            }
            child
        };
        if child < 0 {
            return Err(io::Error::last_os_error());
        }
        drop(writer);
        let mut pid = [0; 4];
        let read = reader.read_exact(&mut pid);
        // SAFETY: waits for the child that was just started.
        unsafe { libc::waitpid(child, ptr::null_mut(), 0) };
        read?;
        match i32::from_ne_bytes(pid) {
            pid if pid > 0 => Ok(pid),
            _ => Err(io::Error::other("no new process could be started")),
        }
    }
}

fn pointers(texts: &[CString]) -> Vec<*const c_char> {
    texts.iter().map(|text| text.as_ptr()).chain([ptr::null()]).collect()
}
