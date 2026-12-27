//! Programs whose window goes while they stay.

use crate::{Bottle, SOON, bottle_of, sleeps, wait_for_end};
use oc_model::*;
use oc_testkit::{Behaviour, wait_until};
use std::{fs, os::unix::fs::PermissionsExt, process::Child, thread, time::Duration};

/// The window goes after so many milliseconds.
fn leaves(ms: u64) -> Behaviour {
    Behaviour {
        window: true,
        window_for_ms: ms,
        ..sleeps(600_000)
    }
}

impl Bottle {
    fn is_noted(&self) -> bool {
        self.sessions()[0].start.no_window
    }
    /// What Windows said about the windows, if it was asked.
    fn answer(&self, asked: &str, wanted: &str) -> bool {
        let log = fs::read_to_string(self.layout().own_logs().join("helper.log")).unwrap_or_default();
        log.lines()
            .any(|l| l.contains(asked) && l.contains("a window that is not hidden:") && l.contains(wanted))
    }
}

#[test]
fn a_program_that_goes_on_after_its_window_was_closed() {
    for class in [ProgramClass::Game, ProgramClass::App] {
        let b = bottle_of(class, leaves(8_000));
        let mut launch = b.start();
        wait_until("the window", SOON, || {
            b.sessions().first().is_some_and(|s| s.window_seen)
        });
        assert!(!b.is_noted());
        wait_until("the note", 2 * SOON, || b.is_noted());
        let session = &b.sessions()[0];
        // It is only said. Nothing ends the program, and nothing is wrong with it.
        assert!(session.ended.is_none() && !session.start.stuck, "{session:?}");
        assert_eq!(b.programs().len(), 1);
        b.engine.stop_and_confirm(&b.tree(), SOON).unwrap();
        wait_for_end(&mut launch);
        assert!(!b.ended().start.no_window);
        b.wait_for_nobody();
    }
}

/// The question starts a program of the engine. One that has only begun when the bottle is stopped would start everything again
/// just after that.
#[test]
fn a_question_does_not_outlive_a_stop() {
    let b = bottle_of(ProgramClass::App, leaves(3_000));
    let mut launch = b.start();
    wait_until("the window", SOON, || {
        b.sessions().first().is_some_and(|s| s.window_seen)
    });
    // From now on the engine starts as slowly as on a busy Mac.
    let helper = b.layout().helper();
    let real = helper.with_file_name("real-helper");
    fs::rename(&helper, &real).unwrap();
    let begun = b.layout().support.join("begun");
    let slow = format!(
        "#!/bin/sh\n: > '{}'\n/bin/sleep 2\nexec '{}' \"$@\"\n",
        begun.display(),
        real.display()
    );
    fs::write(&helper, slow).unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();
    wait_until("the question", 2 * SOON, || begun.exists());
    // As the app does it.
    fs::write(b.layout().stopping(b.id), "").unwrap();
    b.engine.stop_and_confirm(&b.tree(), SOON).unwrap();
    wait_for_end(&mut launch);
    drop(b.store.lock_exclusive(b.id, SOON).unwrap());
    // Longer than it takes to begin.
    for _ in 0..80 {
        assert_eq!(b.engine.session(&b.tree()).unwrap(), None);
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(b.ended().outcome, Outcome::Stopped);
    b.wait_for_nobody();
}

/// Opens the program, waits until its window has left the screen, and opens it again.
fn opened_again(behaviour: Behaviour) -> (Bottle, Vec<Child>) {
    let b = bottle_of(ProgramClass::Game, behaviour);
    let mut launches = vec![b.start()];
    wait_until("the window", SOON, || {
        b.sessions().first().is_some_and(|s| s.window_seen)
    });
    let pid = b.sessions()[0].main_pid;
    wait_until("the window to go", SOON, || !oc_proc::is_on_screen(&[pid]));
    // macOS lists it all the same.
    assert!(oc_proc::has_window(&[pid]));
    launches.push(b.start());
    (b, launches)
}

fn end_all(b: &Bottle, launches: Vec<Child>) {
    b.engine.stop_and_confirm(&b.tree(), SOON).unwrap();
    for mut launch in launches {
        wait_for_end(&mut launch);
    }
    b.wait_for_nobody();
}

/// Two copies of a game may write the same saves.
#[test]
fn an_open_program_whose_window_does_not_show_is_not_started_again() {
    let (b, mut launches) = opened_again(Behaviour {
        minimises: true,
        ..leaves(8_000)
    });
    assert!(wait_for_end(&mut launches[1]).success());
    assert!(b.answer("is open and shows nothing", "Some(true)"));
    assert_eq!((b.sessions().len(), b.programs().len()), (1, 1));
    end_all(&b, launches);
}

/// Like one in the tray: started again, it shows its window.
#[test]
fn a_program_that_has_hidden_its_window_is_started_again() {
    let (b, launches) = opened_again(leaves(8_000));
    wait_until("the second program", SOON, || b.programs().len() == 2);
    assert!(b.answer("is open and shows nothing", "Some(false)"));
    assert_eq!(b.sessions().len(), 2);
    end_all(&b, launches);
}

/// macOS shows both in the same way.
#[test]
fn a_minimised_program_is_no_closed_one() {
    let b = bottle_of(
        ProgramClass::Game,
        Behaviour {
            minimises: true,
            ..leaves(8_000)
        },
    );
    let mut launch = b.start();
    wait_until("the answer", 2 * SOON, || {
        b.answer("nothing of a program is on the screen", "Some(true)")
    });
    // Longer than from one look at the windows to the next.
    thread::sleep(Duration::from_secs(8));
    assert!(!b.is_noted());
    b.engine.stop_and_confirm(&b.tree(), SOON).unwrap();
    wait_for_end(&mut launch);
    b.wait_for_nobody();
}
