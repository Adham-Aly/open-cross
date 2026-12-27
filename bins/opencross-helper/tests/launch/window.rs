//! Games that open in a window until the person leaves them in full screen.

use crate::{Bottle, bottle_of, sleeps};
use oc_bottles::files;
use oc_model::*;
use oc_testkit::{Behaviour, write_program};
use std::fs;

const FIRST: [&str; 5] = [
    "-screen-fullscreen",
    "0",
    "-screen-width",
    "-screen-height",
    "fixture.exe",
];

/// Long enough to be looked at once.
fn in_a_window() -> Behaviour {
    Behaviour {
        window: true,
        // Its window is large everywhere.
        empty_on: vec!["none".into()],
        ..sleeps(5000)
    }
}

fn in_full_screen() -> Behaviour {
    Behaviour {
        window: true,
        covers_screen: true,
        ..sleeps(5000)
    }
}

fn unity(behaviour: Behaviour) -> Bottle {
    let b = bottle_of(ProgramClass::Game, behaviour);
    let data = b.fixture().with_file_name("fixture_Data");
    fs::create_dir(&data).unwrap();
    fs::write(data.join("globalgamemanagers"), "").unwrap();
    b
}

impl Bottle {
    /// Opens the game, waits for its end, and returns what it was started with and what is known about full screen then.
    #[track_caller]
    fn play(&self) -> (String, Option<bool>) {
        self.run(&[]);
        let session = self.ended();
        assert!(session.window_seen, "{session:?}");
        let log = self.log(&session);
        let arguments = log.lines().find(|l| l.starts_with("# Arguments: ")).unwrap();
        self.wait_for_nobody();
        let known = files::read::<StartFile>(&self.layout().start_file(self.id, self.program));
        (arguments.into(), known.ok().and_then(|k| k.full_screen))
    }
}

#[test]
fn a_size_only_at_the_first_start() {
    let b = unity(in_a_window());
    let (first, known) = b.play();
    assert!(FIRST.iter().all(|word| first.contains(word)), "{first}");
    assert_eq!(known, Some(false));
    let (second, known) = b.play();
    assert!(
        second.contains("-screen-fullscreen") && !second.contains("-screen-width"),
        "{second}"
    );
    assert_eq!(known, Some(false));
}

#[test]
fn full_screen_is_kept_and_so_is_the_way_back() {
    let b = unity(in_full_screen());
    assert_eq!(b.play().1, Some(true));
    write_program(&b.fixture(), &in_a_window());
    let (kept, known) = b.play();
    assert!(!kept.contains("-screen"), "{kept}");
    assert_eq!(known, Some(false));
    let (back, _) = b.play();
    assert!(
        back.contains("-screen-fullscreen") && !back.contains("-screen-width"),
        "{back}"
    );
}

#[test]
fn the_persons_own_arguments_count() {
    let b = unity(sleeps(100));
    b.store
        .update(b.id, &mut |b| {
            b.programs[0].args = vec!["-Screen-Fullscreen".into(), "1".into()];
            Ok(())
        })
        .unwrap();
    b.run(&[]);
    let log = b.log(&b.ended());
    assert!(log.contains("-Screen-Fullscreen") && !log.contains("-screen-"), "{log}");
}

#[test]
fn other_programs_get_nothing() {
    let b = bottle_of(ProgramClass::Game, in_full_screen());
    let (arguments, known) = b.play();
    assert!(!arguments.contains("screen"), "{arguments}");
    assert_eq!(known, None);
}
