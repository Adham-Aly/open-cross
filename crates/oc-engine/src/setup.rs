//! Getting the engine: download, check, unpack, template.

use crate::{
    Mach9, Release, engine_id, io_error, release, releases, releases::this_macs, runs_here, server_base, work_folder,
};
use oc_model::*;
use rustix::{
    fs::{FlockOperation, flock},
    io::Errno,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

/// Room for the unpacked engine and for the template.
const ENGINE_SPACE: u64 = 1_400_000_000;
pub(crate) const TEMPLATE_SPACE: u64 = 1_000_000_000;
/// With less than this, a step that failed has failed because of it.
const NEARLY_FULL: u64 = 100_000_000;

/// What this Mac's engine needs: the engine first, then what its archive lacks.
pub fn downloads() -> Vec<Download> {
    this_macs().downloads()
}

/// Those of an earlier engine that this Mac's has no use for.
pub fn outdated_downloads(id: &EngineId) -> Vec<Download> {
    let needed = downloads();
    let mut old = release(id).map(Release::downloads).unwrap_or_default();
    old.retain(|d| needed.iter().all(|n| n.sha256 != d.sha256));
    old
}

/// What the `ready` file says when the engine and its template are those of this version of the app.
pub fn ready_mark() -> String {
    mark(this_macs())
}

fn mark(release: &Release) -> String {
    format!("{} template {}", release.archive.sha256, release.template)
}

fn is_marked(l: &Layout, id: &EngineId, release: &Release) -> bool {
    fs::read_to_string(l.engine_ready(id)).is_ok_and(|text| text == mark(release))
}

/// Is this Mac's engine there, with its template? Reads one small file and starts nothing.
pub fn is_ready(l: &Layout) -> bool {
    is_ready_as(l, &engine_id())
}

/// The same for any engine, for example the one from before an update of macOS.
pub fn is_ready_as(l: &Layout, id: &EngineId) -> bool {
    release(id).is_some_and(|release| is_marked(l, id, release))
        // Somebody may have cleaned up.
        && l.engine(id).join("wine/bin/wine").is_file()
        && l.template(id).is_dir()
}

/// The engine to work with now. After an update of macOS that is the earlier one, until this Mac's own is ready.
pub fn in_use(l: &Layout) -> EngineId {
    let ready = releases().iter().find(|r| runs_here(&r.id) && is_ready_as(l, &r.id));
    ready.map_or_else(engine_id, |r| r.id.clone())
}

/// Download or import, check, unpack, build the template, write `ready`. Safe to call again after any interruption, and
/// repairs what is damaged, missing or from an older version of the app: only that is downloaded, unless it is in the archive.
/// `local`: a folder written by `export`, or the engine archive alone (Gecko is then downloaded).
pub fn set_up(l: &Layout, f: &dyn Fetcher, local: Option<&Path>, p: &dyn Progress, c: &CancelToken) -> Result<()> {
    let engine = Mach9::new(l.clone(), engine_id(), server_base());
    let l = &engine.layout;
    let _turn = take_turn(l, c)?;
    p.report(Step::Checking, 0, None);
    let has_engine = match engine.check() {
        Ok(()) => true,
        Err(e) if matches!(e.code, Code::EngineDamaged | Code::EngineMissing) => {
            tracing::info!(reason = %e, "the engine has to be unpacked");
            false
        }
        Err(e) => return Err(e),
    };
    let is_current = is_marked(l, engine.id(), engine.release);
    let has_template = is_current && engine.has_template();
    if has_engine && has_template {
        return Ok(());
    }
    // With an older mark nothing is ready for a new bottle, but with a good engine the programs that are there still open.
    if is_current || !has_engine {
        match fs::remove_file(l.engine_ready(engine.id())) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(io_error("removing the ready mark", e)),
            _ => {}
        }
    }
    let mut wanted = Vec::new();
    let mut space = 0;
    if !has_engine {
        wanted.push(engine.release.archive.clone());
        wanted.extend(engine.release.mono.clone());
        space += ENGINE_SPACE;
    }
    if !has_template {
        wanted.extend(engine.release.gecko.packages().map(Download::clone));
        space += TEMPLATE_SPACE;
    }
    let missing = wanted.iter().filter(|d| !l.archive(&d.sha256, &d.file_name).exists());
    oc_fetch::require_space(&l.support, space + missing.map(|d| d.size).sum::<u64>())?;

    let files = get(f, &engine.release.archive, &wanted, local, p, c)?;
    if !has_engine {
        let (archive, others) = files
            .split_first()
            .ok_or_else(|| OcError::new(Code::Internal, "no engine archive"))?;
        let mono = engine.release.mono.as_ref().and(others.first());
        install_engine(&engine, l, archive, mono, p, c)?;
    }
    finish(&engine, has_template, p, c)
}

