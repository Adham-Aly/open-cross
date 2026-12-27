//! The name a program has in the menu bar. The engine calls itself Mach9 there: macOS takes that name from inside the engine's
//! own file. Only a translation counts more, and macOS looks for one in the folder the engine was started from. So a program
//! starts through a link in a folder that holds such a translation, with the program's name in it.
//!
//! The programs it starts are no concern of that link: the engine starts them from the folder in which it finds its own
//! `ntdll.so`. Therefore the link leads to a second folder. It looks like the engine's app: a few of its files are there as
//! copies, which share their space with the originals, and links lead to all others.

use crate::{icon, support};
use oc_bottles::{files, safe_fs};
use oc_model::*;
use plist::{Dictionary, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The engine goes by the name of this file: under another one it would look for a program that is called so.
const LOADER: &str = "Contents/MacOS/wine";
/// The second folder, inside the first.
const OTHERS: &str = "others";
/// Tells macOS which app a program belongs to, before what stands inside the engine's own file.
const IDENTITY: &str = "Contents/Info.plist";

/// Where an engine keeps its app and what belongs to that.
struct Shape {
    /// So many folders above the loader begins what the second folder looks like.
    up: usize,
    /// The engine's app in there.
    app: &'static str,
    /// The engine looks for everything else from where these really are, so links would lead back to its own app.
    copies: [&'static str; 4],
}

const SHAPES: [Shape; 2] = [
    // Everything is inside the app.
    Shape {
        up: 3,
        app: "",
        copies: [
            LOADER,
            "Contents/SharedSupport/wine/lib/wine/aarch64-unix/ntdll.so",
            // They belong to the signature of the first.
            IDENTITY,
            "Contents/embedded.provisionprofile",
        ],
    },
    // The app lies beside the library, as in 0.4.0.
    Shape {
        up: 7,
        app: "lib/wine/aarch64-unix/wine.app",
        copies: [
            "lib/wine/aarch64-unix/wine.app/Contents/MacOS/wine",
            "lib/wine/aarch64-unix/ntdll.so",
            "lib/wine/aarch64-unix/wine.app/Contents/Info.plist",
            "lib/wine/aarch64-unix/wine.app/Contents/embedded.provisionprofile",
        ],
    },
];
/// The seal of the engine's own app, and its second way to the loader.
const LEFT_OUT: [&str; 3] = ["_CodeSignature", "CodeResources", "wine"];

/// Gives the folders of a program its icon. They have been prepared.
pub fn show_icon(layout: &Layout, bottle: BottleId, program: ProgramId, launcher: Option<&Path>) -> Result<()> {
    let own = folder(layout, bottle, program);
    let kept = layout.icons(bottle).join(format!("{program}.icns"));
    // That of its Mac app is there for programs without a picture too.
    let of_app = launcher.map(|app| app.join("Contents/Resources/icon.icns"));
    let Some(icon) = of_app.into_iter().chain([kept]).find(|icon| icon.is_file()) else {
        return Ok(());
    };
    let others = SHAPES.iter().map(|shape| own.join(OTHERS).join(shape.app));
    for app in others.chain([own.clone()]).filter(|app| app.join(LOADER).exists()) {
        icon::give(&app, &icon)?;
    }
    Ok(())
}

/// Prepares the folder and returns the link in it that leads to `engine`. The folder is outside the tree, so that programs
/// cannot change it. Every part of it is replaced at once and by itself, because the same program may be starting already.
///
/// `server`: of the session that the program joins. It opens the engine's libraries for the program, so it has to be able to read
/// the folder. One that an older version of ours has started is not, and then only the first process gets the name.
///
/// `identity`: the engine's own, where its file bears the name of another app ([`oc_engine::Mach9::info_plist`]).
pub fn prepare(
    layout: &Layout,
    bottle: BottleId,
    program: ProgramId,
    name: &str,
    engine: &Path,
    identity: Option<&Path>,
    server: Option<i32>,
) -> Result<PathBuf> {
    let own = folder(layout, bottle, program);
    safe_fs::create_dir_all(&own)?;
    let is_open = server.is_none_or(|server| oc_sandbox::may_read(server, &own));
    let others = own.join(OTHERS);
    let copied = if is_open { copy_app(engine, &others) } else { Ok(None) };
    let loader = match copied.and_then(|app| match app {
        // Those of the engine's programs that never show a window must not come into the Dock.
        Some(app) => write_name(&app, name, true).map(|()| Some(app.join(LOADER))),
        None => Ok(None),
    }) {
        Ok(loader) => loader,
        Err(e) => {
            tracing::warn!("programs it starts go by the engine's name: {}", support::describe(&e));
            None
        }
    };
    // With `true` the engine would make its usual menu, but macOS does not bring such a program to the front.
    write_name(&own, name, false)?;
    if let Err(e) = identify(&own, identity) {
        tracing::warn!("macOS takes the program for another app: {}", support::describe(&e));
    }
    let link = own.join(LOADER);
    safe_fs::create_dir_all(link.parent().expect("a file in a folder"))?;
    if safe_fs::link(loader.as_deref().unwrap_or(engine), &link)? {
        Ok(link)
    } else {
        Err(OcError::new(Code::BadData, format!("{} is no link", link.display())))
    }
}

/// Also takes away what is there for an engine that the bottle had before.
fn identify(own: &Path, identity: Option<&Path>) -> Result<()> {
    let place = own.join(IDENTITY);
    match identity {
        None => safe_fs::remove(&place),
        Some(identity) if safe_fs::link(identity, &place)? => Ok(()),
        Some(_) => Err(OcError::new(Code::BadData, format!("{} is no link", place.display()))),
    }
}

fn folder(layout: &Layout, bottle: BottleId, program: ProgramId) -> PathBuf {
    layout.faces(bottle).join(program.to_string())
}

/// Removes the folders of programs that are no longer in the bottle. Only while nothing runs in it.
pub fn forget_removed(layout: &Layout, bottle: &BottleFile) -> Result<()> {
    let folders = layout.faces(bottle.id);
    if !safe_fs::exists(&folders) {
        return Ok(());
    }
    for (name, _) in safe_fs::list(&folders)? {
        if !bottle.programs.iter().any(|p| p.id.to_string() == name) {
            safe_fs::remove_tree(&folders.join(name))?;
        }
    }
    Ok(())
}

/// Returns the app in there. None when `engine` is not inside an app as expected. Then only its first process can be given a name.
fn copy_app(engine: &Path, to: &Path) -> Result<Option<PathBuf>> {
    let Ok(real) = fs::canonicalize(engine) else {
        return Ok(None);
    };
    for shape in &SHAPES {
        let from = real.ancestors().nth(shape.up);
        let Some(from) = from.filter(|from| shape.copies.iter().all(|file| from.join(file).is_file())) else {
            continue;
        };
        // After an update of the engine.
        if SHAPES
            .iter()
            .any(|other| other.up != shape.up && safe_fs::exists(&to.join(other.copies[0])))
        {
            safe_fs::remove_tree(to)?;
        }
        mirror(from, to, &shape.copies)?;
        return Ok(Some(to.join(shape.app)));
    }
    Ok(None)
}

/// Makes `to` look like `from`: `copies`, paths inside it, become files, and everything else links.
fn mirror(from: &Path, to: &Path, copies: &[&str]) -> Result<()> {
    safe_fs::create_dir_all(to)?;
    let entries = safe_fs::list(from)?;
    for (name, _) in &entries {
        let (source, target) = (from.join(name), to.join(name));
        let inside: Vec<&str> = copies
            .iter()
            .filter_map(|copy| copy.strip_prefix(name.as_str())?.strip_prefix('/'))
            .collect();
        if copies.contains(&name.as_str()) {
            // The engine was checked when it was unpacked, so what equals it is as good. This is done at every start.
            support::true_copy(&source, &target)?;
        } else if !inside.is_empty() {
            mirror(&source, &target, &inside)?;
        } else if !LEFT_OUT.contains(&name.as_str()) && !safe_fs::link(&source, &target)? {
            return Err(OcError::new(Code::BadData, format!("{} is no link", target.display())));
        }
    }
    // Of an engine from before. `Resources` is ours.
    for (name, kind) in safe_fs::list(to)? {
        if kind == safe_fs::Kind::Link && !entries.iter().any(|(known, _)| *known == name) {
            safe_fs::remove(&to.join(name))?;
        }
    }
    Ok(())
}

const LIMIT: u64 = 1 << 16;

/// `hidden`: no icon in the Dock before the first window.
fn write_name(face: &Path, name: &str, hidden: bool) -> Result<()> {
    let folder = face.join("Contents/Resources/Base.lproj");
    let (file, wanted) = (folder.join("InfoPlist.strings"), translated(name, hidden)?);
    safe_fs::create_dir_all(&folder)?;
    if safe_fs::read(&file, LIMIT).is_ok_and(|now| now == wanted) {
        return Ok(());
    }
    files::write_bytes(&file, &wanted)
}

fn translated(name: &str, hidden: bool) -> Result<Vec<u8>> {
    // The others cannot stand in a property list.
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'))
        .collect();
    let mut entries = Dictionary::new();
    for key in ["CFBundleName", "CFBundleDisplayName"] {
        entries.insert(key.into(), name.trim().into());
    }
    entries.insert("LSUIElement".into(), hidden.into());
    let mut bytes = Vec::new();
    Value::Dictionary(entries)
        .to_writer_xml(&mut bytes)
        .map_err(|e| OcError::new(Code::Internal, format!("InfoPlist.strings: {e}")).caused_by(e))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    struct Setup {
        _dir: tempfile::TempDir,
        layout: Layout,
        bottle: BottleId,
        program: ProgramId,
    }

    impl Setup {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let layout = Layout::inside(&dir.path().canonicalize().unwrap());
            let (bottle, program) = (BottleId::new(), ProgramId::new());
            fs::create_dir_all(layout.bottle(bottle)).unwrap();
            Self {
                _dir: dir,
                layout,
                bottle,
                program,
            }
        }

        fn prepare(&self, name: &str, engine: &str) -> Result<PathBuf> {
            prepare(
                &self.layout,
                self.bottle,
                self.program,
                name,
                Path::new(engine),
                None,
                None,
            )
        }

        fn translation(&self) -> PathBuf {
            folder(&self.layout, self.bottle, self.program).join("Contents/Resources/Base.lproj/InfoPlist.strings")
        }

        /// The names as macOS reads them, and whether it hides the Dock icon.
        fn read(&self) -> (String, String, bool) {
            let read = Value::from_file(self.translation()).unwrap();
            let entries = read.as_dictionary().unwrap();
            let text = |key: &str| entries[key].as_string().unwrap().to_owned();
            let hidden = entries["LSUIElement"].as_boolean().unwrap();
            (text("CFBundleName"), text("CFBundleDisplayName"), hidden)
        }
    }

    #[test]
    fn the_link_leads_to_the_engine_and_the_name_is_the_programs() {
        let setup = Setup::new();
        let link = setup.prepare("Cave Story", "/engines/a/wine/bin/wine").unwrap();
        // Where macOS looks for a translation depends on these three names.
        assert!(link.ends_with("Contents/MacOS/wine"));
        assert_eq!(fs::read_link(link).unwrap(), Path::new("/engines/a/wine/bin/wine"));
        assert_eq!(setup.read(), ("Cave Story".into(), "Cave Story".into(), false));
    }

    #[test]
    fn a_new_name_and_a_new_engine_take_the_place_of_the_old() {
        let setup = Setup::new();
        let first = setup.prepare("Old", "/engines/a/wine/bin/wine").unwrap();
        let second = setup.prepare("New", "/engines/b/wine/bin/wine").unwrap();
        assert_eq!(first, second);
        assert_eq!(fs::read_link(second).unwrap(), Path::new("/engines/b/wine/bin/wine"));
        assert_eq!(setup.read().0, "New");
    }

    #[test]
    fn nothing_is_written_when_nothing_changed() {
        let setup = Setup::new();
        let written = || {
            setup.prepare("Same", "/engine/wine").unwrap();
            fs::metadata(setup.translation()).unwrap().modified().unwrap()
        };
        assert_eq!(written(), written());
    }

    #[test]
    fn every_name_arrives() {
        let setup = Setup::new();
        for (name, shown) in [
            (r#"Bob's "Best" \ <1> & Ünï 東方"#, r#"Bob's "Best" \ <1> & Ünï 東方"#),
            (" two\nlines\u{0}\u{ffff} ", "twolines"),
        ] {
            setup.prepare(name, "/engine/wine").unwrap();
            assert_eq!(setup.read().0, shown);
        }
    }

    #[test]
    fn what_is_in_the_way_is_an_error_and_stays() {
        let setup = Setup::new();
        let place = folder(&setup.layout, setup.bottle, setup.program);
        fs::create_dir_all(place.join("Contents/MacOS")).unwrap();
        let file = place.join("Contents/MacOS/wine");
        fs::write(&file, "x").unwrap();
        assert_eq!(setup.prepare("Name", "/engine/wine").unwrap_err().code, Code::BadData);
        assert_eq!(fs::read_to_string(file).unwrap(), "x");

        let blocked = Setup::new();
        fs::write(blocked.layout.bottle(blocked.bottle).join("faces"), "x").unwrap();
        assert!(blocked.prepare("Name", "/engine/wine").is_err());
    }

    /// An engine as it is on the disk, with a file that only this version has.
    fn engine(setup: &Setup, version: &str) -> PathBuf {
        let app = setup.layout.support.join("engine").join(version).join("wine.app");
        let more = [
            "Contents/_CodeSignature/CodeResources",
            "Contents/Frameworks/more.dylib",
            "Contents/SharedSupport/wine/lib/wine/aarch64-unix/winemac.so",
            "Contents/SharedSupport/wine/lib/wine/i386-windows/a.dll",
        ];
        let copies = SHAPES[0].copies;
        let only = format!("Contents/SharedSupport/wine/lib/wine/only-{version}");
        for file in copies.iter().copied().chain(more).chain([only.as_str()]) {
            let path = app.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("{version} {file}")).unwrap();
        }
        let bin = app.join("Contents/SharedSupport/wine/bin");
        fs::create_dir(&bin).unwrap();
        std::os::unix::fs::symlink("../../../MacOS/wine", bin.join("wine")).unwrap();
        std::os::unix::fs::symlink(
            "../../../../../MacOS/wine",
            app.join("Contents/SharedSupport/wine/lib/wine/aarch64-unix/wine"),
        )
        .unwrap();
        bin.join("wine")
    }

    #[test]
    fn programs_it_starts_have_the_name_too() {
        let setup = Setup::new();
        let engine = engine(&setup, "1");
        let link = setup.prepare("Launcher", engine.to_str().unwrap()).unwrap();
        let others = folder(&setup.layout, setup.bottle, setup.program).join(OTHERS);
        assert_eq!(fs::read_link(&link).unwrap(), others.join(LOADER));
        // Where the engine finds itself, seen from its library: still in here.
        let library = others.join(SHAPES[0].copies[1]).canonicalize().unwrap();
        assert!(library.starts_with(&others));
        assert!(fs::metadata(others.join(LOADER)).unwrap().permissions().mode() & 0o111 != 0);
        let unix = library.parent().unwrap();
        assert!(
            fs::read_link(unix.join("winemac.so"))
                .unwrap()
                .ends_with("aarch64-unix/winemac.so")
        );
        assert!(!unix.join("wine").exists() && !others.join("Contents/_CodeSignature").exists());

        let names = Value::from_file(others.join("Contents/Resources/Base.lproj/InfoPlist.strings")).unwrap();
        let names = names.as_dictionary().unwrap();
        assert_eq!(names["CFBundleName"].as_string(), Some("Launcher"));
        assert_eq!(names["LSUIElement"].as_boolean(), Some(true));
        assert!(!setup.read().2);
    }

    /// An engine whose app lies beside its library.
    fn older_engine(setup: &Setup) -> PathBuf {
        let wine = setup.layout.support.join("engine/older/wine");
        for file in SHAPES[1]
            .copies
            .iter()
            .chain(&["lib/wine/i386-windows/a.dll", "share/wine/wine.inf"])
        {
            let path = wine.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("older {file}")).unwrap();
        }
        wine.join(SHAPES[1].copies[0])
    }

    #[test]
    fn every_engine_gets_an_app_with_the_icon() {
        let setup = Setup::new();
        let icons = setup.layout.icons(setup.bottle);
        fs::create_dir_all(&icons).unwrap();
        fs::write(icons.join(format!("{}.icns", setup.program)), "icns").unwrap();
        let own = folder(&setup.layout, setup.bottle, setup.program);
        let others = own.join(OTHERS);
        let start = |engine: PathBuf| {
            let link = setup.prepare("Name", engine.to_str().unwrap()).unwrap();
            show_icon(&setup.layout, setup.bottle, setup.program, None).unwrap();
            fs::read_link(link).unwrap()
        };
        let app = others.join(SHAPES[1].app);
        assert_eq!(start(older_engine(&setup)), app.join(LOADER));
        assert!(app.join("Icon\r").exists() && own.join("Icon\r").exists());
        assert!(app.join("Contents/Resources/Base.lproj/InfoPlist.strings").exists());
        assert!(others.join("share/wine/wine.inf").exists() && others.join("lib/wine/i386-windows").is_symlink());
        // The newer one leaves nothing of it.
        assert_eq!(start(engine(&setup, "1")), others.join(LOADER));
        assert!(others.join("Icon\r").exists() && !others.join("lib").exists());
    }

    #[test]
    fn a_server_that_cannot_read_the_folder_gets_the_engine_itself() {
        let setup = Setup::new();
        let engine = engine(&setup, "1");
        let link_for = |server| {
            let link = prepare(
                &setup.layout,
                setup.bottle,
                setup.program,
                "Name",
                &engine,
                None,
                server,
            )
            .unwrap();
            fs::read_link(link).unwrap()
        };
        // This process has no sandbox and reads everything; the other does not exist.
        assert!(link_for(Some(std::process::id() as i32)).ends_with(Path::new(OTHERS).join(LOADER)));
        assert_eq!(link_for(Some(i32::MAX)), engine);
        assert_eq!(setup.read().0, "Name");
    }

    #[test]
    fn a_new_engine_and_damage_are_noticed() {
        let setup = Setup::new();
        let (old, new) = (engine(&setup, "1"), engine(&setup, "2"));
        let others = folder(&setup.layout, setup.bottle, setup.program).join(OTHERS);
        let library = others.join(SHAPES[0].copies[1]);
        setup.prepare("Name", old.to_str().unwrap()).unwrap();
        fs::write(&library, "damaged").unwrap();
        setup.prepare("Name", old.to_str().unwrap()).unwrap();
        assert_eq!(
            fs::read_to_string(&library).unwrap(),
            format!("1 {}", SHAPES[0].copies[1])
        );
        setup.prepare("Name", new.to_str().unwrap()).unwrap();
        assert_eq!(
            fs::read_to_string(&library).unwrap(),
            format!("2 {}", SHAPES[0].copies[1])
        );
        let wine = others.join("Contents/SharedSupport/wine/lib/wine");
        assert!(wine.join("only-2").exists() && fs::symlink_metadata(wine.join("only-1")).is_err());
    }

    #[test]
    fn only_an_engine_with_another_name_inside_is_identified() {
        let setup = Setup::new();
        let place = folder(&setup.layout, setup.bottle, setup.program).join(IDENTITY);
        let start = |identity: Option<&str>| {
            let (l, engine) = (&setup.layout, Path::new("/engine/wine"));
            prepare(
                l,
                setup.bottle,
                setup.program,
                "Name",
                engine,
                identity.map(Path::new),
                None,
            )
            .unwrap();
            fs::read_link(&place).ok()
        };
        assert_eq!(start(None), None);
        for its_own in ["/engines/a/Info.plist", "/engines/b/Info.plist"] {
            assert_eq!(start(Some(its_own)).as_deref(), Some(Path::new(its_own)));
        }
        // After an update to an engine that needs none.
        assert_eq!(start(None), None);
        assert!(fs::symlink_metadata(&place).is_err());
        // Something in the way is no reason not to start.
        fs::create_dir_all(place.join("full")).unwrap();
        assert_eq!(start(Some("/engines/a/Info.plist")), None);
        assert_eq!(start(None), None);
    }

    #[test]
    fn a_removed_program_leaves_nothing() {
        let setup = Setup::new();
        let mut bottle = oc_testkit::bottle("Fx");
        bottle.id = setup.bottle;
        forget_removed(&setup.layout, &bottle).unwrap();
        bottle.programs.push(oc_testkit::program("Fx", r"C:\fx.exe"));
        setup.prepare("Gone", "/engine/wine").unwrap();
        let stays = prepare(
            &setup.layout,
            setup.bottle,
            bottle.programs[0].id,
            "Fx",
            Path::new("/engine/wine"),
            None,
            None,
        )
        .unwrap();
        forget_removed(&setup.layout, &bottle).unwrap();
        assert!(!folder(&setup.layout, setup.bottle, setup.program).exists());
        assert!(fs::symlink_metadata(stays).is_ok());
    }
}
