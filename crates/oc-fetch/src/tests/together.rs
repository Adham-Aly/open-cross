//! Cancelling, and several that want the same file at the same time.

use super::*;
use std::{
    process::{Child, Command, Stdio},
    thread,
};

/// Calls the token when the download has got as far as `after`.
struct CancelAt<'a> {
    after: u64,
    token: &'a CancelToken,
    when: Mutex<Option<Instant>>,
}

impl Progress for CancelAt<'_> {
    fn report(&self, _: Step, done: u64, _: Option<u64>) {
        let mut when = self.when.lock().unwrap();
        if done >= self.after && when.is_none() {
            *when = Some(Instant::now());
            self.token.cancel();
        }
    }
}

#[test]
fn cancel_is_quick_and_keeps_what_is_there() {
    let data = content(3 * MB);
    let server = serving(&data, |n, reply| {
        if n == 0 {
            reply.cut_after(MB).slowly(Duration::from_millis(20)).then_silence()
        } else {
            reply
        }
    });
    let place = Place::new();
    let d = download(server.url("file"), &data);
    let token = CancelToken::default();
    let progress = CancelAt {
        after: 1,
        token: &token,
        when: Mutex::new(None),
    };
    assert_eq!(code(place.archive.fetch(&d, &progress, &token)), Code::Cancelled);
    let waited = progress.when.into_inner().unwrap().unwrap().elapsed();
    assert!(waited < Duration::from_secs(1), "{waited:?}");
    let kept = fs::metadata(place.part(&d)).unwrap().len();
    assert!(kept > 0);

    assert_eq!(
        code(place.archive.fetch(&d, &Seen::default(), &token)),
        Code::Cancelled,
        "before anything is asked"
    );
    assert_eq!(server.requests().len(), 1);
    assert_eq!(place.content(&d), data);
    assert_eq!(server.ranges(), [None, Some(kept as usize)]);
}

/// Cancels while the server says nothing at all, while waiting for the next attempt, and while another download of the
/// same file runs.
#[test]
fn cancel_is_quick_while_waiting() {
    let silent = Server::start(|_, _| Reply::unfinished());
    let failing = Server::start(|_, _| Reply::new(500, ""));
    for (server, taken) in [(&silent, false), (&failing, false), (&silent, true)] {
        let mut place = Place::new();
        place.archive.timing.pause = PATIENT;
        let d = download(server.url("file"), b"data");
        let _other = taken.then(|| Partial::open(&place.part(&d), &mut |_| Ok(())).ok().unwrap());
        let token = CancelToken::default();
        let (code, waited) = thread::scope(|scope| {
            let fetch = scope.spawn(|| code(place.archive.fetch(&d, &Seen::default(), &token)));
            thread::sleep(Duration::from_millis(300));
            let start = Instant::now();
            token.cancel();
            (fetch.join().unwrap(), start.elapsed())
        });
        assert_eq!(code, Code::Cancelled);
        assert!(waited < Duration::from_secs(1), "{waited:?}");
    }
}

#[test]
fn threads_share_one_download() {
    let data = content(2 * MB);
    let server = serving(&data, |_, reply| reply.slowly(Duration::from_millis(20)));
    let place = Place::new();
    let d = download(server.url("file"), &data);
    thread::scope(|scope| {
        for _ in 0..4 {
            // Each with an archive of its own, as separate parts of the app have.
            scope.spawn(|| {
                let path = archive(&place.layout)
                    .fetch(&d, &Seen::default(), &CancelToken::default())
                    .unwrap();
                assert_eq!(fs::read(path).unwrap(), data);
            });
        }
    });
    assert_eq!(server.requests().len(), 1);
    assert_eq!(place.files(), [NAME]);
}

/// Not a test of its own: `other_process` runs this one in a second process, which then fetches one file.
#[test]
fn in_another_process() {
    let Ok(request) = std::env::var("OC_FETCH_TEST") else {
        return;
    };
    let [folder, url, sha256, size] = request.split('\n').collect::<Vec<_>>().try_into().unwrap();
    let d = Download {
        url: url.into(),
        file_name: NAME.into(),
        sha256: sha256.into(),
        size: size.parse().unwrap(),
    };
    let layout = Layout::inside(Path::new(folder));
    archive(&layout)
        .fetch(&d, &Seen::default(), &CancelToken::default())
        .unwrap();
}

fn other_process(place: &Place, d: &Download) -> Child {
    let folder = place.layout.support.parent().unwrap().to_str().unwrap();
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::together::in_another_process"])
        .env(
            "OC_FETCH_TEST",
            [folder, &d.url, &d.sha256, &d.size.to_string()].join("\n"),
        )
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

fn wait_for(what: &str, condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < PATIENT, "no {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn processes_share_one_download() {
    let data = content(2 * MB);
    let server = serving(&data, |_, reply| reply.slowly(Duration::from_millis(30)));
    let place = Place::new();
    let d = download(server.url("file"), &data);
    let mut other = other_process(&place, &d);
    wait_for("request", || !server.requests().is_empty());
    assert_eq!(place.content(&d), data);
    assert!(other.wait().unwrap().success());
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn continues_after_the_process_was_killed() {
    let data = content(4 * MB);
    let server = serving(&data, |n, reply| {
        let reply = reply.with("ETag", "\"one\"");
        if n == 0 {
            reply.cut_after(2 * MB).then_silence()
        } else {
            reply
        }
    });
    let place = Place::new();
    let d = download(server.url("file"), &data);
    let mut other = other_process(&place, &d);
    wait_for("part", || {
        fs::metadata(place.part(&d)).is_ok_and(|part| part.len() >= MB as u64)
    });
    other.kill().unwrap();
    other.wait().unwrap();
    let kept = fs::metadata(place.part(&d)).unwrap().len();
    assert_eq!(place.content(&d), data);
    assert_eq!(server.ranges(), [None, Some(kept as usize)]);
    assert_eq!(server.requests()[1].header("if-range"), Some("\"one\""));
}
