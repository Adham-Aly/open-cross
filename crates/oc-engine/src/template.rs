//! A clean tree that every new bottle is cloned from.

use crate::{
    Mach9, STOP_LIMIT, check, io_error,
    plan::Place,
    registry,
    setup::{TEMPLATE_SPACE, or_disk_full},
    work_folder,
};
use oc_bottles::safe_fs;
use oc_model::*;
use std::{fs, path::Path, time::Duration};

const STEPS: u64 = 6;
const LIMIT: Duration = Duration::from_secs(600);

impl Mach9 {
    /// Everything happens in `work/`; `dest` appears complete or not at all.
    pub(crate) fn build_template(&self, dest: &Path, p: &dyn Progress, c: &CancelToken) -> Result<()> {
        if fs::symlink_metadata(dest).is_ok() {
            return Err(OcError::new(
                Code::Internal,
                format!("{} is there already", dest.display()),
            ));
        }
        // A fixed name, so that the next call finds what an interrupted one left, running or not.
        let folder = work_folder(&self.layout)?.join(format!("template-{}", self.id.0));
        self.remove_template_work(&folder)?;
        let place = check::empty_place(&folder, self.release)?;
        let built = self.fill_template(&place, p, c);
        // Also after a failure: nothing may run in a folder that is about to go.
        let stopped = self.stop_saved(&place.tree, STOP_LIMIT);
        if let Err(e) = built.and(stopped) {
            let e = or_disk_full(e, &folder, TEMPLATE_SPACE);
            if let Err(left) = self.remove_template_work(&folder) {
                tracing::warn!(error = %left, "a failed template stays until the next try");
            }
            return Err(e);
        }
        // Nothing is ever started in a template.
        forget_server(&place.tree);
        let parent = dest.parent().unwrap_or(dest);
        fs::create_dir_all(parent).map_err(|e| io_error("creating the engine folder", e))?;
        fs::rename(&place.tree, dest).map_err(|e| io_error("moving the template into place", e))?;
        self.remove_template_work(&folder)
    }

    /// Is it there, with everything that a new bottle needs? A clean-up may have taken parts of it.
    pub(crate) fn has_template(&self) -> bool {
        self.check_tree(&self.layout.template(&self.id))
            .inspect_err(|e| tracing::info!(reason = %e, "the template has to be built"))
            .is_ok()
    }

    /// Builds the template of this engine, in the place of one that is damaged.
    pub(crate) fn replace_template(&self, p: &dyn Progress, c: &CancelToken) -> Result<()> {
        let template = self.layout.template(&self.id);
        safe_fs::remove_tree(&template)?;
        self.build_template(&template, p, c)
    }

    fn remove_template_work(&self, folder: &Path) -> Result<()> {
        let tree = folder.join("tree");
        self.stop(&tree, STOP_LIMIT)?;
        if safe_fs::exists(&tree) {
            forget_server(&tree);
        }
        safe_fs::remove_tree(folder)
    }

    fn fill_template(&self, place: &Place<'_>, p: &dyn Progress, c: &CancelToken) -> Result<()> {
        let drive_c = place.tree.join("drive_c");
        let step = |n| p.report(Step::Preparing, n, Some(STEPS));
        let run = |exit, command: &[&str]| {
            let plan = self.plan(place, command.iter().map(|&a| a.into()).collect(), drive_c.clone())?;
            self.expect(&plan, exit, LIMIT, c)
        };
        step(0);
        run(0, &[r"C:\windows\system32\wineboot.exe", "-i"])?;
        for (n, package) in (1..).zip(self.release.gecko.packages()) {
            step(n);
            let file = self.layout.archive(&package.sha256, &package.file_name);
            if !file.exists() && !self.official {
                continue;
            }
            let inside = drive_c.join("opencross").join(&package.file_name);
            safe_fs::copy_in(&file, &inside)?;
            let path = format!(r"C:\opencross\{}", package.file_name);
            run(0, &[r"C:\windows\system32\msiexec.exe", "/i", &path, "/quiet"])?;
            safe_fs::remove_tree(&inside)?;
        }
        step(3);
        self.set_values(place, &registry::owner(), c)?;
        // Saves what was written so far: `furnish` needs a stopped tree.
        self.stop_saved(&place.tree, STOP_LIMIT)?;
        self.furnish(place, &[], false, c)?;
        step(4);
        run(3, &[r"C:\windows\syswow64\cmd.exe", "/c", "exit 3"])?;
        step(5);
        run(5, &[r"C:\windows\system32\cmd.exe", "/c", "exit 5"])?;
        self.stop_saved(&place.tree, STOP_LIMIT)?;
        self.check_tree(&place.tree)?;
        step(STEPS);
        Ok(())
    }

    /// Looks for what every new tree must have. Starts nothing.
    pub(crate) fn check_tree(&self, tree: &Path) -> Result<()> {
        const PARTS: [&str; 12] = [
            "system.reg",
            "user.reg",
            "userdef.reg",
            "dosdevices/c:",
            // Leads to the engine.
            "drive_c/windows/mono/mono-2.0",
            "drive_c/windows/system32/kernel32.dll",
            "drive_c/windows/system32/cmd.exe",
            "drive_c/windows/system32/reg.exe",
            "drive_c/windows/syswow64/kernel32.dll",
            "drive_c/windows/syswow64/cmd.exe",
            "drive_c/users/user",
            "drive_c/opencross/home/tmp",
        ];
        /// Without these no program finds its folders, no service starts, no installer knows a name, and no web page opens.
        const KEYS: [&str; 3] = [
            "\n\"ProgramFilesDir\"=",
            "\n\"RegisteredOwner\"=\"User\"",
            r"[System\\ControlSet001\\Services\\RpcSs]",
        ];
        let missing = PARTS.iter().find(|part| !tree.join(part).exists());
        let missing = match missing {
            // An engine for tests has its own small registry.
            None if self.official => {
                let registry = safe_fs::read(&tree.join("system.reg"), registry::LIMIT)?;
                let registry = String::from_utf8_lossy(&registry);
                let version = &self.release.gecko.version;
                let web = ["", r"Wow6432Node\\"].map(|part| format!(r"[Software\\{part}Wine\\MSHTML\\{version}]"));
                let keys = KEYS.map(str::to_owned).into_iter().chain(web);
                keys.into_iter().find(|key| !registry.contains(key))
            }
            missing => missing.map(|part| (*part).to_owned()),
        };
        match missing {
            None => Ok(()),
            Some(part) => Err(OcError::new(
                Code::Internal,
                format!("{} has no {part}", tree.display()),
            )),
        }
    }
}

/// The engine's server leaves a folder outside of ours, and nobody but the tree tells which.
fn forget_server(tree: &Path) {
    if let Err(e) = oc_sandbox::forget_server(tree) {
        tracing::warn!("the folder of the server stays: {e}");
    }
}
