//! From a request to the work to do: which file starts it, where it lies, and what has to be copied first.

use crate::{
    How, Request, What,
    additions::Placement,
    arrivals, command,
    context::{Context, Report, io_error},
    discovery::has_extension,
    fault, runtime,
    setups::SetUpFile,
    space::needed_space,
    steam,
};
use oc_archive::{Choice, Mounted, Pick, Start};
use oc_bottles::safe_fs::real_path;
use oc_model::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

/// What is known before anything is unpacked.
pub(crate) struct Outline {
    pub kind: JobKind,
    pub title: String,
    pub source: PathBuf,
    pub silent: bool,
    /// Bytes that have to be free.
    pub space: u64,
}

pub(crate) struct Prepared {
    pub kind: JobKind,
    pub title: String,
    pub work: Work,
    /// The folder that is `D:` while commands run.
    pub source: Option<PathBuf>,
    /// What it needs, installer or program. Empty when any will do.
    pub language: String,
    pub origin: Origin,
    /// Microsoft's installers where it came from. Those that came into the tree with it are found there.
    pub brought: Vec<PathBuf>,
    /// Detached when this is dropped.
    _disc: Option<Mounted>,
}

impl Prepared {
    /// Is it Windows commands that nobody has to answer, so that they can be run again?
    pub fn runs_by_itself(&self) -> bool {
        match &self.work {
            Work::Run { silent, .. } => *silent,
            Work::SetUp { .. } => self.origin.silent,
            Work::Add { .. } | Work::Components { .. } => true,
            Work::Place { .. } | Work::Put { .. } | Work::Complete { .. } | Work::TakeOut { .. } => false,
        }
    }
}

pub(crate) enum Work {
    /// Run an installer.
    Run {
        line: String,
        /// Where it starts, a Windows path.
        folder: String,
        silent: bool,
    },
    /// Move a staged folder into the tree.
    Place {
        staged: PathBuf,
        /// The program, below `staged`.
        start: PathBuf,
        /// How a note of its makers says to start it.
        how: Option<Start>,
    },
    /// Add a Windows component from these files, one for each of its steps.
    Add {
        runtime: oc_help::Runtime,
        files: Vec<PathBuf>,
        by: AddedBy,
    },
    /// Put files into the folder of a program.
    Put {
        files: Vec<Placement>,
        /// The program's folder, below `drive_c`.
        folder: PathBuf,
        /// Of another build: the program's own file in it, below `drive_c`.
        build: Option<PathBuf>,
        program: ProgramId,
        by: AddedBy,
    },
    /// Run those of Microsoft's installers that the program needs.
    Components {
        from: Vec<oc_inspect::Redistributable>,
        program: ProgramId,
        by: AddedBy,
    },
    /// Nothing before `installed`, which adds what a program lacks in any case.
    Complete {
        program: ProgramId,
        by: AddedBy,
    },
    TakeOut {
        additions: Vec<AdditionId>,
    },
    /// Run these one after another, for this program.
    SetUp {
        files: Vec<SetUpFile>,
        program: ProgramId,
    },
}

/// Where a program came from, for its receipt.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Origin {
    pub name: String,
    pub sha256: String,
    pub family: Option<InstallerFamily>,
    pub silent: bool,
}

