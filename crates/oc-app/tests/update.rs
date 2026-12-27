//! The Mac gets a newer macOS, and with it a newer engine. One test, because the version it pretends to have counts for the
//! whole process.

mod common;

use common::*;
use oc_app::{EngineView, JobPhase, JobWork, ProgramView, RetryWith, RunState, UiJobKind};
use oc_model::*;
use oc_testkit::{Behaviour, wait_until};
use std::{fs, path::PathBuf};

fn tree(s: &Service, p: &ProgramView) -> PathBuf {
    let b = s.bottle(p);
    s.layout().tree(b.id, b.live_tree)
}
fn code<T>(done: Result<T>) -> Code {
    done.err().expect("a refusal").code
}

#[test]
fn from_one_engine_to_the_next_and_not_back() {
    pretend_macos(Some("26.7"));
    let old = oc_engine::engine_id();
    let s = Service::with_release();
    let p = s.installed("Fx");
    assert_eq!(s.bottle(&p).engine, old);
    fs::write(tree(&s, &p).join("drive_c/save.dat"), "level 3").unwrap();
    let id = p.id.clone();

    // The set-up begins by itself. Until it is done, and also when it cannot be, everything goes on with the earlier engine.
    let blocked = no_internet(s.layout());
    let s = s.restarted_after(|| {
        pretend_macos(Some("27.1"));
        fs::write(&blocked, "").unwrap();
    });
    let new = oc_engine::engine_id();
    assert_ne!(old, new);
    let ready = |id: &EngineId| EngineView::Ready {
        version: id.0.trim_start_matches("mach9-").into(),
    };
    let jobs = s.app.library().unwrap().jobs;
    let setup = jobs
        .iter()
        .find(|j| j.kind == UiJobKind::Setup)
        .expect("the set-up")
        .id
        .clone();
    let failed = s.ended(&setup);
    assert_eq!(
        (failed.message.unwrap().code.as_str(), failed.work),
        ("engine-download", JobWork::Updating)
    );
    assert_eq!(s.app.library().unwrap().engine, ready(&old));
    let p = s.program(&id);
    assert!(p.problem.is_none() && p.state == RunState::Idle, "{p:?}");
    let meanwhile = s.installed("Added Meanwhile");
    assert_eq!(s.bottle(&meanwhile).engine, old);
    let mut open = s.session(&p);
    s.app.refresh();

    // The big file of the earlier engine goes with it, but not what both are made from.
    let [download, kept] = [
        &oc_engine::setup::outdated_downloads(&old)[0],
        &oc_engine::setup::downloads()[0],
    ]
    .map(|d| {
        let file = s.layout().archive(&d.sha256, &d.file_name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "").unwrap();
        file
    });
    fs::remove_file(&blocked).unwrap();
    // Whoever cancels it goes on as before, and it can begin again.
    let held = s.setup_hold.lock().unwrap();
    let cancelled = s.app.set_up_engine(None).unwrap();
    let begun = s.wait_job(&cancelled, "begin", |j| j.phase != JobPhase::Waiting);
    assert_eq!(begun.work, JobWork::Updating);
    assert!(
        s.app.library().unwrap().jobs.iter().all(|j| j.id != setup),
        "the failure is over"
    );
    s.app.cancel(&cancelled).unwrap();
    assert_eq!(s.ended(&cancelled).phase, JobPhase::Cancelled);
    drop(held);
    assert_eq!(s.app.library().unwrap().engine, ready(&old));
    s.done(&s.app.retry(&cancelled, RetryWith::Same).unwrap());
    wait_until("the engine", LONG, || s.app.library().unwrap().engine == ready(&new));

    // Every bottle moves by itself, with its files. Then nothing needs the earlier engine.
    // One that is open does so when its last program has ended.
    let moves = |p: &ProgramView| wait_until("the bottle to move", LONG, || s.bottle(p).engine == new);
    moves(&meanwhile);
    assert_eq!(s.bottle(&p).engine, old);
    // Another Mac is about to install something with the earlier one.
    let other_job = s.layout().jobs().join("other.toml");
    fs::write(&other_job, "").unwrap();
    open.ends(Outcome::Ended);
    moves(&p);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(s.layout().engine(&old).exists());
    let s = s.restarted_after(|| fs::remove_file(&other_job).unwrap());
    let p = s.program(&id);
    assert_eq!(
        fs::read_to_string(tree(&s, &p).join("drive_c/save.dat")).unwrap(),
        "level 3"
    );
    wait_until("the earlier engine to go", LONG, || !s.layout().engine(&old).exists());
    wait_until("its download to go", LONG, || !download.exists());
    assert!(kept.exists());

    // The newest engine is gone, and the earlier one is there: it would damage what the newer one has used.
    let before = s.bottle(&p);
    let l = s.layout().clone();
    let s = s.restarted_after(|| {
        fs::remove_file(l.engine_ready(&new)).unwrap();
        pretend_macos(Some("26.7"));
        mark_as_ready(&l, [old.clone()]);
        pretend_macos(Some("27.1"));
        fs::write(&blocked, "").unwrap();
    });
    assert_eq!(s.app.library().unwrap().engine, ready(&old));
    let p = s.program(&id);
    assert_eq!(code(s.app.save_settings(&id, p.settings.clone())), Code::EngineMissing);
    let file = s.file("Fx setup.exe", &Behaviour::installs("Fx", Behaviour::hangs()));
    let refused = s.ended(&s.app.install(&file, Some(&p.bottle), false).unwrap());
    let message = refused.message.unwrap();
    assert_eq!(message.title, "Fx needs the newer Windows engine");
    assert!(message.body.contains("nothing in it is changed"), "{}", message.body);
    assert_eq!(s.bottle(&p), before);
    let s = s.restarted_after(|| fs::remove_file(&blocked).unwrap());
    wait_until("the newest engine", LONG, || {
        s.app.library().unwrap().engine == ready(&new)
    });
    s.app.save_settings(&id, p.settings.clone()).unwrap();

    // The same folder on a Mac that has stayed behind: nothing is touched, and everybody is told why.
    let before = s.bottle(&p);
    let s = s.started_after(|| pretend_macos(Some("26.7")));
    let p = s.program(&id);
    let problem = p.problem.clone().expect("a problem");
    assert_eq!(
        (problem.code.as_str(), &problem.actions[..]),
        ("from-newer", &[Action::UpdateMac][..])
    );
    assert_eq!(code(s.app.open_program(&id)), Code::FromNewer);
    assert_eq!(code(s.app.duplicate(&id)), Code::FromNewer);
    assert!(s.app.report(&id).unwrap().contains(&new.0));
    // What somebody has made with it is only read.
    let copy = PathBuf::from(s.app.save_copy(&id, s.layout().home.to_str().unwrap()).unwrap());
    assert!(copy.is_dir());
    assert!(s.app.before_remove(&id).is_ok());
    assert_eq!(s.bottle(&p), before);
    assert!(s.layout().engine(&new).exists());

    let s = s.restarted_after(|| pretend_macos(None));
    assert!(s.program(&id).problem.is_none());
}
