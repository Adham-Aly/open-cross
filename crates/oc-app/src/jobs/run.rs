//! What each kind of job does, from its turn to its end.

use super::{
    Order,
    add::Dropped,
    sink::{Fetching, Report},
};
use crate::{
    Core, amount,
    background::Task,
    disk::{micros_now, save_picture},
    engines,
    failure::{Logged, named, refused},
    look,
    offer::{self, is_steam_setup},
    storage::engine_download,
    views::{JobPhase, UiJobKind, UiMessage, path_text},
};
use oc_help::Fix;
use oc_install::{Failed, Installed, Request, What};
use oc_model::*;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::Arc,
};

impl Core {
    pub(super) fn run_job(self: Arc<Self>, id: JobId, cancel: CancelToken, pictures: JobId) {
        let report = Report {
            core: &self,
            id,
            cancel,
            pictures,
        };
        // A fault must not leave a job that never ends.
        let done = catch_unwind(AssertUnwindSafe(|| {
            let (order, stop_first) = self.jobs.wait_for_turn(id)?;
            self.bell.job(id);
            self.carry_out(&report, order, stop_first)
        }))
        .unwrap_or_else(|_| Err(OcError::new(Code::Internal, "a job failed in an unexpected way")));
        self.end_job(&report, done);
    }

    fn carry_out(&self, report: &Report<'_>, order: Order, stop_first: bool) -> Result<Option<Installed>> {
        if !matches!(order, Order::Setup { .. }) {
            self.require_engine()?;
        }
        if let Some(bottle) = order.bottle() {
            self.require_fitting(&self.store.load(bottle)?)?;
        }
        let waiting = match &order {
            Order::Install {
                bottle: Some(bottle),
                program: Some(program),
                ..
            }
            | Order::Add { bottle, program, .. }
            | Order::Components { bottle, program, .. } => {
                self.lacks_something(*bottle, *program).then_some((*bottle, *program))
            }
            _ => None,
        };
        let done = self.follow(report, order, stop_first)?;
        // What turned out to be another program has a bottle of its own.
        let helps = |d: &Installed, bottle| d.bottle == bottle && d.launch.is_none();
        if let Some((bottle, program)) = waiting
            && done.as_ref().is_some_and(|d| helps(d, bottle))
        {
            self.open_afterwards(program);
        }
        Ok(done)
    }

    fn follow(&self, report: &Report<'_>, order: Order, stop_first: bool) -> Result<Option<Installed>> {
        let (what, bottle, visible) = match order {
            Order::Setup { local } => {
                let l = &self.layout();
                if let Some(outside) = &self.outside {
                    outside.note_shader_caches(l);
                }
                self.source
                    .set_up(l, &*self.fetcher, local.as_deref(), report, &report.cancel)?;
                self.set_engine_fault(None);
                self.use_newest_engine();
                // Whoever hears that the job is done must find the engine.
                self.look();
                return Ok(None);
            }
            Order::Install {
                path,
                bottle,
                visible,
                program,
                with,
            } => {
                let path = self.meant(&path)?;
                if let Some(bottle) = bottle
                    && !look::components(&path)?.is_empty()
                {
                    let program = program.map_or_else(|| self.main_of(bottle), Ok)?;
                    let what = What::Components {
                        file: path,
                        program,
                        by: AddedBy::Person,
                    };
                    return self.install(report, what, Some(bottle), false, stop_first).map(Some);
                }
                let mut found = oc_inspect::inspect(&path)?;
                found.icon_png = offer::icon(&found);
                self.show_file(report, &found, visible);
                let parts = match with.is_empty() {
                    true => Vec::new(),
                    false => self.complete(&path, &with)?.parts,
                };
                let file = Box::new(found);
                let what = if bottle.is_none() && is_steam_setup(&file) {
                    What::Steam { local: Some(path) }
                } else if parts.is_empty() {
                    What::File(file)
                } else {
                    What::Program { file, parts }
                };
                (what, bottle, visible)
            }
            Order::Steam { local } => (What::Steam { local }, None, false),
            Order::Component {
                bottle,
                program,
                component,
                local,
                opening,
            } => {
                if let Some(file) = local {
                    self.take_component(&component, &file)?;
                }
                let what = What::Runtime {
                    id: component.clone(),
                    by: match opening {
                        Some(_) => AddedBy::Automatic,
                        None => AddedBy::Person,
                    },
                };
                let done = self.install(report, what, Some(bottle), false, stop_first);
                // Not the name of a file of Microsoft's, which nobody has heard of.
                let done = done.map_err(|e| match oc_help::runtime(&component) {
                    Some(known) if e.params.contains_key("name") => e.with("name", known.name),
                    _ => e,
                })?;
                if let Some(opening) = opening {
                    self.open_repaired(bottle, program, opening)
                        .logged("open a program that has got its component");
                    return Ok(Some(done));
                }
                let fix = Fix {
                    id: FixId::AddRuntime,
                    runtime: Some(component),
                };
                // The component is there whatever happens now, and a missing note does not offer it again.
                self.note_fix(bottle, program, &fix)
                    .logged("note that a component was added");
                return Ok(Some(done));
            }
            Order::Add {
                bottle,
                program,
                files,
                sure,
                wanted,
            } => {
                let drop = Dropped {
                    bottle,
                    program,
                    files,
                    sure,
                    wanted,
                };
                return self.add_dropped(report, drop, stop_first).map(Some);
            }
            Order::SetUp { bottle, program, files } => {
                let what = What::SetUp { files, program };
                let done = self.install(report, what, Some(bottle), false, stop_first)?;
                self.open_afterwards(program);
                return Ok(Some(done));
            }
            Order::Components { bottle, program, file } => {
                let what = What::Components {
                    file,
                    program,
                    by: AddedBy::Person,
                };
                (what, Some(bottle), false)
            }
        };
        self.install(report, what, bottle, visible, stop_first).map(Some)
    }

