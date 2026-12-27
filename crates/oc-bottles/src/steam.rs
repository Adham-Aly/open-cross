//! The folders in which Steam and its games lie. They are outside of the bottle, in a folder of the person's choice that may
//! hold anything else, also a folder that is called Steam already.
//!
//! So every Steam gets a folder that we have made for it, new and empty, and that carries a mark with the number of its
//! bottle. Whatever has no such mark is somebody else's: nothing in it is ever touched. In a folder of ours, too, only what
//! Steam makes goes, by its exact names.

use crate::{
    disk,
    failure::{At, if_there, internal},
    files,
    removing::BY_FINDER,
    safe_fs::{self, Kind},
    store::Store,
};
use oc_model::*;
use rustix::{fd::OwnedFd, fs::XattrFlags, io::Errno};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

/// In the folder of a bottle.
const RECORD: &str = "steam.toml";
/// The name of the first one in a chosen folder. The next is `Steam 2`.
const NAME: &str = "Steam";
/// An attribute of the folder, so that Steam's installer finds nothing in it. It goes along when somebody moves the folder.
/// Without it, as after a way over another kind of disk, the folder is nobody's of ours and stays.
const MARK: &str = "app.opencross.steam";

/// Whose a folder is, as its mark says.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Whose {
    /// The Steam of this bottle, which may be in another library: a disk can be used by two Macs.
    Of(BottleId),
    /// Its Steam was removed without its games. The next one gets it. A copy of the folder is not free: it is a person's.
    Nobodys,
}
impl Whose {
    fn has(self, folder: &Path) -> Result<bool> {
        let open = match if_there(safe_fs::open_folder(folder)) {
            // Not a folder, or behind a link.
            Err(e) if e.code == Code::BadData => return Ok(false),
            open => open?,
        };
        let Some(open) = open else { return Ok(false) };
        let expected = self.mark(&open).at("look at", folder)?;
        let mut value = [0; 128];
        match rustix::fs::fgetxattr(&open, MARK, &mut value[..]) {
            Ok(length) => Ok(value[..length] == *expected.as_bytes()),
            Err(Errno::NOATTR | Errno::NOTSUP | Errno::RANGE) => Ok(false),
            Err(e) => Err(e).at("look at the mark of", folder),
        }
    }
    fn give(self, folder: &Path) -> Result<()> {
        let open = safe_fs::open_folder(folder)?;
        let mark = self.mark(&open).at("look at", folder)?;
        rustix::fs::fsetxattr(open, MARK, mark.as_bytes(), XattrFlags::empty()).at("mark", folder)
    }
    fn mark(self, folder: &OwnedFd) -> io::Result<String> {
        Ok(match self {
            Self::Of(id) => id.to_string(),
            // Every folder of a disk has another number, so a copy does not have its own on it.
            Self::Nobodys => {
                let disk = u128::from_be_bytes(disk::id(folder)?);
                format!("free:{disk:032x}:{}", rustix::fs::fstat(folder)?.st_ino)
            }
        })
    }
}
/// Enough for the list of files of Steam's own packages.
const LIST_LIMIT: u64 = 16 << 20;

/// Where the Steam of a bottle was. Only a place to look at: the mark says whose the folder is.
#[derive(Default, Serialize, Deserialize)]
struct Record {
    schema: u32,
    #[serde(default, rename = "folder")]
    folders: Vec<Noted>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Noted {
    path: PathBuf,
    /// We made it for this bottle. Otherwise it has games of an earlier one.
    #[serde(default)]
    made: bool,
}

impl Record {
    fn own_in(&self, chosen: &Path, id: BottleId) -> Option<String> {
        let is_own = |f: &&Noted| f.path.parent() == Some(chosen) && matches!(Whose::Of(id).has(&f.path), Ok(true));
        let name = self.folders.iter().find(is_own)?.path.file_name()?;
        Some(name.to_string_lossy().into_owned())
    }
}

/// A folder that Steam is in, or was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SteamFolder {
    pub path: PathBuf,
    /// Names in it that are not Steam's, and stay.
    pub stays: Vec<String>,
    /// Is it ours, and there? Otherwise all of it stays.
    pub goes: bool,
    /// Its disk is not connected.
    pub away: bool,
    /// Nobody can look into it: a link is in its place, which is not followed, or it is closed. All of it stays.
    pub unread: bool,
}

