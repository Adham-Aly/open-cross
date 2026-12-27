//! A Windows program: a process whose first argument is its Windows path.

use crate::{
    compat, log, prefix, print,
    process::{Start, own_file},
    protocol::{JOB_VARIABLE, ServerFolder, ToProgram, ToServer, receive, send},
    window,
};
use oc_testkit::{
    Behaviour,
    machine::{Halt, Job, JobEvent, Look, Machine, Program, Run},
    programs,
    registry::{Answer, Request},
    tree,
};
use std::{
    env,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread,
    time::Duration,
};

/// How long to wait for something that takes milliseconds.
const PATIENCE: Duration = Duration::from_secs(20);
/// For mistakes in a test.
const FAILED: u32 = 70;

pub fn main(image: &str, args: &[String]) -> ExitCode {
    match start(image, args) {
        // The main thread belongs to the window. Without one it only waits; the other thread ends the process.
        Ok(windows) => match windows.recv() {
            Ok(look) => window::show(look),
            Err(_) => loop {
                thread::park();
            },
        },
        Err(why) => {
            log(&format!("oc-fake-wine: {image}: {why}"));
            ExitCode::FAILURE
        }
    }
}

fn start(image: &str, args: &[String]) -> Result<Receiver<Look>, String> {
    let tree = prefix()?;
    let file = tree::to_mac(&tree, image).ok_or("no such drive")?;
    let behaviour = Behaviour::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let stubborn = behaviour.is_some_and(|b| b.ignore_term);
    if stubborn {
        // SAFETY: no other thread runs yet, and ignoring a signal needs no handler.
        unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) };
    }
    let server = ServerFolder::of(&tree).map_err(|e| e.to_string())?;
    let hello = ToServer::Hello {
        image: image.into(),
        system: tree::is_system(image, args),
        job: env::var(JOB_VARIABLE).ok().and_then(|id| id.parse().ok()),
    };
    // Without its session a program cannot go on. Only `wine` starts a new one.
    let Some((stream, ToProgram::Welcome { pid })) = server.greet(&hello) else {
        return Err("the session has ended".into());
    };
    let reader = stream.try_clone().map_err(|e| e.to_string())?;
    let (sender, answers) = channel();
    thread::spawn(move || {
        for message in receive(reader) {
            if sender.send(message).is_err() {
                return;
            }
        }
        // The session has ended. A stubborn program goes on without it, until somebody kills it.
        if !stubborn {
            end(1);
        }
    });
    let graphics = compat::log(image, &file)?;

    let (show_window, windows) = channel();
    let folder = env::current_dir().map_err(|e| format!("the current folder: {e}"))?;
    let machine = Process {
        tree,
        folder,
        server,
        stream,
        answers,
        show_window,
        pid,
        graphics,
    };
    let (program, args) = (
        Program {
            image: image.into(),
            file,
        },
        args.to_vec(),
    );
    thread::spawn(move || machine.live(&program, &args));
    Ok(windows)
}

/// Ends the process at once. The usual way would run the exit handlers of the window system in this thread.
fn end(code: u32) -> ! {
    // SAFETY: does not return.
    unsafe { libc::_exit((code & 0xff) as i32) }
}

struct Process {
    tree: PathBuf,
    folder: PathBuf,
    server: ServerFolder,
    stream: UnixStream,
    answers: Receiver<ToProgram>,
    show_window: Sender<Look>,
    pid: u32,
    graphics: String,
}

impl Process {
    fn live(&self, program: &Program, args: &[String]) -> ! {
        let code = match programs::run(self, program, args) {
            Ok(code) => code,
            Err(Halt::Stopped) => 1,
            Err(Halt::Failed(why)) => {
                log(&format!("oc-fake-wine: {}: {why}", program.image));
                FAILED
            }
        };
        let told = send(&self.stream, &ToServer::Ended { code });
        // The app that the user sees must not end while programs run that it has started.
        let lingers = env::var("WINE_COMPATDB_APP_PID").is_ok_and(|pid| pid == std::process::id().to_string());
        if lingers && told.is_ok() && send(&self.stream, &ToServer::WaitUntilAlone).is_ok() {
            while !matches!(self.answers.recv(), Ok(ToProgram::Alone) | Err(_)) {}
        }
        end(code)
    }

