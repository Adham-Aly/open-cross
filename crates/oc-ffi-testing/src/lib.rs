//! The core for the tests of the interface: the library of `oc-ffi`, and functions that put it on the fake engine in a
//! folder of its own. Never part of the app. `app/Tests/CoreTesting/include/CoreTesting.h` declares them for Swift.
//!
//! Each function returns NULL, or an error as text that `opencross_testing_free` takes back.

use oc_app::{App, GivenEngine, Options, open_launcher};
use oc_bottles::Store;
use oc_model::*;
use oc_testkit::{Behaviour, Pe, TestHome, lay_out_engine};
use opencross_ffi::{CoreApi, EventSink, UniFfiTag, events};
use std::{
    any::Any,
    ffi::{CStr, CString, c_char},
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr,
    sync::Arc,
};
use uniffi::{Handle, Lift, Lower};

/// The folder of one test, with everything the core needs beside it.
pub struct Home {
    home: TestHome,
    path: CString,
}
impl Home {
    fn new(programs: &Path) -> Result<Self> {
        let home = TestHome::new();
        let failed = |e: std::io::Error| OcError::new(Code::Internal, "the folder of a test").caused_by(e);
        lay_out_engine(&engine(&home), &programs.join("oc-fake-wine"))?;
        let own = originals(&home);
        fs::create_dir_all(&own).map_err(failed)?;
        for name in ["opencross-helper", "opencross-launcher"] {
            fs::copy(programs.join(name), own.join(name)).map_err(failed)?;
        }
        // The fake engine knows it by its name.
        fs::write(own.join("oc-runner.exe"), Pe::new(Arch::X64).build()).map_err(failed)?;
        let path = CString::new(
            home.layout
                .support
                .parent()
                .unwrap_or(home.path())
                .as_os_str()
                .as_encoded_bytes(),
        );
        let path = path.map_err(|e| OcError::new(Code::Internal, "the path of a test's folder").caused_by(e))?;
        Ok(Self { home, path })
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        // Makes macOS forget the apps that were built here.
        for program in oc_launchers::paths(&self.home.layout).unwrap_or_default().into_keys() {
            let _ = oc_launchers::remove(&self.home.layout, program);
        }
    }
}

fn engine(home: &TestHome) -> PathBuf {
    home.path().join("given-engine")
}
fn originals(home: &TestHome) -> PathBuf {
    home.path().join("originals")
}

/// Starts the executable of a launcher as macOS would, but without LaunchServices, so nothing can come to the front.
fn open(launcher: &Path, arguments: &[String]) -> Result<()> {
    let mut child = Command::new(launcher.join("Contents/MacOS/launcher"))
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| OcError::new(Code::Internal, format!("start {}", launcher.display())).caused_by(e))?;
    // It becomes the engine. Somebody has to take note of its end, or it stays in the list of processes.
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn core(home: &TestHome, sink: Arc<dyn EventSink>) -> Result<Arc<CoreApi>> {
    let folder = home.path().canonicalize();
    let folder = folder.map_err(|e| OcError::new(Code::Internal, "the folder of a test").caused_by(e))?;
    let mut options = Options::standard(Some(&folder))?;
    options.originals = originals(home);
    options.engine = Box::new(GivenEngine(engine(home)));
    options.opener = Box::new(open);
    let app = App::with(options, events(sink))?;
    app.watch()?;
    Ok(Arc::new(app.into()))
}

/// Puts so many bottles with so many programs each into the library, all shown and with a picture.
fn fill(l: &Layout, bottles: u32, programs: u32) -> Result<()> {
    let store = Store::new(l.clone());
    let picture = include_bytes!("../data/icon.png");
    for number in 1..=bottles {
        let first = format!("Program {number}");
        let mut bottle = oc_testkit::bottle(&first);
        let icons = l.icons(bottle.id);
        store.save(&bottle)?;
        fs::create_dir_all(&icons).map_err(|e| OcError::new(Code::Internal, "the pictures").caused_by(e))?;
        for more in 1..=programs {
            let name = if more == 1 {
                first.clone()
            } else {
                format!("{first} Part {more}")
            };
            let program = oc_testkit::program(&name, &format!(r"C:\Program Files\{first}\{name}.exe"));
            fs::write(icons.join(format!("{}.png", program.id)), picture)
                .map_err(|e| OcError::new(Code::Internal, "the picture of a program").caused_by(e))?;
            bottle.programs.push(program);
        }
        store.update(bottle.id, &mut |b| {
            b.programs.clone_from(&bottle.programs);
            Ok(())
        })?;
    }
    Ok(())
}

/// The real engine, in the folder that `OPENCROSS_HOME` names. What it opens stays behind other windows.
fn real_core(programs: &Path, sink: Arc<dyn EventSink>) -> Result<Arc<CoreApi>> {
    // Never the folders of a real user.
    if std::env::var_os("OPENCROSS_HOME").is_none_or(|h| h.is_empty()) {
        let detail = "set OPENCROSS_HOME to a folder for this work";
        return Err(OcError::new(Code::Internal, detail));
    }
    let mut options = Options::standard(None)?;
    options.originals = programs.into();
    options.opener =
        Box::new(|launcher, arguments| open_launcher(launcher, &[arguments, &["--behind".into()]].concat(), true));
    let app = App::with(options, events(sink))?;
    app.watch()?;
    Ok(Arc::new(app.into()))
}

// ---- for Swift ----

