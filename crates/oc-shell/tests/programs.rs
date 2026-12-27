//! The uninstall list of a real bottle, made with `data/source/samples.c` and two installers.

use oc_model::Code;
use oc_shell::{UninstallEntry, uninstall_entries};
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

fn tree() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tree")
}

fn copy() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for file in ["system.reg", "user.reg"] {
        fs::copy(tree().join(file), folder.path().join(file)).unwrap();
    }
    folder
}

#[test]
fn entries_of_a_real_bottle() {
    let entry = |key: &str, name: &str, system| UninstallEntry {
        key: key.into(),
        name: name.into(),
        publisher: String::new(),
        version: String::new(),
        location: String::new(),
        command: String::new(),
        icon: String::new(),
        system,
    };
    let folder = "C:\\Program Files (x86)\\Fx Hello";
    let expected = [
        UninstallEntry {
            publisher: "Fixture Software".into(),
            version: "1.2.3".into(),
            location: folder.into(),
            command: format!("\"{folder}\\uninstall.exe\""),
            icon: format!("{folder}\\fx-hello.exe,0"),
            ..entry("Fx Hello", "Fx Hello", true)
        },
        UninstallEntry {
            publisher: "Éditeur 1".into(),
            version: "1.0 é0f".into(),
            location: "C:\\Program Files\\Every Kind".into(),
            command: "\"C:\\Program Files\\Every Kind\\un.exe\" /x %unknown% 100%".into(),
            icon: "C:\\Program Files\\Every Kind\\every.exe,-101".into(),
            ..entry(
                "Every [Kind] 日本",
                "Café \"Quoted\" \\ back tab line   7 日本語ab 🎮",
                true,
            )
        },
        UninstallEntry {
            location: "C:\\Program Files (x86)\\Thirty Two".into(),
            command: "%ProgramFiles%\\plain text.exe".into(),
            ..entry("Thirty Two", "Thirty Two", true)
        },
        UninstallEntry {
            location: "C:\\users\\user\\AppData\\Local\\Programs\\Per User".into(),
            command: "C:\\users\\user\\AppData\\Local\\Programs\\Per User\\un.exe".into(),
            ..entry("PerUser", "Per User", false)
        },
        entry("PerUser32", "Per User 32", false),
    ];
    let mut found = uninstall_entries(&tree()).unwrap();
    found.sort_by_key(|e| expected.iter().position(|x| x.key == e.key));
    assert_eq!(found, expected);
}

#[test]
fn a_flood_of_entries_is_cut_off() {
    let folder = copy();
    let mut text = fs::read_to_string(tree().join("user.reg")).unwrap();
    for n in 0..300_000 {
        text += &format!(
            "[Software\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Uninstall\\\\{n:06}] 1\n\"DisplayName\"=\"x\"\n\n"
        );
    }
    fs::write(folder.path().join("user.reg"), text).unwrap();
    let found = uninstall_entries(folder.path()).unwrap();
    assert_eq!(found.len(), 10_000);
    assert!(found.iter().any(|e| e.name == "Fx Hello"));
}

#[test]
fn missing_and_damaged_files() {
    let check = |tree: &Path, file: &str| {
        let error = uninstall_entries(tree).unwrap_err();
        assert!(error.code == Code::BadData && error.detail.starts_with(file), "{error}");
    };
    check(Path::new("/nowhere"), "system.reg");
    let folder = copy();
    fs::write(folder.path().join("user.reg"), "REGEDIT4\n").unwrap();
    check(folder.path(), "user.reg");
    fs::remove_file(folder.path().join("user.reg")).unwrap();
    check(folder.path(), "user.reg");
}

/// A program controls its bottle, and must not make us read other files or wait.
#[test]
fn links_and_pipes_are_refused() {
    let folder = copy();
    let system = folder.path().join("system.reg");
    fs::remove_file(&system).unwrap();
    symlink(tree().join("system.reg"), &system).unwrap();
    assert_eq!(uninstall_entries(folder.path()).unwrap_err().code, Code::BadData);

    fs::remove_file(&system).unwrap();
    rustix::fs::mknodat(rustix::fs::CWD, &system, rustix::fs::FileType::Fifo, 0o600.into(), 0).unwrap();
    assert_eq!(uninstall_entries(folder.path()).unwrap_err().code, Code::BadData);

    let link = copy();
    let to_tree = link.path().join("tree");
    symlink(tree(), &to_tree).unwrap();
    assert_eq!(uninstall_entries(&to_tree).unwrap_err().code, Code::BadData);
}
