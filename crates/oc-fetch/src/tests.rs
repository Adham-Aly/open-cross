mod import;
mod server;
mod together;

use super::*;
use server::{Reply, Server};
use std::sync::Mutex;
use tempfile::TempDir;

const NAME: &str = "tool setup.exe";
const MB: usize = 1024 * 1024;
/// Long enough for a busy Mac; tests that wait for a time-out set their own.
const PATIENT: Duration = Duration::from_secs(20);

struct Place {
    layout: Layout,
    archive: Archive,
    _folder: TempDir,
}

impl Place {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let layout = Layout::inside(folder.path());
        Self {
            archive: archive(&layout),
            layout,
            _folder: folder,
        }
    }

    fn part(&self, d: &Download) -> PathBuf {
        self.layout.archive(&d.sha256, &format!("{NAME}.part"))
    }

    /// As a run that was killed leaves it.
    fn leave_part(&self, d: &Download, content: &[u8], etag: Option<&str>) {
        let mut part = Partial::open(&self.part(d), &mut |_| Ok(())).ok().unwrap();
        part.start(etag).unwrap();
        part.write(content).unwrap();
    }

    fn fetch(&self, d: &Download) -> Result<PathBuf> {
        self.archive.fetch(d, &Seen::default(), &CancelToken::default())
    }

    /// Fetches it and reads it from the archive.
    #[track_caller]
    fn content(&self, d: &Download) -> Vec<u8> {
        fs::read(self.fetch(d).unwrap()).unwrap()
    }

    /// Every file in the archive.
    fn files(&self) -> Vec<String> {
        let mut names = Vec::new();
        for folder in fs::read_dir(self.layout.downloads()).into_iter().flatten() {
            for file in fs::read_dir(folder.unwrap().path()).unwrap() {
                names.push(file.unwrap().file_name().into_string().unwrap());
            }
        }
        names
    }
}

fn archive(layout: &Layout) -> Archive {
    let timing = Timing {
        connect: PATIENT,
        silence: PATIENT,
        pause: Duration::from_millis(10),
    };
    Archive {
        layout: layout.clone(),
        timing,
        https_only: false,
        offline: false,
    }
}

#[derive(Default)]
struct Seen(Mutex<Vec<(Step, u64, Option<u64>)>>);

impl Progress for Seen {
    fn report(&self, step: Step, done: u64, total: Option<u64>) {
        self.0.lock().unwrap().push((step, done, total));
    }
}

/// Bytes without a pattern that a shifted copy would also have.
fn content(len: usize) -> Vec<u8> {
    let mut x = 0x9e37_79b9_7f4a_7c15_u64;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn sha256(content: &[u8]) -> String {
    hex(Sha256::new_with_prefix(content))
}

/// Serves this content, as `change` alters each reply: it gets the number of the request, from 0.
fn serving(content: &[u8], change: impl Fn(usize, Reply) -> Reply + Send + Sync + 'static) -> Server {
    let content = content.to_vec();
    Server::start(move |n, request| change(n, Reply::file(&content, request)))
}

/// The same for every request.
fn serving_well(content: &[u8]) -> Server {
    serving(content, |_, reply| reply)
}

fn download(url: String, content: &[u8]) -> Download {
    Download {
        url,
        file_name: NAME.into(),
        sha256: sha256(content),
        size: content.len() as u64,
    }
}

fn unknown(url: String) -> Download {
    Download {
        url,
        file_name: NAME.into(),
        sha256: String::new(),
        size: 0,
    }
}

fn code(result: Result<PathBuf>) -> Code {
    let e = result.expect_err("an error");
    if e.code != Code::Cancelled && e.code != Code::Internal {
        assert!(e.params.contains_key("name"), "{e}");
    }
    e.code
}

fn attribute(path: &Path, name: &str) -> Option<usize> {
    rustix::fs::getxattr(path, name, &mut [0; 1024][..]).ok()
}

#[test]
fn downloads_once_and_reports_progress() {
    let data = content(3 * MB);
    let server = serving(&data, |_, reply| reply.slowly(Duration::from_millis(10)));
    let place = Place::new();
    let d = download(server.url("file"), &data);
    let seen = Seen::default();

    let path = place.archive.fetch(&d, &seen, &CancelToken::default()).unwrap();
    assert_eq!(path, place.layout.archive(&d.sha256, NAME));
    assert_eq!(fs::read(&path).unwrap(), data);
    assert_eq!(place.files(), [NAME]);

    let seen = seen.0.into_inner().unwrap();
    let size = Some(data.len() as u64);
    assert_eq!(seen.first(), Some(&(Step::Downloading, 0, size)));
    assert_eq!(seen.last(), Some(&(Step::Downloading, data.len() as u64, size)));
    assert!(seen.is_sorted_by_key(|(_, done, _)| *done), "{seen:?}");
    assert!((3..100).contains(&seen.len()), "{} reports", seen.len());

    assert_eq!(place.fetch(&d).unwrap(), path);
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "the second call uses the archive");
    let agent = requests[0].header("user-agent").unwrap().to_lowercase();
    assert!(!agent.contains("cross") && !agent.contains("ureq"), "{agent}");
}

