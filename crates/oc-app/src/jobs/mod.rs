//! Work that takes a while: it returns an ID at once, waits for its turn, reports through events and can be cancelled.

mod add;
mod run;
mod sink;

use crate::{
    App, Core,
    app::{id, spawn},
    changes::being_removed,
    engines,
    failure::{Logged, refused},
    sync::Watched,
    views::*,
};
use oc_archive::Password;
use oc_model::*;
use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Instant};

/// Installs at the same time. More would only wait for the disk.
const AT_ONCE: usize = 2;
/// Ended jobs that are kept although nobody dismissed them.
const KEPT: usize = 20;

/// What to do. Kept, so that it can be tried again.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Order {
    Setup {
        local: Option<PathBuf>,
    },
    Install {
        path: PathBuf,
        bottle: Option<BottleId>,
        visible: bool,
        /// It was dropped on this program of the bottle.
        program: Option<ProgramId>,
        /// Picked for a program that lacks files.
        with: Vec<PathBuf>,
    },
    Steam {
        local: Option<PathBuf>,
    },
    Component {
        bottle: BottleId,
        program: ProgramId,
        component: String,
        local: Option<PathBuf>,
        /// The program did not start without it, and this is when it was asked for: it is opened again afterwards. 0: whatever
        /// has become of that.
        opening: Option<u64>,
    },
    /// Whatever these are to the program.
    Add {
        bottle: BottleId,
        program: ProgramId,
        files: Vec<PathBuf>,
        /// The person has said that they belong to it.
        sure: bool,
        /// Files without which it did not start. It is opened when one of them has come.
        wanted: Vec<String>,
    },
    /// Files that came with the program, picked by the person. Afterwards it is opened.
    SetUp {
        bottle: BottleId,
        program: ProgramId,
        files: Vec<PathBuf>,
    },
    /// Microsoft's installers of what programs need.
    Components {
        bottle: BottleId,
        program: ProgramId,
        file: PathBuf,
    },
}
impl Order {
    fn bottle(&self) -> Option<BottleId> {
        match self {
            Self::Install { bottle, .. } => *bottle,
            Self::Component { bottle, .. }
            | Self::Add { bottle, .. }
            | Self::SetUp { bottle, .. }
            | Self::Components { bottle, .. } => Some(*bottle),
            Self::Setup { .. } | Self::Steam { .. } => None,
        }
    }
    /// Would both do the same? A file may well be installed twice.
    fn repeats(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Setup { .. }, Self::Setup { .. }) | (Self::Steam { .. }, Self::Steam { .. }) => true,
            (
                Self::Component { bottle, component, .. },
                Self::Component {
                    bottle: b,
                    component: c,
                    ..
                },
            ) => (bottle, component) == (b, c),
            _ => false,
        }
    }
}

/// How a job begins again, beyond its order.
#[derive(Default)]
pub(crate) struct Again {
    /// Not before this one has ended.
    pub after: Option<JobId>,
    pub stop_first: bool,
}

/// What the person has said to a question of the job.
enum Answer {
    Programs(Vec<PathBuf>),
    /// Or a program of its own.
    BelongsToProgram(bool),
    Password(Password),
}
/// Of an answer that came too late.
const CLOSED: &str = "This question is no longer open.";

/// The oldest first.
#[derive(Default)]
pub(crate) struct Jobs(Watched<Vec<Job>>);

/// What jobs work on at one moment.
pub(crate) struct Work {
    /// New bottles that nobody should see yet.
    pub unfinished: HashSet<BottleId>,
    /// Programs that get what they could not start without.
    pub repaired: HashSet<ProgramId>,
}

struct Job {
    id: JobId,
    order: Order,
    again: Again,
    view: JobView,
    cancel: CancelToken,
    /// What the job may choose from.
    asked: Vec<PathBuf>,
    answer: Option<Answer>,
    dismissed: bool,
    /// The new bottle it works on, once there is one. Nobody hears of that before the job is done.
    makes: Option<BottleId>,
    /// It has found out that it adds Steam, which only one job may do.
    adds_steam: bool,
    /// Holds its pictures. Not the folder of the install itself, which is emptied at the end.
    pictures: JobId,
}

impl App {
    /// Downloads the engine and prepares it. `local_archive`: the engine's file, or a folder from `export_engine`.
    pub fn set_up_engine(&self, local_archive: Option<&str>) -> Result<String> {
        self.start(Order::Setup {
            local: local_archive.map(Into::into),
        })
    }

