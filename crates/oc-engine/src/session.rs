//! The session of a tree: Wine's server and every process that belongs to it.

use crate::{
    Mach9, SAVE_LIMIT, io_error,
    links::{self, Font},
    paths,
    plan::Place,
    registry::{self, Value},
};
use oc_bottles::safe_fs;
use oc_model::*;
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// What `EngineProcess::image` says for the server.
const SERVER: &str = "wineserver";
const PAUSE: Duration = Duration::from_millis(50);
/// A server that still lives so long after it was asked to go is left alone by ending its programs: then it saves and goes by
/// itself. Those would end with it anyway.
const ALONE_AFTER: Duration = Duration::from_secs(5);
/// How long killed processes may take to disappear.
const KILL_LIMIT: Duration = Duration::from_secs(5);
/// One `reg` command, the first of which also starts Wine.
const SETTING_LIMIT: Duration = Duration::from_secs(120);

impl Mach9 {
    /// The file Wine's server keeps locked while it lives. None when there is no such tree.
    fn server_lock(&self, tree: &Path) -> Result<Option<PathBuf>> {
        match fs::symlink_metadata(tree) {
            Ok(meta) if meta.is_dir() => {
                let folder = format!("server-{:x}-{:x}", meta.dev(), meta.ino());
                Ok(Some(self.server_base.join(folder).join("lock")))
            }
            Ok(_) => Err(OcError::new(
                Code::BadData,
                format!("{} is not a folder", tree.display()),
            )),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_error("looking at a tree", e)),
        }
    }

    /// Where a program of a bottle can come from: one that runs since before an update has an earlier engine.
    fn engines(&self) -> PathBuf {
        if self.official {
            self.layout.support.join("engines")
        } else {
            self.wine_folder()
        }
    }

    pub(crate) fn find_session(&self, tree: &Path) -> Result<Option<Session>> {
        let Some(lock) = self.server_lock(tree)? else {
            return Ok(None);
        };
        let Some(server_pid) = oc_proc::lock_holder(&lock)? else {
            return Ok(None);
        };
        let processes = oc_proc::processes_of(&self.engines(), tree)?;
        Ok(Some(Session { server_pid, processes }))
    }

    /// Ends every process of the tree. False when the server had to be killed, so that it could not save the registry.
    /// The server saves it and goes when it gets SIGTERM, and its programs go with it. `wineserver -k` sends SIGINT instead,
    /// which only makes it wait for the last program, and kills it without a word when that takes long.
    pub(crate) fn stop(&self, tree: &Path, limit: Duration) -> Result<bool> {
        let Some(lock) = self.server_lock(tree)? else {
            return Ok(true);
        };
        self.ask_to_go(tree, &lock, limit)?;
        Ok(!self.kill_the_rest(tree, &lock)?)
    }

    /// Waits until the server has gone, or for so long.
    fn ask_to_go(&self, tree: &Path, lock: &Path, limit: Duration) -> Result<()> {
        let begun = Instant::now();
        let alone_after = ALONE_AFTER.min(limit / 3);
        let mut asked = BTreeSet::new();
        loop {
            // Programs can write beside the lock, break it or remove it. So the server itself counts as well.
            let is_held = oc_proc::lock_holder(lock).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "the server's lock cannot be read");
                None
            });
            let processes = oc_proc::processes_of(&self.engines(), tree)?;
            let (servers, programs): (Vec<_>, Vec<_>) = processes.iter().partition(|p| p.image == SERVER);
            let waited = begun.elapsed();
            if (servers.is_empty() && is_held.is_none()) || waited >= limit {
                return Ok(());
            }
            for server in servers {
                if asked.insert(server.pid) {
                    oc_proc::kill(server, libc::SIGTERM)?;
                    // One that was halted would not hear it.
                    oc_proc::kill(server, libc::SIGCONT)?;
                }
            }
            if waited >= alone_after {
                for program in programs {
                    tracing::warn!(pid = program.pid, image = %program.image, "the server does not go; ending its programs");
                    oc_proc::kill(program, libc::SIGKILL)?;
                }
            }
            thread::sleep(PAUSE);
        }
    }

    /// Returns whether the server was among them.
    fn kill_the_rest(&self, tree: &Path, lock: &Path) -> Result<bool> {
        let mut was_server = false;
        let end = Instant::now() + KILL_LIMIT;
        loop {
            let left = oc_proc::processes_of(&self.engines(), tree)?;
            let holder = oc_proc::lock_holder(lock);
            if left.is_empty() && matches!(holder, Ok(None)) {
                return Ok(was_server);
            }
            if Instant::now() >= end {
                let names: Vec<_> = left.iter().map(|p| format!("{} ({})", p.image, p.pid)).collect();
                return Err(OcError::new(
                    Code::DidNotStop,
                    format!("still running: {}; lock: {holder:?}", names.join(", ")),
                ));
            }
            for process in &left {
                tracing::warn!(pid = process.pid, image = %process.image, "still there after the stop; killing it");
                oc_proc::kill(process, libc::SIGKILL)?;
                was_server |= process.image == SERVER;
            }
            thread::sleep(PAUSE);
        }
    }

    /// For what is only worth keeping when the registry was saved.
    pub(crate) fn stop_saved(&self, tree: &Path) -> Result<()> {
        match self.stop(tree, SAVE_LIMIT)? {
            true => Ok(()),
            false => Err(OcError::new(
                Code::Internal,
                "Wine's server had to be killed before it saved the registry",
            )),
        }
    }

    /// The links and the registry values this bottle's settings ask for.
    pub(crate) fn settle(&self, b: &BottleFile, tree: u32) -> Result<()> {
        let folder = self.layout.tree(b.id, tree);
        if self.find_session(&folder)?.is_some() {
            return Err(OcError::new(Code::BottleBusy, "settings need a stopped tree").with("name", &b.name));
        }
        let drives: Vec<_> = paths::drives(b, &self.layout)
            .into_iter()
            .map(|d| (d.letter, d.path))
            .collect();
        let place = self.place(b, tree, &[]);
        self.refresh(&place)?;
        self.furnish(&place, &drives, b.high_resolution, &CancelToken::default())
    }

    /// Windows' own files in a tree that another version of the engine made or used last. Wine does this by itself at the
    /// next start, but with a window in front of everything, and it does not notice when it was interrupted.
    fn refresh(&self, place: &Place<'_>) -> Result<()> {
        let inf = self.wine_folder().join("share/wine/wine.inf");
        let version = match fs::metadata(&inf) {
            Ok(about) => about.mtime().to_string(),
            // An engine for tests has no setup of Windows.
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(io_error("looking at wine.inf", e)),
        };
        let mark = place.tree.join(".update-timestamp");
        let begun = place.tree.join(".opencross-refresh");
        let current = match safe_fs::read(&mark, 100) {
            Ok(text) => String::from_utf8_lossy(&text).trim() == version,
            Err(e) if e.code == Code::NotFound => false,
            Err(e) => return Err(e),
        };
        if current && fs::symlink_metadata(&begun).is_err() {
            return Ok(());
        }
        tracing::info!(tree = %place.tree.display(), "another version of the engine used this tree; refreshing it");
        if fs::symlink_metadata(&begun).is_err() {
            safe_fs::create(&begun)?;
        }
        // Wine's own start does the work when this is gone. Asking for it with `-u` does all of it twice.
        safe_fs::remove(&mark)?;
        // They still lead to the earlier engine, where the sandbox lets nobody read. Without its Mono, Wine asks whether to
        // install one, and waits for an answer that nobody can give.
        links::link_mono(&place.tree, &self.mono()?)?;
        links::link_fonts(&place.tree, &self.fonts())?;
        // Without a display, as for the template.
        let rules = tempfile::NamedTempFile::new_in(crate::work_folder(&self.layout)?)
            .map_err(|e| io_error("creating the rules", e))?;
        fs::write(rules.path(), crate::rules::template_text(self.release)?)
            .map_err(|e| io_error("writing the rules", e))?;
        let hidden = Place {
            tree: place.tree.clone(),
            rules: rules.path().to_owned(),
            requests: place.requests.clone(),
            faces: place.faces.clone(),
            language: place.language,
            fast_sync: place.fast_sync,
            read_only: place.read_only.clone(),
            read_write: place.read_write.clone(),
        };
        let command = [r"C:\windows\system32\wineboot.exe", "-i"].map(str::to_owned).into();
        let plan = self.plan(&hidden, command, place.tree.join("drive_c"))?;
        let done = self.expect(&plan, 0, Duration::from_secs(600), &CancelToken::default());
        let stopped = self.stop_saved(&place.tree);
        done.and(stopped)?;
        safe_fs::remove(&begun)
    }

    /// Links and registry values of a stopped tree. Wine runs only when a value differs, and has stopped again after that.
    pub(crate) fn furnish(
        &self,
        place: &Place<'_>,
        drives: &[(char, PathBuf)],
        high_resolution: bool,
        c: &CancelToken,
    ) -> Result<()> {
        links::set_drives(&place.tree, drives)?;
        links::link_mono(&place.tree, &self.mono()?)?;
        links::link_fonts(&place.tree, &self.fonts())?;
        let wanted = || registry::wanted(high_resolution, &self.layout.helper());
        let missing = registry::missing(&place.tree, wanted())?;
        if missing.is_empty() && registry::lost_fonts(&place.tree)?.is_empty() {
            return Ok(());
        }
        registry::remove_damaged(&place.tree)?;
        if !missing.is_empty() {
            let written = self.set_values(place, &missing, c);
            self.stop_saved(&place.tree)?;
            written?;
        }
        // Only now: Wine notes the fonts of a new tree when the first program starts in it.
        let lost = registry::lost_fonts(&place.tree)?;
        if !lost.is_empty() {
            let written = self.set_fonts(place, &lost, c);
            self.stop_saved(&place.tree)?;
            written?;
            let left = registry::lost_fonts(&place.tree)?;
            if !left.is_empty() {
                // Only some programs mind, so it is no reason to refuse the others.
                tracing::warn!(tree = %place.tree.display(), "fonts are still on no drive: {left:?}");
            }
        }
        let left = registry::missing(&place.tree, wanted())?;
        if left.is_empty() {
            Ok(())
        } else {
            Err(OcError::new(
                Code::Internal,
                format!("the registry did not take {left:?}"),
            ))
        }
    }

    fn set_fonts(&self, place: &Place<'_>, lost: &[Font], c: &CancelToken) -> Result<()> {
        let file = place.tree.join("drive_c/opencross/fonts.reg");
        safe_fs::remove(&file)?;
        safe_fs::create(&file)?
            .write_all(registry::fonts_file(lost).as_bytes())
            .map_err(|e| io_error("writing fonts.reg", e))?;
        let command = [r"C:\windows\system32\reg.exe", "import", r"C:\opencross\fonts.reg"];
        let plan = self.plan(place, command.map(str::to_owned).into(), place.tree.join("drive_c"))?;
        let done = self.expect(&plan, 0, SETTING_LIMIT, c);
        safe_fs::remove(&file)?;
        done
    }

    pub(crate) fn set_values(&self, place: &Place<'_>, values: &[Value], c: &CancelToken) -> Result<()> {
        values.iter().try_for_each(|value| {
            let plan = self.plan(place, value.command(), place.tree.join("drive_c"))?;
            self.expect(&plan, 0, SETTING_LIMIT, c)
        })
    }
}
