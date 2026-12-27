//! Why a program ended at its start, read from its log, and what may help without asking anybody.

use crate::{
    fixes::Case,
    report::{read, uses_direct3d12},
    unity::{has_no_graphics, misses_its_film},
};
use oc_model::{Arch, BottleFile, Cause, FixId, Graphics, PeInfo, ProgramEntry, Remedy, StartFailure};
use std::{io::ErrorKind, path::Path};

/// Windows' numbers that this looks at.
const ACCESS_VIOLATION: u32 = 0xc000_0005;
const DELAYED_DLL_MISSING: u32 = 0xc06d_007e;

/// Parts of Windows in which a fault shows itself, seldom where it comes from.
const BYSTANDERS: [&str; 6] = ["ntdll", "kernelbase", "kernel32", "ucrtbase", "msvcrt", "wow64"];

/// What the logs say about a program that ended at its start or cannot show anything, or None when they name nothing. `logs`: ours,
/// and Unity's own when there is one ([`crate::unity_log`]); one that is not there says nothing. `files`: the program and the DLLs
/// of its own that it loads, by file name. A DLL that is asked for while the program runs leaves no name in the log, so the
/// files have to tell.
pub fn start_failure(logs: &[&Path], files: &[(String, PeInfo)]) -> Option<StartFailure> {
    let text: Vec<String> = logs
        .iter()
        .filter_map(|log| match read(log) {
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            read => read
                .inspect_err(|e| tracing::warn!("could not read {}: {e}", log.display()))
                .ok(),
        })
        .collect();
    failure(&text.join("\n"), files)
}

fn failure(text: &str, files: &[(String, PeInfo)]) -> Option<StartFailure> {
    let exception = text.lines().find_map(exception);
    let cause = text
        .lines()
        // The first one: what follows is what needed it.
        .find_map(|l| library(l).or_else(|| function(l)).or_else(|| dotnet(l)))
        .or_else(|| {
            (exception == Some(DELAYED_DLL_MISSING))
                .then(|| delayed(files))
                .flatten()
        })
        .or_else(|| text.lines().any(has_no_graphics).then_some(Cause::ShowsNothing))
        .or(exception.map(|_| Cause::Crash))
        .or_else(|| text.lines().any(misses_its_film).then_some(Cause::NoFilm))?;
    Some(StartFailure {
        exception,
        place: place(text),
        cause,
    })
}

/// `err:module:import_dll Library x.dll (which is needed by L"C:\\game\\y.dll") not found`, or that loading it failed.
fn library(line: &str) -> Option<Cause> {
    let (_, rest) = line.split_once(":import_dll ")?;
    let (rest, wrong) = match rest.strip_prefix("Library ") {
        Some(rest) => (rest, false),
        None => (rest.strip_prefix("Loading library ")?, true),
    };
    let (dll, rest) = rest.split_once(" (which is needed by ")?;
    let (by, end) = rest.split_once(')')?;
    let dll = dll.to_lowercase();
    let needed_by = Some(file_name(by));
    match wrong {
        false if end.contains("not found") => Some(Cause::MissingDll {
            dll,
            needed_by,
            delayed: false,
        }),
        true if end.contains("c000007b") => Some(Cause::WrongArchitecture { dll, needed_by }),
        _ => None,
    }
}

/// `wine: Unimplemented function msvcp140.dll.name called at address …`
fn function(line: &str) -> Option<Cause> {
    let name = line.strip_prefix("wine: Unimplemented function ")?.split(' ').next()?;
    let (dll, function) = name.split_once(".dll.")?;
    Some(Cause::MissingFunction {
        dll: format!("{}.dll", dll.to_lowercase()),
        function: function.into(),
        needed_by: None,
    })
}

fn dotnet(line: &str) -> Option<Cause> {
    let (_, message) = line.split_once("FATAL UNHANDLED EXCEPTION: ")?;
    let message = message.trim();
    Some(missing_for_dotnet(message).unwrap_or_else(|| Cause::DotNet {
        message: message.into(),
    }))
}

/// `System.DllNotFoundException: openal32.dll assembly:…`, where many leave out the `.dll`.
fn missing_for_dotnet(message: &str) -> Option<Cause> {
    let (_, name) = message.split_once("System.DllNotFoundException: ")?;
    let name = name.split(" assembly:").next()?.trim().to_lowercase();
    let name = name
        .rsplit(['\\', '/'])
        .next()
        .filter(|n| !n.is_empty() && !n.contains([' ', '\'']))?;
    Some(Cause::MissingDll {
        dll: if name.ends_with(".dll") {
            name.into()
        } else {
            format!("{name}.dll")
        },
        needed_by: None,
        delayed: true,
    })
}

/// The one that a program's files ask for only when they use it, and that is not among them. More than one could be it: then
/// nobody knows.
fn delayed(files: &[(String, PeInfo)]) -> Option<Cause> {
    let has = |dll: &str| files.iter().any(|(name, _)| name.eq_ignore_ascii_case(dll));
    let part_of_windows = |dll: &str| dll.starts_with("api-ms-") || dll.starts_with("ext-ms-");
    let mut asked = files.iter().flat_map(|(name, pe)| {
        let wanted = pe.delay_imports.iter().filter(|dll| !has(dll) && !part_of_windows(dll));
        wanted.map(move |dll| (name, dll))
    });
    let (by, dll) = asked.next()?;
    asked.all(|(_, other)| other == dll).then(|| Cause::MissingDll {
        dll: dll.clone(),
        needed_by: Some(by.to_lowercase()),
        delayed: true,
    })
}

