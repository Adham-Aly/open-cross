//! What people have begun to change, so that a removal of everything and the end of the app can wait for it
//! and keep out what comes later.

use crate::sync::Watched;
use oc_model::{Code, OcError, Result, brand};
use std::{
    thread::{self, ThreadId},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct Changes(Watched<State>);
#[derive(Default)]
struct State {
    /// The threads that they were begun on.
    under_way: Vec<ThreadId>,
    closed: bool,
    ending: bool,
}

/// One change. It has ended when this is dropped.
pub(crate) struct Change<'a> {
    changes: &'a Changes,
    by: ThreadId,
}
impl Drop for Change<'_> {
    fn drop(&mut self) {
        self.changes.0.change(|s| {
            if let Some(at) = s.under_way.iter().position(|by| *by == self.by) {
                s.under_way.swap_remove(at);
            }
        });
    }
}

/// Nothing new begins as long as this is there.
pub(crate) struct Closed<'a>(&'a Changes);
impl Closed<'_> {
    pub fn for_good(self) {
        std::mem::forget(self);
    }
}
impl Drop for Closed<'_> {
    fn drop(&mut self) {
        self.0.0.change(|s| s.closed = false);
    }
}

impl Changes {
    /// Also for a change that is part of another one on this thread. That one may always go on: half of it helps nobody.
    pub fn begin(&self) -> Result<Change<'_>> {
        self.0.change(|s| {
            let by = thread::current().id();
            match s {
                _ if s.under_way.contains(&by) => {}
                State { closed: true, .. } => return Err(being_removed()),
                State { ending: true, .. } => return Err(OcError::new(Code::Cancelled, "the app ends")),
                _ => {}
            }
            s.under_way.push(by);
            Ok(Change { changes: self, by })
        })
    }
    pub fn close(&self) -> Closed<'_> {
        self.0.change(|s| s.closed = true);
        Closed(self)
    }
    /// The app ends: nothing new begins any more.
    pub fn end(&self) {
        self.0.change(|s| s.ending = true);
    }
    pub fn are_closed(&self) -> bool {
        self.0.lock().closed
    }
    /// False when something is still under way after this time.
    pub fn have_ended(&self, limit: Duration) -> bool {
        let state = self
            .0
            .wait_while_until(Instant::now() + limit, |s| !s.under_way.is_empty());
        state.under_way.is_empty()
    }
}

