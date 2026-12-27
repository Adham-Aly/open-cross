//! Other disks, failures, launchers in use, and an end at any moment.

use super::*;

/// A disk of its own at the launchers folder.
struct Disk {
    image: PathBuf,
    at: PathBuf,
}

impl Disk {
    fn new(mac: &Mac, kind: &str) -> Self {
        let image = mac.dir.path().join(format!("{kind}.dmg"));
        fs::create_dir_all(&mac.l.launchers).unwrap();
        hdiutil(
            &["create", "-quiet", "-size", "40m", "-volname", "Test", "-fs", kind],
            &image,
        );
        let disk = Self {
            image,
            at: mac.l.launchers.clone(),
        };
        disk.attach("-readwrite");
        disk
    }

    fn attach(&self, how: &str) {
        let at = self.at.to_str().unwrap();
        hdiutil(&["attach", "-quiet", "-nobrowse", how, "-mountpoint", at], &self.image);
    }

    fn detach(&self) {
        hdiutil(&["detach", "-quiet", "-force"], &self.at);
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.detach();
    }
}

fn hdiutil(arguments: &[&str], file: &Path) {
    let done = Command::new("/usr/bin/hdiutil").args(arguments).arg(file).status();
    assert!(done.unwrap().success(), "{arguments:?}");
}

#[test]
fn launchers_can_lie_on_another_disk() {
    let mac = Mac::new();
    let _disk = Disk::new(&mac, "APFS");
    let hidden = |folder: &Path| names(folder).into_iter().filter(|n| n.contains("partial")).count();
    let mut b = bottle(vec![program("Chess")]);
    let app = build(&mac.l, &b, &b.programs[0]).unwrap();
    assert_eq!(app, mac.l.launchers.join("Chess.app"));
    assert_signed(&app);

    // Outdated, hidden and shown again.
    b.programs[0].class = ProgramClass::Game;
    assert_eq!(build(&mac.l, &b, &b.programs[0]).unwrap(), app);
    assert_signed(&app);
    b.programs[0].shown = false;
    let away = build(&mac.l, &b, &b.programs[0]).unwrap();
    assert!(away.starts_with(&mac.l.support) && !app.exists());
    b.programs[0].shown = true;
    assert_eq!(build(&mac.l, &b, &b.programs[0]).unwrap(), app);
    assert!(!away.exists());
    assert_eq!(hidden(&mac.l.launchers), 0);

    // What a kill leaves in the hidden folder is no launcher, and goes.
    let left = mac.l.launchers.join(format!(".{}.partial", b.programs[0].id));
    fs::create_dir(&left).unwrap();
    fs::rename(&app, left.join("new.app")).unwrap();
    assert!(paths(&mac.l).unwrap().is_empty());
    assert_eq!(repair_all(&mac.l, std::slice::from_ref(&b)).unwrap(), 1);
    assert_signed(&app);
    assert_eq!(hidden(&mac.l.launchers), 0);
    remove(&mac.l, b.programs[0].id).unwrap();
    assert!(!app.exists());
}

#[test]
fn a_disk_that_cannot_hold_launchers_is_named() {
    let mac = Mac::new();
    let _disk = Disk::new(&mac, "ExFAT");
    let b = bottle(vec![program("Chess")]);
    assert_eq!(build(&mac.l, &b, &b.programs[0]).unwrap_err().code, Code::NotApfs);
    assert!(!mac.names().iter().any(|n| n.contains("Chess") || n.contains("partial")));
}

