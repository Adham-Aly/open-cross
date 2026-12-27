//! One GET request, read on a thread of its own so that a cancel never waits for the network.

use crate::{CancelToken, POLL, Result};
use std::{
    io::{self, Read},
    sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    thread,
    time::Duration,
};
use ureq::{Agent, Error};

const USER_AGENT: &str = "Mozilla/5.0 (Macintosh)";
const REDIRECTS: u32 = 5;
const CHUNK: usize = 128 * 1024;
/// Chunks that may wait for the disk.
const QUEUE: usize = 8;

pub struct Timing {
    /// For looking up the name, for connecting, and for the first answer; each.
    pub connect: Duration,
    /// Longest silence while data is expected.
    pub silence: Duration,
    /// Before the second attempt. Doubles each time.
    pub pause: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(15),
            silence: Duration::from_secs(20),
            pause: Duration::from_millis(500),
        }
    }
}

pub struct Head {
    pub status: u16,
    /// Of this response's body.
    pub length: Option<u64>,
    pub chunked: bool,
    /// First byte, and size of the whole file.
    pub range: Option<(u64, Option<u64>)>,
    /// Only a strong one: it promises identical bytes.
    pub etag: Option<String>,
}

pub enum Event {
    Head(Head),
    Data(Vec<u8>),
    End,
}

/// Dropping it closes the connection. The thread then ends by itself, at the latest when `Timing::connect` is over.
pub struct Response {
    agent: Agent,
    events: Receiver<Result<Event, Error>>,
}

impl Response {
    /// Asks for everything from byte `from`, or for the whole file when it is no longer the version named by `etag`.
    pub fn start(url: &str, from: u64, etag: Option<String>, timing: &Timing, https_only: bool) -> io::Result<Self> {
        let agent: Agent = Agent::config_builder()
            .https_only(https_only) // holds for every redirect too
            .max_redirects(REDIRECTS)
            .http_status_as_error(false)
            .proxy(None) // the default reads environment variables
            .user_agent(USER_AGENT)
            .accept_encoding("identity")
            .timeout_resolve(Some(timing.connect))
            .timeout_connect(Some(timing.connect))
            .timeout_send_request(Some(timing.connect))
            .timeout_recv_response(Some(timing.connect))
            .timeout_per_read(Some(timing.silence))
            .build()
            .into();
        let (sender, events) = sync_channel(QUEUE);
        let (worker, url) = (agent.clone(), url.to_owned());
        thread::Builder::new().name("download".into()).spawn(move || {
            if let Err(e) = transfer(&worker, &url, from, etag, &sender) {
                // Nobody listens any more after a cancel.
                let _ = sender.send(Err(e));
            }
        })?;
        Ok(Self { agent, events })
    }

    /// The outer error is the caller's cancel, the inner one the network's.
    pub fn next(&self, cancel: &CancelToken) -> Result<Result<Event, Error>> {
        loop {
            cancel.check()?;
            match self.events.recv_timeout(POLL) {
                Ok(event) => return Ok(event),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Ok(Err(Error::Io(io::ErrorKind::UnexpectedEof.into())));
                }
            }
        }
    }
}

impl Drop for Response {
    fn drop(&mut self) {
        self.agent.clone().shutdown();
    }
}

fn transfer(
    agent: &Agent,
    url: &str,
    from: u64,
    etag: Option<String>,
    events: &SyncSender<Result<Event, Error>>,
) -> Result<(), Error> {
    let mut request = agent.get(url);
    if from > 0 {
        request = request.header("Range", format!("bytes={from}-"));
        if let Some(etag) = etag {
            request = request.header("If-Range", etag);
        }
    }
    let response = request.call()?;
    let text = |name| response.headers().get(name).and_then(|value| value.to_str().ok());
    let head = Head {
        status: response.status().as_u16(),
        length: text("content-length").and_then(|value| value.trim().parse().ok()),
        chunked: text("transfer-encoding").is_some_and(|value| value.to_ascii_lowercase().contains("chunked")),
        range: text("content-range").and_then(content_range),
        etag: text("etag").filter(|value| value.starts_with('"')).map(Into::into),
    };
    if events.send(Ok(Event::Head(head))).is_err() {
        return Ok(());
    }
    let mut body = response.into_body().into_reader();
    loop {
        let mut chunk = vec![0; CHUNK];
        let n = body.read(&mut chunk)?;
        chunk.truncate(n);
        let event = if n == 0 { Event::End } else { Event::Data(chunk) };
        if events.send(Ok(event)).is_err() || n == 0 {
            return Ok(());
        }
    }
}

/// `bytes 100-199/200`, or with `*` when the server does not know the size.
fn content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let (range, total) = value.trim().strip_prefix("bytes ")?.split_once('/')?;
    let start = range.split_once('-')?.0.trim().parse().ok()?;
    Some((start, if total == "*" { None } else { Some(total.parse().ok()?) }))
}

/// Whether the same request may work in a moment.
pub fn is_transient(e: &Error) -> bool {
    match e {
        // `InvalidData` is how a failed certificate check arrives.
        Error::Io(e) => !matches!(e.kind(), io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput),
        Error::Timeout(_) | Error::HostNotFound | Error::ConnectionFailed | Error::Protocol(_) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::content_range;

    #[test]
    fn reads_content_ranges() {
        assert_eq!(content_range("bytes 100-199/200"), Some((100, Some(200))));
        assert_eq!(content_range("bytes 0-0/*"), Some((0, None)));
        for bad in [
            "",
            "bytes",
            "bytes */200",
            "bytes 1-2",
            "bytes -5-9/10",
            "items 0-1/2",
            "bytes 0-1/x",
        ] {
            assert_eq!(content_range(bad), None, "{bad}");
        }
    }
}
