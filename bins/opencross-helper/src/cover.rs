//! Does a game cover the whole screen, and who wanted that?
//!
//! Games are asked to open in a window. Many still go into full screen by themselves, as soon as they have loaded their own
//! settings. Then they are asked once more, from inside Windows. A person who chooses full screen while playing gets it, and it
//! is remembered.

use crate::in_session::Answer;
use std::time::{Duration, Instant};

/// Soon after the first window games still load their settings, and a click there may be on "Press any key". The person who has
/// chosen full screen that early chooses it once more.
const LOADING: Duration = Duration::from_secs(60);
/// A game that comes back to full screen so often insists.
const MOST: u32 = 3;
/// One that is busy cannot be asked. After this time it is tried once more, and then again.
const AGAIN: Duration = Duration::from_secs(10);
const TRIES: u32 = 3;
/// Of a game that was opened behind others, or that the person has left while it loads, nobody can see how large its window is:
/// Stage Manager makes a small picture of it. Windows knows, and is asked so long after its first window.
const UNSEEN: [Duration; 2] = [Duration::from_secs(8), Duration::from_secs(25)];

/// What the person has pressed in the game just now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Press {
    #[default]
    Nothing,
    /// A key or a button.
    Any,
    /// Together with Command or the like: Command-Return is how many games change to full screen, and nobody presses it by chance.
    Shortcut,
}

#[derive(Debug, Default)]
pub struct Cover {
    /// Whether it covers the screen. None: not seen yet.
    now: Option<bool>,
    last: Option<bool>,
    /// Just before the last change.
    pressed: Press,
    keeps: bool,
    /// Has it covered the screen since it was opened?
    covered: bool,
    asked: u32,
    asked_after_press: bool,
    /// When it could not be asked, and how often in a row.
    busy: Option<Instant>,
    tries: u32,
    /// It was asked, and stayed in full screen. Not again: some take the question for a press of Return in their menu.
    refused: bool,
    /// How many of `UNSEEN` are over.
    unseen: usize,
}

impl Cover {
    pub fn new(keeps: bool) -> Self {
        Self {
            keeps,
            ..Self::default()
        }
    }

    /// None as long as nothing was seen.
    pub fn now(&self) -> Option<bool> {
        self.now
    }

    /// Is it not to be asked any more, at this start and the next ones?
    pub fn keeps(&self) -> bool {
        self.keeps || (self.now == Some(true) && self.refused)
    }

    /// `open`: since when it shows a window.
    ///
    /// Returns whether the game is to be asked to go into a window.
    pub fn note(&mut self, seen: bool, pressed: impl FnOnce() -> Press, open: Duration, now: Instant) -> bool {
        // What was pressed before its first window has opened the game.
        if self.last.is_some_and(|last| last != seen) {
            self.pressed = pressed();
        }
        // A change counts when it was seen twice: many games go back to a window for the moment in which they end.
        let is_certain = self.now.is_none() || self.last == Some(seen);
        self.last = Some(seen);
        if !is_certain {
            return false;
        }
        let is_new = self.now.replace(seen) != Some(seen);
        if !seen {
            (self.busy, self.tries, self.refused) = (None, 0, false);
            // Until its settings are loaded, a window says nothing about them.
            self.keeps &= !self.covered && open < LOADING;
            return false;
        }
        self.covered = true;
        if self.keeps {
            return false;
        }
        if !is_new {
            let is_over = |since: &mut Instant| now.saturating_duration_since(*since) >= AGAIN;
            return self.tries < TRIES && self.busy.take_if(is_over).is_some();
        }
        let is_choice = match self.pressed {
            Press::Nothing => false,
            Press::Any => self.asked_after_press || open >= LOADING,
            Press::Shortcut => true,
        };
        if is_choice || self.asked >= MOST {
            self.keeps = true;
            return false;
        }
        self.asked += 1;
        self.asked_after_press |= self.pressed == Press::Any;
        true
    }

    /// The same when nobody can see whether it covers the screen. One that does not is left as it is.
    pub fn note_unseen(&mut self, open: Duration) -> bool {
        let over = UNSEEN.iter().filter(|time| open >= **time).count();
        let is_time = over > self.unseen;
        self.unseen = self.unseen.max(over);
        is_time && !self.keeps()
    }