    /// Installs or takes over whatever `path` is: an installer, a program, a disc image, an archive or a folder.
    pub fn install(&self, path: &str, bottle: Option<&str>, show_installer: bool) -> Result<String> {
        self.install_with(path, bottle, show_installer, &[])
    }

    /// The same for a program that lacks files, with those that the person has picked, as for `inspect_with`. What it lacks is
    /// copied beside it.
    pub fn install_with(&self, path: &str, bottle: Option<&str>, show: bool, with: &[String]) -> Result<String> {
        self.start(Order::Install {
            path: path.into(),
            bottle: bottle.map(id).transpose()?,
            visible: show,
            program: None,
            with: with.iter().map(PathBuf::from).collect(),
        })
    }

    /// Returns the job's ID, as text for the interface.
    pub(crate) fn start(&self, order: Order) -> Result<String> {
        self.core.start_job(order, Again::default()).map(|job| job.to_string())
    }

    /// Answers a job that has `choices`.
    pub fn choose_programs(&self, job: &str, paths: &[String]) -> Result<()> {
        self.core.jobs.change(id(job)?, |j| {
            let chosen: Vec<_> = paths.iter().map(PathBuf::from).collect();
            if j.asked.is_empty() || chosen.is_empty() || !chosen.iter().all(|c| j.asked.contains(c)) {
                return Err(refused("This choice is no longer open."));
            }
            j.answer = Some(Answer::Programs(chosen));
            Ok(())
        })?
    }

    /// Answers `Unclear` and `NewProgram`. With `false` the same job goes on as the installation of a new program.
    pub fn answer_drop(&self, job: &str, add_to_program: bool) -> Result<()> {
        let id = id(job)?;
        self.core.jobs.change(id, |j| match j.view.question {
            Some(JobQuestion::Unclear { .. } | JobQuestion::NewProgram { .. }) if j.answer.is_none() => {
                j.answer = Some(Answer::BelongsToProgram(add_to_program));
                Ok(())
            }
            _ => Err(refused(CLOSED)),
        })?
    }

    /// It is used for this one archive and kept nowhere.
    pub fn answer_password(&self, job: &str, password: Password) -> Result<()> {
        let id = id(job)?;
        self.core.jobs.change(id, |j| match j.view.question {
            Some(JobQuestion::Password { .. }) if j.answer.is_none() => {
                j.answer = Some(Answer::Password(password));
                Ok(())
            }
            _ => Err(refused(CLOSED)),
        })?
    }

    /// Everything is put back; the job ends when that is done. Does nothing when it is too late.
    pub fn cancel(&self, job: &str) -> Result<()> {
        let job = id(job)?;
        self.core.jobs.change(job, Job::cancel)?;
        self.core.bell.job(job);
        Ok(())
    }

    /// Begins a job again and returns the new one. One that still runs is cancelled first.
    pub fn retry(&self, job: &str, with: RetryWith) -> Result<String> {
        let core = &self.core;
        let old: JobId = id(job)?;
        if let Some(next) = successor(&core.jobs.0.lock(), old) {
            return Ok(next.to_string());
        }
        let mut order = core.jobs.change(old, |j| j.order.clone())?;
        match (&with, &mut order) {
            (RetryWith::ShowInstaller, Order::Install { visible, .. }) => *visible = true,
            (
                RetryWith::LocalFile { path },
                Order::Setup { local } | Order::Steam { local } | Order::Component { local, .. },
            ) => *local = Some(path.into()),
            (RetryWith::LocalFile { path: new }, Order::Install { path, .. }) => *path = new.into(),
            _ => {}
        }
        if let Order::Component {
            opening: Some(opening), ..
        } = &mut order
        {
            // Whatever was tried is over. This is a new wish of the person.
            *opening = 0;
        }
        let again = Again {
            after: Some(old),
            stop_first: with == RetryWith::StopFirst,
        };
        core.start_job(order, again).map(|j| j.to_string())
    }

    /// Takes a job out of the list. One that still runs is cancelled and goes when it has put everything back.
    pub fn dismiss_job(&self, job: &str) -> Result<()> {
        self.core.jobs.change(id(job)?, Job::dismiss)?;
        self.core.clear_jobs();
        Ok(())
    }
}

