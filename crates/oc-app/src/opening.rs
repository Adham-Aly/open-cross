//! Opening programs and documents. All goes through the program's Mac app, as if it was opened in Finder.

use crate::{
    App, Core, amount,
    disk::{micros_now, written},
    failure::{cannot_open, io_error, refused},
    programs::runs_programs,
    views::path_text,
};
use oc_bottles::safe_fs;
use oc_engine::paths::to_windows;
use oc_model::*;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

/// For macOS to start a Mac app. Usually that takes less than a second.
const OPEN_LIMIT: Duration = Duration::from_secs(60);

/// Room for the log and the notes of a program, and for what Windows writes at its start.
const OPEN_SPACE: u64 = 20_000_000;

/// Opens a Mac app that we have built. The only place where the service brings anything to the screen. `behind`: the app
/// in front stays there, as work on a Mac somebody else is using needs it.
pub fn open_launcher(launcher: &Path, arguments: &[String], behind: bool) -> Result<()> {
    let mut open = Command::new("/usr/bin/open");
    if behind {
        open.arg("-g");
    }
    open.args(offline_to_open());
    // A new process each time: the helper itself brings a program forward that is open already.
    open.arg("-n").arg(launcher);
    if !arguments.is_empty() {
        open.arg("--args").args(arguments);
    }
    let done = oc_proc::run_tool(&mut open, OPEN_LIMIT).map_err(|e| io_error("run", Path::new("/usr/bin/open"), e))?;
    if done.status.success() {
        return Ok(());
    }
    let words = String::from_utf8_lossy(&done.stderr);
    Err(OcError::new(
        Code::Internal,
        format!("{}: {}: {}", launcher.display(), done.status, words.trim()),
    )
    .with("hint", "macOS could not open the program’s app."))
}

impl App {
    pub fn open_program(&self, program: &str) -> Result<()> {
        let asked = micros_now();
        self.core.with(program, |b, p| self.core.open(b, p, asked, &[]))
    }

    /// Its start does not go on, and the person waits all the same.
    pub fn keep_waiting(&self, program: &str) -> Result<()> {
        self.core.with(program, |_, p| {
            self.core.keep_waiting(p.id);
            Ok(())
        })
    }

    /// Closes it and opens it once more.
    pub fn open_again(&self, program: &str) -> Result<()> {
        self.core.with(program, |b, p| {
            self.core.stop(b)?;
            self.core.open(b, p, micros_now(), &[])
        })
    }

    /// `no-access` when the program cannot see the file: then with `copy`, or after `add_folder`.
    pub fn open_file(&self, program: &str, file: &str, copy: bool) -> Result<()> {
        let asked = micros_now();
        self.core.with(program, |b, p| {
            let file = self.core.reachable(b, Path::new(file), copy)?;
            self.core.open(b, p, asked, &["--file".into(), path_text(&file)])
        })
    }
}

/// The same name, without what Windows cannot write.
fn windows_name(name: &str) -> String {
    let odd = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
    let name = name.replace(odd, "-");
    match name.trim_end_matches(['.', ' ']) {
        "" => "Document".into(),
        name => name.into(),
    }
}

fn require_room(support: &Path) -> Result<()> {
    oc_fetch::require_space(support, OPEN_SPACE)?;
    // A full disk still counts some space as free that nobody gets.
    let probe = support.join(".room");
    let written = fs::write(&probe, vec![0; 1 << 20]);
    let _ = fs::remove_file(&probe);
    written.map_err(|e| io_error("write", &probe, e).with("need", amount::size(OPEN_SPACE)))
}

impl Core {
    /// The file under a path that the programs of the bottle can open, if need be that of a copy.
    fn reachable(&self, b: &BottleFile, chosen: &Path, copy: bool) -> Result<PathBuf> {
        // The real file: a link in a shared folder may lead out of it.
        let file = fs::canonicalize(chosen).map_err(|e| cannot_open(chosen, e))?;
        let l = &self.layout();
        let visible = to_windows(b, l, b.live_tree, &file).is_some();
        // A folder added since the programs were started reaches them only after a restart.
        let too_new = visible
            && self
                .session(b)?
                .is_some_and(|s| runs_programs(&s) && !oc_sandbox::may_read(s.server_pid, &file));
        if visible && !too_new {
            return Ok(file);
        }
        if copy {
            if !file.is_file() {
                return Err(refused(
                    "Only a single file can be opened as a copy. Let the program use the folder instead.",
                ));
            }
            let documents = l.program_files(&b.files_folder).join("Documents");
            safe_fs::create_dir_all(&documents)?;
            let name = chosen.file_name().unwrap_or(chosen.as_os_str()).to_string_lossy();
            return safe_fs::copy_in_beside(&file, &documents, &windows_name(&name));
        }
        if too_new {
            let detail = format!("the session may not read {}", file.display());
            return Err(OcError::new(Code::BottleBusy, detail));
        }
        let folder = file.parent().and_then(Path::file_name).unwrap_or_default();
        Err(
            OcError::new(Code::NoAccess, format!("no drive leads to {}", file.display()))
                .with("folder", folder.to_string_lossy()),
        )
    }

    /// `asked`: when the person wanted this, in microseconds since 1970. A stop that comes later ends it, however long it
    /// takes to start.
    pub fn open(&self, b: &BottleFile, p: &ProgramEntry, asked: u64, arguments: &[String]) -> Result<()> {
        // The helper would notice as well, but only after the interface has said "Opening…".
        drop(self.hold(b.id)?);
        // Without it the helper could not even say why nothing opens.
        require_room(&self.layout().support)?;
        self.forget_problem(p.id)?;
        // At the start of the app the background may not have come to this bottle yet.
        self.write_rules(b.id)?;
        let launcher = self.build_launcher(p.id).or_else(|e| {
            // One that cannot be renewed, as it is locked or on a read-only disk, still works.
            match oc_launchers::paths(&self.layout())?.remove(&p.id) {
                Some(old) => {
                    tracing::warn!("the Mac app stays as it was: {e}");
                    Ok(old)
                }
                None => Err(e),
            }
        })?;
        self.set_starting(p.id, true);
        // The interface offers Stop from the click on. A stop until now found nothing to forget, and the helper will obey it.
        let stop = written(&self.layout().stopping(b.id));
        if stop.is_some_and(|stop| (asked..=micros_now()).contains(&stop)) {
            self.set_starting(p.id, false);
            return Ok(());
        }
        let asked = ["--asked".into(), asked.to_string()];
        (self.opener)(&launcher, &[arguments, &asked].concat()).inspect_err(|_| self.set_starting(p.id, false))
    }
}