/// For tests: makes the template of an engine from [`Mach9::with_engine`] and marks it as ready, without any download.
pub fn set_up_given(engine: &Mach9, p: &dyn Progress, c: &CancelToken) -> Result<()> {
    let _turn = take_turn(&engine.layout, c)?;
    engine.check()?;
    let has_template = is_marked(&engine.layout, engine.id(), engine.release) && engine.has_template();
    if !has_template {
        oc_fetch::require_space(&engine.layout.support, NEARLY_FULL)?;
    }
    finish(engine, has_template, p, c)
}

/// Few programs say that the disk is full when they fail because of that, and it can fill up after the check at the start.
/// `need`: what the step takes in all.
pub(crate) fn or_disk_full(e: OcError, at: &Path, need: u64) -> OcError {
    if e.code == Code::Cancelled || oc_fetch::require_space(at, NEARLY_FULL).is_ok() {
        return e;
    }
    oc_fetch::disk_full(at, Some(need)).caused_by(e)
}

/// Held until the returned file is closed: two at once would work in the same folders. The second one then finds everything
/// done.
fn take_turn(l: &Layout, c: &CancelToken) -> Result<File> {
    let engines = l.support.join("engines");
    let failed = |e| io_error("waiting for another setup", e);
    fs::create_dir_all(&engines).map_err(failed)?;
    let folder = File::open(&engines).map_err(failed)?;
    loop {
        match flock(&folder, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(folder),
            Err(Errno::WOULDBLOCK) => thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(failed(e.into())),
        }
        c.check()?;
    }
}

fn finish(engine: &Mach9, has_template: bool, p: &dyn Progress, c: &CancelToken) -> Result<()> {
    if !has_template {
        engine.replace_template(p, c)?;
    }
    // `ready` promises that everything before it is on the disk.
    rustix::fs::sync();
    let folder = engine.layout.engine(engine.id());
    write_text(&folder, "ready", &mark(engine.release))
}

/// The wanted files into the archive, from `local` as far as it has them. Returns where they are.
fn get(
    f: &dyn Fetcher,
    engine: &Download,
    wanted: &[Download],
    local: Option<&Path>,
    p: &dyn Progress,
    c: &CancelToken,
) -> Result<Vec<PathBuf>> {
    let total = wanted.iter().map(|d| d.size).sum();
    let mut before = 0;
    let mut files = Vec::new();
    for d in wanted {
        let is_engine = d == engine;
        let file = match local {
            Some(folder) if folder.is_dir() => {
                let file = folder.join(&d.file_name);
                if !file.exists() && is_engine {
                    return Err(OcError::new(Code::NotFound, format!("{} is missing", file.display()))
                        .with("name", &d.file_name));
                }
                file.exists().then_some(file)
            }
            Some(file) => is_engine.then(|| file.to_owned()),
            None => None,
        };
        let got = match &file {
            Some(file) => {
                p.report(Step::Checking, before, Some(total));
                f.import(d, file)
            }
            None => f.fetch(d, &Shifted { p, before, total }, c),
        };
        files.push(got.map_err(|mut e| {
            e.code = match e.code {
                Code::DownloadFailed => Code::EngineDownload,
                Code::HashMismatch => Code::EngineDamaged,
                other => other,
            };
            e
        })?);
        before += d.size;
        c.check()?;
    }
    Ok(files)
}

/// Several downloads as one.
struct Shifted<'a> {
    p: &'a dyn Progress,
    before: u64,
    total: u64,
}
impl Progress for Shifted<'_> {
    fn report(&self, step: Step, done: u64, total: Option<u64>) {
        match step {
            Step::Downloading => self.p.report(step, self.before + done, Some(self.total)),
            _ => self.p.report(step, done, total),
        }
    }
}

/// A damaged engine stays until the new one is complete: programs may still run with it.
fn install_engine(
    engine: &Mach9,
    l: &Layout,
    archive: &Path,
    mono: Option<&PathBuf>,
    p: &dyn Progress,
    c: &CancelToken,
) -> Result<()> {
    let folder = l.engine(engine.id());
    let wine = folder.join("wine");
    // A fixed name, so that the next call finds what an interrupted one left.
    let unpacked = work_folder(l)?.join(format!("unpack-{}", engine.id().0));
    clear(&unpacked)?;
    fs::create_dir(&unpacked).map_err(|e| io_error("creating a folder to unpack in", e))?;
    let all = unpack(archive, &unpacked, p, c).and_then(|()| match mono {
        Some(mono) => {
            let folder = unpacked.join("wine/share/wine/mono");
            fs::create_dir_all(&folder).map_err(|e| io_error("creating the folder of Wine Mono", e))?;
            unpack(mono, &folder, p, c)
        }
        None => Ok(()),
    });
    if let Err(e) = all {
        let e = or_disk_full(e, &unpacked, ENGINE_SPACE);
        clear(&unpacked)?;
        return Err(e);
    }
    fs::create_dir_all(&folder).map_err(|e| io_error("creating the engine folder", e))?;
    match fs::rename(&wine, unpacked.join("old")) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(io_error("moving the damaged engine away", e)),
        _ => {}
    }
    fs::rename(unpacked.join("wine"), &wine).map_err(|e| io_error("moving the engine into place", e))?;
    clear(&unpacked)?;
    p.report(Step::Checking, 0, None);
    engine.check()
}

