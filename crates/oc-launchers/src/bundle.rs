//! What is in a launcher.

use crate::place::{Work, failed};
use oc_bottles::{files, safe_fs};
use oc_model::*;
use plist::{Dictionary, Value};
use std::hash::{DefaultHasher, Hasher};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use std::{fs, io};

const INFO: &str = "Contents/Info.plist";
const PROGRAM: &str = "Contents/MacOS/launcher";
const FILE: &str = "Contents/Resources/launcher.toml";
const ICON: &str = "Contents/Resources/icon.icns";
const SEAL: &str = "Contents/_CodeSignature/CodeResources";

/// For programs without an icon of their own. Drawn by `icon/draw.sh`.
const PLAIN_ICON: &[u8] = include_bytes!("../icon/program.icns");

/// What the signature allows. macOS judges a Windows program by the app it was opened with: without this it is refused the
/// microphone at once, and nobody is asked.
const ENTITLEMENTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>com.apple.security.device.audio-input</key><true/></dict></plist>
"#;

/// What macOS adds to its question. It names the program itself, so an odd name cannot spoil this.
const MICROPHONE: &str =
    "The program wants to record sound and waits for your answer. If you don’t allow it, it records silence.";

/// The program that is copied into every launcher.
pub struct Stub {
    code: Vec<u8>,
    version: String,
}

impl Stub {
    pub fn load(l: &Layout) -> Result<Self> {
        let path = l.stub();
        let code = fs::read(&path).map_err(|e| {
            let code = if e.kind() == io::ErrorKind::NotFound {
                Code::HelperMissing
            } else {
                Code::Internal
            };
            OcError::new(code, format!("could not read {}: {e}", path.display())).caused_by(e)
        })?;
        // Its contents are its version, so nobody can forget to raise a number, and so is how it is signed. Another Rust
        // release may count differently: then all launchers are rebuilt once, as they would be for the new stub anyway.
        let mut hasher = DefaultHasher::new();
        hasher.write(&code);
        hasher.write(ENTITLEMENTS.as_bytes());
        Ok(Self {
            version: format!("{:016x}", hasher.finish()),
            code,
        })
    }
}

/// Everything a program's launcher should consist of.
pub struct Contents<'a> {
    stub: &'a Stub,
    name: String,
    file: LauncherFile,
    info: Vec<u8>,
    icon: Vec<u8>,
}

impl<'a> Contents<'a> {
    pub fn new(l: &Layout, stub: &'a Stub, b: &BottleFile, p: &ProgramEntry, work: &Work) -> Result<Self> {
        let file = LauncherFile {
            schema: 1,
            helper: l.helper(),
            bottle: b.id,
            program: p.id,
            stub_version: stub.version.clone(),
        };
        let name = display_name(&p.name);
        Ok(Self {
            stub,
            info: info(&name, p)?,
            name,
            file,
            icon: icon(l, b.id, p.id, work),
        })
    }

    pub fn file_name(&self) -> String {
        safe_name(&self.name)
    }

    /// Is this bundle up to date? Reads little, because every start asks this for every program.
    pub fn are_in(&self, bundle: &Path) -> bool {
        let same = |name: &str, wanted: &[u8]| fs::read(bundle.join(name)).is_ok_and(|found| found == wanted);
        owner(bundle).is_some_and(|file| file == self.file)
            && same(INFO, &self.info)
            && same(ICON, &self.icon)
            && fs::metadata(bundle.join(PROGRAM)).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            && bundle.join(SEAL).is_file()
    }

    /// Writes and signs a new bundle.
    pub fn write(&self, bundle: &Path) -> Result<()> {
        let write = |name: &str, bytes: &[u8]| {
            let path = bundle.join(name);
            path.parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| fs::write(&path, bytes))
                .map_err(|e| failed("write", &path, e))
        };
        write(INFO, &self.info)?;
        write(ICON, &self.icon)?;
        files::write(&bundle.join(FILE), &self.file)?;
        // Written anew, not copied: a copy would keep the quarantine mark of a downloaded app.
        write(PROGRAM, &self.stub.code)?;
        let program = bundle.join(PROGRAM);
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))
            .map_err(|e| failed("mark as a program", &program, e))?;
        sign(bundle)?;
        // `are_in` compares everything but this. So it must be on the disk before the bundle is in its place.
        fs::File::open(&program)
            .and_then(|f| f.sync_all())
            .map_err(|e| failed("save", &program, e))
    }
}

