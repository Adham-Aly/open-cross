use super::*;
use crate::tests::{sample, share};
use std::os::unix::fs::symlink;

#[test]
fn windows_to_mac() {
    let mut s = sample();
    let shared = s.l.home.join("Müsik");
    fs::create_dir_all(shared.join("Alben/Björk")).unwrap();
    share(&mut s.b, 'm', &shared, false);
    let c = s.l.tree(s.b.id, 1).join("drive_c");
    let files = s.l.program_files("App");
    let mac = |windows: &str| to_mac(&s.b, &s.l, 1, windows);
    for (windows, expected) in [
        (r"C:\", c.clone()),
        (r"C:\Program Files\App\app.exe", c.join("Program Files/App/app.exe")),
        (
            r"\\?\C:\Program Files\.\App\..\App\new.txt",
            c.join("Program Files/App/new.txt"),
        ),
        (r"C:\..\..\new", c.join("new")),
        // Windows drops dots and spaces at the end.
        (
            r"C:\Program Files.\App \...\app.exe. ",
            c.join("Program Files/App/app.exe"),
        ),
        (r"\\?\C:\odd.", c.join("odd.")),
        // Both ways to write an umlaut are the same folder.
        ("M:\\alben\\Bjo\u{308}rk", shared.join("Alben/Björk")),
        (r"c:/users/USER/documents/Brief.txt", files.join("Documents/Brief.txt")),
        (r"C:\users\user\Saved Games", files.join("Saved Games")),
        (r"C:\users\user\Pictures\1.png", files.join("Pictures/1.png")),
        (r"M:\Alben\1.mp3", shared.join("Alben/1.mp3")),
    ] {
        let found = mac(windows).unwrap();
        // The disk may not mind another spelling, so the one asked for can come back.
        let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        assert_eq!(real(&found), real(&expected), "{windows}");
    }
    for nothing in [
        "",
        "app.exe",
        "C:app.exe",
        r"\\server\share",
        r"Z:\etc",
        r"D:\setup.exe",
        r"\Windows",
        "/etc/passwd",
        "CC:\\x",
    ] {
        assert_eq!(mac(nothing), None, "{nothing}");
    }
    // Spelled differently: the same file, whether or not the disk minds the case.
    let other = mac(r"C:\PROGRAM FILES\app\APP.EXE").unwrap();
    assert!(other.is_file());
}

#[test]
fn every_copy_of_a_dll_is_found() {
    let s = sample();
    let c = s.l.tree(s.b.id, 1).join("drive_c");
    let find = |program: &str, arch, dll: &str| -> Vec<String> {
        find_dll(&s.b, &s.l, 1, program, arch, dll)
            .iter()
            .map(|file| file.strip_prefix(&c).unwrap().to_str().unwrap().to_lowercase())
            .collect()
    };
    let app = r"C:\Program Files\App\app.exe";
    assert!(find(app, Arch::X86, "mfc90u.dll").is_empty());

    let x86 = "windows/winsxs/x86_microsoft.vc90.mfc_1fc8b3b9a1e18e3b_9.0.21022.8_none_deadbeef/mfc90u.dll";
    let x64 = "windows/winsxs/AMD64_microsoft.vc90.mfc_1fc8b3b9a1e18e3b_9.0.21022.8_none_deadbeef/MFC90U.DLL";
    let arm = "windows/winsxs/arm64_microsoft.vc90.mfc_1fc8b3b9a1e18e3b_9.0.21022.8_none_deadbeef/mfc90u.dll";
    let put = |file: &str| {
        fs::create_dir_all(c.join(file).parent().unwrap()).unwrap();
        fs::write(c.join(file), "").unwrap();
    };
    for file in [x86, x64, arm, "windows/winsxs/manifests/x86_other.manifest"] {
        put(file);
    }
    assert_eq!(find(app, Arch::X86, "MFC90u.dll"), [x86]);
    assert_eq!(find(app, Arch::X64, "mfc90u.dll"), [x64.to_lowercase()]);
    assert_eq!(find("", Arch::Arm64, "mfc90u.dll"), [arm]);
    assert!(find(app, Arch::X86, "mfc90.dll").is_empty());

    let (beside, old, new) = (
        "Program Files/App/mfc90u.dll",
        "windows/syswow64/mfc90u.dll",
        "windows/system32/mfc90u.dll",
    );
    for file in [beside, old, new] {
        put(file);
    }
    assert_eq!(find(app, Arch::X86, "mfc90u.dll"), [&beside.to_lowercase(), old, x86]);
    assert_eq!(
        find(app, Arch::X64, "mfc90u.dll"),
        [&beside.to_lowercase(), new, &x64.to_lowercase()]
    );
    // A program of a Steam game has no known place.
    assert_eq!(find("", Arch::X86, "mfc90u.dll"), [old, x86]);
}

#[test]
fn links_in_a_tree_lead_nowhere() {
    let s = sample();
    let c = s.l.tree(s.b.id, 1).join("drive_c");
    symlink("/etc", c.join("etc")).unwrap();
    assert_eq!(to_mac(&s.b, &s.l, 1, r"C:\etc\passwd"), None);
    assert_eq!(to_mac(&s.b, &s.l, 1, r"C:\ETC"), None);
    assert_eq!(to_windows(&s.b, &s.l, 1, &c.join("etc/passwd")), None);
}

#[test]
fn mac_to_windows() {
    let mut s = sample();
    let shared = s.l.home.join("Music");
    fs::create_dir_all(&shared).unwrap();
    share(&mut s.b, 'M', &shared, false);
    share(&mut s.b, 'D', &shared.join("CD"), false);
    let c = s.l.tree(s.b.id, 1).join("drive_c");
    let files = s.l.program_files("App");
    let windows = |mac: PathBuf| to_windows(&s.b, &s.l, 1, &mac);
    assert_eq!(
        windows(c.join("Program Files/App/app.exe")).as_deref(),
        Some(r"C:\Program Files\App\app.exe")
    );
    assert_eq!(
        windows(files.join("Documents/a b.txt")).as_deref(),
        Some(r"C:\users\user\Documents\a b.txt")
    );
    assert_eq!(windows(shared.clone()).as_deref(), Some(r"M:\"));
    assert_eq!(windows(shared.join("ü.mp3")).as_deref(), Some(r"M:\ü.mp3"));
    for hidden in [
        files,
        s.l.home.join("Music2/x"),
        s.l.tree(s.b.id, 2).join("drive_c/x"),
        "/etc/passwd".into(),
    ] {
        assert_eq!(windows(hidden.clone()), None, "{hidden:?}");
    }
    for (name, expected) in [
        ("com.txt", r"M:\com.txt"),
        ("nul/a", r"M:\nul\a"),
        ("console", r"M:\console"),
    ] {
        assert_eq!(windows(shared.join(name)).as_deref(), Some(expected));
    }
    for odd in [
        "what?.txt",
        "a:b",
        r"a\b",
        "dot.",
        "space ",
        "nul.txt",
        "Aux",
        "com1.log",
    ] {
        assert_eq!(windows(shared.join(odd)), None, "{odd}");
    }
}

#[test]
fn folders_that_cannot_be_shared_are_left_out() {
    let mut s = sample();
    let real = s.l.home.join("real");
    fs::create_dir_all(&real).unwrap();
    symlink(&real, s.l.home.join("link")).unwrap();
    for (letter, name) in [
        ('C', "real"),
        ('Z', "real"),
        ('Y', "real"),
        ('1', "real"),
        ('M', "link"),
        ('N', "gone"),
        ('O', "real"),
        ('o', "real"),
    ] {
        let path = s.l.home.join(name);
        share(&mut s.b, letter, &path, true);
    }
    let letters: Vec<_> = drives(&s.b, &s.l).into_iter().map(|d| (d.letter, d.path)).collect();
    assert_eq!(letters, [('O', real)]);
    s.b.kind = BottleKind::Steam;
    fs::create_dir_all(&s.l.steam).unwrap();
    let steam = s.l.steam.clone();
    let real = s.l.home.join("real");
    share(&mut s.b, 'G', &real, true);
    assert_eq!(drives(&s.b, &s.l)[0].path, steam);
}

#[test]
fn places_that_do_not_exist_yet() {
    let s = sample();
    let real = s.l.home.join("real");
    fs::create_dir_all(&real).unwrap();
    let link = s.l.home.join("link");
    symlink(&real, &link).unwrap();
    assert_eq!(real_path(&link.join("a/b")), real.join("a/b"));
    assert_eq!(real_path(&link).as_os_str(), real.as_os_str());
    // A Steam folder that is a link is still seen as one.
    let mut l = s.l.clone();
    l.steam = link.clone();
    assert_eq!(real_layout(&l).steam, link);
}

/// As the engine's `dir /x` showed them.
#[test]
fn short_names() {
    for (short, long) in [
        ("PROG~FBU", "Program Files"),
        ("prog~5p2", "Program Files (x86)"),
        ("PROG~BDQ", "ProgramData"),
        ("OPEN~JVB", "opencross"),
        ("ABC~~4IH.DOC", "a.b.c.document"),
        ("GR__~V4T.TXT", "Größe der Welt.txt"),
        ("MY_G~L5F.EXE", "My Game, Deluxe+.exe"),
        ("X_Y~~R0B", "x y"),
        ("___L~AXU.TXT", "ÀÉ long name.TXT"),
        ("____~VYD.DAT", "日本語の長い名前です.dat"),
    ] {
        assert!(is_short_for(short, long), "{long}");
        assert!(!is_short_for(short, "Program File"));
    }
    let s = sample();
    let c = s.l.tree(s.b.id, 1).join("drive_c");
    assert_eq!(
        to_mac(&s.b, &s.l, 1, r"C:\PROG~FBU\App\app.exe"),
        Some(c.join("Program Files/App/app.exe"))
    );
}
