//! Ready-made values of the shared types.

use crate::{Behaviour, Pe};
use oc_model::*;
use std::{fs, path::Path};

pub fn engine_id() -> EngineId {
    EngineId("fake-1".into())
}

/// A bottle whose live tree is 1, without programs.
pub fn bottle(name: &str) -> BottleFile {
    BottleFile {
        schema: 1,
        id: BottleId::new(),
        name: name.into(),
        kind: BottleKind::Program,
        engine: engine_id(),
        live_tree: 1,
        previous_tree: None,
        files_folder: safe_name(name),
        high_resolution: false,
        fast_sync: true,
        language: String::new(),
        runtimes: Default::default(),
        folders: Vec::new(),
        programs: Vec::new(),
        additions: Vec::new(),
        moved: Vec::new(),
        failed_move: None,
    }
}

/// A 64-bit application that is shown.
pub fn program(name: &str, windows_path: &str) -> ProgramEntry {
    ProgramEntry {
        id: ProgramId::new(),
        name: name.into(),
        target: Target::Windows {
            path: windows_path.into(),
        },
        args: Vec::new(),
        work_dir: String::new(),
        arch: Arch::X64,
        class: ProgramClass::App,
        shown: true,
        settings: ProgramSettings::default(),
        fixes: Vec::new(),
        fixed_by_itself: false,
        set_by_fix: None,
    }
}

/// A 64-bit program with a window that imports nothing but `kernel32.dll`.
pub fn pe_info() -> PeInfo {
    PeInfo {
        arch: Arch::X64,
        gui: true,
        is_dll: false,
        dotnet: false,
        imports: vec!["kernel32.dll".into()],
        delay_imports: Vec::new(),
        version: VersionStrings::default(),
        wants_admin: false,
    }
}

/// An inspection as `oc_inspect` would give it for a file at `path`, which need not exist.
pub fn inspection(path: &Path, kind: FileKind) -> Inspection {
    Inspection {
        path: path.into(),
        kind,
        title: path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        size: fs::metadata(path).map_or(0, |m| m.len()),
        companions: Vec::new(),
        icon_png: None,
    }
}

pub fn installer(path: &Path, family: InstallerFamily) -> Inspection {
    let pe = (family != InstallerFamily::Msi).then(pe_info);
    inspection(
        path,
        FileKind::Installer {
            family: Some(family),
            pe,
        },
    )
}

/// Writes a Windows program that does this, with its folders.
#[track_caller]
pub fn write_program(path: &Path, behaviour: &Behaviour) {
    let content = [Pe::new(Arch::X64).build(), behaviour.trailer()].concat();
    fs::create_dir_all(path.parent().expect("a file has a folder")).expect("the folder of the program");
    fs::write(path, content).expect("the program");
}
