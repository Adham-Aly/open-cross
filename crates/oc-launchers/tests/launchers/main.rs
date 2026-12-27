//! Real bundles in a folder below `.run/`. Every one that LaunchServices was told about is taken back at the end.

mod trouble;

use oc_launchers::{build, moved_away, paths, remove, remove_one, repair_all};
use oc_model::*;
use std::collections::BTreeMap;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};
use std::{env, fs, thread};

struct Mac {
    l: Layout,
    dir: tempfile::TempDir,
}

impl Mac {
    /// The path has a space, a quote and an umlaut, as a person's folder may.
    fn new() -> Self {
        let run = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.run");
        let run = run.join(env::var("OC_WP").unwrap_or_else(|_| "oc-launchers".into()));
        fs::create_dir_all(&run).unwrap();
        let dir = tempfile::Builder::new()
            .prefix("it's Jörg ")
            .tempdir_in(run.canonicalize().unwrap())
            .unwrap();
        let mac = Self {
            l: Layout::inside(dir.path()),
            dir,
        };
        mac.install_stub(Path::new("/usr/bin/true"));
        mac
    }

    /// These tests do not start the stub, so any program will do. The real one is tested where it is built.
    fn install_stub(&self, program: &Path) {
        fs::create_dir_all(self.l.stub().parent().unwrap()).unwrap();
        fs::write(self.l.stub(), fs::read(program).unwrap()).unwrap();
        fs::set_permissions(self.l.stub(), fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn set_picture(&self, b: &BottleFile, p: &ProgramEntry, shade: u8) {
        fs::create_dir_all(self.l.icons(b.id)).unwrap();
        fs::write(self.l.icons(b.id).join(format!("{}.png", p.id)), picture(shade)).unwrap();
    }

    /// The names in the launchers folder.
    fn names(&self) -> Vec<String> {
        names(&self.l.launchers)
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        // Also after a failed test, and for bundles that `remove` would not touch.
        for app in apps(self.dir.path()) {
            let tool = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
            let _ = Command::new(tool).arg("-u").arg(app).output();
        }
    }
}

fn apps(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().unwrap().is_dir())
    {
        if entry.path().extension().is_some_and(|e| e == "app") {
            found.push(entry.path());
        } else {
            found.extend(apps(&entry.path()));
        }
    }
    found
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// A square picture. Different shades make different icons.
fn picture(shade: u8) -> Vec<u8> {
    use image::{ImageFormat, Rgba, RgbaImage};
    let mut bytes = std::io::Cursor::new(Vec::new());
    RgbaImage::from_pixel(64, 64, Rgba([shade, 120, 200, 255]))
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn program(name: &str) -> ProgramEntry {
    oc_testkit::program(name, r"C:\Program Files\X\x.exe")
}

fn bottle(programs: Vec<ProgramEntry>) -> BottleFile {
    BottleFile {
        programs,
        ..oc_testkit::bottle("Test")
    }
}

/// Every launcher these tests make goes through this.
fn assert_signed(app: &Path) {
    let check = Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict"])
        .arg(app)
        .output()
        .unwrap();
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stderr));
    // Without both of these macOS refuses the microphone to the program, and asks nobody.
    assert_eq!(entitlements(app), ["com.apple.security.device.audio-input"]);
    let usage = info(app)["NSMicrophoneUsageDescription"].as_string().map(str::len);
    assert!(usage.is_some_and(|length| length > 20));
}

/// What the signature allows the program.
fn entitlements(app: &Path) -> Vec<String> {
    let mut codesign = Command::new("/usr/bin/codesign");
    let shown = codesign.args(["-d", "--entitlements", "-", "--xml"]).arg(app).output();
    let shown = shown.unwrap().stdout;
    if shown.is_empty() {
        return Vec::new();
    }
    let all = plist::Value::from_reader(std::io::Cursor::new(shown)).unwrap();
    let all = all.into_dictionary().unwrap();
    assert!(all.values().all(|v| v.as_boolean() == Some(true)), "{all:?}");
    all.keys().cloned().collect()
}

fn info(app: &Path) -> plist::Dictionary {
    plist::Value::from_file(app.join("Contents/Info.plist"))
        .unwrap()
        .into_dictionary()
        .unwrap()
}

fn launcher_file(app: &Path) -> LauncherFile {
    oc_bottles::files::read(&app.join("Contents/Resources/launcher.toml")).unwrap()
}

/// Changes when the bundle is replaced by another one.
fn identity(app: &Path) -> u64 {
    fs::symlink_metadata(app.join("Contents/MacOS/launcher")).unwrap().ino()
}

/// Every path below a folder with its contents, to show that nothing changed.
fn snapshot(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
        let (path, kind) = (entry.path(), entry.file_type().unwrap());
        if kind.is_dir() {
            all.extend(snapshot(&path));
            all.insert(path, vec![]);
        } else if kind.is_symlink() {
            all.insert(
                path.clone(),
                fs::read_link(&path).unwrap().into_os_string().into_encoded_bytes(),
            );
        } else {
            all.insert(path.clone(), fs::read(&path).unwrap());
        }
    }
    all
}

