//! Does a program that has shown a window still have one for the person?
//!
//! macOS cannot say that: the engine keeps a closed window and hides it, and then it looks like one that is minimised or on
//! another Space. Windows itself knows, and the engine's debugger lists its windows. That starts a program, so it is
//! asked once each time nothing of the program is on the screen any more, and before an open program is started again.

use crate::support;
use oc_bottles::Store;
use oc_engine::Mach9;
use oc_model::*;
use std::{
    path::Path,
    time::{Duration, Instant},
};

/// So long nothing must be on the screen. A game makes its window anew when it changes to full screen, and one that has shown
/// a title picture may load for a while.
const GONE: Duration = Duration::from_secs(20);
/// The least time between two questions. A program may show and close windows all the time.
const PAUSE: Duration = Duration::from_secs(120);
/// `WS_VISIBLE`. A minimised window has it as well.
const VISIBLE: u32 = 0x1000_0000;

/// The command that lists all windows of a bottle.
const QUESTION: [&str; 3] = [r"C:\windows\system32\winedbg.exe", "--command", "info wnd"];

#[derive(Debug, Default)]
pub struct Sight {
    gone: Option<Instant>,
    /// Since nothing is on the screen any more.
    asked: bool,
    last: Option<Instant>,
}

impl Sight {
    /// Is Windows to be asked now?
    pub fn note(&mut self, on_screen: bool, now: Instant) -> bool {
        if on_screen {
            (self.gone, self.asked) = (None, false);
            return false;
        }
        let since = *self.gone.get_or_insert(now);
        let is_over = |begin: Instant, time| now.saturating_duration_since(begin) >= time;
        let ask = !self.asked && is_over(since, GONE) && self.last.is_none_or(|last| is_over(last, PAUSE));
        if ask {
            (self.asked, self.last) = (true, Some(now));
        }
        ask
    }
}

/// Runs a Windows command beside the programs of a bottle.
pub fn ask_engine(
    store: &Store,
    layout: &Layout,
    bottle: BottleId,
    tree: u32,
    command: &[String],
    cancel: &CancelToken,
) -> Result<RunOutput> {
    // When the program ends in this moment, the question begins a session of its own, and nobody may change the bottle meanwhile.
    let _lock = store.lock_shared(bottle, Duration::ZERO)?;
    let bottle = store.load(bottle)?;
    let engine = Mach9::new(layout.clone(), bottle.engine.clone(), oc_engine::server_base());
    let plan = engine.plan_command(&bottle, tree, command, &[])?;
    engine.ask(&plan, cancel)
}

/// Does any program of the bottle have a window that is not hidden? None when nobody can tell.
pub fn ask(store: &Store, layout: &Layout, bottle: BottleId, tree: u32, cancel: &CancelToken) -> Option<bool> {
    match ask_engine(store, layout, bottle, tree, &QUESTION.map(String::from), cancel) {
        Ok(done) => has_window(&done.output),
        Err(e) => {
            tracing::warn!("cannot ask Windows for its windows: {}", support::describe(&e));
            None
        }
    }
}

/// Ends what a cancelled question has left in the bottle's session.
pub fn end_asking(engine: &Mach9, tree: &Path) {
    end_programs(engine, tree, QUESTION[0]);
}

/// Those that count as the engine's own.
pub fn end_programs(engine: &Mach9, tree: &Path, image: &str) {
    let session = engine.session(tree).ok().flatten();
    let asked = |p: &&EngineProcess| p.system && p.image.eq_ignore_ascii_case(image);
    for process in session.iter().flat_map(|s| &s.processes).filter(asked) {
        if let Err(e) = oc_proc::kill(process, libc::SIGKILL) {
            tracing::warn!("{}", support::describe(&e));
        }
    }
}

/// Reads the answer. None when it is not understood.
///
/// The list has columns of a fixed width. Each window is one place further to the right than the one it belongs to; the first
/// is the desktop, and only what lies directly on that counts.
fn has_window(answer: &str) -> Option<bool> {
    let mut lines = answer.lines().skip_while(|l| !l.starts_with("Window handle"));
    let column = lines.next()?.find("Style")?;
    let level = |line: &str| line.len() - line.trim_start().len();
    let handle = |line: &str| {
        line.trim_start()
            .get(..8)
            .is_some_and(|h| u32::from_str_radix(h, 16).is_ok())
    };
    let (mut desktop, mut found) = (false, false);
    for line in lines.take_while(|l| handle(l)) {
        match level(line) {
            0 => desktop = true,
            1 => {
                let style: String = line.chars().skip(column).take(8).collect();
                found |= u32::from_str_radix(&style, 16).ok()? & VISIBLE != 0;
            }
            _ => {}
        }
    }
    desktop.then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_once_each_time_everything_has_gone() {
        let begun = Instant::now();
        let mut sight = Sight::default();
        let mut at = |seconds, on_screen| sight.note(on_screen, begun + Duration::from_secs(seconds));
        assert!(!at(0, true) && !at(5, false) && !at(20, false));
        assert!(at(25, false));
        assert!(!at(30, false) && !at(300, false));
        // A new window came, and that one goes as well.
        assert!(!at(305, true) && !at(310, false) && !at(315, true));
        assert!(!at(320, false) && at(340, false));
        // The next one closes soon after that. The question comes later, but it comes.
        assert!(!at(345, true) && !at(350, false) && !at(370, false) && !at(455, false));
        assert!(at(460, false) && !at(465, false));
    }

    /// As version 0.9.0-rc.1 of the engine prints it.
    const OPEN: &str = "\
Window handle        Class Name        Style    WndProc          Thread   Text
00010020             #32769            96000000 0000000000000000 000000f8 -- Empty --
 00010116            Notepad++         16cf0000 0000000000000000 00000024 new 1 - Notepa
  0001017c           Button            5000000b 0000000000000000 00000024 Caption
 0001003c            Shell_TrayWnd     04c80000 0000000000000000 000000f8 -- Empty --
";
    /// The program has destroyed its window; the rest belongs to the engine.
    const CLOSED: &str = "\
Window handle        Class Name        Style    WndProc          Thread   Text
00010020             #32769            96000000 0000000000000000 00000100 -- Empty --
 00010044            WineDdeEventClass 84000000 0000000000000000 00000100 -- Empty --
 0001003c            Shell_TrayWnd     04c80000 0000000000000000 00000100 -- Empty --
 00010042            IME               8c000000 0000000000000000 00000100 Default IME
";

    #[test]
    fn reads_the_list_of_windows() {
        assert_eq!(has_window(OPEN), Some(true));
        assert_eq!(has_window(CLOSED), Some(false));
        assert_eq!(
            has_window(&format!("0024:fixme:x\n{CLOSED}\n0024:err:y\n")),
            Some(false)
        );
        // In the tray: hidden. What a hidden window contains may still call itself visible.
        assert_eq!(has_window(&OPEN.replace("16cf0000", "06cf0000")), Some(false));
        // Minimised.
        assert_eq!(has_window(&OPEN.replace("16cf0000", "36cf0000")), Some(true));
        let unreadable = CLOSED.replace("84000000", "????????");
        let title_only = CLOSED.lines().next().unwrap();
        for answer in ["", "wine: could not start", title_only, &unreadable] {
            assert_eq!(has_window(answer), None, "{answer}");
        }
    }
}
