//! What `oc-runner.exe` writes while it works: one JSON object per line.
//!
//! The file lies in the tree, where the installer can change it. So it only answers questions about this very tree, its size
//! is limited, and lines that make no sense are ignored.

use oc_bottles::safe_fs;
use serde::Deserialize;
use std::{
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
};

const LIMIT: u64 = 10 << 20;
/// How long only installed programs must have been running, in milliseconds.
const LAUNCHED_FOR: u64 = 3_000;
/// How long after an installer with windows a program may still appear, in milliseconds. "Launch now" often asks the desktop
/// to start it, so that it has no administrator's rights, and does not wait for it.
const LAUNCHED_WITHIN: u64 = 3_000;

#[derive(Deserialize)]
struct Line {
    #[serde(default)]
    t: u64,
    ev: String,
    mark: Option<String>,
    code: Option<u32>,
    #[serde(default)]
    main: bool,
    error: Option<u32>,
    #[serde(default)]
    procs: Vec<Process>,
}
#[derive(Deserialize)]
struct Process {
    #[serde(default)]
    image: String,
}

/// What the report says so far.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    /// Exit code of the command itself.
    pub exit: Option<u32>,
    /// It could not be started: the Windows error.
    pub not_started: Option<u32>,
    /// The command and everything it started have ended, except helpers of the engine.
    pub ended: bool,
    /// The programs that go on, once there have been nothing but installed programs for some time.
    pub launched: Vec<String>,
    /// What the runner has left in the registry before it said the last of this.
    pub mark: Option<String>,
    since: Option<u64>,
    /// Since when only helpers of the engine are left.
    idle_since: Option<u64>,
    /// How long that has to last until nothing more is expected.
    patience: u64,
}

impl Facts {
    fn take(&mut self, line: &[u8], is_installed: &dyn Fn(&str) -> bool) {
        let Ok(line) = serde_json::from_slice::<Line>(line) else {
            return;
        };
        if line.mark.is_some() {
            self.mark = line.mark;
        }
        match line.ev.as_str() {
            "exit" if line.main => self.exit = line.code.or(self.exit),
            "failed" => self.not_started = line.error.or(Some(0)),
            "end" => {
                self.exit = line.code.or(self.exit);
                self.ended = true;
                self.launched.clear();
            }
            "alive" => {
                let mut images: Vec<String> = line.procs.into_iter().map(|p| p.image).collect();
                images.retain(|image| !is_background(image));
                // The engine's desktop stays for some seconds more.
                if images.is_empty() && self.exit.is_some() {
                    let since = *self.idle_since.get_or_insert(line.t);
                    self.ended |= line.t.saturating_sub(since) >= self.patience;
                } else {
                    self.idle_since = None;
                }
                if images.is_empty() || !images.iter().all(|image| is_installed(image)) {
                    self.since = None;
                    self.launched.clear();
                } else {
                    let since = *self.since.get_or_insert(line.t);
                    if line.t.saturating_sub(since) >= LAUNCHED_FOR {
                        self.launched = images;
                    }
                }
            }
            _ => {}
        }
    }
}