#[test]
fn replaces_a_damaged_archive_file() {
    let data = content(1000);
    let server = serving_well(&data);
    let place = Place::new();
    let d = download(server.url("file"), &data);
    let path = place.fetch(&d).unwrap();
    let mut damaged = data.clone();
    damaged[500] ^= 1;
    for wrong in [&damaged[..], &data[..999]] {
        fs::write(&path, wrong).unwrap();
        assert_eq!(place.fetch(&d).unwrap(), path);
        assert_eq!(fs::read(&path).unwrap(), data);
    }
}

#[test]
fn hash_may_be_upper_case_and_size_unknown() {
    let data = content(1000);
    let server = serving_well(&data);
    let place = Place::new();
    let mut d = download(server.url("file"), &data);
    d.size = 0;
    let expected = place.layout.archive(&d.sha256, NAME);
    d.sha256 = d.sha256.to_uppercase();
    assert_eq!(place.fetch(&d).unwrap(), expected);
}

#[test]
fn continues_after_a_cut_connection() {
    let data = content(3 * MB);
    let server = serving(&data, |n, reply| {
        let reply = reply.with("ETag", "\"one\"");
        if n < 2 { reply.cut_after(MB) } else { reply }
    });
    let place = Place::new();
    let d = download(server.url("file"), &data);
    assert_eq!(place.content(&d), data);
    assert_eq!(server.ranges(), [None, Some(MB), Some(2 * MB)]);
    assert_eq!(server.requests()[1].header("if-range"), Some("\"one\""));
}

/// More cuts than there are retries: they do not count while the download gets on.
#[test]
fn survives_a_connection_that_keeps_breaking() {
    let data = content(8 * MB);
    let server = serving(&data, |_, reply| reply.cut_after(MB));
    let place = Place::new();
    let d = download(server.url("file"), &data);
    assert_eq!(place.content(&d), data);
    assert_eq!(server.requests().len(), 8);
}

/// What an earlier run left is of another version, and the connection keeps breaking after the new start as well.
#[test]
fn starts_over_with_the_same_patience() {
    let data = content(8 * MB);
    let server = serving(&data, |_, reply| reply.cut_after(MB));
    let place = Place::new();
    let d = download(server.url("file"), &data);
    place.leave_part(&d, &content(7 * MB + 1)[1..], None);
    assert_eq!(place.content(&d), data);
    assert_eq!(server.requests().len(), 1 + 8);
}

#[test]
fn gives_up_when_nothing_gets_on() {
    let data = content(3 * MB);
    let served = data.clone();
    let server = Server::start(move |_, _| Reply::new(200, &served[..]).cut_after(2 * MB));
    let place = Place::new();
    let d = download(server.url("file"), &data);
    assert_eq!(code(place.fetch(&d)), Code::DownloadFailed);
    // The first cut came after progress and is not counted.
    assert_eq!(server.requests().len(), 1 + RETRIES as usize);
    assert_eq!(
        fs::metadata(place.part(&d)).unwrap().len(),
        2 * MB as u64,
        "what was downloaded is kept"
    );
}

#[test]
fn starts_over_when_the_server_knows_no_ranges() {
    let data = content(2 * MB);
    let served = data.clone();
    let server = Server::start(move |n, _| Reply::new(200, &served[..]).cut_after(if n == 0 { MB } else { 2 * MB }));
    let place = Place::new();
    let d = download(server.url("file"), &data);
    assert_eq!(place.content(&d), data);
    assert_eq!(server.ranges(), [None, Some(MB)]);
}

