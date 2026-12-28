//! What is known about bottles, sessions and problems, and how it is shown.

use super::Stamp;
use crate::{
    app::Place,
    disk::micros_now,
    drops, engines,
    failure::named,
    jobs::Work,
    settings,
    starts::{self, Attempt},
    steam::steam_app,
    views::*,
};
use oc_model::*;
use oc_recover::{settings_digest, with_trial};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};

/// What setting the engine up takes on the disk, without what is still to be downloaded.
const ENGINE_DISK_BYTES: u64 = 2_200_000_000;
/// A program that has shown nothing after this time no longer counts as starting.
const STARTING: Duration = Duration::from_secs(60);
/// On its first look the app only speaks up about a program that ended badly this recently: then it was opened for that.
const RECENT_US: u64 = 5 * 60 * 1_000_000;
/// For the next start of a program that was closed because it hung: macOS starts a Mac app, and the bottle may be busy.
const REOPENING_SECONDS: u64 = 90;

#[derive(Default)]
pub(super) struct State {
    pub engine_ready: bool,
    /// What setting the engine up would download now.
    pub engine_download: u64,
    /// Why the engine that is there cannot be used.
    pub engine_fault: Option<UiMessage>,
    pub bottles: BTreeMap<BottleId, Known>,
    pub launchers_stamp: Stamp,
    pub launchers: HashMap<ProgramId, PathBuf>,
    pub problems_stamp: Stamp,
    pub problems: HashMap<ProgramId, Problem>,
    /// Opened by us, with no session yet.
    pub starting: HashMap<ProgramId, Instant>,
    /// Bad ends and failed starts the interface has heard of.
    pub told: HashSet<(ProgramId, u64)>,
    /// Starts that do not go on, of which the interface has heard, and whether the person wants to wait.
    pub stalls: HashMap<(ProgramId, u64), bool>,
    pub looked: bool,
    /// Up to when it was told what went wrong, as in `ToldFile`.
    pub told_until: u64,
    /// What the interface knows, unless it did not listen.
    pub announced: Option<(EngineView, Vec<ProgramView>)>,
}

pub(super) struct Known {
    pub stamps: [Stamp; 4],
    pub file: BottleFile,
    /// The newest first.
    pub sessions: Vec<Seen>,
    pub icons: HashSet<ProgramId>,
    /// What is known about the starts of its programs.
    pub starts: HashMap<ProgramId, StartFile>,
    /// The Mac paths of their own files.
    pub main_files: HashMap<ProgramId, PathBuf>,
    /// Copies of its saves from before an update.
    pub earlier: Vec<oc_bottles::EarlierSaves>,
    /// Those for which no fix is left to try.
    pub beyond_fixes: HashMap<ProgramId, NoFixLeft>,
    /// When a setting or folder last changed that counts from the next start on.
    pub changed: Option<u64>,
    pub notes: Notes,
}
/// What is known about a bottle beyond its files. Filled in later, in the background.
#[derive(Default)]
pub(crate) struct Notes {
    pub size: Option<u64>,
    pub files_size: Option<u64>,
    pub notices: HashMap<ProgramId, String>,
    /// Programs whose folder holds other files that could be the right one, and the file that starts each now when that is
    /// only a launcher or a helper.
    pub choices: HashMap<ProgramId, Option<String>>,
    /// How many set-up files lie in a program's folder, and how many of them may help it.
    pub setups: HashMap<ProgramId, crate::setups::Count>,
    /// Steam games that run, as far as their processes show it.
    pub games: HashSet<ProgramId>,
}
/// How it came that a program has no fix left to try.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoFixLeft {
    /// Nothing that there is can help it, or the app has tried it by itself.
    NoneFits,
    /// The person has tried what there is without success.
    AllTried,
}
pub(super) struct Seen {
    pub file: SessionFile,
    pub live: bool,
}
pub(super) struct Problem {
    pub file: ProblemFile,
    pub written: u64,
}

pub(super) fn is_live(s: &SessionFile) -> bool {
    s.ended.is_none() && oc_proc::start_time(s.main_pid) == Some(s.main_start)
}

