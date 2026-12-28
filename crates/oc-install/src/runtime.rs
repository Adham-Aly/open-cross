//! Windows components from Microsoft: on request, and by themselves when a new program cannot start without one.

use crate::{
    command,
    context::{Context, Report},
    discovery::{Found, Place},
    fault, folders,
    joblog::JobLog,
    naming,
    prepare::windows_path,
    runner,
};
use oc_bottles::safe_fs::{self, Kind, real_path};
use oc_engine::{
    paths::{find_dll, to_mac},
    visual_cpp,
};
use oc_help::Runtime;
use oc_inspect::{Around, Missing, Redistributable};
use oc_model::*;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

pub(crate) fn known(id: &str) -> Result<Runtime> {
    oc_help::runtime(id).ok_or_else(|| OcError::new(Code::Internal, format!("there is no component {id:?}")))
}

/// The files of all steps, from the archive or the internet.
pub(crate) fn fetch(cx: &Context<'_>, runtime: &Runtime, state: JobState) -> Result<Vec<PathBuf>> {
    let progress = Report {
        sink: cx.sink,
        state,
        words: Some(format!("Downloading {}", runtime.name)),
    };
    runtime
        .steps
        .iter()
        .map(|step| cx.fetcher.fetch(&step.file, &progress, cx.cancel))
        .collect()
}

/// Runs all commands of the component in the tree. The bottle's own drives have to be set again afterwards.
pub(crate) fn add(
    cx: &Context<'_>,
    b: &BottleFile,
    tree: u32,
    runtime: &Runtime,
    files: &[PathBuf],
    log: &mut JobLog,
) -> Result<()> {
    let mut run = |is_whole: bool| {
        for (step, file) in runtime.steps.iter().zip(files) {
            let mut commands = step.commands.clone();
            if is_whole {
                // Without this it does nothing where a program has brought the same version. Where there is none, it installs.
                commands.iter_mut().for_each(|command| command.push("/repair".into()));
            }
            if !commands.is_empty() {
                run_step(cx, b, tree, &runtime.name, &real_path(file), &commands, log)?;
            }
            lay_files(cx, &cx.layout.tree(b.id, tree), &real_path(file), &step.files)?;
        }
        Ok(())
    };
    if runtime.id == VISUAL_CPP && !cx.engine.has_visual_cpp() {
        without_stand_ins(&cx.layout.tree(b.id, tree), || run(true))
    } else {
        run(false)
    }
}

/// Copies some files out of an archive to their places below drive C. What a program has brought there stays.
fn lay_files(cx: &Context<'_>, tree: &Path, archive: &Path, files: &[(String, String)]) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let unpacked = folders::own_folder(tree).join("component");
    safe_fs::remove_tree(&unpacked)?;
    safe_fs::create_dir_all(&unpacked)?;
    let found = oc_inspect::inspect(archive)?;
    let progress = Report {
        sink: cx.sink,
        state: JobState::Installed,
        words: None,
    };
    oc_archive::stage(&found, &cx.layout.home, &unpacked, cx.cancel, &progress)?;
    for (from, to) in files {
        let to = folders::drive_c(tree).join(to);
        if !safe_fs::exists(&to) {
            safe_fs::copy_in(&unpacked.join(from), &to)?;
        }
    }
    safe_fs::remove_tree(&unpacked)
}

/// Microsoft's installer leaves a file of the engine where it is when that one bears the same version, and a program does not
/// start with some of each kind. So they are away while it runs. Those it brings nothing for come back, also when it fails:
/// the program is kept then, and with it this tree.
fn without_stand_ins(tree: &Path, run: impl FnOnce() -> Result<()>) -> Result<()> {
    let aside = folders::own_folder(tree).join("stand-ins");
    safe_fs::create_dir_all(&aside)?;
    let mut away = Vec::new();
    let mut take = || {
        for (n, dll) in visual_cpp::stand_ins(tree).into_iter().enumerate() {
            let kept = aside.join(n.to_string());
            safe_fs::rename(&dll, &kept)?;
            away.push((kept, dll));
        }
        Ok(())
    };
    let done = take().and_then(|()| run());
    for (kept, dll) in away {
        if !safe_fs::exists(&dll) {
            safe_fs::rename(&kept, &dll)?;
        }
    }
    safe_fs::remove_tree(&aside)?;
    done
}