/// The engine's own helpers. Whichever program first needs a desktop starts one, so it counts as a child of the installer,
/// and it goes on for a while after the last window. Nothing is lost when it is stopped.
fn is_background(image: &str) -> bool {
    const HELPERS: [&str; 7] = [
        "explorer.exe",
        "conhost.exe",
        "winemenubuilder.exe",
        "services.exe",
        "svchost.exe",
        "rpcss.exe",
        "winedevice.exe",
    ];
    let image = image.to_lowercase();
    let folders = [r"c:\windows\system32\", r"c:\windows\syswow64\", r"c:\windows\"];
    let name = folders.iter().find_map(|folder| image.strip_prefix(folder));
    name.is_some_and(|name| HELPERS.contains(&name))
}

/// Reads a report while it is written.
pub(crate) struct Tail {
    path: PathBuf,
    read: u64,
    /// The start of a line whose end is not there yet.
    rest: Vec<u8>,
    pub facts: Facts,
}

impl Tail {
    /// `silent`: the command has no windows, so nobody can press "Launch now" in it.
    pub fn new(path: PathBuf, silent: bool) -> Self {
        Self {
            path,
            read: 0,
            rest: Vec::new(),
            facts: Facts {
                patience: if silent { 0 } else { LAUNCHED_WITHIN },
                ..Facts::default()
            },
        }
    }

    /// Takes in what is new. A report that is not there yet, or cannot be read, says nothing.
    pub fn follow(&mut self, is_installed: &dyn Fn(&str) -> bool) {
        let Ok(mut file) = safe_fs::open_read(&self.path) else {
            return;
        };
        let new = file
            .seek(SeekFrom::Start(self.read))
            .and_then(|_| file.take(LIMIT.saturating_sub(self.read)).read_to_end(&mut self.rest));
        let Ok(new) = new else { return };
        self.read += new as u64;
        let complete = self.rest.iter().rposition(|b| *b == b'\n').map_or(0, |at| at + 1);
        for line in self.rest[..complete].split(|b| *b == b'\n') {
            self.facts.take(line, is_installed);
        }
        self.rest.drain(..complete);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn facts(lines: &str) -> Facts {
        let mut facts = Facts::default();
        for line in lines.lines() {
            facts.take(line.as_bytes(), &|image| image.starts_with("C:\\P"));
        }
        facts
    }

    #[test]
    fn a_whole_run() {
        let text = r#"{"t":0,"ev":"start","pid":240,"image":"C:\\opencross\\setup.exe"}
{"t":367,"ev":"new","pid":252,"image":"C:\\users\\user\\AppData\\Local\\Temp\\is-1.tmp"}
not json
{"ev":7}
{"t":380,"ev":"exit","pid":252,"code":7,"main":false}
{"t":385,"ev":"exit","pid":240,"code":3010,"main":true}
{"t":2901,"ev":"end","code":3010}"#;
        let f = facts(text);
        assert_eq!((f.exit, f.ended, f.not_started), (Some(3010), true, None));
        assert_eq!(facts(r#"{"t":0,"ev":"failed","error":740}"#).not_started, Some(740));
        assert_eq!(facts("").exit, None);
    }

    #[test]
    fn only_installed_programs_for_three_seconds() {
        let alive = |t: u64, images: &[&str]| {
            let procs: Vec<String> = images.iter().map(|i| format!(r#"{{"pid":1,"image":"{i}"}}"#)).collect();
            format!(r#"{{"t":{t},"ev":"alive","procs":[{}]}}"#, procs.join(",")) + "\n"
        };
        let (app, temp) = (r"C:\\P\\a.exe", r"C:\\T\\x.tmp");
        let short = alive(1000, &[app]) + &alive(2000, &[app]) + &alive(3999, &[app]);
        assert!(facts(&short).launched.is_empty());
        assert_eq!(
            facts(&(short.clone() + &alive(4000, &[app]))).launched,
            ["C:\\P\\a.exe"]
        );
        assert!(
            facts(&(short.clone() + &alive(4000, &[app, temp]) + &alive(5000, &[app])))
                .launched
                .is_empty()
        );
        assert!(facts(&(short + &alive(4000, &[""]))).launched.is_empty());
        assert!(facts(&(alive(0, &[]) + &alive(9000, &[]))).launched.is_empty());

        // The real engine's desktop is always among them.
        let desktop = r"C:\\windows\\system32\\explorer.exe";
        let both = alive(1000, &[desktop, app]) + &alive(4000, &[desktop, app]);
        assert_eq!(facts(&both).launched, ["C:\\P\\a.exe"]);
        assert!(
            facts(&(alive(0, &[desktop]) + &alive(9000, &[desktop])))
                .launched
                .is_empty()
        );
        assert!(!is_background(r"C:\Program Files\explorer.exe"));

        // Nothing else is left, so nobody has to wait for it. One without a readable name may still be at work.
        let done = "{\"t\":5,\"ev\":\"exit\",\"code\":5,\"main\":true}\n".to_owned();
        assert!(facts(&(done.clone() + &alive(1000, &[desktop]))).ended);
        for busy in [&[desktop, ""][..], &[desktop, temp], &[app]] {
            assert!(!facts(&(done.clone() + &alive(1000, busy))).ended, "{busy:?}");
        }
        assert!(!facts(&alive(1000, &[desktop])).ended);

        // A person may have pressed "Launch now", and the desktop needs a moment to start the program.
        let visible = |lines: &str| {
            let mut tail = Tail::new(PathBuf::new(), false);
            for line in lines.lines() {
                tail.facts.take(line.as_bytes(), &|image| image.starts_with("C:\\P"));
            }
            tail.facts
        };
        let idle = done.clone() + &alive(1000, &[desktop]) + &alive(3999, &[desktop]);
        assert!(!visible(&idle).ended);
        assert!(visible(&(idle.clone() + &alive(4000, &[desktop]))).ended);
        let busy = idle + &alive(4000, &[desktop, app]);
        assert!(!visible(&(busy.clone() + &alive(5000, &[desktop]))).ended);
        assert_eq!(
            visible(&(busy + &alive(7000, &[desktop, app]))).launched,
            ["C:\\P\\a.exe"]
        );
        assert!(!is_background(r"C:\windows\system32\msiexec.exe"));
    }

    #[test]
    fn follows_a_growing_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().canonicalize().unwrap().join("report.jsonl");
        let mut tail = Tail::new(path.clone(), true);
        tail.follow(&|_| true);
        let text = "{\"t\":1,\"ev\":\"exit\",\"code\":5,\"main\":true}\n{\"t\":2,\"ev\":\"end\",\"code\":5}\n";
        for end in [10, 41, 50, text.len()] {
            std::fs::write(&path, &text[..end]).unwrap();
            tail.follow(&|_| true);
            assert_eq!(tail.facts.ended, end == text.len());
            assert_eq!(tail.facts.exit, (end > 40).then_some(5), "{end}");
        }
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", &path).unwrap();
        tail.follow(&|_| true);
    }

    proptest! {
        #[test]
        fn any_bytes(bytes in any::<Vec<u8>>()) {
            Facts::default().take(&bytes, &|_| true);
        }
    }
}
