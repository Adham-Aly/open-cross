use super::*;
use std::{fs, os::unix::fs::symlink, time::Instant};
use tempfile::TempDir;

/// A `G:` and a `C:` in a folder without links in its path.
struct Place {
    _dir: TempDir,
    g: PathBuf,
    c: PathBuf,
}
impl Place {
    fn new() -> Self {
        let dir = TempDir::with_prefix("oc-steam").unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let (g, c) = (root.join("Games"), root.join("drive_c"));
        fs::create_dir_all(g.join("Steam/steamapps")).unwrap();
        fs::create_dir_all(&c).unwrap();
        let place = Self { _dir: dir, g, c };
        place.libraries(r#""libraryfolders" { "0" { "path" "G:\\Steam" } }"#);
        place
    }
    fn libraries(&self, text: &str) {
        fs::write(self.g.join("Steam/steamapps/libraryfolders.vdf"), text).unwrap();
    }
    fn library(&self) -> Library {
        library(&self.g, Some(&self.g.join("Steam")), Some(&self.c)).unwrap()
    }
    fn numbers(&self) -> Vec<u32> {
        self.library().games.iter().map(|g| g.app_id).collect()
    }
}

fn manifest(app_id: u32, name: &str, folder: &str, flags: u32) -> String {
    format!(
        "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"universe\"\t\t\"1\"\n\t\"LauncherPath\"\t\t\"G:\\\\Steam\\\\steam.exe\"\n\
         \t\"name\"\t\t\"{name}\"\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"installdir\"\t\t\"{folder}\"\n\
         \t\"LastUpdated\"\t\t\"1798163470\"\n\t\"SizeOnDisk\"\t\t\"367001600\"\n\t\"buildid\"\t\t\"5168122\"\n\
         \t\"InstalledDepots\"\n\t{{\n\t\t\"1289311\"\n\t\t{{\n\t\t\t\"manifest\"\t\t\"3463201263279127034\"\n\
         \t\t\t\"size\"\t\t\"367001600\"\n\t\t}}\n\t}}\n\t\"UserConfig\"\n\t{{\n\t\t\"language\"\t\t\"english\"\n\t}}\n}}\n"
    )
}

/// Adds an installed game to the library at `steamapps`.
fn add(steamapps: &Path, app_id: u32, name: &str) -> PathBuf {
    let folder = steamapps.join("common").join(name);
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        steamapps.join(format!("appmanifest_{app_id}.acf")),
        manifest(app_id, name, name, 4),
    )
    .unwrap();
    folder
}

const TWO_LIBRARIES: &str = r#""libraryfolders"
{
	"0"
	{
		"path"		"G:\\Steam"
		"label"		""
		"contentid"		"3812904717230173406"
		"totalsize"		"0"
		"apps"
		{
			"228980"		"181094842"
			"1289310"		"367001600"
		}
	}
	"1"
	{
		"path"		"G:\\More Games"
		"label"		""
		"apps"
		{
			"1419170"		"2147483648"
		}
	}
}
"#;

#[test]
fn reads_two_libraries() {
    let p = Place::new();
    p.libraries(TWO_LIBRARIES);
    let own = p.g.join("Steam/steamapps");
    let more = p.g.join("More Games/steamapps");
    let folder = add(&own, 1289310, "Helltaker");
    add(&own, 228980, "Steamworks Shared");
    add(&more, 1419170, "My Singing Monsters");
    let games = p.library().games;
    assert_eq!(games.len(), 2);
    assert_eq!(
        games[0],
        Game {
            app_id: 1289310,
            name: "Helltaker".into(),
            installed: true,
            folder,
            size: 367001600,
        }
    );
    assert_eq!(games[1].folder, more.join("common/My Singing Monsters"));
}