pub(crate) fn ended_badly(s: &SessionFile) -> Option<Code> {
    match s.outcome {
        _ if s.ended.is_none() || s.acknowledged => None,
        Outcome::Crashed => Some(Code::Crashed),
        Outcome::NoWindow => Some(Code::NoWindow),
        Outcome::Running | Outcome::Ended | Outcome::Stopped => None,
    }
}

impl Known {
    pub fn new(file: BottleFile) -> Self {
        Self {
            stamps: [None; 4],
            file,
            sessions: Vec::new(),
            icons: HashSet::new(),
            starts: HashMap::new(),
            main_files: HashMap::new(),
            earlier: Vec::new(),
            beyond_fixes: HashMap::new(),
            changed: None,
            notes: Notes::default(),
        }
    }
    pub fn is_live(&self) -> bool {
        self.sessions.iter().any(|s| s.live)
    }
    /// Has this session ended since the last look? It may even have begun since then.
    pub fn is_new_end(&self, s: &SessionFile) -> bool {
        let same = |o: &Seen| (o.file.main_pid, o.file.main_start) == (s.main_pid, s.main_start);
        s.ended.is_some() && !self.sessions.iter().any(|o| same(o) && o.file.ended.is_some())
    }
    fn entry(&self, p: ProgramId) -> Option<&ProgramEntry> {
        self.file.programs.iter().find(|e| e.id == p)
    }
    /// A change that is being tried for a program.
    fn trial(&self, p: ProgramId) -> Option<(&Trial, bool)> {
        let trial = self.starts.get(&p)?.trial.as_ref()?;
        let runs = self
            .sessions_of(p)
            .any(|s| s.live && s.file.start.opening == trial.opening);
        Some((trial, starts::is_alive(trial, runs)))
    }
    /// Does the app close it and open it again, because its start hung? Not when the person has stopped it.
    fn reopens(&self, p: ProgramId) -> bool {
        let Some(s) = self.sessions_of(p).next() else {
            return false;
        };
        let start = &s.file.start;
        if s.live {
            return start.hung || (start.again && !s.file.window_seen && start.stalled.is_none());
        }
        let is_fresh = |ended| (micros_now() / 1_000_000).saturating_sub(ended) < REOPENING_SECONDS;
        start.hung && s.file.outcome == Outcome::NoWindow && s.file.acknowledged && s.file.ended.is_some_and(is_fresh)
    }
    /// Of its present main file.
    fn last_start(&self, e: &ProgramEntry) -> Option<&SessionFile> {
        let chosen_at = self.starts.get(&e.id).map_or(0, |s| s.chosen_at);
        let newest = self.sessions_of(e.id).next().map(|s| &s.file);
        newest.filter(|s| s.main_start >= chosen_at)
    }
    /// What can be done about a program besides Try a Fix, the likeliest first.
    fn ways(&self, e: &ProgramEntry) -> Vec<Action> {
        let mut ways = Vec::new();
        let last = self.last_start(e).map(|s| &s.start);
        let known = last.and_then(|s| oc_recover::problem(s.failure.as_ref(), &s.missing, e.arch, false));
        let lacks_files = known.is_some_and(|known| is_about_files(known.code));
        if lacks_files {
            ways.push(Action::AddFile);
        } else if self.notes.choices.contains_key(&e.id) {
            ways.push(Action::ChooseProgram);
        }
        if self.setups(e).left > 0 {
            ways.push(Action::RunSetupFiles);
        }
        ways.sort_by_key(|a| self.rank(e, *a));
        ways
    }
    fn setups(&self, e: &ProgramEntry) -> crate::setups::Count {
        self.notes.setups.get(&e.id).copied().unwrap_or_default()
    }
    fn rank(&self, e: &ProgramEntry, a: Action) -> u8 {
        match a {
            Action::AddFile => 0,
            Action::RunSetupFiles if self.setups(e).likely > 0 => 1,
            Action::ChooseProgram => 2,
            Action::RunSetupFiles => 3,
            _ => 4,
        }
    }
    /// Try a Fix is only offered while there is something to try.
    fn with_what_is_left(&self, e: &ProgramEntry, mut message: UiMessage) -> UiMessage {
        if self.beyond_fixes.contains_key(&e.id) {
            message.actions.retain(|a| *a != Action::TryFix);
        }
        message
    }
    /// The person has tried something, which did not help and is taken back. Then this is about that fix.
    fn after_a_fix(&self, e: &ProgramEntry, error: OcError) -> OcError {
        let known = self.starts.get(&e.id).filter(|_| e.fixes.is_empty());
        let last = known.and_then(|s| s.tried.last().filter(|t| s.no_help.contains(&t.remedy.id)));
        let is_open_question = matches!(error.code, Code::DidNotStart | Code::Crashed | Code::NoWindow);
        let Some(tried) = last.filter(|_| is_open_question) else {
            return error;
        };
        let component = tried.remedy.runtime.as_deref().and_then(oc_help::runtime);
        let title = component.map_or_else(|| fix_words(tried.remedy.id, "", "", "").0, |c| c.name);
        OcError::new(Code::DidNotStart, "what the person tried did not help").with("fix", title)
    }
    /// Changed settings count from the next start on.
    fn has_changed_since(&self, s: &SessionFile, e: &ProgramEntry) -> bool {
        if s.start.settings.is_empty() {
            return self.changed.is_some_and(|at| at > s.main_start);
        }
        let now = match self.starts.get(&e.id) {
            Some(known) => with_trial(&self.file, e.id, known),
            None => self.file.clone(),
        };
        let program = now.programs.iter().find(|p| p.id == e.id);
        program.is_some_and(|p| settings_digest(&now, p) != s.start.settings)
    }
    /// The newest first.
    fn sessions_of(&self, p: ProgramId) -> impl Iterator<Item = &Seen> {
        self.sessions.iter().filter(move |s| s.file.program == Some(p))
    }
}

