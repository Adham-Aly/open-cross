mod common;

use common::*;
use oc_bottles::safe_fs::{self, Kind};
use oc_model::*;
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::unix::{
        fs::{MetadataExt, PermissionsExt, symlink},
        net::UnixListener,
    },
    path::Path,
    process::Command,
};

/// Every function with a path that goes through a link, or is one, at every depth.
#[test]
fn nothing_goes_through_a_link() {
    let place = Place::new();
    let victim = place.victim();
    let tree = place.root.join("tree");
    fs::create_dir_all(tree.join("a")).unwrap();
    symlink(&victim.folder, tree.join("a/away")).unwrap();
    symlink("../../victim", tree.join("a/relative")).unwrap();
    symlink(victim.folder.join("precious.txt"), tree.join("a/file")).unwrap();
    symlink(victim.folder.join("new.txt"), tree.join("a/dangling")).unwrap();
    let ours = place.root.join("ours.txt");
    fs::write(&ours, "ours").unwrap();

    for inside in [
        "a/away/precious.txt",
        "a/relative/precious.txt",
        "a/away/inner/deep.txt",
        "a/file",
        "a/dangling",
    ] {
        let path = tree.join(inside);
        assert_eq!(code(safe_fs::open_read(&path)), Code::BadData, "{inside}");
        assert_eq!(code(safe_fs::read(&path, 100)), Code::BadData, "{inside}");
        assert_eq!(code(safe_fs::create(&path)), Code::BadData, "{inside}");
        assert!(!safe_fs::exists(&path), "{inside}");
    }
    for inside in ["a/away", "a/relative"] {
        let link = tree.join(inside);
        assert_eq!(code(safe_fs::list(&link)), Code::BadData);
        assert_eq!(code(safe_fs::folder_size(&link)), Code::BadData);
        assert_eq!(code(safe_fs::create_dir_all(&link)), Code::BadData);
        assert_eq!(code(safe_fs::create_dir_all(&link.join("x/y"))), Code::BadData);
        assert_eq!(code(safe_fs::copy_in(&ours, &link.join("x"))), Code::BadData);
        assert_eq!(code(safe_fs::copy_in_beside(&ours, &link, "x")), Code::BadData);
        assert_eq!(code(safe_fs::link(&ours, &link.join("x"))), Code::BadData);
        assert_eq!(code(safe_fs::metadata(&link.join("precious.txt"))), Code::BadData);
        assert_eq!(code(safe_fs::remove(&link.join("precious.txt"))), Code::BadData);
        assert_eq!(code(safe_fs::remove_empty_folder(&link.join("inner"))), Code::BadData);
        assert_eq!(code(safe_fs::remove_tree(&link.join("inner"))), Code::BadData);
        assert_eq!(
            code(safe_fs::rename(&link.join("precious.txt"), &tree.join("mine"))),
            Code::BadData
        );
        assert_eq!(code(safe_fs::rename(&ours, &link.join("x"))), Code::BadData);
        assert_eq!(safe_fs::metadata(&link).unwrap().unwrap().kind, Kind::Link);
        assert!(!safe_fs::remove_empty_folder(&link).unwrap());
    }
    assert!(!safe_fs::copy_in(&ours, &tree.join("a/file")).unwrap());
    assert!(!safe_fs::copy_in(&ours, &tree.join("a/dangling")).unwrap());
    victim.assert_untouched();

    // Links themselves can be moved, replaced and removed.
    safe_fs::rename(&tree.join("a/file"), &tree.join("moved")).unwrap();
    assert!(safe_fs::link(&ours, &tree.join("a/relative")).unwrap());
    safe_fs::remove(&tree.join("a/away")).unwrap();
    victim.assert_untouched();
    safe_fs::remove_tree(&tree).unwrap();
    assert!(!tree.exists());
    victim.assert_untouched();
    assert_eq!(fs::read_to_string(ours).unwrap(), "ours");
}

#[test]
fn a_path_cannot_climb_out() {
    let place = Place::new();
    let victim = place.victim();
    fs::create_dir(place.root.join("tree")).unwrap();
    for path in [
        place.root.join("tree/../victim/precious.txt"),
        "tree/x".into(),
        "".into(),
        "/".into(),
        "/..".into(),
    ] {
        assert_eq!(code(safe_fs::remove_tree(&path)), Code::BadData, "{path:?}");
        assert_eq!(code(safe_fs::remove(&path)), Code::BadData, "{path:?}");
        assert!(!safe_fs::exists(&path));
        assert!(safe_fs::open_read(&path).is_err());
    }
    victim.assert_untouched();
    for name in ["", ".", "..", "/", "a/b", "../a", "/a", "a/", "./a", "a\0b"] {
        assert!(!safe_fs::is_plain_name(name), "{name:?}");
    }
    for name in ["a", "...", ".a", "a b", "Notepad++", "日本語", "a\\b"] {
        assert!(safe_fs::is_plain_name(name), "{name:?}");
    }
}

