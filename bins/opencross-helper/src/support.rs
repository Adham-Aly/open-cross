//! The support folder as the helper sees it: where it is, which paths follow from it, and what the helper leaves there.

use oc_bottles::{Store, files, safe_fs};
use oc_model::*;
use std::{
    ffi::{CStr, OsStr},
    fs::{self, OpenOptions, Permissions},
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

const LOG_LIMIT: u64 = 5 << 20;
/// Problems nobody has looked at.
const KEPT: usize = 10;

/// The real path of this program.
pub fn own_program() -> Result<PathBuf> {
    std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|e| OcError::new(Code::HelperMissing, "the helper cannot find itself").caused_by(e))
}

/// The helper is at `<support>/bin/opencross-helper` and trusts nothing else to find it.
pub fn folder() -> Result<PathBuf> {
    let own = own_program()?;
    match own.parent().filter(|bin| bin.ends_with("bin")).and_then(Path::parent) {
        Some(support) => Ok(support.into()),
        None => Err(OcError::new(
            Code::HelperMissing,
            format!("the helper is not in a support folder: {}", own.display()),
        )),
    }
}

pub fn layout(support: &Path) -> Result<Layout> {
    let settings: Settings = files::read(&support.join("settings.toml"))?;
    Ok(Layout {
        support: support.into(),
        files: settings.files_dir,
        launchers: settings.launchers_dir,
        steam: settings.steam_dir,
        home: home().unwrap_or_default(),
    })
}

/// 65 damaged data, 69 something missing, 71 could not start the engine, 72 sandbox failed.
pub fn exit_code(code: Code) -> u8 {
    match code {
        Code::BadData => 65,
        Code::NotFound | Code::EngineMissing | Code::HelperMissing | Code::SteamNotInstalled => 69,
        Code::SandboxFailed => 72,
        _ => 71,
    }
}

/// The error with its cause, which many texts name already.
pub fn describe(e: &OcError) -> String {
    let cause = e.source.as_ref().map(ToString::to_string).unwrap_or_default();
    if e.detail.contains(&cause) {
        e.detail.clone()
    } else {
        format!("{}: {cause}", e.detail)
    }
}

pub fn now() -> u64 {
    now_micros() / 1_000_000
}

pub fn now_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as u64)
}

/// A folder in the support folder. When that is gone, everything of ours was removed and must not come back.
fn create_folder(path: &Path) -> std::io::Result<()> {
    match fs::create_dir(path) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        done => done,
    }
}

/// Sends our own events to `logs/helper.log`. Without that file the helper still does its work.
pub fn start_log(support: &Path) {
    let path = support.join("logs/helper.log");
    let _ = create_folder(&support.join("logs"));
    if fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
        let _ = fs::rename(&path, path.with_extension("old.log"));
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = tracing_subscriber::fmt()
            .with_writer(Mutex::new(file))
            .with_target(false)
            .try_init();
    }
}

/// Leaves a problem for the app to show, and opens the app. When the app could not show it, this process does.
pub fn report(support: &Path, bottle: BottleId, program: ProgramId, error: &OcError) {
    let problem = ProblemFile {
        schema: 1,
        bottle,
        program,
        code: error.code,
        detail: describe(error),
        params: error.params.clone(),
    };
    let folder = support.join("problems");
    let path = folder.join(format!("{}.toml", uuid::Uuid::new_v4()));
    let written = create_folder(&folder)
        .map_err(|e| OcError::new(Code::Internal, "cannot create the folder").caused_by(e))
        .and_then(|()| files::write(&path, &problem));
    keep_newest(&folder);
    // A full disk, for example.
    if let Err(e) = &written {
        tracing::error!("cannot write {}: {e}", path.display());
    }
    if written.is_ok() && is_in_library(support, bottle, program) {
        show_app(support);
    } else if is_installed(support) {
        let message = message(error.code, &error.params);
        crate::mac::tell(&message.title, &message.body);
    }
}

/// The app shows problems beside programs. A Mac app that somebody copied may be there longer than its program.
pub fn is_in_library(support: &Path, bottle: BottleId, program: ProgramId) -> bool {
    layout(support)
        .and_then(|layout| Store::new(layout).load(bottle))
        .is_ok_and(|b| b.live_tree != 0 && b.programs.iter().any(|p| p.id == program))
}