impl State {
    /// A session, a failed start or too much time ends the state of starting. Of a Steam game, only its own process counts:
    /// the one we start just tells Steam and ends. Returns programs of which nothing has come: not even the helper has said why.
    pub fn settle_starting(&mut self) -> Vec<ProgramId> {
        let has_come_up = |p: ProgramId, start: u64| {
            let Some(k) = self.bottles.values().find(|k| k.entry(p).is_some()) else {
                return true;
            };
            k.notes.games.contains(&p)
                || k.entry(p).is_some_and(|e| steam_app(e).is_none())
                    && k.sessions_of(p).any(|s| s.live || s.file.main_start >= start)
        };
        let (mut settled, mut lost) = (Vec::new(), Vec::new());
        for (p, since) in &self.starting {
            let start = micros_now().saturating_sub(since.elapsed().as_micros() as u64);
            if has_come_up(*p, start) || self.problems.get(p).is_some_and(|f| f.written >= start) {
                settled.push(*p);
            } else if since.elapsed() >= STARTING {
                lost.push(*p);
            }
        }
        for p in settled.iter().chain(&lost) {
            self.starting.remove(p);
        }
        let is_game = |p: &ProgramId| {
            let entry = self.bottles.values().find_map(|k| k.entry(*p));
            entry.is_some_and(|e| steam_app(e).is_some())
        };
        lost.retain(|p| !is_game(p));
        lost
    }

    pub fn attempts(&self) -> Vec<Attempt> {
        let of = |k: &Known| {
            let attempt = |p: &ProgramId| {
                let (trial, alive) = k.trial(*p)?;
                Some(Attempt {
                    bottle: k.file.id,
                    program: *p,
                    trial: trial.clone(),
                    alive,
                })
            };
            k.starts.keys().filter_map(attempt).collect::<Vec<_>>()
        };
        self.bottles.values().flat_map(of).collect()
    }

    /// Is a launch on its way in this bottle that a stop would miss, because nothing runs yet?
    pub fn is_launching(&self, bottle: BottleId) -> bool {
        self.bottles.get(&bottle).is_some_and(|k| {
            let mut starting = k.file.programs.iter().filter(|p| self.starting.contains_key(&p.id));
            // Steam that is open starts its games itself.
            starting.any(|p| steam_app(p).is_none() || !k.is_live())
        })
    }

