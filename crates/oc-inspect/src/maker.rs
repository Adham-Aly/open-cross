//! The title its makers gave a game, where their engine keeps it in a file. What the program file says is often only the
//! name of the engine.

use crate::{folder, source::Source};
use serde_json::Value;
use std::{collections::BTreeMap, fs::File, path::Path, path::PathBuf};

const LARGEST: usize = 1 << 20;
/// How many folders above the program its shop's note may be, and how many notes are read: extras have one each.
const ABOVE: usize = 4;
const MOST_NOTES: usize = 50;

pub(crate) fn title(program: &Path) -> Option<String> {
    let place = program.parent()?;
    let stem = program.file_stem()?.to_str()?.to_lowercase();
    let files = folder::files(place);
    let folders = folder::folders(place);
    let inside = |folder: &str| folders.get(folder).map(|f| folder::files(f)).unwrap_or_default();

    // Unity: the maker, then the title.
    let app_info = || {
        text(&inside(&format!("{stem}_data")), "app.info")?
            .lines()
            .nth(1)
            .map(String::from)
    };
    // RPG Maker up to VX Ace. In other languages the text is in an old character set, which nothing names.
    let game_ini = || {
        let text = text(&files, &format!("{stem}.ini"))?;
        let mut lines = text.lines().map(str::trim);
        lines.find(|line| line.eq_ignore_ascii_case("[game]"))?;
        lines
            .take_while(|line| !line.starts_with('['))
            .filter_map(|line| line.split_once('='))
            .find(|(key, _)| key.trim().eq_ignore_ascii_case("title"))
            .map(|(_, title)| title.into())
    };
    // Games made as web pages, RPG Maker MV and MZ among them.
    let web = || {
        let package = json(&files, "package.json")?;
        let system = || {
            let data = match folders.get("www") {
                Some(www) => folder::folders(www).remove("data")?,
                None => folders.get("data")?.clone(),
            };
            string(&json(&folder::files(&data), "system.json")?["gameTitle"])
        };
        system()
            .or_else(|| string(&package["window"]["title"]))
            .or_else(|| string(&package["productName"]))
    };
    gog(program)
        .or_else(app_info)
        .or_else(game_ini)
        .or_else(web)
        .and_then(|title| crate::title::useful(&title))
}

/// GOG's installers leave a note about the game in its folder. Of a game for DOS the program itself is only an emulator.
fn gog(program: &Path) -> Option<String> {
    let own = program.file_name()?.to_str()?.to_lowercase();
    let starts_it = |note: &Value| {
        let tasks = note["playTasks"].as_array().map(Vec::as_slice).unwrap_or_default();
        let paths = tasks.iter().filter_map(|task| task["path"].as_str());
        let mut names = paths.filter_map(|path| path.rsplit(['\\', '/']).next());
        names.any(|name| name.to_lowercase() == own)
    };
    program.ancestors().skip(1).take(ABOVE).find_map(|folder| {
        let files = folder::files(folder);
        let notes = files
            .keys()
            .filter(|n| n.starts_with("goggame-") && n.ends_with(".info"));
        let mut notes = notes.take(MOST_NOTES).filter_map(|name| json(&files, name));
        string(&notes.find(starts_it)?["name"])
    })
}

fn text(files: &BTreeMap<String, PathBuf>, name: &str) -> Option<String> {
    let file = File::open(files.get(name)?).ok()?;
    let data = Source::new(&file).ok()?.read(0, LARGEST).ok()?;
    String::from_utf8(data).ok()
}

fn json(files: &BTreeMap<String, PathBuf>, name: &str) -> Option<Value> {
    serde_json::from_str(text(files, name)?.trim_start_matches('\u{feff}')).ok()
}

fn string(value: &Value) -> Option<String> {
    value.as_str().filter(|text| !text.trim().is_empty()).map(String::from)
}
