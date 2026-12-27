//! A whole session of the fake engine, seen from outside.

use oc_model::*;
use oc_testkit::{Behaviour, TestHome, wait_until, write_program};
use std::{
    os::unix::fs::MetadataExt,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

const LIMIT: Duration = Duration::from_secs(20);

#[test]
fn a_session_from_start_to_end() {
    let home = TestHome::new();
    let engine = home.with_fake_engine();
    let tree = home.tree(BottleId::new(), 1);
    let sleeper = Behaviour {
        sleep_ms: 60_000,
        ..Behaviour::default()
    };
    write_program(&tree.join("drive_c/Game/start.exe"), &sleeper);

    let user = rustix::process::getuid().as_raw();
    let place = tree.metadata().unwrap();
    let server = format!("/private/tmp/.wine-{user}/server-{:x}-{:x}", place.dev(), place.ino());
    let mut game = Command::new("/usr/bin/sandbox-exec")
        .args(["-D", &format!("SERVER={server}"), "-p"])
        .arg(
            "(version 1)(allow default)(deny file-read* file-write* (subpath \"/private/tmp\"))\
             (allow file-read-metadata file-write-create (path-ancestors (param \"SERVER\")))\
             (allow file-read* file-write* (subpath (param \"SERVER\")))",
        )
        .arg(engine.join("wine/bin/wine"))
        .arg("C:\\Game\\start.exe")
        .env_clear()
        .env("WINEPREFIX", &tree)
        .current_dir(tree.join("drive_c/Game"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    let list = |tree: &Path| oc_proc::processes_of(&engine, tree).unwrap();
    let user_programs = || list(&tree).into_iter().filter(|p| !p.system).collect::<Vec<_>>();
    // Before it shows its Windows name it is a program of the engine under its Mac name.
    wait_until("the game", LIMIT, || {
        user_programs().iter().any(|p| p.image == "C:\\Game\\start.exe")
    });
    wait_until("the services", LIMIT, || {
        list(&tree).iter().any(|p| p.image.ends_with("services.exe"))
    });

    let holder = oc_proc::lock_holder(&Path::new(&server).join("lock")).unwrap();
    let session = list(&tree);
    // Programs that start at the same moment each start a server, and those without the lock end again.
    let holder = session.iter().find(|p| Some(p.pid) == holder).unwrap();
    assert_eq!((&*holder.image, holder.system), ("wineserver", true));
    // A service that is just starting looks like a program of the user for a moment.
    let mut programs = vec![];
    wait_until("nothing but the game", LIMIT, || {
        programs = user_programs();
        programs.len() == 1
    });
    assert_eq!(programs[0].pid, game.id() as i32);

    oc_proc::kill(&programs[0], libc::SIGKILL).unwrap();
    assert!(
        oc_proc::End::of(programs[0].pid, programs[0].start)
            .unwrap()
            .wait(LIMIT)
            .unwrap()
    );
    game.wait().unwrap();
    wait_until("the idle session to end", LIMIT, || list(&tree).is_empty());
    assert_eq!(oc_proc::lock_holder(&Path::new(&server).join("lock")).unwrap(), None);
}
