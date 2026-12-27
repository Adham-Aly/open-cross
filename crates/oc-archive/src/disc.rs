//! Disc images, and which file of a disc starts it.

use crate::choose::{Choice, choose_program};
use crate::folder::make_plain;
use crate::io_error;
use crate::places::is_volume_root;
use oc_model::*;
use rustix::fs::{CWD, CloneFlags};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

const HDIUTIL: &str = "/usr/bin/hdiutil";
/// No tool here takes longer than a moment, unless it hangs.
const TOOL_LIMIT: Duration = Duration::from_secs(120);
/// How long programs get to let go of a disc before it is taken away.
const PATIENCE: Duration = Duration::from_secs(10);

/// Detaches when dropped, which takes up to ten seconds while something still uses the disc.
#[derive(Debug)]
pub struct Mounted {
    pub path: PathBuf,
    /// `Mounted` made the folder, so it removes it.
    made_folder: bool,
}

impl Drop for Mounted {
    fn drop(&mut self) {
        if let Err(e) = unmount(&self.path) {
            tracing::warn!("{e}");
        }
        if self.made_folder {
            // Removes only an empty folder.
            let _ = std::fs::remove_dir(&self.path);
        }
    }
}

/// Mounts a disc image read-only at `at`, an empty folder or none, whose parent exists. It does not show in Finder.
///
/// The files are those Windows would see: on discs made for both, the Mac part is ignored. The image can be in use
/// elsewhere at the same time, by Finder or by another `mount`.
pub fn mount(iso: &Path, at: &Path) -> Result<Mounted> {
    mounted(iso, at).map_err(|e| e.about(iso))
}
fn mounted(iso: &Path, at: &Path) -> Result<Mounted> {
    let formats = formats(iso)?;
    let above = at.parent().filter(|_| at.is_absolute());
    let above = above.ok_or_else(|| OcError::new(Code::Internal, format!("{} is not absolute", at.display())))?;

    let made_folder = match std::fs::symlink_metadata(at) {
        Ok(about) if about.is_dir() => {
            if is_volume_root(at)
                || std::fs::read_dir(at)
                    .map_err(|e| io_error("list", at, e))?
                    .next()
                    .is_some()
            {
                return Err(OcError::new(Code::Internal, format!("{} is in use", at.display())));
            }
            false
        }
        Ok(_) => {
            return Err(OcError::new(
                Code::Internal,
                format!("{} is not a folder", at.display()),
            ));
        }
        Err(_) => {
            std::fs::create_dir(at).map_err(|e| io_error("create", at, e))?;
            true
        }
    };
    // From here on every way out detaches what is there and removes the folder.
    let mounted = Mounted {
        path: at.to_path_buf(),
        made_folder,
    };

    // An image on another disk can get the same device twice, and only a mounted disc shows that it is taken. So no other
    // mount may come before this one is done.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let device = Device::attach(iso, above)?;
    let mut failure = String::new();
    for format in formats {
        match format.mount(&device.0, at) {
            // Damaged images can be mounted too, but then their first folder is empty or cannot be read.
            Ok(())
                if is_mounted(at) && std::fs::read_dir(at).is_ok_and(|mut d| d.next().is_some_and(|e| e.is_ok())) =>
            {
                // `mounted` detaches it from now on.
                std::mem::forget(device);
                return Ok(mounted);
            }
            Ok(()) => {
                failure = format!("{format:?}: nothing can be read");
                uncover(at)?;
            }
            Err(e) => failure = e,
        }
    }
    Err(unreadable(iso, failure))
}

/// Detaches the disc at `at`, such as one left by a run that was killed. Fine when no disc is there. Keeps the folder.
pub fn unmount(at: &Path) -> Result<()> {
    if !is_mounted(at) {
        return Ok(());
    }
    let device = device_of(at).ok_or_else(|| {
        OcError::new(
            Code::Internal,
            format!("what is mounted at {} is no disc", at.display()),
        )
    })?;
    uncover(at)?;
    detach(&device)
}

/// Unmounts and leaves the device attached. Detaching alone fails for a disc with partitions, because hdiutil then looks
/// only at those.
fn uncover(at: &Path) -> Result<()> {
    if !is_mounted(at) {
        return Ok(());
    }
    patiently(|force| {
        let mut umount = Command::new("/sbin/umount");
        umount.args(force.then_some("-f")).arg(at);
        umount
    })
}

