//! What scripts rely on: one JSON value on the output, 0 for a result, 1 for an error, 2 for wrong usage.

use assert_cmd::Command;
use oc_model::{Arch, Layout};
use oc_testkit::{Behaviour, Pe, built_program, fake_engine, processes_in, wait_until, write_program};
use serde_json::Value;
use std::{
    fs, io,
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Stdio},
    time::Duration,
};
use tempfile::TempDir;

struct Place(TempDir);
impl Place {
    fn new() -> Self {
        let place = tempfile::tempdir().unwrap();
        let bin = place.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        for name in ["opencross-helper", "opencross-launcher"] {
            fs::copy("/usr/bin/true", bin.join(name)).unwrap();
        }
        fs::write(bin.join("oc-runner.exe"), Pe::new(Arch::X64).console().build()).unwrap();
        Self(place)
    }
    fn path(&self) -> &Path {
        self.0.path()
    }
    fn ocx(&self, arguments: &[&str]) -> Command {
        let mut command = Command::cargo_bin("ocx").unwrap();
        command
            .env("OPENCROSS_HOME", self.path().join("home"))
            .env_remove("OPENCROSS_FAKE_ENGINE")
            .arg("--bin-dir")
            .arg(self.path().join("bin"))
            .args(arguments);
        command
    }
    fn answer(&self, arguments: &[&str], code: i32) -> Value {
        let done = self.ocx(arguments).assert().code(code);
        serde_json::from_slice(&done.get_output().stdout).unwrap()
    }
}

#[test]
fn a_mac_that_cannot_run_windows_programs_is_told_so_and_nothing_is_touched() {
    let place = Place::new();
    for (mac, code) in [
        ("26.5.2 arm64 missing", "mac-too-old"),
        ("27.1 arm64 no", "mac-unsuitable"),
        ("26.6 intel missing", "not-apple-silicon"),
    ] {
        let done = place.ocx(&["list"]).env("OPENCROSS_TEST_MAC", mac).assert().code(1);
        let answer: Value = serde_json::from_slice(&done.get_output().stdout).unwrap();
        assert_eq!(answer["code"], code, "{answer}");
        assert!(!place.path().join("home/support/bin").exists());
    }
    place
        .ocx(&["list"])
        .env("OPENCROSS_TEST_MAC", "26.6 arm64 yes")
        .assert()
        .code(0);
    assert!(place.path().join("home/support/bin").exists());
}

#[test]
fn results_and_errors_are_json() {
    let place = Place::new();
    let library = place.answer(&["list"], 0);
    assert_eq!(library["engine"]["state"], "missing");
    assert_eq!(library["programs"], Value::Array(Vec::new()));

    let file = place.path().join("setup.exe");
    write_program(&file, &Behaviour::default());
    let offer = place.answer(&["inspect", file.to_str().unwrap()], 0);
    assert_eq!(offer["path"], file.to_str().unwrap());

    let failed = place.answer(&["stop", "Nothing"], 1);
    assert_eq!(failed["code"], "not-found");
    let failed = place.answer(&["install", file.to_str().unwrap()], 1);
    assert_eq!(failed["code"], "engine-missing", "{failed}");
}

#[test]
fn wrong_usage_touches_nothing() {
    let place = Place::new();
    place.ocx(&["dance"]).assert().code(2);
    assert!(!place.path().join("home").exists());

    // Never the folders of a real user.
    let done = place.ocx(&["list"]).env_remove("OPENCROSS_HOME").assert().code(1);
    let failed: Value = serde_json::from_slice(&done.get_output().stdout).unwrap();
    assert!(failed["detail"].as_str().unwrap().contains("OPENCROSS_HOME"));
}

impl Drop for Place {
    /// What a failed test left running.
    fn drop(&mut self) {
        for pid in processes_in(&fs::canonicalize(self.path()).unwrap()) {
            // SAFETY: only a number is passed; its program lies in this test's own folder.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }
}

/// `ocx` with these arguments, on its way. It ends with the test in any case.
struct Working(Option<Child>);
impl Working {
    fn new(place: &Place, engine: &Path, arguments: &[&str]) -> Self {
        let mut command = std::process::Command::new(assert_cmd::cargo::cargo_bin("ocx"));
        command
            .env("OPENCROSS_HOME", place.path().join("home"))
            .env("OPENCROSS_FAKE_ENGINE", engine)
            .arg("--bin-dir")
            .arg(place.path().join("bin"))
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        // SAFETY: `signal` may be called between fork and exec.
        unsafe {
            // A shell lets what it starts with `&` ignore Ctrl-C, and these tests may run that way.
            command.pre_exec(|| match libc::signal(libc::SIGINT, libc::SIG_DFL) {
                libc::SIG_ERR => Err(io::Error::last_os_error()),
                _ => Ok(()),
            });
        }
        Self(Some(command.spawn().unwrap()))
    }
    /// What it says after one Ctrl-C.
    #[track_caller]
    fn interrupted(mut self) -> Value {
        let child = self.0.as_mut().unwrap();
        // SAFETY: it has not been waited for, so the ID is still its own.
        assert_eq!(unsafe { libc::kill(child.id().try_into().unwrap(), libc::SIGINT) }, 0);
        wait_until("ocx to end", Duration::from_secs(20), || {
            child.try_wait().unwrap().is_some()
        });
        let done = self.0.take().unwrap().wait_with_output().unwrap();
        assert_eq!(done.status.code(), Some(1));
        serde_json::from_slice(&done.stdout).unwrap()
    }
}
impl Drop for Working {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn one_interruption_is_enough() {
    let place = Place::new();
    let engine = place.path().join("fake-engine");
    fake_engine(&engine).unwrap();
    fs::copy(
        built_program("opencross-helper").unwrap(),
        place.path().join("bin/opencross-helper"),
    )
    .unwrap();
    let file = place.path().join("Fx.exe");
    write_program(&file, &Behaviour::hangs());
    let ocx = |arguments: &[&str]| {
        let mut command = place.ocx(arguments);
        let done = command.env("OPENCROSS_FAKE_ENGINE", &engine).assert().code(0);
        serde_json::from_slice::<Value>(&done.get_output().stdout).unwrap()
    };
    ocx(&["setup"]);
    ocx(&["install", file.to_str().unwrap()]);
    let l = Layout::inside(&fs::canonicalize(place.path().join("home")).unwrap());

    // It puts back what is missing of our programs once it listens.
    fs::remove_file(l.helper()).unwrap();
    let waiting = Working::new(&place, &engine, &["wait", "Fx", "--until", "running"]);
    wait_until("ocx to be at work", Duration::from_secs(20), || l.helper().exists());
    let said = waiting.interrupted();

    let c_drive = ocx(&["c-drive", "Fx"]);
    write_program(
        &Path::new(c_drive.as_str().unwrap()).join("endless.exe"),
        &Behaviour::hangs(),
    );
    let running = || processes_in(&l.support.join("engines"));
    let command = Working::new(&place, &engine, &["run", "Fx", "--", r"C:\endless.exe", "now"]);
    wait_until("the command", Duration::from_secs(20), || !running().is_empty());
    let of_command = command.interrupted();
    ocx(&["remove", "Fx"]);
    assert_eq!(
        (&said["code"], &of_command["code"]),
        (&"cancelled".into(), &"cancelled".into())
    );
    assert_eq!(running(), Vec::<i32>::new());
}
