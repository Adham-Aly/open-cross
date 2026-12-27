//! Programs that die at their start. No Mac app was opened and the app is closed: the watcher starts the helper again.

use crate::{Bottle, SOON, bottle_of, sleeps};
use oc_bottles::files;
use oc_model::*;
use oc_recover::{Starts, settings_digest};
use oc_testkit::{
    Behaviour,
    behaviour::{Film, Need},
    wait_until,
};
use std::{
    fs, thread,
    time::{Duration, Instant},
};

fn game(behaviour: Behaviour) -> Bottle {
    bottle_of(ProgramClass::Game, behaviour)
}

impl Bottle {
    fn file(&self) -> BottleFile {
        self.store.load(self.id).unwrap()
    }
    fn entry(&self) -> ProgramEntry {
        self.file().programs.remove(0)
    }
    fn known(&self) -> StartFile {
        files::read(&self.layout().start_file(self.id, self.program)).unwrap()
    }
    fn rules(&self) -> String {
        fs::read_to_string(self.layout().rules(self.id)).unwrap()
    }

    /// Waits until this many starts have ended and no other is to come. The oldest first.
    #[track_caller]
    fn starts(&self, count: usize) -> Vec<SessionFile> {
        let end = Instant::now() + SOON;
        loop {
            let mut all = self.sessions();
            all.sort_by_key(|s| s.main_start);
            let known = files::read::<StartFile>(&self.layout().start_file(self.id, self.program));
            let waits = known.is_ok_and(|k| k.trial.is_some());
            if all.len() == count && all.iter().all(|s| s.ended.is_some()) && !waits {
                return all;
            }
            assert!(
                Instant::now() < end && all.len() <= count,
                "not {count} starts: {all:#?}"
            );
            thread::sleep(Duration::from_millis(50));
        }
    }
}

fn dies_on(graphics: &[&str]) -> Behaviour {
    Behaviour {
        crash_on: graphics.iter().map(|g| (*g).into()).collect(),
        ..sleeps(300)
    }
}
/// Used for some seconds, except where it crashes. On a busy Mac its window is seen some seconds late.
fn works_but_on(graphics: &[&str]) -> Behaviour {
    Behaviour {
        window: true,
        sleep_ms: 15_000,
        ..dies_on(graphics)
    }
}

#[test]
fn a_crash_on_every_set_ends_with_the_persons_settings() {
    let b = game(dies_on(&["dxmt", "wined3d", "mullion"]));
    let before = b.file();
    b.run(&[]);
    let all = b.starts(3);
    assert!(all.iter().all(|s| s.outcome == Outcome::Crashed), "{all:#?}");
    assert!(all.iter().all(|s| s.start.opening == all[0].start.opening));
    // One opening, one message, and that is about the first start.
    let told: Vec<_> = all.iter().map(|s| !s.acknowledged).collect();
    assert_eq!(told, [false, false, true]);
    assert_eq!(all[2].start.failure, all[0].start.failure);
    let tried: Vec<_> = all.iter().map(|s| s.start.remedy.as_ref().map(|r| r.id)).collect();
    assert!(
        tried[0].is_none() && tried[1].is_some() && tried[2].is_some() && tried[1] != tried[2],
        "{tried:?}"
    );
    assert_eq!(b.file(), before);
    assert!(!b.rules().contains("dxgi"), "{}", b.rules());

    // Another opening does not begin all over again.
    b.run(&[]);
    let all = b.starts(4);
    assert!(!all[3].acknowledged && all[3].start.remedy.is_none());
    b.wait_for_nobody();
}

#[test]
fn a_crash_on_the_usual_set_only_is_cured_and_remembered() {
    let b = game(works_but_on(&["dxmt"]));
    // As after a move to a newer engine, which leaves a copy of the saves until the program has worked for a while.
    fs::write(b.tree().join("drive_c/save.dat"), "level 3").unwrap();
    let kind = oc_bottles::EarlierKind::BeforeMacosUpdate;
    b.store.keep_earlier_saves(&b.file(), &b.file(), kind).unwrap();
    b.store.clone_for_engine(b.id, 1, 2).unwrap();
    let moved = &mut |b: &mut BottleFile| {
        b.go_on_with(2, 1, oc_testkit::now());
        Ok(())
    };
    b.store.update(b.id, moved).unwrap();
    let good_starts = |times: u32| {
        let keep = fs::read_to_string(b.layout().bottle(b.id).join("earlier/keep.toml")).unwrap();
        assert!(keep.contains(&format!("good = {times}")), "{keep}");
    };
    good_starts(0);
    b.run(&[]);
    let all = b.starts(2);
    assert_eq!(
        (all[0].outcome, all[1].outcome),
        (Outcome::Crashed, Outcome::Ended),
        "{all:#?}"
    );
    let p = b.entry();
    assert!(p.settings.graphics != Graphics::Automatic && p.fixed_by_itself && !p.fixes.is_empty());
    let known = b.known();
    assert_eq!(known.announce, Some(p.settings.graphics));
    assert_eq!(known.proven, [all[1].start.settings.clone()]);
    b.run(&[]);
    assert_eq!(b.starts(3)[2].outcome, Outcome::Ended);
    b.wait_for_nobody();
    // The one that crashed is none.
    good_starts(2);
}