pub(crate) fn being_removed() -> OcError {
    let hint = format!("{}’s data is being removed.", brand::NAME);
    OcError::new(Code::SettingRefused, &hint).with("hint", &hint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, WindowsTool, sync::lock};
    use oc_model::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn nothing_new_begins_while_it_is_closed() {
        let changes = Changes::default();
        let first = changes.begin().unwrap();
        let closed = changes.close();
        let is_refused = || thread::scope(|t| t.spawn(|| changes.begin().is_err()).join().unwrap());
        assert!(changes.are_closed() && is_refused());
        // A part of the first one.
        drop(changes.begin().unwrap());
        assert!(!changes.have_ended(Duration::from_millis(10)));
        thread::scope(|t| {
            t.spawn(move || {
                thread::sleep(Duration::from_millis(50));
                drop(first);
            });
            assert!(changes.have_ended(Duration::from_secs(20)));
        });
        drop(closed);
        assert!(changes.begin().is_ok());
        changes.close().for_good();
        assert!(changes.begin().is_err());
    }

    fn with_steam(folder: &std::path::Path) -> (App, BottleFile, String) {
        let app = App::in_folder(folder);
        let mut b = oc_testkit::bottle("Steam");
        b.kind = BottleKind::Steam;
        b.engine = app.core.place().engine.id().clone();
        b.programs = vec![oc_testkit::program("Steam", r"G:\Steam\steam.exe")];
        app.core.store.save(&b).unwrap();
        app.core.look();
        let program = b.programs[0].id.to_string();
        (app, b, program)
    }

    /// Whatever began now could bring back a part of what is being removed.
    #[test]
    fn everything_that_changes_something_is_refused_while_it_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let (app, b, p) = &with_steam(dir.path());
        let folder = dir.path().join("Music");
        std::fs::create_dir(&folder).unwrap();
        let folder = folder.to_str().unwrap();
        let settings = crate::settings::view(b, &b.programs[0]);
        let _closed = app.core.changes.close();
        let refused: [(&str, Result<()>); 23] = [
            ("set_up_engine", app.set_up_engine(None).map(drop)),
            ("install", app.install("/x.exe", None, false).map(drop)),
            (
                "add_steam",
                app.start(crate::jobs::Order::Steam { local: None }).map(drop),
            ),
            ("open_steam", app.open_steam(None)),
            ("open_steam with a game", app.open_steam(Some(70))),
            ("open_program", app.open_program(p)),
            ("open_file", app.open_file(p, folder, false)),
            ("rename", app.rename(p, "New")),
            ("set_shown", app.set_shown(p, true)),
            ("save_settings", app.save_settings(p, settings)),
            ("add_folder", app.add_folder(p, folder, true)),
            ("remove_folder", app.remove_folder(p, "M")),
            ("duplicate", app.duplicate(p)),
            ("undo_install", app.undo_install(p)),
            ("remove", app.remove(p)),
            ("stop", app.stop(p)),
            ("acknowledge", app.acknowledge(p)),
            ("run_tool", app.run_tool(p, WindowsTool::Settings)),
            ("run_command", app.run_command(p, "cmd").map(drop)),
            ("undo_fixes", app.undo_fixes(p)),
            ("export_engine", app.export_engine(folder)),
            ("delete_downloads", app.delete_downloads()),
            ("set_steam_dir", app.set_steam_dir(folder)),
        ];
        for (name, done) in refused {
            assert_eq!(done.unwrap_err().detail, being_removed().detail, "{name}");
        }
    }

    /// The process ends after that, in the middle of whatever is still being done.
    #[test]
    fn the_end_of_the_app_waits_for_what_was_begun_and_nothing_begins_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let (app, b, p) = &with_steam(dir.path());
        let is_done = AtomicBool::new(false);
        let (began, has_begun) = std::sync::mpsc::channel();
        thread::scope(|t| {
            t.spawn(|| {
                let _change = app.core.changes.begin().unwrap();
                began.send(()).unwrap();
                oc_testkit::wait_until("the end", Duration::from_secs(20), || app.core.is_closing());
                thread::sleep(Duration::from_millis(200));
                // Without our own programs there is no Mac app to rename, and that comes after the name.
                drop(app.rename(p, "Whole"));
                is_done.store(true, Ordering::SeqCst);
            });
            has_begun.recv().unwrap();
            app.close().unwrap();
            assert!(is_done.load(Ordering::SeqCst));
        });
        for refused in [app.rename(p, "Later"), app.bring_saves_back(p, "/").map(drop)] {
            assert_eq!(refused.unwrap_err().code, Code::Cancelled);
        }
        assert_eq!(app.core.store.load(b.id).unwrap().programs[0].name, "Whole");
    }

    /// A new name is saved first, and then the Mac app is made.
    #[test]
    fn a_change_lasts_until_its_mac_app_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let (app, b, p) = &with_steam(dir.path());
        for change in [
            |app: &App, p: &str| app.rename(p, "New"),
            |app: &App, p: &str| app.set_shown(p, true),
        ] {
            let building = lock(&app.core.launchers);
            thread::scope(|t| {
                t.spawn(|| drop(change(app, p)));
                oc_testkit::wait_until("the first half", Duration::from_secs(20), || {
                    app.core.layout().rules(b.id).is_file()
                });
                assert!(!app.core.changes.have_ended(Duration::from_millis(100)));
                drop(building);
            });
            std::fs::remove_file(app.core.layout().rules(b.id)).unwrap();
        }
    }
}
