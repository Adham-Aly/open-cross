//! Try a Fix, logs, and the report for whoever helps.

use crate::{
    App, Core,
    disk::{micros_now, problems, written},
    failure::Logged,
    jobs::Order,
    library::{NoFixLeft, ended_badly},
    shown,
    steam::steam_app,
    views::FixOffer,
};
use oc_engine::{is_builtin, output, paths::find_dll};
use oc_help::Fix;
use oc_inspect::Why;
use oc_model::*;
use oc_recover::Evidence;
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

/// Missing DLLs are reported while a program starts, so the beginning of the log is enough.
const LOG_START: u64 = 4 << 20;

impl App {
    /// The next step worth trying. None: all were tried and did not help. Then the settings are as they were before the first,
    /// and the next call begins again. Installed components stay.
    pub fn next_fix(&self, program: &str) -> Result<Option<FixOffer>> {
        self.core.with(program, |b, p| {
            let offer = |fix: Fix| {
                let component = fix.runtime.as_deref().and_then(oc_help::runtime);
                let (component, source) = component.map(|r| (r.name, r.source)).unwrap_or_default();
                let (title, explanation) = fix_words(fix.id, &p.name, &component, &source);
                FixOffer {
                    id: fix.id.to_string(),
                    title,
                    explanation,
                }
            };
            let next = self.core.next_fix(b, p, &self.core.starts().read(b, p))?;
            if next.is_none() {
                self.core.take_back(p.id, true)?;
                self.core.reread(b.id);
            }
            Ok(next.map(offer))
        })
    }

    /// Returns the job when the fix is a download, which then notes the fix itself.
    pub fn apply_fix(&self, program: &str, fix: &str) -> Result<Option<String>> {
        let core = &self.core;
        core.with(program, |b, p| {
            let id: FixId = fix
                .parse()
                .map_err(|_| OcError::new(Code::NotFound, format!("there is no fix {fix:?}")))?;
            if id != FixId::AddRuntime {
                core.note_fix(b.id, p.id, &Fix { id, runtime: None })?;
                return Ok(None);
            }
            let component = core
                .next_fix(b, p, &core.starts().read(b, p))?
                .and_then(|f| f.runtime)
                .ok_or_else(|| {
                    OcError::new(Code::NotFound, "no component is missing").with("name", "The missing component")
                })?;
            let order = Order::Component {
                bottle: b.id,
                program: p.id,
                component,
                local: None,
                opening: None,
            };
            self.start(order).map(Some)
        })
    }

    /// Also what the app has found by itself, which it does not try again then.
    pub fn undo_fixes(&self, program: &str) -> Result<()> {
        let core = &self.core;
        core.with(program, |b, p| {
            core.starts().update(b, p, |s| {
                s.no_help.clear();
                if !p.fixed_by_itself {
                    return;
                }
                let ours = p.fixes.iter().map(|id| Remedy { id: *id, runtime: None });
                s.declined.extend(ours);
                s.announce = None;
            })
        })?;
        core.change_program(program, &mut |b, at| {
            undo_steps(b, b.programs[at].id);
            Ok(())
        })
    }

    /// The newest log of a program, or the log of a job, as a copy to show.
    pub fn log_path(&self, program_or_job: &str) -> Result<Option<String>> {
        let log = match self.core.jobs.find(program_or_job) {
            Some(job) => self.core.job_log(job),
            None => self.core.with_any(program_or_job, |b, p| {
                Ok(self.core.telling_session(b, p)?.map(|s| s.log))
            })?,
        };
        log.map(|log| shown::show(&self.core.layout(), &log)).transpose()
    }