/// `engine`: whose Windows a new bottle gets. `b` is the bottle, when it is there already.
pub(crate) fn outline(l: &Layout, engine: &EngineId, r: &Request, b: Option<&BottleFile>) -> Result<Outline> {
    let space = needed_space(l, engine, &r.what)?;
    let into = |program: &ProgramId, kind, source: &Path| -> Result<Outline> {
        Ok(Outline {
            kind,
            title: arrivals::program(b, *program)?.name.clone(),
            source: source.to_owned(),
            silent: true,
            space,
        })
    };
    Ok(match &r.what {
        What::File(i) | What::Program { file: i, .. } => {
            let (kind, silent) = match &i.kind {
                FileKind::Installer { family, .. } => (JobKind::Install, !r.visible && command::can_be_silent(*family)),
                FileKind::Disc { .. } => (JobKind::Install, false),
                _ => (JobKind::AddPortable, false),
            };
            Outline {
                kind,
                title: i.title.clone(),
                source: i.path.clone(),
                silent,
                space,
            }
        }
        What::Runtime { id, .. } => {
            let runtime = runtime::known(id)?;
            Outline {
                kind: JobKind::AddRuntime,
                title: runtime.name,
                source: id.into(),
                silent: true,
                space,
            }
        }
        What::Steam { local } => Outline {
            kind: JobKind::Install,
            title: steam::NAME.into(),
            source: local.clone().unwrap_or_else(|| steam::NAME.to_lowercase().into()),
            silent: !r.visible,
            space,
        },
        What::Add {
            files, program, how, ..
        } => {
            let kind = match how {
                How::Files => JobKind::AddFiles,
                How::Build => JobKind::UpdateBuild,
            };
            into(program, kind, files.first().map_or(Path::new(""), |f| f))?
        }
        What::Complete { program, .. } => into(program, JobKind::AddRuntime, Path::new(""))?,
        What::Components { file, program, .. } => into(program, JobKind::AddRuntime, file)?,
        What::SetUp { files, program } => {
            into(program, JobKind::AddRuntime, files.first().map_or(Path::new(""), |f| f))?
        }
        What::TakeOut { .. } => Outline {
            kind: JobKind::TakeOut,
            title: b.map(|b| b.name.clone()).unwrap_or_default(),
            source: PathBuf::new(),
            silent: true,
            space,
        },
    })
}

/// Downloads, unpacks and copies what is needed into `work`, and asks which program is meant when that is not clear.
pub(crate) fn prepare(cx: &Context<'_>, r: &Request, b: Option<&BottleFile>, work: &Path) -> Result<Prepared> {
    fault::point()?;
    std::fs::create_dir_all(work).map_err(|e| io_error("create", work, e))?;
    match &r.what {
        What::File(i) => Preparing {
            cx,
            i,
            work,
            visible: r.visible,
            parts: &[],
        }
        .file(),
        What::Program { file, parts } => Preparing {
            cx,
            i: file,
            work,
            visible: r.visible,
            parts,
        }
        .file(),
        What::Runtime { id, by } => {
            let runtime = runtime::known(id)?;
            let files = runtime::fetch(cx, &runtime, JobState::Planned)?;
            let title = runtime.name.clone();
            let work = Work::Add {
                runtime,
                files,
                by: *by,
            };
            Ok(Prepared::of(JobKind::AddRuntime, title, work))
        }
        What::Steam { local } => {
            let i = steam::installer(cx, local.as_deref())?;
            let mut prepared = Preparing {
                cx,
                i: &i,
                work,
                visible: r.visible,
                parts: &[],
            }
            .file()?;
            prepared.title = steam::NAME.into();
            Ok(prepared)
        }
        What::Add { .. }
        | What::Complete { .. }
        | What::Components { .. }
        | What::TakeOut { .. }
        | What::SetUp { .. } => arrivals::prepare(cx, r, b, work),
    }
}

impl Prepared {
    /// Work on a bottle that is there.
    pub fn of(kind: JobKind, title: String, work: Work) -> Self {
        Self {
            kind,
            title,
            work,
            source: None,
            language: String::new(),
            origin: Origin::default(),
            brought: Vec::new(),
            _disc: None,
        }
    }
    /// The disc stays in place until the work is done.
    pub fn keep(&mut self, disc: Mounted) {
        self._disc = Some(disc);
    }
}

/// How `start`, a program in the folder `staged`, wants to be started, when something there tells.
fn how_to_start(staged: &Path, start: &Path) -> Result<Option<Start>> {
    if let Some(noted) = oc_archive::noted_start(staged, start) {
        return Ok(Some(noted));
    }
    let project = oc_inspect::development(start)?.and_then(|d| d.work_dir);
    Ok(project
        .and_then(|folder| Some(folder.strip_prefix(staged).ok()?.to_owned()))
        .map(|work_dir| Start {
            arguments: String::new(),
            work_dir,
        }))
}

