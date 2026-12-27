//! What each command does: calls the service and turns the answer into JSON.

use crate::{Cli, Command, FolderChange, Sort, Tool, waiting};
use oc_app::{App, DropResult, Event, Events, GivenEngine, Options, ProgramView, WindowsTool, open_launcher};
use oc_model::*;
use serde_json::{Value, json};
use std::{
    env,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const LOG_LINES: usize = 200;

/// The JSON of an error.
pub struct Failure(pub Value);
impl From<OcError> for Failure {
    fn from(e: OcError) -> Self {
        Self(json!({ "code": e.code, "detail": e.detail, "params": e.params }))
    }
}

/// Nobody listens here: the commands ask.
struct Nobody;
impl Events for Nobody {
    fn event(&self, _: Event) {}
}

fn open_service(bin_dir: Option<PathBuf>, background: bool) -> Result<App> {
    if env::var_os("OPENCROSS_HOME").is_none_or(|h| h.is_empty()) {
        return Err(OcError::new(
            Code::Internal,
            "set OPENCROSS_HOME to a folder for this work",
        ));
    }
    let mut options = Options::standard(None)?;
    if let Some(folder) = bin_dir {
        options.originals = folder;
    }
    if let Some(folder) = env::var_os("OPENCROSS_FAKE_ENGINE") {
        options.engine = Box::new(GivenEngine(folder.into()));
    }
    if background {
        options.opener = Box::new(|launcher, arguments| {
            // Steam opens a game, and it has to stay behind as well.
            open_launcher(launcher, &[arguments, &["--behind".into()]].concat(), true)
        });
    }
    let app = App::with(options, Arc::new(Nobody))?;
    app.startup()?;
    app.finish_startup();
    Ok(app)
}

pub fn run(cli: Cli) -> Result<Value, Failure> {
    let interrupted = waiting::Interrupted::listen()?;
    let app = Arc::new(open_service(cli.bin_dir, cli.background)?);
    let app = &app;
    let id = |wanted: &str| find(app, wanted).map(|p| p.id);
    let ended =
        |job: String| finished(app, &[job], &waiting::Answers::default(), &interrupted).map(|jobs| json!(jobs[0]));

    let done = match cli.command {
        Command::Setup { engine_file } => {
            let file = engine_file.or_else(downloaded_engine).map(absolute).transpose()?;
            ended(app.set_up_engine(file.as_deref())?)?
        }
        Command::Inspect { file, with } => json!(app.inspect_with(&absolute(file)?, &all_absolute(with)?)?),
        Command::Install {
            files,
            bottle,
            show,
            choose,
            with,
            wait: _,
        } => {
            let with = all_absolute(with)?;
            let mut jobs = Vec::new();
            for file in files {
                jobs.push(app.install_with(&absolute(file)?, bottle.as_deref(), show, &with)?);
            }
            let answers = waiting::Answers {
                choose,
                ..waiting::Answers::default()
            };
            let done = finished(app, &jobs, &answers, &interrupted)?;
            if let [job] = &done[..] { json!(job) } else { json!(done) }
        }
        Command::AddSteam { file } => {
            let file = file.map(absolute).transpose()?;
            ended(app.add_steam(file.as_deref())?)?
        }
        Command::OpenSteam { install } => json!(app.open_steam(install)?),
        Command::List => json!(app.library()?),
        Command::Open { program, file, copy } => {
            let p = find(app, &program)?;
            let file = file.map(absolute).transpose()?;
            waiting::opened(app, &p, file.is_some(), &interrupted, || match &file {
                Some(file) => app.open_file(&p.id, file, copy),
                None => app.open_program(&p.id),
            })?;
            Value::Null
        }
        Command::Stop { program } => json!(app.stop(&id(&program)?)?),
        Command::Wait { program, until, limit } => {
            json!(waiting::session(
                app,
                &id(&program)?,
                until,
                Duration::from_secs(limit),
                &interrupted,
            )?)
        }
        Command::Add {
            program,
            files,
            sort,
            password,
        } => {
            let id = id(&program)?;
            let files = all_absolute(files)?;
            add(
                app,
                &id,
                &files,
                &waiting::Answers {
                    sort,
                    password,
                    choose: None,
                },
                &interrupted,
            )?
        }
        Command::Additions { program, remove } => {
            let id = id(&program)?;
            if !remove.is_empty() {
                app.remove_additions(&id, &remove)?;
            }
            json!(app.additions(&id)?)
        }
        Command::Problem { program } => {
            let program = id(&program)?;
            app.look_closely(&program)?;
            let programs = app.library()?.programs;
            let view = programs.into_iter().find(|p| p.id == program);
            json!(view.and_then(|p| p.problem.or(p.not_responding)))
        }
        Command::Needs { program } => json!(app.needs(&id(&program)?)?),
        Command::Main { program, set } => {
            let id = id(&program)?;
            let files = app.start_files(&id)?;
            if let Some(wanted) = set {
                let is_it = |f: &&oc_app::FoundProgram| f.name.eq_ignore_ascii_case(&wanted);
                let known = files.iter().find(is_it).map(|f| f.path.clone());
                app.set_start_file(&id, &known.unwrap_or(wanted))?;
            }
            json!({ "now": find(app, &id)?.main_file, "files": files })
        }
        Command::SetupFiles { program, run } => {
            let id = id(&program)?;
            let files = app.setup_files(&id)?;
            if run.is_empty() {
                json!(files)
            } else {
                let path = |name: &String| {
                    let is_it =
                        |f: &&oc_app::SetupFile| f.path.to_lowercase().ends_with(&format!("/{}", name.to_lowercase()));
                    files
                        .iter()
                        .find(is_it)
                        .map_or_else(|| name.clone(), |f| f.path.clone())
                };
                let paths: Vec<_> = run.iter().map(path).collect();
                ended(app.run_setup_files(&id, &paths)?)?
            }
        }
        Command::Acknowledge { program } => json!(app.acknowledge(&id(&program)?)?),
        Command::Duplicate { program } => json!(app.duplicate(&id(&program)?)?),
        Command::MoveEngine { program } => json!(app.move_to_newest_engine(&id(&program)?)?),
        Command::Undo { program } => json!(app.undo_install(&id(&program)?)?),
        Command::Remove { program } => json!(app.remove(&id(&program)?)?),
        Command::SaveCopy { program, folder } => json!(app.save_copy(&id(&program)?, &absolute(folder)?)?),
        Command::SavesCopy { folder } => json!(app.saves_copy(&absolute(folder)?)?),
        Command::BringSavesBack { program, folder } => {
            json!(app.bring_saves_back(&id(&program)?, &absolute(folder)?)?)
        }
        Command::BringEarlierSavesBack { program, id: copy } => {
            json!(app.bring_earlier_saves_back(&id(&program)?, &copy)?)
        }
        Command::BeforeRemove { program } => json!(app.before_remove(&id(&program)?)?),
        Command::Places { program } => json!(app.places(&id(&program)?)?),
        Command::Fix { program, apply, undo } => {
            let id = id(&program)?;
            match apply {
                None if undo => json!(app.undo_fixes(&id)?),
                None => json!(app.next_fix(&id)?),
                Some(fix) => match app.apply_fix(&id, &fix)? {
                    Some(job) => ended(job)?,
                    None => Value::Null,
                },
            }
        }
        Command::Set { program, changes } => json!(set(app, &find(app, &program)?, &changes)?),
        Command::Folder { program, change } => {
            let id = id(&program)?;
            match change {
                FolderChange::Add { folder, write } => json!(app.add_folder(&id, &absolute(folder)?, write)?),
                FolderChange::Remove { letter } => json!(app.remove_folder(&id, &letter)?),
            }
        }
        Command::Tool { program, tool } => {
            let tool = match tool {
                Tool::Settings => WindowsTool::Settings,
                Tool::Tasks => WindowsTool::TaskManager,
                Tool::Controllers => WindowsTool::Controllers,
                Tool::Registry => WindowsTool::Registry,
                Tool::Restart => WindowsTool::Restart,
            };
            json!(app.run_tool(&id(&program)?, tool)?)
        }
        Command::Run { program, command } => {
            // One word is a whole command line, several are its parts.
            let line = if let [line] = &command[..] {
                line.clone()
            } else {
                oc_app::join_arguments(&command)
            };
            json!(waiting::command(app, &id(&program)?, &line, &interrupted)?)
        }
        Command::Log { program } => {
            let path = app.log_path(&id(&program)?)?;
            let text = path.as_ref().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            let lines: Vec<_> = text.lines().collect();
            json!({ "path": path, "lines": lines[lines.len().saturating_sub(LOG_LINES)..] })
        }
        Command::Report { program } => json!(app.report(&id(&program)?)?),
        Command::CDrive { program } => json!(app.c_drive(&id(&program)?)?),
        Command::Storage => json!(app.storage()?),
        Command::SteamDir { folder } => json!(app.set_steam_dir(&absolute(folder)?)?),
        Command::DeleteDownloads => json!(app.delete_downloads()?),
        Command::RemoveEverything { show: true, .. } => json!(app.removal()?),
        Command::RemoveEverything { files, .. } => json!(app.remove_everything(files, None)?),
        Command::ExportEngine { folder } => json!(app.export_engine(&absolute(folder)?)?),
        Command::Doctor => json!(app.doctor()?),
    };
    Ok(done)
}

/// The jobs when all went well, else the first failure.
fn finished(
    app: &App,
    jobs: &[String],
    answers: &waiting::Answers,
    interrupted: &waiting::Interrupted,
) -> Result<Vec<oc_app::JobView>> {
    waiting::jobs(app, jobs, answers, interrupted)?
        .into_iter()
        .map(waiting::success)
        .collect()
}

/// As if they were dropped on the program. What only the person could say comes from `answers`.
fn add(
    app: &App,
    program: &str,
    files: &[String],
    answers: &waiting::Answers,
    interrupted: &waiting::Interrupted,
) -> Result<Value, Failure> {
    let ids = || -> Result<Vec<AdditionId>> { Ok(app.additions(program)?.iter().map(|a| a.id).collect()) };
    let before = ids()?;
    let job = match app.drop_on(program, files)? {
        DropResult::Working { job } => job,
        DropResult::Opened => return Ok(json!({ "sorted": "document" })),
        result @ (DropResult::NewProgram | DropResult::Unclear) => match answers.sort {
            Some(Sort::Files | Sort::Build) => app.add_to(program, files)?,
            Some(Sort::Program) => {
                let [file] = files else {
                    return Err(OcError::new(Code::NotAWindowsFile, "one program at a time").into());
                };
                app.install(file, None, false)?
            }
            None => return Ok(json!({ "sorted": result })),
        },
    };
    let done = finished(app, std::slice::from_ref(&job), answers, interrupted)?.remove(0);
    let added: Vec<_> = ids()?.into_iter().filter(|id| !before.contains(id)).collect();
    Ok(json!({ "sorted": done.work, "added": added, "programs": done.added, "message": done.message }))
}

fn find(app: &App, wanted: &str) -> Result<ProgramView> {
    let mut found = app.library()?.programs;
    found.retain(|p| p.id == wanted || p.name.eq_ignore_ascii_case(wanted));
    if found.len() > 1 {
        return Err(OcError::new(
            Code::NotFound,
            format!("{} programs are called {wanted:?}", found.len()),
        ));
    }
    found
        .pop()
        .ok_or_else(|| OcError::new(Code::NotFound, format!("there is no program {wanted:?}")))
}

fn set(app: &App, program: &ProgramView, changes: &[String]) -> Result<()> {
    let wrong = |what: &str| OcError::new(Code::BadData, format!("{what:?} is not a setting and its value"));
    let mut s = program.settings.clone();
    for change in changes {
        let (key, value) = change.split_once('=').ok_or_else(|| wrong(change))?;
        let on = || value.parse::<bool>().map_err(|_| wrong(change));
        match key {
            "name" => app.rename(&program.id, value)?,
            "shown" => app.set_shown(&program.id, on()?)?,
            "graphics" => s.graphics = value.into(),
            "maths" => s.maths = value.into(),
            "hide_direct3d12" => s.hide_direct3d12 = on()?,
            "apple_opengl" => s.apple_opengl = on()?,
            "old_program_mode" => s.old_program_mode = on()?,
            "performance_overlay" => s.performance_overlay = on()?,
            "arguments" => s.arguments = value.into(),
            "high_resolution" => s.high_resolution = on()?,
            "fast_sync" => s.fast_sync = on()?,
            "language" => s.language = value.into(),
            "env" => {
                let (name, new) = value.split_once('=').ok_or_else(|| wrong(change))?;
                s.environment
                    .retain(|e| e.split_once('=').is_none_or(|(n, _)| n != name));
                if !new.is_empty() {
                    s.environment.push(value.into());
                }
            }
            _ => return Err(wrong(key)),
        }
    }
    if s != program.settings {
        app.save_settings(&program.id, s)
    } else {
        Ok(())
    }
}

/// The downloads that `tools/bootstrap.sh` has put into the workspace this was built in.
fn downloaded_engine() -> Option<PathBuf> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.engine/downloads");
    folder.is_dir().then_some(folder)
}

fn all_absolute(paths: Vec<PathBuf>) -> Result<Vec<String>> {
    paths.into_iter().map(absolute).collect()
}

/// The full path, as the text the service takes.
fn absolute(path: PathBuf) -> Result<String> {
    let failed = |why: String| OcError::new(Code::NotFound, format!("{}: {why}", path.display()));
    let full = std::path::absolute(&path).map_err(|e| failed(e.to_string()))?;
    full.into_os_string()
        .into_string()
        .map_err(|_| failed("not valid text".into()))
}