impl Store {
    /// The name of the folder in the chosen one that the Steam of this bottle is to be put into. Makes one when it has none
    /// there. That is new and empty, or one with the games of a Steam that was removed without them. Can be done again.
    pub fn make_steam_folder(&self, id: BottleId, chosen: &Path) -> Result<String> {
        let _changing = self.changing()?;
        let mut record = self.steam_record(id)?;
        if let Some(name) = record.own_in(chosen, id) {
            return Ok(name);
        }
        for name in safe_fs::numbered(NAME) {
            let path = chosen.join(&name);
            let made = match safe_fs::metadata(&path)?.map(|m| m.kind) {
                None => {
                    safe_fs::create_dir_all(&path)?;
                    true
                }
                Some(Kind::Folder) if matches!(Whose::Nobodys.has(&path), Ok(true)) => false,
                _ => continue,
            };
            Whose::Of(id).give(&path)?;
            record.schema = 1;
            record.folders.retain(|f| f.path != path);
            record.folders.push(Noted { path, made });
            files::write(&self.layout().bottle(id).join(RECORD), &record)?;
            return Ok(name);
        }
        Err(internal(format!("no free name in {}", chosen.display())))
    }

    /// The name of the folder in the chosen one that is this bottle's.
    pub fn steam_folder_name(&self, id: BottleId, chosen: &Path) -> Result<Option<String>> {
        Ok(self.steam_record(id)?.own_in(chosen, id))
    }

    /// Notes that the Steam of this bottle is looked for here from now on.
    pub fn note_steam_folder(&self, id: BottleId, folder: &Path) -> Result<()> {
        let _changing = self.changing()?;
        let mut record = self.steam_record(id)?;
        if record.folders.iter().any(|f| f.path == folder) {
            return Ok(());
        }
        record.schema = 1;
        record.folders.push(Noted {
            path: folder.to_owned(),
            made: false,
        });
        files::write(&self.layout().bottle(id).join(RECORD), &record)
    }

    /// The folder that the Steam of this bottle is in now, whosesoever it is, then those of ours that it was in before. Only
    /// what is there, or on a disk that is not.
    pub fn steam_folders(&self, id: BottleId, now: &Path) -> Result<Vec<SteamFolder>> {
        let record = self.steam_record(id)?;
        let before = record.folders.iter().map(|f| &*f.path).filter(|f| *f != now);
        let mut found: Vec<SteamFolder> = look(now, Whose::Of(id))?.into_iter().collect();
        for folder in before {
            found.extend(look(folder, Whose::Of(id))?.filter(|f| f.goes || f.away || f.unread));
        }
        Ok(found)
    }

    /// What was made for a bottle whose first install did not succeed.
    pub(crate) fn made_steam_folders(&self, id: BottleId) -> Result<Vec<SteamFolder>> {
        let record = self.steam_record(id)?;
        let made = record.folders.iter().filter(|f| f.made);
        let looked = made.map(|f| look(&f.path, Whose::Of(id))).collect::<Result<Vec<_>>>()?;
        Ok(looked.into_iter().flatten().collect())
    }

    /// Leaves the folders of a Steam that has gone to the next one, but not these, which go as well.
    pub(crate) fn free_steam_folders(&self, id: BottleId, without: &[PathBuf]) {
        let of = |f: &&Noted| !without.contains(&f.path) && !is_away(&f.path);
        let free = |folder: &Path| match Whose::Of(id).has(folder)? {
            true => Whose::Nobodys.give(folder),
            false => Ok(()),
        };
        for noted in self.steam_record(id).unwrap_or_default().folders.iter().filter(of) {
            if let Err(e) = free(&noted.path) {
                // The next Steam gets another folder, and this one stays as it is.
                tracing::warn!("a folder of Steam's is not used again: {e}");
            }
        }
    }

    /// Empty when it is damaged. The mark says whose a folder is, and nobody may be kept from removing Steam because of this.
    fn steam_record(&self, id: BottleId) -> Result<Record> {
        match if_there(files::read(&self.layout().bottle(id).join(RECORD))) {
            Err(e) if e.code == Code::BadData => {
                tracing::warn!(bottle = %id, "nobody knows any more where Steam was before: {e}");
                Ok(Record::default())
            }
            record => Ok(record?.unwrap_or_default()),
        }
    }
}

