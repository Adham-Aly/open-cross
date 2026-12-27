use std::{
    io::{self, Read},
    process::{Child, Command, ExitStatus, Output, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    thread,
    time::{Duration, Instant},
};

/// How long a killed tool may take to go. One that the kernel does not let go, for example in a mount, stays.
const DYING: Duration = Duration::from_secs(1);

/// Runs one of macOS's command-line tools with nothing on its standard input, and returns what it said and how it ended.
///
/// An error means that nothing is known: the tool could not be started, or did not end within `limit` (`TimedOut`) and was
/// killed. A tool that reports a failure is an `Ok` whose `status` says so.
pub fn run_tool(command: &mut Command, limit: Duration) -> io::Result<Output> {
    let end = Instant::now() + limit;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Read all the time: a tool that fills a pipe waits until somebody does.
    let stdout = child.stdout.take().map(read_all);
    let stderr = child.stderr.take().map(read_all);
    let result = finish(&mut child, end).and_then(|status| {
        Ok(Output {
            status,
            stdout: receive(stdout, end)?,
            stderr: receive(stderr, end)?,
        })
    });
    if result.is_err() {
        let _ = child.kill();
        let _ = finish(&mut child, Instant::now() + DYING);
    }
    result
}

fn finish(child: &mut Child, end: Instant) -> io::Result<ExitStatus> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= end {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn read_all(mut from: impl Read + Send + 'static) -> Receiver<io::Result<Vec<u8>>> {
    let (send, receiver) = channel();
    thread::spawn(move || {
        let mut all = Vec::new();
        // Nobody receives it when the time was up.
        let _ = send.send(from.read_to_end(&mut all).map(|_| all));
    });
    receiver
}

/// The pipe stays open as long as a process has it that the tool has left behind.
fn receive(from: Option<Receiver<io::Result<Vec<u8>>>>, end: Instant) -> io::Result<Vec<u8>> {
    let Some(from) = from else { return Ok(Vec::new()) };
    let rest = end
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(100));
    from.recv_timeout(rest).unwrap_or_else(|e| {
        Err(match e {
            RecvTimeoutError::Timeout => io::ErrorKind::TimedOut.into(),
            RecvTimeoutError::Disconnected => io::Error::other("the reader of the tool's output failed"),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str, limit: Duration) -> io::Result<Output> {
        run_tool(Command::new("/bin/sh").args(["-c", script]), limit)
    }
    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn returns_what_a_tool_says_and_how_it_ends() {
        let done = shell("echo out; echo bad >&2; cat; exit 3", LONG).unwrap();
        assert_eq!(
            (&*done.stdout, &*done.stderr, done.status.code()),
            (&b"out\n"[..], &b"bad\n"[..], Some(3))
        );
    }

    #[test]
    fn a_tool_may_say_more_than_a_pipe_holds() {
        let done = shell(
            "/usr/bin/head -c 1000000 /dev/zero; /usr/bin/head -c 1000000 /dev/zero >&2",
            LONG,
        )
        .unwrap();
        assert_eq!((done.stdout.len(), done.stderr.len()), (1_000_000, 1_000_000));
    }

    #[test]
    fn does_not_wait_longer_than_the_limit() {
        let begin = Instant::now();
        for script in ["exec /bin/sleep 5", "/bin/sleep 5 & exit 0"] {
            let e = shell(script, Duration::from_millis(200)).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{script}");
        }
        assert!(begin.elapsed() < Duration::from_secs(4));
        assert_eq!(
            run_tool(&mut Command::new("/no/such tool"), LONG).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }
}
