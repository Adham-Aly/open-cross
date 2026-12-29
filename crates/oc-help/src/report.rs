use crate::privacy::Cleaner;
use oc_model::{
    Arch, BottleFile, Cause, FixId, Graphics, Maths, Outcome, ProgramClass, ProgramEntry, Remedy, SessionFile,
    StartFailure, StartFile, Target, brand,
};
use std::{
    fmt::Write as _,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

/// Our own lines and the start of the program are at the beginning of a log, the failure is at its end.
const HEAD: u64 = 1 << 20;
const TAIL: u64 = 3 << 20;
/// Lines of trouble kept from the beginning and from the end.
const FIRST: usize = 40;
const LAST: usize = 80;
/// How the engine begins a line about one of its choices for a program.
const CHOICE: &str = "compatdb:   ";

/// What the caller of `report` has found out besides.
#[derive(Debug, Default)]
pub struct About<'a> {
    /// Key and value: the Mac's macOS, model and processor, and why the program could not start.
    pub facts: &'a [(&'a str, String)],
    /// From `attempts`.
    pub tried: &'a [Attempt],
    /// What its own file says about it.
    pub version: &'a str,
    /// The DLLs of its own that it loads.
    pub own_files: &'a [String],
    /// What it asks for and nobody has, each with who asks.
    pub lacks: &'a [String],
    /// Logs of the installs in its Windows, the oldest first.
    pub installs: &'a [PathBuf],
}

/// What a person can paste into a message to someone who helps. It holds no values of environment variables, no arguments
/// and no names of the person or the Mac.
pub fn report(b: &BottleFile, p: &ProgramEntry, s: Option<&SessionFile>, log: &Path, about: &About<'_>) -> String {
    let tried = about.tried;
    let cleaner = Cleaner::new(log);
    let mut out = String::new();
    let mut line = |key: &str, value: String| {
        let _ = writeln!(out, "{key}: {}", cleaner.clean(&value));
    };
    line("Report from", format!("{} {}", brand::NAME, env!("CARGO_PKG_VERSION")));
    about.facts.iter().for_each(|(key, value)| line(key, value.clone()));
    line("Program", p.name.clone());
    if !about.version.is_empty() {
        line("Version", about.version.to_owned());
    }
    let (target, image) = match &p.target {
        Target::Windows { path } => (path.clone(), path.rsplit(['\\', '/']).next()),
        Target::SteamGame { app_id } => (format!("Steam game {app_id}"), None),
    };
    line("Starts", target);
    let class = match p.class {
        ProgramClass::App => "app",
        ProgramClass::Game => "game",
        ProgramClass::Console => "console program",
    };
    let arch = match p.arch {
        Arch::X86 => "x86",
        Arch::X64 => "x64",
        Arch::Arm64 => "arm64",
    };
    line("Kind", format!("{class}, {arch}"));
    line("Engine", b.engine.0.clone());
    line("Graphics", graphics(p));
    line("Settings", settings(b, p));
    line("Components", list(b.runtimes.keys()));
    line(
        "Added",
        list(b.additions.iter().filter(|a| a.gone_in.is_none()).map(|a| &a.name)),
    );
    line("Own DLLs", list(about.own_files));
    line("Lacks", list(about.lacks));
    line(
        "Fixes tried",
        if tried.is_empty() {
            "none".into()
        } else {
            tried.len().to_string()
        },
    );
    tried.iter().for_each(|t| line(&format!("  {}", t.what), t.how.clone()));
    line("Outcome", s.map_or_else(|| "not started yet".into(), outcome));
    if let Some(why) = s.and_then(|s| s.start.failure.as_ref()) {
        line("Failure", failure(why));
    }
    // The messages of a program that went well are nobody's business.
    let went_badly =
        |s: &&SessionFile| s.start.failure.is_some() || matches!(s.outcome, Outcome::Crashed | Outcome::NoWindow);
    if let Some(s) = s.filter(went_badly) {
        let said = s.start.failure.as_ref().and_then(|why| why.said.clone());
        if let Some(said) = said.or_else(|| crate::start::said(&[log])) {
            line("Its last message", said);
        }
    }
    let installs: Vec<String> = about.installs.iter().flat_map(|log| install(log, &cleaner)).collect();
    if !installs.is_empty() {
        section(&mut out, "Installs", installs);
    }
    match log_excerpt(log, image) {
        Ok(excerpt) => out + &excerpt,
        Err(e) if e.kind() == io::ErrorKind::NotFound => out + "\nThere is no log.\n",
        Err(e) => {
            tracing::warn!("could not read {}: {e}", log.display());
            out + "\nThe log could not be read.\n"
        }
    }
}

fn list<T: ToString>(items: impl IntoIterator<Item = T>) -> String {
    let items: Vec<String> = items.into_iter().map(|i| i.to_string()).collect();
    if items.is_empty() {
        "none".into()
    } else {
        items.join(", ")
    }
}

/// One change that was tried about a program, for the report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    /// The change, and who tried it.
    what: String,
    /// How the last start with it ended.
    how: String,
}

