//! What macOS and the engine keep for us outside of our own folders: preferences, caches, crash reports. It belongs to the
//! whole account, so only the real app in the standard folders ever looks there, no test and no copy for development.
//!
//! A place counts as ours by its exact name, which is one of our bundle IDs, or by an ID that is written in the file itself.

use crate::failure::{Logged, io_error};
use objc2_core_foundation::{
    CFBundle, CFPreferencesCopyKeyList, CFPreferencesSetMultiple, CFPreferencesSynchronize, CFString,
    kCFPreferencesAnyHost, kCFPreferencesCurrentUser,
};
use oc_bottles::safe_fs::{self, Kind};
use oc_model::*;
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// macOS writes an empty file some time after the last preference has gone. Up to ten seconds were measured, and windows that
/// close begin that once more.
const EMPTIED: Duration = Duration::from_secs(25);
/// What windows note when they close comes a moment later.
const QUIET: Duration = Duration::from_secs(2);
/// Far more than any report has.
const REPORT_LIMIT: u64 = 32 << 20;
/// Whose processes crash under a name that nobody else has. Those of the launchers and the engine share theirs.
const PROCESSES: [&str; 2] = [brand::NAME, "opencross-helper"];
/// What the note about the shader caches says when they are ours.
const OURS: &str = "ours";

/// The preferences of the app. Tests have their own.
pub trait Preferences: Send + Sync {
    /// Forgets all of them. Their file may stay for a moment. False when there were none.
    fn clear(&self) -> Result<bool>;
}

/// Asks macOS for the apps with a bundle ID.
pub type FindApps = Box<dyn Fn(&str) -> Vec<PathBuf> + Send + Sync>;

/// The places of this account.
pub struct Outside {
    /// `~/Library`.
    pub library: PathBuf,
    /// Where macOS keeps caches of the person's programs.
    pub caches: PathBuf,
    pub preferences: Box<dyn Preferences>,
    /// Mac apps with this bundle ID, wherever they are.
    pub find_apps: FindApps,
    /// Does anybody use an engine like ours now?
    pub engine_runs: fn() -> bool,
}

impl Outside {
    /// None unless this process is the real app: another one with the same folders has no business there.
    pub(crate) fn of_this_app(home: &Path) -> Option<Self> {
        let id = CFBundle::main_bundle().and_then(|b| b.identifier());
        if id.is_none_or(|id| id.to_string() != brand::BUNDLE_ID) {
            return None;
        }
        Some(Self {
            library: home.join("Library"),
            caches: oc_sandbox::user_cache_folder().logged("find the caches")?,
            preferences: Box::new(AppPreferences),
            find_apps: Box::new(oc_launchers::with_id),
            engine_runs: || oc_proc::runs("wine"),
        })
    }

    /// Caches and saved windows that have our names.
    pub(crate) fn own_caches(&self) -> Vec<PathBuf> {
        let places = [
            (self.caches.clone(), ""),
            (self.library.join("Caches"), ""),
            (self.library.join("HTTPStorages"), ""),
            (self.library.join("HTTPStorages"), ".binarycookies"),
            (self.library.join("WebKit"), ""),
            (self.library.join("Saved Application State"), ".savedState"),
        ];
        let mut found = Vec::new();
        for (folder, ending) in places {
            let ours = names_in(&folder)
                .into_iter()
                .filter(|name| name.strip_suffix(ending).is_some_and(is_own_id));
            found.extend(ours.map(|name| folder.join(name)));
        }
        found
    }

    fn shader_caches(&self) -> Vec<PathBuf> {
        let all = oc_sandbox::SHADER_CACHES.map(|name| self.caches.join(name));
        all.into_iter().filter(|c| safe_fs::exists(c)).collect()
    }

    /// Before the first engine comes. Another app with the same engine keeps its shaders in the same place.
    pub(crate) fn note_shader_caches(&self, l: &Layout) {
        let mark = l.caches_mark();
        if safe_fs::exists(&mark) {
            return;
        }
        let whose = if self.shader_caches().is_empty() {
            OURS
        } else {
            "shared"
        };
        fs::write(&mark, whose)
            .map_err(|e| io_error("write", &mark, e))
            .logged("note whose the shader caches are");
    }