#[test]
fn starts_over_when_the_server_sends_another_range() {
    let data = content(2 * MB);
    let served = data.clone();
    let server = Server::start(move |n, r| match n {
        0 => Reply::file(&served, r).cut_after(MB),
        1 => Reply::new(206, &served[10..]).with("Content-Range", "bytes 10-2097151/2097152"),
        _ => Reply::file(&served, r),
    });
    let place = Place::new();
    let d = download(server.url("file"), &data);
    assert_eq!(place.content(&d), data);
    assert_eq!(server.ranges(), [None, Some(MB), None]);
}

#[test]
fn uses_what_an_earlier_run_left() {
    let data = content(2 * MB);
    let server = serving_well(&data);
    let longer = [&data[..], b"x"].concat();
    let mut damaged = data.clone();
    damaged[7] ^= 1;
    /// What is there, whether the size is known, and the requests that follow.
    type Case<'a> = (&'a [u8], bool, &'a [Option<usize>]);
    let cases: [Case<'_>; 9] = [
        (&data[..MB], true, &[Some(MB)]),
        (&data[..MB], false, &[Some(MB)]),
        (&data, true, &[]),
        (&data, false, &[Some(2 * MB)]),
        (&damaged[..MB], true, &[Some(MB), None]),
        (&damaged, true, &[None]),
        (&longer, true, &[None]),
        (&longer, false, &[Some(2 * MB + 1), None]),
        (b"", true, &[None]),
    ];
    for (i, (left, size_known, requests)) in cases.into_iter().enumerate() {
        let place = Place::new();
        let mut d = download(server.url("file"), &data);
        if !size_known {
            d.size = 0;
        }
        place.leave_part(&d, left, None);
        let before = server.requests().len();
        assert_eq!(place.content(&d), data, "case {i}");
        assert_eq!(&server.ranges()[before..], requests, "case {i}");
        assert_eq!(place.files(), [NAME], "case {i}");
    }
}

#[test]
fn asks_whether_the_file_is_still_the_same() {
    let data = content(2 * MB);
    let served = data.clone();
    // The server has a new version, so it answers with all of it.
    let server = Server::start(move |_, _| Reply::new(200, &served[..]).with("ETag", "\"new\""));
    let place = Place::new();
    let d = download(server.url("file"), &data);
    place.leave_part(&d, &content(MB)[1..], Some("\"old\""));
    let path = place.fetch(&d).unwrap();
    assert_eq!(fs::read(&path).unwrap(), data);
    assert_eq!(server.requests()[0].header("if-range"), Some("\"old\""));
    assert_eq!(attribute(&path, "etag"), None, "the archive keeps no trace of it");
}

#[test]
fn a_weak_etag_is_not_used() {
    let data = content(2 * MB);
    let server = serving(&data, |n, reply| {
        let reply = reply.with("ETag", "W/\"one\"");
        if n == 0 { reply.cut_after(MB) } else { reply }
    });
    let place = Place::new();
    place.fetch(&download(server.url("file"), &data)).unwrap();
    assert_eq!(server.requests()[1].from(), Some(MB));
    assert_eq!(server.requests()[1].header("if-range"), None);
}

#[test]
fn refuses_another_file() {
    let data = content(MB);
    let mut other = data.clone();
    other[MB - 1] ^= 1;
    let longer = [&data[..], b"x"].concat();
    for (body, says_its_length) in [
        (&other[..], true),
        (&other[..1000], true),
        (&longer, true),
        (&longer, false),
    ] {
        let body = body.to_vec();
        let server = Server::start(move |_, _| {
            if says_its_length {
                Reply::new(200, &body[..])
            } else {
                Reply::chunked(&body)
            }
        });
        let place = Place::new();
        assert_eq!(
            code(place.fetch(&download(server.url("file"), &data))),
            Code::HashMismatch
        );
        assert_eq!(server.requests().len(), 1, "it is not asked for again");
        assert!(place.files().is_empty(), "nothing is left: {:?}", place.files());
    }
}