pub(crate) struct Preparing<'a> {
    pub cx: &'a Context<'a>,
    pub i: &'a Inspection,
    pub work: &'a Path,
    pub visible: bool,
    /// What a program lacks.
    pub parts: &'a [PathBuf],
}

impl Preparing<'_> {
    fn file(&self) -> Result<Prepared> {
        let i = self.i;
        match &i.kind {
            FileKind::Installer { .. } => self.installer(i, None),
            FileKind::Program(_) => {
                // The same one as when the whole folder is given.
                let meant = oc_archive::meant_program(&i.path, &self.cx.layout.home)?;
                if meant != i.path {
                    let i = &oc_inspect::inspect(&meant)?;
                    return Preparing { i, ..*self }.program_alone();
                }
                self.program_alone()
            }
            FileKind::Folder => {
                let chosen = self.pick(oc_archive::programs_to_pick(&i.path, &i.title)?)?;
                let inner = oc_inspect::inspect(&chosen)?;
                if matches!(inner.kind, FileKind::Installer { .. }) {
                    return self.installer(&inner, Some(&i.path));
                }
                let staged = self.stage(i)?;
                self.program(staged.clone(), &staged.join(below(&chosen, &i.path)?))
            }
            FileKind::Zip { .. } => {
                let staged = self.stage(i)?;
                let chosen = self.pick(oc_archive::programs_to_pick(&staged, &i.title)?)?;
                let inner = oc_inspect::inspect(&chosen)?;
                match inner.kind {
                    FileKind::Installer { .. } => self.run(&inner, staged),
                    _ => self.program(staged, &chosen),
                }
            }
            FileKind::Disc { start } => self.disc(start.as_deref()),
        }
    }

    /// Takes a program with what belongs to it.
    fn program_alone(&self) -> Result<Prepared> {
        let start = self.stage(self.i)?;
        self.program(self.staged(), &start)
    }

    fn disc(&self, start: Option<&Path>) -> Result<Prepared> {
        let i = self.i;
        let mounted = match i.path.is_dir() {
            true => None,
            false => {
                self.cx.sink.update(JobState::Planned, None, "Opening the disc");
                fault::point()?;
                Some(oc_archive::mount(&i.path, &disc_folder(self.work))?)
            }
        };
        let root = mounted.as_ref().map_or_else(|| real_path(&i.path), |m| m.path.clone());
        let chosen = match start.map(real_path).filter(|s| s.starts_with(&root) && s.is_file()) {
            Some(start) => start,
            None => self.start_of_disc(&root)?,
        };
        let inner = oc_inspect::inspect(&chosen)?;
        // The menu of a disc is an ordinary program too, but it installs.
        let has_menu = || {
            let names = std::fs::read_dir(&root).into_iter().flatten().flatten();
            names
                .map(|e| e.file_name())
                .any(|n| n.eq_ignore_ascii_case("autorun.inf"))
        };
        let mut prepared = if matches!(inner.kind, FileKind::Program(_)) && !has_menu() {
            let disc = Inspection {
                path: root,
                kind: FileKind::Disc {
                    start: Some(chosen.clone()),
                },
                ..i.clone()
            };
            let start = self.stage(&disc)?;
            self.program(self.staged(), &start)?
        } else {
            self.run(&inner, root)?
        };
        prepared._disc = mounted;
        Ok(prepared)
    }

    /// An installer that lies somewhere on the Mac. Its folder is shown to it, unless that is one where unrelated files
    /// gather, or one of ours: then it gets a folder with only what belongs to it.
    fn installer(&self, installer: &Inspection, root: Option<&Path>) -> Result<Prepared> {
        let (path, root) = self.with_its_folder(installer, root)?;
        self.run(
            &Inspection {
                path,
                ..installer.clone()
            },
            root,
        )
    }

    /// The installer and its folder, as they are or as copies.
    pub fn with_its_folder(&self, installer: &Inspection, root: Option<&Path>) -> Result<(PathBuf, PathBuf)> {
        let l = &self.cx.layout;
        let path = real_path(&installer.path);
        let root = root.map(real_path).or_else(|| path.parent().map(Path::to_owned));
        match root {
            Some(root) if self.is_at_hand(&root) || runs_where_it_is(l, &root) => Ok((path, root)),
            _ => Ok((self.stage(installer)?, self.staged())),
        }
    }

    /// Runs `installer` with `root` as `D:`.
    fn run(&self, installer: &Inspection, root: PathBuf) -> Result<Prepared> {
        let family = match installer.kind {
            FileKind::Installer { family, .. } => family,
            _ => None,
        };
        let silent = !self.visible && command::can_be_silent(family);
        let file = format!("D:\\{}", windows_path(&below(&installer.path, &root)?)?);
        let folder = match file.rsplit_once('\\') {
            Some(("D:", _)) | None => "D:\\",
            Some((folder, _)) => folder,
        };
        Ok(Prepared {
            kind: JobKind::Install,
            title: self.title(installer),
            work: Work::Run {
                line: command::installer(family, &file, silent),
                folder: folder.into(),
                silent,
            },
            source: Some(root),
            language: language(&installer.path),
            origin: self.origin(family, silent)?,
            brought: self.brought(&installer.path),
            _disc: None,
        })
    }

    /// Takes `start`, a program in the folder `staged`, as a portable program.
    fn program(&self, staged: PathBuf, start: &Path) -> Result<Prepared> {
        oc_archive::lay(self.parts, start, self.cx.cancel, &self.progress())?;
        Ok(Prepared {
            kind: JobKind::AddPortable,
            title: oc_inspect::program_title(start, &self.i.title),
            work: Work::Place {
                start: below(start, &staged)?,
                how: how_to_start(&staged, start)?,
                staged,
            },
            source: None,
            language: language(start),
            origin: self.origin(None, false)?,
            brought: self.brought(&self.i.path),
            _disc: None,
        })
    }

    /// What the installer in a zip, folder or disc says about itself is a better name than that of the archive.
    fn title(&self, inner: &Inspection) -> String {
        let version = match &inner.kind {
            FileKind::Installer {
                family: Some(InstallerFamily::Msi),
                ..
            } => return inner.title.clone(),
            FileKind::Installer { pe, .. } => pe.as_ref().map(|pe| &pe.version),
            _ => None,
        };
        version
            .and_then(oc_inspect::own_name)
            .unwrap_or_else(|| self.i.title.clone())
    }

    fn staged(&self) -> PathBuf {
        self.work.join("files")
    }

    /// Has the app unpacked it for this job before?
    fn is_at_hand(&self, path: &Path) -> bool {
        real_path(path).starts_with(real_path(self.work))
    }

    /// Microsoft's installers beside `file` or below its folder, as far as they are there without this job.
    fn brought(&self, file: &Path) -> Vec<PathBuf> {
        if self.is_at_hand(file) || !file.exists() {
            return Vec::new();
        }
        runtime::brought_with(file, &self.cx.layout.home)
            .into_iter()
            .map(|r| r.path)
            .collect()
    }

    fn stage(&self, i: &Inspection) -> Result<PathBuf> {
        fault::point()?;
        if matches!(i.kind, FileKind::Folder) && self.is_at_hand(&i.path) {
            return Ok(real_path(&i.path));
        }
        let (home, sink) = (&self.cx.layout.home, self.cx.sink);
        oc_archive::stage_locked(i, home, &self.staged(), self.cx.cancel, &self.progress(), sink)
    }

    fn progress(&self) -> Report<'_> {
        Report {
            sink: self.cx.sink,
            state: JobState::Planned,
            words: None,
        }
    }

    /// What the disc itself names, else what the person picks.
    fn start_of_disc(&self, root: &Path) -> Result<PathBuf> {
        self.pick(match oc_archive::disc_start(root)? {
            Choice::One(file) => Pick::One(file),
            Choice::Ask(files) => Pick::Ask(oc_archive::offered(&files, root, &self.i.title)),
            Choice::Components(all) => Pick::Components(all),
            Choice::None => Pick::None,
        })
    }

    fn pick(&self, pick: Pick) -> Result<PathBuf> {
        match pick {
            Pick::One(file) => Ok(file),
            Pick::Ask(programs) => {
                let chosen = self.cx.sink.ask(&programs)?;
                let chosen = chosen.into_iter().find(|f| programs.iter().any(|p| p.path == *f));
                chosen.ok_or_else(|| OcError::new(Code::Cancelled, "none of the programs was chosen"))
            }
            Pick::Components(_) => Err(OcError::new(
                Code::ComponentsOnly,
                format!("only installers of Windows components in {}", self.i.path.display()),
            )),
            Pick::None => Err(OcError::new(
                Code::NotAWindowsFile,
                format!("no Windows program in {}", self.i.path.display()),
            )),
        }
    }

    fn origin(&self, family: Option<InstallerFamily>, silent: bool) -> Result<Origin> {
        let name = self
            .i
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let sha256 = match self.i.path.is_file() {
            true => sha256(&self.i.path, self.cx.cancel)?,
            false => String::new(),
        };
        Ok(Origin {
            name,
            sha256,
            family,
            silent,
        })
    }
}

