//! The fake engine as the app starts it: through the helper, in the sandbox.

use oc_model::*;
use oc_testkit::{
    Behaviour, TestHome,
    behaviour::{Spawn, Write},
    registry, write_program,
};
use std::{
    fs,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

#[test]
fn a_whole_session_in_the_sandbox() {
    let home = TestHome::new();
    home.with_helper();
    let engine = home.with_fake_engine();
    let l = &home.layout;
    let bottle = oc_testkit::bottle("Fx");
    let tree = home.tree(bottle.id, 1);
    for folder in [l.requests(bottle.id), l.program_files("Fx")] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(l.rules(bottle.id), "exe=*;metal_hud=true\n").unwrap();
    let link = Behaviour {
        open_url: Some("https://example.com/".into()),
        ..Behaviour::default()
    };
    let install = Behaviour {
        spawn: vec![Spawn {
            behaviour: Some(link),
            ..Spawn::default()
        }],
        exit: 3010,
        ..Behaviour::installs("Fx", Behaviour::hangs())
    };
    write_program(&tree.join("drive_c/setup.exe"), &install);
    let outside = l.home.join("outside.txt");
    std::os::unix::fs::symlink(&l.home, tree.join("dosdevices/m:")).unwrap();
    let escape = Behaviour {
        writes: vec![Write::from(r"M:\outside.txt")],
        ..Behaviour::default()
    };
    write_program(&tree.join("drive_c/escape.exe"), &escape);

    let run = |args: &[&str]| {
        let env = [
            ("WINEPREFIX", tree.clone()),
            ("WINE_COMPATDB_FILE", l.rules(bottle.id)),
            ("OPENCROSS_REQUESTS", l.requests(bottle.id)),
        ];
        let plan = LaunchPlan {
            program: engine.join("wine/bin/wine"),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            env: env
                .map(|(name, value)| (name.into(), value.to_str().unwrap().into()))
                .into(),
            cwd: tree.join("drive_c"),
            sandbox: SandboxSpec {
                engine: engine.clone(),
                tree: tree.clone(),
                rules: l.rules(bottle.id),
                helper: l.helper(),
                requests: l.requests(bottle.id),
                read_only: Vec::new(),
                read_write: vec![l.program_files("Fx")],
                launcher: None,
                faces: None,
                loader: None,
            },
        };
        let file = l.support.join("work/plan.json");
        fs::write(&file, serde_json::to_vec(&plan).unwrap()).unwrap();
        let (reader, writer) = std::io::pipe().unwrap();
        // The session keeps the pipe open for longer than the program lives.
        let log = thread::spawn(|| std::io::read_to_string(reader).unwrap());
        let mut helper = Command::new(l.helper());
        helper.args(["run", "--plan"]).arg(&file).stdin(Stdio::null());
        let status = helper
            .stdout(writer.try_clone().unwrap())
            .stderr(writer)
            .status()
            .unwrap();
        (status.code(), log)
    };
    let browser = format!("\"{}\" open-url", l.helper().display());
    let key = r"HKCU\Software\Wine\WineBrowser";
    let done = [
        (0, run(&["reg", "add", key, "/v", "Browsers", "/d", &browser, "/f"])),
        (194, run(&[r"C:\setup.exe", "/S"])),
        (70, run(&[r"C:\escape.exe"])),
    ];
    oc_testkit::wait_until("the web link", Duration::from_secs(10), || {
        fs::read_dir(l.requests(bottle.id)).unwrap().next().is_some()
    });
    // As the adapter does it: outside the sandbox, with only this variable.
    let mut stop = Command::new(engine.join("wine/bin/wineserver"));
    assert!(
        stop.arg("-k")
            .env_clear()
            .env("WINEPREFIX", &tree)
            .status()
            .unwrap()
            .success()
    );
    for (expected, (exit, log)) in done {
        assert_eq!(exit, Some(expected), "{}", log.join().unwrap());
    }
    assert!(!outside.exists());
    assert!(tree.join("drive_c/users/Public/Desktop/Fx.lnk").is_file());
    let entry = r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall\Fx";
    assert_eq!(
        registry::value(&tree, entry, "DisplayName"),
        Some(registry::Value::Text("Fx".into()))
    );
}
