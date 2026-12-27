//! What is this file? Recognises programs, installers, archives and discs by reading a few parts of them. Nothing is
//! run or unpacked. Every file is untrusted: numbers in it are claims, and reads and loops have limits of their own.

mod arithmetic;
mod batch;
mod bundle;
mod companions;
mod compound;
mod der;
mod development;
mod error;
mod folder;
mod game_engine;
mod incomplete;
mod language;
mod libraries;
mod maker;
mod markers;
mod msi;
mod needs;
mod parts;
mod pe;
mod redistributable;
#[cfg(any(test, feature = "samples"))]
pub mod samples;
mod signature;
mod source;
mod supported;
#[cfg(test)]
mod tests;
mod title;
mod version;
mod zip;

use compound::Compound;
use oc_model::{Code, FileKind, Inspection, InstallerFamily, OcError, PeInfo, Result, VersionStrings};
use source::Source;
use std::{
    fs::{self, File},
    path::Path,
};

pub use batch::{batch_program, batch_with_arguments};
pub use bundle::dotnet_config;
pub use companions::brings_packages;
pub use development::{Development, development};
pub use game_engine::{GameEngine, game_engine, holds_rgss3, uses_rgss3};
pub use incomplete::missing_parts;
pub use language::language;
pub use libraries::{class_of, whole_info};
pub use needs::{
    Around, Missing, Why, dotnet_calls, is_debug_runtime, made_for, needs, needs_at, own_files, started_by,
};
pub use parts::{Parts, archive_parts, is_archive_part};
pub use redistributable::{Redistributable, redistributable};
pub use supported::{FileType, Given, SUPPORTED, endings_of, supported};
pub use title::{is_inner_folder, is_short_for, own_name, program_title, with_its_number};

const STORE_ENDINGS: [&str; 4] = ["msix", "appx", "msixbundle", "appxbundle"];
/// The largest program without any header.
const MAX_COM: u64 = 0xff00;

/// Files and folders. Never runs anything.
///
/// `icon_png` is always None here: `oc-app` fills it with `oc_shell::icon_png`. The start file of a disc image is known
/// only after mounting: inspect the mounted folder.
pub fn inspect(path: &Path) -> Result<Inspection> {
    inspected(path).map_err(|e| e.about(path))
}
fn inspected(path: &Path) -> Result<Inspection> {
    let Some(text) = path.to_str() else {
        return Err(OcError::new(
            Code::BadData,
            format!("not a UTF-8 path: {}", path.display()),
        ));
    };
    let ending = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let meta = fs::metadata(path).map_err(|e| error::cannot_open(path, e))?;
    if meta.is_dir() {
        return folder::inspect(path);
    }
    let file = open(path)?;
    let source = Source::new(&file)?;
    if batch::is_batch(path) {
        return batch_file(path, source.len());
    }
    let start = source.read(0, 8)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let mut size = source.len();

    let mut cabinets = Vec::new();
    let (kind, title) = if STORE_ENDINGS.contains(&ending.as_str()) {
        return Err(store_package(text));
    } else if parts::is_cut_through(name) || is_other_archive(&start) {
        // Only the whole file, unpacked, would tell what is in it.
        if let Some(parts) = archive_parts(path)? {
            let sizes = parts.files.iter().map(|f| fs::metadata(f).map_or(0, |m| m.len()));
            size = sizes.fold(0, u64::saturating_add);
        }
        let kind = FileKind::Zip {
            entries: 0,
            unpacked: size,
        };
        (kind, title::from_name(&parts::as_one(path)))
    } else if start.starts_with(b"MZ") {
        let image = pe::Image::read(&source)?;
        if !image.is_program() {
            return Err(error::not_windows("a library or driver, not a program"));
        }
        let details = image.info()?;
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        if markers::plain_archive(&image, &details.pe.version.original_filename)?.is_some() {
            // "tool-1.0.7z.exe"
            let packed = Path::new(name);
            let has_two = packed.extension().is_some_and(|e| e.eq_ignore_ascii_case("7z"));
            let kind = FileKind::Zip {
                entries: 0,
                unpacked: size,
            };
            (kind, title::from_name(if has_two { packed } else { path }))
        } else {
            let kind = markers::kind(&image, details, name)?;
            let title = match &kind {
                FileKind::Installer { pe: Some(pe), .. } => title::choose(&pe.version, path),
                _ => program_title(path, ""),
            };
            (kind, title)
        }
    } else if start == compound::SIGNATURE {
        let msi = msi::read(&source)?;
        // Other programs' documents are such files too.
        if (msi.is_some() || ending == "msi") && Compound::is_cut_off(&source)? {
            return Err(error::damaged("the package is shorter than its tables say"));
        }
        let msi = msi.ok_or_else(|| error::not_windows("no readable installer database"))?;
        cabinets = msi.cabinets;
        let version = VersionStrings {
            product: msi.product,
            ..VersionStrings::default()
        };
        (
            FileKind::Installer {
                family: Some(InstallerFamily::Msi),
                pe: None,
            },
            title::choose(&version, path),
        )
    } else if start.starts_with(b"PK\x03\x04") || start.starts_with(b"PK\x05\x06") {
        let zip = zip::contents(&source).map_err(|e| match ending.as_str() {
            "zip" => e,
            _ => error::not_windows(format!("zip data that cannot be read: {}", e.detail)),
        })?;
        if zip.store_package {
            return Err(store_package(text));
        }
        // Many documents are zip files inside.
        if ending != "zip" && !zip.has_program {
            return Err(error::not_windows("zip data without a program"));
        }
        (
            FileKind::Zip {
                entries: zip.entries,
                unpacked: zip.unpacked,
            },
            title::from_name(path),
        )
    } else if let Some(title) = folder::image_title(&source, path)? {
        (FileKind::Disc { start: None }, title)
    } else {
        return Err(match ending.as_str() {
            "iso" => OcError::new(Code::DiscUnreadable, "neither an ISO 9660 nor a UDF image"),
            "zip" | "7z" | "rar" | "lzh" | "lha" => OcError::new(
                Code::ArchiveUnreadable,
                format!("it does not start as a .{ending} file"),
            ),
            "com" if (1..=MAX_COM).contains(&source.len()) => {
                OcError::new(Code::Unsupported16Bit, "a DOS program without a header")
            }
            _ => error::not_windows("no known kind of file"),
        });
    };
    let companions = companions::find_all(path, &kind, &cabinets, &source)?;
    Ok(Inspection {
        path: path.into(),
        kind,
        title,
        size,
        companions,
        icon_png: None,
    })
}