    /// Text for someone who helps. Names no home folder.
    pub fn report(&self, program_or_job: &str) -> Result<String> {
        if let Some(job) = self.core.jobs.find(program_or_job) {
            return Ok(self.core.job_report(job));
        }
        self.core.with_any(program_or_job, |b, p| {
            let session = self.core.telling_session(b, p)?;
            // Its place also tells the person's name, which a report leaves out. So one is named even when there is none.
            let none = self.core.layout().logs(p.id).join("none.log");
            let log = session.as_ref().map_or(&none, |s| &s.log);
            let mut facts = oc_proc::mac::description();
            // Without this, a start that never came as far as the engine leaves nothing in a report.
            let refused = problems(&self.core.layout()).filter(|(_, f)| f.program == p.id);
            if let Some((_, f)) = refused.max_by_key(|(path, _)| written(path)) {
                facts.push(("Could not start", format!("{}: {}", f.code, f.detail)));
            }
            let tried = oc_help::attempts(p, &self.core.starts().read(b, p), &self.core.store.sessions(b.id)?);
            let evidence = Evidence::of(&self.core.layout(), b, p);
            let version = evidence.program.as_ref().map_or("", |pe| pe.version.version.as_str());
            let is_main = |file: &str| match &p.target {
                Target::Windows { path } => path
                    .rsplit(['\\', '/'])
                    .next()
                    .is_some_and(|n| n.eq_ignore_ascii_case(file)),
                Target::SteamGame { .. } => false,
            };
            let names = evidence.files.iter().map(|(name, _)| name.clone());
            let own_files: Vec<String> = names.filter(|name| !is_main(name)).collect();
            let installs = self.core.store.job_logs(b.id).logged("find the logs of installs");
            let about = oc_help::About {
                facts: &facts,
                tried: &tried,
                version,
                own_files: &own_files,
                lacks: &lacks(&evidence),
                installs: &installs.unwrap_or_default(),
            };
            Ok(oc_help::report(b, p, session.as_ref(), log, &about))
        })
    }
}

impl Core {
    pub fn note_fix(&self, bottle: BottleId, program: ProgramId, fix: &Fix) -> Result<()> {
        self.with(&program.to_string(), |b, p| {
            let known = self.starts().read(b, p);
            let mut with = b.clone();
            oc_recover::apply(&mut with, program, &known, fix, false);
            // First: when the power fails in between, the fix is offered again. The other way round nobody would take it back.
            let fixed = with.programs.iter().find(|e| e.id == program).unwrap_or(p);
            self.starts().note_tried(&with, fixed, fix, micros_now())?;
            self.change(bottle, &mut |b| {
                oc_recover::apply(b, program, &known, fix, false);
                Ok(())
            })
        })
    }

    /// The person's fixes go, and the settings are again what they were before. `all`: there is none left to try. Then nothing
    /// offers Try a Fix from now on, until a setting or a file of the program changes, and after that it begins again.
    ///
    /// Only on the disk: whoever calls this looks at the bottle again.
    ///
    /// What the app has found by itself stays: without it the program does not start. So does an installed component.
    fn take_back(&self, program: ProgramId, all: bool) -> Result<()> {
        let name = program.to_string();
        self.with(&name, |b, p| {
            let is_ours = p.fixes.is_empty() || p.fixed_by_itself;
            let mut after = b.clone();
            if !is_ours {
                oc_help::undo_all(&mut after, program);
            }
            let as_before = after.programs.iter().find(|e| e.id == program).unwrap_or(p);
            let mut known = self.starts().read(b, p);
            if !is_ours {
                let new = p.fixes.iter().filter(|id| !known.no_help.contains(id)).copied();
                let new: Vec<_> = new.collect();
                known.no_help.extend(new);
            }
            let all = all || self.next_fix(&after, as_before, &known)?.is_none();
            // First, or the same fix would be offered once more, and when the power fails in between, this is done again.
            self.starts().update(b, p, |s| {
                s.no_help = known.no_help;
                if all {
                    s.no_help.clear();
                    s.used_up = oc_recover::settings_digest(&after, as_before);
                }
            })?;
            if is_ours {
                return Ok(());
            }
            self.write_change(b.id, &mut |b| {
                undo_steps(b, program);
                Ok(())
            })
        })
    }

    /// A fix with which the program did not start either is not kept. Was there one?
    pub fn take_back_failed(&self, id: BottleId) -> Result<bool> {
        let b = self.store.load(id).ok().filter(|b| b.live_tree != 0);
        let Some(b) = b.filter(|b| self.require_fitting(b).is_ok()) else {
            return Ok(false);
        };
        let failed = self.failed_fixes(&b, &self.store.sessions(id)?);
        failed.iter().try_for_each(|p| self.take_back(*p, false))?;
        Ok(!failed.is_empty())
    }

    /// Programs for which no fix is left to try. That is found out for those that ended badly the last time.
    pub fn beyond_fixes(&self, bottle: BottleId) -> Result<HashMap<ProgramId, NoFixLeft>> {
        let (b, sessions) = (&self.store.load(bottle)?, &self.store.sessions(bottle)?);
        let mut found = HashMap::new();
        for p in &b.programs {
            let last = sessions.iter().find(|s| s.program == Some(p.id));
            let has_failed = last.is_some_and(|s| ended_badly(s).is_some());
            let known = self.starts().read(b, p);
            let used_up = known.used_up == oc_recover::settings_digest(b, p);
            if used_up || has_failed && self.next_fix(b, p, &known)?.is_none() {
                let all_tried = used_up && !known.tried.is_empty() && !has_run_since(&known, p, sessions);
                let how = if all_tried {
                    NoFixLeft::AllTried
                } else {
                    NoFixLeft::NoneFits
                };
                found.insert(p.id, how);
            }
        }
        Ok(found)
    }