    /// Forgets that programs of this bottle are starting.
    pub fn forget_starting(&mut self, bottle: BottleId) {
        if let Some(k) = self.bottles.get(&bottle) {
            self.starting.retain(|p, _| k.entry(*p).is_none());
        }
    }

    pub fn compose(&self, p: &Place, work: &Work) -> (EngineView, Vec<ProgramView>) {
        let engine = match &self.engine_fault {
            _ if !self.engine_ready => EngineView::Missing {
                download_bytes: self.engine_download,
                disk_bytes: ENGINE_DISK_BYTES + self.engine_download,
            },
            Some(message) => EngineView::Broken {
                message: message.clone(),
            },
            None => EngineView::Ready {
                version: p.engine.id().0.trim_start_matches("mach9-").to_owned(),
            },
        };
        let mut programs: Vec<_> = self
            .finished(&work.unfinished)
            .flat_map(|k| k.file.programs.iter().map(|e| self.view(p, k, e, work)))
            .collect();
        programs.sort_by_cached_key(|v| (std::cmp::Reverse(v.last_opened), v.name.to_lowercase(), v.id.clone()));
        (engine, programs)
    }

    fn finished(&self, unfinished: &HashSet<BottleId>) -> impl Iterator<Item = &Known> {
        self.bottles.values().filter(|k| !unfinished.contains(&k.file.id))
    }

    fn view(&self, p: &Place, k: &Known, e: &ProgramEntry, work: &Work) -> ProgramView {
        let (l, b) = (&p.layout, &k.file);
        let newest = k.sessions_of(e.id).next();
        let live = k.sessions_of(e.id).find(|s| s.live);
        let is_up = |s: &Seen| {
            let age = micros_now().saturating_sub(s.file.main_start);
            s.file.window_seen || e.class == ProgramClass::Console || age >= STARTING.as_micros() as u64
        };
        // An installer may take minutes, and its download longer.
        let goes_on = k.trial(e.id).is_some_and(|(_, alive)| alive) || work.repaired.contains(&e.id);
        let fixing = goes_on && !live.is_some_and(is_up);
        let reopening = k.reopens(e.id) && !self.problems.contains_key(&e.id);
        let state = match live {
            _ if fixing || reopening => RunState::Starting,
            _ if k.notes.games.contains(&e.id) => RunState::Running,
            Some(s) if is_up(s) => RunState::Running,
            None if !self.starting.contains_key(&e.id) => RunState::Idle,
            _ => RunState::Starting,
        };
        let steam = b.kind == BottleKind::Steam;
        let steam_app = steam_app(e);
        let files = if steam {
            l.steam.clone()
        } else {
            l.program_files(&b.files_folder)
        };
        ProgramView {
            id: e.id.to_string(),
            bottle: b.id.to_string(),
            name: e.name.clone(),
            icon_path: k
                .icons
                .contains(&e.id)
                .then(|| path_text(&l.icons(b.id).join(format!("{}.png", e.id)))),
            state,
            is_main: main_program(b).is_some_and(|main| main.id == e.id),
            is_game: e.class == ProgramClass::Game || steam_app.is_some(),
            is_steam: steam,
            steam_app,
            shown: e.shown,
            launcher_path: self.launchers.get(&e.id).map(|p| path_text(p)),
            bottle_name: b.name.clone(),
            bottle_programs: b.programs.len() as u32,
            size_bytes: k.notes.size,
            last_opened: newest.map(|s| s.file.started),
            notice: match steam_app {
                Some(app) => oc_help::steam_notice(app).map(|n| n.text),
                None => k.notes.notices.get(&e.id).cloned(),
            },
            // Told once: the games move with Steam.
            engine_notice: steam_app.is_none().then(|| engines::notice(l, b, &e.name)).flatten(),
            problem: (state == RunState::Idle)
                .then(|| self.problem(l, k, e))
                .flatten()
                .map(|t| t.message),
            fixing,
            reopening,
            not_responding: live.filter(|s| !self.waits(e.id, s)).and_then(|s| {
                let log = Some(s.file.log.as_path()).filter(|p| p.is_file());
                let what = oc_recover::stuck(&s.file.start)?;
                Some(k.with_what_is_left(e, UiMessage::of(&named(what, &e.name), log)))
            }),
            ways: k.ways(e),
            can_fix: !k.beyond_fixes.contains_key(&e.id),
            graphics_in_use: steam_app.is_none().then(|| graphics_in_use(b, e)),
            has_alternative_graphics: oc_engine::has_alternative_graphics(&b.engine),
            news: k
                .starts
                .get(&e.id)
                .and_then(|s| s.announce)
                .map(|_| graphics_changed(e.class == ProgramClass::Game)),
            additions: b
                .additions
                .iter()
                .filter(|a| is_shown_with(b, a, e))
                .map(addition)
                .collect(),
            opens_archives: drops::opens_archives(e),
            installs_others: drops::installs_others(e),
            setup_files: k.notes.setups.get(&e.id).map_or(0, |s| s.all),
            main_file: k.main_files.get(&e.id).filter(|_| !steam).map(|p| path_text(p)),
            can_undo_install: b.previous_tree.is_some(),
            earlier_saves: match steam_app {
                None if !oc_recover::is_from_newer(b) => earlier_saves(&k.earlier, e.id),
                _ => Vec::new(),
            },
            files_path: path_text(&files),
            // An open program saves at any moment, and people decide by this number. Of Steam's, the games are most.
            files_bytes: k.notes.files_size.filter(|_| steam || !k.is_live()),
            fixes: e.fixes.iter().map(|f| fix_words(*f, "", "", "").0).collect(),
            restart_needed: live.is_some_and(|s| k.has_changed_since(&s.file, e)),
            settings: settings::view(b, e),
            folders: b
                .folders
                .iter()
                .map(|f| FolderView {
                    letter: f.letter.into(),
                    path: path_text(&f.path),
                    writable: f.writable,
                })
                .collect(),
        }
    }