#[test]
fn libraries_may_be_in_the_tree_but_nowhere_else() {
    let p = Place::new();
    add(&p.c.join("Games/steamapps"), 10, "In the tree");
    add(&p.g.join("Old/steamapps"), 20, "Old way");
    add(&p.g.parent().unwrap().join("Outside/steamapps"), 30, "Outside");
    p.libraries(
        r#""LibraryFolders" { "TimeNextStatsReport" "1" "1" "c:\\Games\\" "2" "G:\\Old" "3" { "path" "G:\\..\\Outside" }
        "4" { "path" "D:\\Games" } "5" { "path" "Z:\\Old" } "6" { "path" "G:Old" } "7" { "path" "\\\\server\\x" } "8" {} "9" "g:/old" }"#,
    );
    assert_eq!(p.numbers(), [10, 20]);
    let without_tree = library(&p.g, Some(&p.g.join("Steam")), None).unwrap().games;
    assert_eq!((without_tree.len(), without_tree[0].app_id), (1, 20));
}

#[test]
fn steam_itself_may_be_in_the_tree() {
    let p = Place::new();
    fs::remove_dir_all(p.g.join("Steam")).unwrap();
    assert_eq!(
        library(&p.g, Some(&p.g.join("Steam")), Some(&p.c)).unwrap_err().code,
        Code::SteamNotInstalled
    );
    add(&p.c.join("Program Files (x86)/Steam/steamapps"), 10, "Game");
    assert_eq!(p.numbers(), [10]);
    assert_eq!(
        library(&p.g, Some(&p.g.join("Steam")), None).unwrap_err().code,
        Code::SteamNotInstalled
    );
}

#[test]
fn a_new_steam_has_no_games() {
    let p = Place::new();
    assert_eq!(p.library(), Library::default());
    fs::remove_dir_all(p.g.join("Steam/steamapps")).unwrap();
    assert_eq!(p.library().games, []);
}

#[test]
fn installed_means_flag_and_folder() {
    let p = Place::new();
    let own = p.g.join("Steam/steamapps");
    for (app_id, flags) in [(1, 4), (2, 6), (3, 1026), (4, 2), (5, 0)] {
        add(&own, app_id, &format!("Game {app_id}"));
        let text = manifest(app_id, "", &format!("Game {app_id}"), flags);
        fs::write(own.join(format!("AppManifest_{app_id}.ACF")), text).unwrap();
    }
    fs::write(own.join("appmanifest_6.acf"), manifest(6, "No folder", "None", 4)).unwrap();
    let found: Vec<(u32, bool)> = p.library().games.iter().map(|g| (g.app_id, g.installed)).collect();
    assert_eq!(
        found,
        [(1, true), (2, true), (3, false), (4, false), (5, false), (6, false)]
    );
    assert_eq!(
        p.library().games[0].name,
        "Game 1",
        "without a name its folder's name is used"
    );
}

#[test]
fn the_same_game_twice_counts_once() {
    let p = Place::new();
    p.libraries(TWO_LIBRARIES);
    let own = p.g.join("Steam/steamapps");
    fs::write(own.join("appmanifest_10.acf"), manifest(10, "Moved", "Moved", 4)).unwrap();
    let there = add(&p.g.join("More Games/steamapps"), 10, "Moved");
    let games = p.library().games;
    assert_eq!((games.len(), games[0].installed, &games[0].folder), (1, true, &there));
}

#[test]
fn a_file_cut_off_anywhere_is_not_a_game_and_not_gone() {
    let p = Place::new();
    let own = p.g.join("Steam/steamapps");
    add(&own, 20, "Whole");
    let text = manifest(10, "Cut", "Cut", 4);
    let end = text.rfind('}').unwrap();
    assert!((0..=end).all(|n| vdf::parse(&text.as_bytes()[..n]).is_none()));
    for part in [
        "",
        "\"AppState\"\n{\n\t\"appid\"",
        &text[..end],
        "\0\0\0",
        "\"Other\" { \"a\" \"b\" }",
    ] {
        fs::write(own.join("appmanifest_10.acf"), part).unwrap();
        let library = p.library();
        assert_eq!(library.games.len(), 1);
        assert!(!library.is_gone(10) && !library.is_gone(20) && library.is_gone(30));
    }
    fs::remove_file(own.join("appmanifest_10.acf")).unwrap();
    assert!(p.library().is_gone(10));
}

