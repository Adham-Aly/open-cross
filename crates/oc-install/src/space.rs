//! How much has to be free before anything is written. The question before a program is added and the refusal name the same
//! figure, because both ask here.
//!
//! Only what is really written counts. Windows, earlier versions and copies from the same disk are clones, which take nothing.

use crate::{What, prepare::runs_where_it_is, runtime};
use oc_archive::{Choice, choose_program, stage_space};
use oc_bottles::safe_fs::{folder_size, real_path};
use oc_inspect::Around;
use oc_model::*;
use std::{collections::BTreeSet, os::unix::fs::MetadataExt, path::Path};

/// What Windows writes into a new tree by itself, its registry above all. Measured: 4 MB.
const TREE: u64 = 10_000_000;
/// Its installer is small, but Steam downloads the rest when it starts for the first time.
const STEAM: u64 = 1_000_000_000;
/// A component, when nobody knows yet which one. Most take less.
const SOME_COMPONENT: u64 = 400_000_000;

/// How many bytes have to be free for this, [`KEPT_FREE`] included. `engine`: whose Windows a new bottle gets.
pub fn needed_space(l: &Layout, engine: &EngineId, what: &What) -> Result<u64> {
    let written = match what {
        What::File(i) => for_file(l, engine, i)?,
        What::Program { file, parts } => {
            let start = for_file(l, engine, file)?;
            parts.iter().map(|p| copied(p, l)).fold(start, u64::saturating_add)
        }
        What::Runtime { id, .. } => for_component(id)?,
        What::Steam { .. } => STEAM,
        What::Complete { .. } => SOME_COMPONENT,
        What::Components { file, .. } => microsofts(size_of(file)),
        What::SetUp { files, .. } => installed(files.iter().map(|f| size_of(f)).fold(0, u64::saturating_add)),
        // These are looked through first. What has to be unpacked or copied is checked then, before the bottle is touched.
        What::Add { .. } | What::TakeOut { .. } => 0,
    };
    Ok(written.saturating_add(TREE).saturating_add(KEPT_FREE))
}

fn for_file(l: &Layout, engine: &EngineId, i: &Inspection) -> Result<u64> {
    // What is staged is moved into the tree.
    let staged = || stage_space(i, &l.home, &l.support);
    let program = |file: &Path, root: &Path| {
        let components = lacking(l, engine, file, root);
        let each = components.iter().map(|id| for_component(id));
        each.fold(staged(), |all, one| Ok(all?.saturating_add(one?)))
    };
    match &i.kind {
        FileKind::Program(_) | FileKind::Installer { .. } if oc_inspect::redistributable(&i.path)?.is_some() => {
            Ok(microsofts(i.size))
        }
        FileKind::Program(_) => program(&i.path, i.path.parent().unwrap_or(Path::new("/"))),
        FileKind::Installer { .. } => Ok(for_installer(l, i)),
        FileKind::Disc { .. } => Ok(installed(i.size)),
        FileKind::Zip { .. } => staged(),
        FileKind::Folder => match choose_program(&i.path, &i.title)? {
            Choice::One(file) => match oc_inspect::inspect(&file)?.kind {
                FileKind::Installer { .. } => Ok(installed(i.size)),
                _ => program(&file, &i.path),
            },
            Choice::Components(_) => Ok(microsofts(i.size)),
            Choice::Ask(_) | Choice::None => staged(),
        },
    }
}

/// With the files that belong to it, and the copy it runs from when that is no clone.
fn for_installer(l: &Layout, i: &Inspection) -> u64 {
    let files = || std::iter::once(&i.path).chain(&i.companions);
    let size = files().map(|f| size_of(f)).fold(0, u64::saturating_add);
    let stays = real_path(&i.path)
        .parent()
        .is_some_and(|folder| runs_where_it_is(l, folder));
    let copy = match stays {
        true => 0,
        false => files().map(|f| copied(f, l)).fold(0, u64::saturating_add),
    };
    installed(size).saturating_add(copy)
}

/// What an installer unpacks is at least as large as itself, and most keep a copy of themselves or unpack everything twice.
fn installed(size: u64) -> u64 {
    size.saturating_mul(2)
}

/// Microsoft's installers are packed tightly and leave their packages beside what they install. Measured: .NET takes 5 times
/// their size, DirectX 3 times, Visual C++ 2.4 times.
fn microsofts(size: u64) -> u64 {
    size.saturating_mul(5)
}

/// The downloads stay.
fn for_component(id: &str) -> Result<u64> {
    let size = runtime::known(id)?.steps.iter().map(|step| step.file.size).sum();
    Ok(microsofts(size).saturating_add(size))
}

/// The components that this program will get while it is added, as far as it can be told from outside: those that are neither
/// with it nor in Windows. What cannot be read counts as nothing here, and is told later.
fn lacking(l: &Layout, engine: &EngineId, program: &Path, root: &Path) -> BTreeSet<String> {
    let windows = l.template(engine).join("drive_c/windows");
    let has = |dll: &str, arch| {
        let folder = if arch == Arch::X86 { "syswow64" } else { "system32" };
        windows.join(folder).join(dll).exists()
    };
    let around = Around {
        root,
        folders: &[],
        has: &has,
    };
    let look = || {
        let arch = oc_inspect::pe_info(program)?.arch;
        let config = oc_inspect::dotnet_config(program)?;
        let dotnet = config.and_then(|config| oc_help::missing_dotnet(arch, &config, &|_| Vec::new()));
        let missing = oc_inspect::needs(program, &around)?;
        let known = missing.iter().filter_map(|m| oc_help::component_for(&m.dll, arch));
        Ok(known.map(str::to_owned).chain(dotnet).collect())
    };
    look().unwrap_or_else(|e: OcError| {
        tracing::warn!("which components {} needs is unknown: {e}", program.display());
        BTreeSet::new()
    })
}

/// What a copy of this file or folder takes: nothing when it lies on our disk.
fn copied(from: &Path, l: &Layout) -> u64 {
    let ours = l.support.ancestors().find_map(|folder| folder.metadata().ok());
    let is_clone = from
        .metadata()
        .is_ok_and(|from| ours.is_some_and(|ours| ours.dev() == from.dev()));
    if is_clone { 0 } else { size_of(from) }
}

/// Nothing when it cannot be read: that is told when it is needed.
fn size_of(path: &Path) -> u64 {
    match path.metadata() {
        Ok(about) if about.is_dir() => folder_size(path).unwrap_or(0),
        Ok(about) => about.len(),
        Err(_) => 0,
    }
}
