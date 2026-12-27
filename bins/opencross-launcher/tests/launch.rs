//! A launcher as `oc-launchers` makes it, with the real stub in it. The helper is a script that notes what it was given.
//! The stub is started directly, not through LaunchServices, so nothing appears on the screen.

use assert_cmd::Command;
use oc_model::*;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::{env, fs};

struct Mac {
    l: Layout,
    b: BottleFile,
    app: PathBuf,
    dir: tempfile::TempDir,
}

impl Mac {
    fn new() -> Self {
        let run = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.run");
        let run = run.join(env::var("OC_WP").unwrap_or_else(|_| "opencross-launcher".into()));
        fs::create_dir_all(&run).unwrap();
        let dir = tempfile::Builder::new()
            .prefix("it's \"Jörg\" ")
            .tempdir_in(run.canonicalize().unwrap())
            .unwrap();
        let l = Layout::inside(dir.path());
        fs::create_dir_all(l.stub().parent().unwrap()).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_opencross-launcher"), l.stub()).unwrap();
        let mut b = oc_testkit::bottle("Größe");
        b.programs = vec![oc_testkit::program(
            "Größe \"messen\" & mehr",
            r"C:\Program Files\X\x.exe",
        )];
        let app = oc_launchers::build(&l, &b, &b.programs[0]).unwrap();
        Self { l, b, app, dir }
    }

    /// Writes down its arguments and its process, then ends with a code of its own.
    fn install_helper(&self) {
        let script = "#!/bin/sh\nprintf '%s\\0' \"$@\" >\"$0.arguments\"\necho \"$$\" >\"$0.pid\"\nexit 42\n";
        fs::write(self.l.helper(), script).unwrap();
        fs::set_permissions(self.l.helper(), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// What the helper got, without the empty piece after the last end mark.
    fn arguments(&self) -> Vec<Vec<u8>> {
        let text = fs::read(self.l.helper().with_file_name("opencross-helper.arguments")).unwrap();
        text.strip_suffix(b"\0")
            .unwrap()
            .split(|b| *b == 0)
            .map(<[u8]>::to_vec)
            .collect()
    }

    fn expected(&self, app: &Path, own: &[&OsStr]) -> Vec<Vec<u8>> {
        let (bottle, program) = (self.b.id.to_string(), self.b.programs[0].id.to_string());
        let mut all: Vec<&OsStr> = ["launch", "--bottle", &bottle, "--program", &program, "--launcher"]
            .map(OsStr::new)
            .into();
        all.push(app.as_os_str());
        all.extend(own);
        all.into_iter().map(|a| a.as_bytes().to_vec()).collect()
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        // Makes LaunchServices forget it. The folder goes by itself.
        let _ = oc_launchers::remove(&self.l, self.b.programs[0].id);
    }
}

fn stub(app: &Path) -> Command {
    Command::new(app.join("Contents/MacOS/launcher"))
}

#[test]
fn the_helper_gets_exactly_what_the_launcher_got() {
    let mac = Mac::new();
    mac.install_helper();
    let check = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict"])
        .arg(&mac.app)
        .status();
    assert!(check.unwrap().success());

    stub(&mac.app).assert().code(42).stderr("");
    assert_eq!(mac.arguments(), mac.expected(&mac.app, &[]));

    // Spaces, quotes, umlauts, a line break, nothing at all, and bytes that are no text.
    let own = [
        "--file",
        "/a b/it's \"ü\" $HOME `x` \\.txt",
        "--file",
        "",
        "--file",
        "--steam-app",
        "--steam-app",
        "440",
    ];
    let mut own: Vec<&OsStr> = own.map(OsStr::new).into();
    own.extend([OsStr::new("--file"), OsStr::from_bytes(b"/line\nbreak \xff")]);
    stub(&mac.app).args(&own).assert().code(42);
    assert_eq!(mac.arguments(), mac.expected(&mac.app, &own));

    stub(&mac.app)
        .args(["-psn_0_1", "--bottle", "x", "--steam-app", "7", "/file", "--file"])
        .assert()
        .code(42);
    assert_eq!(
        mac.arguments(),
        mac.expected(&mac.app, &["--steam-app", "7"].map(OsStr::new))
    );
}

#[test]
fn the_helper_takes_over_the_process() {
    let mac = Mac::new();
    mac.install_helper();
    let mut child = std::process::Command::new(mac.app.join("Contents/MacOS/launcher"))
        .spawn()
        .unwrap();
    child.wait().unwrap();
    let pid = fs::read_to_string(mac.l.helper().with_file_name("opencross-helper.pid")).unwrap();
    assert_eq!(pid.trim(), child.id().to_string());
}

#[test]
fn a_moved_or_linked_launcher_works_and_names_its_real_place() {
    let mac = Mac::new();
    mac.install_helper();
    let moved = mac.dir.path().join("Mein Spiel.app");
    fs::rename(&mac.app, &moved).unwrap();
    stub(&moved).assert().code(42);
    assert_eq!(mac.arguments(), mac.expected(&moved, &[]));

    let link = mac.dir.path().join("link.app");
    symlink(&moved, &link).unwrap();
    stub(&link).assert().code(42);
    assert_eq!(mac.arguments(), mac.expected(&moved, &[]));
    fs::rename(&moved, &mac.app).unwrap();
}

#[test]
fn faults_have_the_helpers_exit_codes() {
    let mac = Mac::new();
    // This helper is not in the standard place, so the stub must not open the app.
    stub(&mac.app).assert().code(69);
    fs::write(mac.l.helper(), "not a program").unwrap();
    stub(&mac.app).assert().code(71);

    let file = mac.app.join("Contents/Resources/launcher.toml");
    let text = fs::read(&file).unwrap();
    fs::write(&file, "schema = ").unwrap();
    stub(&mac.app).assert().code(65);
    fs::write(&file, text).unwrap();
    Command::new(env!("CARGO_BIN_EXE_opencross-launcher")).assert().code(65);
}