    /// The last thing that went wrong with a program. A later start that went well replaces it.
    fn problem(&self, l: &Layout, k: &Known, e: &ProgramEntry) -> Option<Trouble> {
        if let Err(error) = engines::require_ours(&k.file) {
            let mut message = UiMessage::of(&named(error, &e.name), None);
            // It stays as long as the cause does.
            message.actions.retain(|a| *a != Action::Dismiss);
            return Some(Trouble {
                key: (e.id, 0),
                at: 0,
                message,
            });
        }
        let newest = k.sessions_of(e.id).next().map(|s| &s.file);
        let start = newest.map_or(0, |s| s.main_start);
        if let Some(f) = self.problems.get(&e.id).filter(|f| f.written > start) {
            let error = OcError {
                params: f.file.params.clone(),
                ..OcError::new(f.file.code, &f.file.detail)
            };
            let log = Some(l.own_logs().join("helper.log")).filter(|p| p.is_file());
            return Some(Trouble {
                key: (e.id, f.written),
                at: f.written,
                message: UiMessage::of(&named(error, &e.name), log.as_deref()),
            });
        }
        let session = k.last_start(e)?;
        let code = ended_badly(session)?;
        // The person has opened it once, however often it was started for that, and the first time tells the most.
        let of_opening = |s: &&Seen| {
            s.file.main_start == start || (s.file.start.opening != 0 && s.file.start.opening == session.start.opening)
        };
        let first = k
            .sessions_of(e.id)
            .filter(of_opening)
            .last()
            .map_or(session, |s| &s.file);
        let tried = first.main_start != start || k.starts.get(&e.id).is_some_and(|s| !s.failed.is_empty());
        let names = &session.start.missing;
        let why = session.start.failure.as_ref();
        let known = why.and_then(|why| oc_recover::problem(Some(why), names, e.arch, tried));
        let choice = k.notes.choices.get(&e.id);
        let known = known.map(|known| match &session.start.not_added {
            Some(why) if known.code == Code::NeedsComponent => not_added(known, why),
            _ => known,
        });
        let error = match (known, choice) {
            (Some(known), _) if is_about_files(known.code) => known,
            (_, Some(Some(file))) if why.is_some() || code == Code::NoWindow => {
                OcError::new(Code::WrongProgram, "it may not be the program itself").with("file", file)
            }
            _ if k.beyond_fixes.get(&e.id) == Some(&NoFixLeft::AllTried) => {
                OcError::new(Code::NoFixHelped, "the person has tried every fix")
            }
            (known, _) => k.after_a_fix(e, known.unwrap_or_else(|| OcError::new(code, ""))),
        };
        let log = Some(first.log.as_path()).filter(|p| p.is_file());
        let mut error = named(error, &e.name);
        if let Some(said) = why.and_then(|why| why.said.as_deref()) {
            error = error.with("said", said);
        }
        let mut message = UiMessage::of(&error, log);
        if error.code == Code::WrongKindOfFile {
            // Its message in a job that adds a file has no use for these.
            message.actions = vec![Action::AddFile, Action::CopyReport, Action::ShowLog];
        } else if session
            .start
            .not_added
            .as_ref()
            .is_some_and(|why| why.code == error.code)
        {
            // The words are those of the job. What can be done is the same whatever the reason was.
            message.actions = vec![Action::Retry, Action::AddFile, Action::CopyReport, Action::ShowLog];
        }
        if is_about_files(error.code) {
            // The names are those of files that are not there at all.
            message.missing = match error.params.get("file") {
                Some(file) if names.is_empty() || error.code == Code::WrongKindOfFile => vec![file.clone()],
                _ => names.clone(),
            };
        }
        for way in k.ways(e) {
            if !message.actions.contains(&way) {
                message.actions.push(way);
            }
        }
        // The likeliest help comes first.
        let rank = |a: &Action| match a {
            Action::Retry => 0,
            Action::ChooseProgram if error.code == Code::WrongProgram => 0,
            a => k.rank(e, *a),
        };
        message.actions.sort_by_key(rank);
        let message = k.with_what_is_left(e, message);
        Some(Trouble {
            key: (e.id, start),
            at: session.ended.unwrap_or(session.started).saturating_mul(1_000_000),
            message,
        })
    }

