//! Does Steam's start go on? Before its own window comes, Steam loads itself anew up to twice, and on the way it can stop for
//! good: the engine may have lost one of its threads, or something nobody knows of.
//!
//! What was measured, in 24 first starts on a Mac with little and with very much other work: the window came after 95 to 293
//! seconds, and in none of these starts did Steam do nothing for 90 seconds. Two more hung, both right after an update, without
//! any work from then on.
//!
//! With the older engine, Steam's web part ended or hung every time, while Steam itself went on working or said so in a message.
//! So there is a second way to tell: once Steam is through with its update, its window was there within 40 seconds, also on the
//! Mac with very much other work.

use oc_bottles::{Store, safe_fs};
use oc_engine::paths::to_mac;
use oc_model::*;
use std::{
    collections::BTreeSet,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};

const CLIENT: &str = "steam.exe";
/// Draws all windows of Steam but two: that of an update, and messages.
const WINDOWS: &str = "steamwebhelper.exe";
/// Steam shows no window at all then, and that is what the person wants.
const SILENT: &str = "-silent";
/// Part of one processor core. Waiting threads of Wine wake up now and then.
const IDLE_SHARE: f64 = 0.02;
/// Steam itself uses about a third of a core while it waits for its web part in vain. More than this may be a very slow start.
const BUSY_SHARE: f64 = 0.5;
/// macOS may read a little for a program that does nothing.
const IDLE_BYTES: u64 = 1 << 20;

/// What Steam's own log of its updates ends with when no update is going on.
const DONE: [&str; 3] = ["Shutdown", "Verification complete", "Update complete"];

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// So long nothing may happen after the engine has lost a thread.
    lost: Duration,
    /// The same when nothing is known against the start, and how old it has to be.
    quiet: Duration,
    age: Duration,
    /// The same while Steam updates itself or shows a window that may wait for the person. Then the person is asked.
    doubt: Duration,
    /// So long after the last step of an update the window may take, whatever else happens.
    overdue: Duration,
}
impl Limits {
    const REAL: Self = Self {
        lost: Duration::from_secs(90),
        quiet: Duration::from_secs(180),
        age: Duration::from_secs(360),
        doubt: Duration::from_secs(600),
        overdue: Duration::from_secs(300),
    };
    /// For the stand-in of the tests, which has nothing to do that takes long.
    const STAND_IN: Self = Self {
        lost: Duration::from_secs(6),
        quiet: Duration::from_secs(12),
        age: Duration::from_secs(15),
        doubt: Duration::from_secs(24),
        overdue: Duration::from_secs(18),
    };

    fn of(engine: &EngineId) -> Self {
        if cfg!(debug_assertions) && engine.0.starts_with("fake-") {
            Self::STAND_IN
        } else {
            Self::REAL
        }
    }
}

/// What Steam's own log of its updates says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Update {
    /// Nothing yet since this start.
    #[default]
    Unknown,
    GoesOn,
    Done,
}

/// What is seen of Steam at one moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    /// Since it began.
    pub at: Duration,
    /// Processor time of all its programs.
    pub cpu: Duration,
    /// What they have read and written.
    pub disk: u64,
    /// Changes with every file of its logs and downloads, every program and every window.
    pub signs: u64,
    /// Has the engine lost a thread since the start?
    pub lost: bool,
    pub update: Update,
    /// Does the part of Steam run, or has it run, that draws its windows?
    pub web: bool,
    /// Is there a window that is not Steam's own? An update, or a message.
    pub window: bool,
    /// Does something run that is not Steam itself: a game, or what a game installs?
    pub others: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    GoesOn,
    /// Another start may go better, and nothing is lost with this one.
    Hangs,
    /// Only the person can tell.
    Doubt(Stall),
}

/// Follows one start until Steam's own window is there.
#[derive(Debug)]
pub struct Watch {
    limits: Limits,
    /// When something happened last.
    last: Option<Look>,
    /// Since when no update has been going on.
    done: Option<Look>,
}

impl Watch {
    fn new(limits: Limits) -> Self {
        Self {
            limits,
            last: None,
            done: None,
        }
    }

    pub fn look(&mut self, l: Look) -> Verdict {
        match self.quiet(l) {
            Verdict::GoesOn => self.overdue(l),
            verdict => verdict,
        }
    }