    fn require_engine(&self) -> Result<()> {
        let l = self.layout();
        if engines::is_ready(&self.place()) {
            return Ok(());
        }
        let error = OcError::new(Code::EngineMissing, "the engine is not set up");
        Err(match engine_download(&l) {
            0 => error,
            size => error.with("size", amount::size(size)),
        })
    }

    pub(super) fn show_file(&self, report: &Report<'_>, file: &Inspection, visible: bool) {
        let picture = self.layout().work(report.pictures).join("icon.png");
        let saved = file
            .icon_png
            .as_deref()
            .and_then(|png| save_picture(&picture, png).logged("save an icon"));
        report.change(|j| {
            j.view.title.clone_from(&file.title);
            j.view.icon_path = saved.map(|()| path_text(&picture));
            let installer = matches!(file.kind, FileKind::Installer { .. });
            j.view.installer_visible = installer && (visible || !offer::can_be_silent(&file.kind));
        });
    }

    pub(super) fn install(
        &self,
        report: &Report<'_>,
        what: What,
        bottle: Option<BottleId>,
        visible: bool,
        stop_first: bool,
    ) -> Result<Installed> {
        if matches!(what, What::Steam { .. }) {
            if !self.jobs.may_add_steam(report.id) {
                return Err(refused("Steam is being added already."));
            }
            self.require_no_steam()?;
        }
        if let Some(bottle) = bottle {
            if stop_first {
                self.stop(&self.store.load(bottle)?)?;
            }
            self.wait_for_quiet(bottle);
            self.bring_forward(bottle)?;
        }
        let p = self.place();
        let fetcher = Fetching {
            inner: &*self.fetcher,
            report,
        };
        let request = Request {
            job: report.id,
            what,
            bottle,
            visible,
        };
        let done = oc_install::install(&self.services(&p, &fetcher), &request, report, &report.cancel);
        // Also after a failure: the bottle may have been stopped, or a new one is gone.
        self.look();
        self.look_for_launchers();
        let done = done?;
        self.look_for_games();
        self.background.add(Task::Measure(done.bottle));
        if let Some(program) = done.launch {
            self.open_afterwards(program);
        }
        Ok(done)
    }

    /// Did no installer run?
    fn was_copied(&self, done: &Installed) -> bool {
        let receipt = |p: &ProgramId| self.store.receipt(done.bottle, *p).logged("read a receipt").flatten();
        done.programs
            .first()
            .and_then(receipt)
            .is_some_and(|r| r.exit_code.is_none())
    }

