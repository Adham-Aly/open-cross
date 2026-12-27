//! A small web server that can misbehave.

use std::{
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct Request {
    pub path: String,
    pub headers: Vec<(String, String)>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The first byte asked for.
    pub fn from(&self) -> Option<usize> {
        self.header("range")?
            .strip_prefix("bytes=")?
            .strip_suffix('-')?
            .parse()
            .ok()
    }
}

pub enum Then {
    Close,
    /// Keeps the connection open and says nothing more.
    Silence,
}

pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Sends no more of the body than this.
    pub cut: usize,
    pub then: Then,
    /// Pause after every 64 KB.
    pub pause: Duration,
}

impl Reply {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        let body = body.into();
        let headers = vec![("Content-Length".into(), body.len().to_string())];
        Self {
            status,
            headers,
            body,
            cut: usize::MAX,
            then: Then::Close,
            pause: Duration::ZERO,
        }
    }

    /// Answers a range as a good server does.
    pub fn file(content: &[u8], request: &Request) -> Self {
        match request.from() {
            None => Self::new(200, content),
            Some(from) if from >= content.len() => {
                Self::new(416, "").with("Content-Range", &format!("bytes */{}", content.len()))
            }
            Some(from) => Self::new(206, &content[from..]).with(
                "Content-Range",
                &format!("bytes {from}-{}/{}", content.len() - 1, content.len()),
            ),
        }
    }

    /// Does not say how long it is.
    pub fn chunked(content: &[u8]) -> Self {
        let mut body = Vec::new();
        for chunk in content.chunks(1000) {
            body.extend([format!("{:x}\r\n", chunk.len()).as_bytes(), chunk, b"\r\n"].concat());
        }
        body.extend(b"0\r\n\r\n");
        Self::new(200, body)
            .without_length()
            .with("Transfer-Encoding", "chunked")
    }

    /// Falls silent within the headers.
    pub fn unfinished() -> Self {
        Self::new(200, "")
            .without_length()
            .with("X", "y\r\nX-Unfinished: ")
            .then_silence()
    }

    /// Says that much is to come.
    pub fn claiming(length: u64) -> Self {
        Self::new(200, "")
            .without_length()
            .with("Content-Length", &length.to_string())
    }

    pub fn redirect(to: &str) -> Self {
        Self::new(302, "moved").with("Location", to)
    }

    pub fn with(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn without_length(mut self) -> Self {
        self.headers.retain(|(name, _)| name != "Content-Length");
        self
    }

    pub fn cut_after(mut self, bytes: usize) -> Self {
        self.cut = bytes;
        self
    }

    pub fn then_silence(mut self) -> Self {
        self.then = Then::Silence;
        self
    }

    pub fn slowly(mut self, pause: Duration) -> Self {
        self.pause = pause;
        self
    }
}

type Handler = dyn Fn(usize, &Request) -> Reply + Send + Sync;

pub struct Server {
    address: SocketAddr,
    requests: Arc<Mutex<Vec<Request>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// `handler` gets the number of the request, from 0, and the request.
    pub fn start(handler: impl Fn(usize, &Request) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let handler: Arc<Handler> = Arc::new(handler);
        let thread = {
            let (requests, stop) = (requests.clone(), stop.clone());
            thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    let (requests, stop, handler) = (requests.clone(), stop.clone(), handler.clone());
                    // A client that hangs up early is part of the tests.
                    thread::spawn(move || stream.and_then(|stream| answer(stream, &requests, &stop, &*handler)));
                }
            })
        };
        Self {
            address,
            requests,
            stop,
            thread: Some(thread),
        }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}/{path}", self.address)
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    /// First byte asked for in each request.
    pub fn ranges(&self) -> Vec<Option<usize>> {
        self.requests().iter().map(Request::from).collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the listener.
        let _ = TcpStream::connect(self.address);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn answer(
    stream: TcpStream,
    requests: &Mutex<Vec<Request>>,
    stop: &AtomicBool,
    handler: &Handler,
) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    let path = first.split(' ').nth(1).unwrap_or_default().to_owned();
    let mut headers = Vec::new();
    for line in lines {
        match line?.split_once(':') {
            Some((name, value)) => headers.push((name.to_ascii_lowercase(), value.trim().to_owned())),
            None => break,
        }
    }
    let request = Request { path, headers };
    let number = {
        let mut requests = requests.lock().unwrap();
        requests.push(request.clone());
        requests.len() - 1
    };
    let reply = handler(number, &request);
    let mut stream = stream;
    let mut head = format!("HTTP/1.1 {} Test\r\nConnection: close\r\n", reply.status);
    for (name, value) in &reply.headers {
        head += &format!("{name}: {value}\r\n");
    }
    stream.write_all((head + "\r\n").as_bytes())?;
    for chunk in reply.body[..reply.cut.min(reply.body.len())].chunks(64 * 1024) {
        stream.write_all(chunk)?;
        thread::sleep(reply.pause);
    }
    if matches!(reply.then, Then::Silence) {
        while !stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(20));
        }
    }
    Ok(())
}