impl Job {
    fn new(order: Order, again: Again, title: String) -> Self {
        let id = JobId::new();
        let (kind, program) = match &order {
            Order::Setup { .. } => (UiJobKind::Setup, None),
            Order::Steam { .. } | Order::Install { program: None, .. } => (UiJobKind::Install, None),
            Order::Component { program, .. } => (UiJobKind::Component, Some(program)),
            Order::Install {
                program: Some(program), ..
            }
            | Order::Add { program, .. }
            | Order::SetUp { program, .. }
            | Order::Components { program, .. } => (UiJobKind::Addition, Some(program)),
        };
        let work = match &order {
            Order::Add { .. } => JobWork::Adding,
            _ => JobWork::Installing,
        };
        Self {
            id,
            view: JobView {
                id: id.to_string(),
                kind,
                program: program.map(ToString::to_string),
                title,
                icon_path: None,
                phase: JobPhase::Waiting,
                fraction: None,
                detail: String::new(),
                can_cancel: true,
                cancelling: false,
                installer_visible: false,
                quiet_minutes: 0,
                added: Vec::new(),
                message: None,
                choices: Vec::new(),
                work,
                copied: false,
                question: None,
            },
            order,
            again,
            cancel: CancelToken::default(),
            asked: Vec::new(),
            answer: None,
            dismissed: false,
            makes: None,
            adds_steam: false,
            pictures: JobId::new(),
        }
    }
    fn repairs(&self) -> Option<(BottleId, ProgramId)> {
        match self.order {
            Order::Component {
                bottle,
                program,
                opening: Some(_),
                ..
            } => Some((bottle, program)),
            _ => None,
        }
    }
    fn is_active(&self) -> bool {
        !self.view.phase.has_ended()
    }
    fn goes_on(&self) -> bool {
        self.is_active() && !self.view.cancelling
    }
    fn is_about(&self, bottle: BottleId) -> bool {
        self.is_active() && (self.order.bottle() == Some(bottle) || self.makes == Some(bottle))
    }
    fn cancel(&mut self) {
        if self.is_active() && self.view.can_cancel {
            self.cancel.cancel();
            (self.view.can_cancel, self.view.cancelling) = (false, true);
            self.view.detail = "Canceling".into();
        }
    }
    fn dismiss(&mut self) {
        self.cancel();
        self.dismissed = true;
    }
}

/// The job with this ID. One that was dismissed goes when it has ended.
fn job(list: &mut [Job], id: JobId) -> Result<&mut Job> {
    let job = list.iter_mut().find(|j| j.id == id);
    job.ok_or_else(|| OcError::new(Code::NotFound, format!("there is no job {id}")).with("name", "This installation"))
}

/// The new try that has taken the place of a job.
fn successor(list: &[Job], of: JobId) -> Option<JobId> {
    let next = list.iter().find(|j| j.goes_on() && j.again.after == Some(of));
    next.map(|j| j.id)
}

impl Jobs {
    /// Changes one job.
    fn change<T>(&self, id: JobId, change: impl FnOnce(&mut Job) -> T) -> Result<T> {
        self.0.change(|list| job(list, id).map(change))
    }

    /// The last change of a job. In the same moment, a new try that waited for it to be cancelled is given up when it was
    /// done after all: everything would be installed twice.
    fn end(&self, id: JobId, change: impl FnOnce(&mut Job)) {
        self.0.change(|list| {
            let Ok(ended) = job(list, id) else { return };
            change(ended);
            if ended.view.phase != JobPhase::Done {
                return;
            }
            let mut overtaken = false;
            for next in list.iter_mut().filter(|j| j.again.after == Some(id) && j.is_active()) {
                next.dismiss();
                overtaken = true;
            }
            if overtaken && let Ok(ended) = job(list, id) {
                ended.dismissed = false;
            }
        });
    }

    /// What to show, and what the jobs work on, both of the same moment.
    pub fn views(&self) -> (Vec<JobView>, Work) {
        let list = self.0.lock();
        let shown = list.iter().filter(|j| !j.dismissed).map(|j| j.view.clone());
        let unfinished = list.iter().filter(|j| j.is_active()).filter_map(|j| j.makes);
        let repaired = list.iter().filter(|j| j.goes_on()).filter_map(Job::repairs);
        let work = Work {
            unfinished: unfinished.collect(),
            repaired: repaired.map(|(_, program)| program).collect(),
        };
        (shown.collect(), work)
    }
    pub fn view(&self, id: JobId) -> Option<JobView> {
        let list = self.0.lock();
        let shown = list.iter().find(|j| j.id == id && !j.dismissed);
        shown.map(|j| j.view.clone())
    }
    /// The job this text names.
    pub fn find(&self, text: &str) -> Option<JobId> {
        let id = text.parse().ok()?;
        self.any(|j| j.id == id).then_some(id)
    }