/// Somebody else's app.
fn foreign(at: &Path, launcher_toml: Option<&str>) {
    fs::create_dir_all(at.join("Contents/Resources")).unwrap();
    fs::write(at.join("Contents/Info.plist"), "theirs").unwrap();
    if let Some(text) = launcher_toml {
        fs::write(at.join("Contents/Resources/launcher.toml"), text).unwrap();
    }
}

#[test]
fn a_bundle_has_all_its_parts_and_a_valid_signature() {
    let mac = Mac::new();
    let mark = Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.quarantine", "0081;0;x;"])
        .arg(mac.l.stub())
        .status();
    assert!(mark.unwrap().success());
    let mut game = program("Jörg's <Best> & \"Größte\" Spiel");
    game.class = ProgramClass::Game;
    let b = bottle(vec![program("Notepad++"), game]);
    mac.set_picture(&b, &b.programs[0], 10);

    let app = build(&mac.l, &b, &b.programs[0]).unwrap();
    assert_eq!(app, mac.l.launchers.join("Notepad++.app"));
    assert_signed(&app);
    let details = Command::new("/usr/bin/codesign")
        .args(["-d", "--verbose=2"])
        .arg(&app)
        .output()
        .unwrap();
    let details = String::from_utf8_lossy(&details.stderr).into_owned();
    assert!(details.contains("(adhoc,runtime)"), "{details}");
    let id = format!("{}.{}", brand::LAUNCHER_ID_PREFIX, b.programs[0].id);
    assert!(details.contains(&format!("Identifier={id}\n")), "{details}");
    let marks = Command::new("/usr/bin/xattr").arg("-lr").arg(&app).output().unwrap();
    assert!(!String::from_utf8_lossy(&marks.stdout).contains("quarantine"));

    let plist = info(&app);
    for (key, value) in [
        ("CFBundleIdentifier", id.as_str()),
        ("CFBundleName", "Notepad++"),
        ("CFBundleDisplayName", "Notepad++"),
        ("CFBundleExecutable", "launcher"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleIconFile", "icon"),
        ("CFBundleVersion", "1"),
        ("CFBundleShortVersionString", "1.0"),
        ("LSMinimumSystemVersion", brand::MINIMUM_MACOS),
        (
            "NSMicrophoneUsageDescription",
            "The program wants to record sound and waits for your answer. If you don’t allow it, it records silence.",
        ),
    ] {
        assert_eq!(plist.get(key).and_then(|v| v.as_string()), Some(value), "{key}");
    }
    assert!(!plist.contains_key("LSSupportsGameMode") && !plist.contains_key("CFBundleDocumentTypes"));

    let file = launcher_file(&app);
    assert_eq!(
        (file.schema, file.helper, file.bottle, file.program),
        (1, mac.l.helper(), b.id, b.programs[0].id)
    );
    let icon = fs::read(app.join("Contents/Resources/icon.icns")).unwrap();
    assert_eq!(
        icon,
        fs::read(mac.l.icons(b.id).join(format!("{}.icns", b.programs[0].id))).unwrap()
    );
    assert!(icon.starts_with(b"icns"));

    let app = build(&mac.l, &b, &b.programs[1]).unwrap();
    assert_signed(&app);
    let plist = info(&app);
    assert_eq!(plist["CFBundleName"].as_string(), Some(b.programs[1].name.as_str()));
    assert_eq!(
        plist["LSApplicationCategoryType"].as_string(),
        Some("public.app-category.games")
    );
    assert_eq!(plist["LSSupportsGameMode"].as_boolean(), Some(true));
    assert_eq!(plist["GCSupportsGameMode"].as_boolean(), Some(true));
    assert!(names(&mac.l.support.join("work")).is_empty());
}

#[test]
fn names_that_are_no_file_names_still_give_an_app() {
    let mac = Mac::new();
    let long = "ä".repeat(300);
    let b = bottle(
        [
            ".../../Escape",
            "a/b:c",
            "",
            " \n\u{1}",
            "Line\nbreak\u{ffff}",
            long.as_str(),
            "🎮",
        ]
        .map(program)
        .into(),
    );
    for p in &b.programs {
        let app = build(&mac.l, &b, p).unwrap();
        assert_eq!(app.parent(), Some(mac.l.launchers.as_path()));
        assert_signed(&app);
        assert!(info(&app)["CFBundleName"].as_string().is_some_and(|n| !n.is_empty()));
    }
    assert_eq!(mac.names().len(), b.programs.len());
    assert_eq!(repair_all(&mac.l, &[b]).unwrap(), 0);
}

#[test]
fn a_taken_name_gets_a_number_and_foreign_apps_stay_untouched() {
    let mac = Mac::new();
    let theirs = mac.l.launchers.join("Editor.app");
    foreign(&theirs, None);
    foreign(
        &mac.l.launchers.join("Paint.app"),
        Some("schema = 1\nhelper = 'not ours'"),
    );
    symlink("/nowhere", mac.l.launchers.join("Chess.app")).unwrap();
    fs::write(mac.l.launchers.join("Plain.app"), "a file").unwrap();
    let before = snapshot(&mac.l.launchers);

    let b = bottle(["editor", "EDITOR", "paint", "Chess", "Plain"].map(program).into());
    let made: Vec<_> = b.programs.iter().map(|p| build(&mac.l, &b, p).unwrap()).collect();
    let made: Vec<_> = made.iter().map(|p| p.file_name().unwrap().to_str().unwrap()).collect();
    assert_eq!(
        made,
        [
            "editor 2.app",
            "EDITOR 3.app",
            "paint 2.app",
            "Chess 2.app",
            "Plain 2.app"
        ]
    );
    // Again: everybody keeps the name they have.
    assert_eq!(repair_all(&mac.l, std::slice::from_ref(&b)).unwrap(), 0);
    for p in &b.programs {
        remove(&mac.l, p.id).unwrap();
    }
    assert_eq!(snapshot(&mac.l.launchers), before);
}

#[test]
fn links_are_never_taken_for_launchers() {
    let mac = Mac::new();
    let b = bottle(vec![program("Chess")]);
    let app = build(&mac.l, &b, &b.programs[0]).unwrap();
    // The app was moved away, with a link in its place, and a bundle that borrows its contents.
    let away = mac.dir.path().join("Chess.app");
    fs::rename(&app, &away).unwrap();
    symlink(&away, &app).unwrap();
    let borrowed = mac.l.launchers.join("Borrowed.app");
    fs::create_dir(&borrowed).unwrap();
    symlink(away.join("Contents"), borrowed.join("Contents")).unwrap();
    let before = (snapshot(&away), snapshot(&mac.l.launchers));
    remove(&mac.l, b.programs[0].id).unwrap();
    assert_eq!((snapshot(&away), snapshot(&mac.l.launchers)), before);
    assert_eq!(repair_all(&mac.l, &[b]).unwrap(), 1);
    assert_eq!(mac.names(), ["Borrowed.app", "Chess 2.app", "Chess.app"]);
    assert_eq!(snapshot(&away), before.0);
}

#[test]
fn a_launcher_the_user_renamed_or_sorted_away_is_found_and_keeps_its_place() {
    let mac = Mac::new();
    let mut b = bottle(vec![program("Chess"), program("Editor")]);
    let chess = build(&mac.l, &b, &b.programs[0]).unwrap();
    let editor = build(&mac.l, &b, &b.programs[1]).unwrap();
    let mine = mac.l.launchers.join("My Game.app");
    let sorted = mac.l.launchers.join("Tools/Text/Editor.app");
    fs::create_dir_all(sorted.parent().unwrap()).unwrap();
    fs::rename(chess, &mine).unwrap();
    fs::rename(editor, &sorted).unwrap();
    assert_eq!(repair_all(&mac.l, std::slice::from_ref(&b)).unwrap(), 0);

    b.programs[0].name = "Chess Pro".into();
    b.programs[1].name = "Better Editor".into();
    assert_eq!(repair_all(&mac.l, std::slice::from_ref(&b)).unwrap(), 2);
    let renamed = sorted.with_file_name("Better Editor.app");
    assert_eq!(mac.names(), ["My Game.app", "Tools"]);
    assert_eq!(names(renamed.parent().unwrap()), ["Better Editor.app"]);
    assert_eq!(info(&mine)["CFBundleName"].as_string(), Some("Chess Pro"));
    assert_signed(&mine);
    assert_signed(&renamed);
    assert_eq!(build(&mac.l, &b, &b.programs[0]).unwrap(), mine);
    let known = paths(&mac.l).unwrap();
    assert_eq!(
        (known.len(), &known[&b.programs[0].id], &known[&b.programs[1].id]),
        (2, &mine, &renamed)
    );

    // A copy made in Finder is one of ours as well.
    let copy = Command::new("/bin/cp")
        .arg("-Rc")
        .arg(&mine)
        .arg(mac.l.launchers.join("My Game copy.app"))
        .status();
    assert!(copy.unwrap().success());
    for p in &b.programs {
        remove(&mac.l, p.id).unwrap();
    }
    assert_eq!(mac.names(), ["Tools"]);
    assert!(names(renamed.parent().unwrap()).is_empty());
}

#[test]
fn the_file_name_follows_the_program() {
    let mac = Mac::new();
    let mut b = bottle(vec![program("Chess 2")]);
    foreign(&mac.l.launchers.join("Go.app"), None);
    build(&mac.l, &b, &b.programs[0]).unwrap();
    for (name, file) in [
        ("chess 2", "chess 2.app"),
        ("Chess", "Chess.app"),
        ("Go", "Go 2.app"),
        ("Go 2", "Go 2.app"),
    ] {
        b.programs[0].name = name.into();
        let app = build(&mac.l, &b, &b.programs[0]).unwrap();
        assert_eq!(app.file_name().unwrap(), file);
        assert_eq!(
            mac.names().iter().filter(|n| *n != "Go.app").collect::<Vec<_>>(),
            [file]
        );
        assert_signed(&app);
    }
}

#[test]
fn hidden_programs_have_their_launcher_in_the_bottle() {
    let mac = Mac::new();
    let mut b = bottle(vec![program("Chess")]);
    let hidden = mac.l.hidden_launchers(b.id);
    b.programs[0].shown = false;
    assert_eq!(build(&mac.l, &b, &b.programs[0]).unwrap(), hidden.join("Chess.app"));
    assert!(!mac.l.launchers.exists());
    b.programs[0].shown = true;
    assert_eq!(repair_all(&mac.l, std::slice::from_ref(&b)).unwrap(), 1);
    assert_eq!((mac.names(), names(&hidden)), (vec!["Chess.app".into()], vec![]));
    b.programs[0].shown = false;
    assert_eq!(repair_all(&mac.l, std::slice::from_ref(&b)).unwrap(), 1);
    assert_eq!((mac.names(), names(&hidden)), (vec![], vec!["Chess.app".into()]));
    remove(&mac.l, b.programs[0].id).unwrap();
    assert!(names(&hidden).is_empty());
}

#[test]
fn removing_twice_or_without_any_folder_is_fine() {
    let mac = Mac::new();
    let b = bottle(vec![program("Chess")]);
    assert!(paths(&mac.l).unwrap().is_empty());
    remove(&mac.l, b.programs[0].id).unwrap();
    build(&mac.l, &b, &b.programs[0]).unwrap();
    remove(&mac.l, b.programs[0].id).unwrap();
    remove(&mac.l, b.programs[0].id).unwrap();
    assert!(mac.names().is_empty());
}

#[test]
fn only_missing_and_outdated_launchers_are_rebuilt() {
    let mut mac = Mac::new();
    let mut b = bottle(vec![program("Chess"), program("Editor")]);
    let repaired = |mac: &Mac, b: &BottleFile| repair_all(&mac.l, std::slice::from_ref(b)).unwrap();
    assert_eq!(repaired(&mac, &b), 2);
    let (chess, editor) = (mac.l.launchers.join("Chess.app"), mac.l.launchers.join("Editor.app"));
    let untouched = identity(&editor);
    assert_eq!(repaired(&mac, &b), 0);

    let resources = chess.join("Contents/Resources");
    let damages: [&dyn Fn(); 6] = [
        &|| fs::remove_dir_all(&chess).unwrap(),
        &|| fs::remove_file(chess.join("Contents/MacOS/launcher")).unwrap(),
        &|| fs::remove_dir_all(chess.join("Contents/_CodeSignature")).unwrap(),
        &|| fs::write(chess.join("Contents/Info.plist"), "no list").unwrap(),
        &|| fs::remove_file(resources.join("icon.icns")).unwrap(),
        &|| fs::set_permissions(chess.join("Contents/MacOS/launcher"), fs::Permissions::from_mode(0o644)).unwrap(),
    ];
    for damage in damages {
        damage();
        assert_eq!(repaired(&mac, &b), 1);
        assert_signed(&chess);
        assert_eq!(repaired(&mac, &b), 0);
    }

    // The first picture, a new one, and one that is no picture at all.
    let plain = fs::read(resources.join("icon.icns")).unwrap();
    for shade in [10, 200] {
        let before = fs::read(resources.join("icon.icns")).unwrap();
        mac.set_picture(&b, &b.programs[0], shade);
        assert_eq!(repaired(&mac, &b), 1);
        assert_ne!(fs::read(resources.join("icon.icns")).unwrap(), before);
        assert_eq!(repaired(&mac, &b), 0);
    }
    // An older picture put back in place counts as well.
    let png = mac.l.icons(b.id).join(format!("{}.png", b.programs[0].id));
    let before = fs::read(resources.join("icon.icns")).unwrap();
    mac.set_picture(&b, &b.programs[0], 10);
    let past = SystemTime::now() - Duration::from_secs(9999);
    fs::File::options()
        .write(true)
        .open(&png)
        .unwrap()
        .set_modified(past)
        .unwrap();
    assert_eq!(repaired(&mac, &b), 1);
    assert_ne!(fs::read(resources.join("icon.icns")).unwrap(), before);
    fs::write(&png, "no picture").unwrap();
    assert_eq!(repaired(&mac, &b), 1);
    assert_eq!(fs::read(resources.join("icon.icns")).unwrap(), plain);
    assert_eq!(repaired(&mac, &b), 0);

    b.programs[0].class = ProgramClass::Game;
    assert_eq!(repaired(&mac, &b), 1);
    assert_eq!(identity(&editor), untouched);

    // Another stub, then a support folder in another place.
    mac.install_stub(Path::new("/usr/bin/false"));
    assert_eq!(repaired(&mac, &b), 2);
    let support = mac.dir.path().join("moved");
    fs::rename(&mac.l.support, &support).unwrap();
    mac.l.support = support;
    assert_eq!(repaired(&mac, &b), 2);
    assert_eq!(launcher_file(&chess).helper, mac.l.helper());

    fs::remove_dir_all(&mac.l.launchers).unwrap();
    assert_eq!(repaired(&mac, &b), 2);
    assert_eq!(mac.names(), ["Chess.app", "Editor.app"]);
}

/// Here with another stub, and signed without entitlements: macOS then refuses the microphone unasked.
#[test]
fn launchers_of_an_earlier_version_are_signed_anew_where_they_are() {
    use std::hash::{DefaultHasher, Hasher};
    let mac = Mac::new();
    let b = bottle(vec![program("Recorder")]);
    let mine = mac.l.launchers.join("My Recorder.app");
    fs::rename(build(&mac.l, &b, &b.programs[0]).unwrap(), &mine).unwrap();
    let mut hasher = DefaultHasher::new();
    hasher.write(&fs::read(mac.l.stub()).unwrap());
    let old = LauncherFile {
        stub_version: format!("{:016x}", hasher.finish()),
        ..launcher_file(&mine)
    };
    oc_bottles::files::write(&mine.join("Contents/Resources/launcher.toml"), &old).unwrap();
    let mut codesign = Command::new("/usr/bin/codesign");
    let signed = codesign.args(["-f", "-s", "-", "-o", "runtime"]).arg(&mine).output();
    assert!(signed.unwrap().status.success());
    assert!(entitlements(&mine).is_empty());

    let before = info(&mine);
    assert_eq!(repair_all(&mac.l, std::slice::from_ref(&b)).unwrap(), 1);
    assert_eq!((mac.names(), info(&mine)), (vec!["My Recorder.app".into()], before));
    assert_signed(&mine);
    assert_eq!(repair_all(&mac.l, &[b]).unwrap(), 0);
}

/// macOS names every app with the ID, wherever it is.
#[test]
fn only_our_own_moved_launchers_are_found() {
    let (mac, other) = (Mac::new(), Mac::new());
    let b = bottle(vec![program("Editor")]);
    let p = &b.programs[0];
    let desktop = mac.dir.path().join("Desktop");
    fs::create_dir_all(desktop.join(".Trash")).unwrap();
    let place = |mac: &Mac, to: &Path| {
        fs::rename(build(&mac.l, &b, p).unwrap(), to).unwrap();
        to.to_owned()
    };
    let moved = place(&mac, &desktop.join("My Editor.app"));
    let others = place(&other, &desktop.join("Of another library.app"));
    let trash = place(&mac, &desktop.join(".Trash/Editor.app"));
    let here = build(&mac.l, &b, p).unwrap();
    let all = [&trash, &others, &here, &moved].map(Clone::clone);
    let found = moved_away(&mac.l, &[p.id], &|id| {
        assert!(id.ends_with(&p.id.to_string()), "{id}");
        all.to_vec()
    });
    assert_eq!(found, [(moved.clone(), p.id)]);
    remove_one(&mac.l, &moved, p.id).unwrap();
    assert_eq!(
        [&moved, &others, &trash, &here].map(|f| f.exists()),
        [false, true, true, true]
    );
}

#[test]
fn a_hundred_launchers_are_checked_quickly() {
    let mac = Mac::new();
    let b = bottle((0..100).map(|n| program(&format!("Program {n}"))).collect());
    // Drawing an icon is slow without optimisation and done once per program, so all get the first one's.
    mac.set_picture(&b, &b.programs[0], 10);
    build(&mac.l, &b, &b.programs[0]).unwrap();
    let icon = |p: &ProgramEntry| mac.l.icons(b.id).join(format!("{}.icns", p.id));
    for p in &b.programs[1..] {
        mac.set_picture(&b, p, 10);
        fs::copy(icon(&b.programs[0]), icon(p)).unwrap();
        let time = fs::metadata(icon(p).with_extension("png")).unwrap().modified().unwrap();
        fs::File::options()
            .write(true)
            .open(icon(p))
            .unwrap()
            .set_modified(time)
            .unwrap();
    }
    let begun = Instant::now();
    assert_eq!(repair_all(&mac.l, std::slice::from_ref(&b)).unwrap(), 99);
    let built = begun.elapsed();
    // The fastest of some, because other work on this Mac may slow any of them down.
    let check = |_| {
        let begun = Instant::now();
        assert_eq!(repair_all(&mac.l, std::slice::from_ref(&b)).unwrap(), 0);
        begun.elapsed()
    };
    let checked = (0..10).map(check).min().unwrap();
    println!("99 launchers built in {built:?}, 100 checked in {checked:?}");
    assert!(checked < built / 4, "built in {built:?}, checked in {checked:?}");
}