    /// Does the person want to wait for this start, although it does not go on?
    fn waits(&self, p: ProgramId, s: &Seen) -> bool {
        s.file.start.stalled.is_some() && self.stalls.get(&(p, s.file.main_start)) == Some(&true)
    }

    fn stalled(&self) -> Vec<(ProgramId, u64)> {
        let sessions = self.bottles.values().flat_map(|k| &k.sessions);
        let stalled = sessions.filter(|s| s.live && s.file.start.stalled.is_some());
        stalled
            .filter_map(|s| Some((s.file.program?, s.file.main_start)))
            .collect()
    }

    /// The question is hidden until the program goes on and comes to a halt anew.
    pub fn keep_waiting(&mut self, program: ProgramId) {
        for key in self.stalled().into_iter().filter(|(p, _)| *p == program) {
            self.stalls.insert(key, true);
        }
    }

    /// Programs that wait for an answer since the last look.
    pub fn new_stalls(&mut self) -> Vec<ProgramId> {
        let stalled = self.stalled();
        self.stalls.retain(|key, _| stalled.contains(key));
        let mut new = Vec::new();
        for key in stalled {
            self.stalls.entry(key).or_insert_with(|| {
                new.push(key.0);
                false
            });
        }
        new
    }

    /// What the interface has not heard of yet, the oldest first.
    pub fn new_problems(&mut self, l: &Layout, unfinished: &HashSet<BottleId>) -> Vec<(ProgramId, UiMessage)> {
        let mut new: Vec<_> = self
            .finished(unfinished)
            .flat_map(|k| k.file.programs.iter().filter_map(|e| self.problem(l, k, e)))
            .filter(|t| !self.told.contains(&t.key))
            .collect();
        self.told.extend(new.iter().map(|t| t.key));
        new.sort_by_key(|t| (t.at, t.key));
        if !std::mem::replace(&mut self.looked, true) {
            let since = micros_now().saturating_sub(RECENT_US);
            new = new
                .pop()
                .into_iter()
                .filter(|t| t.at >= since && t.at > self.told_until)
                .collect();
        }
        self.told_until = new.iter().map(|t| t.at).fold(self.told_until, u64::max);
        new.into_iter().map(|t| (t.key.0, t.message)).collect()
    }
}