    fn any(&self, is: impl Fn(&Job) -> bool) -> bool {
        self.0.lock().iter().any(is)
    }
    pub fn any_runs(&self) -> bool {
        self.any(Job::is_active)
    }
    /// Is there a job for this bottle, at work or waiting?
    pub fn has_bottle(&self, bottle: BottleId) -> bool {
        self.any(|j| j.is_about(bottle))
    }
    /// Is a job at work in this bottle?
    pub fn works_on(&self, bottle: BottleId) -> bool {
        self.any(|j| works(j) && j.is_about(bottle))
    }
    /// Does a job add what this program could not start without?
    pub fn repairs(&self, program: ProgramId) -> bool {
        self.any(|j| j.is_active() && j.repairs().is_some_and(|(_, p)| p == program))
    }
    /// What this job repairs.
    pub fn repair(&self, id: JobId) -> Option<(BottleId, ProgramId)> {
        self.0.lock().iter().find(|j| j.id == id)?.repairs()
    }
    pub fn cancel_repairs(&self, bottle: BottleId) {
        self.0.change(|list| {
            let ours = |j: &&mut Job| j.repairs().is_some_and(|(b, _)| b == bottle);
            list.iter_mut().filter(ours).for_each(Job::cancel);
        });
    }
    /// Ended ones about a bottle that is gone say nothing to anybody. `clear_jobs` removes them.
    pub fn forget(&self, bottle: BottleId) {
        let is_about = |j: &Job| j.order.bottle() == Some(bottle) || j.makes == Some(bottle);
        self.0.change(|list| {
            for job in list.iter_mut().filter(|j| !j.is_active() && is_about(j)) {
                job.dismiss();
            }
        });
    }
    pub fn adds_steam(&self) -> bool {
        self.any(|j| j.is_active() && (j.adds_steam || matches!(j.order, Order::Steam { .. })))
    }
    /// False when another job adds Steam already.
    fn may_add_steam(&self, id: JobId) -> bool {
        let mut list = self.0.lock();
        let taken = list.iter().any(|j| j.id != id && j.is_active() && j.adds_steam);
        if let Ok(job) = job(&mut list, id) {
            job.adds_steam = !taken;
        }
        !taken
    }

    /// Waits until the job may work, and says how it was asked to begin. Fails when it is cancelled before.
    fn wait_for_turn(&self, id: JobId) -> Result<(Order, bool)> {
        let mut list = self.0.wait_while(|list| {
            let at = list.iter().position(|j| j.id == id);
            at.is_some_and(|at| list[at].cancel.check().is_ok() && !has_turn(list, at))
        });
        let job = job(&mut list, id)?;
        job.cancel.check()?;
        job.view.phase = JobPhase::Preparing;
        Ok((job.order.clone(), job.again.stop_first))
    }
}

/// In the order they came, but nobody waits for a job that itself has to wait for something else.
fn has_turn(list: &[Job], at: usize) -> bool {
    if !is_ready(list, at) {
        return false;
    }
    let working = list.iter().filter(|j| works(j)).count();
    if sets_up(&list[at]) {
        return working == 0;
    }
    let before = (0..at).filter(|i| waits(&list[*i]) && is_ready(list, *i)).count();
    working + before < AT_ONCE
}

/// Whether nothing but other work on this Mac keeps the job from beginning.
fn is_ready(list: &[Job], at: usize) -> bool {
    let job = &list[at];
    let after = |j: &Job| Some(j.id) == job.again.after && j.is_active();
    if list.iter().any(after) {
        return false;
    }
    if sets_up(job) {
        return true;
    }
    // Nothing can be installed until the engine is there.
    if list.iter().any(|j| sets_up(j) && j.is_active()) {
        return false;
    }
    let Some(bottle) = job.order.bottle() else { return true };
    let same = |j: &Job| j.is_active() && j.order.bottle() == Some(bottle);
    !list[..at].iter().any(same) && !list[at + 1..].iter().any(|j| same(j) && works(j))
}

fn sets_up(j: &Job) -> bool {
    matches!(j.order, Order::Setup { .. })
}
fn waits(j: &Job) -> bool {
    j.view.phase == JobPhase::Waiting && j.cancel.check().is_ok()
}
fn works(j: &Job) -> bool {
    j.is_active() && j.view.phase != JobPhase::Waiting
}