    /// Steam should long have shown itself, whatever it does. Nothing is lost with a start that has no update and no game.
    fn overdue(&mut self, l: Look) -> Verdict {
        if l.update != Update::Done || l.others {
            self.done = None;
            return Verdict::GoesOn;
        }
        let done = *self.done.get_or_insert(l);
        let time = l.at.saturating_sub(done.at);
        let is_busy = l.cpu.saturating_sub(done.cpu).as_secs_f64() > BUSY_SHARE * time.as_secs_f64();
        if l.web && !is_busy && time >= self.limits.overdue {
            Verdict::Hangs
        } else if time >= self.limits.doubt {
            Verdict::Doubt(Stall::Quiet)
        } else {
            Verdict::GoesOn
        }
    }

    fn quiet(&mut self, l: Look) -> Verdict {
        let last = *self.last.get_or_insert(l);
        let time = l.at.saturating_sub(last.at);
        let cpu = l.cpu.saturating_sub(last.cpu).as_secs_f64();
        // The sums become smaller when one of several programs ends: that is work as well.
        let works = l.cpu < last.cpu
            || l.disk < last.disk
            || cpu > IDLE_SHARE * time.as_secs_f64().max(1.0)
            || l.disk - last.disk > IDLE_BYTES
            || l.signs != last.signs;
        if works || l.others {
            self.last = Some(l);
            return Verdict::GoesOn;
        }
        let is_updating = l.update == Update::GoesOn;
        let may_wait = is_updating || (l.window && !l.lost);
        if may_wait {
            let stall = if is_updating { Stall::Updating } else { Stall::Quiet };
            return if time >= self.limits.doubt {
                Verdict::Doubt(stall)
            } else {
                Verdict::GoesOn
            };
        }
        let hangs = (l.lost && time >= self.limits.lost) || (time >= self.limits.quiet && l.at >= self.limits.age);
        if hangs { Verdict::Hangs } else { Verdict::GoesOn }
    }
}

/// The start of Steam that a watcher follows.
pub struct SteamStart {
    /// Its folder, for the Mac and for Windows.
    folder: PathBuf,
    windows: String,
    /// In seconds since 1970.
    started: u64,
    watch: Watch,
    /// The part that draws its windows has begun.
    web: bool,
    /// Its own window has come. Whatever happens later is not about the start.
    pub is_up: bool,
}

impl SteamStart {
    /// None for any other program, and for a Steam that is to show nothing.
    pub fn of(l: &Layout, b: &BottleFile, p: &ProgramEntry, started: u64) -> Option<Self> {
        let Target::Windows { path } = &p.target else {
            return None;
        };
        let (windows, file) = path.rsplit_once('\\')?;
        let is_silent = p.args.iter().any(|a| a.eq_ignore_ascii_case(SILENT));
        if b.kind != BottleKind::Steam || !file.eq_ignore_ascii_case(CLIENT) || is_silent {
            return None;
        }
        Some(Self {
            folder: to_mac(b, l, b.live_tree, windows)?,
            windows: windows.to_owned(),
            started,
            watch: Watch::new(Limits::of(&b.engine)),
            web: false,
            is_up: false,
        })
    }

    /// `programs`: those of the bottle, without the engine's own.
    pub fn look(&mut self, programs: &[EngineProcess], at: Duration, lost: bool) -> Verdict {
        let named = |p: &&EngineProcess| {
            let name = p.image.rsplit('\\').next();
            name.is_some_and(|n| n.eq_ignore_ascii_case(WINDOWS))
        };
        let own: Vec<i32> = programs.iter().filter(named).map(|p| p.pid).collect();
        if oc_proc::has_window(&own) {
            self.is_up = true;
            tracing::info!("Steam's own window is there after {} s", at.as_secs());
            return Verdict::GoesOn;
        }
        self.web |= !own.is_empty();
        let pids: Vec<i32> = programs.iter().map(|p| p.pid).collect();
        let usage = oc_proc::usage(&pids);
        let window = oc_proc::has_window(&pids);
        let mut signs = DefaultHasher::new();
        (window, pids.iter().collect::<BTreeSet<_>>()).hash(&mut signs);
        for folder in ["logs", "package"] {
            files(&self.folder.join(folder)).hash(&mut signs);
        }
        self.watch.look(Look {
            at,
            cpu: Duration::from_nanos(usage.cpu_ns),
            disk: usage.disk_bytes,
            signs: signs.finish(),
            lost,
            update: self.update(),
            web: self.web,
            window,
            others: programs.iter().any(|p| !is_steams(&self.windows, &p.image)),
        })
    }