    /// Programs that did not start with the person's last fix, and still have it.
    fn failed_fixes(&self, b: &BottleFile, sessions: &[SessionFile]) -> Vec<ProgramId> {
        let has_one = |p: &&ProgramEntry| {
            let own: Vec<_> = sessions.iter().filter(|s| s.program == Some(p.id)).collect();
            !p.fixes.is_empty()
                && !p.fixed_by_itself
                && did_not_help(&self.starts().read(b, p), &own, &oc_recover::settings_digest(b, p))
        };
        b.programs.iter().filter(has_one).map(|p| p.id).collect()
    }

    /// The last one with a log.
    fn newest_session(&self, b: &BottleFile, p: &ProgramEntry) -> Result<Option<SessionFile>> {
        let mut sessions = self.store.sessions(b.id)?.into_iter();
        Ok(sessions.find(|s| s.program == Some(p.id) && s.log.is_file()))
    }

    /// The one that tells the most about the last opening: the first, before anything was tried, unless a later one went well.
    fn telling_session(&self, b: &BottleFile, p: &ProgramEntry) -> Result<Option<SessionFile>> {
        let newest = self.newest_session(b, p)?;
        let Some(failed) = newest
            .as_ref()
            .filter(|s| s.start.failure.is_some() && s.start.opening != 0)
        else {
            return Ok(newest);
        };
        let of_opening = |s: &SessionFile| s.program == Some(p.id) && s.start.opening == failed.start.opening;
        // The newest is the first of them.
        let sessions = self.store.sessions(b.id)?.into_iter().rev();
        Ok(sessions
            .into_iter()
            .find(|s| of_opening(s) && s.log.is_file())
            .or(newest))
    }

    fn next_fix(&self, b: &BottleFile, p: &ProgramEntry, known: &StartFile) -> Result<Option<Fix>> {
        // What did not help is not offered again.
        let mut tried = oc_recover::tried(known);
        if !oc_engine::has_alternative_graphics(&b.engine) {
            tried.push(FixId::AlternativeGraphics);
        }
        let log = self.newest_session(b, p)?.map(|s| s.log);
        let mut pe = self.pe_of(b, p);
        if log.as_deref().is_some_and(oc_help::uses_direct3d12) {
            pe.imports.push("d3d12.dll".into());
        } else if log.as_deref().is_some_and(oc_help::runs_without_direct3d12) {
            pe.imports.retain(|dll| !dll.starts_with("d3d12"));
        }
        let mut missing = log.as_deref().map(missing_dlls).unwrap_or_default();
        if !oc_engine::has_visual_cpp(&b.engine) {
            // Where the engine's own runtime is good, only a log line asks for Microsoft's. Here an import does as well.
            missing.extend(pe.imports.iter().cloned());
        }
        let missing = oc_help::missing_runtimes(&pe, &missing, &|dll| self.has_dll(b, p, dll));
        // Without its .NET a program cannot even start, so that comes first.
        let mut missing: Vec<_> = self.missing_dotnet(b, p, pe.arch).into_iter().chain(missing).collect();
        missing.retain(|id| !known.failed.iter().any(|r| r.runtime.as_ref() == Some(id)));
        Ok(oc_help::next_fix(b, p, &pe, &missing, &tried))
    }

    /// What the program's file says; without one, only what the library knows.
    fn pe_of(&self, b: &BottleFile, p: &ProgramEntry) -> PeInfo {
        let pe = match steam_app(p) {
            Some(game) => self.program_of_game(game),
            None => self.file_of(b, p).and_then(|file| oc_inspect::whole_info(&file).ok()),
        };
        pe.unwrap_or_else(|| PeInfo {
            arch: p.arch,
            gui: p.class != ProgramClass::Console,
            is_dll: false,
            dotnet: false,
            imports: Vec::new(),
            delay_imports: Vec::new(),
            version: VersionStrings::default(),
            wants_admin: false,
        })
    }

