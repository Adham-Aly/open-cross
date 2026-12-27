//! What a person has reached survives removing and adding again, and Undo. And old programs from other countries.

use super::*;
use oc_inspect::samples;
use oc_testkit::behaviour::Write;
use std::time::SystemTime;

/// Saved a while after the last install.
fn save(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    let later = SystemTime::now() + Duration::from_secs(100);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(later).unwrap();
}

const STATE: &str = "drive_c/users/user/AppData/LocalLow/Maker/App/state.dat";
const SCORE: &str = "drive_c/Program Files/App/score";
const OPTIONS: &str = "drive_c/Program Files/App/options.ini";

#[test]
fn a_program_that_is_added_again_goes_on_where_it_was() {
    let bench = Bench::new();
    let mut setup = app();
    setup.writes.push(Write::from(r"C:\Program Files\App\options.ini"));
    let first = bench.install_app(&setup, None).unwrap();
    let b = bench.only_bottle();
    for path in [STATE, SCORE, OPTIONS] {
        save(&bench.tree(&b).join(path), "level 9");
    }
    let registry = bench.tree(&b).join("user.reg");
    let mut text = fs::read_to_string(&registry).unwrap();
    text.push_str("\n[Software\\\\Maker\\\\App] 1700000000\n\"level\"=dword:00000009\n");
    fs::write(&registry, text).unwrap();
    bench.store.delete(b.id, false).unwrap();
    bench.host.remove_launcher(bench.layout(), first.programs[0]).unwrap();
    assert_eq!(bench.bottles(), []);

    // An install that fails takes nothing of it away.
    bench.install_app(&Behaviour::exits(9), None).unwrap_err();
    bench.install_app(&setup, None).unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    assert_eq!((b.programs.len(), b.name.as_str()), (1, "App"));
    let read = |path: &str| fs::read_to_string(bench.tree(&b).join(path)).unwrap();
    assert_eq!((read(STATE), read(SCORE)), ("level 9".into(), "level 9".into()));
    // Also where the installer has put a file of its own: what the person has changed comes back.
    assert_eq!(read(OPTIONS), "level 9");
    assert!(read("user.reg").contains("dword:00000009"));
}

#[test]
fn undo_takes_the_progress_along() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let mut update = app();
    update.writes.push(Write::from(r"C:\Program Files\App\new.dat"));
    bench.install_app(&update, Some(id)).unwrap();
    let live = bench.tree(&bench.only_bottle());
    save(&live.join(STATE), "level 9");
    save(&live.join(SCORE), "90");
    bench.undo(id).unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    assert_eq!(b.live_tree, 1);
    let read = |path: &str| fs::read_to_string(bench.tree(&b).join(path)).ok();
    assert_eq!((read(STATE), read(SCORE)), (Some("level 9".into()), Some("90".into())));
    assert_eq!(read("drive_c/Program Files/App/new.dat"), None);
}

/// Made before Windows knew all letters, for Japanese computers.
fn from_japan() -> samples::Pe {
    samples::Pe {
        machine: 0x014c,
        imports: vec!["USER32.dll".into()],
        functions: vec!["CreateWindowExA".into()],
        language: 0x411,
        ..samples::Pe::named("洞窟物語", "")
    }
}

fn portable(bench: &Bench, file: &str, bottle: Option<BottleId>) -> BottleFile {
    let folder = bench.layout().home.join("Downloads/dou");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(file), from_japan().build()).unwrap();
    let request = file_request(oc_inspect::inspect(&folder.join(file)).unwrap(), bottle);
    let id = bench.install(&request).unwrap().bottle;
    bench.assert_sound();
    bench.store.load(id).unwrap()
}

#[test]
fn an_old_program_gets_its_language_and_a_folder_it_can_write() {
    let bench = Bench::new();
    let b = portable(&bench, "Doukutsu.exe", None);
    assert_eq!((b.language.as_str(), b.name.as_str()), ("ja_JP", "洞窟物語"));
    assert_eq!(target(&b.programs[0]), r"C:\Programs\Doukutsu\Doukutsu.exe");

    // The person's choice wins, also over an update.
    let automatic = &mut |b: &mut BottleFile| {
        b.language.clear();
        Ok(())
    };
    bench.store.update(b.id, automatic).unwrap();
    let updated = portable(&bench, "Doukutsu.exe", Some(b.id));
    assert_eq!((updated.language.as_str(), &updated.programs), ("", &b.programs));
}

