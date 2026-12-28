//! What the person hears about a program that does not start.

use oc_model::*;

/// `missing`: every file that the program lacks, when it is about files. `tried`: something was tried without success.
/// None: nothing more is known than that it ended badly.
pub fn problem(why: Option<&StartFailure>, missing: &[String], arch: Arch, tried: bool) -> Option<OcError> {
    let after_trials = || {
        let e = OcError::new(Code::DidNotStart, "nothing that was tried helped");
        tried.then(|| e.with("tried", brand::NAME))
    };
    let Some(why) = why else { return after_trials() };
    match &why.cause {
        // The program itself runs.
        Cause::NoFilm => None,
        Cause::MissingDll { dll, .. } if oc_inspect::is_debug_runtime(dll) => {
            Some(OcError::new(Code::NeedsDebugFiles, format!("{dll} is missing")).with("file", dll))
        }
        // One that Microsoft offers is no file the person should look for.
        Cause::MissingDll { dll, .. } if oc_help::component_for(dll, arch).is_none() => {
            let e = OcError::new(Code::MissingFile, format!("{dll} is missing")).with("file", dll);
            Some(match missing.len() {
                0 | 1 => e,
                count => {
                    let (names, others) = names(missing);
                    let e = e.with("count", count.to_string()).with("file", names);
                    if others == 0 {
                        e
                    } else {
                        e.with("others", others.to_string())
                    }
                }
            })
        }
        Cause::WrongArchitecture { dll, .. } => {
            let wants = arch_name(arch);
            let is = if arch == Arch::X64 { "x86" } else { "x64" };
            let e = OcError::new(Code::WrongKindOfFile, format!("{dll} is for {is}"));
            Some(e.with("file", dll).with("is", is).with("wants", wants))
        }
        // Its installation comes before everything else that is tried.
        Cause::MissingDll { dll, .. } if !tried => {
            let component = oc_help::component_for(dll, arch).and_then(oc_help::runtime)?;
            let e = OcError::new(Code::NeedsComponent, format!("{dll} is missing"));
            let e = e.with("component", component.name);
            // A person who has downloaded one of Microsoft's installers can drop it.
            Some(match component.source == oc_help::MICROSOFT {
                true => e.with("source", component.source),
                false => e,
            })
        }
        Cause::MissingDll { .. }
        | Cause::MissingFunction { .. }
        | Cause::DotNet { .. }
        | Cause::ShowsNothing
        | Cause::Crash => after_trials(),
    }
}

/// The first names as a list, and how many there are besides. The message puts quotation marks around the whole.
fn names(missing: &[String]) -> (String, usize) {
    // "and 1 more" would be no shorter than the name.
    let named = if missing.len() > 4 { 3 } else { missing.len() };
    let others = missing.len() - named;
    let list = match &missing[..named] {
        [first @ .., last] if others == 0 && !first.is_empty() => format!("{}” and “{last}", first.join("”, “")),
        all => all.join("”, “"),
    };
    (list, others)
}

fn arch_name(arch: Arch) -> &'static str {
    match arch {
        Arch::X86 => "x86",
        Arch::X64 => "x64",
        Arch::Arm64 => "arm64",
    }
}

/// What is wrong with a program that runs.
/// None: nothing is known against it.
pub fn stuck(start: &StartNotes) -> Option<OcError> {
    if let Some(stall) = start.stalled {
        let e = OcError::new(Code::StartStalled, "its start does not go on");
        return Some(match stall {
            Stall::Updating => e.with("updating", "yes"),
            Stall::Quiet if start.again => e.with("tried", brand::NAME),
            Stall::Quiet => e,
        });
    }
    if start.stuck {
        return Some(OcError::new(
            Code::NotResponding,
            "it broke down, but its process stays",
        ));
    }
    if start.no_window {
        return Some(OcError::new(
            Code::OpenWithoutWindow,
            "Windows has no visible window of it, but its process stays",
        ));
    }
    start
        .no_picture
        .then(|| OcError::new(Code::NoPicture, "it does nothing, and nobody knows whether it draws"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missing(dll: &str) -> StartFailure {
        StartFailure {
            said: None,
            exception: None,
            place: None,
            cause: Cause::MissingDll {
                dll: dll.into(),
                needed_by: None,
                delayed: false,
            },
        }
    }

    #[test]
    fn each_cause_has_its_words() {
        let code = |why: Option<&StartFailure>, tried| problem(why, &[], Arch::X64, tried).map(|e| e.code);
        assert_eq!(code(Some(&missing("fmod.dll")), true), Some(Code::MissingFile));
        assert_eq!(code(Some(&missing("msvcp140d.dll")), true), Some(Code::NeedsDebugFiles));
        // Its download did not work.
        assert_eq!(code(Some(&missing("msvcp140.dll")), false), Some(Code::NeedsComponent));
        // It did not help.
        assert_eq!(code(Some(&missing("msvcp140.dll")), true), Some(Code::DidNotStart));
        let crash = StartFailure {
            said: None,
            cause: Cause::Crash,
            ..missing("")
        };
        assert_eq!(code(Some(&crash), true), Some(Code::DidNotStart));
        assert_eq!(code(Some(&crash), false), None);
        assert_eq!(code(None, false), None);
    }

    #[test]
    fn several_missing_files_are_all_named() {
        let names = |count: usize| {
            ["a.dll", "b.dll", "c.dll", "d.dll", "e.dll"][..count]
                .iter()
                .map(|n| n.to_string())
        };
        let says = |count| {
            let names: Vec<_> = names(count).collect();
            problem(Some(&missing("b.dll")), &names, Arch::X64, false)
                .unwrap()
                .params
        };
        assert_eq!((says(1).get("count"), says(1)["file"].as_str()), (None, "b.dll"));
        assert_eq!(
            (says(2)["count"].as_str(), says(2)["file"].as_str()),
            ("2", "a.dll” and “b.dll")
        );
        assert_eq!(
            (says(4).get("others"), says(4)["file"].as_str()),
            (None, "a.dll”, “b.dll”, “c.dll” and “d.dll")
        );
        assert_eq!(
            (says(5)["file"].as_str(), says(5)["others"].as_str()),
            ("a.dll”, “b.dll”, “c.dll", "2")
        );
    }
}