    /// Asks the server and waits for the answer. For a program that has outlived its session this fails.
    fn ask(&self, question: &ToServer) -> Run<ToProgram> {
        send(&self.stream, question).map_err(|_| Halt::Stopped)?;
        match self.answers.recv_timeout(PATIENCE) {
            Ok(answer) => Ok(answer),
            Err(RecvTimeoutError::Disconnected) => Err(Halt::Stopped),
            Err(RecvTimeoutError::Timeout) => Err(Halt::Failed(format!("no answer to {question:?}"))),
        }
    }

    fn start_process(&self, program: &Program, args: &[String], folder: &Path, job: Option<u32>) -> Run<()> {
        let file = own_file().map_err(Halt::Failed)?;
        let variable = job.map(|job| (JOB_VARIABLE, job.to_string()));
        let start = Start {
            file: &file,
            name: &program.image,
            args,
            folder,
            variable,
            apart: false,
        };
        let unix_pid = start.run()?;
        // Before it is part of the session, this process must not end: the session would look idle, and a job complete.
        self.ask(&ToServer::WaitFor { unix_pid }).map(drop)
    }
}

impl Machine for Process {
    fn tree(&self) -> &Path {
        &self.tree
    }
    fn folder(&self) -> &Path {
        &self.folder
    }
    fn graphics(&self) -> Run<String> {
        Ok(self.graphics.clone())
    }
    fn print(&self, text: &str) -> Run<()> {
        print(text);
        Ok(())
    }
    fn log(&self, text: &str) -> Run<()> {
        log(text);
        Ok(())
    }
    fn window(&self, look: Look) -> Run<()> {
        self.server.add_window()?;
        self.show_window.send(look).map_err(|_| Halt::Stopped)
    }
    fn hide_window(&self, minimised: bool) -> Run<()> {
        if !minimised {
            self.server.remove_window()?;
        }
        while !window::hide() {
            thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
    fn cover_screen(&self, covers: bool) -> Run<()> {
        while !window::cover(covers) {
            thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
    fn has_windows(&self) -> Run<bool> {
        Ok(self.server.has_windows()?)
    }
    fn sleep(&self, time: Duration) -> Run<()> {
        thread::sleep(time);
        Ok(())
    }
    fn registry(&self, request: Request) -> Run<Answer> {
        match self.ask(&ToServer::Registry(request))? {
            ToProgram::Registry(answer) => Ok(answer),
            other => Err(Halt::Failed(format!("wrong answer: {other:?}"))),
        }
    }
    fn start(&self, program: &Program, args: &[String], folder: &Path) -> Run<()> {
        self.start_process(program, args, folder, None)
    }
    fn start_job(&self, program: &Program, args: &[String], folder: &Path) -> Run<Box<dyn Job + '_>> {
        let stream = self.server.connect()?;
        send(&stream, &ToServer::Listen { job: self.pid })?;
        let (sender, events) = channel();
        thread::spawn(move || receive(stream).try_for_each(|message| sender.send(message)));
        let Ok(ToProgram::Listening) = events.recv_timeout(PATIENCE) else {
            return Err(Halt::Stopped);
        };
        self.start_process(program, args, folder, Some(self.pid))?;
        Ok(Box::new(Listener(events)))
    }
    fn run_on_mac(&self, command: &[String]) -> Run<()> {
        let (file, args) = command
            .split_first()
            .ok_or_else(|| Halt::Failed("an empty command".into()))?;
        Command::new(file).args(args).status()?;
        Ok(())
    }
}

struct Listener(Receiver<ToProgram>);

impl Job for Listener {
    fn next(&mut self, wait: Duration) -> Run<Option<JobEvent>> {
        match self.0.recv_timeout(wait) {
            Ok(ToProgram::Job(event)) => Ok(Some(event)),
            Ok(other) => Err(Halt::Failed(format!("wrong message: {other:?}"))),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(Halt::Stopped),
        }
    }
}
