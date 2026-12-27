//! `run` and the command line, as another program sees them.

use std::{fs, path::Path, process::Output};

fn helper_in(support: &Path) -> assert_cmd::Command {
    let own = support.join("bin/opencross-helper");
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    fs::create_dir_all(support.join("work")).unwrap();
    // Never over one that has run already: macOS kills a signed program whose file was changed in place.
    if !own.exists() {
        fs::copy(env!("CARGO_BIN_EXE_opencross-helper"), &own).unwrap();
    }
    let mut command = assert_cmd::Command::new(own);
    command.env_clear();
    command
}

fn last_line(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .last()
        .unwrap_or_default()
        .into()
}

#[test]
fn version_is_one_line() {
    let dir = tempfile::tempdir().unwrap();
    let output = helper_in(dir.path()).arg("--version").output().unwrap();
    assert!(output.status.success());
    let expected = format!("opencross-helper {}\n", env!("CARGO_PKG_VERSION"));
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
}

#[test]
fn wrong_usage_is_64() {
    let dir = tempfile::tempdir().unwrap();
    for args in [&[][..], &["fly"], &["run"], &["run", "--plan"]] {
        assert_eq!(
            helper_in(dir.path()).args(args).output().unwrap().status.code(),
            Some(64)
        );
    }
}

#[test]
fn plans_come_only_from_the_work_folder() {
    let dir = tempfile::tempdir().unwrap();
    let support = dir.path();
    let run = |plan: &Path| helper_in(support).args(["run", "--plan"]).arg(plan).output().unwrap();
    let outside = support.join("plan.json");
    fs::write(&outside, "{}").unwrap();
    let link = support.join("work/link.json");
    fs::create_dir_all(support.join("work")).unwrap();
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    for path in [&outside, &link, &support.join("work/../plan.json")] {
        let output = run(path);
        assert_eq!(output.status.code(), Some(65));
        assert!(
            last_line(&output).contains("only read from the work folder"),
            "{}",
            last_line(&output)
        );
    }
}

#[test]
fn damaged_and_missing_plans_are_65() {
    let dir = tempfile::tempdir().unwrap();
    let plan = dir.path().join("work/plan.json");
    let run = || {
        helper_in(dir.path())
            .args(["run", "--plan"])
            .arg(&plan)
            .output()
            .unwrap()
    };
    assert_eq!(run().status.code(), Some(65));
    for text in ["", "{}", "not json", &" ".repeat(2 << 20)] {
        fs::write(&plan, text).unwrap();
        let output = run();
        assert_eq!(output.status.code(), Some(65));
        assert!(
            last_line(&output).starts_with("opencross-helper: bad-data: "),
            "{}",
            last_line(&output)
        );
    }
}