#[test]
fn the_program_for_the_settings_of_a_game_can_be_opened_too() {
    let bench = Bench::new();
    let folder = bench.layout().home.join("Downloads/Cave");
    let product = |name: &str| samples::Pe::named(name, "").build();
    let get = |version: &str, bottle| {
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Cave.exe"), product("Cave")).unwrap();
        fs::write(folder.join("Config.exe"), product("Cave")).unwrap();
        fs::write(folder.join("Editor.exe"), product("Level Maker")).unwrap();
        fs::write(folder.join("unins000.exe"), product("Uninstall")).unwrap();
        fs::write(folder.join("version.txt"), version).unwrap();
        let mut i = oc_testkit::inspection(&folder, FileKind::Folder);
        i.title = "Cave".into();
        let id = bench.install(&file_request(i, bottle)).unwrap().bottle;
        bench.store.load(id).unwrap()
    };
    let b = get("1", None);
    let shown = |b: &BottleFile| {
        let programs = b
            .programs
            .iter()
            .map(|p| (p.name.clone(), target(p).to_owned(), p.shown));
        programs.collect::<Vec<_>>()
    };
    let entry = |name: &str, file: &str, shown| (name.to_owned(), format!(r"C:\Programs\Cave\{file}"), shown);
    let mut wanted = vec![
        entry("Cave", "Cave.exe", true),
        entry("Config", "Config.exe", false),
        entry("Level Maker", "Editor.exe", false),
    ];
    assert_eq!(shown(&b), wanted);

    // An update leaves them as the person has them.
    let change = &mut |b: &mut BottleFile| {
        b.programs[1].name = "Options".into();
        b.programs[2].shown = true;
        Ok(())
    };
    let before = bench.store.update(b.id, change).unwrap();
    let b = get("2", Some(b.id));
    (wanted[1].0, wanted[2].2) = ("Options".into(), true);
    assert_eq!(shown(&b), wanted);
    let ids = |b: &BottleFile| b.programs.iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(ids(&b), ids(&before));
}

#[test]
fn saves_beside_a_program_are_found_when_its_folder_has_another_name_now() {
    let bench = Bench::new();
    // It was named by the title once.
    let folder = bench
        .layout()
        .program_files("洞窟物語")
        .join(oc_bottles::OTHER_SAVED_DATA);
    save(&folder.join("Programs/洞窟物語/Profile.dat"), "level 9");
    let b = portable(&bench, "Doukutsu.exe", None);
    let profile = bench.tree(&b).join("drive_c/Programs/Doukutsu/Profile.dat");
    assert_eq!(fs::read_to_string(profile).unwrap(), "level 9");

    // And an update stays in the folder that the bottle has.
    let id = b.id;
    let rename = &mut |b: &mut BottleFile| {
        b.programs[0].target = Target::Windows {
            path: r"C:\Programs\洞窟物語\Doukutsu.exe".into(),
        };
        Ok(())
    };
    let b = bench.store.update(id, rename).unwrap();
    let programs = bench.tree(&b).join("drive_c/Programs");
    fs::rename(programs.join("Doukutsu"), programs.join("洞窟物語")).unwrap();
    let updated = portable(&bench, "Doukutsu.exe", Some(id));
    assert_eq!(updated.programs, b.programs);
}

#[test]
fn an_installer_gets_the_language_too_and_else_what_it_has_installed() {
    // The installer speaks every language, the program only one.
    let bench = Bench::new();
    let template = bench.layout().template(&oc_testkit::engine_id());
    let program = r"C:\Program Files\App\App.exe";
    let mut setup = app();
    setup.writes.clear();
    let place = template.join("drive_c/Program Files/App/App.exe");
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    fs::write(&place, from_japan().build()).unwrap();
    assert_eq!(setup.shortcut[0].target, program);
    bench.install_app(&setup, None).unwrap();
    assert_eq!(bench.only_bottle().language, "ja_JP");

    let bench = Bench::new();
    let file = bench.download("App.exe", &app());
    fs::write(&file, [from_japan().build(), app().trailer()].concat()).unwrap();
    let request = file_request(oc_testkit::installer(&file, InstallerFamily::Nsis), None);
    bench.install(&request).unwrap();
    assert_eq!(bench.only_bottle().language, "ja_JP");
}