#[test]
fn one_failure_does_not_stop_the_other_repairs() {
    let mac = Mac::new();
    let mut b = bottle(vec![program("Chess"), program("Editor")]);
    b.programs[0].shown = false;
    // A file where the folder for the first one should be.
    fs::create_dir_all(mac.l.bottle(b.id)).unwrap();
    fs::write(mac.l.bottle(b.id).join("launchers"), "").unwrap();
    // Reading that folder fails as a whole, so nothing is known about what exists and nothing is changed.
    assert_eq!(
        repair_all(&mac.l, std::slice::from_ref(&b)).unwrap_err().code,
        Code::Internal
    );
    assert!(mac.names().is_empty());

    fs::remove_file(mac.l.bottle(b.id).join("launchers")).unwrap();
    fs::set_permissions(mac.l.bottle(b.id), fs::Permissions::from_mode(0o555)).unwrap();
    let result = repair_all(&mac.l, std::slice::from_ref(&b));
    fs::set_permissions(mac.l.bottle(b.id), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(result.unwrap_err().code, Code::Internal);
    assert_eq!(mac.names(), ["Editor.app"]);
}

#[test]
fn a_missing_stub_is_reported_and_changes_nothing() {
    let mac = Mac::new();
    let b = bottle(vec![program("Chess")]);
    let app = build(&mac.l, &b, &b.programs[0]).unwrap();
    let before = snapshot(&app);
    fs::remove_file(mac.l.stub()).unwrap();
    assert_eq!(build(&mac.l, &b, &b.programs[0]).unwrap_err().code, Code::HelperMissing);
    assert_eq!(repair_all(&mac.l, &[b]).unwrap_err().code, Code::HelperMissing);
    assert_eq!(repair_all(&mac.l, &[]).unwrap(), 0);
    assert_eq!(snapshot(&app), before);
}

/// A new version of ours makes them anew at its first start. Until that is possible, the old ones go on working.
#[test]
fn a_launcher_that_cannot_be_made_anew_stays_as_it_is() {
    let mac = Mac::new();
    let disk = Disk::new(&mac, "APFS");
    let b = bottle(vec![program("Chess")]);
    let app = build(&mac.l, &b, &b.programs[0]).unwrap();
    let before = snapshot(&app);
    mac.install_stub(Path::new("/usr/bin/false"));
    let refused = |expected: Code| {
        let error = repair_all(&mac.l, std::slice::from_ref(&b)).unwrap_err();
        assert_eq!(error.code, expected, "{error}");
        assert_eq!(snapshot(&app), before);
        assert_signed(&app);
        assert!(!mac.names().iter().any(|n| n.contains("partial")), "{:?}", mac.names());
    };

    // Locked in Finder.
    let lock = |flag| {
        assert!(
            Command::new("/usr/bin/chflags")
                .arg(flag)
                .arg(&app)
                .status()
                .unwrap()
                .success()
        )
    };
    lock("uchg");
    refused(Code::Internal);
    lock("nouchg");

    let filler = mac.l.launchers.join("filler");
    let mut file = fs::File::create(&filler).unwrap();
    for size in [1 << 20, 1 << 12, 1] {
        while std::io::Write::write_all(&mut file, &vec![1; size]).is_ok() {}
    }
    refused(Code::DiskFull);
    drop(file);
    fs::remove_file(&filler).unwrap();

    disk.detach();
    disk.attach("-readonly");
    refused(Code::Internal);
}

/// Stops its process when a test ends early.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// This test program itself, doing what `task` says in `child_task`.
fn child(program: &Path, task: &str, mac: &Mac) -> Command {
    let mut command = Command::new(program);
    command
        .args(["--exact", "trouble::child_task"])
        .env("OC_CHILD_TASK", task)
        .env("OC_CHILD_DIR", mac.dir.path());
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// Does nothing unless another test here started it.
#[test]
fn child_task() {
    let (Ok(task), Some(dir)) = (env::var("OC_CHILD_TASK"), env::var_os("OC_CHILD_DIR")) else {
        return;
    };
    let dir = PathBuf::from(dir);
    if task == "wait" {
        fs::write(dir.join("started"), "").unwrap();
        // Until the other test closes this pipe, or is gone.
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        return;
    }
    // Renames, hides and shows the program, over and over, until somebody kills this process.
    let l = Layout::inside(&dir);
    let mut b: BottleFile = oc_bottles::files::read(&dir.join("test.toml")).unwrap();
    let mut round = 0;
    loop {
        round += 1;
        b.programs[0].name = format!("Name {}", ["A", "B"][round % 2]);
        b.programs[0].shown = round % 4 < 2;
        oc_bottles::files::write(&dir.join("test.toml"), &b).unwrap();
        build(&l, &b, &b.programs[0]).unwrap();
    }
}

#[test]
fn a_running_launcher_can_be_replaced() {
    let mac = Mac::new();
    mac.install_stub(&env::current_exe().unwrap());
    let b = bottle(vec![program("Chess")]);
    let app = build(&mac.l, &b, &b.programs[0]).unwrap();
    let mut running = Running(
        child(&app.join("Contents/MacOS/launcher"), "wait", &mac)
            .spawn()
            .unwrap(),
    );
    let begun = Instant::now();
    while !mac.dir.path().join("started").exists() {
        assert!(begun.elapsed() < Duration::from_secs(30) && running.0.try_wait().unwrap().is_none());
        thread::sleep(Duration::from_millis(10));
    }
    mac.install_stub(Path::new("/usr/bin/true"));
    assert_eq!(repair_all(&mac.l, std::slice::from_ref(&b)).unwrap(), 1);
    assert_signed(&app);
    remove(&mac.l, b.programs[0].id).unwrap();
    assert!(
        running.0.try_wait().unwrap().is_none(),
        "the running program was disturbed"
    );
}

#[test]
fn a_kill_at_any_moment_leaves_working_launchers() {
    let mac = Mac::new();
    let b = bottle(vec![program("Name A")]);
    oc_bottles::files::write(&mac.dir.path().join("test.toml"), &b).unwrap();
    build(&mac.l, &b, &b.programs[0]).unwrap();
    for round in 0..40 {
        let running = Running(child(&env::current_exe().unwrap(), "change", &mac).spawn().unwrap());
        thread::sleep(Duration::from_millis(60 + round * 13));
        drop(running);
        let mut left = apps(&mac.l.launchers);
        left.extend(apps(&mac.l.hidden_launchers(b.id)));
        assert!(matches!(left.len(), 1 | 2), "{left:?}");
        for app in &left {
            assert_signed(app);
            assert_eq!(launcher_file(app).program, b.programs[0].id);
        }
        // As the next start of the app does, from what the bottle file says.
        let b: BottleFile = oc_bottles::files::read(&mac.dir.path().join("test.toml")).unwrap();
        repair_all(&mac.l, std::slice::from_ref(&b)).unwrap();
        let (shown, hidden) = (mac.names(), names(&mac.l.hidden_launchers(b.id)));
        let (right, wrong) = if b.programs[0].shown {
            (shown, hidden)
        } else {
            (hidden, shown)
        };
        assert_eq!((right, wrong), (vec![format!("{}.app", b.programs[0].name)], vec![]));
        assert!(names(&mac.l.support.join("work")).is_empty());
        assert_eq!(repair_all(&mac.l, std::slice::from_ref(&b)).unwrap(), 0);
    }
}
