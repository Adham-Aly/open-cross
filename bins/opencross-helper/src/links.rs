//! Web links: a Windows program asks for one from inside its sandbox, the watcher outside asks the person and opens it.

use oc_bottles::{files, safe_fs};
use oc_model::*;
use rustix::fs::{FlockOperation, flock};
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use url::Url;

const ADDRESS_LIMIT: usize = 4096;
const LINKS_PER_MINUTE: usize = 5;
const MINUTE: Duration = Duration::from_secs(60);
const PAUSE: Duration = Duration::from_millis(250);

/// Accepts one line with a web address. Everything else a program may have written gives None.
fn web_address(bytes: &[u8]) -> Option<Url> {
    if bytes.len() > ADDRESS_LIMIT {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let line = text.strip_suffix('\n').unwrap_or(text);
    // The parser drops line breaks and tabs without a word.
    if line.contains(char::is_control) {
        return None;
    }
    Url::parse(line)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
}

/// The inside half. Writes a request file; the name appears only when the content is complete.
pub fn request(folder: &Path, address: &str) -> Result<()> {
    web_address(address.as_bytes()).ok_or_else(|| OcError::new(Code::BadData, "not a web address"))?;
    let failed = |e| OcError::new(Code::Internal, "cannot leave a request").caused_by(e);
    let name = folder.join(uuid::Uuid::new_v4().to_string());
    let part = name.with_extension("part");
    File::create_new(&part)
        .and_then(|mut f| f.write_all(address.as_bytes()))
        .and_then(|()| fs::rename(&part, name.with_extension("txt")))
        .map_err(failed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Open,
    Always,
    No,
}

/// What reaches the person and the Mac. A trait so that tests do neither.
pub trait Desk: Send {
    /// Waits for the answer.
    fn ask(&mut self, program: &str, url: &Url) -> Answer;
    fn open(&mut self, url: &Url) -> std::io::Result<()>;
}

/// The outside half, for one bottle.
pub struct Links<D> {
    requests: PathBuf,
    /// `<bottle>/links`: one word, `ask`, `always` or `never`.
    setting: PathBuf,
    program: String,
    desk: D,
    recent: VecDeque<Instant>,
}

impl<D: Desk> Links<D> {
    pub fn new(requests: PathBuf, setting: PathBuf, program: String, desk: D) -> Self {
        Self {
            requests,
            setting,
            program,
            desk,
            recent: VecDeque::new(),
        }
    }

    /// Until `finished`, and then once more: a program may ask for a link with its last breath.
    pub fn serve(&mut self, finished: &AtomicBool) {
        // Several watchers may look after one bottle. Whoever holds this lock is the one that asks.
        let folder = match File::open(&self.requests) {
            Ok(folder) => folder,
            Err(e) => return tracing::error!("links are off: {e}"),
        };
        let mut ours = false;
        loop {
            let last = finished.load(Ordering::SeqCst);
            ours = ours || flock(&folder, FlockOperation::NonBlockingLockExclusive).is_ok();
            if ours {
                self.answer_all();
            }
            if last {
                return;
            }
            std::thread::sleep(PAUSE);
        }
    }

    fn answer_all(&mut self) {
        match safe_fs::list(&self.requests) {
            Ok(entries) => entries
                .iter()
                .filter(|(name, _)| name.ends_with(".txt"))
                .for_each(|(name, _)| self.answer(&self.requests.join(name))),
            Err(e) => tracing::warn!("cannot look for link requests: {e}"),
        }
    }

    fn answer(&mut self, path: &Path) {
        let claimed = path.with_extension("claimed");
        if safe_fs::rename(path, &claimed).is_err() {
            return;
        }
        let url = read_request(&claimed);
        if let Err(e) = safe_fs::remove_tree(&claimed) {
            tracing::warn!("cannot remove a link request: {e}");
        }
        match url {
            Ok(url) if self.may_go_on() => self.decide(&url),
            Ok(_) => {}
            Err(e) => tracing::warn!("a link request was refused: {e}"),
        }
    }

    fn may_go_on(&mut self) -> bool {
        while self.recent.front().is_some_and(|t| t.elapsed() >= MINUTE) {
            self.recent.pop_front();
        }
        let free = self.recent.len() < LINKS_PER_MINUTE;
        if free {
            self.recent.push_back(Instant::now());
            if self.recent.len() == LINKS_PER_MINUTE {
                tracing::warn!("{} links in a minute: more are ignored for now", LINKS_PER_MINUTE);
            }
        }
        free
    }

    fn decide(&mut self, url: &Url) {
        // Read each time: the person may change it in the app.
        let setting = fs::read_to_string(&self.setting).unwrap_or_default();
        let answer = match setting.trim() {
            "always" => Answer::Always,
            "never" => Answer::No,
            _ => {
                let answer = self.desk.ask(&self.program, url);
                if answer == Answer::Always
                    && let Err(e) = files::write_text(&self.setting, "always\n")
                {
                    tracing::warn!("cannot remember the answer about links: {e}");
                }
                answer
            }
        };
        if answer == Answer::No {
            return;
        }
        if let Err(e) = self.desk.open(url) {
            tracing::error!("cannot open a link: {e}");
        }
    }
}

fn read_request(path: &Path) -> Result<Url> {
    web_address(&safe_fs::read(path, ADDRESS_LIMIT as u64)?)
        .ok_or_else(|| OcError::new(Code::BadData, "not a web address"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[derive(Default)]
    struct Paper {
        answers: VecDeque<Answer>,
        asked: Vec<String>,
        opened: Vec<String>,
    }
    impl Desk for Paper {
        fn ask(&mut self, program: &str, url: &Url) -> Answer {
            self.asked.push(format!("{program} {url}"));
            self.answers.pop_front().expect("one question too many")
        }
        fn open(&mut self, url: &Url) -> std::io::Result<()> {
            self.opened.push(url.to_string());
            Ok(())
        }
    }

    fn links(answers: &[Answer]) -> (tempfile::TempDir, Links<Paper>) {
        let dir = tempfile::tempdir().unwrap();
        // The helpers for untrusted folders want real paths.
        let root = dir.path().canonicalize().unwrap();
        let requests = root.join("requests");
        fs::create_dir(&requests).unwrap();
        let desk = Paper {
            answers: answers.iter().copied().collect(),
            ..Paper::default()
        };
        let links = Links::new(requests, root.join("links"), "Fixture".into(), desk);
        (dir, links)
    }

    fn left(l: &Links<Paper>) -> usize {
        fs::read_dir(&l.requests).unwrap().count()
    }

    #[test]
    fn only_web_addresses_pass() {
        for good in [
            "https://example.org",
            "http://example.org/a?b=c#d",
            "https://example.org/\n",
        ] {
            assert!(web_address(good.as_bytes()).is_some(), "{good}");
        }
        let long = format!("https://example.org/{}", "a".repeat(ADDRESS_LIMIT));
        let bad = [
            "",
            "\n",
            "example.org",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "/bin/sh",
            "-a Calculator",
            "https://",
            "https://example.org\nfile:///x",
            "https://exa\tmple.org",
            "ftp://example.org",
            "tel:123",
            &long,
        ];
        for bad in bad {
            assert!(web_address(bad.as_bytes()).is_none(), "{bad}");
        }
        assert!(web_address(b"https://example.org/\xff").is_none());
    }

    #[test]
    fn asks_and_opens() {
        let (_dir, mut l) = links(&[Answer::Open]);
        request(&l.requests, "https://example.org/a").unwrap();
        l.serve(&AtomicBool::new(true));
        assert_eq!(l.desk.asked, ["Fixture https://example.org/a"]);
        assert_eq!(l.desk.opened, ["https://example.org/a"]);
        assert_eq!(left(&l), 0);
        assert!(!l.setting.exists());
    }

    #[test]
    fn no_opens_nothing_and_asks_again_next_time() {
        let (_dir, mut l) = links(&[Answer::No, Answer::No]);
        for _ in 0..2 {
            request(&l.requests, "https://example.org/").unwrap();
            l.serve(&AtomicBool::new(true));
        }
        assert_eq!(l.desk.asked.len(), 2);
        assert!(l.desk.opened.is_empty());
    }

    #[test]
    fn always_is_remembered_and_never_is_obeyed() {
        let (_dir, mut l) = links(&[Answer::Always]);
        for _ in 0..2 {
            request(&l.requests, "https://example.org/").unwrap();
            l.serve(&AtomicBool::new(true));
        }
        assert_eq!((l.desk.asked.len(), l.desk.opened.len()), (1, 2));
        assert_eq!(fs::read_to_string(&l.setting).unwrap(), "always\n");
        fs::write(&l.setting, "never\n").unwrap();
        request(&l.requests, "https://example.org/").unwrap();
        l.serve(&AtomicBool::new(true));
        assert_eq!((l.desk.asked.len(), l.desk.opened.len(), left(&l)), (1, 2, 0));
    }

    #[test]
    fn a_flood_is_cut_off() {
        let (_dir, mut l) = links(&[]);
        fs::write(&l.setting, "always").unwrap();
        for i in 0..50 {
            request(&l.requests, &format!("https://example.org/{i}")).unwrap();
        }
        l.serve(&AtomicBool::new(true));
        assert_eq!((l.desk.opened.len(), left(&l)), (LINKS_PER_MINUTE, 0));
    }

    #[test]
    fn planted_files_do_no_harm() {
        let (dir, mut l) = links(&[]);
        let secret = dir.path().join("secret");
        fs::write(&secret, "https://example.org/secret").unwrap();
        symlink(&secret, l.requests.join("a.txt")).unwrap();
        symlink(dir.path(), l.requests.join("b.txt")).unwrap();
        fs::create_dir_all(l.requests.join("c.txt/deep")).unwrap();
        fs::write(l.requests.join("d.txt"), [0xff; 10_000]).unwrap();
        let pipe = std::ffi::CString::new(l.requests.join("e.txt").into_os_string().into_encoded_bytes()).unwrap();
        // SAFETY: `pipe` is a valid path.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        l.serve(&AtomicBool::new(true));
        assert!(l.desk.opened.is_empty());
        assert_eq!(left(&l), 0);
        assert!(secret.exists());
    }

    #[test]
    fn one_watcher_answers_at_a_time() {
        let (_dir, mut l) = links(&[]);
        let other = File::open(&l.requests).unwrap();
        flock(&other, FlockOperation::NonBlockingLockExclusive).unwrap();
        fs::write(&l.setting, "always").unwrap();
        request(&l.requests, "https://example.org/").unwrap();
        l.serve(&AtomicBool::new(true));
        assert!(l.desk.opened.is_empty());
        drop(other);
        l.serve(&AtomicBool::new(true));
        assert_eq!(l.desk.opened.len(), 1);
    }
}
