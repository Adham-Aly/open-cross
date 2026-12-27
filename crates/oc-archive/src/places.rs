//! Folders that hold a bit of everything.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Folders below home where unrelated things gather. A program found directly in one of them stands alone.
const GATHERING: [&str; 12] = [
    "Desktop",
    "Documents",
    "Downloads",
    "Library",
    "Library/Mobile Documents/com~apple~CloudDocs", // iCloud Drive
    "Library/Mobile Documents/com~apple~CloudDocs/Downloads",
    "Movies",
    "Music",
    "Pictures",
    "Public",
    "Applications",
    "../Shared",
];
/// Each folder in here is all of somebody's Dropbox, Google Drive or OneDrive.
const CLOUDS: &str = "Library/CloudStorage";

/// Downloads, Desktop, Documents, home, their parents, and the roots of volumes.
/// The other standard folders of a home, such as Music, count as well, and so do a whole iCloud Drive, Dropbox and the like.
pub fn is_general_place(folder: &Path, home: &Path) -> bool {
    let folder = real(folder);
    is_volume_root(&folder)
        || real(home).starts_with(&folder)
        || GATHERING
            .iter()
            .any(|place| real(&home.join(place)).starts_with(&folder))
        || is_cloud(&folder, &real(&home.join(CLOUDS)))
}

fn is_cloud(folder: &Path, clouds: &Path) -> bool {
    let is_whole = |folder: &Path| folder.parent() == Some(clouds);
    // Google Drive has "My Drive" inside, in the person's language.
    let is_google = |folder: &Path| {
        let name = folder.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        name.starts_with("GoogleDrive-") && is_whole(folder)
    };
    clouds.starts_with(folder) || is_whole(folder) || folder.parent().is_some_and(is_google)
}

/// Without links and in the spelling on disk, so that `/users/ME/downloads` is recognised.
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// True for `/` and for every folder where another volume is mounted.
pub(crate) fn is_volume_root(folder: &Path) -> bool {
    let Some(parent) = folder.parent() else { return true };
    match (std::fs::metadata(folder), std::fs::metadata(parent)) {
        (Ok(folder), Ok(parent)) => folder.dev() != parent.dev(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn homes_and_what_is_above_them_are_general() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("Users/me");
        for place in ["Downloads/Game", "Documents", "Projects/Tool"] {
            fs::create_dir_all(home.join(place)).unwrap();
        }
        let general = |p: &Path| is_general_place(p, &home);
        assert!(general(&home));
        assert!(general(&home.join("Downloads")));
        assert!(general(&home.join("Documents")));
        assert!(general(&home.join("Downloads/Game/..")));
        assert!(general(&dir.path().join("Users")));
        assert!(general(dir.path()));
        assert!(general(Path::new("/")));
        // Also when the place itself is not there.
        assert!(general(&home.join("Desktop")));

        assert!(!general(&home.join("Downloads/Game")));
        assert!(!general(&home.join("Projects")));
        assert!(!general(&home.join("Projects/Tool")));
    }

    #[test]
    fn whole_clouds_and_the_shared_folder_are_general() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("Users/me");
        let clouds = home.join("Library/CloudStorage");
        for place in ["Dropbox/Game", "GoogleDrive-me@example.com/Meine Ablage/Game"] {
            fs::create_dir_all(clouds.join(place)).unwrap();
        }
        fs::create_dir_all(dir.path().join("Users/Shared/Game")).unwrap();
        std::os::unix::fs::symlink(clouds.join("Dropbox"), home.join("Dropbox")).unwrap();
        let general = |p: &Path| is_general_place(p, &home);
        for place in [
            "",
            "Dropbox",
            "GoogleDrive-me@example.com",
            "GoogleDrive-me@example.com/Meine Ablage",
        ] {
            assert!(general(&clouds.join(place)), "{place}");
        }
        assert!(general(&home.join("Dropbox")) && general(&dir.path().join("Users/Shared")));
        assert!(!general(&home.join("Dropbox/Game")) && !general(&dir.path().join("Users/Shared/Game")));
        assert!(!general(&clouds.join("GoogleDrive-me@example.com/Meine Ablage/Game")));
    }

    #[test]
    fn links_and_spelling_do_not_hide_a_general_place() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("Users/me");
        fs::create_dir_all(home.join("Downloads")).unwrap();
        fs::create_dir_all(dir.path().join("Cloud/Desktop")).unwrap();
        std::os::unix::fs::symlink(home.join("Downloads"), dir.path().join("link")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("Cloud/Desktop"), home.join("Desktop")).unwrap();
        assert!(is_general_place(&dir.path().join("link"), &home));
        assert!(is_general_place(&home.join("DOWNLOADS"), &home));
        assert!(is_general_place(&dir.path().join("Cloud/Desktop"), &home));
        assert!(is_general_place(&dir.path().join("Cloud"), &home));
    }
}