#[test]
fn only_regular_files_are_opened_and_pipes_never_block() {
    let place = Place::new();
    let pipe = place.root.join("pipe");
    assert!(Command::new("/usr/bin/mkfifo").arg(&pipe).status().unwrap().success());
    assert_eq!(code(safe_fs::open_read(&pipe)), Code::BadData);
    assert!(safe_fs::create(&pipe).is_err());
    assert_eq!(code(safe_fs::copy_in(&pipe, &place.root.join("copy"))), Code::BadData);
    assert_eq!(safe_fs::metadata(&pipe).unwrap().unwrap().kind, Kind::Other);
    assert!(!safe_fs::exists(&pipe));
    assert_eq!(code(safe_fs::open_read(&place.root)), Code::BadData);
    assert_eq!(code(safe_fs::open_read(&place.root.join("no/such"))), Code::NotFound);
    assert_eq!(safe_fs::metadata(&place.root.join("no/such")).unwrap(), None);
    safe_fs::remove(&place.root.join("no/such")).unwrap();
    safe_fs::remove_tree(&place.root.join("no/such")).unwrap();
}

#[test]
fn files_are_created_read_and_listed() {
    let place = Place::new();
    let folder = place.root.join("a/b/c");
    safe_fs::create_dir_all(&folder).unwrap();
    safe_fs::create_dir_all(&folder).unwrap();
    let path = folder.join("Ünï.txt");
    safe_fs::create(&path).unwrap().write_all(b"long text").unwrap();
    safe_fs::create(&path).unwrap().write_all(b"text").unwrap();
    assert_eq!(safe_fs::read(&path, 4).unwrap(), b"text");
    assert_eq!(code(safe_fs::read(&path, 3)), Code::BadData);
    let mut all = String::new();
    safe_fs::open_read(&path).unwrap().read_to_string(&mut all).unwrap();
    assert_eq!(all, "text");
    // The disk ignores case, and so do we.
    assert!(safe_fs::exists(&place.root.join("A/B/c/üNÏ.TXT")));
    fs::create_dir(folder.join("z")).unwrap();
    symlink("nowhere", folder.join("l")).unwrap();
    let names: Vec<_> = safe_fs::list(&folder).unwrap();
    assert_eq!(
        names.iter().map(|(_, k)| *k).collect::<Vec<_>>(),
        [Kind::Link, Kind::Folder, Kind::File]
    );
    let meta = safe_fs::metadata(&path).unwrap().unwrap();
    assert_eq!((meta.kind, meta.size), (Kind::File, 4));
    assert!(meta.modified > 1_700_000_000);
    assert_eq!(safe_fs::folder_size(&place.root).unwrap(), 4 + "nowhere".len() as u64);
    assert_eq!(code(safe_fs::remove(&folder)), Code::Internal);
    assert!(!safe_fs::remove_empty_folder(&folder).unwrap());
    assert!(safe_fs::remove_empty_folder(&folder.join("z")).unwrap());
    assert!(safe_fs::remove_empty_folder(&folder.join("z")).unwrap());
    assert_eq!(code(safe_fs::rename(&path, &folder.join("l"))), Code::Internal);
    assert_eq!(fs::read(&path).unwrap(), b"text");
}

#[test]
fn copies_never_replace_and_can_be_changed() {
    let place = Place::new();
    let from = place.root.join("letter.txt");
    fs::write(&from, "original").unwrap();
    fs::set_permissions(&from, fs::Permissions::from_mode(0o400)).unwrap();
    chflags("uchg", &from);
    let to = place.root.join("Documents");
    fs::create_dir(&to).unwrap();
    let copy = |name| safe_fs::copy_in_beside(&from, &to, name).unwrap();
    let first = copy("letter.txt");
    assert_eq!(first, to.join("letter.txt"));
    fs::write(&first, "edited").unwrap();
    assert_eq!(copy("letter.txt"), to.join("letter 2.txt"));
    assert_eq!(copy("LETTER.txt"), to.join("LETTER 3.txt"));
    assert_eq!(copy("no extension"), to.join("no extension"));
    assert_eq!(copy("no extension"), to.join("no extension 2"));
    assert_eq!(copy(".hidden"), to.join(".hidden"));
    assert_eq!(copy(".hidden"), to.join(".hidden 2"));
    assert_eq!(fs::read_to_string(&first).unwrap(), "edited");
    assert_eq!(fs::read_to_string(to.join("letter 2.txt")).unwrap(), "original");
    assert_eq!(code(safe_fs::copy_in_beside(&from, &to, "../x")), Code::Internal);
    assert_eq!(
        code(safe_fs::copy_in(&place.root.join("no"), &to.join("no"))),
        Code::NotFound
    );
    chflags("nouchg", &from);
}

