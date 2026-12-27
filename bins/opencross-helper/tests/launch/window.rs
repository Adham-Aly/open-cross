//! Games that open in a window until the person chooses full screen, also those that go into full screen by themselves.

use crate::{Bottle, bottle_of, sleeps};
use oc_bottles::files;
use oc_model::*;
use oc_testkit::{Behaviour, write_program};
use std::{fs, path::PathBuf, thread, time::Duration};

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
fn a_game_that_does_not_let_go_is_not_asked_again_until_it_was_a_window() {
    let b = unity(in_full_screen());
    assert_eq!(b.play().1, Some(true));
    assert_eq!(b.asked(), (1, false));
    let (kept, known) = b.play();
    assert!(!kept.contains("-screen"), "{kept}");
    assert_eq!((known, b.asked()), (Some(true), (0, false)));
    let shown_both = Behaviour {
        covers_after_ms: 0,
        ..covers_by_itself(1, 0)
    };
    write_program(&b.fixture(), &shown_both);
    // The person does it after a while.
    let question = b.services().with_file_name("alt-enter");
    let person = thread::spawn(move || {
        thread::sleep(Duration::from_secs(4));
        fs::write(question, "").unwrap();
    });
    assert_eq!((b.play().1, b.asked()), (Some(false), (0, true)));
    person.join().unwrap();
    let (back, _) = b.play();
    assert!(
        back.contains("-screen-fullscreen") && !back.contains("-screen-width"),
        "{back}"
    );
}

/// Applies its own settings when it has loaded, as many games do whatever their options say.
fn covers_by_itself(leaves: u32, covers_again_after_ms: u64) -> Behaviour {
    Behaviour {
        window: true,
        covers_screen: true,
        covers_after_ms: 1500,
        leaves_full_screen: leaves,
        covers_again_after_ms,
        ..sleeps(9000)
    }
}

impl Bottle {
    /// How often the program was asked to go into a window at its last start, and whether it is asked again at the next one.
    fn asked(&self) -> (usize, bool) {
        let calls = fs::read_to_string(self.services()).unwrap_or_default();
        let _ = fs::remove_file(self.services());
        let known = files::read::<StartFile>(&self.layout().start_file(self.id, self.program)).unwrap();
        (calls.matches("--to-window").count(), !known.keeps_full_screen)
    }
    fn services(&self) -> PathBuf {
        self.tree().join("drive_c/opencross/services.txt")
    }
}

#[test]
fn a_game_that_covers_the_screen_by_itself_goes_into_a_window() {
    let b = unity(covers_by_itself(1, 0));
    assert_eq!(b.play().1, Some(false));
    assert_eq!(b.asked(), (1, true));
}

#[test]
fn any_game_is_asked() {
    let b = bottle_of(ProgramClass::Game, covers_by_itself(1, 0));
    assert_eq!(b.play().1, Some(false));
    assert_eq!(b.asked(), (1, true));
}

#[test]
fn one_that_covers_it_again_and_again_is_left_alone() {
    let b = unity(Behaviour {
        sleep_ms: 12_000,
        ..covers_by_itself(9, 1000)
    });
    assert_eq!(b.play().1, Some(true));
    assert_eq!(b.asked(), (3, false));
}

/// Earlier versions noted the same for a game that a person had never told anything.
#[test]
fn what_an_earlier_version_has_noted_is_no_choice() {
    let b = unity(in_a_window());
    let store = b.store.load(b.id).unwrap();
    let starts = oc_recover::Starts::new(b.layout().clone());
    let p = &store.programs[0];
    starts.update(&store, p, |s| s.full_screen = Some(true)).unwrap();
    let (arguments, known) = b.play();
    assert!(arguments.contains("-screen-fullscreen"), "{arguments}");
    assert_eq!(known, Some(false));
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
fn other_programs_get_no_options_and_are_not_asked() {
    let b = bottle_of(ProgramClass::App, covers_by_itself(1, 0));
    let (arguments, known) = b.play();
    assert!(!arguments.contains("screen"), "{arguments}");
    assert_eq!(known, None);
    assert!(!b.services().exists());
}
