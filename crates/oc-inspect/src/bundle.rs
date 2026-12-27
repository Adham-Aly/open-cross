//! What a .NET program needs, from its `runtimeconfig.json`: beside it, or inside one that was built as a single file.

use crate::source::{Source, find};
use oc_model::{Result, bytes::u32_at, bytes::u64_at};
use std::path::Path;

/// .NET looks for this mark in its own start program. The place of the list of contents stands before it.
const MARK: [u8; 32] = [
    0x8b, 0x12, 0x02, 0xb9, 0x6a, 0x61, 0x20, 0x38, 0x72, 0x7b, 0x93, 0x02, 0x14, 0xd7, 0xa0, 0x32, 0x13, 0xf5, 0xb9,
    0xe6, 0xef, 0xae, 0x33, 0x18, 0xee, 0x3b, 0x2d, 0xce, 0x24, 0xb3, 0x6a, 0xae,
];
/// The start program is far smaller. The one that has all of .NET inside is larger, and needs nothing.
const MAX_START: usize = 1 << 20;
const MAX_CONFIG: u64 = 1 << 20;

/// The text of the program's `runtimeconfig.json`. None if it has none.
pub fn dotnet_config(program: &Path) -> Result<Option<String>> {
    let beside = program.with_extension("runtimeconfig.json");
    // Links are not followed.
    let is_file = beside.symlink_metadata().is_ok_and(|about| about.is_file());
    let config = if is_file {
        let file = crate::open(&beside)?;
        Source::new(&file)?.read(0, MAX_CONFIG as usize)?
    } else {
        let file = crate::open(program)?;
        match inside(&Source::new(&file)?)? {
            Some(config) => config,
            None => return Ok(None),
        }
    };
    Ok(Some(String::from_utf8_lossy(&config).into_owned()))
}

/// Is this .NET's start program, with the program itself in a library beside it?
pub(crate) fn needs_its_library(program: &Path) -> Result<bool> {
    let file = crate::open(program)?;
    Ok(place_of_list(&Source::new(&file)?)? == Some(0))
}

/// 0 when nothing is inside it. None for every other program.
fn place_of_list(program: &Source<'_>) -> Result<Option<u64>> {
    let start = program.read(0, MAX_START)?;
    Ok(find(&start, &MARK).and_then(|mark| u64_at(&start, mark.checked_sub(8)?)))
}

/// What such a program has somewhere in it.
#[cfg(test)]
pub(crate) fn mark_at(place: u64) -> Vec<u8> {
    [&place.to_le_bytes()[..], &MARK].concat()
}

fn inside(program: &Source<'_>) -> Result<Option<Vec<u8>>> {
    let Some(place) = place_of_list(program)?.filter(|place| *place > 0) else {
        return Ok(None);
    };
    // Version, number of files, and an ID with its length before it.
    let list = program.read(place, 13 + 255 + 32)?;
    let is_new = u32_at(&list, 0).is_some_and(|version| version >= 2);
    let after_id = 13 + usize::from(list.get(12).copied().unwrap_or(0));
    // The place and size of another file come first.
    let config = (u64_at(&list, after_id + 16), u64_at(&list, after_id + 24));
    match config {
        (Some(place), Some(size)) if is_new && (1..=MAX_CONFIG).contains(&size) => {
            let config = program.read(place, size as usize)?;
            Ok(Some(config).filter(|config| config.len() as u64 == size))
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const CONFIG: &str = r#"{"runtimeOptions": {}}"#;

    /// `size` is what the list claims for the configuration.
    fn bundle(version: u32, size: u64) -> Vec<u8> {
        let mut file = vec![b'M'; 5000];
        file[100..108].copy_from_slice(&3000u64.to_le_bytes());
        file[108..140].copy_from_slice(&MARK);
        let id = b"abc";
        let list = [
            &version.to_le_bytes()[..],
            &[0; 4],
            &7u32.to_le_bytes(),
            &[id.len() as u8],
            id,
            &1u64.to_le_bytes(),
            &2u64.to_le_bytes(),
            &2000u64.to_le_bytes(),
            &size.to_le_bytes(),
        ]
        .concat();
        file[3000..3000 + list.len()].copy_from_slice(&list);
        file[2000..2000 + CONFIG.len()].copy_from_slice(CONFIG.as_bytes());
        file
    }

    #[test]
    fn inside_and_beside() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("a.exe");
        let config = |bytes: &[u8]| {
            fs::write(&program, bytes).unwrap();
            dotnet_config(&program).unwrap()
        };
        let size = CONFIG.len() as u64;
        assert_eq!(config(&bundle(6, size)).as_deref(), Some(CONFIG));
        for other in [bundle(1, size), bundle(6, 0), bundle(6, 3001), bundle(6, u64::MAX)] {
            assert_eq!(config(&other), None);
        }
        assert_eq!(config(&bundle(6, size)[..3020]), None, "cut off");
        assert_eq!(config(&MARK), None, "nothing before the mark");
        let mut not_bundled = bundle(6, size);
        not_bundled[100..108].fill(0);
        assert_eq!(config(&not_bundled), None);

        fs::write(dir.path().join("a.runtimeconfig.json"), "beside").unwrap();
        assert_eq!(config(&bundle(6, size)).as_deref(), Some("beside"));
    }
}
