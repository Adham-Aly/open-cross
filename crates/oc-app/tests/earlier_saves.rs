//! What was saved before the Mac got a newer engine can be brought back. In a process of its own, because of the version of macOS
//! that it pretends to have.

mod common;

use common::*;
use oc_app::{EarlierKind, ProgramView, RunState};
use oc_model::*;
use oc_testkit::wait_until;
use std::{fs, path::PathBuf};

fn slot(s: &Service, p: &ProgramView) -> PathBuf {
    s.layout()
        .program_files(&s.bottle(p).files_folder)
        .join("Saved Games/slot.sav")
}
fn write(path: PathBuf, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
fn kinds(s: &Service, id: &str) -> Vec<EarlierKind> {
    s.program(id).earlier_saves.iter().map(|e| e.kind).collect()
}

#[test]
fn from_before_an_update_and_back_again() {
    use EarlierKind::*;
    pretend_macos(Some("26.7"));
    let s = Service::with_release();
    let (fx, steam) = (s.installed("Fx"), with_steam(&s));
    add_game(&s, "Half");
    let mut running = s.session(&steam);
    wait_until("the game", LONG, || game(&s).is_some());
    running.ends(Outcome::Ended);
    wait_until("the end of Steam", LONG, || {
        s.program(&steam.id).state == RunState::Idle
    });
    let half = game(&s).unwrap();
    for p in [&fx, &steam] {
        write(slot(&s, p), "level 1");
        assert!(s.program(&p.id).earlier_saves.is_empty());
    }

    let s = s.restarted_after(|| pretend_macos(Some("27.1")));
    for p in [&fx, &steam] {
        wait_until("the copy", LONG, || !s.program(&p.id).earlier_saves.is_empty());
        assert_eq!(kinds(&s, &p.id), [BeforeMacosUpdate]);
        write(slot(&s, p), "level 7");
    }
    // Steam has the one of all its games.
    assert!(kinds(&s, &half.id).is_empty());
    let first = s.program(&fx.id).earlier_saves.remove(0);
    assert!(first.bytes >= 7 && first.from > 1_700_000_000);

    let back = |id: &str| s.app.bring_earlier_saves_back(&fx.id, id);
    assert_eq!(back("1").unwrap_err().code, Code::NotFound);
    let open = s.session(&fx);
    s.app.refresh();
    back(&first.id).unwrap();
    drop(open);
    assert_eq!(fs::read_to_string(slot(&s, &fx)).unwrap(), "level 1");
    assert_eq!(kinds(&s, &fx.id), [BeforeBringingBack, BeforeMacosUpdate]);
    let newest = s.program(&fx.id).earlier_saves.remove(0);
    back(&newest.id).unwrap();
    assert_eq!(fs::read_to_string(slot(&s, &fx)).unwrap(), "level 7");
    assert_eq!(kinds(&s, &fx.id).len(), 2);
    assert_eq!(fs::read_to_string(slot(&s, &steam)).unwrap(), "level 7");

    // A copy of the program was never opened with the earlier engine.
    let known: Vec<_> = s.programs().into_iter().map(|p| p.id).collect();
    s.app.duplicate(&fx.id).unwrap();
    let copy = s.programs().into_iter().find(|p| !known.contains(&p.id)).unwrap();
    assert!(copy.earlier_saves.is_empty());
    assert_eq!(fs::read_to_string(slot(&s, &copy)).unwrap(), "level 7");

    // Nothing of them outlives the program.
    let folder = s.layout().bottle(s.bottle(&fx).id);
    s.app.remove(&fx.id).unwrap();
    assert!(!folder.exists());

    // Here it is only shown.
    let s = s.restarted_after(|| pretend_macos(Some("26.7")));
    let steam = s.program(&steam.id);
    assert!(steam.earlier_saves.is_empty());
    let refused = s.app.bring_earlier_saves_back(&steam.id, &first.id);
    assert_eq!(refused.unwrap_err().code, Code::FromNewer);
}