impl SteamFolder {
    /// Those in a chosen folder whose Steam was removed without its games.
    pub fn left_in(chosen: &Path) -> Result<Vec<Self>> {
        let mut found = Vec::new();
        // Somebody has moved it when a link is there.
        if !safe_fs::exists(chosen) {
            return Ok(found);
        }
        for (name, kind) in safe_fs::list(chosen)? {
            let path = chosen.join(name);
            if kind == Kind::Folder && Whose::Nobodys.has(&path)? {
                found.extend(look(&path, Whose::Nobodys)?);
            }
        }
        Ok(found)
    }

    /// Removes what Steam has put there, from one that `left_in` has found.
    pub fn remove(&self) -> Result<()> {
        remove(&self.path, Whose::Nobodys)
    }
}

/// None when nothing is there.
fn look(path: &Path, whose: Whose) -> Result<Option<SteamFolder>> {
    let mut folder = SteamFolder {
        path: path.to_owned(),
        stays: Vec::new(),
        goes: false,
        away: is_away(path),
        unread: false,
    };
    if folder.away {
        return Ok(Some(folder));
    }
    let look_into = |folder: &mut SteamFolder| {
        folder.goes = whose.has(path)?;
        let listed = listed(path);
        folder.stays = names_in(path)?;
        folder.stays.retain(|n| !folder.goes || !is_steams(n, &listed));
        Ok::<_, OcError>(())
    };
    match safe_fs::metadata(path).map(|m| m.map(|m| m.kind)) {
        Ok(Some(Kind::Folder)) => match look_into(&mut folder) {
            // One that is closed keeps nobody from removing Steam.
            Err(e) if safe_fs::is_refused(&e) => (folder.goes, folder.unread) = (false, true),
            looked => looked?,
        },
        Ok(Some(Kind::Link)) => folder.unread = true,
        Err(e) if safe_fs::is_refused(&e) => folder.unread = true,
        about => return about.map(|_| None),
    }
    Ok(Some(folder))
}

/// Removes what the Steam of this bottle has put into its folder.
pub(crate) fn remove_of(folder: &Path, id: BottleId) -> Result<()> {
    remove(folder, Whose::Of(id))
}
/// Removes what Steam has put into its folder, and the folder when nothing else is in it. Does nothing to a folder that has not
/// this mark, whatever is there by now. Can be done again.
fn remove(folder: &Path, whose: Whose) -> Result<()> {
    if safe_fs::metadata(folder)?.is_none_or(|m| m.kind != Kind::Folder) || !whose.has(folder)? {
        return Ok(());
    }
    let listed = listed(folder);
    let (of_steam, others): (Vec<_>, Vec<_>) = names_in(folder)?.into_iter().partition(|n| is_steams(n, &listed));
    // Its lists of files go last: after an interruption they are needed again.
    for name in of_steam
        .iter()
        .filter(|n| *n != PACKAGE)
        .chain(of_steam.iter().filter(|n| *n == PACKAGE))
    {
        safe_fs::remove_tree(&folder.join(name))?;
    }
    if others.is_empty() {
        for name in BY_FINDER {
            safe_fs::remove(&folder.join(name))?;
        }
        if safe_fs::remove_empty_folder(folder)? {
            return Ok(());
        }
    }
    // What is left is the person's alone.
    let open = safe_fs::open_folder(folder)?;
    match rustix::fs::fremovexattr(open, MARK) {
        Err(Errno::NOATTR) => Ok(()),
        removed => removed.at("take the mark from", folder),
    }
}

/// What is on a disk that is not there now is not gone.
pub(crate) fn is_away(folder: &Path) -> bool {
    let disk: PathBuf = folder.components().take(3).collect();
    disk.parent() == Some(Path::new("/Volumes")) && !disk.exists()
}
pub(crate) fn require_disk(folder: &Path) -> Result<()> {
    if is_away(folder) {
        let detail = format!("{} is on a disk that is not connected", folder.display());
        return Err(OcError::new(Code::NotFound, detail));
    }
    Ok(())
}

