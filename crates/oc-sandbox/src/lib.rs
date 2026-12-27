//! The sandbox every Windows program runs in.
//!
//! `profile.sb` is the whole policy. This file fills in its paths, checks them, and turns it on. Every value reaches
//! the profile as a parameter, so no name of a file can change a rule. Any doubt is an error: the caller then starts
//! nothing.

use oc_model::*;
use std::{
    ffi::{CStr, CString, OsStr, c_char, c_int},
    fmt::Write,
    fs, io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr,
};

const PROFILE: &str = include_str!("profile.sb");
/// Programs that talk to each other on this Mac still can.
const WITHOUT_INTERNET: &str =
    "(deny network-outbound (remote ip)) (allow network-outbound (remote ip \"localhost:*\"))\n";

/// Turns the sandbox on for the calling process, for good.
///
/// The process keeps files it has already open, so the caller opens nothing that a Windows program must not have.
/// A shared folder that is gone, for example with its disk, or that has become a link, is left out: the program works
/// without it. Everything else in `spec` must be there.
pub fn apply(spec: &SandboxSpec) -> Result<()> {
    let profile = Profile::new(spec)?;
    let mut text = PROFILE
        .replace(";@FOLDERS@", &profile.folders)
        .replace(";@FIXED@", &profile.fixed)
        .replace(";@LOADER@", &profile.loader);
    if offline().is_some() {
        text.push_str(WITHOUT_INTERNET);
    }
    let text = c_string(text)?;
    let mut parameters = Vec::with_capacity(profile.parameters.len() * 2);
    for (name, value) in &profile.parameters {
        parameters.push(c_string(name.as_str())?);
        parameters.push(c_string(value.as_os_str().as_bytes())?);
    }
    let pointers: Vec<_> = parameters
        .iter()
        .map(|text| text.as_ptr())
        .chain([ptr::null()])
        .collect();
    let mut message: *mut c_char = ptr::null_mut();
    // SAFETY: the profile and all parameters are strings that outlive the call, and the list ends with a null pointer.
    let status = unsafe { sandbox_init_with_parameters(text.as_ptr(), 0, pointers.as_ptr(), &mut message) };
    if status != 0 {
        return Err(failed(format!("macOS refused the sandbox: {}", take_message(message))));
    }
    // The call is not public. Should it ever report success without protecting anything, nothing may start.
    if !is_protected(&profile.tree) {
        return Err(failed("the sandbox is on but does not protect"));
    }
    Ok(())
}

/// Is this process shut off from the Mac, but not from its tree?
fn is_protected(tree: &Path) -> bool {
    let me = std::process::id() as i32;
    !check_read(me, c"/Users") && may_read(me, tree)
}

/// May process `pid` read `path`? False when the process or the file does not exist. True for a process without a
/// sandbox.
pub fn may_read(pid: i32, path: &Path) -> bool {
    let Ok(path) = fs::canonicalize(path) else { return false };
    CString::new(path.into_os_string().into_encoded_bytes()).is_ok_and(|path| check_read(pid, &path))
}

/// What `spec` adds to the text of the profile.
struct Profile {
    tree: PathBuf,
    parameters: Vec<(String, PathBuf)>,
    /// Rules that open the shared folders.
    folders: String,
    /// Rules that keep the shared folders from being replaced.
    fixed: String,
    /// The rule that lets the engine start programs from the face.
    loader: String,
}