/// The part from an earlier run and the new file are both wrong: one more try, not an endless loop.
#[test]
fn refuses_another_file_after_resuming() {
    let data = content(2 * MB);
    let mut other = data.clone();
    other[2 * MB - 1] ^= 1;
    let server = Server::start(move |_, r| Reply::file(&other, r).cut_after(MB + 10));
    let place = Place::new();
    let d = download(server.url("file"), &data);
    place.leave_part(&d, &data[..MB], None);
    assert_eq!(code(place.fetch(&d)), Code::HashMismatch);
    assert_eq!(server.ranges(), [Some(MB), None, Some(MB + 10)]);
    assert!(place.files().is_empty());
}

#[test]
fn accepts_a_chunked_response() {
    let data = content(3000);
    let served = data.clone();
    let server = Server::start(move |n, _| {
        let reply = Reply::chunked(&served);
        if n == 0 { reply.cut_after(1500) } else { reply }
    });
    let place = Place::new();
    let path = place.fetch(&unknown(server.url("file"))).unwrap();
    assert_eq!(fs::read(path).unwrap(), data);
    assert_eq!(server.ranges(), [None, None]);
}

#[test]
fn follows_redirects() {
    let data = content(2 * MB);
    let served = data.clone();
    let server = Server::start(move |n, r| match r.path.as_str() {
        "/file" => Reply::file(&served, r).cut_after(if n < 6 { MB } else { usize::MAX }),
        "/5" => Reply::redirect("/file"),
        path => Reply::redirect(&format!("/{}", path[1..].parse::<u32>().unwrap() + 1)),
    });
    let place = Place::new();
    let d = download(server.url("1"), &data);
    assert_eq!(place.content(&d), data);
    let requests = server.requests();
    assert_eq!(requests.len(), 12, "five redirects, and all again after the cut");
    assert_eq!(requests[11].from(), Some(MB), "the range survives redirects");
}

#[test]
fn stops_a_redirect_loop() {
    let server = Server::start(|_, _| Reply::redirect("/file"));
    let place = Place::new();
    assert_eq!(
        code(place.fetch(&download(server.url("file"), b"data"))),
        Code::DownloadFailed
    );
    assert_eq!(server.requests().len(), 6);
}

#[test]
fn only_https_outside_tests() {
    let server = Server::start(|_, _| Reply::new(200, "data"));
    let place = Place::new();
    let archive = Archive::new(&place.layout);
    for url in [
        server.url("file"),
        "ftp://example.invalid/file".into(),
        "file:///etc/hosts".into(),
        "nonsense".into(),
    ] {
        let result = archive.fetch(&download(url, b"data"), &Seen::default(), &CancelToken::default());
        assert_eq!(code(result), Code::DownloadFailed);
    }
    assert!(server.requests().is_empty());
}

#[test]
fn final_answers_are_not_asked_for_again() {
    for status in [401, 403, 404, 410, 501] {
        let server = Server::start(move |_, _| Reply::new(status, "<html>no</html>"));
        let place = Place::new();
        assert_eq!(
            code(place.fetch(&download(server.url("file"), b"data"))),
            Code::DownloadFailed
        );
        assert!(place.files().is_empty(), "no empty file is left");
        assert_eq!(server.requests().len(), 1, "{status}");
    }
}

#[test]
fn passing_trouble_is_tried_again() {
    for status in [408, 429, 500, 502, 503, 504] {
        let server = serving(
            b"data",
            move |n, reply| if n < 2 { Reply::new(status, "later") } else { reply },
        );
        let place = Place::new();
        assert_eq!(place.content(&download(server.url("file"), b"data")), b"data");
        assert_eq!(server.requests().len(), 3, "{status}");
    }
    let server = Server::start(|_, _| Reply::new(500, "never"));
    let place = Place::new();
    assert_eq!(
        code(place.fetch(&download(server.url("file"), b"data"))),
        Code::DownloadFailed
    );
    assert_eq!(server.requests().len(), 1 + RETRIES as usize);
}

#[test]
fn no_connection() {
    // Nobody listens on the port of a server that is gone.
    let url = Server::start(|_, _| Reply::new(200, "")).url("file");
    let place = Place::new();
    assert_eq!(code(place.fetch(&download(url, b"data"))), Code::DownloadFailed);
}

