//! Is this program an installer, and which tool made it?

use crate::{
    pe::{Details, Image, RESOURCE_DATA, Resource},
    source::find,
};
use oc_model::{
    FileKind, InstallerFamily, Result,
    bytes::{u32_at, u64_at},
};

const NSIS: &[u8] = b"\xef\xbe\xad\xdeNullsoftInst";
const NSIS_UNINSTALLER: u32 = 1;
const NSIS_ALWAYS_SILENT: u32 = 2;
/// Its loader looks for its data at every such step of the file.
const NSIS_STEP: usize = 512;
const NSIS_SEARCH: usize = 4 << 20;
/// Holds a self-extractor's settings and the start of its archive.
const SELF_EXTRACTOR: usize = 64 << 10;
const SEVEN_ZIP: &[u8] = b"7z\xbc\xaf\x27\x1c";
const RAR: &[u8] = b"Rar!\x1a\x07";

/// `file_name` has no ending.
pub(crate) fn kind(image: &Image, details: Details, file_name: &str) -> Result<FileKind> {
    let (is_installer, family) = recognise(image, &details, file_name)?;
    let pe = details.pe;
    Ok(if is_installer {
        FileKind::Installer { family, pe: Some(pe) }
    } else {
        FileKind::Program(pe)
    })
}

/// Whether it is an installer, and the tool that made it. Installers of Burn, Inno Setup and NSIS can run without
/// windows, so for these only a mark at the place where their own loader looks counts.
fn recognise(image: &Image, details: &Details, file_name: &str) -> Result<(bool, Option<InstallerFamily>)> {
    const PROGRAM: (bool, Option<InstallerFamily>) = (false, None);
    if image.has_section(b".wixburn") {
        // Its packages lie between the program and the signature.
        image.reaches(image.certificates().start)?;
        return Ok((true, Some(InstallerFamily::Burn)));
    }
    if is_inno(image)? {
        return Ok((true, Some(InstallerFamily::Inno)));
    }
    let nsis = nsis_flags(image)?;
    if nsis.is_some_and(|flags| flags & (NSIS_UNINSTALLER | NSIS_ALWAYS_SILENT) == 0) {
        return Ok((true, Some(InstallerFamily::Nsis)));
    }
    let version = &details.pe.version;
    let names = [
        file_name,
        &version.product,
        &version.description,
        &version.original_filename,
    ];
    if nsis.is_some_and(|flags| flags & NSIS_UNINSTALLER != 0) || names.into_iter().any(says_uninstaller) {
        return Ok(PROGRAM);
    }
    let named = names.into_iter().any(says_installer);
    // NSIS also makes starters of portable programs, which are always silent and may hold an archive of any kind.
    if nsis.is_none()
        && let Some(found) = self_extractor(image, names)?
        && (named || !found.starts_program)
    {
        return Ok((true, found.family));
    }
    if details.says_installshield {
        return Ok((true, Some(InstallerFamily::InstallShield)));
    }
    Ok((named, None))
}

/// Inno Setup's loader notes the place of its data in a resource, before 2006 in the header for DOS.
fn is_inno(image: &Image) -> Result<bool> {
    let resource = image.resource(RESOURCE_DATA, Resource::Number(11111), 24)?;
    if let Some(note) = resource.filter(|note| note.starts_with(b"rDlPtS")) {
        // After the mark of 12 bytes: the note's version, then how long the file is at least.
        let size = match u32_at(&note, 12) {
            Some(1) => u32_at(&note, 16).map(u64::from),
            Some(2) => u64_at(&note, 16),
            _ => None,
        };
        image.reaches(size.unwrap_or(0))?;
        return Ok(true);
    }
    let note = image.source.read(0x30, 12)?;
    Ok(note.starts_with(b"Inno") && u32_at(&note, 4) == u32_at(&note, 8).map(|check| !check))
}

fn nsis_flags(image: &Image) -> Result<Option<u32>> {
    let overlay = image.overlay();
    let start = overlay.start.next_multiple_of(NSIS_STEP as u64);
    let size = usize::try_from(overlay.end.saturating_sub(start)).unwrap_or(usize::MAX);
    let data = image.source.read(start, size.min(NSIS_SEARCH))?;
    let found = data
        .chunks(NSIS_STEP)
        .enumerate()
        .find(|(_, block)| block.get(4..).is_some_and(|b| b.starts_with(NSIS)));
    let Some((step, header)) = found else { return Ok(None) };
    // Two sizes follow the mark: of the unpacked script, and of everything from here on.
    let size = u32_at(header, 24).unwrap_or(0);
    image.reaches(start + (step * NSIS_STEP) as u64 + u64::from(size))?;
    Ok(u32_at(header, 0))
}

/// Where the archive begins in a self-extractor of 7-Zip's own that only unpacks: it would ask for a folder and start nothing.
/// None for every other program. One with settings runs what they name, and 7-Zip's own set-up program bears another name.
pub(crate) fn plain_archive(image: &Image, original_filename: &str) -> Result<Option<u64>> {
    const NAMES: [&str; 2] = ["7z.sfx", "7zcon.sfx"];
    let name = original_filename.to_ascii_lowercase();
    if !NAMES.contains(&name.strip_suffix(".exe").unwrap_or(&name)) {
        return Ok(None);
    }
    let overlay = image.overlay();
    let start = image.source.read(overlay.start, SEVEN_ZIP.len())?;
    Ok((start == SEVEN_ZIP).then_some(overlay.start))
}