/// What programs and people do to files: locks, access lists, missing rights, pipes, sockets, very deep folders.
#[test]
fn remove_tree_copes_with_everything() {
    let place = Place::new();
    let victim = place.victim();
    let tree = place.root.join("tree");
    let deny = |path: &Path, rights: &str| {
        let list = format!("everyone deny {rights}");
        assert!(
            Command::new("/bin/chmod")
                .args(["+a", &list])
                .arg(path)
                .status()
                .unwrap()
                .success()
        );
    };
    for name in ["locked", "append", "none", "readonly", "acl", "deep", "Case", "\u{e9}"] {
        fs::create_dir_all(tree.join(name).join("sub")).unwrap();
        fs::write(tree.join(name).join("sub/file"), "x").unwrap();
        symlink(&victim.folder, tree.join(name).join("sub/link")).unwrap();
    }
    fs::write(tree.join("lonely"), "x").unwrap();
    fs::hard_link(tree.join("lonely"), tree.join("twin")).unwrap();
    assert!(
        Command::new("/usr/bin/mkfifo")
            .arg(tree.join("pipe"))
            .status()
            .unwrap()
            .success()
    );
    drop(UnixListener::bind(place.root.join("s")).unwrap());
    fs::rename(place.root.join("s"), tree.join("socket")).unwrap();
    // One very deep branch, longer than any path may be.
    let deep = "d".repeat(200);
    let mut here = tree.join("deep/sub");
    for round in 0..300 {
        fs::create_dir(here.join(&deep)).unwrap();
        if round % 3 == 2 {
            // Push the finished part one level down by moving it into a new folder.
            let outer = tree.join("deep/outer");
            fs::create_dir(&outer).unwrap();
            fs::rename(tree.join("deep/sub"), outer.join("sub")).unwrap();
            fs::rename(&outer, tree.join("deep/sub")).unwrap();
            here = tree.join("deep/sub");
            continue;
        }
        here = here.join(&deep);
    }
    for path in ["none/sub/file", "none/sub", "none"] {
        fs::set_permissions(tree.join(path), fs::Permissions::from_mode(0o000)).unwrap();
    }
    for path in ["readonly/sub/file", "readonly/sub", "readonly"] {
        fs::set_permissions(tree.join(path), fs::Permissions::from_mode(0o444)).unwrap();
    }
    for path in ["acl/sub/file", "acl/sub/link", "acl/sub", "acl"] {
        let rights = if path.ends_with("file") {
            "delete,writeattr"
        } else {
            "delete,delete_child,list,search"
        };
        if !path.ends_with("link") {
            deny(&tree.join(path), rights);
        }
    }
    for path in ["locked/sub/link", "locked/sub/file", "locked/sub", "locked"] {
        chflags("uchg", &tree.join(path));
    }
    for path in ["append/sub/file", "append/sub", "append"] {
        chflags("uappnd", &tree.join(path));
    }
    chflags("uchg", &tree);
    safe_fs::folder_size(&tree).unwrap();

    safe_fs::remove_tree(&tree).unwrap();
    assert!(fs::symlink_metadata(&tree).is_err());
    victim.assert_untouched();

    // A single link or file in the tree's place.
    symlink(&victim.folder, &tree).unwrap();
    chflags("uchg", &tree);
    safe_fs::remove_tree(&tree).unwrap();
    assert!(fs::symlink_metadata(&tree).is_err());
    victim.assert_untouched();
}

/// Only the way through the folders counts, not how many files may be open.
#[test]
fn depth_needs_no_open_files() {
    let place = Place::new();
    let tree = place.root.join("tree");
    let mut path = tree.clone();
    for _ in 0..400 {
        path.push("d");
    }
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("f"), "1234").unwrap();
    let open = || fs::read_dir("/dev/fd").unwrap().count();
    let before = open();
    assert_eq!(safe_fs::folder_size(&tree).unwrap(), 4);
    safe_fs::remove_tree(&tree).unwrap();
    assert!(open() <= before + 8, "descriptors leaked");
    assert!(!tree.exists());
}

