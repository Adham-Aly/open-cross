//! What it takes to start one engine process: arguments, the complete environment and the sandbox.

use crate::{Mach9, language, paths, text};
use oc_model::*;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// `err:` lines, crashes, missing DLLs and the messages that programs show are what we read; the rest only fills the log. Many
/// a program says in a message why it gives up, and its window is gone before anybody has read it.
const DEBUG: &str = "fixme-all,trace+msgbox,-dbghelp_msc,-dbghelp_dwarf,-dbghelp_pdb,-dbghelp_macho";

/// Programs of the engine that nobody may start; the rules cannot say this. One would put menus into the Mac's folders. The
/// other does nothing and reports success to everything: an installer that asks it whether its program is running hears "yes"
/// and gives up. Without it, installers use their other ways.
const NOT_STARTED: &str = "winemenubuilder.exe,powershell.exe=d";

/// The home folder has to be on a drive, or the emulator makes one up in the working directory.
pub(crate) const HOME: &str = "drive_c/opencross/home";

/// Where processes run and what they may reach. All of a session must agree on it: the first one decides for the server.
pub(crate) struct Place<'a> {
    pub tree: PathBuf,
    pub rules: PathBuf,
    pub requests: PathBuf,
    pub faces: Option<PathBuf>,
    pub language: &'a str,
    pub fast_sync: bool,
    pub read_only: Vec<PathBuf>,
    pub read_write: Vec<PathBuf>,
}

/// The engine's usual Direct3D. The engine looks here for what the graphics chosen for a program lack, and that is Direct3D 12
/// with Compatible: every Windows 10 has a `d3d12.dll`, and games such as those made with Unity 6 end when there is none.
/// What it may do then is up to the rules.
const USUAL_DIRECT3D: &str = "lib/wine/dxgi/dxmt";

impl Mach9 {
    pub(crate) fn plan(&self, place: &Place<'_>, args: Vec<String>, cwd: PathBuf) -> Result<LaunchPlan> {
        self.require_files()?;
        if !place.tree.is_dir() {
            return Err(OcError::new(
                Code::NotFound,
                format!("{} is missing", place.tree.display()),
            ));
        }
        let home = place.tree.join(HOME);
        let tree = text(&place.tree)?;
        let own = self.release.env.iter();
        let own = own.map(|(name, value)| (name.clone(), value.replace("{tree}", &tree)));
        let mut env: BTreeMap<_, _> = own.collect();
        let mut set = |name: &str, value: String| env.insert(name.to_owned(), value);
        set("PATH", "/usr/bin:/bin".into());
        set("LANG", language::lang(place.language));
        set("USER", "user".into());
        set("LOGNAME", "user".into());
        set("HOME", text(&home)?);
        set("CFFIXED_USER_HOME", text(&home)?);
        set("TMPDIR", text(&home)? + "/tmp/");
        set("WINEPREFIX", tree);
        set("WINEMSYNC", if place.fast_sync { "1" } else { "0" }.into());
        set("WINEDEBUG", DEBUG.into());
        set("WINEDLLOVERRIDES", NOT_STARTED.into());
        set(compatdb_core::FILE_ENV_VAR, text(&place.rules)?);
        set("OPENCROSS_REQUESTS", text(&place.requests)?);
        Ok(LaunchPlan {
            program: self.wine(),
            args,
            env,
            cwd,
            sandbox: SandboxSpec {
                engine: self.wine_folder(),
                tree: place.tree.clone(),
                rules: place.rules.clone(),
                helper: self.layout.helper(),
                requests: place.requests.clone(),
                read_only: place.read_only.clone(),
                read_write: place.read_write.clone(),
                launcher: None,
                faces: place.faces.clone(),
                loader: None,
            },
        })
    }

    /// Not for making the template: the files there are made after what is found.
    fn plan_with_direct3d(&self, place: &Place<'_>, args: Vec<String>, cwd: PathBuf) -> Result<LaunchPlan> {
        let mut plan = self.plan(place, args, cwd)?;
        let folder = text(&self.wine_folder().join(USUAL_DIRECT3D))?;
        plan.env.insert("WINEDLLPATH".into(), folder);
        Ok(plan)
    }