fn sign(bundle: &Path) -> Result<()> {
    /// It takes a moment.
    const LIMIT: Duration = Duration::from_secs(60);
    // Beside the bundle, in the folder that is cleared afterwards.
    let entitlements = bundle.with_extension("entitlements");
    fs::write(&entitlements, ENTITLEMENTS).map_err(|e| failed("write", &entitlements, e))?;
    let mut codesign = Command::new("/usr/bin/codesign");
    codesign.args(["-f", "-s", "-", "-o", "runtime", "--entitlements"]);
    codesign.arg(&entitlements).arg(bundle);
    let output = oc_proc::run_tool(&mut codesign, LIMIT)
        .map_err(|e| OcError::new(Code::Internal, format!("codesign: {e}")).caused_by(e))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    Err(OcError::new(
        Code::Internal,
        format!("codesign {}: {}", output.status, said.trim()),
    ))
}

/// The program a bundle belongs to, or None when it is not ours. Nothing in it may be a link.
pub fn owner(bundle: &Path) -> Option<LauncherFile> {
    let file = bundle.join(FILE);
    if !safe_fs::exists(&file) {
        return None;
    }
    files::read(&file)
        .inspect_err(|e| tracing::debug!("not a launcher: {e}"))
        .ok()
}

/// The name the program had when this bundle was made.
pub fn name_in(bundle: &Path) -> Option<String> {
    let info = Value::from_file(bundle.join(INFO)).ok()?;
    Some(info.as_dictionary()?.get("CFBundleName")?.as_string()?.to_owned())
}

/// The bundle ID of a program's Mac apps.
pub fn id_of(p: ProgramId) -> String {
    format!("{}.{p}", brand::LAUNCHER_ID_PREFIX)
}

/// Without the characters that cannot stand in a property list.
fn display_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'))
        .collect();
    if name.trim().is_empty() {
        safe_name("")
    } else {
        name.trim().into()
    }
}

fn info(name: &str, p: &ProgramEntry) -> Result<Vec<u8>> {
    let id = id_of(p.id);
    let mut info = Dictionary::new();
    for (key, value) in [
        ("CFBundleDisplayName", name),
        ("CFBundleExecutable", "launcher"),
        ("CFBundleIconFile", "icon"),
        ("CFBundleIdentifier", &id),
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("CFBundleName", name),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", "1.0"),
        ("CFBundleVersion", "1"),
        ("LSMinimumSystemVersion", brand::MINIMUM_MACOS),
        ("NSMicrophoneUsageDescription", MICROPHONE),
    ] {
        info.insert(key.into(), value.into());
    }
    if p.class == ProgramClass::Game {
        info.insert("LSApplicationCategoryType".into(), "public.app-category.games".into());
        info.insert("LSSupportsGameMode".into(), true.into());
        info.insert("GCSupportsGameMode".into(), true.into());
    }
    let mut bytes = Vec::new();
    Value::Dictionary(info)
        .to_writer_xml(&mut bytes)
        .map_err(|e| OcError::new(Code::Internal, format!("Info.plist: {e}")).caused_by(e))?;
    Ok(bytes)
}

/// The program's icon. The `.icns` beside its picture is made here and kept, because drawing one takes long. It carries the
/// time of the picture it was made from: an exchanged picture may be older than the one before.
fn icon(l: &Layout, b: BottleId, p: ProgramId, work: &Work) -> Vec<u8> {
    let picture = l.icons(b).join(format!("{p}.png"));
    let kept = l.icons(b).join(format!("{p}.icns"));
    let made = |path: &Path| fs::metadata(path).and_then(|m| m.modified()).ok();
    let draw = || match (made(&picture), made(&kept)) {
        (None, None) => Ok(PLAIN_ICON.into()),
        (Some(time), current) if current != Some(time) => {
            let png = fs::read(&picture).map_err(|e| failed("read", &picture, e))?;
            let icon = oc_shell::icns(&png)?;
            work.put(&icon, time, &kept)?;
            Ok(icon)
        }
        _ => fs::read(&kept).map_err(|e| failed("read", &kept, e)),
    };
    draw().unwrap_or_else(|e: OcError| {
        tracing::warn!(program = %p, "the plain icon is used: {e}");
        PLAIN_ICON.into()
    })
}