impl Profile {
    fn new(spec: &SandboxSpec) -> Result<Self> {
        let engine = root(&spec.engine)?;
        let tree = root(&spec.tree)?;
        let rules = root(&spec.rules)?;
        let helper = root(&spec.helper)?;
        let requests = root(&spec.requests)?;
        let faces = spec.faces.as_deref().map(root_to_be).transpose()?;
        if tree.starts_with(&engine) {
            return Err(failed(format!("{} is inside the engine", tree.display())));
        }

        let mut shared = Vec::new();
        for (paths, writable) in [(&spec.read_only, false), (&spec.read_write, true)] {
            for path in paths {
                if !path.is_absolute() {
                    return Err(failed(format!("{} is not a full path", path.display())));
                }
                let Ok(path) = root(path) else { continue };
                if let Some(ours) = [&engine, &tree, &rules, &helper, &requests]
                    .into_iter()
                    .chain(&faces)
                    .find(|p| p.starts_with(&path))
                {
                    return Err(failed(format!(
                        "the shared folder {} contains {}",
                        path.display(),
                        ours.display()
                    )));
                }
                shared.push((path, writable));
            }
        }
        // The last rule wins, so a folder inside another one keeps its own rule. Of two equal ones the writable stays last.
        shared.sort_by_key(|(path, _)| path.components().count());

        let (mut folders, mut fixed) = (String::new(), String::new());
        let mut shared_parameters = Vec::new();
        for (i, (path, writable)) in shared.into_iter().enumerate() {
            let place = format!("(subpath (param \"SHARED{i}\"))");
            let rule = if writable {
                format!("(use {place})")
            } else {
                format!("(freeze {place}) (read {place})")
            };
            let _ = writeln!(folders, "{rule} (look (path-ancestors (param \"SHARED{i}\")))");
            let _ = writeln!(
                fixed,
                "(deny file-write-unlink (literal (param \"SHARED{i}\")) (path-ancestors (param \"SHARED{i}\")))"
            );
            shared_parameters.push((format!("SHARED{i}"), path));
        }
        if let Some(launcher) = &spec.launcher {
            let _ = writeln!(folders, "(look (literal (param \"LAUNCHER\")))");
            shared_parameters.push(("LAUNCHER".into(), root(launcher)?));
        }
        let mut loader = String::new();
        if let Some(faces) = faces {
            // macOS lists the whole folder for the name, and asks for a pass to it so that the Dock can show the icon. The
            // engine finds its own files along the way.
            let _ = writeln!(
                folders,
                "(look (path-ancestors (param \"FACES\"))) (freeze (subpath (param \"FACES\"))) \
                 (read (subpath (param \"FACES\"))) (allow file-issue-extension (subpath (param \"FACES\")))"
            );
            // One file, and only when it is in there: a true copy of the engine's own. Otherwise it is a link to that.
            let start = spec.loader.as_deref().and_then(|l| l.canonicalize().ok());
            if let Some(start) = start.filter(|start| start.starts_with(&faces)) {
                loader.push_str("(allow process-exec* (literal (param \"LOADER\")))");
                shared_parameters.push(("LOADER".into(), start));
            }
            shared_parameters.push(("FACES".into(), faces));
        }

        let server = Server::of(&tree)?;
        let caches = user_cache_folder()?;
        let mut parameters: Vec<_> = [
            ("ENGINE", engine),
            ("TREE", tree.clone()),
            ("RULES", rules),
            ("HELPER", helper),
            ("REQUESTS", requests),
            ("CACHE", caches.join(SHADER_CACHES[0])),
            ("METAL_CACHE", caches.join(SHADER_CACHES[1])),
            ("SERVER_BASE", server.base),
            ("SERVER_DIR", server.folder),
            ("SERVER_NAME", server.name.into()),
            ("MSYNC_NAME", server.msync.into()),
        ]
        .map(|(name, value)| (name.to_owned(), value))
        .into();
        parameters.append(&mut shared_parameters);
        Ok(Self {
            tree,
            parameters,
            folders,
            fixed,
            loader,
        })
    }
}

/// Where Wine's server of one tree is reached.
struct Server {
    base: PathBuf,
    folder: PathBuf,
    name: String,
    msync: String,
}

impl Server {
    fn of(tree: &Path) -> Result<Self> {
        let of_tree = fs::metadata(tree).map_err(|e| failed(format!("{}: {e}", tree.display())))?;
        let (device, inode) = (of_tree.dev(), of_tree.ino());
        let user = rustix::process::getuid().as_raw();
        let base = PathBuf::from(format!("/private/tmp/.wine-{user}"));
        Ok(Self {
            folder: base.join(format!("server-{device:x}-{inode:x}")),
            base,
            name: format!("/tmp/.wine-{user}/server-{device:x}-{inode:x}"),
            msync: format!("wine-{device:x}-{inode:x}-msync"),
        })
    }
}

/// Removes the folder that the engine's server of this tree leaves behind. To be called before the tree is deleted, when its
/// server has ended and none can start: afterwards a new tree may get the same number, and with it the same folder.
pub fn forget_server(tree: &Path) -> Result<()> {
    let folder = Server::of(tree)?.folder;
    let gone = |done: io::Result<()>| match done {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(failed(format!("{}: {e}", folder.display()))),
        _ => Ok(()),
    };
    if !fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
        return Ok(());
    }
    // Only what the server makes. With anything else in it the folder stays.
    for name in ["socket", "lock"] {
        gone(fs::remove_file(folder.join(name)))?;
    }
    gone(fs::remove_dir(&folder))
}