/// The number of the fault in the engine's line about it: `wine: <what happened> at address …, starting debugger...`.
fn exception(line: &str) -> Option<u32> {
    let what = line.strip_prefix("wine: ")?;
    if let Some(rest) = what.strip_prefix("Unhandled exception 0x") {
        return u32::from_str_radix(rest.split(' ').next()?, 16).ok();
    }
    let known = [
        ("Unhandled page fault", ACCESS_VIOLATION),
        ("Unhandled illegal instruction", 0xc000_001d),
        ("Unhandled privileged instruction", 0xc000_0096),
        ("Unhandled division by zero", 0xc000_0094),
        ("Unhandled stack overflow", 0xc000_00fd),
        ("Unimplemented function", 0x8000_0100),
        ("Assertion failed", 0xc000_0420),
    ];
    known
        .iter()
        .find(|(start, _)| what.starts_with(start))
        .map(|(_, code)| *code)
}

/// Did it end because it ran something that is not marked as a program? Before Windows XP that was allowed.
fn ran_data(text: &str) -> bool {
    text.lines()
        .any(|l| l.starts_with("wine: Unhandled page fault on execute access to "))
}

/// The first place in the engine's list of calls that is not a part of Windows which only passed the fault on. Without one the
/// place where it showed itself.
fn place(text: &str) -> Option<String> {
    let calls = text.lines().skip_while(|l| *l != "Backtrace:").skip(1);
    let calls: Vec<(String, &str)> = calls
        .map_while(|l| {
            let l = l.trim_start_matches("=>").trim_start();
            let (number, rest) = l.split_once(' ')?;
            number.parse::<u32>().ok()?;
            // `0x… name+0x31(…) [file] in module (+0x1234) (0x…)`, where the name and the number after the module are not
            // always there.
            let (before, after) = rest.rsplit_once(" in ")?;
            let module = after.split(' ').next()?.to_lowercase();
            let offset = after.split_once("(+").and_then(|(_, o)| o.split(')').next());
            let name = before
                .split_once(' ')
                .map(|(_, name)| name.split('(').next().unwrap_or(name));
            Some((module, offset.or(name).unwrap_or_default()))
        })
        .collect();
    let own = |(module, _): &&(String, &str)| !BYSTANDERS.contains(&module.as_str());
    let (module, at) = calls.iter().find(own).or(calls.first())?;
    Some(match at.strip_prefix("0x") {
        Some(_) => format!("{module}+{at}"),
        None => format!("{module} {at}").trim_end().into(),
    })
}

/// `L"C:\\game\\Y.dll"` -> `y.dll`
fn file_name(quoted: &str) -> String {
    let path = quoted.trim_start_matches('L').trim_matches('"');
    path.rsplit('\\').next().unwrap_or(path).to_lowercase()
}

/// The next change worth trying by itself after a failed start, or None. It is never one that was tried (`p.fixes` and
/// `tried`), never replaces a choice of the person, and can work for this kind of program. `logs`: as for [`start_failure`].
/// `components`: IDs of what the program lacks.
pub fn remedy(
    b: &BottleFile,
    (p, tried): (&ProgramEntry, &[FixId]),
    pe: &PeInfo,
    files: &[(String, PeInfo)],
    logs: &[&Path],
    why: &StartFailure,
    components: &[String],
) -> Option<Remedy> {
    let component = components.iter().find(|id| !b.runtimes.contains_key(*id));
    if let Some(id) = component {
        return Some(Remedy {
            id: FixId::AddRuntime,
            runtime: Some(id.clone()),
        });
    }
    let setting = |id| Some(Remedy { id, runtime: None });
    // More than the program's own file says: games often load their graphics from an engine DLL.
    let mut all = pe.clone();
    all.imports
        .extend(files.iter().flat_map(|(_, pe)| pe.imports.iter().cloned()));
    let case = Case {
        bottle: b,
        program: p,
        pe: &all,
        tried,
    };
    let s = case.settings();
    let untried = |id| !case.was_tried(id);
    match &why.cause {
        // Only the missing file helps, or its maker.
        Cause::MissingDll { .. }
        | Cause::MissingFunction { .. }
        | Cause::WrongArchitecture { .. }
        | Cause::DotNet { .. } => None,
        Cause::Crash
            if case.pe.arch == Arch::X86
                && untried(FixId::OldProgramMode)
                && !s.old_program_mode
                && logs.iter().any(|log| read(log).is_ok_and(|text| ran_data(&text))) =>
        {
            setting(FixId::OldProgramMode)
        }
        Cause::Crash | Cause::ShowsNothing if case.graphics() && s.graphics == Graphics::Automatic => {
            if untried(FixId::UseDirect3d11) && !s.hide_direct3d12 && logs.iter().any(|log| uses_direct3d12(log)) {
                setting(FixId::UseDirect3d11)
            } else if case.direct3d10_or_later() && untried(FixId::AlternativeGraphics) {
                setting(FixId::AlternativeGraphics)
            } else if untried(FixId::CompatibleGraphics) {
                setting(FixId::CompatibleGraphics)
            } else {
                None
            }
        }
        Cause::NoFilm => (case.graphics() && s.graphics == Graphics::Automatic && untried(FixId::CompatibleGraphics))
            .then(|| setting(FixId::CompatibleGraphics))
            .flatten(),
        Cause::Crash | Cause::ShowsNothing => None,
    }
}

#[cfg(test)]
mod tests;