/// What was tried about a program, the oldest first. `sessions`: those of the bottle, the newest first.
pub fn attempts(p: &ProgramEntry, known: &StartFile, sessions: &[SessionFile]) -> Vec<Attempt> {
    let attempt = |r: &Remedy, by: &str, how: String| {
        let component = r.runtime.as_ref().map_or(String::new(), |c| format!(" {c}"));
        Attempt {
            what: format!("{}{component}, by {by}", r.id),
            how,
        }
    };
    let own = || sessions.iter().filter(|s| s.program == Some(p.id));
    let mut found: Vec<(u64, Attempt)> = Vec::new();
    let mut by_app: Vec<&Remedy> = Vec::new();
    for s in own() {
        let Some(remedy) = s.start.remedy.as_ref().filter(|r| !by_app.contains(r)) else {
            continue;
        };
        by_app.push(remedy);
        found.push((s.main_start, attempt(remedy, "the app", outcome(s))));
    }
    // One that never came to a start, or whose session is no longer kept.
    for remedy in known.failed.iter().filter(|r| !by_app.contains(r)) {
        found.push((0, attempt(remedy, "the app", "did not help".into())));
    }
    for (i, t) in known.tried.iter().enumerate() {
        let until = known.tried.get(i + 1).map_or(u64::MAX, |next| next.at);
        let with_it = |s: &&SessionFile| {
            (t.at..until).contains(&s.main_start) && s.start.remedy.is_none() && s.start.settings == t.settings
        };
        let how = own().find(with_it).map_or_else(|| "not opened with it".into(), outcome);
        found.push((t.at, attempt(&t.remedy, "the user", how)));
    }
    found.sort_by_key(|(at, _)| *at);
    // Tried before the app wrote this down.
    let is_known = |id: &FixId| {
        known
            .tried
            .iter()
            .map(|t| &t.remedy)
            .chain(by_app.iter().copied())
            .chain(&known.failed)
            .any(|r| r.id == *id)
    };
    let by = if p.fixed_by_itself { "the app" } else { "the user" };
    let earlier = p.fixes.iter().filter(|id| !is_known(id)).map(|id| {
        let remedy = Remedy { id: *id, runtime: None };
        attempt(&remedy, by, "not known how it ended".into())
    });
    earlier.chain(found.into_iter().map(|(_, a)| a)).collect()
}

/// The setting, and who chose it: that decides whether it may be the cause.
fn graphics(p: &ProgramEntry) -> String {
    let step = match p.settings.graphics {
        Graphics::Automatic => return "automatic".into(),
        Graphics::Compatible => FixId::CompatibleGraphics,
        Graphics::Alternative => FixId::AlternativeGraphics,
    };
    let by = match (p.fixes.contains(&step), p.fixed_by_itself) {
        (false, _) => "the user",
        (true, false) => "Try a Fix",
        (true, true) => "the app after a failed start",
    };
    format!("{}, chosen by {by}", p.settings.graphics)
}

/// Like `fmod.dll is missing, which game.exe asks for while it runs; exception 0xc06d007e at game.exe+0x1c2f30`.
fn failure(why: &StartFailure) -> String {
    let asked = |by: &Option<String>| by.as_ref().map_or(String::new(), |by| format!(", which {by} asks for"));
    let mut text = match &why.cause {
        Cause::MissingDll {
            dll,
            needed_by,
            delayed,
        } => {
            let when = if *delayed { " while it runs" } else { "" };
            format!("{dll} is missing{}{when}", asked(needed_by))
        }
        Cause::MissingFunction {
            dll,
            function,
            needed_by,
        } => format!("{dll} has no {function}{}", asked(needed_by)),
        Cause::WrongArchitecture { dll, needed_by } => format!("{dll} is for another processor{}", asked(needed_by)),
        Cause::DotNet { message } => format!(".NET: {message}"),
        Cause::ShowsNothing => "it has a window and shows nothing in it".into(),
        Cause::NoFilm => "it cannot show its films".into(),
        Cause::Crash => "it broke down".into(),
    };
    if let Some(number) = why.exception {
        let _ = write!(text, "; exception {number:#010x}");
    }
    if let Some(place) = &why.place {
        let _ = write!(text, " at {place}");
    }
    text
}

/// Only what differs from a new program. Of environment variables and arguments only the number.
fn settings(b: &BottleFile, p: &ProgramEntry) -> String {
    let s = &p.settings;
    let mut parts = vec![];
    if s.maths != Maths::Automatic {
        parts.push(format!("arithmetic {}", s.maths));
    }
    for (on, name) in [
        (s.hide_direct3d12, "Direct3D 12 hidden"),
        (s.apple_opengl, "Apple's OpenGL"),
        (s.old_program_mode, "older-program mode"),
        (s.performance_overlay, "performance overlay"),
        (!b.high_resolution, "high resolution off"),
        (!b.fast_sync, "safer timing"),
    ] {
        if on {
            parts.push(name.into());
        }
    }
    if !b.language.is_empty() {
        parts.push(format!("language {}", b.language));
    }
    for (count, name) in [
        (s.env.len(), "environment variables"),
        (p.args.len(), "arguments"),
        (b.folders.len(), "shared folders"),
    ] {
        if count > 0 {
            parts.push(format!("{name}: {count}"));
        }
    }
    if parts.is_empty() {
        "standard".into()
    } else {
        parts.join(", ")
    }
}

