//! Where everything lies: the standard folders of a Mac, or one folder for development and tests.

use crate::failure::{cannot_open, io_error};
use oc_bottles::files;
use oc_model::*;
use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

/// Names the folder used for development. The interface and `ocx` share it.
const HOME_VARIABLE: &str = "OPENCROSS_HOME";

/// `support_dir`, else `OPENCROSS_HOME`, else the folders in the person's home. Also tells whether it is those.
pub(crate) fn choose(support_dir: Option<&Path>) -> Result<(Layout, bool)> {
    choose_from(support_dir, std::env::var_os(HOME_VARIABLE), std::env::home_dir())
}

fn choose_from(given: Option<&Path>, variable: Option<OsString>, home: Option<PathBuf>) -> Result<(Layout, bool)> {
    let variable = variable.filter(|v| !v.is_empty()).map(PathBuf::from);
    match (given.map(Path::to_path_buf).or(variable), home) {
        (Some(folder), _) => Ok((Layout::inside(&made(&folder)?), false)),
        (None, Some(home)) => Ok((standard(&home), true)),
        (None, None) => Err(OcError::new(Code::Internal, "this account has no home folder")),
    }
}

fn standard(home: &Path) -> Layout {
    let files = home.join(brand::FILES_FOLDER);
    Layout {
        support: home.join("Library/Application Support").join(brand::SUPPORT_FOLDER),
        launchers: home.join("Applications").join(brand::LAUNCHERS_FOLDER),
        steam: files.join("Games/Steam"),
        files,
        home: home.into(),
    }
}

/// The folders the settings name, all of them there and without links. Writes the settings when there are none.
pub(crate) fn settle(mut l: Layout) -> Result<Layout> {
    l.support = made(&l.support)?;
    let settings = settings(&l)?;
    l.files = made(&settings.files_dir)?;
    l.launchers = made(&settings.launchers_dir)?;
    // It may be on a disk that is not connected now.
    l.steam = made(&settings.steam_dir).unwrap_or_else(|e| {
        tracing::warn!("the folder for Steam games: {e}");
        settings.steam_dir
    });
    l.home = fs::canonicalize(&l.home).unwrap_or(l.home);
    Ok(l)
}

fn settings(l: &Layout) -> Result<Settings> {
    let path = l.settings();
    match files::read(&path) {
        Err(e) if e.code == Code::NotFound => {}
        Err(e) if e.code == Code::BadData => {
            // Better to go on with the standard folders than not to start. The file stays for whoever wants to look.
            let kept = path.with_extension("damaged.toml");
            tracing::error!(
                "{e}; using the standard folders, the file is kept as {}",
                kept.display()
            );
            fs::rename(&path, &kept).map_err(|e| io_error("rename", &path, e))?;
        }
        other => return other,
    }
    let settings = settings_of(l);
    files::write(&path, &settings)?;
    Ok(settings)
}

/// The settings that name these folders.
pub(crate) fn settings_of(l: &Layout) -> Settings {
    Settings {
        schema: 1,
        files_dir: l.files.clone(),
        launchers_dir: l.launchers.clone(),
        steam_dir: l.steam.clone(),
        engine: oc_engine::engine_id(),
    }
}

/// Creates the folder if needed and returns its real path.
pub(crate) fn made(folder: &Path) -> Result<PathBuf> {
    fs::create_dir_all(folder).map_err(|e| io_error("create", folder, e))?;
    fs::canonicalize(folder).map_err(|e| io_error("open", folder, e))
}

pub(crate) fn set_steam(l: &Layout, folder: &Path) -> Result<()> {
    let settings = Settings {
        steam_dir: folder.into(),
        ..settings(l)?
    };
    files::write(&l.settings(), &settings)
}

/// The real path of a folder the person chose to share with Windows programs, or `folder-refused` when it holds more than
/// they mean to give: our own files, all of their files, or a whole Mac.
pub(crate) fn shareable(l: &Layout, folder: &Path) -> Result<PathBuf> {
    let real = real_folder(folder)?;
    let refused = |why: &str| Err(OcError::new(Code::FolderRefused, format!("{} {why}", real.display())));
    let holds = |top: &str| Path::new(top).starts_with(&real);
    // Everything on this Mac can also be reached below `/System`.
    if real.starts_with("/System")
        || l.home.starts_with(&real)
        || real == l.home.join("Library")
        || ["/Users", "/Volumes", "/private/tmp"].into_iter().any(holds)
    {
        return refused("holds too much");
    }
    for ours in [&l.support, &l.launchers] {
        if real.starts_with(ours) || ours.starts_with(&real) {
            return refused("holds files of ours");
        }
    }
    Ok(real)
}

