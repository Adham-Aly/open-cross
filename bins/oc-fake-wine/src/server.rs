//! `wineserver`: one for each tree. It holds the lock, knows all programs of the session and keeps the registry in memory.

use crate::{
    log, prefix, print,
    process::{Start, blocked_signals, own_file},
    protocol::{ServerFolder, ToProgram, ToServer, first_byte, lock_holder, peer, receive, send},
};
use oc_testkit::{ENGINE_VERSION, machine::JobEvent, registry::Registry, tree};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    net::Shutdown,
    os::{
        fd::AsRawFd,
        unix::{fs::OpenOptionsExt, net::UnixListener, net::UnixStream},
    },
    path::Path,
    process::ExitCode,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread,
    time::{Duration, Instant},
};

/// How long the session stays after its last program.
const LINGER: Duration = Duration::from_secs(4);
/// The lock belongs to another server.
const ALREADY_RUNNING: u8 = 2;
/// For tests: a server that is started with this hears no signal.
const DEAF: &str = "OC_FAKE_DEAF";

pub fn main(args: &[&str]) -> Result<ExitCode, String> {
    match args {
        [] => serve(),
        ["--version" | "-v"] => {
            print(ENGINE_VERSION);
            Ok(ExitCode::SUCCESS)
        }
        ["-k"] => Ok(if stop()? { ExitCode::SUCCESS } else { ExitCode::FAILURE }),
        ["-w"] => {
            let lock = ServerFolder::of(&prefix()?).map_err(|e| e.to_string())?.lock();
            while lock_holder(&lock).is_some() {
                thread::sleep(Duration::from_millis(20));
            }
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(format!("the fake wineserver does not know {args:?}")),
    }
}

/// Ends the server of the tree, and with it the session. False when there is none.
fn stop() -> Result<bool, String> {
    let lock = ServerFolder::of(&prefix()?).map_err(|e| e.to_string())?.lock();
    let Some(pid) = lock_holder(&lock) else {
        return Ok(false);
    };
    for signal in [libc::SIGINT, libc::SIGKILL] {
        // SAFETY: a plain system call; the process holds the lock at this moment.
        unsafe { libc::kill(pid, signal) };
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if lock_holder(&lock) != Some(pid) {
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
    Err(format!("server {pid} does not end"))
}

enum Event {
    Connected(u64, UnixStream),
    Message(u64, ToServer),
    Closed(u64),
    /// SIGTERM: end now. SIGINT only shortens the wait after the last program.
    Signal(i32),
}

fn serve() -> Result<ExitCode, String> {
    let tree = prefix()?;
    let folder = ServerFolder::of(&tree).map_err(|e| e.to_string())?;
    let failed = |e: io::Error| format!("the server's folder {}: {e}", folder.path.display());
    folder.create().map_err(failed)?;
    let mut open = fs::File::options();
    let lock = open
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(folder.lock())
        .map_err(failed)?;
    // SAFETY: the descriptor is open and the pointer is to a value of the right type.
    if unsafe { libc::fcntl(lock.as_raw_fd(), libc::F_SETLK, &first_byte()) } != 0 {
        return Ok(ALREADY_RUNNING.into());
    }

    let (sender, events) = channel();
    // Before any other thread and any other process exists.
    listen_for_signals(sender.clone());
    if !tree.join("system.reg").exists() {
        tree::create(&tree).map_err(|e| format!("creating {}: {e}", tree.display()))?;
        log(&format!(
            "wine: created the configuration directory '{}'",
            tree.display()
        ));
    }
    let registry = Registry::load(&tree).map_err(|e| format!("the registry of {}: {e}", tree.display()))?;
    let _ = fs::remove_file(folder.socket());
    let listener = UnixListener::bind(folder.socket()).map_err(failed)?;
    thread::spawn(move || accept(&listener, &sender));

    if env::var("WINEMSYNC").as_deref() != Ok("0") {
        let name = folder
            .path
            .file_name()
            .map(|n| n.to_string_lossy().replacen("server-", "", 1))
            .unwrap_or_default();
        log(&format!("msync: bootstrapped mach port on wine-{name}-msync."));
        log("msync: up and running.");
    }
    let mut session = Session {
        programs: BTreeMap::new(),
        registry,
        seen: BTreeSet::new(),
        last_pid: 0x1c,
        idle_since: Instant::now(),
    };
    start_services(&tree)?;
    session.run(&events);

    let _ = fs::remove_file(folder.socket());
    session.end(&events);
    session
        .registry
        .save(&tree)
        .map_err(|e| format!("saving the registry of {}: {e}", tree.display()))?;
    // A process gives up its locks before it is gone, which can take a moment on a busy Mac.
    drop(lock);
    thread::sleep(Duration::from_millis(100));
    Ok(ExitCode::SUCCESS)
}

/// One that was blocked when the server was started never reaches it, as with the real one.
fn listen_for_signals(sender: Sender<Event>) {
    let is_deaf = env::var_os(DEAF).is_some();
    let (given, mut heard, mut blocked) = (blocked_signals(), 0, 0);
    // SAFETY: plain system calls on local values.
    unsafe {
        libc::sigemptyset(&mut heard);
        libc::sigemptyset(&mut blocked);
        for signal in [libc::SIGINT, libc::SIGTERM] {
            libc::sigaddset(&mut blocked, signal);
            if !is_deaf && libc::sigismember(&given, signal) == 0 {
                libc::sigaddset(&mut heard, signal);
            }
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &blocked, std::ptr::null_mut());
    }
    thread::spawn(move || {
        let mut signal = 0;
        // SAFETY: both pointers are to values of this thread.
        while unsafe { libc::sigwait(&heard, &mut signal) } == 0 && sender.send(Event::Signal(signal)).is_ok() {}
    });
}

fn accept(listener: &UnixListener, sender: &Sender<Event>) {
    for (id, stream) in (0..).zip(listener.incoming()) {
        let Some((stream, reader)) = stream.ok().and_then(|s| Some((s.try_clone().ok()?, s))) else {
            continue;
        };
        if sender.send(Event::Connected(id, stream)).is_err() {
            return;
        }
        let sender = sender.clone();
        thread::spawn(move || {
            for message in receive(reader) {
                if sender.send(Event::Message(id, message)).is_err() {
                    return;
                }
            }
            let _ = sender.send(Event::Closed(id));
        });
    }
}

/// The engine's own helpers that every session has.
fn start_services(tree: &Path) -> Result<(), String> {
    let wine = own_file()?;
    // …/SharedSupport/wine/bin/wineserver belongs to …/MacOS/wine.
    let wine = wine
        .ancestors()
        .nth(4)
        .ok_or("the fake engine has no folder")?
        .join("MacOS/wine");
    for (name, args) in [
        ("C:\\windows\\system32\\services.exe", &[][..]),
        ("C:\\windows\\explorer.exe", &["/desktop"]),
    ] {
        let args: Vec<_> = args.iter().map(|arg| arg.to_string()).collect();
        let start = Start {
            file: &wine,
            name,
            args: &args,
            folder: tree,
            variable: None,
            apart: true,
        };
        start.run().map_err(|e| format!("{}: {e}", wine.display()))?;
    }
    Ok(())
}

struct Session {
    programs: BTreeMap<u64, Client>,
    registry: Registry,
    /// Mac process IDs of all programs so far.
    seen: BTreeSet<i32>,
    last_pid: u32,
    idle_since: Instant,
}
/// One connection.
struct Client {
    stream: UnixStream,
    kind: Kind,
    waits_for: Option<i32>,
    waits_until_alone: bool,
}
enum Kind {
    /// It has not said anything yet.
    New,
    Listener {
        job: u32,
    },
    Program {
        pid: u32,
        system: bool,
        job: Option<u32>,
        ended: bool,
    },
}

impl Client {
    fn is_users(&self) -> bool {
        matches!(
            self.kind,
            Kind::Program {
                system: false,
                ended: false,
                ..
            }
        )
    }
    fn tell(&self, message: &ToProgram) {
        // One that has gone is noticed when its connection closes.
        let _ = send(&self.stream, message);
    }
}

impl Session {
    /// Until somebody stops it or it was idle for long enough.
    fn run(&mut self, events: &Receiver<Event>) {
        let mut linger = LINGER;
        loop {
            let busy = self.programs.values().any(Client::is_users);
            let wait = if busy {
                LINGER
            } else {
                linger.saturating_sub(self.idle_since.elapsed())
            };
            match events.recv_timeout(wait) {
                Ok(Event::Signal(libc::SIGTERM)) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(Event::Signal(_)) => linger = Duration::ZERO,
                Err(RecvTimeoutError::Timeout) if busy => {}
                Err(RecvTimeoutError::Timeout) => return,
                Ok(Event::Connected(id, stream)) => {
                    self.idle_since = Instant::now();
                    let client = Client {
                        stream,
                        kind: Kind::New,
                        waits_for: None,
                        waits_until_alone: false,
                    };
                    self.programs.insert(id, client);
                }
                Ok(Event::Message(id, message)) => self.answer(id, message),
                Ok(Event::Closed(id)) => {
                    // A program that was killed has not said that it ended.
                    self.program_ended(id, 1);
                    self.programs.remove(&id);
                }
            }
        }
    }

    /// Tells all programs to end by closing their connections, and waits a moment for it.
    fn end(&mut self, events: &Receiver<Event>) {
        for client in self.programs.values() {
            let _ = client.stream.shutdown(Shutdown::Write);
        }
        let end = Instant::now() + Duration::from_millis(500);
        while !self.programs.is_empty() {
            match events.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Event::Closed(id)) => drop(self.programs.remove(&id)),
                Ok(_) => {}
                Err(_) => return,
            }
        }
    }

    fn answer(&mut self, id: u64, message: ToServer) {
        let Some(client) = self.programs.get_mut(&id) else {
            return;
        };
        match message {
            ToServer::Hello { image, system, job } => {
                self.last_pid += 4;
                let pid = self.last_pid;
                client.kind = Kind::Program {
                    pid,
                    system,
                    job,
                    ended: false,
                };
                // The listeners first: the program may end at once.
                let unix_pid = peer(&client.stream);
                self.tell_job(job, &JobEvent::Started { pid, image });
                self.seen.extend(unix_pid);
                self.programs[&id].tell(&ToProgram::Welcome { pid });
                for waiting in self
                    .programs
                    .values_mut()
                    .filter(|c| c.waits_for.is_some() && c.waits_for == unix_pid)
                {
                    waiting.waits_for = None;
                    waiting.tell(&ToProgram::Here);
                }
            }
            ToServer::Listen { job } => {
                client.kind = Kind::Listener { job };
                client.tell(&ToProgram::Listening);
            }
            ToServer::WaitFor { unix_pid } if self.seen.contains(&unix_pid) => client.tell(&ToProgram::Here),
            ToServer::WaitFor { unix_pid } => client.waits_for = Some(unix_pid),
            ToServer::Registry(request) => client.tell(&ToProgram::Registry(self.registry.answer(&request))),
            ToServer::Ended { code } => self.program_ended(id, code),
            ToServer::WaitUntilAlone => {
                client.waits_until_alone = true;
                self.tell_the_last();
            }
        }
    }

    fn program_ended(&mut self, id: u64, code: u32) {
        let Some(Kind::Program {
            pid,
            system,
            job,
            ended,
        }) = self.programs.get_mut(&id).map(|c| &mut c.kind)
        else {
            return;
        };
        if std::mem::replace(ended, true) {
            return;
        }
        let (pid, job) = (*pid, *job);
        if !*system {
            self.idle_since = Instant::now();
        }
        self.tell_job(job, &JobEvent::Ended { pid, code });
        self.tell_the_last();
    }

    fn tell_job(&self, wanted: Option<u32>, event: &JobEvent) {
        for client in self.programs.values() {
            if matches!(client.kind, Kind::Listener { job } if Some(job) == wanted) {
                client.tell(&ToProgram::Job(event.clone()));
            }
        }
    }

    /// The first process of an app stays until the others have ended.
    fn tell_the_last(&mut self) {
        if !self.programs.values().any(Client::is_users) {
            for client in self.programs.values_mut().filter(|c| c.waits_until_alone) {
                client.waits_until_alone = false;
                client.tell(&ToProgram::Alone);
            }
        }
    }
}