fn outcome(s: &SessionFile) -> String {
    let how = match s.outcome {
        Outcome::Running => return "still running".into(),
        Outcome::Ended => "ended",
        Outcome::NoWindow => "ended without a window",
        Outcome::Crashed => "crashed",
        Outcome::Stopped => "stopped by the user",
    };
    let window = if s.window_seen {
        "a window was seen"
    } else {
        "no window was seen"
    };
    match s.ended.and_then(|end| end.checked_sub(s.started)) {
        Some(seconds) => format!("{how} after {seconds} seconds, {window}"),
        None => format!("{how}, {window}"),
    }
}

/// Our own first lines of the log, the engine's choices for the program `image`, and the lines that name trouble. Cleaned
/// like `report`, and at most about 300 short lines.
fn log_excerpt(log: &Path, image: Option<&str>) -> io::Result<String> {
    Ok(excerpt(&read(log)?, image, &Cleaner::new(log)))
}

fn excerpt(text: &str, image: Option<&str>, cleaner: &Cleaner) -> String {
    let mut out = String::new();
    section(&mut out, "Start", own_lines(text, cleaner));
    if let Some(image) = image {
        section(&mut out, "Engine's choices", choices(text, image, cleaner));
    }
    let crash = crash(text, cleaner);
    if !crash.is_empty() {
        section(&mut out, "Crash", crash);
    }
    section(&mut out, "Trouble", trouble(text, cleaner));
    out
}

