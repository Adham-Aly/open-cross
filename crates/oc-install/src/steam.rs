//! Steam: its installer, and its client in a tree. Games are not our matter, they lie on `G:`, outside of every tree.

use crate::{
    context::{Context, Report},
    discovery::{Found, Place},
};
use oc_bottles::safe_fs::is_plain_name;
use oc_model::*;
use std::path::{Path, PathBuf};

pub(crate) const NAME: &str = "Steam";
/// The folder it is installed into, as an argument. That must be the last and without quotes, also with a space in the name;
/// that is how the installer reads it.
pub(crate) fn argument(cx: &Context<'_>, b: &BottleFile) -> Result<String> {
    let games = &cx.layout.steam;
    std::fs::create_dir_all(games).map_err(|e| crate::context::io_error("create", games, e))?;
    Ok(format!(r" /D=G:\{}", cx.store.make_steam_folder(b.id, games)?))
}

/// The name of the folder on `G:` that belongs to this Steam.
pub(crate) fn folder_name(cx: &Context<'_>, b: &BottleFile) -> String {
    if b.kind != BottleKind::Steam {
        return String::new();
    }
    let name = cx.store.steam_folder_name(b.id, &cx.layout.steam).unwrap_or_else(|e| {
        tracing::warn!(bottle = %b.id, "nobody knows where Steam is: {e}");
        None
    });
    name.unwrap_or_else(|| NAME.into())
}

/// The folder that the Steam of this bottle is in. None when it is on drive C.
pub fn folder_of(l: &Layout, b: &BottleFile) -> Option<PathBuf> {
    let name = |p: &ProgramEntry| {
        let Target::Windows { path } = &p.target else {
            return None;
        };
        let (drive, rest) = path.split_once(":\\")?;
        let (folder, file) = rest.split_once('\\')?;
        let is_steam = drive.eq_ignore_ascii_case("g") && file.eq_ignore_ascii_case("steam.exe");
        (is_steam && is_plain_name(folder)).then(|| folder.to_owned())
    };
    let steam = Some(b).filter(|b| b.kind == BottleKind::Steam)?;
    Some(l.steam.join(steam.programs.iter().find_map(name)?))
}

/// The installer: the person's own copy, else a downloaded one.
pub(crate) fn installer(cx: &Context<'_>, local: Option<&Path>) -> Result<Inspection> {
    let file = match local {
        Some(file) => file.to_owned(),
        None => {
            let progress = Report {
                sink: cx.sink,
                state: JobState::Planned,
                words: None,
            };
            cx.fetcher.fetch(&oc_steam::installer(), &progress, cx.cancel)?
        }
    };
    let i = oc_inspect::inspect(&file)?;
    match i.kind {
        FileKind::Installer {
            family: Some(InstallerFamily::Nsis),
            ..
        } => Ok(i),
        _ => Err(OcError::new(
            Code::HashMismatch,
            format!("{} is not Steam's installer", file.display()),
        )
        .with("name", NAME)),
    }
}

/// The client itself, when the installer left no shortcut to it.
pub(crate) fn client(place: &Place<'_>) -> Option<Found> {
    let there = |path: &str| place.program(path, NAME);
    let own = there(&format!(r"G:\{}\steam.exe", place.steam));
    own.or_else(|| {
        let found = there(r"C:\Program Files (x86)\Steam\steam.exe");
        if found.is_some() {
            tracing::warn!("Steam went to C: instead of the games folder");
        }
        found
    })
}