#[test]
fn a_damaged_list_of_libraries_removes_nothing() {
    let p = Place::new();
    add(&p.g.join("Steam/steamapps"), 20, "Whole");
    p.libraries(&TWO_LIBRARIES[..200]);
    let library = p.library();
    assert_eq!(library.games.len(), 1);
    assert!(!library.is_gone(1419170));
}

#[test]
fn a_list_or_library_that_is_missing_removes_nothing() {
    let p = Place::new();
    p.libraries(TWO_LIBRARIES);
    let more = p.g.join("More Games");
    add(&more.join("steamapps"), 10, "Game");
    assert!(p.library().is_gone(11));

    // The second library is on a disk that is not connected.
    let away = p.g.join("Away");
    fs::rename(&more, &away).unwrap();
    assert!(!p.library().is_gone(10));
    fs::rename(&away, &more).unwrap();

    // Steam replaces the list: for a moment there is none.
    fs::remove_file(p.g.join("Steam/steamapps/libraryfolders.vdf")).unwrap();
    let library = p.library();
    assert_eq!(library.games, []);
    assert!(!library.is_gone(10));
}

#[test]
fn a_file_being_written_is_read_again() {
    let p = Place::new();
    let text = manifest(10, "Slow", "Slow", 4);
    let file = p.g.join("Steam/steamapps/appmanifest_10.acf");
    fs::write(&file, &text[..100]).unwrap();
    thread::scope(|s| {
        s.spawn(|| {
            thread::sleep(PAUSE);
            fs::write(&file, &text).unwrap();
        });
        assert_eq!(p.library().games[0].name, "Slow");
    });
}

#[test]
fn many_damaged_files_do_not_take_long() {
    let p = Place::new();
    for n in 1..=200 {
        let file = p.g.join(format!("Steam/steamapps/appmanifest_{n}.acf"));
        fs::write(file, "\"AppState\" {").unwrap();
    }
    let begin = Instant::now();
    assert!(!p.library().is_gone(200));
    // A wait for each of them would be 20 seconds.
    assert!(begin.elapsed() < Duration::from_secs(5), "{:?}", begin.elapsed());
}

#[test]
fn a_game_may_have_the_name_of_a_helper() {
    let p = Place::new();
    let folder = add(&p.g.join("Steam/steamapps"), 10, "Crash Team");
    for (name, size) in [("CrashTeam.exe", 10), ("CrashReporter.exe", 999), ("Config.exe", 99)] {
        fs::write(folder.join(name), vec![0; size]).unwrap();
    }
    let game = p.library().games.remove(0);
    let expected = ["CrashTeam.exe", "Config.exe"].map(|n| folder.join(n));
    assert_eq!(programs(&game), expected);
}