/// Without links, and spelled as on the disk: people may type it in any way.
fn real_folder(folder: &Path) -> Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let open = || {
        let file = fs::File::open(folder)?;
        if !file.metadata()?.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        Ok(OsString::from_vec(rustix::fs::getpath(&file)?.into_bytes()).into())
    };
    open().map_err(|e| cannot_open(folder, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(dir: &Path) -> Layout {
        settle(Layout::inside(&fs::canonicalize(dir).unwrap())).unwrap()
    }

    #[test]
    fn standard_folders_are_in_the_home() {
        let l = standard(Path::new("/Users/me"));
        assert_eq!(l.support, Path::new("/Users/me/Library/Application Support/OpenCross"));
        assert_eq!(l.files, Path::new("/Users/me/OpenCross"));
        assert_eq!(l.launchers, Path::new("/Users/me/Applications/OpenCross Apps"));
        assert_eq!(l.steam, Path::new("/Users/me/OpenCross/Games/Steam"));
    }

    #[test]
    fn only_the_persons_own_folders_are_the_standard_ones() {
        let dir = tempfile::tempdir().unwrap();
        let (given, home) = (dir.path().join("given"), dir.path().join("home"));
        let standard = |given, variable: &str| {
            let (l, is_standard) = choose_from(given, Some(variable.into()), Some(home.clone())).unwrap();
            assert_eq!(is_standard, l.support.starts_with(&home));
            is_standard
        };
        assert!(standard(None, ""));
        assert!(!standard(None, given.to_str().unwrap()));
        assert!(!standard(Some(&given), ""));
        assert!(!standard(Some(&given), "/elsewhere"));
    }

    #[test]
    fn settings_are_written_once_and_then_followed() {
        let dir = tempfile::tempdir().unwrap();
        let l = layout(dir.path());
        assert!(l.settings().is_file() && l.launchers.is_dir());
        let games = dir.path().join("disk/Games");
        set_steam(&l, &games).unwrap();
        assert_eq!(layout(dir.path()).steam, fs::canonicalize(games).unwrap());
    }

    #[test]
    fn damaged_settings_do_not_keep_the_app_from_starting() {
        let dir = tempfile::tempdir().unwrap();
        let l = layout(dir.path());
        fs::write(l.settings(), "schema = [").unwrap();
        assert_eq!(layout(dir.path()), l);
        assert_eq!(
            fs::read_to_string(l.settings().with_extension("damaged.toml")).unwrap(),
            "schema = ["
        );
    }

    #[test]
    fn a_steam_folder_on_a_missing_disk_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let l = layout(dir.path());
        set_steam(&l, Path::new("/Volumes/Not There/Games")).unwrap();
        assert_eq!(layout(dir.path()).steam, Path::new("/Volumes/Not There/Games"));
    }

    #[test]
    fn refuses_what_holds_too_much() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = layout(dir.path());
        l.home = fs::canonicalize(dir.path()).unwrap().join("Users/me");
        for folder in ["Users/me/Library/Mail", "Users/me/Music", "other"] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        std::os::unix::fs::symlink(&l.support, dir.path().join("link")).unwrap();
        let code = |folder: &Path| shareable(&l, folder).map_err(|e| e.code);
        let inside = |name: &str| code(&dir.path().join(name));
        for folder in [
            "/",
            "/Users",
            "/Volumes",
            "/users",
            "/System/Volumes/Data",
            "/tmp",
            "/private",
        ] {
            assert_eq!(code(Path::new(folder)), Err(Code::FolderRefused), "{folder}");
        }
        for folder in [
            ".",
            "Users",
            "Users/me",
            "Users/ME",
            "Users/me/Library",
            "support",
            "launchers",
            "link",
        ] {
            assert_eq!(inside(folder), Err(Code::FolderRefused), "{folder}");
        }
        assert_eq!(inside("missing"), Err(Code::NotFound));
        assert_eq!(code(&l.settings()), Err(Code::NotFound));
        assert!(inside("other").is_ok());
        assert_eq!(inside("users/me/MUSIC").unwrap(), l.home.join("Music"));
    }
}
