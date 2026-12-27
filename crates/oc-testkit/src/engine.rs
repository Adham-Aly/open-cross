//! A folder that looks like the engine, with `oc-fake-wine` for its programs.

use oc_model::*;
use std::{
    collections::BTreeMap,
    env, fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, PoisonError},
};

/// What `wine --version` prints.
pub const ENGINE_VERSION: &str = "wine-12.0-rc3-115-g52c2fe40267";

const INFO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>wine</string>
  <key>CFBundleIdentifier</key><string>local.opencross.fake-engine</string>
  <key>CFBundleName</key><string>Fake engine</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSUIElement</key><true/>
</dict>
</plist>
"#;

/// Lays out an engine folder at `dir` whose programs are `oc-fake-wine`: `dir/wine/bin/wine` and so on.
pub fn fake_engine(dir: &Path) -> Result<()> {
    lay_out_engine(dir, &built_program("oc-fake-wine")?)
}

/// The same with a given `oc-fake-wine`.
pub fn lay_out_engine(dir: &Path, program: &Path) -> Result<()> {
    lay_out(dir, program)
        .map_err(|e| OcError::new(Code::Internal, format!("fake engine in {}", dir.display())).caused_by(e))
}

fn lay_out(dir: &Path, program: &Path) -> io::Result<()> {
    let wine = dir.join("wine");
    let contents = wine.join("wine.app/Contents");
    let inner = contents.join("SharedSupport/wine");
    for folder in [
        contents.join("MacOS"),
        inner.join("bin"),
        inner.join("lib/wine/dxgi/dxmt"),
        inner.join("lib/wine/dxgi/mullion"),
        inner.join("share/licenses"),
    ] {
        fs::create_dir_all(folder)?;
    }
    let mono = inner.join("share/wine/mono/wine-mono-11.3.0");
    fs::create_dir_all(&mono)?;
    fs::write(mono.join("version"), "11.3.0\n")?;
    fs::write(contents.join("Info.plist"), INFO)?;
    // Copies, not links: a process is recognised by the path of its executable.
    fs::copy(program, contents.join("MacOS/wine"))?;
    fs::copy(program, inner.join("bin/wineserver"))?;
    symlink("../../../MacOS/wine", inner.join("bin/wine"))?;
    for name in ["msiexec", "notepad", "regedit", "wineboot", "winecfg"] {
        symlink("wine", inner.join("bin").join(name))?;
    }
    for name in ["bin", "lib", "share"] {
        symlink(
            Path::new("wine.app/Contents/SharedSupport/wine").join(name),
            wine.join(name),
        )?;
    }
    Ok(())
}

/// One of our own programs, such as `opencross-helper`. Cargo does not build them for the tests of other crates, so this does.
pub fn built_program(name: &str) -> Result<PathBuf> {
    // For the whole time of a build, so that two tests do not build the same.
    static BUILT: Mutex<BTreeMap<String, Result<PathBuf, String>>> = Mutex::new(BTreeMap::new());
    let mut built = BUILT.lock().unwrap_or_else(PoisonError::into_inner);
    let result = built.entry(name.into()).or_insert_with(|| build(name));
    result
        .clone()
        .map_err(|why| OcError::new(Code::Internal, format!("building {name}: {why}")))
}

fn build(name: &str) -> Result<PathBuf, String> {
    // This program is <target folder>/<profile>/deps/<name>, or one folder higher when it is not a test.
    let me = env::current_exe().map_err(|e| e.to_string())?;
    let mut folders = me.ancestors().skip(1);
    let profile = folders.find(|folder| folder.file_name().is_some_and(|n| n != "deps" && n != "examples"));
    let (profile, target) = profile
        .zip(folders.next())
        .ok_or("the test runs in an unknown folder")?;
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.args([
        "build",
        "--quiet",
        "--locked",
        "--offline",
        "--package",
        name,
        "--target-dir",
    ]);
    command.arg(target).current_dir(env!("CARGO_MANIFEST_DIR"));
    if profile.file_name().is_some_and(|name| name == "release") {
        command.arg("--release");
    }
    let output = command.output().map_err(|e| e.to_string())?;
    let program = profile.join(name);
    match output.status.success() && program.is_file() {
        true => Ok(program),
        false => Err(String::from_utf8_lossy(&output.stderr).into_owned()),
    }
}