/// What the engine's debugger writes about the first program that broke down: who had called whom, and which DLLs were loaded.
/// Those of the program come first, because the others are the same everywhere.
fn crash(text: &str, cleaner: &Cleaner) -> Vec<String> {
    const CALLS: usize = 24;
    let mut lines = text.lines().skip_while(|l| !l.starts_with("Unhandled exception: "));
    let about: Vec<&str> = lines
        .by_ref()
        .take_while(|l| !l.starts_with("System information:"))
        .collect();
    let part = |title: &'static str| about.iter().skip_while(move |l| **l != title).skip(1);
    let calls = part("Backtrace:").map_while(|l| crate::start::call(l)).take(CALLS);
    let calls: Vec<String> = calls.map(|(module, at)| format!("{module}{at}")).collect();
    // `PE        410000-  425000       Dwarf-4         x87-x86`. The engine's own say `PE-Wine`.
    let modules = part("Modules:").take_while(|l| !l.starts_with("Threads:"));
    let (mut own, mut engines) = (Vec::new(), Vec::new());
    for line in modules {
        let (kind, name) = (line.split(' ').next(), line.split_whitespace().next_back());
        match (kind, name) {
            (Some("PE"), Some(name)) => own.push(name),
            (Some("PE-Wine"), Some(name)) => engines.push(name),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (title, names) in [
        (
            "Calls, the last first",
            &calls.iter().map(String::as_str).collect::<Vec<_>>(),
        ),
        ("Its DLLs and Microsoft's", &own),
        ("The engine's DLLs", &engines),
    ] {
        // Lines stay short enough for `Cleaner`.
        for (i, some) in names.chunks(12).enumerate() {
            let title = if i == 0 { title } else { "  and" };
            out.push(cleaner.clean(&format!("{title}: {}", some.join(", "))));
        }
    }
    out
}

/// What was installed and how that went, from the log of a job. Of its source only the name.
fn install(log: &Path, cleaner: &Cleaner) -> Vec<String> {
    let Ok(text) = read(log) else { return Vec::new() };
    let title = text.lines().next().unwrap_or_default();
    let title = title.rsplit_once(" from ").map_or(title.to_owned(), |(title, source)| {
        format!("{title} from {}", source.rsplit('/').next().unwrap_or_default())
    });
    let steps = steps(&text, cleaner).into_iter().map(|step| format!("  {step}"));
    [cleaner.clean(&title)].into_iter().chain(steps).collect()
}

/// The same for something being installed. `facts` as in `report`, with the job and how it ended.
pub fn job_report(log: &Path, facts: &[(&str, String)]) -> String {
    let cleaner = Cleaner::new(log);
    let mut out = String::new();
    for (key, value) in facts {
        let _ = writeln!(out, "{key}: {}", cleaner.clean(value));
    }
    // A job that failed early has no log.
    out + &job_log_excerpt(log).unwrap_or_default()
}

/// What was run, how each command ended, and the lines that name trouble.
fn job_log_excerpt(log: &Path) -> io::Result<String> {
    let cleaner = Cleaner::new(log);
    let text = read(log)?;
    let mut out = String::new();
    section(&mut out, "Steps", steps(&text, &cleaner));
    section(&mut out, "Trouble", trouble(&text, &cleaner));
    Ok(out)
}

/// The lines that `oc-install` writes between what the commands print.
fn steps(text: &str, cleaner: &Cleaner) -> Vec<String> {
    const STARTS: [&str; 5] = [
        "> ",
        "ended: ",
        "Windows error ",
        "the runner ended early, ",
        "failed: ",
    ];
    // How a part of it failed, such as one of several set-up files, behind its name.
    const FAILED: [&str; 5] = [
        " was not added: ",
        ": InstallerFailed: ",
        ": InstallerCancelled: ",
        "InstallNotSaved: ",
        " was not enough",
    ];
    text.lines()
        .filter(|l| {
            STARTS.iter().any(|s| l.starts_with(s)) || *l == "cancelled" || FAILED.iter().any(|f| l.contains(f))
        })
        .take(LAST)
        .map(|l| cleaner.clean(l))
        .collect()
}

/// Does the log show that the program draws with Direct3D 12?
pub fn uses_direct3d12(log: &Path) -> bool {
    read(log).is_ok_and(|text| draws_with_direct3d12(&text) == Some(true))
}

/// Does the log show that the program drew with an older Direct3D and not with Direct3D 12? Its files alone cannot tell:
/// many games bring both.
pub fn runs_without_direct3d12(log: &Path) -> bool {
    read(log).is_ok_and(|text| draws_with_direct3d12(&text) == Some(false))
}

/// None when the log shows neither. Only the usual graphics write these lines. Many games, all of Unity 6 among them, make a
/// Direct3D 12 device only to look at it and then draw with Direct3D 11: what counts is which one gets the window.
fn draws_with_direct3d12(text: &str) -> Option<bool> {
    let has = |what: &str| text.lines().any(|l| l.contains(what));
    if has(":vkd3d-proton:dxgi_vk_swap_chain_init: Creating swapchain") {
        return Some(true);
    }
    let older = has("Using feature level D3D_FEATURE_LEVEL_");
    (older || has(":vkd3d-proton:")).then_some(!older)
}

fn section(out: &mut String, title: &str, lines: Vec<String>) {
    let _ = writeln!(out, "\n{title}:");
    if lines.is_empty() {
        out.push_str("  (nothing)\n");
    }
    for line in lines {
        let _ = writeln!(out, "  {line}");
    }
}

/// The beginning and the end of the file. Programs print in any encoding: what is not UTF-8 becomes a replacement sign,
/// and without its zero bytes UTF-16 can mostly be read.
pub(crate) fn read(log: &Path) -> io::Result<String> {
    let mut file = File::open(log)?;
    let size = file.metadata()?.len();
    let mut bytes = Vec::new();
    if size <= HEAD + TAIL {
        file.take(HEAD + TAIL).read_to_end(&mut bytes)?;
    } else {
        (&mut file).take(HEAD).read_to_end(&mut bytes)?;
        bytes.extend_from_slice(b"\n");
        file.seek(SeekFrom::Start(size - TAIL))?;
        file.take(TAIL).read_to_end(&mut bytes)?;
    }
    bytes.retain(|b| *b != 0);
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The whole log of a program, of a job or of the app itself, fit to be handed on. It is cleaned like `report`, only that
/// nothing else is left out.
pub fn clean_log(log: &Path) -> io::Result<String> {
    const LIMIT: u64 = 32 << 20;
    let mut bytes = Vec::new();
    File::open(log)?.take(LIMIT).read_to_end(&mut bytes)?;
    bytes.retain(|b| *b != 0);
    let cleaner = Cleaner::new(log);
    let mut out = String::new();
    for line in String::from_utf8_lossy(&bytes).lines().filter_map(without_values) {
        out.push_str(&cleaner.clean_long(line));
        out.push('\n');
    }
    Ok(out)
}

/// A line of ours or of the engine's choices without the values that may hold passwords: arguments, and what follows the
/// first environment variable of a rule.
fn without_values(line: &str) -> Option<&str> {
    if let Some(own) = line.strip_prefix("# ") {
        let end = own.find("env=").map_or(line.len(), |at| "# ".len() + at);
        return (!own.starts_with("Arguments:")).then_some(&line[..end]);
    }
    let of_a_choice = |l: &str| l.starts_with("env ") || l.starts_with("arguments ");
    (!line.strip_prefix(CHOICE).is_some_and(of_a_choice)).then_some(line)
}

/// The lines starting with `# ` before the engine's first line.
fn own_lines(text: &str, cleaner: &Cleaner) -> Vec<String> {
    text.lines()
        .take_while(|l| l.starts_with("# "))
        .filter_map(without_values)
        .take(LAST)
        .map(|l| cleaner.clean(&l["# ".len()..]))
        .collect()
}

/// The engine prints one block per process: its name, then two more spaces before each choice.
fn choices(text: &str, image: &str, cleaner: &Cleaner) -> Vec<String> {
    let title = |l: &str| -> Option<String> {
        let (name, _) = l.strip_prefix("compatdb: ")?.rsplit_once(" [")?;
        (!name.starts_with(' ')).then(|| name.to_lowercase())
    };
    let image = image.to_lowercase();
    let mut lines = text.lines().skip_while(|l| title(l).as_ref() != Some(&image));
    let Some(first) = lines.next() else {
        return vec![];
    };
    let own = lines
        .take_while(|l| l.starts_with(CHOICE))
        .filter_map(without_values)
        .filter_map(|l| l.strip_prefix(CHOICE).filter(|l| !l.contains(" = unset")));
    std::iter::once(first)
        .chain(own)
        .take(LAST)
        .map(|l| cleaner.clean(l))
        .collect()
}

/// Each line once, with the number of times it came.
fn trouble(text: &str, cleaner: &Cleaner) -> Vec<String> {
    let mut found: Vec<(String, usize)> = vec![];
    let mut seen = std::collections::HashMap::new();
    for line in text.lines().filter(|l| names_trouble(l)) {
        let line = without_thread(line);
        let at = *seen.entry(line).or_insert_with(|| {
            found.push((cleaner.clean(line), 0));
            found.len() - 1
        });
        found[at].1 += 1;
    }
    let left_out = found.len().saturating_sub(FIRST + LAST);
    let mut lines: Vec<String> = found
        .into_iter()
        .map(|(line, count)| {
            if count > 1 {
                format!("{line} ({count} times)")
            } else {
                line
            }
        })
        .collect();
    if left_out > 0 {
        lines.splice(FIRST..FIRST + left_out, [format!("({left_out} more lines)")]);
    }
    lines
}

fn names_trouble(line: &str) -> bool {
    // The engine writes this at every start: Windows' Bluetooth driver is of no use here.
    const HARMLESS: &str = "ZwLoadDriver failed to create driver L\"\\\\Registry\\\\Machine\\\\System\\\\CurrentControlSet\\\\Services\\\\winebth\"";
    !line.starts_with("compatdb:")
        && !line.contains(HARMLESS)
        && (line.starts_with("wine: ")
            // How .NET names the cause of the exception in the line before.
            || line.trim_start().starts_with("---> ")
            || ["err:", "Unhandled", "not found"]
                .iter()
                .any(|word| line.contains(word)))
}

/// `0024:err:…` without the number of the thread, so that equal lines count as equal.
fn without_thread(line: &str) -> &str {
    match line.split_once(':') {
        Some((id, rest)) if id.len() == 4 && id.bytes().all(|b| b.is_ascii_hexdigit()) => rest,
        _ => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixes::tests::{bottle, program};
    use oc_model::{FixId, SharedFolder, Tried};
    use proptest::prelude::*;
    use std::path::PathBuf;

    fn sample(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/logs").join(name)
    }
    fn remedy(id: FixId, runtime: Option<&str>) -> Remedy {
        Remedy {
            id,
            runtime: runtime.map(Into::into),
        }
    }
    fn write(bytes: &[u8]) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::with_prefix("report").unwrap();
        std::fs::write(file.path(), bytes).unwrap();
        file
    }
    fn session(outcome: Outcome, ended: Option<u64>) -> SessionFile {
        SessionFile {
            schema: 1,
            program: None,
            tree: 1,
            main_pid: 1,
            main_start: 1,
            owns_session: true,
            started: 100,
            ended,
            window_seen: false,
            outcome,
            acknowledged: false,
            start: Default::default(),
            log: PathBuf::new(),
        }
    }

    #[test]
    fn report_of_a_crash() {
        let mut p = program(ProgramClass::Game, Arch::X86);
        p.target = Target::Windows {
            path: r"C:\Test\X87-x86.exe".into(),
        };
        p.args = vec!["-login".into(), "hunter2".into()];
        p.settings.graphics = Graphics::Compatible;
        p.settings.env.insert("API_KEY".into(), "hunter2".into());
        p.fixes = vec![FixId::AddRuntime, FixId::CompatibleGraphics];
        let mut b = bottle(vec![p]);
        b.runtimes.insert("vc2010".into(), 1);
        b.folders.push(SharedFolder {
            letter: 'M',
            path: "/Users/anna/Secret plans".into(),
            writable: false,
        });
        let mut s = session(Outcome::Crashed, Some(112));
        (s.program, s.main_start) = (Some(b.programs[0].id), 9);
        let mut known = StartFile {
            schema: 1,
            files: String::new(),
            proven: Vec::new(),
            announce: None,
            asked_for_picture: false,
            trial: None,
            wish: None,
            failed: Vec::new(),
            declined: Vec::new(),
            full_screen: None,
            keeps_full_screen: false,
            wrong: Vec::new(),
            chosen_at: 0,
            tried: Vec::new(),
            no_help: Vec::new(),
            used_up: String::new(),
        };
        // As it is after an update of the app: only the names of the fixes are known.
        let before = attempts(&b.programs[0], &known, std::slice::from_ref(&s));
        let before: Vec<_> = before.iter().map(|a| (a.what.as_str(), a.how.as_str())).collect();
        let how = "not known how it ended";
        assert_eq!(
            before,
            [
                ("add-runtime, by the user", how),
                ("compatible-graphics, by the user", how)
            ]
        );
        known.tried = vec![
            Tried {
                remedy: remedy(FixId::AddRuntime, Some("vc2010")),
                at: 3,
                settings: String::new(),
            },
            Tried {
                remedy: remedy(FixId::CompatibleGraphics, None),
                at: 5,
                settings: String::new(),
            },
        ];
        let known = attempts(&b.programs[0], &known, std::slice::from_ref(&s));
        let text = {
            let about = About {
                tried: &known,
                version: "1.0.7.0",
                own_files: &["binkw32.dll".into()],
                lacks: &["xlive.dll, which x87-x86.exe asks for".into()],
                ..About::default()
            };
            report(&b, &b.programs[0], Some(&s), &sample("crash-x86.log"), &about)
        };
        for part in [
            "Program: Test\n",
            "Starts: C:\\Test\\X87-x86.exe\n",
            "Kind: game, x86\n",
            "Engine: mach9-test\n",
            "Graphics: compatible, chosen by Try a Fix\n",
            "Settings: environment variables: 1, arguments: 2, shared folders: 1\n",
            "Version: 1.0.7.0\n",
            "Components: vc2010\n",
            "Added: none\nOwn DLLs: binkw32.dll\nLacks: xlive.dll, which x87-x86.exe asks for\n",
            "\nCrash:\n  Calls, the last first: ucrtbase+0x5d230, ucrtbase+0x6fac7, ",
            ", x87-x86 printf+0x31, x87-x86+0x15ae, x87-x86 __tmainCRTStartup+0xdd, ",
            "  Its DLLs and Microsoft's: x87-x86\n  The engine's DLLs: ucrtbase, kernelbase, kernel32, ntdll\n",
            "Fixes tried: 2\n  add-runtime vc2010, by the user: not opened with it\n",
            "\n  compatible-graphics, by the user: crashed after 12 seconds, no window was seen\nOutcome:",
            "Outcome: crashed after 12 seconds, no window was seen\n",
            "  Engine: mach9-0.9.0-rc.1\n",
            "  Rules: exe=*;dll_overrides=mshtml=default;\n",
            "  compatdb: x87-x86.exe [i386]\n",
            "  d3d9 = mtld3d (from ~/engine/lib/wine/d3d9/mtld3d), built-in\n",
            "  wine: Unhandled page fault on read access to 40A6D85F",
            "  Unhandled exception: page fault on read access",
            "  fixme:dbghelp_dwarf:compute_location Unhandled attr op: 9c (11 times)\n",
        ] {
            assert!(text.contains(part), "{part:?} is not in:\n{text}");
        }
        for hidden in [
            "hunter2",
            "API_KEY",
            "anna",
            "Secret plans",
            "REDUCED",
            " = unset",
            "wineboot.exe",
            "Arguments",
        ] {
            assert!(!text.contains(hidden), "{hidden:?} is in:\n{text}");
        }
    }

    #[test]
    fn a_whole_log_can_be_handed_on() {
        let log = write(
            b"# Engine: mach9\n# Arguments: --key hunter2\n# Rules: exe=*;env=API_KEY=hunter2;x=y\n\
              Test from /Users/anna/Test/setup.exe\ncompatdb: test.exe [i386]\ncompatdb:   env API_KEY = hunter2\n\
              compatdb:   arguments --key hunter2\ncompatdb:   d3d9 = builtin\n\tat Test.Main()\n\
              c\0:\0\\\0x\0\nlogin password=hunter2\nno end",
        );
        assert_eq!(
            clean_log(log.path()).unwrap(),
            "# Engine: mach9\n# Rules: exe=*;\nTest from ~/Test/setup.exe\ncompatdb: test.exe [i386]\n\
             compatdb:   d3d9 = builtin\n\tat Test.Main()\nc:\\x\nlogin password=…\nno end\n"
        );
    }

    #[test]
    fn a_failure_names_the_file_who_asked_and_the_place() {
        let mut p = program(ProgramClass::Game, Arch::X64);
        p.settings.graphics = Graphics::Alternative;
        let b = bottle(vec![p]);
        let mut s = session(Outcome::Crashed, Some(112));
        let text = report(&b, &b.programs[0], Some(&s), Path::new(""), &About::default());
        assert!(
            text.contains("Graphics: alternative, chosen by the user\n") && !text.contains("Failure"),
            "{text}"
        );
        let mut says = |cause, exception, place: Option<&str>| {
            s.start.failure = Some(StartFailure {
                said: None,
                exception,
                place: place.map(Into::into),
                cause,
            });
            let text = report(&b, &b.programs[0], Some(&s), Path::new(""), &About::default());
            text.lines()
                .find_map(|l| l.strip_prefix("Failure: ").map(str::to_owned))
                .unwrap()
        };
        let missing = Cause::MissingDll {
            dll: "fmod.dll".into(),
            needed_by: Some("game.exe".into()),
            delayed: true,
        };
        assert_eq!(
            says(missing, Some(0xc06d_007e), Some("game.exe+0x10")),
            "fmod.dll is missing, which game.exe asks for while it runs; exception 0xc06d007e at game.exe+0x10"
        );
        assert_eq!(
            says(Cause::Crash, Some(0xc000_0005), None),
            "it broke down; exception 0xc0000005"
        );
        assert_eq!(
            says(Cause::ShowsNothing, None, None),
            "it has a window and shows nothing in it"
        );
    }

    #[test]
    fn names_of_the_person_and_the_mac_stay_out() {
        let cleaner = Cleaner::with_names("annabelle", "Annabelles-iMac.local");
        let text = "0024:err:x: Annabelle on ANNABELLES-IMAC\nz:\\users\\annabelle\\save not found\n";
        let out = excerpt(text, None, &cleaner);
        assert!(
            out.contains("Trouble:\n  err:x: … on …\n  z:~\\save not found\n"),
            "{out}"
        );
    }

    #[test]
    fn a_dotnet_error_comes_with_its_cause() {
        let log = write(
            b"Unhandled exception. System.TypeInitializationException: The type initializer threw an exception.\r\n\
              \x20---> System.Runtime.InteropServices.COMException (0x80070490): Element\r\n\
              \x20  at PaintDotNet.Direct2D1.EffectCategories..cctor()\r\n",
        );
        let text = log_excerpt(log.path(), None).unwrap();
        assert!(
            text.contains("  Unhandled exception. System.TypeInitializationException"),
            "{text}"
        );
        assert!(
            text.contains("COMException (0x80070490)") && !text.contains("cctor"),
            "{text}"
        );
    }

    #[test]
    fn trouble_of_a_missing_dll() {
        let text = log_excerpt(&sample("missing-dll-x86.log"), Some("dep.exe")).unwrap();
        assert!(
            text.contains(r#"Library ocmissing.dll (which is needed by L"C:\\t\\loader-x86\\ocmiddle.dll") not found"#)
        );
        assert!(text.contains("  compatdb: dep.exe [i386]\n"));
    }

    #[test]
    fn what_every_start_writes_is_no_trouble() {
        for name in ["crash-x86.log", "missing-dll-x86.log", "direct3d12-x64.log"] {
            assert!(std::fs::read_to_string(sample(name)).unwrap().contains("winebth"));
            assert!(!log_excerpt(&sample(name), None).unwrap().contains("winebth"), "{name}");
        }
    }

    #[test]
    fn a_failed_installation() {
        let log = write(
            b"Fx from /Users/anna/Secret plans/setup.exe\n\
            > D:\\setup.exe /S\n--- output ---\nmsync: up and running.\n0024:err:msi:x\nended: exit code 5\n\
            Visual C++ 2022 was not added: DownloadFailed: no connection\n",
        );
        assert_eq!(
            job_log_excerpt(log.path()).unwrap(),
            "\nSteps:\n  > D:\\setup.exe /S\n  ended: exit code 5\n  \
             Visual C++ 2022 was not added: DownloadFailed: no connection\n\nTrouble:\n  err:msi:x\n"
        );
    }

    #[test]
    fn direct3d12_is_seen_in_the_log() {
        assert!(uses_direct3d12(&sample("direct3d12-x64.log")));
        assert!(!uses_direct3d12(&sample("crash-x86.log")));
        assert!(!uses_direct3d12(&sample("nothing.log")));
    }

    #[test]
    fn knows_a_program_on_direct3d_11() {
        let dir = tempfile::TempDir::new().unwrap();
        let says = |text: &str| {
            let log = dir.path().join("log");
            std::fs::write(&log, text).unwrap();
            runs_without_direct3d12(&log)
        };
        let eleven = "info:  Using feature level D3D_FEATURE_LEVEL_11_0\n";
        assert!(says(&format!("a\n{eleven}b\n")));
        assert!(!says("nothing was drawn\n"));
        // A look at Direct3D 12 changes nothing, a window for it does.
        let looks = "1.5:0020:0024:info:vkd3d-proton:vkd3d_instance_init: vkd3d-proton - build: 9.\n";
        let window = "1.5:0020:0024:info:vkd3d-proton:dxgi_vk_swap_chain_init: Creating swapchain (240 x 160), BufferCount = 2.\n";
        assert!(says(&format!("{looks}{eleven}")));
        assert!(!says(looks));
        assert!(!says(&format!("{eleven}{looks}{window}")));
        assert!(!runs_without_direct3d12(&dir.path().join("missing")));
    }

    #[test]
    fn outcomes() {
        for (s, words) in [
            (session(Outcome::Running, None), "still running"),
            (
                session(Outcome::Ended, Some(100)),
                "ended after 0 seconds, no window was seen",
            ),
            (
                session(Outcome::NoWindow, Some(1)),
                "ended without a window, no window was seen",
            ),
            (
                session(Outcome::Stopped, None),
                "stopped by the user, no window was seen",
            ),
        ] {
            assert_eq!(outcome(&s), words);
        }
    }

    /// What was run to help the program, and how that went, tells more than that no component is there.
    #[test]
    fn a_report_names_the_installers_and_the_last_message() {
        let b = bottle(vec![program(ProgramClass::Game, Arch::X86)]);
        let failed = write(
            b"Test from /Users/anna/Games/Test/Redist/vcredist_x86.exe\nBottle: 1\n> D:\\vcredist_x86.exe /q\n\
            --- output ---\n0024:err:x:something in /Users/anna\n\
            vcredist_x86.exe: InstallerFailed: the engine had to be killed before it saved the registry\n\
            failed: InstallerFailed: the engine had to be killed before it saved the registry\n",
        );
        let worked = write(b"Test from /x/dx.exe\nBottle: 1\n> D:\\dx.exe /q\nended: exit code 0\n");
        let installs = [failed.path(), worked.path()].map(PathBuf::from);
        let about = About {
            installs: &installs,
            ..About::default()
        };
        let log = write(
            b"0024:trace:msgbox:MSGBOX_OnInit L\"Out of memory in C:\\\\users\\\\user\\\\x.\\n\\nTell /Users/anna\"\n\
            wine: Unhandled page fault on write access to 00000000 at address 005A9346 (thread 0024), starting debugger...\n",
        );
        let of = |outcome| report(&b, &b.programs[0], Some(&session(outcome, Some(1))), log.path(), &about);
        assert!(!of(Outcome::Ended).contains("last message"));
        let text = of(Outcome::Crashed);
        for part in [
            "\nIts last message: Out of memory in C:\\users\\user\\x. Tell ~\n",
            "\nInstalls:\n  Test from vcredist_x86.exe\n    > D:\\vcredist_x86.exe /q\n    vcredist_x86.exe: InstallerFailed: the engine",
            "\n    failed: InstallerFailed: the engine had to be killed before it saved the registry\n  Test from dx.exe\n",
            "\n    ended: exit code 0\n",
        ] {
            assert!(text.contains(part), "{part:?} is not in:\n{text}");
        }
        assert!(!text.contains("anna") && !text.contains("something in"), "{text}");
    }

    #[test]
    fn no_line_of_either_report_names_the_person() {
        let b = bottle(vec![program(ProgramClass::App, Arch::X64)]);
        let facts = [
            ("Job", "Anna's game".to_owned()),
            (
                "Could not start",
                "internal: /Users/anna/x is Anna's\nand /Users/ben/y".to_owned(),
            ),
        ];
        let log = Path::new("/Users/anna/nothing/here.log");
        let about = About {
            facts: &facts,
            lacks: &["x.dll, which /Users/ben/y asks for".into()],
            version: "Anna's",
            ..About::default()
        };
        for text in [report(&b, &b.programs[0], None, log, &about), job_report(log, &facts)] {
            let lower = text.to_lowercase();
            assert!(!lower.contains("anna") && !lower.contains("ben"), "{text}");
            assert!(text.contains("Could not start: internal: ~/x is"), "{text}");
        }
    }

    #[test]
    fn the_mac_comes_right_after_the_app() {
        let b = bottle(vec![program(ProgramClass::App, Arch::X64)]);
        let mac = [
            ("macOS", "26.7.3 (25H1)".to_owned()),
            ("Mac", "Mac16,8, Apple M4 Pro, 24 GB".to_owned()),
        ];
        let about = About {
            facts: &mac,
            ..About::default()
        };
        let text = report(&b, &b.programs[0], None, Path::new("/nothing/here.log"), &about);
        let lines: Vec<_> = text.lines().take(4).collect();
        assert!(lines[0].starts_with("Report from: "));
        assert_eq!(
            lines[1..],
            [
                "macOS: 26.7.3 (25H1)",
                "Mac: Mac16,8, Apple M4 Pro, 24 GB",
                "Program: Test"
            ]
        );
    }

    #[test]
    fn a_report_without_a_log_or_session() {
        let b = bottle(vec![program(ProgramClass::App, Arch::X64)]);
        let text = report(
            &b,
            &b.programs[0],
            None,
            Path::new("/nothing/here.log"),
            &About::default(),
        );
        let nothing = "Components: none\nAdded: none\nOwn DLLs: none\nLacks: none\nFixes tried: none\n";
        assert!(text.contains(&format!("Settings: standard\n{nothing}Outcome: not started yet\n")));
        assert!(text.ends_with("There is no log.\n"));
    }

    #[test]
    fn huge_logs_stay_short_and_keep_both_ends() {
        let mut bytes = b"# Engine: first\n0024:err:x:first\n".to_vec();
        while bytes.len() < 6 << 20 {
            let n = bytes.len();
            bytes.extend(format!("0024:err:x:line {n} {}\n", "long ".repeat(200)).bytes());
        }
        bytes.extend(b"0024:err:x:last\n");
        let file = write(&bytes);
        let text = log_excerpt(file.path(), None).unwrap();
        assert!(text.len() < 60_000, "{}", text.len());
        for part in ["Engine: first", "err:x:first\n", "more lines)", "err:x:last\n"] {
            assert!(text.contains(part), "{part}");
        }
    }

    #[test]
    fn any_encoding_can_be_read() {
        let mut bytes = b"\xff\xfe caf\xe9 not found\r\n".to_vec();
        bytes.extend("err: für zwei\n".encode_utf16().flat_map(u16::to_le_bytes));
        bytes.extend("\n0024:err:x:日本語\n".bytes());
        let text = log_excerpt(write(&bytes).path(), None).unwrap();
        for part in ["caf\u{fffd} not found\n", "err: f", "err:x:日本語\n"] {
            assert!(text.contains(part), "{part:?} is not in {text}");
        }
        assert!(!text.contains(['\0', '\r']));
    }

    proptest! {
        #[test]
        fn never_fails_on_any_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..2000)) {
            log_excerpt(write(&bytes).path(), Some("x.exe")).unwrap();
        }
    }
}