struct SelfExtractor {
    family: Option<InstallerFamily>,
    /// It says what it starts, and that is no installer: a portable program in one file.
    starts_program: bool,
}

fn self_extractor(image: &Image, names: [&str; 4]) -> Result<Option<SelfExtractor>> {
    let overlay = image.overlay();
    let size = usize::try_from(overlay.end - overlay.start).unwrap_or(usize::MAX);
    let data = image.source.read(overlay.start, size.min(SELF_EXTRACTOR))?;
    let (family, commands) = if let Some(at) = find(&data, SEVEN_ZIP) {
        // Its table of contents comes last. Place, counted from the end of these 32 bytes, and size.
        let header = &data[at..];
        if let (Some(place), Some(size)) = (u64_at(header, 12), u64_at(header, 20)) {
            let end = overlay.start + (at + 32) as u64;
            image.reaches(end.saturating_add(place).saturating_add(size))?;
        }
        (Some(InstallerFamily::SevenZip), commands(&data[..at]))
    } else if let Some(at) = find(&data, RAR) {
        (None, commands(&data[at..]))
    } else if image.resource(RESOURCE_DATA, Resource::Name("CABINET"), 0)?.is_some() {
        // Made by Windows' own IExpress.
        let command = image.resource(RESOURCE_DATA, Resource::Name("RUNPROGRAM"), 1024)?;
        let command = String::from_utf8_lossy(&command.unwrap_or_default())
            .trim_end_matches('\0')
            .to_string();
        (None, vec![command])
    } else if names.into_iter().any(says_self_extractor) {
        (None, Vec::new())
    } else {
        return Ok(None);
    };
    let mut commands = commands.iter().filter(|c| !c.is_empty() && *c != "<None>").peekable();
    Ok(Some(SelfExtractor {
        family,
        starts_program: commands.peek().is_some()
            && !commands.any(|c| says_installer(c) || c.to_ascii_lowercase().contains(".msi")),
    }))
}

/// What the settings of a 7-Zip or WinRAR self-extractor start.
fn commands(settings: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(settings)
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| matches!(key.trim(), "RunProgram" | "ExecuteFile" | "Setup"))
        .map(|(_, value)| value.trim().trim_matches('"').to_string())
        .collect()
}

fn says_self_extractor(text: &str) -> bool {
    let letters: String = text.chars().filter(|c| c.is_alphabetic()).collect();
    letters.to_lowercase().contains("selfextract")
}

/// True for "Foo Setup", "FooInstaller-2.exe", "foosetup" and "Foo_Update"; false for "Setupper".
pub(crate) fn says_installer(text: &str) -> bool {
    words(text).iter().any(|w| {
        w.ends_with("setup")
            || w.ends_with("installer")
            || matches!(
                w.as_str(),
                "install" | "update" | "redist" | "redistributable" | "vcredist"
            )
    })
}

/// True for "uninst", "UnInstall" and "Setup/Uninstall".
pub(crate) fn says_uninstaller(text: &str) -> bool {
    let words = words(text);
    words.iter().any(|w| w.starts_with("unins"))
        || words
            .windows(2)
            .any(|pair| pair[0] == "un" && pair[1].starts_with("install"))
}

/// Lower case. Splits at everything that is not a letter, and inside `VSCodeSetup` before `Code` and `Setup`.
fn words(text: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut previous = ' ';
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let next_is_small = chars.peek().is_some_and(|n| n.is_lowercase());
        let new_word = c.is_uppercase() && (previous.is_lowercase() || (previous.is_uppercase() && next_is_small));
        if !c.is_alphabetic() || new_word {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| c.is_alphabetic()) {
            word.extend(c.to_lowercase());
        }
        previous = c;
    }
    words.retain(|w| !w.is_empty());
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installer_only_as_a_word() {
        for yes in [
            "setup",
            "Setup.exe",
            "VSCodeUserSetup-x64-1.151.1",
            "npp.8.9.9.1.Installer.x64",
            "7zipInstall",
            "SumatraPDF-3.6.1-64-install",
            "setup_stardew_valley_1.6",
            "OBSSetup",
            "Game Update 3",
            "SETUP32",
            "Steam-Installer",
            "coolgamesetup",
            "dxwebsetup",
            "vcredist_x86",
            "directx_Jun2010_redist",
            "Microsoft Visual C++ 2008 Redistributable",
        ] {
            assert!(says_installer(yes), "{yes}");
        }
        for no in ["", "Setupper", "installation", "Presetups", "Updated Classics", "putty"] {
            assert!(!says_installer(no), "{no}");
        }
    }

    #[test]
    fn uninstallers_by_name() {
        for yes in [
            "Uninstall",
            "uninstaller",
            "unins000",
            "UnInstall",
            "Setup/Uninstall",
            "uninst",
        ] {
            assert!(says_uninstaller(yes), "{yes}");
        }
        for no in ["", "Setup", "Unity Install", "sun installer", "unicorn"] {
            assert!(!says_uninstaller(no), "{no}");
        }
    }
}
