//! The list behind "Add or remove programs".

use crate::{
    registry::{RegKey, RegValue, Registry},
    windows::{View, expand, same_name},
};
use oc_model::{Code, OcError, Result};
use std::path::Path;

const KEYS: [(&str, View); 2] = [
    ("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall", View::Bits64),
    (
        "Software\\Wow6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
        View::Bits32,
    ),
];

/// A bottle holds one program or a few. A program that writes a million entries must not keep us busy for hours.
const MOST_ENTRIES: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UninstallEntry {
    /// The key's own name, often a product code.
    pub key: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub location: String,
    pub command: String,
    /// As stored, for example `C:\Program\x.exe,0`; see [`icon_location`](crate::icon_location).
    pub icon: String,
    /// Installed for all users, in `system.reg`; otherwise only for the user.
    pub system: bool,
}

/// Parses `system.reg` and `user.reg` of a stopped tree, 32-bit and 64-bit keys.
///
/// Leaves out parts that hide themselves, entries without a name, and the engine's own Gecko and Mono.
pub fn uninstall_entries(tree: &Path) -> Result<Vec<UninstallEntry>> {
    let mut entries = Vec::new();
    for (file, system) in [("system.reg", true), ("user.reg", false)] {
        // A bottle always has both, so a missing one is damage.
        let registry = Registry::open(tree, file)
            .map_err(|e| OcError::new(Code::BadData, format!("{file}: {}", e.detail)).caused_by(e))?;
        for key in registry.keys() {
            if entries.len() >= MOST_ENTRIES {
                return Ok(entries);
            }
            let found = KEYS
                .iter()
                .find_map(|(parent, view)| Some((child_of(parent, &key.path)?, *view)));
            if let Some(entry) = found.and_then(|(name, view)| entry(name, &key, view, system))
                && !entries.contains(&entry)
            {
                entries.push(entry);
            }
        }
    }
    Ok(entries)
}

fn child_of<'a>(parent: &str, path: &'a str) -> Option<&'a str> {
    let (start, name) = path.split_at_checked(parent.len())?;
    name.strip_prefix('\\')
        .filter(|name| same_name(start, parent) && !name.contains('\\'))
}

fn entry(name: &str, key: &RegKey<'_>, view: View, system: bool) -> Option<UninstallEntry> {
    let text = |name| match key.value(name) {
        Some(RegValue::Text(text)) => text.trim().to_owned(),
        Some(RegValue::Expand(text)) => expand(text.trim(), view),
        _ => String::new(),
    };
    // These are shown to people.
    let label = |name| text(name).replace(char::is_control, " ").trim().to_owned();
    let entry = UninstallEntry {
        key: name.to_owned(),
        name: label("DisplayName"),
        publisher: label("Publisher"),
        version: label("DisplayVersion"),
        location: text("InstallLocation").trim_matches('"').to_owned(),
        command: text("UninstallString"),
        icon: text("DisplayIcon"),
        system,
    };
    let hidden = matches!(key.value("SystemComponent"), Some(RegValue::Number(1..)));
    // Their keys are product codes that change with each version.
    let engine_part = entry.publisher == "The Wine Project"
        && (entry.name.starts_with("Wine Gecko") || entry.name.starts_with("Wine Mono"));
    (!hidden && !engine_part && !entry.name.is_empty()).then_some(entry)
}