impl Core {
    /// Two clicks are one job: then this returns the one that is there already.
    pub fn start_job(self: &Arc<Self>, order: Order, mut again: Again) -> Result<JobId> {
        let title = self.first_title(&order);
        let updates = matches!(order, Order::Setup { .. }) && engines::has_earlier(&self.place());
        let id = {
            let mut list = self.jobs.0.lock();
            // Under the lock, so that `end_jobs` finds every job that began before.
            if self.is_closing() {
                return Err(OcError::new(Code::Cancelled, "the app ends"));
            }
            // And a removal every job that began before that.
            if self.changes.are_closed() {
                return Err(being_removed());
            }
            if let Some(old) = again.after {
                if let Some(next) = successor(&list, old) {
                    return Ok(next);
                }
            } else if let Some(same) = list.iter().rev().find(|j| j.is_active() && j.order.repeats(&order)) {
                if same.goes_on() {
                    return Ok(same.id);
                }
                // It still puts everything back.
                again.after = Some(same.id);
            }
            if let Some(old) = list.iter_mut().find(|j| Some(j.id) == again.after) {
                // In the time it took to ask for a new try.
                if old.view.phase == JobPhase::Done {
                    return Err(refused("This is finished already."));
                }
                old.dismiss();
            }
            // What an earlier try said about the engine is no longer true.
            let outdated = |j: &&mut Job| sets_up(j) && !j.is_active() && j.view.phase != JobPhase::Done;
            for old in list
                .iter_mut()
                .filter(|j| outdated(j) && matches!(order, Order::Setup { .. }))
            {
                old.dismissed = true;
            }
            let over = |j: &&mut Job| !j.is_active() && j.view.phase != JobPhase::Failed;
            for old in list.iter_mut().rev().filter(over).skip(KEPT) {
                old.dismissed = true;
            }
            let mut job = Job::new(order, again, title);
            if updates {
                job.view.work = JobWork::Updating;
            }
            let id = job.id;
            let (core, cancel, pictures) = (self.clone(), job.cancel.clone(), job.pictures);
            // It waits for this lock first.
            spawn("job", move || core.run_job(id, cancel, pictures))?;
            list.push(job);
            id
        };
        self.bell.job(id);
        self.clear_jobs();
        Ok(id)
    }

    /// Removes dismissed jobs that have ended, with their pictures.
    pub fn clear_jobs(&self) {
        let gone: Vec<_> = {
            let mut list = self.jobs.0.lock();
            list.extract_if(.., |j| j.dismissed && !j.is_active()).collect()
        };
        for job in &gone {
            self.remove_pictures(job.pictures);
        }
        if !gone.is_empty() {
            self.bell.library();
        }
    }

    fn remove_pictures(&self, id: JobId) {
        oc_bottles::safe_fs::remove_tree(&self.layout().work(id)).logged("remove a job's pictures");
    }

    /// Shows what the start of the app has put back, so that it can be tried again.
    pub fn show_undone(&self, undone: Vec<JobFile>) {
        for f in undone {
            let order = match f.kind {
                JobKind::Install | JobKind::AddPortable if f.source.as_os_str() == "steam" => {
                    Order::Steam { local: None }
                }
                JobKind::Install | JobKind::AddPortable => Order::Install {
                    path: f.source,
                    bottle: (!f.new_bottle).then_some(f.bottle),
                    visible: !f.silent,
                    program: None,
                    with: f.with,
                },
                // Try a Fix offers a component again by itself. The others change a program that works as before.
                JobKind::AddRuntime | JobKind::AddFiles | JobKind::UpdateBuild | JobKind::TakeOut => continue,
            };
            let mut job = Job::new(order, Again::default(), f.title);
            job.view.phase = JobPhase::Failed;
            job.view.can_cancel = false;
            let error = OcError::new(Code::InstallerCancelled, "the app ended during this job");
            job.view.message = Some(UiMessage::of(&error, None));
            self.jobs.0.lock().push(job);
        }
    }

    /// Cancels every job and waits until they have put everything back.
    pub fn end_jobs(&self, until: Instant) {
        self.jobs.0.change(|list| list.iter_mut().for_each(Job::cancel));
        let mut list = self.jobs.0.wait_while_until(until, |l| l.iter().any(Job::is_active));
        for job in list.iter_mut().filter(|j| !j.is_active()) {
            job.dismissed = true;
        }
        drop(list);
        self.clear_jobs();
    }
}