    /// The engine's caches: those that go, and those that stay because another app may need them. Our programs are closed when
    /// something is removed; until then theirs count as well.
    pub(crate) fn sorted_shader_caches(&self, l: &Layout, ours_run: bool) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let is_ours = fs::read_to_string(l.caches_mark()).is_ok_and(|text| text == OURS);
        let all = self.shader_caches();
        match is_ours && (ours_run || !(self.engine_runs)()) {
            true => (all, Vec::new()),
            false => (Vec::new(), all),
        }
    }

    /// Reports of macOS about crashes of the app, the helper, the Mac apps and the programs that these have started.
    pub(crate) fn crash_reports(&self) -> Vec<PathBuf> {
        let reports = self.library.join("Logs/DiagnosticReports");
        let mut found = Vec::new();
        for folder in [reports.join("Retired"), reports] {
            for name in names_in(&folder) {
                let path = folder.join(&name);
                if name.ends_with(".ips") && is_file(&path) && is_own_report(&path) {
                    found.push(path);
                }
            }
        }
        // How often a process with this name has crashed lately.
        let counts = self.library.join("Application Support/CrashReporter");
        for name in names_in(&counts) {
            let process = name.strip_suffix(".plist").and_then(|n| n.rsplit_once('_'));
            let path = counts.join(&name);
            if process.is_some_and(|(process, _)| PROCESSES.contains(&process)) && is_file(&path) {
                found.push(path);
            }
        }
        found
    }

    /// Removes all of it. What fails keeps nothing else from going, and is only noted: none of it is of use to anybody.
    /// `shaders` are those that go.
    pub(crate) fn remove(&self, shaders: &[PathBuf]) {
        self.remove_own_caches();
        for path in shaders.iter().chain(&self.crash_reports()) {
            safe_fs::remove_tree(path).logged("remove what macOS has kept");
        }
        self.preferences.clear().logged("forget the preferences");
    }

    fn remove_own_caches(&self) {
        for path in self.own_caches() {
            safe_fs::remove_tree(&path).logged("remove what macOS has kept");
        }
    }

    /// Forgets the preferences until there are no new ones, waits for their file to be empty, and removes it. Deleted earlier, it
    /// would come back.
    pub(crate) fn remove_preferences_file(&self) {
        let file = self.library.join(format!("Preferences/{}.plist", brand::BUNDLE_ID));
        let until = Instant::now() + EMPTIED;
        let mut quiet_since = Instant::now();
        while quiet_since.elapsed() < QUIET || safe_fs::exists(&file) && !is_empty(&file) {
            if Instant::now() >= until {
                tracing::warn!("the preferences are not gone after {EMPTIED:?}");
                return;
            }
            if self.preferences.clear().logged("forget the preferences") == Some(true) {
                quiet_since = Instant::now();
            }
            thread::sleep(Duration::from_millis(100));
        }
        safe_fs::remove(&file).logged("remove the file of the preferences");
    }
}

/// Once more when the app ends after a removal of everything, off the main thread: the windows note their sizes until they are
/// closed, and macOS keeps what draws them. Does nothing in a copy for development. Takes up to 25 seconds.
pub fn forget_preferences() {
    let Some((l, true)) = crate::place::choose(None).logged("find the folders") else {
        return;
    };
    if let Some(outside) = Outside::of_this_app(&l.home) {
        outside.remove_preferences_file();
        outside.remove_own_caches();
    }
}

/// The ID of the app, of a program in it, or of a Mac app that we made.
fn is_own_id(id: &str) -> bool {
    let Some(part) = id.strip_prefix(brand::BUNDLE_ID) else {
        let program = id
            .strip_prefix(brand::LAUNCHER_ID_PREFIX)
            .and_then(|id| id.strip_prefix('.'));
        return program.is_some_and(|p| p.parse::<ProgramId>().is_ok());
    };
    ["", ".helper", ".launcher"].contains(&part)
}

/// The first line is about the report, all others are the report. It names the app that the process was started by, also when
/// that has ended: for a program of the engine that is our app or the Mac app.
fn is_own_report(path: &Path) -> bool {
    #[derive(Deserialize)]
    struct Report {
        #[serde(rename = "coalitionName")]
        started_by: Option<String>,
    }
    let Ok(text) = safe_fs::read(path, REPORT_LIMIT) else {
        return false;
    };
    let body = text
        .iter()
        .position(|b| *b == b'\n')
        .map_or(&[][..], |end| &text[end..]);
    let report = serde_json::from_slice::<Report>(body);
    report.is_ok_and(|r| r.started_by.is_some_and(|id| is_own_id(&id)))
}