/// The real reason why a component is not there. Without a connection it is `needs-component` itself that says what to do.
fn not_added(needs: OcError, why: &NotAdded) -> OcError {
    if why.code == Code::DownloadFailed {
        return needs;
    }
    let component = needs.params.get("component").cloned().unwrap_or_default();
    let mut e = OcError::new(why.code, format!("{component} could not be added"));
    e.params.clone_from(&why.params);
    // It may be the name of a file of Microsoft's.
    e.with("name", component)
}

/// Does a program lack one of its own files, or has it the wrong one?
fn is_about_files(code: Code) -> bool {
    matches!(code, Code::MissingFile | Code::NeedsDebugFiles | Code::WrongKindOfFile)
}

/// Who has chosen the graphics that a program starts with.
pub(crate) fn chooser(e: &ProgramEntry) -> GraphicsChooser {
    let by_fix = match e.settings.graphics {
        Graphics::Automatic => return GraphicsChooser::Automatic,
        Graphics::Compatible => FixId::CompatibleGraphics,
        Graphics::Alternative => FixId::AlternativeGraphics,
    };
    match (e.fixes.contains(&by_fix), e.fixed_by_itself) {
        (true, true) => GraphicsChooser::AfterFailedStart,
        (true, false) => GraphicsChooser::TryAFix,
        (false, _) => GraphicsChooser::Person,
    }
}
fn earlier_saves(copies: &[oc_bottles::EarlierSaves], program: ProgramId) -> Vec<EarlierSaves> {
    let its = copies.iter().filter(|c| c.programs.contains(&program));
    let view = |c: &oc_bottles::EarlierSaves| EarlierSaves {
        id: c.id.clone(),
        from: c.from,
        bytes: c.bytes,
        kind: c.kind,
        brought_back: c.brought_back,
        updated_since: c.updated.contains(&program),
    };
    its.map(view).collect()
}

fn graphics_in_use(b: &BottleFile, e: &ProgramEntry) -> GraphicsInUse {
    // The setting stays, for when the program gets an engine that has them.
    if e.settings.graphics == Graphics::Alternative && !oc_engine::has_alternative_graphics(&b.engine) {
        return GraphicsInUse {
            set: GraphicsSet::Usual,
            chosen_by: GraphicsChooser::Automatic,
        };
    }
    GraphicsInUse {
        set: match e.settings.graphics {
            Graphics::Automatic => GraphicsSet::Usual,
            Graphics::Compatible => GraphicsSet::Compatible,
            Graphics::Alternative => GraphicsSet::Alternative,
        },
        chosen_by: chooser(e),
    }
}

/// Files that can be taken out again. What belongs to no program is shown with the main one.
fn is_shown_with(b: &BottleFile, a: &Addition, e: &ProgramEntry) -> bool {
    let program = a.program.or_else(|| main_program(b).map(|p| p.id));
    a.kind == AdditionKind::Files && a.gone_in.is_none() && program == Some(e.id)
}
fn addition(a: &Addition) -> AdditionView {
    AdditionView {
        id: a.id.to_string(),
        title: a.name.clone(),
        added: a.date,
        files: a.files,
    }
}

/// The program a bottle is about. Programs are kept in the order they came; hidden ones are extras of the first.
pub(crate) fn main_program(b: &BottleFile) -> Option<&ProgramEntry> {
    let is_wanted = |p: &&ProgramEntry| match b.kind {
        BottleKind::Program => p.shown,
        BottleKind::Steam => steam_app(p).is_none(),
    };
    b.programs.iter().find(is_wanted).or(b.programs.first())
}

/// Something that went wrong with a program.
struct Trouble {
    /// The same each time this is found.
    key: (ProgramId, u64),
    /// When it happened, in microseconds since 1970.
    at: u64,
    message: UiMessage,
}