/// The language that a program needs which does not know Unicode, for `BottleFile::language`. Empty when any will do.
pub(crate) fn language(program: &Path) -> String {
    if !has_extension(program, "exe") {
        return String::new();
    }
    let needed = oc_inspect::language(program).unwrap_or_else(|e| {
        tracing::warn!("the language of {} is unknown: {e}", program.display());
        None
    });
    needed.unwrap_or_default().to_owned()
}

/// Where a disc image is mounted during a job.
/// Can this folder be shown to an installer in it, or does the installer get a folder of its own?
pub(crate) fn runs_where_it_is(l: &Layout, folder: &Path) -> bool {
    let is_ours = [&l.support, &l.launchers, &l.files]
        .iter()
        .any(|own| own.starts_with(folder) || folder.starts_with(own));
    !oc_archive::is_general_place(folder, &l.home) && !is_ours
}

pub(crate) fn disc_folder(work: &Path) -> PathBuf {
    work.join("disc")
}

fn below(path: &Path, root: &Path) -> Result<PathBuf> {
    let relative = path.strip_prefix(root).or_else(|_| path.strip_prefix(real_path(root)));
    relative.map(Path::to_owned).map_err(|_| {
        OcError::new(
            Code::Internal,
            format!("{} is not in {}", path.display(), root.display()),
        )
    })
}

