//! The library with many programs: how fast it is, and that it only speaks up when something is new.

mod common;

use common::*;
use oc_app::Event;
use oc_model::*;
use oc_testkit::wait_until;
use std::{
    fs,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

const PROGRAMS: usize = 100;

fn old_session(program: ProgramId, main_start: u64) -> SessionFile {
    SessionFile {
        schema: 1,
        program: Some(program),
        tree: 1,
        main_pid: 1,
        main_start,
        owns_session: true,
        started: main_start,
        ended: Some(main_start + 1),
        window_seen: true,
        outcome: Outcome::Ended,
        acknowledged: false,
        start: Default::default(),
        log: "/nowhere/1.log".into(),
    }
}

/// Puts bottles with one program and a few sessions each into the folders, without the service.
fn fill(s: &Service) {
    let store = oc_bottles::Store::new(s.layout().clone());
    for n in 0..PROGRAMS {
        let name = format!("Program {n}");
        let mut b = oc_testkit::bottle(&name);
        b.files_folder = name.clone();
        b.live_tree = 1;
        b.programs = vec![oc_testkit::program(&name, r"C:\a.exe")];
        fs::create_dir_all(s.layout().tree(b.id, 1).join("drive_c")).unwrap();
        store.save(&b).unwrap();
        for start in 1..=3 {
            store.save_session(b.id, &old_session(b.programs[0].id, start)).unwrap();
        }
    }
}

#[test]
fn a_hundred_programs_are_there_at_once() {
    let s = Arc::new(Service::new());
    fill(&s);
    wait_until("all programs", LONG, || s.programs().len() == PROGRAMS);
    // Until sizes and notices are in.
    wait_until("the background to finish", LONG, || {
        s.programs().iter().all(|p| p.size_bytes.is_some())
    });
    let mut times: Vec<_> = (0..50)
        .map(|_| {
            let start = Instant::now();
            assert_eq!(s.app.library().unwrap().programs.len(), PROGRAMS);
            start.elapsed()
        })
        .collect();
    times.sort();
    println!("library(): median {:?}, longest {:?}", times[25], times[49]);
    assert!(times[25] < Duration::from_millis(50), "{times:?}");

    // Nothing changes: nothing is told, although the files are looked at every second.
    thread::sleep(Duration::from_millis(1500));
    s.heard.clear();
    thread::sleep(Duration::from_millis(3000));
    assert_eq!(s.heard.all(), []);

    // One change is one event, and calls from within the event work.
    let id = s.programs()[0].id.clone();
    let (tell, told) = mpsc::channel();
    let weak = Arc::downgrade(&s);
    s.heard.listen(move |e| {
        if *e == Event::LibraryChanged
            && let Some(s) = weak.upgrade()
        {
            let _ = tell.send(s.app.library().unwrap().programs.iter().any(|p| p.name == "New"));
        }
    });
    s.app.rename(&id, "New").unwrap();
    assert!(told.recv_timeout(LONG).unwrap());
    s.heard.listen(|_| {});
}