/// Runs the commands of one installer, whose folder is `D:` meanwhile.
fn run_step(
    cx: &Context<'_>,
    b: &BottleFile,
    tree: u32,
    component: &str,
    file: &Path,
    commands: &[Vec<String>],
    log: &mut JobLog,
) -> Result<()> {
    let (Some(folder), Some(name)) = (file.parent(), file.file_name()) else {
        return Err(OcError::new(
            Code::Internal,
            format!("{} is not a file", file.display()),
        ));
    };
    let windows = format!("D:\\{}", windows_path(Path::new(name))?);
    let b = with_source(b, folder);
    fault::point()?;
    cx.engine.apply_settings(&b, tree)?;
    for command in commands {
        let args: Vec<String> = command.iter().map(|arg| arg.replace("{file}", &windows)).collect();
        let command = runner::Command {
            bottle: &b,
            tree,
            line: command::join(&args),
            folder: "C:\\".into(),
            silent: true,
            as_x64: false,
        };
        let ended = runner::run(cx, &command, log)?;
        // A newer one that is there already is just as good.
        if !command::is_success(ended.exit) && ended.exit != Some(command::OTHER_VERSION) {
            return Err(command::installer_failed(ended.exit).with("name", component));
        }
    }
    Ok(())
}

/// Where a component came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// With the program.
    Program,
    /// This component of ours.
    Microsoft(String),
}

/// Microsoft's installers around a program: below its folder, and in the folder around that one.
pub(crate) fn brought_with(program: &Path, home: &Path) -> Vec<Redistributable> {
    oc_archive::redistributables(program, home).unwrap_or_else(|e| {
        tracing::warn!("Microsoft's installers beside {} are unknown: {e}", program.display());
        Vec::new()
    })
}

/// Microsoft's installers that came with this program, the newest first: into the tree, and those that stayed outside.
pub(crate) fn brought(
    cx: &Context<'_>,
    b: &BottleFile,
    tree: u32,
    program: &Found,
    outside: &[PathBuf],
) -> Vec<Redistributable> {
    let inside = to_mac(b, &cx.layout, tree, &program.exe).map(|file| brought_with(&file, &cx.layout.home));
    let mut all = inside.unwrap_or_default();
    // The folder of each is shown to it. A link in the tree could lead anywhere.
    all.retain(|r| safe_fs::open_read(&r.path).is_ok());
    for file in outside.iter().filter(|f| f.is_file()) {
        match oc_inspect::redistributable(file) {
            Ok(found) => all.extend(found),
            Err(e) => tracing::warn!("{} is not used: {e}", file.display()),
        }
    }
    // Without commands nobody vouches for it, or nothing here needs it.
    all.retain(|r| !r.commands.is_empty());
    all.sort_by_key(|r| std::cmp::Reverse(version(r)));
    all
}