    /// The person waits for the program, not for the job.
    pub(super) fn open_afterwards(&self, program: ProgramId) {
        let open = || {
            let (b, at) = self.store.find(program)?;
            self.open(&b, &b.programs[at], micros_now(), &[])
        };
        open().logged("open a program after a job for it");
    }

    /// Takes a file the person has downloaded, if it is one that the component needs.
    fn take_component(&self, component: &str, file: &Path) -> Result<()> {
        let steps = oc_help::runtime(component).map(|r| r.steps).unwrap_or_default();
        let mut failure = OcError::new(Code::NotFound, format!("there is no component {component:?}"));
        for step in steps {
            match self.fetcher.import(&step.file, file) {
                Ok(_) => return Ok(()),
                Err(e) => failure = e,
            }
        }
        Err(failure)
    }

    fn end_job(&self, report: &Report<'_>, done: Result<Option<Installed>>) {
        let log = self.job_log(report.id);
        if let Err(e) = &done {
            self.give_up_repair(report.id, e);
            match e.changed_nothing() {
                true => tracing::info!("job {}: {e}", report.id),
                false => tracing::warn!("job {}: {e}", report.id),
            }
        }
        let is_done = done.as_ref().map_or_else(OcError::changed_nothing, |_| true);
        let copied = done
            .as_ref()
            .is_ok_and(|d| d.as_ref().is_some_and(|d| self.was_copied(d)));
        self.jobs.end(report.id, |j| {
            // The person has picked these files because it did not start.
            let is_for_program = matches!(j.order, Order::SetUp { .. });
            let v = &mut j.view;
            (v.can_cancel, v.cancelling, v.fraction, v.quiet_minutes) = (false, false, None, 0);
            v.detail.clear();
            match done {
                Ok(installed) => {
                    (v.phase, v.copied) = (JobPhase::Done, copied);
                    // The tile of the program takes over.
                    v.icon_path = None;
                    if let Some(installed) = installed {
                        v.added = installed.programs.iter().map(ToString::to_string).collect();
                        v.message = match installed.note {
                            Some(code) => Some(UiMessage::note(code, &v.title, log.as_deref())),
                            None => told_failures(&installed.failed)
                                .map(|e| UiMessage::of(&named(e, &v.title), log.as_deref())),
                        };
                    }
                }
                Err(e) => {
                    v.phase = match e.code {
                        Code::Cancelled => JobPhase::Cancelled,
                        _ if is_done => JobPhase::Done,
                        _ => JobPhase::Failed,
                    };
                    if is_done {
                        // The pictures of the job go.
                        v.icon_path = None;
                    }
                    let e = match is_for_program {
                        true => e.with("program", &v.title),
                        false => e,
                    };
                    let mut message = UiMessage::of(&named(e, &v.title), log.as_deref());
                    // Without the engine nothing works, and what was dropped on a program was meant to help it: nobody may be
                    // left alone with that, whatever the reason was.
                    let matters = matches!(v.kind, UiJobKind::Setup | UiJobKind::Addition);
                    if matters && v.phase == JobPhase::Failed && !message.actions.contains(&Action::CopyReport) {
                        message.actions.push(Action::CopyReport);
                    }
                    v.message = Some(message);
                }
            }
        });
        self.bell.job(report.id);
        if is_done {
            self.remove_pictures(report.pictures);
        }
        self.clear_jobs();
        // A new bottle is shown from now on.
        self.announce();
        // The next one may have its turn now, also when this one was the last thing it waited for.
        self.bell.library();
    }
}

/// Some of several set-up files did not work. When none did, the job itself has failed.
fn told_failures(failed: &[Failed]) -> Option<OcError> {
    if failed.is_empty() {
        return None;
    }
    // The message puts quotation marks around the whole.
    let names: Vec<&str> = failed.iter().map(|f| f.name.as_str()).collect();
    let files = names.join("”, “");
    Some(OcError::new(Code::SetupIncomplete, format!("{failed:?}")).with("file", files))
}