    fn missing_dotnet(&self, b: &BottleFile, p: &ProgramEntry, arch: Arch) -> Option<String> {
        let config = oc_inspect::dotnet_config(&self.file_of(b, p)?).logged("read what .NET a program needs")??;
        let versions = |folder: &str| {
            let folder = self.to_mac(b, folder).and_then(|f| fs::read_dir(f).ok());
            let entries = folder.into_iter().flatten().flatten();
            entries.filter_map(|e| e.file_name().into_string().ok()).collect()
        };
        oc_help::missing_dotnet(arch, &config, &versions)
    }

    /// Is there a real copy of the DLL beside the program or in Windows, not the engine's stand-in?
    fn has_dll(&self, b: &BottleFile, p: &ProgramEntry, dll: &str) -> bool {
        let program = match &p.target {
            Target::Windows { path } => path,
            Target::SteamGame { .. } => "",
        };
        let copies = find_dll(b, &self.layout(), b.live_tree, program, p.arch, dll);
        copies.iter().any(|file| !is_builtin(file))
    }

    pub fn job_log(&self, job: JobId) -> Option<PathBuf> {
        Some(self.layout().job_log(job)).filter(|log| log.is_file())
    }

    fn job_report(&self, job: JobId) -> String {
        let p = self.place();
        let mut facts = vec![
            ("Report from", format!("{} {}", brand::NAME, brand::VERSION)),
            ("Engine", p.engine.id().0.clone()),
        ];
        facts.extend(oc_proc::mac::description());
        if let Some(view) = self.jobs.view(job) {
            facts.push(("Job", view.title));
            if let Some(m) = view.message {
                facts.push(("Result", m.code));
                facts.push(("Detail", m.detail));
            }
        }
        oc_help::job_report(&p.layout.job_log(job), &facts)
    }
}

/// What a program asks for and nobody has, in the words of the report.
fn lacks(e: &Evidence) -> Vec<String> {
    let missing = e.missing.iter().map(|m| {
        let by = m.asked_by.file_name().unwrap_or_default().to_string_lossy();
        let when = if m.at_start { "at the start" } else { "later or never" };
        let why = match m.why {
            Why::Absent => "",
            Why::WrongArch { .. } => ", there is only one for another processor",
            Why::DebugRuntime => ", which only developers have",
        };
        format!("{} (for {by}, {when}{why})", m.dll)
    });
    missing
        .chain(e.parts.iter().cloned())
        .chain(e.components.iter().cloned())
        .collect()
}

fn undo_steps(b: &mut BottleFile, program: ProgramId) {
    oc_help::undo_all(b, program);
    for p in b.programs.iter_mut().filter(|p| p.id == program) {
        p.fixed_by_itself = false;
    }
}

/// Has the program failed with what the person tried last, and never run with it? `settings` are its present ones, `sessions`
/// its own, the newest first. One that has run keeps the fix, however it ended today.
fn did_not_help(known: &StartFile, sessions: &[&SessionFile], settings: &str) -> bool {
    // It is open, or the app tries something by itself.
    if known.trial.is_some() || sessions.first().is_none_or(|s| s.ended.is_none()) {
        return false;
    }
    let since = known.tried.last().map_or(u64::MAX, |t| t.at);
    // After it, the app may have tried something in the same opening.
    let with_it = |s: &&&SessionFile| s.main_start >= since && s.start.settings == settings;
    let shows_nothing = |s: &SessionFile| match &s.start.failure {
        Some(why) => why.cause != Cause::NoFilm,
        None => s.start.stuck,
    };
    // Also when the person had to stop it.
    let failed = |s: &&SessionFile| s.outcome == Outcome::Crashed || s.outcome == Outcome::NoWindow || shows_nothing(s);
    sessions.iter().find(with_it).is_some_and(failed) && !known.proven.iter().any(|s| s == settings)
}

/// Has it run normally after all, since the person tried something? What happens to it now is something else.
fn has_run_since(known: &StartFile, p: &ProgramEntry, sessions: &[SessionFile]) -> bool {
    let since = known.tried.last().map_or(0, |t| t.at);
    let is_good = |s: &SessionFile| s.window_seen && matches!(s.outcome, Outcome::Ended | Outcome::Stopped);
    let mut of_program = sessions.iter().filter(|s| s.program == Some(p.id));
    of_program.any(|s| s.main_start >= since && is_good(s))
}

fn missing_dlls(log: &Path) -> Vec<String> {
    let Ok(file) = fs::File::open(log) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for line in BufReader::new(file.take(LOG_START)).split(b'\n').map_while(|l| l.ok()) {
        found.extend(output::missing_dll(&String::from_utf8_lossy(&line)));
    }
    found.sort();
    found.dedup();
    found
}