/// The real path of something a rule is about. A link in its place is refused, never followed: a Windows program could
/// have put it there to open what it points to.
fn root(path: &Path) -> Result<PathBuf> {
    let error = |e| failed(format!("{}: {e}", path.display()));
    if !path.is_absolute() {
        return Err(failed(format!("{} is not a full path", path.display())));
    }
    // `components` drops a slash or dot at the end, which would make macOS look behind the link.
    let path: PathBuf = path.components().collect();
    if fs::symlink_metadata(&path).map_err(error)?.is_symlink() {
        return Err(failed(format!("{} is a link", path.display())));
    }
    fs::canonicalize(&path).map_err(error)
}

/// The same for something that may be made later, inside a folder that is there.
fn root_to_be(path: &Path) -> Result<PathBuf> {
    match (path.symlink_metadata(), path.parent(), path.file_name()) {
        (Err(e), Some(parent), Some(name)) if e.kind() == io::ErrorKind::NotFound => Ok(root(parent)?.join(name)),
        _ => root(path),
    }
}

/// In `user_cache_folder`: where the engine and macOS keep the shaders of Windows programs. The names are the engine's, so any
/// other app with the same engine uses these as well.
pub const SHADER_CACHES: [&str; 2] = ["app.mach9", "app.mach9.loader"];

/// `/private/var/folders/…/C`: where macOS keeps caches of this user's programs.
pub fn user_cache_folder() -> Result<PathBuf> {
    let mut buffer = [0u8; libc::PATH_MAX as usize];
    // SAFETY: the buffer is writable for the length given.
    let length = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_CACHE_DIR,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
        )
    };
    let path = CStr::from_bytes_until_nul(&buffer)
        .ok()
        .filter(|path| length > 0 && !path.is_empty());
    let path = path.ok_or_else(|| failed("macOS names no cache folder"))?;
    root(Path::new(OsStr::from_bytes(path.to_bytes())))
}

fn check_read(pid: i32, path: &CStr) -> bool {
    const FILTER_PATH: c_int = 1;
    const NO_REPORT: c_int = 0x4000_0000;
    // SAFETY: both texts are strings, and the filter takes exactly one, the path.
    unsafe { sandbox_check(pid, c"file-read-data".as_ptr(), FILTER_PATH | NO_REPORT, path.as_ptr()) == 0 }
}

fn c_string(text: impl Into<Vec<u8>>) -> Result<CString> {
    CString::new(text).map_err(|e| failed("a path contains a zero byte").caused_by(e))
}

fn take_message(message: *mut c_char) -> String {
    if message.is_null() {
        return io::Error::last_os_error().to_string();
    }
    // SAFETY: macOS returned this string for us to read and to give back once.
    unsafe {
        let text = CStr::from_ptr(message).to_string_lossy().into_owned();
        sandbox_free_error(message);
        text
    }
}

fn failed(detail: impl Into<String>) -> OcError {
    OcError::new(Code::SandboxFailed, detail)
}

unsafe extern "C" {
    /// `parameters`: name, value, name, value, …, null. Returns 0 on success.
    fn sandbox_init_with_parameters(
        profile: *const c_char,
        flags: u64,
        parameters: *const *const c_char,
        error: *mut *mut c_char,
    ) -> c_int;
    fn sandbox_free_error(error: *mut c_char);
    /// 0 allowed, 1 refused, -1 no such process.
    fn sandbox_check(pid: libc::pid_t, operation: *const c_char, filter: c_int, ...) -> c_int;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_server_leaves_goes_and_nothing_else() {
        let tree = tempfile::tempdir().unwrap();
        let folder = Server::of(tree.path()).unwrap().folder;
        forget_server(tree.path()).unwrap();
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("lock"), "").unwrap();
        fs::write(folder.join("other"), "").unwrap();
        forget_server(tree.path()).unwrap_err();
        assert!(folder.join("other").exists() && !folder.join("lock").exists());
        fs::remove_file(folder.join("other")).unwrap();
        forget_server(tree.path()).unwrap();
        assert!(!folder.exists());
    }

    /// `apply` must notice when macOS reports success but does nothing. The other half is every test of `tests/`.
    #[test]
    fn a_process_without_a_sandbox_is_not_protected() {
        assert!(!is_protected(Path::new(env!("CARGO_MANIFEST_DIR"))));
    }
}