/// Something keeps adding files and swapping folders for links while the tree is removed.
#[test]
fn a_running_program_cannot_turn_removal_against_others() {
    let place = Place::new();
    let victim = place.victim();
    let tree = place.root.join("tree");
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let spare = place.root.join("spare");
            symlink(&victim.folder, &spare).unwrap();
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let folder = tree.join("a/b");
                let _ = fs::create_dir_all(&folder);
                let _ = fs::write(folder.join("precious.txt"), "bait");
                let _ = fs::create_dir(folder.join("inner"));
                let _ = fs::rename(&folder, tree.join("a/c"));
                let _ = fs::rename(&spare, &folder);
                let _ = fs::rename(&folder, &spare);
            }
        });
        for _ in 0..3_000 {
            // It may fail while the other one works; it must not harm.
            let _ = safe_fs::remove_tree(&tree);
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    safe_fs::remove_tree(&tree).unwrap();
    victim.assert_untouched();
}

/// A disk that is not APFS, mounted inside a tree.
#[test]
fn other_disks_are_left_alone() {
    let place = Place::new();
    let tree = place.root.join("tree");
    let at = tree.join("inside/disk");
    fs::create_dir_all(&at).unwrap();
    let disk = Disk::new(&place, "HFS+", &at);
    fs::write(at.join("theirs"), "theirs").unwrap();
    assert_ne!(fs::metadata(&at).unwrap().dev(), fs::metadata(&tree).unwrap().dev());

    assert_eq!(code(safe_fs::remove_tree(&tree)), Code::Internal);
    assert_eq!(code(safe_fs::remove_tree(&at)), Code::Internal);
    assert_eq!(fs::read_to_string(at.join("theirs")).unwrap(), "theirs");
    assert_eq!(safe_fs::folder_size(&tree).unwrap(), 0);

    // Copying to it works without cloning, and still replaces nothing.
    let from = place.root.join("big");
    File::create(&from).unwrap().write_all(&vec![7; 300_000]).unwrap();
    assert!(safe_fs::copy_in(&from, &at.join("big")).unwrap());
    assert!(!safe_fs::copy_in(&from, &at.join("big")).unwrap());
    assert_eq!(fs::read(at.join("big")).unwrap(), fs::read(&from).unwrap());
    // Too much for the disk: says so and leaves no half file.
    let huge = File::create(&from).unwrap();
    huge.set_len(1 << 20).unwrap();
    for _ in 0..12_000 {
        (&huge).write_all(&[1; 4096]).unwrap();
    }
    assert_eq!(code(safe_fs::copy_in(&from, &at.join("huge"))), Code::DiskFull);
    assert!(!at.join("huge").exists());

    // No bottles there.
    let store = oc_bottles::Store::new(Layout::inside(&at));
    let b = bottle("Paint");
    store.save(&b).unwrap();
    let template = Layout::inside(&at).template(&engine());
    fs::create_dir_all(&template).unwrap();
    fs::write(Layout::inside(&at).engine_ready(&engine()), "").unwrap();
    assert_eq!(code(store.clone_template(&engine(), (b.id, 1))), Code::NotApfs);
    drop(disk);
    safe_fs::remove_tree(&tree).unwrap();
}

/// Whoever put their folder for files on a disk from a camera shop.
#[test]
fn moving_works_on_every_disk_and_replaces_nothing() {
    let place = Place::new();
    for kind in ["APFS", "ExFAT"] {
        let at = place.root.join(kind);
        fs::create_dir(&at).unwrap();
        let _disk = Disk::new(&place, kind, &at);
        for name in ["a", "b"] {
            fs::create_dir(at.join(name)).unwrap();
            fs::write(at.join(name).join("file"), name).unwrap();
        }
        assert_eq!(code(safe_fs::rename(&at.join("a"), &at.join("b"))), Code::Internal);
        assert_eq!(
            code(safe_fs::rename(&at.join("a/file"), &at.join("b/file"))),
            Code::Internal
        );
        assert_eq!(fs::read(at.join("b/file")).unwrap(), b"b");
        if kind == "APFS" {
            chflags("uchg", &at.join("a"));
        }
        safe_fs::rename(&at.join("a"), &at.join("c")).unwrap();
        assert_eq!(fs::read(at.join("c/file")).unwrap(), b"a");
        assert!(!at.join("a").exists());
    }
}