    /// What has become of it.
    pub fn answered(&mut self, answer: Answer, now: Instant) {
        match answer {
            Answer::Done => {}
            Answer::Stays => self.refused = true,
            Answer::Nothing => (self.busy, self.tries) = (Some(now), self.tries + 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks once a second, and says in which seconds the game was asked. `F` full screen, `w` window; `p` or `s` after
    /// one: something, or a shortcut, was pressed just before.
    fn play(cover: &mut Cover, seen: &str) -> Vec<u64> {
        let begun = Instant::now();
        let (mut asked, mut at) = (Vec::new(), 0);
        let mut looks = seen.chars().peekable();
        while let Some(look) = looks.next() {
            let pressed = match looks.next_if(|next| "ps".contains(*next)) {
                Some('p') => Press::Any,
                Some(_) => Press::Shortcut,
                None => Press::Nothing,
            };
            let time = Duration::from_secs(at);
            if cover.note(look == 'F', || pressed, time, begun + time) {
                asked.push(at);
            }
            at += 1;
        }
        asked
    }

    #[test]
    fn a_game_that_does_it_by_itself_is_asked() {
        let mut cover = Cover::default();
        assert_eq!(play(&mut cover, "wwwFFFwww"), [4]);
        assert!(!cover.keeps() && cover.now() == Some(false));
        // From its first window on, which came after a press.
        assert_eq!(play(&mut Cover::default(), "FpFFww"), [0]);
        // For a moment only, or while it ends.
        assert!(play(&mut Cover::default(), "wwwFwwwFww").is_empty());
    }

    #[test]
    fn what_the_person_chooses_stays() {
        let mut later = Cover::default();
        let minute = "w".repeat(60);
        assert!(play(&mut later, &format!("{minute}FpFFFF")).is_empty());
        assert!(later.keeps());
        // Soon after the start it may be "Press any key". The second time it is a wish.
        let mut early = Cover::default();
        assert_eq!(play(&mut early, "wwwFpFFwwwwFpFFFF"), [4]);
        assert!(early.keeps());
        let mut shortcut = Cover::default();
        assert!(play(&mut shortcut, "wwwFsFFF").is_empty() && shortcut.keeps());
        // And back.
        assert!(play(&mut early, "FFFwpww").is_empty());
        assert!(!early.keeps());
    }

    #[test]
    fn what_was_chosen_before_counts_at_the_next_start() {
        let mut cover = Cover::new(true);
        assert!(play(&mut cover, "wwFFFF").is_empty() && cover.keeps());
        assert!(play(&mut cover, "wwww").is_empty() && !cover.keeps());
        let mut left_before = Cover::new(true);
        play(&mut left_before, &"w".repeat(62));
        assert!(!left_before.keeps());
    }

    #[test]
    fn windows_is_asked_about_what_nobody_sees() {
        let times = |cover: &mut Cover| -> Vec<u64> {
            let is_time = |at: &u64| cover.note_unseen(Duration::from_secs(*at));
            (0..90).filter(is_time).collect()
        };
        assert_eq!(times(&mut Cover::default()), [8, 25]);
        assert!(times(&mut Cover::new(true)).is_empty());
        // Left for another app after a while.
        assert!(!Cover::default().note_unseen(Duration::from_secs(7)));
        assert!(Cover::default().note_unseen(Duration::from_secs(300)));
    }

    #[test]
    fn nobody_fights_with_a_game() {
        let mut cover = Cover::default();
        assert_eq!(play(&mut cover, "wFFwwFFwwFFwwFFFFwwFFFF"), [2, 6, 10]);
        assert!(cover.keeps());
    }

    #[test]
    fn one_that_refuses_is_asked_once_and_a_busy_one_again() {
        let (mut cover, begun) = (Cover::default(), Instant::now());
        let look = |cover: &mut Cover, at: u64| {
            let time = Duration::from_secs(at);
            cover.note(true, || Press::Nothing, time, begun + time)
        };
        assert!(look(&mut cover, 0));
        cover.answered(Answer::Stays, begun);
        assert!(!look(&mut cover, 10) && !look(&mut cover, 60) && cover.keeps());
        let mut busy = Cover::default();
        assert!(look(&mut busy, 0));
        for at in [10, 20] {
            busy.answered(Answer::Nothing, begun + Duration::from_secs(at - 10));
            assert!(!look(&mut busy, at - 1) && look(&mut busy, at) && !look(&mut busy, at + 1));
        }
        busy.answered(Answer::Nothing, begun + Duration::from_secs(20));
        assert!(!look(&mut busy, 90) && !busy.keeps());
    }
}
