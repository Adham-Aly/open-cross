//! The mock engine as the install transaction uses it.

use oc_model::*;
use oc_testkit::{
    Behaviour, MockEngine, MockFetcher, Operation, Pe, TestHome, behaviour::Need, registry, wait_until, write_program,
};
use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(10);
const SETUP: &str = r"D:\setup.exe";

struct Bench {
    engine: MockEngine,
    bottle: BottleFile,
    tree: PathBuf,
    _home: TestHome,
}

/// A bottle with the runner and an installer on drive D: that does this.
fn bench(setup: &Behaviour) -> Bench {
    let home = TestHome::new();
    let mut bottle = oc_testkit::bottle("Fx");
    let tree = home.tree(bottle.id, 1);
    fs::write(
        tree.join("drive_c/opencross/oc-runner.exe"),
        Pe::new(Arch::X64).console().build(),
    )
    .unwrap();
    let source = home.path().join("source");
    write_program(&source.join("setup.exe"), setup);
    bottle.folders.push(SharedFolder {
        letter: 'D',
        path: source,
        writable: false,
    });
    let engine = MockEngine::new(&home.layout);
    engine.apply_settings(&bottle, 1).unwrap();
    Bench {
        engine,
        bottle,
        tree,
        _home: home,
    }
}

impl Bench {
    fn plan(&self, command: &[&str]) -> LaunchPlan {
        let command: Vec<_> = command.iter().map(|word| word.to_string()).collect();
        self.engine.plan_command(&self.bottle, 1, &command, &[]).unwrap()
    }
    fn install_plan(&self) -> LaunchPlan {
        let job = format!("C:\\opencross\n\"{SETUP}\" /S\nC:\\opencross\\report.jsonl\n");
        fs::write(self.tree.join("drive_c/opencross/job.txt"), job).unwrap();
        self.plan(&[r"C:\opencross\oc-runner.exe", r"C:\opencross\job.txt"])
    }
    fn report(&self) -> Vec<serde_json::Value> {
        let text = fs::read_to_string(self.tree.join("drive_c/opencross/report.jsonl")).unwrap();
        text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }
}

#[test]
fn installs_and_reports() {
    let child = oc_testkit::behaviour::Spawn {
        behaviour: Some(Behaviour {
            sleep_ms: 1200,
            ..Behaviour::default()
        }),
        ..Default::default()
    };
    let setup = Behaviour {
        exit: 3010,
        spawn: vec![child],
        ..Behaviour::installs("Fx", Behaviour::hangs())
    };
    let b = bench(&setup);
    let output = b.engine.run(&b.install_plan(), Some(LIMIT)).unwrap();
    assert_eq!(output.exit, 0, "{}", output.output);

    let report = b.report();
    let events: Vec<_> = report.iter().map(|line| line["ev"].as_str().unwrap()).collect();
    assert_eq!(events, ["start", "new", "exit", "alive", "alive", "exit", "end"]);
    assert_eq!(report[0]["image"], SETUP);
    assert_eq!((&report[2]["code"], &report[2]["main"]), (&3010.into(), &true.into()));
    assert_eq!(report[3]["procs"][0]["pid"], report[1]["pid"]);
    assert_eq!(report[6]["code"], 3010);

    assert!(b.tree.join("drive_c/Program Files/Fx/Fx.exe").is_file());
    assert!(b.tree.join("drive_c/users/Public/Desktop/Fx.lnk").is_file());
    // The session is idle but there, and has the registry, until it is stopped.
    let key = r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall\Fx";
    assert!(
        b.engine
            .session(&b.tree)
            .unwrap()
            .unwrap()
            .processes
            .iter()
            .all(|p| p.system)
    );
    assert_eq!(
        b.engine.apply_settings(&b.bottle, 1).unwrap_err().code,
        Code::BottleBusy
    );
    assert_eq!(registry::value(&b.tree, key, "DisplayName"), None);
    b.engine.stop_and_confirm(&b.tree, LIMIT).unwrap();
    assert_eq!(b.engine.session(&b.tree).unwrap(), None);
    assert_eq!(
        registry::value(&b.tree, key, "DisplayName"),
        Some(registry::Value::Text("Fx".into()))
    );
}

#[test]
fn commands_and_exit_codes() {
    let b = bench(&Behaviour::exits(3010));
    let run = |command: &[&str]| b.engine.run(&b.plan(command), Some(LIMIT)).unwrap();
    assert_eq!(run(&[SETUP]).exit, 194);
    assert_eq!(run(&["cmd", "/c", "exit", "7"]).exit, 7);
    assert_eq!(run(&["cmd", "/c", "echo", "hello"]).output, "hello\n");
    assert_eq!(run(&[r"C:\missing.exe"]).exit, 53);
    assert_eq!(
        run(&[
            "reg",
            "add",
            r"HKCU\Software\Fx",
            "/v",
            "A",
            "/t",
            "REG_DWORD",
            "/d",
            "0x10",
            "/f"
        ])
        .exit,
        0
    );
    assert!(
        run(&["reg", "query", r"HKCU\Software\Fx", "/v", "a"])
            .output
            .contains("REG_DWORD    0x10")
    );
    assert_eq!(run(&["reg", "delete", r"HKCU\Software\Fx", "/f"]).exit, 0);
    assert_eq!(run(&["reg", "query", r"HKCU\Software\Fx"]).exit, 1);
}