#[test]
fn a_choice_of_the_person_is_not_touched() {
    let b = game(dies_on(&["wined3d"]));
    b.store
        .update(b.id, &mut |b| {
            b.programs[0].settings.graphics = Graphics::Compatible;
            Ok(())
        })
        .unwrap();
    let before = b.file();
    b.run(&[]);
    let all = b.starts(1);
    assert!(!all[0].acknowledged && all[0].start.failure.is_some());
    assert_eq!(b.file(), before);
}

#[test]
fn a_program_that_has_worked_is_left_alone() {
    let b = game(dies_on(&["dxmt"]));
    let (file, entry) = (b.file(), b.entry());
    let starts = Starts::new(b.layout().clone());
    starts
        .note_proven(&file, &entry, &settings_digest(&file, &entry))
        .unwrap();
    let known = b.known();
    b.run(&[]);
    let all = b.starts(1);
    assert!(all[0].start.failure.is_some() && !all[0].acknowledged, "{all:#?}");
    assert_eq!((b.known(), b.file()), (known, file));
    b.wait_for_nobody();
}

#[test]
fn a_missing_file_of_its_own_is_named() {
    let needs = |delayed| Behaviour {
        needs: vec![Need {
            dll: "fx-absent.dll".into(),
            delayed,
        }],
        ..Behaviour::default()
    };
    let b = game(needs(false));
    b.run(&[]);
    let all = b.starts(1);
    let failure = all[0].start.failure.clone().unwrap();
    assert!(!all[0].acknowledged);
    assert!(
        matches!(&failure.cause, Cause::MissingDll { dll, .. } if dll == "fx-absent.dll"),
        "{failure:?}"
    );
    b.wait_for_nobody();
}

#[test]
fn a_program_that_hangs_after_its_crash_and_never_had_a_window() {
    let b = game(Behaviour {
        hang_after_crash: true,
        ..dies_on(&["dxmt"])
    });
    let mut hangs = b.start();
    let all = b.starts(2);
    hangs.wait().unwrap();
    assert_eq!(all[0].outcome, Outcome::Crashed, "{all:#?}");
    assert!(all[0].acknowledged);
    b.wait_for_nobody();
}

#[test]
fn a_stop_ends_the_attempts() {
    let b = game(Behaviour {
        sleep_ms: 2000,
        ..dies_on(&["dxmt", "wined3d", "mullion"])
    });
    let before = b.file();
    b.run(&[]);
    wait_until("the second start", SOON, || b.sessions().len() == 2);
    fs::write(b.layout().stopping(b.id), "").unwrap();
    let all = b.starts(2);
    assert_eq!(all[1].outcome, Outcome::Stopped);
    assert_eq!(b.file(), before);
    assert!(b.known().trial.is_none() && b.known().failed.is_empty());
    b.wait_for_nobody();
}

/// Made with Unity: with the usual graphics its film has no pictures.
fn plays_a_film(seconds: u64, crash_on: &[&str]) -> Bottle {
    made_with_unity(seconds, crash_on, &[])
}
fn made_with_unity(seconds: u64, crash_on: &[&str], no_device_on: &[&str]) -> Bottle {
    let b = game(Behaviour {
        window: true,
        sleep_ms: seconds * 1000,
        film: Some(Film {
            log: r"C:\users\user\AppData\LocalLow\Fx Films\Rocket_ Two\Player.log".into(),
            missing_on: vec!["dxmt".into()],
            no_device_on: no_device_on.iter().map(|g| (*g).into()).collect(),
        }),
        ..dies_on(crash_on)
    });
    let data = b.fixture().with_file_name("fixture_Data");
    fs::create_dir(&data).unwrap();
    fs::write(data.join("app.info"), "Fx Films\nRocket: Two").unwrap();
    b
}