/// Without looking at each: macOS allows nobody to look at some of what others keep there. Leaves out names that are not text.
fn names_in(folder: &Path) -> Vec<String> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = all.filter_map(|entry| entry.file_name().into_string().ok()).collect();
    names.sort();
    names
}
/// And no link.
fn is_file(path: &Path) -> bool {
    safe_fs::metadata(path).is_ok_and(|m| m.is_some_and(|m| m.kind == Kind::File))
}

fn is_empty(preferences: &Path) -> bool {
    let read = plist::Value::from_file(preferences);
    read.is_ok_and(|all| all.as_dictionary().is_some_and(plist::Dictionary::is_empty))
}

/// How much is in a folder or file. What cannot be read counts nothing.
pub(crate) fn size_of(path: &Path) -> u64 {
    match safe_fs::metadata(path) {
        Ok(Some(m)) if m.kind == Kind::File => m.size,
        Ok(Some(m)) if m.kind == Kind::Folder => safe_fs::folder_size(path).unwrap_or(0),
        _ => 0,
    }
}

struct AppPreferences;
impl Preferences for AppPreferences {
    fn clear(&self) -> Result<bool> {
        let domain = CFString::from_static_str(brand::BUNDLE_ID);
        // SAFETY: constants of the system.
        let (user, host) = unsafe { (kCFPreferencesCurrentUser, kCFPreferencesAnyHost) };
        let Some(keys) = CFPreferencesCopyKeyList(&domain, user, host).filter(|keys| !keys.is_empty()) else {
            return Ok(false);
        };
        // SAFETY: the list holds the names of keys, and nothing is set.
        unsafe { CFPreferencesSetMultiple(None, Some(&keys), &domain, user, host) };
        match CFPreferencesSynchronize(&domain, user, host) {
            true => Ok(true),
            false => Err(OcError::new(Code::Internal, "macOS did not forget the preferences")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const PROGRAM: &str = "5a5e0000-0000-4000-8000-000000000001";

    struct Nothing;
    impl Preferences for Nothing {
        fn clear(&self) -> Result<bool> {
            Ok(false)
        }
    }
    fn outside(home: &Path) -> Outside {
        Outside {
            library: home.join("Library"),
            caches: home.join("C"),
            preferences: Box::new(Nothing),
            find_apps: Box::new(|_| Vec::new()),
            engine_runs: || false,
        }
    }
    fn write(path: PathBuf, text: &str) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }
    /// As macOS 27 writes them.
    fn report(started_by: &str) -> String {
        format!(
            "{{\"app_name\":\"wine\",\"bug_type\":\"309\"}}\n{{\n  \"pid\" : 1,\n  \"coalitionName\" : \"{started_by}\"\n}}\n"
        )
    }

    #[test]
    fn only_exact_names_are_ours() {
        let own = [
            "local.opencross.app".to_owned(),
            "local.opencross.app.helper".into(),
            format!("local.opencross.launcher.{PROGRAM}"),
        ];
        assert!(own.iter().all(|id| is_own_id(id)));
        for theirs in [
            "",
            "local.opencross",
            "local.opencross.app2",
            "local.opencross.app.other",
            "local.opencross.launcher",
            "local.opencross.launcher.x",
            "app.mach9.loader",
        ] {
            assert!(!is_own_id(theirs), "{theirs}");
        }
    }

    #[test]
    fn what_is_ours_goes_and_its_neighbours_stay() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let o = outside(&home);
        let (library, victim) = (&o.library, write(home.join("victim/a.txt"), "mine"));
        let reports = library.join("Logs/DiagnosticReports");
        let launcher = format!("local.opencross.launcher.{PROGRAM}");
        let ours = [
            write(o.caches.join("local.opencross.app/com.apple.metal/x"), "x"),
            write(library.join("Caches/local.opencross.app/x"), "x"),
            write(library.join("HTTPStorages/local.opencross.app.binarycookies"), "x"),
            write(
                library.join("Saved Application State/local.opencross.app.savedState/x"),
                "x",
            ),
            write(
                reports.join("OpenCross-2026-12-26-111353.ips"),
                &report("local.opencross.app"),
            ),
            write(reports.join("wine-2026-12-26-111353.ips"), &report(&launcher)),
            write(reports.join("Retired/wine-2026-12-25-111353.ips"), &report(&launcher)),
            write(
                library.join("Application Support/CrashReporter/OpenCross_28A0.plist"),
                "x",
            ),
        ];
        let theirs = [
            write(o.caches.join("local.opencross.apple/x"), "x"),
            write(library.join("Caches/com.other.app/x"), "x"),
            write(library.join("Saved Application State/local.opencross.app/x"), "x"),
            // A name is not enough, and a text that has our ID somewhere else neither.
            write(reports.join("OpenCross-2026-12-26-1.ips"), &report("com.other.app")),
            write(
                reports.join("Other-1.ips"),
                "{\"name\":\"local.opencross.app\"}\n{\"pid\":1}",
            ),
            write(reports.join("OpenCross-damaged.ips"), "x"),
            write(library.join("Application Support/CrashReporter/wine_28A0.plist"), "x"),
            write(
                library.join("Application Support/CrashReporter/OpenCross Helper_1.plist"),
                "x",
            ),
        ];
        // Something of ours was moved, and a link leads there.
        let link = library.join("WebKit/local.opencross.app");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(home.join("victim"), &link).unwrap();

        o.remove(&[]);
        assert!(ours.iter().all(|path| !path.exists()), "{ours:?}");
        assert!(theirs.iter().all(|path| path.is_file()), "{theirs:?}");
        assert!(victim.is_file() && fs::symlink_metadata(&link).is_err());
        assert!(o.own_caches().is_empty() && o.crash_reports().is_empty());
    }

    #[test]
    fn shader_caches_that_were_there_before_us_stay() {
        for were_there in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().canonicalize().unwrap();
            let (o, l) = (outside(&home), Layout::inside(&home));
            fs::create_dir_all(&l.support).unwrap();
            let shaders = || write(o.caches.join("app.mach9/dxmt/x"), "x");
            if were_there {
                shaders();
            }
            // Nothing is known of one that has not said so.
            assert!(o.sorted_shader_caches(&l, true).0.is_empty());
            o.note_shader_caches(&l);
            shaders();
            o.note_shader_caches(&l);
            let (go, stay) = o.sorted_shader_caches(&l, true);
            assert_eq!((go.len(), stay.len()), if were_there { (0, 1) } else { (1, 0) });
        }
    }

