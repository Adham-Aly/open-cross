//! Has a program that still runs broken down? Decided from what the watcher sees every half second.

use std::time::Duration;

/// A crash report this old whose program shows nothing was not survived.
const REPORT_AGE: Duration = Duration::from_secs(20);
/// So long a program must do nothing before it counts as hanging. One that loads or works uses the processor.
const IDLE: Duration = Duration::from_secs(10);
/// A game that has shown no window after this time, and does nothing, waits for something that never comes. Another program may
/// have none on purpose.
const NO_WINDOW: Duration = Duration::from_secs(60);
/// So long a game may show an empty window without working. macOS itself may prepare the graphics meanwhile, which took up to
/// 18 seconds.
const EMPTY: Duration = Duration::from_secs(60);
/// Part of one processor core. Waiting threads of Wine wake up now and then.
const IDLE_SHARE: f64 = 0.02;

#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// Since the program began.
    pub at: Duration,
    /// Processor time of the program and everything it has started.
    pub cpu: Duration,
    /// Does it show a window now?
    pub window: bool,
    /// How long it has shown a window without ever having drawn into it.
    pub empty: Option<Duration>,
    /// How long it has shown one without a sign of drawing, although it is made to use the graphics chip.
    pub no_sign: Option<Duration>,
    /// How long ago the engine last reported a crash.
    pub report: Option<Duration>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    /// Or nobody can tell yet.
    Fine,
    BrokeDown,
    ShowsNothing,
    /// Only the person can tell whether its window is empty.
    MayShowNothing,
}

/// Follows one program.
#[derive(Debug, Default)]
pub struct Watch {
    game: bool,
    had_window: bool,
    /// Where a time without work began, and the processor time then.
    idle: Option<(Duration, Duration)>,
}

impl Watch {
    pub fn new(game: bool) -> Self {
        Self {
            game,
            ..Self::default()
        }
    }

    /// Would a look tell anything now? Looking costs more than waiting.
    pub fn is_worth_a_look(&self, at: Duration, window_seen: bool, undrawn: bool, report: Option<Duration>) -> bool {
        report.is_some_and(|age| age >= REPORT_AGE - IDLE)
            || undrawn
            || (self.game && !window_seen && at >= NO_WINDOW - IDLE)
    }

    pub fn look(&mut self, l: Look) -> Health {
        self.had_window |= l.window;
        let (since, cpu) = *self.idle.get_or_insert((l.at, l.cpu));
        let time = l.at.saturating_sub(since);
        let used = l.cpu.saturating_sub(cpu);
        // The sum becomes smaller when one of several processes ends: that is work as well.
        if l.cpu < cpu || used.as_secs_f64() > IDLE_SHARE * time.as_secs_f64().max(1.0) {
            self.idle = Some((l.at, l.cpu));
            return Health::Fine;
        }
        if time < IDLE {
            return Health::Fine;
        }
        if l.empty.is_some_and(|time| time >= EMPTY) {
            return Health::ShowsNothing;
        }
        if l.no_sign.is_some_and(|time| time >= EMPTY) {
            return Health::MayShowNothing;
        }
        if l.window {
            return Health::Fine;
        }
        if l.report.is_some_and(|age| age >= REPORT_AGE) {
            Health::BrokeDown
        } else if self.game && !self.had_window && l.at >= NO_WINDOW {
            Health::ShowsNothing
        } else {
            Health::Fine
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    /// Looks once a second. `cpu`: milliseconds used in each second.
    fn follow(
        watch: &mut Watch,
        seconds: std::ops::Range<u32>,
        cpu: u32,
        window: bool,
        crash_at: Option<u32>,
    ) -> Health {
        let mut health = Health::Fine;
        for s in seconds {
            health = watch.look(Look {
                at: s * SECOND,
                cpu: s * Duration::from_millis(cpu.into()),
                window,
                empty: None,
                no_sign: None,
                report: crash_at.filter(|at| *at <= s).map(|at| (s - at) * SECOND),
            });
        }
        health
    }

    #[test]
    fn a_program_that_stays_after_a_crash_without_a_window() {
        let after = |seconds, cpu, window| follow(&mut Watch::new(false), 0..seconds, cpu, window, Some(3));
        assert_eq!(after(20, 5, false), Health::Fine);
        assert_eq!(after(25, 5, false), Health::BrokeDown);
        // It goes on without the part that crashed.
        assert_eq!(after(90, 5, true), Health::Fine);
        assert_eq!(after(90, 300, false), Health::Fine);
    }

    #[test]
    fn it_may_come_back() {
        let mut watch = Watch::new(false);
        assert_eq!(follow(&mut watch, 0..40, 0, false, Some(1)), Health::BrokeDown);
        assert_eq!(follow(&mut watch, 40..42, 0, true, Some(1)), Health::Fine);
    }

    #[test]
    fn only_a_game_needs_a_window() {
        assert_eq!(follow(&mut Watch::new(true), 0..59, 0, false, None), Health::Fine);
        assert_eq!(
            follow(&mut Watch::new(true), 0..62, 0, false, None),
            Health::ShowsNothing
        );
        assert_eq!(follow(&mut Watch::new(false), 0..300, 0, false, None), Health::Fine);
        // A slow first start keeps the processor busy.
        assert_eq!(follow(&mut Watch::new(true), 0..300, 400, false, None), Health::Fine);
        let mut hidden = Watch::new(true);
        follow(&mut hidden, 0..10, 0, true, None);
        assert_eq!(follow(&mut hidden, 10..300, 0, false, None), Health::Fine);
    }

    #[test]
    fn an_empty_window_is_nothing_to_look_at() {
        // Milliseconds of work in each second. The window comes after five seconds.
        let empty = |seconds: u32, cpu: u32| {
            let mut watch = Watch::new(true);
            let mut health = Health::Fine;
            for s in 0..seconds {
                health = watch.look(Look {
                    at: s * SECOND,
                    cpu: s * Duration::from_millis(cpu.into()),
                    window: s >= 5,
                    empty: s.checked_sub(5).map(|s| s * SECOND),
                    no_sign: None,
                    report: None,
                });
            }
            health
        };
        assert_eq!(empty(65, 5), Health::Fine);
        assert_eq!(empty(67, 5), Health::ShowsNothing);
        // It prepares its graphics, which can take minutes the first time.
        assert_eq!(empty(300, 400), Health::Fine);
    }

    #[test]
    fn looks_only_when_there_is_something_to_see() {
        let watch = Watch::new(true);
        assert!(!watch.is_worth_a_look(9 * SECOND, false, false, None));
        assert!(watch.is_worth_a_look(55 * SECOND, false, false, None));
        assert!(!watch.is_worth_a_look(55 * SECOND, true, false, None));
        assert!(watch.is_worth_a_look(9 * SECOND, true, true, None));
        assert!(watch.is_worth_a_look(99 * SECOND, true, false, Some(15 * SECOND)));
        assert!(!Watch::new(false).is_worth_a_look(99 * SECOND, false, false, None));
    }
}