/// A relative path with Windows separators. Fails for names that Windows cannot write.
pub(crate) fn windows_path(relative: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for part in relative.iter() {
        let name = part.to_str().filter(|n| {
            !n.ends_with(['.', ' ']) && !n.contains(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        });
        let name = name.ok_or_else(|| {
            let shown = part.to_string_lossy();
            OcError::new(Code::BadData, format!("Windows has no way to write the name {shown:?}")).with("file", shown)
        })?;
        parts.push(name);
    }
    Ok(parts.join("\\"))
}

fn sha256(file: &Path, cancel: &CancelToken) -> Result<String> {
    let failed = |e| io_error("read", file, e);
    let mut source = File::open(file).map_err(failed)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        cancel.check()?;
        let n = source.read(&mut buffer).map_err(failed)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_paths() {
        let path = |p: &str| windows_path(Path::new(p));
        assert_eq!(path("a b/c d.exe").unwrap(), r"a b\c d.exe");
        for bad in ["a/b.", "a:b", "a\"b.exe", "a\nb.exe", "x ", "a*"] {
            assert_eq!(path(bad).unwrap_err().code, Code::BadData, "{bad}");
        }
    }

    #[test]
    fn hashes() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("x");
        std::fs::write(&file, "abc").unwrap();
        assert_eq!(
            sha256(&file, &CancelToken::default()).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let cancelled = CancelToken::default();
        cancelled.cancel();
        assert_eq!(sha256(&file, &cancelled).unwrap_err().code, Code::Cancelled);
    }
}