/// Is this the real folder? A test or a developer's copy must never start the installed app or bother anybody.
fn is_installed(support: &Path) -> bool {
    let standard = home().map(|home| home.join("Library/Application Support").join(brand::SUPPORT_FOLDER));
    standard.and_then(|s| fs::canonicalize(s).ok()).as_deref() == Some(support)
}

/// Brings the app to the front, where it shows what went wrong.
pub fn show_app(support: &Path) {
    if !is_installed(support) {
        return;
    }
    if let Err(e) = crate::mac::open(&["-b", brand::BUNDLE_ID]) {
        tracing::error!("cannot open the app: {e}");
    }
}

fn keep_newest(folder: &Path) {
    let mut found: Vec<(SystemTime, PathBuf)> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let data = entry.metadata().ok()?;
            let path = entry.path();
            (data.is_file() && path.extension() == Some(OsStr::new("toml"))).then_some((data.modified().ok()?, path))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    for (_, path) in found.iter().skip(KEPT) {
        if let Err(e) = fs::remove_file(path) {
            tracing::warn!("cannot delete {}: {e}", path.display());
        }
    }
}

/// From the user database, not from the environment, which a test or a terminal may have changed.
fn home() -> Option<PathBuf> {
    let mut buffer = vec![0; 4096];
    // SAFETY: a struct of numbers and pointers, for which zero is valid.
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found = std::ptr::null_mut();
    // SAFETY: all places are valid, and the length is that of the buffer.
    let status = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        )
    };
    if status != 0 || found.is_null() || entry.pw_dir.is_null() {
        return None;
    }
    // SAFETY: the call succeeded, so this is a string inside `buffer`.
    let home = unsafe { CStr::from_ptr(entry.pw_dir) };
    Some(PathBuf::from(OsStr::from_bytes(home.to_bytes())))
}

const COPY_LIMIT: u64 = 64 << 20;

/// Makes `to` equal `from`, an executable file, unless it does already. It shares the space of that.
pub fn true_copy(from: &Path, to: &Path) -> Result<()> {
    let wanted = safe_fs::read(from, COPY_LIMIT)?;
    let is_same = || safe_fs::read(to, COPY_LIMIT).is_ok_and(|now| now == wanted);
    if is_same() {
        return Ok(());
    }
    safe_fs::remove(to)?;
    let failed = |why: &str| OcError::new(Code::Internal, format!("{}: {why}", to.display()));
    if !safe_fs::copy_in(from, to)? {
        return Err(failed("something else is there"));
    }
    fs::set_permissions(to, Permissions::from_mode(0o755)).map_err(|e| failed("not executable").caused_by(e))?;
    is_same().then_some(()).ok_or_else(|| failed("not a true copy"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_shows_problems_of_its_programs_only() {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings {
            schema: 1,
            files_dir: dir.path().join("files"),
            launchers_dir: dir.path().join("launchers"),
            steam_dir: dir.path().join("steam"),
            engine: oc_testkit::engine_id(),
        };
        files::write(&dir.path().join("settings.toml"), &settings).unwrap();
        let mut bottle = oc_testkit::bottle("Known");
        let program = oc_testkit::program("Known", r"C:\x.exe");
        let (id, known) = (bottle.id, program.id);
        bottle.programs.push(program);
        assert!(!is_in_library(dir.path(), id, known));
        let file = layout(dir.path()).unwrap().bottle_file(id);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        files::write(&file, &bottle).unwrap();
        assert!(is_in_library(dir.path(), id, known));
        assert!(!is_in_library(dir.path(), id, ProgramId::new()));
        bottle.live_tree = 0;
        files::write(&file, &bottle).unwrap();
        assert!(!is_in_library(dir.path(), id, known));
    }

    #[test]
    fn the_newest_problems_stay() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..14 {
            let path = dir.path().join(format!("{i}.toml"));
            let file = fs::File::create(path).unwrap();
            file.set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1000 + i))
                .unwrap();
        }
        fs::write(dir.path().join("note.txt"), "").unwrap();
        keep_newest(dir.path());
        let mut left: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        let mut expected: Vec<String> = (4..14).map(|i| format!("{i}.toml")).collect();
        expected.push("note.txt".into());
        expected.sort();
        assert_eq!(left, expected);
    }
}