#[test]
fn a_film_without_pictures_at_the_start_leads_to_compatible_graphics() {
    let b = plays_a_film(12, &[]);
    b.run(&[]);
    let all = b.starts(2);
    let why = all[0].start.failure.as_ref().map(|f| &f.cause);
    assert_eq!(why, Some(&Cause::NoFilm), "{all:#?}");
    assert!(all[0].acknowledged && all[1].outcome == Outcome::Ended);
    let p = b.entry();
    assert!(p.settings.graphics == Graphics::Compatible && p.fixed_by_itself);
    assert_eq!(b.known().announce, Some(Graphics::Compatible));
    b.wait_for_nobody();
}

/// The message of a game without graphics stays until somebody clicks. That is no success, however long it takes.
#[test]
fn a_message_in_place_of_the_game_is_no_success() {
    let b = made_with_unity(40, &[], &["wined3d", "mullion"]);
    let before = b.file();
    b.run(&[]);
    let all = b.starts(3);
    assert!(all.iter().all(|s| s.outcome == Outcome::Crashed), "{all:#?}");
    let why = all[2].start.failure.as_ref().map(|f| &f.cause);
    assert_eq!(why, Some(&Cause::NoFilm), "the first one counts");
    assert!(!all[2].acknowledged);
    assert_eq!(b.file(), before);
    let known = b.known();
    assert!(known.proven.is_empty() && known.failed.len() == 2, "{known:?}");
    b.wait_for_nobody();
}

impl Bottle {
    fn has_worked(&self) {
        let (file, entry) = (self.file(), self.entry());
        Starts::new(self.layout().clone())
            .note_proven(&file, &entry, &settings_digest(&file, &entry))
            .unwrap();
    }
}

#[test]
fn a_film_without_pictures_later_changes_the_next_start() {
    let b = plays_a_film(12, &[]);
    b.has_worked();
    let before = b.file();
    b.run(&[]);
    assert_eq!(b.starts(1)[0].outcome, Outcome::Ended);
    assert_eq!(b.file(), before);
    assert_eq!(b.known().wish.map(|r| r.id), Some(FixId::CompatibleGraphics));

    b.run(&[]);
    assert_eq!(b.starts(2)[1].outcome, Outcome::Ended);
    assert_eq!(b.entry().settings.graphics, Graphics::Compatible);
    assert!(b.known().wish.is_none() && b.known().announce.is_some());
    b.wait_for_nobody();
}

#[test]
fn a_program_that_worked_opens_again_when_the_wish_was_wrong() {
    let b = plays_a_film(12, &["wined3d"]);
    b.has_worked();
    let before = b.file();
    b.run(&[]);
    b.starts(1);
    b.run(&[]);
    wait_until("the start as before", SOON, || b.sessions().len() == 3);
    let all = b.starts(3);
    assert_eq!(all[1].outcome, Outcome::Crashed);
    assert!(all[1].acknowledged && all[2].outcome == Outcome::Ended, "{all:#?}");
    assert_eq!(b.file(), before);
    // Not again and again.
    assert!(b.known().wish.is_none(), "{:?}", b.known());
    b.wait_for_nobody();
}

#[test]
fn a_window_without_a_sign_of_drawing_is_a_question() {
    let b = game(Behaviour {
        covers_screen: true,
        window: true,
        sleep_ms: 75_000,
        ..Behaviour::default()
    });
    // The behaviour lies behind the program.
    let file = fs::read(b.fixture()).unwrap();
    let plain = oc_testkit::Pe::new(Arch::X64).build();
    let draws = oc_testkit::Pe::new(Arch::X64).imports("d3d11.dll").build();
    fs::write(b.fixture(), [&draws, &file[plain.len()..]].concat()).unwrap();
    b.run(&[]);
    wait_until("the question", SOON * 2, || {
        b.sessions().first().is_some_and(|s| s.start.no_picture)
    });
    let end = b.starts(1).remove(0);
    assert!(!end.start.no_picture && end.outcome == Outcome::Ended, "{end:#?}");
    let known = b.known();
    assert!(known.asked_for_picture && known.proven.is_empty(), "{known:?}");
    b.wait_for_nobody();
}

#[test]
fn an_empty_window_that_the_person_closes_is_no_success() {
    let b = game(Behaviour {
        window: true,
        sleep_ms: 18_000,
        empty_on: vec!["dxmt".into()],
        ..Behaviour::default()
    });
    let before = b.file();
    b.run(&[]);
    b.starts(1);
    // The watcher notes it after the end of the session.
    b.wait_for_nobody();
    let known = b.known();
    assert!(known.proven.is_empty() && known.wish.is_some(), "{known:?}");
    assert_eq!(b.file(), before);

    b.run(&[]);
    b.starts(2);
    assert_ne!(b.entry().settings.graphics, Graphics::Automatic);
    b.wait_for_nobody();
}
