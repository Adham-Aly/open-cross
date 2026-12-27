//! For `ocx`: what is really there, read from the disk at the moment of the call.

use crate::{App, UiMessage, disk::toml_files, failure::Logged, steam::steam_app, views::path_text};
use oc_bottles::files;
use oc_model::*;
use oc_recover::Evidence;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Health {
    pub support: String,
    pub files: String,
    pub launchers: String,
    pub steam: String,
    pub engine: String,
    /// Null when the engine passed its check.
    pub engine_problem: Option<UiMessage>,
    pub open_sessions: Vec<SessionFile>,
    /// Of every tree, also of trees that no program can use.
    pub processes: Vec<ProcessView>,
    /// Jobs that an earlier run could not finish.
    pub unfinished_jobs: Vec<JobFile>,
}
#[derive(Debug, Serialize)]
pub struct ProcessView {
    pub bottle: String,
    pub tree: u32,
    pub pid: i32,
    pub image: String,
}

#[derive(Debug, Serialize)]
pub struct NeedView {
    pub file: String,
    pub asked_by: String,
    /// The program starts without it.
    pub delayed: bool,
    /// Of Microsoft's, that brings it.
    pub component: Option<String>,
}

impl App {
    /// Notices at once what the watcher would notice within a second.
    pub fn refresh(&self) {
        self.core.look();
        self.core.follow_attempts();
    }

    pub fn additions(&self, program: &str) -> Result<Vec<Addition>> {
        self.core.with(program, |b, p| {
            let is_its = |a: &&Addition| a.gone_in.is_none() && a.program.is_none_or(|of| of == p.id);
            Ok(b.additions.iter().filter(is_its).cloned().collect())
        })
    }

    /// Finds out now what is otherwise found out in the background: what else lies in the program's folder, for example.
    pub fn look_closely(&self, program: &str) -> Result<()> {
        let bottle = self.core.with(program, |b, _| Ok(b.id))?;
        self.core.measure(bottle)
    }

    /// Libraries that the program asks for and nobody has.
    pub fn needs(&self, program: &str) -> Result<Vec<NeedView>> {
        self.core.with(program, |b, p| {
            let missing = Evidence::of(&self.core.layout(), b, p).missing;
            let view = |m: oc_inspect::Missing| NeedView {
                asked_by: m
                    .asked_by
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                delayed: !m.at_start,
                component: oc_help::component_for(&m.dll, p.arch).map(str::to_owned),
                file: m.dll,
            };
            Ok(missing.into_iter().map(view).collect())
        })
    }

    /// The sessions of a program, the newest first. A Steam game may run in a session of Steam, so for one they are all.
    pub fn sessions(&self, program: &str) -> Result<Vec<SessionFile>> {
        self.core.with(program, |b, p| {
            let mut sessions = self.core.store.sessions(b.id)?;
            sessions.retain(|s| steam_app(p).is_some() || s.program == Some(p.id));
            Ok(sessions)
        })
    }

    pub fn doctor(&self) -> Result<Health> {
        let core = &self.core;
        let p = core.place();
        let l = &p.layout;
        let (mut open_sessions, mut processes) = (Vec::new(), Vec::new());
        for id in core.store.ids()? {
            let sessions = core.store.sessions(id)?.into_iter();
            open_sessions.extend(sessions.filter(|s| s.ended.is_none()));
            for tree in core.store.trees(id)? {
                for process in p
                    .engine
                    .session(&l.tree(id, tree))?
                    .into_iter()
                    .flat_map(|s| s.processes)
                {
                    processes.push(ProcessView {
                        bottle: id.to_string(),
                        tree,
                        pid: process.pid,
                        image: process.image,
                    });
                }
            }
        }
        let jobs = toml_files(&l.jobs());
        Ok(Health {
            support: path_text(&l.support),
            files: path_text(&l.files),
            launchers: path_text(&l.launchers),
            steam: path_text(&l.steam),
            engine: p.engine.id().0.clone(),
            engine_problem: p.engine.check().err().map(|e| UiMessage::from(&e)),
            open_sessions,
            processes,
            unfinished_jobs: jobs.filter_map(|j| files::read(&j).logged("read a job")).collect(),
        })
    }
}
