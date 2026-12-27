mod arithmetic;
mod damage;
mod folders;
mod kinds;
mod programs;
mod real;

use crate::{inspect, pe_info, samples, samples::Pe};
use oc_model::{Arch, Code, FileKind, Inspection, InstallerFamily, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::{TempDir, tempdir};

/// A folder with files in it.
fn folder(files: &[(&str, &[u8])]) -> TempDir {
    let dir = tempdir().unwrap();
    for (name, data) in files {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    dir
}

fn check(name: &str, data: &[u8]) -> Result<Inspection> {
    let dir = folder(&[(name, data)]);
    inspect(&dir.path().join(name))
}

fn code(name: &str, data: &[u8]) -> Code {
    check(name, data).unwrap_err().code
}

/// None for everything but installers.
fn family_of(found: &Inspection) -> Option<Option<InstallerFamily>> {
    match found.kind {
        FileKind::Installer { family, .. } => Some(family),
        _ => None,
    }
}

fn family(name: &str, data: &[u8]) -> Option<InstallerFamily> {
    let found = check(name, data).unwrap();
    family_of(&found).unwrap_or_else(|| panic!("{name} is no installer: {found:?}"))
}

fn all_samples() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("program.exe", samples::program()),
        ("nsis.exe", samples::nsis()),
        ("inno.exe", samples::inno()),
        ("burn.exe", samples::burn()),
        ("installshield.exe", samples::installshield()),
        ("seven.exe", samples::seven_zip()),
        ("cabinet.exe", samples::iexpress("setup.exe")),
        ("dos.exe", samples::dos()),
        ("old.exe", samples::windows_3()),
        (
            "package.msi",
            samples::msi("Sample 1.2 (x64)", &["#inside.cab", "Data1.cab"]),
        ),
        (
            "archive.zip",
            samples::zip(&[("a/sample.exe", b"MZ"), ("readme.txt", b"hello")]),
        ),
        ("disc.iso", samples::iso("SAMPLE_DISC")),
    ]
}

#[track_caller]
fn is_program(name: &str, data: &[u8]) -> bool {
    matches!(check(name, data).unwrap().kind, FileKind::Program(_))
}

/// Names of what travels with a file in a folder.
fn companions(folder: &TempDir, file: &str) -> Vec<String> {
    let found = inspect(&folder.path().join(file)).unwrap().companions;
    let name = |p: PathBuf| p.file_name().unwrap().to_str().unwrap().to_owned();
    found.into_iter().map(name).collect()
}