    #[test]
    fn the_file_of_the_preferences_goes_once_it_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let o = outside(&home);
        o.remove_preferences_file();
        let save = |all: plist::Dictionary, file: &Path| plist::Value::Dictionary(all).to_file_binary(file).unwrap();
        let file = write(o.library.join("Preferences/local.opencross.app.plist"), "");
        let theirs = write(o.library.join("Preferences/local.opencross.app2.plist"), "x");
        save(
            [("showsDetails".to_owned(), plist::Value::from(true))]
                .into_iter()
                .collect(),
            &file,
        );
        thread::scope(|t| {
            t.spawn(|| {
                thread::sleep(Duration::from_millis(300));
                assert!(file.is_file());
                save(plist::Dictionary::new(), &file);
            });
            o.remove_preferences_file();
        });
        assert!(!file.exists() && theirs.is_file());
    }

    /// The windows note their sizes when they close, some time after everything was forgotten.
    #[test]
    fn preferences_that_come_later_are_forgotten_too() {
        struct Late {
            file: PathBuf,
            looks: Mutex<u32>,
        }
        impl Preferences for Late {
            fn clear(&self) -> Result<bool> {
                let mut looks = self.looks.lock().unwrap();
                *looks += 1;
                let come_now = *looks == 5;
                if come_now {
                    write(self.file.clone(), "sizes");
                } else if *looks == 8 {
                    plist::Value::Dictionary(plist::Dictionary::new())
                        .to_file_binary(&self.file)
                        .unwrap();
                }
                Ok(come_now)
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let file = home.join("Library/Preferences/local.opencross.app.plist");
        let o = Outside {
            preferences: Box::new(Late {
                file: file.clone(),
                looks: Mutex::new(0),
            }),
            ..outside(&home)
        };
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        o.remove_preferences_file();
        assert!(!file.exists());
    }

    /// Among the caches of this account are some that macOS shows to nobody.
    #[test]
    fn what_nobody_may_look_at_hides_nothing_of_ours() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let o = outside(&home);
        write(o.caches.join("local.opencross.app/x"), "x");
        let allow = |mode| fs::set_permissions(&o.caches, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o400);
        let found = o.own_caches();
        allow(0o700);
        assert_eq!(found, [o.caches.join("local.opencross.app")]);
    }

    /// The tests run without the bundle of the app, and must never find the places of the person.
    #[test]
    fn a_process_that_is_not_the_app_has_no_such_places() {
        assert!(Outside::of_this_app(Path::new("/Users/nobody")).is_none());
    }
}