    pub(crate) fn place<'a>(&self, b: &'a BottleFile, tree: u32, read_only: &[PathBuf]) -> Place<'a> {
        let l = &self.layout;
        let (read_write, shared): (Vec<_>, Vec<_>) = paths::drives(b, l).into_iter().partition(|d| d.writable);
        let mut read_write: Vec<_> = read_write.into_iter().map(|d| d.path).collect();
        // Without it only the links in the user folder lead nowhere: no reason to refuse the start.
        match paths::real_folder(&l.program_files(&b.files_folder)) {
            Some(files) => read_write.push(files),
            None => tracing::warn!(bottle = %b.id, "the files folder is missing"),
        }
        Place {
            tree: l.tree(b.id, tree),
            rules: l.rules(b.id),
            requests: l.requests(b.id),
            faces: Some(l.faces(b.id)),
            language: &b.language,
            fast_sync: b.fast_sync,
            read_only: shared
                .into_iter()
                .map(|d| d.path)
                .chain(read_only.iter().cloned())
                .collect(),
            read_write,
        }
    }

    pub(crate) fn command_plan(
        &self,
        b: &BottleFile,
        tree: u32,
        command: &[String],
        read_only: &[PathBuf],
    ) -> Result<LaunchPlan> {
        let place = self.place(b, tree, read_only);
        let cwd = place.tree.join("drive_c");
        self.plan_with_direct3d(&place, command.to_vec(), cwd)
    }

    pub(crate) fn program_plan(&self, req: &LaunchRequest<'_>) -> Result<LaunchPlan> {
        let (b, tree) = (req.bottle, req.bottle.live_tree);
        let mut extra = req.extra_args.clone();
        let (program, windows) = match &req.program.target {
            Target::Windows { path } => (req.program, path),
            Target::SteamGame { app_id } => {
                extra.splice(..0, ["-applaunch".into(), app_id.to_string()]);
                steam(b).ok_or_else(|| OcError::new(Code::SteamNotInstalled, "this bottle has no steam.exe"))?
            }
        };
        let l = &self.layout;
        let file = paths::to_mac(b, l, tree, windows)
            .filter(|file| file.is_file())
            .ok_or_else(|| {
                OcError::new(Code::NotFound, format!("{windows} is missing in tree {tree}")).with("name", &program.name)
            })?;
        let place = self.place(b, tree, &[]);
        let drive_c = place.tree.join("drive_c");
        let on_a_drive = |folder: &PathBuf| {
            folder.is_dir()
                && (folder.starts_with(&drive_c) || paths::drives(b, l).iter().any(|d| folder.starts_with(&d.path)))
        };
        let cwd = Some(program.work_dir.as_str())
            .filter(|dir| !dir.is_empty())
            .and_then(|dir| paths::to_mac(b, l, tree, dir))
            .filter(on_a_drive)
            .or_else(|| file.parent().map(Path::to_owned).filter(on_a_drive))
            .unwrap_or_else(|| drive_c.clone());
        let mut args = Vec::new();
        if program.class == ProgramClass::Console {
            // Without a console of its own, nobody would see what it says. This one ends with the program's exit code.
            args.push(r"C:\windows\system32\wineconsole.exe".into());
        }
        args.push(windows.clone());
        args.extend(program.args.iter().cloned());
        args.extend(extra);
        let mut plan = self.plan_with_direct3d(&place, args, cwd)?;
        if let Some(pid) = req.linger_pid {
            plan.env.insert(compatdb_core::APP_PID_VAR.into(), pid.to_string());
        }
        Ok(plan)
    }
}

/// Steam itself, which starts its games.
pub(crate) fn steam(b: &BottleFile) -> Option<(&ProgramEntry, &String)> {
    b.programs.iter().find_map(|p| match &p.target {
        Target::Windows { path } if path.rsplit('\\').next()?.eq_ignore_ascii_case("steam.exe") => Some((p, path)),
        _ => None,
    })
}