#[test]
fn a_dead_connection_ends() {
    let data = content(2 * MB);
    let served = data.clone();
    // Silent before the answer is complete, then silent in the middle of the file.
    let server = Server::start(move |n, r| match n {
        0 => Reply::unfinished(),
        1 => Reply::file(&served, r).cut_after(MB).then_silence(),
        _ => Reply::file(&served, r),
    });
    let mut place = Place::new();
    place.archive.timing.silence = Duration::from_millis(500);
    let d = download(server.url("file"), &data);
    assert_eq!(place.content(&d), data);
    assert_eq!(server.ranges().last(), Some(&Some(MB)));
}

#[test]
fn a_file_without_known_hash_is_always_fetched_anew() {
    let server = Server::start(|n, _| {
        let reply = Reply::new(200, format!("version {}", n / 2));
        if n % 2 == 0 { reply.cut_after(3) } else { reply }
    });
    let place = Place::new();
    let d = unknown(server.url("file"));
    for n in 0..2 {
        let expected = format!("version {n}");
        let path = place.fetch(&d).unwrap();
        assert_eq!(path, place.layout.archive(&sha256(expected.as_bytes()), NAME));
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }
    assert_eq!(server.ranges(), [None; 4], "pieces are never put together");
    assert_eq!(place.files(), [NAME, NAME]);
}

#[test]
fn a_file_without_known_hash_must_be_complete() {
    let endless = Server::start(|_, _| Reply::new(200, "data").without_length());
    let empty = Server::start(|_, _| Reply::new(200, ""));
    let huge = Server::start(|_, _| Reply::claiming(99_999_999_999_999_999));
    for (server, expected) in [
        (&endless, Code::DownloadFailed),
        (&empty, Code::DownloadFailed),
        (&huge, Code::DiskFull),
    ] {
        let place = Place::new();
        assert_eq!(code(place.fetch(&unknown(server.url("file")))), expected);
    }
}

#[test]
fn asks_for_space_first() {
    let server = Server::start(|_, _| Reply::claiming(99_999_999_999_999_999));
    let place = Place::new();
    let mut d = download(server.url("file"), b"data");
    d.size = 99_999_999_999_999_999;
    let e = place.fetch(&d).unwrap_err();
    assert_eq!(e.code, Code::DiskFull);
    assert_eq!(
        (e.params["name"].as_str(), e.params["need"].as_str()),
        (NAME, "100000\u{a0}TB")
    );
    assert!(e.params.contains_key("free"));
}

#[test]
fn a_full_disk_never_needs_nothing() {
    let place = Place::new();
    let mut d = download("https://example.invalid/".into(), b"data");
    for (size, need) in [(2_000_000, Some("2\u{a0}MB")), (0, None)] {
        d.size = size;
        let e = Wanted::new(&d)
            .unwrap()
            .io_error("write", &place.layout.support, io::ErrorKind::StorageFull.into());
        assert_eq!(e.code, Code::DiskFull);
        assert_eq!(e.params.get("need").map(String::as_str), need);
        assert!(e.params.contains_key("free"));
    }
}

#[test]
fn refuses_senseless_downloads() {
    let place = Place::new();
    let good = download("https://example.invalid/".into(), b"data");
    for name in ["", ".", "..", "a/b", "/a", "a/", "../a", "a\0b"] {
        assert_eq!(
            code(place.fetch(&Download {
                file_name: name.into(),
                ..good.clone()
            })),
            Code::Internal,
            "{name:?}"
        );
    }
    for sha256 in [
        "12",
        "../../../../../../../../../../../../../../../../../../../../../..",
        &"g".repeat(64),
    ] {
        assert_eq!(
            code(place.fetch(&Download {
                sha256: sha256.into(),
                ..good.clone()
            })),
            Code::Internal,
            "{sha256}"
        );
    }
    assert!(!place.layout.support.exists());
}

/// As for somebody without a connection: what was downloaded before is still there.
#[test]
fn without_the_internet_only_the_archive_helps() {
    let server = Server::start(|_, request| Reply::file(b"data", request));
    let mut place = Place::new();
    let d = download(server.url("/x"), b"data");
    place.archive.offline = true;
    let refused = place.fetch(&d).unwrap_err();
    assert_eq!(
        (refused.code, refused.params["name"].as_str()),
        (Code::DownloadFailed, NAME)
    );
    place.archive.offline = false;
    place.fetch(&d).unwrap();
    place.archive.offline = true;
    assert_eq!(place.content(&d), b"data");
}