/// 7-Zip, RAR and LHA, by the first bytes of the file.
pub fn is_other_archive(start: &[u8]) -> bool {
    let is_lha = matches!(start, [_, _, b'-', b'l', b'h' | b'z', _, b'-', ..]);
    start.starts_with(b"7z\xbc\xaf\x27\x1c") || start.starts_with(b"Rar!\x1a\x07") || is_lha
}

/// Where an archive begins in its file: behind the program in a self-extractor that only unpacks, else at the start.
pub fn archive_start(path: &Path) -> Result<u64> {
    let file = open(path)?;
    let source = Source::new(&file)?;
    if source.read(0, 2)? != b"MZ" {
        return Ok(0);
    }
    let image = pe::Image::read(&source)?;
    let name = image.info()?.pe.version.original_filename;
    Ok(markers::plain_archive(&image, &name)?.unwrap_or(0))
}

/// It counts as the program it starts.
fn batch_file(path: &Path, size: u64) -> Result<Inspection> {
    let program = batch_program(path).ok_or_else(|| error::not_windows("a batch file that starts no program here"))?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let beside = program.strip_prefix(folder).ok().and_then(|p| p.iter().next());
    Ok(Inspection {
        path: path.into(),
        kind: FileKind::Program(pe_info(&program)?),
        title: program_title(path, ""),
        size,
        companions: beside.map(|name| folder.join(name)).into_iter().collect(),
        icon_png: None,
    })
}

/// Also for libraries, unlike `inspect`.
pub fn pe_info(path: &Path) -> Result<PeInfo> {
    pe_info_of(&open(path)?)
}

/// For a file the caller opened in its own way, for example without following links.
pub fn pe_info_of(file: &File) -> Result<PeInfo> {
    Ok(pe::Image::read(&Source::new(file)?)?.info()?.pe)
}

/// Does this program count with all 64 bits of the old arithmetic unit, so that the engine's fast arithmetic would give it
/// wrong digits? No for games, where speed counts more. A batch file counts as the program it starts.
pub fn needs_exact_arithmetic(program: &Path) -> Result<bool> {
    arithmetic::needs_exact(batch_program(program).as_deref().unwrap_or(program))
}

/// Whether a program brings an icon of its own. Cheaper than making a picture of it.
pub fn has_icon(path: &Path) -> Result<bool> {
    let file = open(path)?;
    let source = Source::new(&file)?;
    pe::Image::read(&source)?.has_icon()
}

/// Whether Steam has wrapped this program, so that it does not start without Steam. Its library alone says little: many
/// games that have it run without Steam as well.
pub fn is_wrapped_by_steam(program: &Path) -> Result<bool> {
    let file = open(program)?;
    let source = Source::new(&file)?;
    Ok(pe::Image::read(&source)?.has_section(b".bind\0\0\0"))
}

/// Opening a pipe would wait for its other end, so only regular files are opened.
fn open(path: &Path) -> Result<File> {
    let meta = fs::metadata(path).map_err(|e| error::cannot_open(path, e))?;
    if !meta.is_file() {
        return Err(error::not_windows("not a regular file"));
    }
    File::open(path).map_err(|e| error::cannot_open(path, e))
}

fn store_package(path: &str) -> OcError {
    OcError::new(
        Code::UnsupportedStorePackage,
        format!("a Windows Store package: {path}"),
    )
}
