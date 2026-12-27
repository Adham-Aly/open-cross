//! The Mac gets a newer engine that cannot take a program over. In a process of its own, because of the version of macOS that it
//! pretends to have.

mod common;

use common::*;
use oc_app::{JobPhase, ProgramView};
use oc_model::*;
use oc_testkit::{Behaviour, Operation, wait_until};
use std::{fs, path::Path};

/// The engine reports success, and one of its files is missing.
fn spoil(tree: &Path) {
    fs::remove_file(tree.join("drive_c/windows/system32/user32.dll")).unwrap();
}

fn save(s: &Service, p: &ProgramView) -> String {
    let b = s.bottle(p);
    fs::read_to_string(s.layout().tree(b.id, b.live_tree).join("drive_c/save.dat")).unwrap()
}

#[test]
fn it_goes_on_with_the_engine_it_has() {
    pretend_macos(Some("26.7"));
    let old = oc_engine::engine_id();
    let s = Service::with_release();
    let p = s.installed("Fx");
    let before = s.bottle(&p);
    fs::write(s.layout().tree(before.id, 1).join("drive_c/save.dat"), "level 3").unwrap();
    s.engine.after_next_settings(spoil);
    let s = s.restarted_after(|| pretend_macos(Some("27.1")));
    let new = oc_engine::engine_id();
    let failed = || s.bottle(&p).failed_move.is_some_and(|f| f.to == new);
    wait_until("the move to fail", LONG, failed);
    let stays = || {
        let now = s.bottle(&p);
        assert_eq!(
            (&now.engine, now.live_tree, save(&s, &p).as_str()),
            (&old, 1, "level 3")
        );
        assert_eq!(
            fs::read_dir(s.layout().bottle(now.id).join("trees")).unwrap().count(),
            1
        );
        assert!(s.layout().engine(&old).exists());
        let shown = s.program(&p.id);
        assert!(shown.problem.is_none());
        let notice = shown.engine_notice.expect("a notice");
        assert_eq!(notice.title, "Fx runs as it did before the update");
        assert_eq!(notice.actions, [Action::Retry, Action::CopyReport]);
    };
    s.app.refresh();
    stays();

    // Nobody waits for the same again each time that the program has ended.
    let tries = || {
        s.engine
            .calls()
            .iter()
            .filter(|c| c.operation == Operation::ApplySettings)
            .count()
    };
    let play = || {
        let mut open = s.session(&p);
        s.app.refresh();
        open.ends(Outcome::Ended);
        s.app.refresh();
    };
    let before = tries();
    play();
    std::thread::sleep(std::time::Duration::from_secs(1));
    assert_eq!(tries(), before);
    stays();

    // For an install it is tried again, and then the person is told.
    let install = || {
        let file = s.file("Fx setup.exe", &Behaviour::installs("Fx", Behaviour::hangs()));
        s.ended(&s.app.install(&file, Some(&p.bottle), false).unwrap())
    };
    s.engine.after_next_settings(spoil);
    let message = install().message.expect("a message");
    assert!(
        message.body.contains("could not go on with the newer part"),
        "{}",
        message.body
    );
    stays();
    // The same when the person asks for it.
    s.engine.fail_next(Operation::ApplySettings, Code::DiskFull);
    assert_eq!(s.app.move_to_newest_engine(&p.id).unwrap_err().code, Code::DiskFull);
    stays();
    s.app.move_to_newest_engine(&p.id).unwrap();
    assert_eq!(
        (s.bottle(&p).engine, s.program(&p.id).engine_notice),
        (new.clone(), None)
    );
    assert_eq!(install().phase, JobPhase::Done);
    let now = s.bottle(&p);
    assert_eq!((&now.engine, now.failed_move, now.live_tree), (&new, None, 3));
    assert_eq!(save(&s, &p), "level 3");
    play();
    wait_until("the earlier engine to go", LONG, || !s.layout().engine(&old).exists());
}