    /// Steam writes each step of an update into a log. A step that is not known counts as one: in doubt nothing is closed.
    fn update(&self) -> Update {
        let log = self.folder.join("logs/bootstrap_log.txt");
        let is_new = |m: safe_fs::Metadata| m.modified >= self.started;
        // Before the first line of this start nothing has begun.
        if !safe_fs::metadata(&log).ok().flatten().is_some_and(is_new) {
            return Update::Unknown;
        }
        match last_step(&log) {
            None => Update::Unknown,
            Some(step) if is_done(&step) => Update::Done,
            Some(_) => Update::GoesOn,
        }
    }
}

/// Is it a program of Steam itself, or one of Windows? Not what installs something. Steam's games are below its folder as well.
fn is_steams(folder: &str, image: &str) -> bool {
    let (image, folder) = (image.to_lowercase(), folder.to_lowercase());
    let inside = image.strip_prefix(&folder).and_then(|rest| rest.strip_prefix('\\'));
    let is_service = image.ends_with(r"\common files\steam\steamservice.exe");
    let is_windows = image.starts_with(r"c:\windows\") && !image.ends_with(r"\msiexec.exe");
    is_service || is_windows || inside.is_some_and(|rest| !rest.starts_with(r"steamapps\"))
}

/// Name, size and time of every file. One that cannot be read counts as not there.
fn files(folder: &Path) -> BTreeSet<(String, u64, u64)> {
    let names = safe_fs::list(folder).unwrap_or_default();
    let look = |(name, _): (String, _)| {
        let m = safe_fs::metadata(&folder.join(&name)).ok()??;
        Some((name, m.size, m.modified))
    };
    names.into_iter().filter_map(look).collect()
}

/// The last line, without its time.
fn last_step(log: &Path) -> Option<String> {
    let mut file = safe_fs::open_read(log).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(4096))).ok()?;
    let mut end = Vec::new();
    file.take(4096).read_to_end(&mut end).ok()?;
    let text = String::from_utf8_lossy(&end);
    let line = text.lines().rfind(|l| !l.trim().is_empty())?;
    Some(line.split_once("] ").map_or(line, |(_, step)| step).to_owned())
}

fn is_done(step: &str) -> bool {
    DONE.iter().any(|done| step.starts_with(done))
}

/// Has OpenCross closed Steam once already since the person has asked for it?
pub fn is_again(store: &Store, bottle: BottleId, now: &SessionFile) -> bool {
    let earlier = |s: &SessionFile| {
        s.program == now.program
            && s.start.hung
            && s.start.opening == now.start.opening
            && s.main_start != now.main_start
    };
    // Unknown: then the person decides.
    now.start.opening == 0 || store.sessions(bottle).map_or(true, |all| all.iter().any(earlier))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);
    const REAL: Limits = Limits::REAL;

    /// A look every five seconds at a Steam that worked until `quiet_from` and does nothing since. When it is found out, and how.
    fn follow(quiet_from: u64, until: u64, change: impl Fn(&mut Look)) -> Option<(u64, Verdict)> {
        let mut watch = Watch::new(REAL);
        (0..until).step_by(5).find_map(|s| {
            let work = s.min(quiet_from);
            let mut look = Look {
                at: s as u32 * SECOND,
                // A program that only waits still uses a little.
                cpu: work as u32 * SECOND / 2 + s as u32 * Duration::from_millis(2),
                disk: work * 5_000_000,
                ..Look::default()
            };
            change(&mut look);
            Some((s, watch.look(look))).filter(|(_, v)| *v != Verdict::GoesOn)
        })
    }

    /// As it was on 25 December: the update was done after 276 seconds.
    #[test]
    fn a_lost_thread_shortens_the_wait() {
        let lost = follow(276, 1000, |l| l.lost = l.at >= 276 * SECOND);
        let (at, verdict) = lost.unwrap();
        assert!(verdict == Verdict::Hangs && (366..=376).contains(&at), "{at}");
        let (at, verdict) = follow(276, 1000, |_| ()).unwrap();
        assert!(verdict == Verdict::Hangs && (456..=466).contains(&at), "{at}");
    }

    #[test]
    fn a_start_is_not_judged_early() {
        let (at, _) = follow(10, 1000, |_| ()).unwrap();
        assert_eq!(at, REAL.age.as_secs());
    }

    #[test]
    fn whatever_moves_goes_on() {
        // An hour on a slow Mac, or on a slow connection.
        assert_eq!(follow(3600, 3600, |_| ()), None);
        assert_eq!(follow(10, 3600, |l| l.cpu = l.at / 20), None);
        assert_eq!(follow(10, 3600, |l| l.disk = l.at.as_secs() * 20_000), None);
        // One small sign every two minutes is enough.
        assert_eq!(follow(10, 3600, |l| l.signs = l.at.as_secs() / 120), None);
        // Also when one of its programs ends and takes its times along.
        assert_eq!(follow(10, 300, |l| l.cpu = 300 * SECOND - l.at), None);
    }

    #[test]
    fn an_update_is_never_closed() {
        for lost in [false, true] {
            let (at, verdict) = follow(100, 3600, |l| (l.update, l.lost) = (Update::GoesOn, lost)).unwrap();
            assert_eq!(verdict, Verdict::Doubt(Stall::Updating));
            assert!(at >= 700, "{at}");
        }
    }

    #[test]
    fn a_message_may_wait_for_the_person() {
        let (_, verdict) = follow(100, 3600, |l| l.window = true).unwrap();
        assert_eq!(verdict, Verdict::Doubt(Stall::Quiet));
        let (_, verdict) = follow(100, 3600, |l| (l.window, l.lost) = (true, true)).unwrap();
        assert_eq!(verdict, Verdict::Hangs);
    }

    #[test]
    fn nothing_happens_to_a_steam_with_a_game() {
        assert_eq!(follow(10, 7200, |l| (l.others, l.lost) = (true, true)), None);
        let done = |l: &mut Look| (l.others, l.web, l.update) = (true, true, Update::Done);
        assert_eq!(follow(10, 7200, done), None);
    }

    /// As it was with the older engine: the update was done after 40 seconds, and Steam did not stop working.
    #[test]
    fn a_window_that_is_overdue_counts_more_than_a_little_work() {
        let after = |share: f64, web: bool| {
            follow(0, 3600, move |l| {
                l.cpu = l.at.mul_f64(share);
                l.signs = l.at.as_secs();
                (l.window, l.web) = (true, web);
                l.update = if l.at < 40 * SECOND {
                    Update::GoesOn
                } else {
                    Update::Done
                };
            })
        };
        assert_eq!(after(0.36, true), Some((340, Verdict::Hangs)));
        // It may only be slow, or have something to say. Then the person is asked.
        assert_eq!(after(2.0, true), Some((640, Verdict::Doubt(Stall::Quiet))));
        assert_eq!(after(0.36, false), Some((640, Verdict::Doubt(Stall::Quiet))));
    }

    #[test]
    fn each_update_begins_the_wait_anew() {
        let steps = |l: &mut Look| {
            l.cpu = l.at / 3;
            l.web = true;
            l.update = if l.at.as_secs() % 280 < 10 {
                Update::GoesOn
            } else {
                Update::Done
            };
        };
        assert_eq!(follow(0, 3600, steps), None);
    }

    #[test]
    fn games_are_no_part_of_steam() {
        let is = |image: &str| is_steams(r"G:\Steam", image);
        assert!(is(r"g:\steam\STEAM.exe") && is(r"G:\Steam\bin\cef\cef.win64\steamwebhelper.exe"));
        assert!(is(r"C:\Program Files (x86)\Common Files\Steam\steamservice.exe"));
        assert!(!is(r"G:\Steam\steamapps\common\Half-Life\hl.exe"));
        assert!(!is(r"G:\Steam\SteamApps\common\_CommonRedist\vc_redist.x64.exe"));
        assert!(is(r"C:\windows\system32\lsass.exe") && !is(r"C:\windows\syswow64\msiexec.exe"));
        assert!(!is(r"G:\Steam 2\steam.exe") && !is(r"C:\Games\steam.exe") && !is(""));
    }

    #[test]
    fn reads_the_last_step_of_an_update() {
        let dir = tempfile::tempdir().unwrap();
        let log = std::fs::canonicalize(dir.path()).unwrap().join("bootstrap_log.txt");
        let step = |text: &str| {
            std::fs::write(&log, text).unwrap();
            last_step(&log)
        };
        assert_eq!(step(""), None);
        let long = "[2026-12-26 14:24:04] Extracting package...\n".repeat(500);
        assert_eq!(step(&long).as_deref(), Some("Extracting package..."));
        let ended = step(&format!("{long}[2026-12-26 14:26:00] Shutdown\n\n")).unwrap();
        assert!(is_done(&ended) && is_done("Verification complete"));
        for going in [
            "Downloading update (12,333 of 256,733 KB)...",
            "Installing update...",
            "Manifest download: waiting for download to finish",
            "Startup - updater built Dec 21 2026 14:01:56",
            "something new",
        ] {
            assert!(!is_done(going), "{going}");
        }
    }
}
