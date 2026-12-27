//! What programs and the server say to each other: one JSON value per line, over the server's socket.

use crate::process::{self, Start};
use oc_testkit::{
    machine::JobEvent,
    registry::{Answer, Request},
    tree,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    os::fd::AsRawFd,
    os::unix::{fs::DirBuilderExt, net::UnixStream},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// Set for all processes of a job: the Windows process ID of the one that made it.
pub const JOB_VARIABLE: &str = "OC_FAKE_JOB";

#[derive(Debug, Serialize, Deserialize)]
pub enum ToServer {
    /// The first message of a program. Answer: `Welcome`.
    Hello {
        image: String,
        system: bool,
        job: Option<u32>,
    },
    /// The first message of a connection that only listens to the processes of a job. Answers: `Listening`, then `Job` for ever.
    Listen {
        job: u32,
    },
    /// Answer: `Here`, as soon as this process has said `Hello`.
    WaitFor {
        unix_pid: i32,
    },
    Registry(Request),
    /// The Windows process has ended, though not yet the Mac process.
    Ended {
        code: u32,
    },
    /// Answer: `Alone`, when no other program of the user runs.
    WaitUntilAlone,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ToProgram {
    Welcome { pid: u32 },
    Listening,
    Job(JobEvent),
    Here,
    Registry(Answer),
    Alone,
}

pub fn send(mut stream: &UnixStream, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    stream.write_all(&line)
}

/// The messages until the connection ends.
pub fn receive<T: DeserializeOwned>(stream: UnixStream) -> impl Iterator<Item = T> {
    BufReader::new(stream)
        .lines()
        .map_while(Result::ok)
        .map_while(|line| serde_json::from_str(&line).ok())
}

/// The folder with the server's lock and socket. As with Wine's, nothing else is ever in it.
pub struct ServerFolder {
    pub path: PathBuf,
    /// Tells which processes have a window.
    windows: PathBuf,
}

impl ServerFolder {
    pub fn of(tree: &Path) -> io::Result<Self> {
        Ok(Self {
            path: tree::server_folder(tree)?,
            windows: tree.join("windows"),
        })
    }
    pub fn lock(&self) -> PathBuf {
        self.path.join("lock")
    }
    pub fn socket(&self) -> PathBuf {
        self.path.join("socket")
    }
    /// From now on this process has a window.
    pub fn add_window(&self) -> io::Result<()> {
        fs::create_dir_all(&self.windows)?;
        fs::write(self.window(), "")
    }
    pub fn remove_window(&self) -> io::Result<()> {
        fs::remove_file(self.window())
    }
    fn window(&self) -> PathBuf {
        self.windows.join(std::process::id().to_string())
    }
    /// One that was killed leaves its file.
    pub fn has_windows(&self) -> io::Result<bool> {
        let lives = |pid: i32| {
            // SAFETY: without a signal this only looks. The sandbox may refuse even that, so only "no such process" counts.
            let looked = unsafe { libc::kill(pid, 0) };
            looked == 0 || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
        };
        let names = match fs::read_dir(&self.windows) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            names => names?.collect::<io::Result<Vec<_>>>()?,
        };
        Ok(names
            .iter()
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .any(lives))
    }
    pub fn create(&self) -> io::Result<()> {
        for folder in self.path.parent().into_iter().chain([&*self.path]) {
            match fs::DirBuilder::new().mode(0o700).create(folder) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }
    pub fn connect(&self) -> io::Result<UnixStream> {
        UnixStream::connect(self.socket())
    }

    /// Connects and says this first. None when there is no server.
    ///
    /// A server that is about to end still takes connections, and closes them without an answer. When it ends in the very
    /// moment of a connection, macOS sometimes leaves that one open for ever. So this also looks at the lock while it waits.
    pub fn greet(&self, message: &ToServer) -> Option<(UnixStream, ToProgram)> {
        let stream = self.connect().ok()?;
        send(&stream, message).ok()?;
        stream.set_read_timeout(Some(Duration::from_millis(200))).ok()?;
        // Nothing follows the answer before the next question, so the reader cannot take too much.
        let mut reader = BufReader::new(&stream);
        let mut line = Vec::new();
        loop {
            match reader.read_until(b'\n', &mut line) {
                Ok(_) => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let server = lock_holder(&self.lock());
                    if server.is_none() || server != peer(&stream) {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        }
        stream.set_read_timeout(None).ok()?;
        Some((stream, serde_json::from_slice(&line).ok()?))
    }

    /// Makes sure that a server runs. It then waits a few seconds for its first program.
    pub fn connect_or_start(&self, tree: &Path) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(10);
        let mut start = Instant::now();
        loop {
            if self.greet(&ToServer::Listen { job: 0 }).is_some() {
                return Ok(());
            }
            if Instant::now() >= end {
                return Err(format!("the server in {} does not answer", self.path.display()));
            }
            // Also when another one is just starting: the second one sees the lock and gives up.
            if Instant::now() >= start {
                start = Instant::now() + Duration::from_millis(500);
                let file = process::own_file()?;
                let wine = file
                    .parent()
                    .and_then(Path::parent)
                    .map(|contents| contents.join("SharedSupport/wine/bin"));
                let file = wine.ok_or("the fake engine has no folder")?.join("wineserver");
                let start = Start {
                    file: &file,
                    name: "wineserver",
                    args: &[],
                    folder: tree,
                    variable: None,
                    apart: true,
                };
                start.run().map_err(|e| format!("{}: {e}", file.display()))?;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// A write lock on the first byte.
pub fn first_byte() -> libc::flock {
    libc::flock {
        l_start: 0,
        l_len: 1,
        l_pid: 0,
        l_type: libc::F_WRLCK,
        l_whence: libc::SEEK_SET as i16,
    }
}

/// The process that has the lock.
pub fn lock_holder(lock: &Path) -> Option<i32> {
    let file = fs::File::options().read(true).write(true).open(lock).ok()?;
    let mut range = first_byte();
    // SAFETY: the descriptor is open and the pointer is to a value of the right type.
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut range) };
    (result == 0 && range.l_type != libc::F_UNLCK).then_some(range.l_pid)
}

/// The Mac process at the other end.
pub fn peer(stream: &UnixStream) -> Option<i32> {
    let mut pid = 0_i32;
    let mut size = size_of::<i32>() as u32;
    // SAFETY: the descriptor is open, and the size is that of the value.
    let result = unsafe {
        let value = (&raw mut pid).cast();
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            value,
            &mut size,
        )
    };
    (result == 0).then_some(pid)
}