#[test]
fn a_hanging_installer_is_cancelled_or_stopped() {
    let b = bench(&Behaviour::hangs());
    let plan = b.install_plan();
    let cancel = CancelToken::default();
    thread::scope(|scope| {
        let run = scope.spawn(|| b.engine.run_until(&plan, None, &cancel));
        b.engine.wait_for(&b.tree, "setup.exe");
        cancel.cancel();
        assert_eq!(run.join().unwrap().unwrap_err().code, Code::Cancelled);
    });
    // Only the runner has ended.
    assert_eq!(b.engine.running(&b.tree), [SETUP]);
    b.engine.stop_and_confirm(&b.tree, LIMIT).unwrap();
    assert_eq!(b.engine.running(&b.tree), [""; 0]);

    let late = b.engine.run(&b.plan(&[SETUP]), Some(Duration::from_millis(50)));
    assert_eq!(late.unwrap_err().code, Code::DidNotStop);
    thread::scope(|scope| {
        let run = scope.spawn(|| b.engine.run(&plan, None));
        b.engine.wait_for(&b.tree, "setup.exe");
        b.engine.stop_and_confirm(&b.tree, LIMIT).unwrap();
        assert_ne!(run.join().unwrap().unwrap().exit, 0);
    });
}

#[test]
fn fails_and_dies_on_request() {
    let b = bench(&Behaviour::hangs());
    b.engine.fail_next(Operation::Stop, Code::DidNotStop);
    assert_eq!(
        b.engine.stop_and_confirm(&b.tree, LIMIT).unwrap_err().code,
        Code::DidNotStop
    );
    b.engine.stop_and_confirm(&b.tree, LIMIT).unwrap();

    let plan = b.install_plan();
    b.engine.die_next(Operation::Run);
    assert!(catch_unwind(AssertUnwindSafe(|| b.engine.run(&plan, None))).is_err());
    // As after a real crash, the installer goes on.
    b.engine.wait_for(&b.tree, "setup.exe");
    let last = b.engine.calls().pop().unwrap();
    assert_eq!(
        (last.operation, last.tree, last.command),
        (Operation::Run, b.tree.clone(), plan.args)
    );
    b.engine.stop_and_confirm(&b.tree, LIMIT).unwrap();
}

#[test]
fn a_program_without_a_dll_it_needs() {
    let need = |delayed| Behaviour {
        needs: vec![Need {
            dll: "Fx-Absent.dll".into(),
            delayed,
        }],
        ..Behaviour::exits(3)
    };
    for (delayed, says, code) in [
        (false, "Library Fx-Absent.dll (which is needed by", 0xc000_0135_u32),
        (true, "Unhandled exception 0xc06d007e in thread", 0xc06d_007e),
    ] {
        let b = bench(&need(delayed));
        let output = b.engine.run(&b.plan(&[SETUP]), None).unwrap();
        assert!(output.output.contains(says), "{}", output.output);
        assert_eq!(output.exit, (code & 0xff) as i32);
        // For other processors the folder is another one.
        for (folder, exit) in [("syswow64", (code & 0xff) as i32), ("system32", 3)] {
            let dll = b.tree.join("drive_c/windows").join(folder).join("fx-absent.dll");
            fs::write(dll, "").unwrap();
            assert_eq!(b.engine.run(&b.plan(&[SETUP]), None).unwrap().exit, exit, "{folder}");
        }
    }
}

#[test]
fn a_crash_on_some_graphics() {
    let on = |graphics: &str| Behaviour {
        crash_on: vec![graphics.into()],
        crash_in: Some("d3d9.dll".into()),
        ..Behaviour::default()
    };
    let b = bench(&on("default"));
    let output = b.engine.run(&b.plan(&[SETUP]), None).unwrap();
    assert_eq!(output.exit, 5);
    assert!(output.output.contains("in d3d9.dll (+0x"), "{}", output.output);
    let b = bench(&on("wined3d"));
    assert_eq!(b.engine.run(&b.plan(&[SETUP]), None).unwrap().exit, 0);
}

#[test]
fn an_idle_session_ends_by_itself() {
    let b = bench(&Behaviour {
        sleep_ms: 100,
        ..Behaviour::default()
    });
    thread::scope(|scope| {
        scope.spawn(|| b.engine.run(&b.plan(&[SETUP]), None).unwrap());
        b.engine.wait_for(&b.tree, "setup.exe");
    });
    assert!(b.engine.session(&b.tree).unwrap().is_some());
    let began = Instant::now();
    wait_until("the end of the session", LIMIT, || {
        b.engine.session(&b.tree).unwrap().is_none()
    });
    assert!(began.elapsed() > Duration::from_secs(3));
}

#[test]
fn fetcher_has_what_it_is_given() {
    struct Silent;
    impl Progress for Silent {
        fn report(&self, _: Step, _: u64, _: Option<u64>) {}
    }
    let home = TestHome::new();
    let fetcher = MockFetcher::new(&home.layout);
    let d = Download {
        url: "https://example.com/a.exe".into(),
        file_name: "a.exe".into(),
        sha256: "00".into(),
        size: 0,
    };
    let fetch = || fetcher.fetch(&d, &Silent, &CancelToken::default());
    assert_eq!(fetch().unwrap_err().code, Code::DownloadFailed);
    fetcher.serve("a.exe", b"content".to_vec());
    fetcher.fail_next(Code::HashMismatch);
    assert_eq!(fetch().unwrap_err().code, Code::HashMismatch);
    assert_eq!(fetch().unwrap(), home.layout.archive("00", "a.exe"));
    assert_eq!(fs::read(fetch().unwrap()).unwrap(), b"content");
}