/// Without what Finder leaves.
fn names_in(folder: &Path) -> Result<Vec<String>> {
    let names = safe_fs::list(folder)?.into_iter().map(|(name, _)| name);
    Ok(names.filter(|n| !BY_FINDER.contains(&n.as_str())).collect())
}

/// Steam keeps the lists of its own files there.
const PACKAGE: &str = "package";

/// What Steam and its installer make there and list nowhere.
const MADE: [&str; 13] = [
    ".crash",
    ".ntfs_transaction_failed",
    "appcache",
    "config",
    "depotcache",
    "dumps",
    "gameoverlayrenderer.log",
    "logs",
    PACKAGE,
    "steamapps",
    "uninstall.exe",
    "update_hosts_cached.vdf",
    "userdata",
];
/// What the lists named on 2026-12-25. A new Steam has no list before its first update is complete.
const LISTED: &str = "
    aom.dll bin clientui controller_base crashhandler.dll crashhandler64.dll cserhelper.dll d3dcompiler_46.dll
    d3dcompiler_46_64.dll dav1d.dll fossilize_engine_filters.json friends gameoverlayrenderer.dll
    gameoverlayrenderer64.dll gameoverlayui.exe gameoverlayui64.exe gfnruntimesdk.dll graphics libavcodec-62.dll
    libavfilter-11.dll libavformat-62.dll libavif-16.dll libavutil-60.dll libpng16-16.dll libpyrowave-shared-1.dll
    libswresample-6.dll libswscale-9.dll libusb-1.0.dll libx264-142.dll.crypt libx264-142.dll.md5 openvr_api.dll public
    resource sdl3.dll sdl3_image.dll sdl3_ttf.dll steam steam.dll steam.exe steam.signatures steam2.dll steamclient.dll
    steamclient64.dll steamerrorreporter.exe steamerrorreporter64.exe steamfossilizevulkanlayer.json
    steamfossilizevulkanlayer64.json steamoverlayvulkanlayer.dll steamoverlayvulkanlayer.json
    steamoverlayvulkanlayer64.dll steamoverlayvulkanlayer64.json steamsysinfo.exe steamui steamui.dll steamwebrtc.dll
    steamwebrtc64.dll streaming_client.exe tenfoot thirdpartylegalnotices-chromium.html thirdpartylegalnotices.css
    thirdpartylegalnotices.doc thirdpartylegalnotices.html tier0_s.dll tier0_s64.dll video.dll video64.dll
    vklayer_steam_fossilize.dll vklayer_steam_fossilize64.dll vstdlib_s.dll vstdlib_s64.dll win64 writeminidump.exe
";

/// Is this the name of something that Steam makes in its folder? Exact names only: everything else may be a person's.
/// `listed` are those that Steam itself has listed.
fn is_steams(name: &str, listed: &BTreeSet<String>) -> bool {
    let name = &name.to_lowercase()[..];
    let is_known =
        |name: &str| MADE.contains(&name) || listed.contains(name) || LISTED.split_whitespace().any(|n| n == name);
    // Its update keeps a program that was in use as `steam.exe.old`.
    let replaced = name
        .strip_suffix(".old")
        .filter(|n| n.ends_with(".exe") || n.ends_with(".dll"));
    let is_a_login = name
        .strip_prefix("ssfn")
        .is_some_and(|rest| rest.len() > 9 && rest.bytes().all(|c| c.is_ascii_digit()));
    is_known(name) || replaced.is_some_and(is_known) || is_a_login
}

/// What Steam's own lists of its files name in its folder, in lower case.
fn listed(steam: &Path) -> BTreeSet<String> {
    let package = steam.join(PACKAGE);
    let lists = safe_fs::list(&package).unwrap_or_default().into_iter();
    let lists = lists.filter(|(name, _)| name.ends_with(".installed"));
    let texts = lists.filter_map(|(name, _)| safe_fs::read(&package.join(name), LIST_LIMIT).ok());
    let mut found = BTreeSet::new();
    for text in texts {
        // A line is `bin\file.dll,` and more about it.
        for line in String::from_utf8_lossy(&text).lines() {
            let path = line.split(',').next().unwrap_or_default();
            let top = path.split(['\\', '/']).next().unwrap_or_default();
            found.insert(top.trim().to_lowercase());
        }
    }
    found
}