fn version(r: &Redistributable) -> Vec<u32> {
    r.version.split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

fn is_for(r: &Redistributable, arch: Arch) -> bool {
    r.arch.is_none_or(|a| a == arch)
}

/// What a component is called, for people.
pub(crate) fn name_of(id: &str, brought: &[Redistributable]) -> String {
    let known = oc_help::runtime(id).map(|r| r.name);
    let own = || brought.iter().find(|r| r.component == id).map(|r| r.name.clone());
    known.or_else(own).unwrap_or_else(|| id.to_owned())
}

/// Adds what a program needs: from an installer that came with it when there is one that works, else from Microsoft.
pub(crate) fn obtain(
    cx: &Context<'_>,
    b: &BottleFile,
    tree: u32,
    id: &str,
    program: &Found,
    brought: &[Redistributable],
    log: &mut JobLog,
) -> Result<Source> {
    for r in brought.iter().filter(|r| r.component == id && is_for(r, program.arch)) {
        match run_brought(cx, b, tree, r, log) {
            // An old one may lack the very file that is needed.
            Ok(()) if !needed_by(cx, b, tree, program, brought).iter().any(|n| n == id) => return Ok(Source::Program),
            Ok(()) => log.line(format_args!("{} {} was not enough", r.name, r.version)),
            Err(e) if matches!(e.code, Code::DidNotStop | Code::Cancelled) => return Err(e),
            Err(e) => {
                tracing::warn!(component = id, file = %r.path.display(), "did not work: {e}");
                log.line(format_args!("{} {}: {e}", r.name, r.version));
            }
        }
    }
    // The .NET that came along may be a part of one of ours.
    let of_ours = || missing_dotnet(cx, b, tree, program, &[]).into_iter().next();
    let runtime = match oc_help::runtime(id) {
        Some(runtime) => runtime,
        None => known(&of_ours().unwrap_or_else(|| id.to_owned()))?,
    };
    let files = fetch(cx, &runtime, JobState::Installed)?;
    add(cx, b, tree, &runtime, &files, log)?;
    Ok(Source::Microsoft(runtime.id))
}

/// Runs one of Microsoft's installers without its windows.
pub(crate) fn run_brought(
    cx: &Context<'_>,
    b: &BottleFile,
    tree: u32,
    r: &Redistributable,
    log: &mut JobLog,
) -> Result<()> {
    let file = real_path(&r.path);
    let folder = file.parent().unwrap_or(Path::new("/"));
    // It sees the folder it lies in, because DirectX has its parts there. But not a person's Downloads.
    let file = if oc_archive::is_general_place(folder, &cx.layout.home) {
        let alone = folders::own_folder(&cx.layout.tree(b.id, tree)).join("component");
        safe_fs::remove_tree(&alone)?;
        safe_fs::create_dir_all(&alone)?;
        let copy = alone.join(file.file_name().unwrap_or_default());
        safe_fs::copy_in(&file, &copy)?;
        copy
    } else {
        file
    };
    run_step(cx, b, tree, &r.name, &file, &r.commands, log)
}

/// The same for one that a person has picked. One that fails by itself may have been damaged on its way or be too old, so the
/// same component comes from Microsoft then.
pub(crate) fn run_picked(
    cx: &Context<'_>,
    b: &BottleFile,
    tree: u32,
    r: &Redistributable,
    log: &mut JobLog,
) -> Result<()> {
    let Err(failed) = run_brought(cx, b, tree, r, log) else {
        return Ok(());
    };
    let Some(ours) = oc_help::runtime(&r.component).filter(|_| failed.code == Code::InstallerFailed) else {
        return Err(failed);
    };
    log.line(format_args!(
        "{} {}: {failed}. Now the one from {}",
        r.name, r.version, ours.source
    ));
    let files = fetch(cx, &ours, JobState::Installing);
    match files.and_then(|files| add(cx, b, tree, &ours, &files, log)) {
        Err(e) if !ends_all(e.code) => {
            log.line(format_args!("{}: {e}", ours.name));
            Err(failed)
        }
        done => done,
    }
}

/// After such a failure of one installer the others need not begin. Nothing can be built on a tree in which something still
/// runs or whose registry does not fit its files, and they would not fit on the disk either.
pub(crate) fn ends_all(code: Code) -> bool {
    matches!(
        code,
        Code::DidNotStop | Code::InstallNotSaved | Code::Cancelled | Code::DiskFull
    )
}

/// Those of the given installers that a program needs, or all that are for programs like it when it needs none of them.
/// Returns the names of what was added.
pub(crate) fn add_given(
    cx: &Context<'_>,
    b: &BottleFile,
    tree: u32,
    p: &ProgramEntry,
    given: &[Redistributable],
    log: &mut JobLog,
) -> Result<Vec<String>> {
    let place = Place::new(cx, b, tree, None, &p.name);
    let program = match &p.target {
        Target::Windows { path } => place.program(path, &p.name).or_else(|| place.batch_file(path, &p.name)),
        Target::SteamGame { .. } => None,
    };
    let needed = program
        .map(|found| needed_by(cx, b, tree, &found, given))
        .unwrap_or_default();
    let mut fitting: Vec<&Redistributable> = given
        .iter()
        .filter(|r| is_for(r, p.arch) && !r.commands.is_empty())
        .collect();
    if fitting.iter().any(|r| needed.contains(&r.component)) {
        fitting.retain(|r| needed.contains(&r.component));
    }
    // The newest of each is enough.
    fitting.sort_by_key(|r| std::cmp::Reverse(version(r)));
    let mut seen = BTreeSet::new();
    fitting.retain(|r| seen.insert(&r.component));
    if fitting.is_empty() {
        let hint = format!("None of these installers is for programs like {}.", p.name);
        return Err(OcError::new(Code::SettingRefused, &hint)
            .with("name", &p.name)
            .with("hint", hint));
    }
    let (mut added, mut failure) = (Vec::new(), None);
    for r in fitting {
        cx.sink
            .update(JobState::Installing, None, &format!("Adding {}", r.name));
        match run_picked(cx, b, tree, r, log) {
            Ok(()) => added.push(r.name.clone()),
            Err(e) if ends_all(e.code) => return Err(e),
            Err(e) => {
                log.line(format_args!("{} {}: {e}", r.name, r.version));
                failure = Some(e);
            }
        }
    }
    match failure {
        Some(e) if added.is_empty() => Err(e),
        _ => Ok(added),
    }
}

/// IDs of the components that a program lacks: its .NET, and those with a DLL that it or one of its own DLLs loads, at once or
/// later, and that is neither with the program nor in Windows' folders. The engine's own stand-ins count as present: most
/// programs work with them, and Try a Fix offers the originals.
pub(crate) fn needed_by(
    cx: &Context<'_>,
    b: &BottleFile,
    tree: u32,
    program: &Found,
    brought: &[Redistributable],
) -> Vec<String> {
    let mut needed = missing_dotnet(cx, b, tree, program, brought);
    for missing in missing_dlls(cx, b, tree, program) {
        if let Some(id) = oc_help::component_for(&missing.dll, program.arch)
            && !needed.iter().any(|n| n == id)
        {
            needed.push(id.to_owned());
        }
    }
    for dll in dotnet_calls(cx, b, tree, program) {
        if let Some(id) = oc_help::component_for(&dll, program.arch)
            && find_dll(b, &cx.layout, tree, "", program.arch, &dll).is_empty()
            && !needed.iter().any(|n| n == id)
        {
            needed.push(id.to_owned());
        }
    }
    if !cx.engine.has_visual_cpp()
        && has_part_of_visual_cpp(cx, b, tree, program)
        && !needed.iter().any(|n| n == VISUAL_CPP)
    {
        needed.push(VISUAL_CPP.to_owned());
    }
    needed.retain(|id| !b.runtimes.contains_key(id));
    needed
}

const VISUAL_CPP: &str = "vc2022";

/// Did its installer bring some files of Microsoft's Visual C++ runtime? Then the program counts on that one, and the rest
/// has to be there as well.
fn has_part_of_visual_cpp(cx: &Context<'_>, b: &BottleFile, tree: u32, program: &Found) -> bool {
    program.arch == Arch::X64
        && visual_cpp::microsofts_share(&cx.layout.tree(b.id, tree)) == visual_cpp::Share::Part
        && !to_mac(b, &cx.layout, tree, &program.exe).is_some_and(|file| visual_cpp::is_dotnet(&file))
}

/// What a program made with .NET calls by name while it runs. Nothing else in its files tells that it needs that.
fn dotnet_calls(cx: &Context<'_>, b: &BottleFile, tree: u32, program: &Found) -> Vec<String> {
    let file = to_mac(b, &cx.layout, tree, &program.exe);
    // First without following any link, further up either. Nothing of this tree runs that could make one now.
    let Some(file) = file.filter(|f| safe_fs::open_read(f).is_ok()) else {
        return Vec::new();
    };
    oc_inspect::dotnet_calls(&file).unwrap_or_default()
}

fn missing_dlls(cx: &Context<'_>, b: &BottleFile, tree: u32, program: &Found) -> Vec<Missing> {
    let mac = |windows: &str| to_mac(b, &cx.layout, tree, windows);
    // First without following any link, further up either. Nothing of this tree runs that could make one now.
    let Some(file) = mac(&program.exe).filter(|f| safe_fs::open_read(f).is_ok()) else {
        return Vec::new();
    };
    let place = cx.layout.tree(b.id, tree);
    let root = oc_archive::root_of(&file, &folders::drive_c(&place));
    let searched = oc_shell::search_folders(&place, naming::file_of(&program.exe)).unwrap_or_else(|e| {
        tracing::warn!("where Windows looks for DLLs is unknown: {e}");
        Vec::new()
    });
    let folders: Vec<PathBuf> = searched
        .iter()
        .chain([&program.work_dir])
        .filter(|f| !f.is_empty())
        .filter_map(|f| mac(f))
        .collect();
    let around = Around {
        root: &root,
        folders: &folders,
        has: &|dll, arch| !find_dll(b, &cx.layout, tree, "", arch, dll).is_empty(),
    };
    oc_inspect::needs(&file, &around).unwrap_or_else(|e| {
        tracing::warn!("what {} needs is unknown: {e}", program.exe);
        Vec::new()
    })
}

/// The .NET that the program asks for, when it is not in the bottle: those that it brought when they would do, else ours.
fn missing_dotnet(
    cx: &Context<'_>,
    b: &BottleFile,
    tree: u32,
    program: &Found,
    brought: &[Redistributable],
) -> Vec<String> {
    let place = |windows: &str| to_mac(b, &cx.layout, tree, windows);
    let Some(file) = place(&program.exe) else {
        return Vec::new();
    };
    // First without following any link, further up either. Nothing of this tree runs that could make one now.
    let config = safe_fs::open_read(&file).and_then(|_| oc_inspect::dotnet_config(&file));
    let config = config.unwrap_or_else(|e| {
        tracing::warn!("which .NET {} needs is unknown: {e}", program.exe);
        None
    });
    let Some(config) = config else { return Vec::new() };
    let versions = |folder: &str| -> Vec<String> {
        let entries = place(folder).and_then(|f| safe_fs::list(&f).ok()).unwrap_or_default();
        let folders = entries.into_iter().filter(|(_, kind)| *kind == Kind::Folder);
        folders.map(|(name, _)| name).collect()
    };
    if oc_help::has_dotnet(program.arch, &config, &versions) {
        return Vec::new();
    }
    // A program may need two installers. There are more versions of them than we offer.
    let mut useful: Vec<&Redistributable> = brought.iter().filter(|r| is_for(r, program.arch)).collect();
    let is_enough = |installers: &[&Redistributable]| {
        let with_them = |folder: &str| {
            let brings = |r: &&&Redistributable| r.frameworks.iter().any(|f| folder.ends_with(&format!("\\{f}")));
            // The folder is called by the first three numbers.
            let version = |r: &&Redistributable| r.version.split('.').take(3).collect::<Vec<_>>().join(".");
            let new = installers.iter().filter(brings).map(version);
            versions(folder).into_iter().chain(new).collect()
        };
        oc_help::has_dotnet(program.arch, &config, &with_them)
    };
    if !is_enough(&useful) {
        let ours = oc_help::missing_dotnet(program.arch, &config, &versions);
        return ours.into_iter().collect();
    }
    for at in (0..useful.len()).rev() {
        let r = useful.remove(at);
        if !is_enough(&useful) {
            useful.insert(at, r);
        }
    }
    useful.into_iter().map(|r| r.component.clone()).collect()
}

/// The bottle with `folder` as its only `D:`. Only for the engine; `bottle.toml` never holds this.
pub(crate) fn with_source(b: &BottleFile, folder: &Path) -> BottleFile {
    let mut b = b.clone();
    b.folders.retain(|f| f.letter != folders::SOURCE_LETTER);
    b.folders.push(SharedFolder {
        letter: folders::SOURCE_LETTER,
        path: folder.to_owned(),
        writable: false,
    });
    b
}