impl Core {
    /// Until the file was read. What is for a program has the name of that.
    fn first_title(&self, order: &Order) -> String {
        match order {
            Order::Setup { .. } => brand::NAME.into(),
            Order::Install { path, .. } => {
                let name = path.file_stem().unwrap_or(path.as_os_str());
                name.to_string_lossy().into_owned()
            }
            Order::Steam { .. } => "Steam".into(),
            Order::Component { component, .. } => {
                oc_help::runtime(component).map_or_else(|| component.clone(), |r| r.name)
            }
            Order::Add { program, .. } | Order::SetUp { program, .. } | Order::Components { program, .. } => self
                .store
                .find(*program)
                .map(|(b, at)| b.programs[at].name.clone())
                .unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install(bottle: Option<BottleId>) -> Job {
        let order = Order::Install {
            path: "/x.exe".into(),
            bottle,
            visible: false,
            program: None,
            with: Vec::new(),
        };
        Job::new(order, Again::default(), "x".into())
    }
    fn turns(list: &[Job]) -> Vec<usize> {
        (0..list.len())
            .filter(|i| waits(&list[*i]) && has_turn(list, *i))
            .collect()
    }

    #[test]
    fn the_first_that_can_begin_is_next() {
        let bottle = Some(BottleId::new());
        let mut list = vec![
            install(bottle),
            install(None),
            install(bottle),
            install(None),
            install(None),
        ];
        assert_eq!(turns(&list), [0, 1]);
        list[0].view.phase = JobPhase::Installing;
        assert_eq!(turns(&list), [1]);
        list[1].view.phase = JobPhase::Installing;
        assert!(turns(&list).is_empty());
        // The third waits for the first, but the fourth does not wait for the third.
        list[1].view.phase = JobPhase::Done;
        assert_eq!(turns(&list), [3]);
        list[0].view.phase = JobPhase::Done;
        assert_eq!(turns(&list), [2, 3]);
        list[2].cancel();
        assert_eq!(turns(&list), [3, 4]);

        // The engine comes before everything that has not begun, and alone.
        list[3].view.phase = JobPhase::Installing;
        list.push(Job::new(Order::Setup { local: None }, Again::default(), "x".into()));
        assert!(turns(&list).is_empty());
        list[3].view.phase = JobPhase::Done;
        assert_eq!(turns(&list), [5]);
    }

    #[test]
    fn a_new_try_waits_for_the_end_of_the_old_one() {
        let mut list = vec![install(None)];
        list[0].view.phase = JobPhase::Installing;
        let mut again = install(None);
        again.again.after = Some(list[0].id);
        list.push(again);
        assert!(turns(&list).is_empty());
        list[0].view.phase = JobPhase::Cancelled;
        assert_eq!(turns(&list), [1]);
    }

    /// The person asked for the installer's windows in the moment in which it was finished.
    #[test]
    fn a_new_try_is_given_up_when_the_old_one_was_done_after_all() {
        for phase in [JobPhase::Done, JobPhase::Cancelled, JobPhase::Failed] {
            let jobs = Jobs::default();
            let mut old = install(None);
            old.view.phase = JobPhase::Installing;
            old.dismiss();
            let mut again = install(None);
            again.again.after = Some(old.id);
            let (id, next) = (old.id, again.id);
            jobs.0.lock().extend([old, again]);
            jobs.end(id, |j| j.view.phase = phase);
            let turn = jobs.wait_for_turn(next).map_err(|e| e.code);
            if phase == JobPhase::Done {
                assert_eq!(turn.err(), Some(Code::Cancelled));
                assert!(jobs.view(id).is_some() && jobs.view(next).is_none());
            } else {
                assert!(turn.is_ok());
                assert!(jobs.view(id).is_none() && jobs.view(next).is_some());
            }
        }
    }

    #[test]
    fn only_one_job_adds_steam() {
        let jobs = Jobs::default();
        // One from the menu, and one that finds out that its file is Steam's installer.
        let (menu, file) = (
            Job::new(Order::Steam { local: None }, Again::default(), "Steam".into()),
            install(None),
        );
        let (menu, file) = {
            let ids = (menu.id, file.id);
            jobs.0.lock().extend([menu, file]);
            ids
        };
        assert!(jobs.adds_steam());
        assert!(jobs.may_add_steam(file) && jobs.may_add_steam(file));
        assert!(!jobs.may_add_steam(menu));
        jobs.end(file, |j| j.view.phase = JobPhase::Failed);
        assert!(jobs.may_add_steam(menu));
        jobs.end(menu, |j| j.view.phase = JobPhase::Done);
        assert!(!jobs.adds_steam());
    }
}
