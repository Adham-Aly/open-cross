//! Temporary OpenCross folders, and the end of everything that was started in them.

use crate::{built_program, engine_id, fake_engine, tree};
use oc_model::*;
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

/// Everything of OpenCross in one temporary folder, with real paths. When it is dropped, all processes whose program lies in it
/// are killed, and it is deleted.
pub struct TestHome {
    pub layout: Layout,
    // In this order: first the processes end, then the folder goes.
    cleanup: Cleanup,
    _folder: TempDir,
}

impl TestHome {
    #[track_caller]
    #[expect(clippy::new_without_default, reason = "it does a lot")]
    pub fn new() -> Self {
        let folder = tempfile::Builder::new()
            .prefix("oc-")
            .tempdir()
            .expect("a temporary folder");
        let real = folder.path().canonicalize().expect("the temporary folder's real path");
        let layout = Layout::inside(&real);
        let own = [
            layout.support.join("work"),
            layout.bottles(),
            layout.jobs(),
            layout.support.join("bin"),
        ];
        for path in own.iter().chain([&layout.files, &layout.launchers, &layout.home]) {
            fs::create_dir_all(path).expect("the folders of the layout");
        }
        Self {
            layout,
            cleanup: Cleanup(real),
            _folder: folder,
        }
    }

    /// Without links, as processes are found by it.
    pub fn path(&self) -> &Path {
        &self.cleanup.0
    }

    /// Puts the fake engine and its template where the layout wants them, for [`engine_id`]. Returns the engine's folder.
    #[track_caller]
    pub fn with_fake_engine(&self) -> PathBuf {
        let id = engine_id();
        let folder = self.layout.engine(&id);
        fake_engine(&folder).expect("the fake engine");
        self.with_template();
        fs::write(self.layout.engine_ready(&id), "fake").expect("the mark of a ready engine");
        folder
    }

    /// Puts `opencross-helper` where the engine's adapter looks for it.
    #[track_caller]
    pub fn with_helper(&self) {
        let program = built_program("opencross-helper").expect("the helper");
        fs::copy(program, self.layout.helper()).expect("a copy of the helper");
    }

    /// Only the template, which is enough for the mock engine.
    #[track_caller]
    pub fn with_template(&self) {
        self.tree_at(&self.layout.template(&engine_id()));
    }

    /// Creates a stopped tree for a bottle, with nothing in it.
    #[track_caller]
    pub fn tree(&self, bottle: BottleId, number: u32) -> PathBuf {
        let path = self.layout.tree(bottle, number);
        self.tree_at(&path);
        path
    }

    #[track_caller]
    fn tree_at(&self, path: &Path) {
        tree::create(path).expect("a tree");
        fs::remove_file(path.join("dosdevices/z:")).expect("the link of drive Z:");
    }
}

/// Kills, when it is dropped, every process whose program lies in a folder, and removes what the engine's server left in `/tmp`.
struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let kill_all = || {
            let left = processes_in(&self.0);
            for &pid in &left {
                // SAFETY: a plain system call. The process was ours a moment ago.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
            left.is_empty()
        };
        let end = Instant::now() + Duration::from_secs(10);
        while !kill_all() {
            if Instant::now() > end {
                // A second panic would hide the first one.
                assert!(thread::panicking(), "the test's processes do not end");
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        remove_server_folders(&self.0);
    }
}

/// IDs of the processes whose program lies in this folder, a real path.
pub fn processes_in(folder: &Path) -> Vec<i32> {
    // SAFETY: asks for the size only.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) }.max(0) as usize;
    let mut pids = vec![0_i32; count + 64];
    let size = (pids.len() * size_of::<i32>()) as i32;
    // SAFETY: the buffer has the size that is given.
    let found = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) }.max(0) as usize;
    pids.truncate(found);
    pids.retain(|&pid| {
        let mut path = [0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: the buffer has the size that is given.
        let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
        let path = std::str::from_utf8(&path[..length.max(0) as usize]).unwrap_or_default();
        pid != std::process::id() as i32 && Path::new(path).starts_with(folder)
    });
    pids
}

fn remove_server_folders(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    if folder.join("dosdevices").is_dir() {
        if let Ok(server) = tree::server_folder(folder) {
            // The usual case is that there is none.
            let _ = fs::remove_dir_all(server);
        }
        return;
    }
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            remove_server_folders(&entry.path());
        }
    }
}
