use crate::Game;
use oc_bottles::safe_fs::{self, Kind};
use oc_model::Result;
use std::{collections::VecDeque, path::PathBuf};

/// Games built with Unreal Engine keep their real program in `<Name>/Binaries/Win64`.
const DEPTH: usize = 3;
const FOLDER_LIMIT: usize = 500;
const PROGRAM_LIMIT: usize = 200;

/// The `.exe` files in a game's folder, the most likely main program first. Helpers such as installers of components and
/// crash reporters are left out.
pub fn programs(game: &Game) -> Vec<PathBuf> {
    let wanted = [
        letters(&game.name),
        letters(&game.folder.file_name().unwrap_or_default().to_string_lossy()),
    ];
    let mut found = vec![];
    let mut folders = VecDeque::from([(game.folder.clone(), 0)]);
    let mut visited = 0;
    while let Some((folder, depth)) = folders.pop_front() {
        if visited == FOLDER_LIMIT || found.len() >= PROGRAM_LIMIT {
            break;
        }
        visited += 1;
        // Not there yet, or a link: nothing to show.
        let Ok(entries) = safe_fs::list(&folder) else {
            continue;
        };
        for (name, kind) in entries {
            let path = folder.join(&name);
            match kind {
                Kind::Folder if depth < DEPTH => folders.push_back((path, depth + 1)),
                Kind::File => {
                    let lower = name.to_lowercase();
                    let Some(stem) = lower.strip_suffix(".exe").map(letters) else {
                        continue;
                    };
                    let named = wanted
                        .iter()
                        .any(|w| !w.is_empty() && !stem.is_empty() && (w.contains(&stem) || stem.starts_with(w)));
                    // A game may be called "Crash Team".
                    if !named && is_helper(&stem) {
                        continue;
                    }
                    let size = safe_fs::metadata(&path).ok().flatten().map_or(0, |m| m.size);
                    found.push(((!named, depth, u64::MAX - size), path));
                }
                _ => {}
            }
        }
    }
    found.sort();
    found.into_iter().map(|(_, path)| path).collect()
}

/// A game's icon as PNG, from its programs. None when none of them has one.
pub fn icon_png(game: &Game, size: u32) -> Result<Option<Vec<u8>>> {
    const TRIED: usize = 5;
    for path in programs(game).into_iter().take(TRIED) {
        match safe_fs::open_read(&path).and_then(|file| oc_shell::icon_from(&file, 0, size)) {
            Ok(Some(png)) => return Ok(Some(png)),
            Ok(None) => {}
            Err(e) => tracing::info!("no icon from {}: {e}", path.display()),
        }
    }
    Ok(None)
}

fn letters(name: &str) -> String {
    name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn is_helper(letters: &str) -> bool {
    [
        "unins",
        "setup",
        "install",
        "redist",
        "crash",
        "report",
        "dotnet",
        "directx",
        "anticheat",
        "battleye",
        "beservice",
    ]
    .iter()
    .any(|word| letters.contains(word))
}