fn text(words: &str) -> *mut c_char {
    CString::new(words.replace('\0', " ")).unwrap_or_default().into_raw()
}

/// A panic must not end the process with all its tests.
fn told(work: impl FnOnce() -> Result<()>) -> *mut c_char {
    let words = |fault: &(dyn Any + Send)| match (fault.downcast_ref::<String>(), fault.downcast_ref::<&str>()) {
        (Some(words), _) => text(words),
        (_, Some(words)) => text(words),
        _ => text("it panicked"),
    };
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(Ok(())) => ptr::null_mut(),
        Ok(Err(e)) => text(&e.to_string()),
        Err(fault) => words(&*fault),
    }
}

/// # Safety
/// `text` ends with a zero byte.
unsafe fn read<'a>(text: *const c_char) -> &'a str {
    // SAFETY: the caller's promise.
    unsafe { CStr::from_ptr(text) }.to_str().unwrap_or_default()
}

/// # Safety
/// `error` came from a function here and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opencross_testing_free(error: *mut c_char) {
    if !error.is_null() {
        // SAFETY: made by `text`.
        drop(unsafe { CString::from_raw(error) });
    }
}

/// `programs`: the folder with the helper, the launcher stub and the fake engine's program.
///
/// # Safety
/// `programs` is text, `home` can be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opencross_testing_home(programs: *const c_char, home: *mut *mut Home) -> *mut c_char {
    told(|| {
        // SAFETY: the caller's promise.
        let made = Home::new(Path::new(unsafe { read(programs) }))?;
        // SAFETY: the caller's promise.
        unsafe { *home = Box::into_raw(Box::new(made)) };
        Ok(())
    })
}

/// The folder. It stays valid as long as `home`.
///
/// # Safety
/// `home` came from `opencross_testing_home`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opencross_testing_path(home: *const Home) -> *const c_char {
    // SAFETY: the caller's promise.
    unsafe { &*home }.path.as_ptr()
}

/// Ends everything that runs in the folder and deletes it.
///
/// # Safety
/// `home` came from `opencross_testing_home` and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opencross_testing_end(home: *mut Home) -> *mut c_char {
    // SAFETY: the caller's promise.
    let home = unsafe { Box::from_raw(home) };
    told(|| {
        drop(home);
        Ok(())
    })
}

/// A core over the folder. `sink` and `core` are handles as the generated Swift code uses them.
///
/// # Safety
/// `home` came from `opencross_testing_home`, `sink` is a handle nobody else uses, `core` can be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opencross_testing_core(home: *const Home, sink: u64, made: *mut u64) -> *mut c_char {
    // SAFETY: the caller's promise.
    unsafe { hand_over(sink, made, |sink| core(&(&*home).home, sink)) }
}

/// The same on the real engine, in the folder that `OPENCROSS_HOME` names. `programs`: the folder with the helper, the
/// launcher stub and the Windows runner.
///
/// # Safety
/// `programs` is text, `sink` is a handle nobody else uses, `made` can be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opencross_testing_real_core(
    programs: *const c_char,
    sink: u64,
    made: *mut u64,
) -> *mut c_char {
    // SAFETY: the caller's promise.
    unsafe { hand_over(sink, made, |sink| real_core(Path::new(read(programs)), sink)) }
}

/// # Safety
/// `sink` is a handle nobody else uses, `made` can be written.
unsafe fn hand_over(
    sink: u64,
    made: *mut u64,
    core: impl FnOnce(Arc<dyn EventSink>) -> Result<Arc<CoreApi>>,
) -> *mut c_char {
    told(|| {
        let sink = <Arc<dyn EventSink> as Lift<UniFfiTag>>::try_lift(Handle::from_raw_unchecked(sink))
            .map_err(|e| OcError::new(Code::Internal, format!("the receiver of events: {e}")))?;
        let core = <Arc<CoreApi> as Lower<UniFfiTag>>::lower(core(sink)?);
        // SAFETY: the caller's promise.
        unsafe { *made = core.as_raw() };
        Ok(())
    })
}

/// Puts so many bottles with so many programs each, which cannot be opened, into the library of a core that is not running.
///
/// # Safety
/// `home` came from `opencross_testing_home`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opencross_testing_fill_bottles(home: *const Home, bottles: u32, programs: u32) -> *mut c_char {
    // SAFETY: the caller's promise.
    told(|| fill(&unsafe { &*home }.home.layout, bottles, programs))
}

/// Writes a Windows program whose behaviour on the fake engine is given as JSON: see `oc_testkit::Behaviour`. One without
/// windows runs as soon as it has started; of others the core waits for the first window.
///
/// # Safety
/// Both are text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opencross_testing_program(
    path: *const c_char,
    behaviour: *const c_char,
    windows: bool,
) -> *mut c_char {
    told(|| {
        // SAFETY: the caller's promise.
        let (path, behaviour) = unsafe { (read(path), read(behaviour)) };
        let failed = |e: std::io::Error| OcError::new(Code::Internal, path).caused_by(e);
        let behaviour: Behaviour = serde_json::from_str(behaviour).map_err(|e| failed(e.into()))?;
        let program = Pe::new(Arch::X64);
        let program = if windows { program } else { program.console() };
        let path = Path::new(path);
        fs::create_dir_all(path.parent().unwrap_or(path)).map_err(failed)?;
        fs::write(path, [program.build(), behaviour.trailer()].concat()).map_err(failed)
    })
}