#[test]
fn hostile_files_lead_nowhere() {
    let p = Place::new();
    let own = p.g.join("Steam/steamapps");
    let outside = p.g.parent().unwrap().join("Outside");
    add(&outside.join("steamapps"), 50, "Secret");
    for (app_id, folder) in [
        (1, ".."),
        (2, "../../x"),
        (3, "a\\\\b"),
        (4, ""),
        (5, "C:"),
        (6, "/etc"),
    ] {
        fs::write(
            own.join(format!("appmanifest_{app_id}.acf")),
            manifest(app_id, "x", folder, 4),
        )
        .unwrap();
    }
    symlink(
        outside.join("steamapps/appmanifest_50.acf"),
        own.join("appmanifest_50.acf"),
    )
    .unwrap();
    symlink(outside.join("steamapps"), p.g.join("steamapps")).unwrap();
    fs::create_dir(own.join("appmanifest_51.acf")).unwrap();
    fs::File::create(own.join("appmanifest_52.acf"))
        .unwrap()
        .set_len(FILE_LIMIT + 1)
        .unwrap();
    for name in [
        "appmanifest_-1.acf",
        "appmanifest_99999999999.acf",
        "appmanifest_.acf",
        "x.acf",
    ] {
        fs::write(own.join(name), manifest(1, "x", "x", 4)).unwrap();
    }
    p.libraries(r#""libraryfolders" { "0" { "path" "G:\\" } "1" { "path" "G:\\Steam\u0007" } }"#);
    let library = p.library();
    assert_eq!(library.games, []);
    assert!(!library.is_gone(1) && !library.is_gone(52));
}

#[test]
fn a_game_folder_that_is_a_link_is_not_installed() {
    let p = Place::new();
    let own = p.g.join("Steam/steamapps");
    let folder = add(&own, 10, "Game");
    fs::remove_dir(&folder).unwrap();
    let outside = p.g.parent().unwrap().join("Outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("Game.exe"), "MZ").unwrap();
    symlink(&outside, &folder).unwrap();
    let game = &p.library().games[0];
    assert!(!game.installed);
    assert_eq!(programs(game), [] as [PathBuf; 0]);
    assert_eq!(icon_png(game, 256).unwrap(), None);
}

#[test]
fn finds_the_main_program_and_its_icon() {
    let p = Place::new();
    let folder = add(&p.g.join("Steam/steamapps"), 10, "Super Game");
    let deep = folder.join("SuperGame/Binaries/Win64");
    fs::create_dir_all(&deep).unwrap();
    fs::create_dir_all(folder.join("a/b/c/d")).unwrap();
    for (name, size) in [
        ("Launcher.exe", 900),
        ("UnityCrashHandler64.exe", 999),
        ("vc_redist.x64.exe", 999),
        ("SuperGame.exe", 10),
        ("readme.txt", 10),
        ("SuperGame/Binaries/Win64/SuperGame-Win64-Shipping.exe", 5000),
        ("a/b/c/d/deep.exe", 9999),
    ] {
        fs::write(folder.join(name), vec![0; size]).unwrap();
    }
    let game = p.library().games.remove(0);
    assert_eq!(
        programs(&game),
        [
            folder.join("SuperGame.exe"),
            deep.join("SuperGame-Win64-Shipping.exe"),
            folder.join("Launcher.exe")
        ]
    );
    assert_eq!(icon_png(&game, 32).unwrap(), None);

    // An icon file with one picture of 1 by 1 pixels and 32 bits: `oc-shell` goes by the content.
    let mut ico = vec![0, 0, 1, 0, 1, 0, 1, 1, 0, 0, 1, 0, 32, 0, 48, 0, 0, 0, 22, 0, 0, 0];
    ico.extend([40, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1, 0, 32, 0]);
    ico.extend([0; 24]);
    ico.extend([1, 2, 250, 255, 0, 0, 0, 0]);
    fs::write(folder.join("Launcher.exe"), ico).unwrap();
    let png = icon_png(&game, 32).unwrap().unwrap();
    assert!(png.starts_with(b"\x89PNG"));
}

#[test]
fn finds_numbers_in_steams_own_commands() {
    for (command, expected) in [
        ("steam://rungameid/1289310", Some(1289310)),
        (r#""G:\Steam\steam.exe" steam://uninstall/440"#, Some(440)),
        (r"G:\Steam\Steam.exe -applaunch 440 -windowed", Some(440)),
        ("STEAM://RUN/570//", Some(570)),
        ("steam://rungameid/13510798882111488", None),
        ("steam://rungameid/", None),
        ("steam://rungameid/0", None),
        ("steam://open/games", None),
        (r"C:\Games\game.exe", None),
    ] {
        assert_eq!(app_id_in(command), expected, "{command}");
    }
}

#[test]
fn installer_has_no_known_hash() {
    let d = installer();
    assert!(d.url.starts_with("https://") && d.url.ends_with(&d.file_name));
    assert_eq!((d.sha256.as_str(), d.size), ("", 0));
}