fn detach(device: &Path) -> Result<()> {
    patiently(|force| {
        let mut hdiutil = Command::new(HDIUTIL);
        hdiutil.arg("detach").arg(device).args(force.then_some("-force"));
        hdiutil
    })
}

fn is_mounted(at: &Path) -> bool {
    std::fs::symlink_metadata(at).is_ok_and(|about| about.is_dir()) && is_volume_root(at)
}

/// The whole disk behind a mounted folder.
fn device_of(at: &Path) -> Option<PathBuf> {
    let about = rustix::fs::statfs(at).ok()?;
    let name: Vec<u8> = about
        .f_mntfromname
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| c.to_ne_bytes()[0])
        .collect();
    let name = String::from_utf8(name).ok()?;
    let number = name.strip_prefix("/dev/disk")?.split('s').next()?;
    whole_disk(&format!("/dev/disk{number}"))
}

/// `/dev/disk4`, but not the partition `/dev/disk4s1` or anything else.
fn whole_disk(name: &str) -> Option<PathBuf> {
    let number = name.strip_prefix("/dev/disk")?;
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then(|| name.into())
}

/// Runs a command again until it succeeds, by force once programs had their time.
fn patiently(command: impl Fn(bool) -> Command) -> Result<()> {
    let start = Instant::now();
    loop {
        let force = start.elapsed() >= PATIENCE;
        match run(&mut command(force)) {
            Ok(_) => return Ok(()),
            Err(e) if force => return Err(OcError::new(Code::Internal, format!("a disc stays attached: {e}"))),
            Err(_) => sleep(Duration::from_millis(500)),
        }
    }
}

/// An attached image of our own that nothing is mounted from yet. Detaches when dropped.
struct Device(PathBuf);

impl Drop for Device {
    fn drop(&mut self) {
        if let Err(e) = detach(&self.0) {
            tracing::warn!("{e}");
        }
    }
}

impl Device {
    /// macOS gives an image that is already attached the same device again, and detaching that would take the disc away
    /// from whoever attached it first. A copy is an image of its own. On the same disk it is a clone, which costs
    /// nothing. It lies in `work` and is unlinked as soon as the device holds it open.
    fn attach(iso: &Path, work: &Path) -> Result<Self> {
        let copy = Copy(work.join(format!(".{}.iso", uuid::Uuid::new_v4())));
        let source = File::open(iso).map_err(|e| io_error("open", iso, e))?;
        if rustix::fs::fclonefileat(&source, CWD, &copy.0, CloneFlags::NOFOLLOW | CloneFlags::NOOWNERCOPY).is_ok() {
            // A locked image makes a locked clone, which could not be removed.
            make_plain(&File::open(&copy.0).map_err(|e| io_error("open", &copy.0, e))?)
                .map_err(|e| io_error("unlock", &copy.0, e))?;
            return Ok(Self(attach(&copy.0)?.device));
        }
        // The image is on another disk. Reading it where it is saves the space, unless it is attached already.
        let image = attach(iso)?;
        if !image.in_use {
            return Ok(Self(image.device));
        }
        std::fs::copy(iso, &copy.0).map_err(|e| io_error("copy", iso, e))?;
        Ok(Self(attach(&copy.0)?.device))
    }
}

struct Copy(PathBuf);

impl Drop for Copy {
    fn drop(&mut self) {
        match std::fs::remove_file(&self.0) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => tracing::warn!("{} stays: {e}", self.0.display()),
            _ => {}
        }
    }
}

struct Image {
    device: PathBuf,
    /// Something is mounted from it, so somebody else attached it.
    in_use: bool,
}

fn attach(image: &Path) -> Result<Image> {
    let image = std::path::absolute(image).map_err(|e| io_error("find", image, e))?;
    let output = run(Command::new(HDIUTIL)
        // As plain sectors: no other image format, encryption or licence text is looked for in it.
        .args([
            "attach",
            "-readonly",
            "-nomount",
            "-noautofsck",
            "-imagekey",
            "diskimage-class=CRawDiskImage",
            "-plist",
        ])
        .arg(&image))
    .map_err(|e| unreadable(&image, e))?;
    parse_attached(&output.stdout).ok_or_else(|| unreadable(&image, "hdiutil did not name a device".into()))
}

