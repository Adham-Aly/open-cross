//! The program inside every generated Mac app: it hands over to the helper and becomes the Windows program.

use oc_model::{LauncherFile, brand};
use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs, io};

// The helper's exit codes for the same faults.
const DAMAGED: u8 = 65;
const MISSING: u8 = 69;
const NOT_STARTED: u8 = 71;

fn main() -> ExitCode {
    let (bundle, file) = match own_bundle() {
        Ok(own) => own,
        Err(e) => {
            eprintln!("launcher: {e}");
            return ExitCode::from(DAMAGED);
        }
    };
    // Comes back only when the helper could not be started.
    let error = Command::new(&file.helper)
        .args(arguments(&file, &bundle, env::args_os().skip(1)))
        .exec();
    eprintln!("launcher: {}: {error}", file.helper.display());
    if env::home_dir().is_some_and(|home| is_installed(&file.helper, &home)) {
        // Opening the app puts the helper back.
        if let Err(e) = Command::new("/usr/bin/open").args(["-b", brand::BUNDLE_ID]).status() {
            eprintln!("launcher: open: {e}");
        }
    }
    ExitCode::from(if error.kind() == io::ErrorKind::NotFound {
        MISSING
    } else {
        NOT_STARTED
    })
}

/// The real path of the bundle this program lies in, wherever it was moved, and what its `launcher.toml` says.
fn own_bundle() -> Result<(PathBuf, LauncherFile), String> {
    let program = env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|e| format!("own path: {e}"))?;
    let bundle = program
        .ancestors()
        .nth(3)
        .ok_or_else(|| format!("{}: not in a bundle", program.display()))?;
    let path = bundle.join("Contents/Resources/launcher.toml");
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((bundle.into(), file))
}

/// What the helper gets. Of our own arguments only those that `launch` knows go on, exactly as they came.
fn arguments(file: &LauncherFile, bundle: &Path, own: impl Iterator<Item = OsString>) -> Vec<OsString> {
    let (bottle, program) = (file.bottle.to_string(), file.program.to_string());
    let mut all: Vec<OsString> = ["launch", "--bottle", &bottle, "--program", &program, "--launcher"]
        .map(Into::into)
        .into();
    all.push(bundle.into());
    let mut own = own;
    while let Some(name) = own.next() {
        if name == "--behind" {
            all.push(name);
        } else if (name == "--file" || name == "--steam-app" || name == "--asked")
            && let Some(value) = own.next()
        {
            all.extend([name, value]);
        }
    }
    all
}

/// Is this helper the installed app's own? One of a development or test folder must never open the real app.
fn is_installed(helper: &Path, home: &Path) -> bool {
    let support = home.join("Library/Application Support").join(brand::SUPPORT_FOLDER);
    helper.parent().and_then(Path::parent).map(Path::as_os_str) == Some(OsStr::new(&support))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_installed_helper_leads_to_the_app() {
        let home = Path::new("/Users/you");
        let support = home.join("Library/Application Support").join(brand::SUPPORT_FOLDER);
        assert!(is_installed(&support.join("bin/opencross-helper"), home));
        assert!(!is_installed(
            &support.join("bin/opencross-helper"),
            Path::new("/Users/other")
        ));
        assert!(!is_installed(
            Path::new("/work/.run/test/support/bin/opencross-helper"),
            home
        ));
        assert!(!is_installed(Path::new("opencross-helper"), home));
    }

    #[test]
    fn only_known_arguments_with_a_value_go_on() {
        let file = LauncherFile {
            schema: 1,
            helper: "/helper".into(),
            bottle: Default::default(),
            program: Default::default(),
            stub_version: "1".into(),
        };
        let given = [
            "-psn_0_1",
            "--file",
            "/a b",
            "--bottle",
            "other",
            "--behind",
            "--steam-app",
            "440",
            "--asked",
            "7",
            "--file",
        ]
        .map(OsString::from);
        let passed = arguments(&file, Path::new("/X.app"), given.into_iter());
        assert_eq!(
            passed[5..],
            [
                "--launcher",
                "/X.app",
                "--file",
                "/a b",
                "--behind",
                "--steam-app",
                "440",
                "--asked",
                "7"
            ]
        );
    }
}