/// When this app dies, its `tar` does not: until that has ended, new files keep appearing while the old ones are removed.
fn clear(folder: &Path) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        match fs::remove_dir_all(folder) {
            Err(e) if e.kind() == ErrorKind::DirectoryNotEmpty && Instant::now() < end => {
                thread::sleep(Duration::from_millis(100));
            }
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(io_error("removing an unpacked engine", e)),
            _ => return Ok(()),
        }
    }
}

/// The archive is standard input: its position, which we share, tells how far `tar` is.
fn unpack(archive: &Path, into: &Path, p: &dyn Progress, c: &CancelToken) -> Result<()> {
    c.check()?;
    let failed = |e| io_error("unpacking the engine", e);
    // `tar` passes a browser's quarantine mark on to every file, and macOS then asks about each program. This archive is our
    // own copy with the expected hash, and the signature of what comes out is checked next.
    match rustix::fs::removexattr(archive, "com.apple.quarantine") {
        Ok(()) | Err(Errno::NOATTR) => {}
        Err(e) => return Err(failed(e.into())),
    }
    let mut file = File::open(archive).map_err(failed)?;
    let size = file.metadata().map_err(failed)?.len();
    let mut errors = tempfile::tempfile_in(into).map_err(failed)?;
    let mut tar = Command::new("/usr/bin/tar")
        .args(["-x", "-f", "-", "-C"])
        .arg(into)
        .env_clear()
        .env("LANG", "en_US.UTF-8")
        .stdin(file.try_clone().map_err(failed)?)
        .stdout(Stdio::null())
        .stderr(errors.try_clone().map_err(failed)?)
        .spawn()
        .map_err(failed)?;
    let status = loop {
        if let Some(status) = tar.try_wait().map_err(failed)? {
            break status;
        }
        if let Err(cancelled) = c.check() {
            let _ = tar.kill();
            tar.wait().map_err(failed)?;
            return Err(cancelled);
        }
        p.report(Step::Unpacking, file.stream_position().map_err(failed)?, Some(size));
        thread::sleep(Duration::from_millis(100));
    };
    if status.success() {
        return Ok(());
    }
    let mut words = String::new();
    errors.rewind().map_err(failed)?;
    errors.take(4096).read_to_string(&mut words).map_err(failed)?;
    Err(OcError::new(
        Code::EngineDamaged,
        format!("tar: {status}: {}", words.trim()),
    ))
}

/// Writes the files of this Mac's engine and `SHA256SUMS` to `folder`. `set_up` accepts that folder as `local`.
pub fn export(l: &Layout, folder: &Path) -> Result<()> {
    let all = downloads();
    for d in &all {
        let file = l.archive(&d.sha256, &d.file_name);
        if !file.is_file() {
            return Err(OcError::new(
                Code::EngineMissing,
                format!("{} is missing", file.display()),
            ));
        }
    }
    fs::create_dir_all(folder).map_err(|e| io_error("creating the folder", e))?;
    oc_fetch::require_space(folder, all.iter().map(|d| d.size).sum())?;
    for d in &all {
        let mut hash = Sha256::new();
        let is_right = write_new(folder, &d.file_name, |out| {
            let mut from = File::open(l.archive(&d.sha256, &d.file_name))?;
            let mut buffer = vec![0; 1 << 20];
            loop {
                match from.read(&mut buffer)? {
                    0 => break,
                    n => {
                        hash.update(&buffer[..n]);
                        out.write_all(&buffer[..n])?;
                    }
                }
            }
            let hash: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
            Ok(hash == d.sha256)
        })?;
        if !is_right {
            return Err(OcError::new(
                Code::EngineDamaged,
                format!("the saved {} has changed", d.file_name),
            ));
        }
    }
    let sums: String = all.iter().map(|d| format!("{}  {}\n", d.sha256, d.file_name)).collect();
    write_text(folder, "SHA256SUMS", &sums)
}

fn write_text(folder: &Path, name: &str, text: &str) -> Result<()> {
    write_new(folder, name, |file| file.write_all(text.as_bytes()).map(|()| true)).map(drop)
}

/// A file that appears complete, and only when `fill` says that it may. Returns what that says.
fn write_new(folder: &Path, name: &str, fill: impl FnOnce(&mut NamedTempFile) -> io::Result<bool>) -> Result<bool> {
    let write = || {
        let mut file = NamedTempFile::new_in(folder)?;
        let is_right = fill(&mut file)?;
        if is_right {
            file.as_file().sync_all()?;
            file.persist(folder.join(name))?;
        }
        Ok(is_right)
    };
    write().map_err(|e| io_error(&format!("writing {name}"), e))
}

#[cfg(test)]
mod tests;