fn parse_attached(output: &[u8]) -> Option<Image> {
    let output: plist::Value = plist::from_bytes(output).ok()?;
    let parts = output.as_dictionary()?.get("system-entities")?.as_array()?;
    let text = |part: &plist::Value, key| Some(part.as_dictionary()?.get(key)?.as_string()?.to_owned());
    Some(Image {
        device: parts
            .iter()
            .filter_map(|p| text(p, "dev-entry"))
            .find_map(|name| whole_disk(&name))?,
        in_use: parts.iter().any(|p| text(p, "mount-point").is_some()),
    })
}

fn unreadable(iso: &Path, why: String) -> OcError {
    OcError::new(Code::DiscUnreadable, format!("{}: {why}", iso.display()))
}

/// Runs a system tool that has to succeed. The error is what it said.
fn run(command: &mut Command) -> Result<Output, String> {
    let output = oc_proc::run_tool(command, TOOL_LIMIT);
    let tool = command.get_program().to_string_lossy();
    match output {
        Err(e) => Err(format!("{tool}: {e}")),
        Ok(output) if output.status.success() => Ok(output),
        Ok(output) => Err(format!(
            "{tool}: {}, {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Udf,
    Iso9660,
}

impl Format {
    fn mount(self, device: &Path, at: &Path) -> Result<(), String> {
        let mut command = match self {
            Self::Udf => Command::new("/sbin/mount_udf"),
            Self::Iso9660 => {
                let mut command = Command::new("/sbin/mount_cd9660");
                // Without the Unix names and links that Windows does not know either.
                command.arg("-r");
                command
            }
        };
        run(command
            .args(["-o", "rdonly,nodev,nosuid,nobrowse,noowners"])
            .arg(device)
            .arg(at))
        .map(drop)
    }
}

/// The file systems of a disc image, in the order in which Windows prefers them.
fn formats(iso: &Path) -> Result<Vec<Format>> {
    const SECTOR: usize = 2048;
    let mut start = vec![];
    let mut file = File::open(iso).map_err(|e| io_error("open", iso, e))?;
    // Both kinds describe themselves from sector 16 on.
    file.seek(SeekFrom::Start(16 * SECTOR as u64))
        .and_then(|_| file.take(64 * SECTOR as u64).read_to_end(&mut start))
        .map_err(|e| io_error("read", iso, e))?;
    let has = |mark: &[u8]| start.as_chunks::<SECTOR>().0.iter().any(|sector| &sector[1..6] == mark);
    let mut found = vec![];
    if has(b"NSR02") || has(b"NSR03") {
        found.push(Format::Udf);
    }
    if has(b"CD001") {
        found.push(Format::Iso9660);
    }
    if found.is_empty() {
        Err(unreadable(iso, "neither UDF nor ISO 9660".into()))
    } else {
        Ok(found)
    }
}

/// What starts a mounted disc: the program its `autorun.inf` names, else `setup.exe` and the like beside it, else what
/// `choose_program` finds.
pub fn disc_start(root: &Path) -> Result<Choice> {
    match oc_inspect::inspect(root)?.kind {
        FileKind::Disc { start: Some(start) } => Ok(Choice::One(start)),
        _ => choose_program(root, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_device_is_found_among_its_partitions() {
        let list = |entries: &str| {
            let text = "<plist version=\"1.0\"><dict><key>system-entities</key><array>";
            parse_attached(format!("{text}{entries}</array></dict></plist>").as_bytes())
        };
        let part = "<dict><key>dev-entry</key><string>/dev/disk12s2</string>\
                    <key>mount-point</key><string>/Volumes/X</string></dict>";
        let whole = "<dict><key>dev-entry</key><string>/dev/disk12</string></dict>";
        let found = list(&format!("{part}{whole}")).unwrap();
        assert_eq!((found.device, found.in_use), ("/dev/disk12".into(), true));
        assert!(!list(whole).unwrap().in_use);
        assert!(list(part).is_none());
        assert!(parse_attached(b"hdiutil: no").is_none());
    }
}
