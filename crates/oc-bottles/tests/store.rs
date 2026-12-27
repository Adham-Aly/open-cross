mod common;

use common::*;
use oc_bottles::{Store, safe_fs};
use oc_model::*;
use std::{
    fs,
    io::Write,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Command,
    time::Duration,
};

#[test]
fn bottles_are_saved_listed_and_found() {
    let shop = Shop::new();
    assert_eq!(shop.store.list().unwrap(), []);
    let (b, a) = (shop.bottle("beta"), shop.bottle("Alpha"));
    let mut unfinished = bottle("New");
    unfinished.live_tree = 0;
    shop.store.save(&unfinished).unwrap();
    assert_eq!(code(shop.store.save(&b)), Code::Internal);

    // Damaged or foreign folders are left out, and stay.
    let broken = shop.bottle("Broken");
    fs::write(shop.layout.bottle_file(broken.id), "schema = 1\nname").unwrap();
    let copied = BottleId::new();
    fs::create_dir(shop.layout.bottle(copied)).unwrap();
    fs::copy(shop.layout.bottle_file(a.id), shop.layout.bottle_file(copied)).unwrap();
    fs::create_dir(shop.layout.bottles().join("something")).unwrap();
    symlink(shop.layout.bottle(a.id), shop.layout.bottle(BottleId::new())).unwrap();
    assert_eq!(code(shop.store.load(copied)), Code::BadData);

    let names: Vec<_> = shop.store.list().unwrap().into_iter().map(|b| b.name).collect();
    assert_eq!(names, ["Alpha", "beta"]);
    assert_eq!(shop.store.ids().unwrap().len(), 5);
    assert_eq!(shop.store.find(b.programs[0].id).unwrap(), (b, 0));
    assert_eq!(code(shop.store.find(ProgramId::new())), Code::NotFound);
    assert_eq!(code(shop.store.load(BottleId::new())), Code::NotFound);
}

#[test]
fn a_failed_or_wrong_change_writes_nothing() {
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    type Change = fn(&mut BottleFile) -> Result<()>;
    let wrong: [Change; 5] = [
        |b| {
            b.name = "x".into();
            Err(OcError::new(Code::Cancelled, "no"))
        },
        |b| {
            b.id = BottleId::new();
            Ok(())
        },
        |b| {
            b.files_folder = "..".into();
            Ok(())
        },
        |b| {
            b.files_folder = String::new();
            Ok(())
        },
        |b| {
            b.previous_tree = Some(b.live_tree);
            Ok(())
        },
    ];
    for change in wrong {
        shop.store.update(b.id, &mut |b| change(b)).unwrap_err();
        assert_eq!(shop.store.load(b.id).unwrap(), b);
    }
    let mut bad = bottle("x");
    bad.files_folder = "../../home".into();
    assert_eq!(code(shop.store.save(&bad)), Code::Internal);
    assert_eq!(code(shop.store.update(bad.id, &mut |_| Ok(()))), Code::NotFound);
    assert!(!shop.layout.bottle(bad.id).exists());
}

#[test]
fn a_new_bottle_starts_with_its_lock() {
    let shop = Shop::new();
    let mut b = bottle("Paint");
    b.live_tree = 0;
    let lock = shop.store.lock_exclusive(b.id, Duration::ZERO).unwrap();
    assert_eq!(shop.store.next_tree(b.id).unwrap(), 1);
    shop.store.save(&b).unwrap();
    shop.store.clone_template(&b.engine, (b.id, 1)).unwrap();
    shop.store.link_user_folders(&b, 1).unwrap();
    shop.store.flush_disk().unwrap();
    assert_eq!(shop.store.list().unwrap(), []);
    shop.store
        .update(b.id, &mut |b| {
            b.live_tree = 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(shop.store.list().unwrap().len(), 1);
    drop(lock);

    // Undoing one that never got that far, with the lock held, at every step.
    for steps in 0..3 {
        let mut b = bottle("Other");
        b.live_tree = 0;
        let lock = shop.store.lock_exclusive(b.id, Duration::ZERO).unwrap();
        if steps > 0 {
            shop.store.save(&b).unwrap();
        }
        if steps > 1 {
            shop.store.clone_template(&b.engine, (b.id, 1)).unwrap();
        }
        shop.store.delete(b.id, false).unwrap();
        assert!(!shop.layout.bottle(b.id).exists());
        drop(lock);
    }
}

#[test]
fn tree_numbers_are_never_used_twice() {
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    fs::create_dir(shop.layout.tree(b.id, 1).with_file_name("007")).unwrap();
    fs::write(shop.layout.tree(b.id, 30), "a file").unwrap();
    assert_eq!(shop.store.trees(b.id).unwrap(), [1]);
    assert_eq!(shop.store.next_tree(b.id).unwrap(), 2);
    shop.store.clone_tree((b.id, 1), (b.id, 9)).unwrap();
    assert_eq!(shop.store.trees(b.id).unwrap(), [1, 9]);
    assert_eq!(shop.store.next_tree(b.id).unwrap(), 10);
    shop.session(&b, 100, 11, Outcome::Ended);
    shop.store.delete_tree(b.id, 9).unwrap();
    shop.store.delete_tree(b.id, 9).unwrap();
    assert_eq!(shop.store.next_tree(b.id).unwrap(), 12);
    shop.session(&b, 101, u32::MAX, Outcome::Ended);
    assert_eq!(code(shop.store.next_tree(b.id)), Code::Internal);
}

#[test]
fn a_clone_is_complete_and_separate() {
    let shop = Shop::new();
    let victim = shop.place.victim();
    let b = shop.bottle("Paint");
    let tree = shop.layout.tree(b.id, 1);
    symlink(&victim.folder, tree.join("drive_c/away")).unwrap();
    fs::write(tree.join("drive_c/secret"), "x").unwrap();
    fs::set_permissions(tree.join("drive_c/secret"), fs::Permissions::from_mode(0o000)).unwrap();
    fs::create_dir(tree.join("drive_c/closed")).unwrap();
    fs::write(tree.join("drive_c/closed/file"), "x").unwrap();
    fs::set_permissions(tree.join("drive_c/closed"), fs::Permissions::from_mode(0o000)).unwrap();

    // Closed by an access list, and locked besides.
    for (name, rights) in [("list", "read"), ("folder", "list,search")] {
        let path = tree.join("drive_c").join(name);
        match name {
            "folder" => fs::create_dir(&path).unwrap(),
            _ => fs::write(&path, "x").unwrap(),
        }
        run(Command::new("/bin/chmod")
            .arg("+a")
            .arg(format!("everyone deny {rights}"))
            .arg(&path));
        chflags("uchg", &path);
    }

    shop.store.clone_tree((b.id, 1), (b.id, 2)).unwrap();
    let copy = shop.layout.tree(b.id, 2);
    assert_eq!(fs::read(copy.join("drive_c/closed/file")).unwrap(), b"x");
    assert_eq!(fs::read(copy.join("drive_c/list")).unwrap(), b"x");
    assert_eq!(fs::read_dir(copy.join("drive_c/folder")).unwrap().count(), 0);
    assert_eq!(fs::read(copy.join("drive_c/secret")).unwrap(), b"x");
    assert!(fs::symlink_metadata(copy.join("drive_c/away")).unwrap().is_symlink());
    fs::write(copy.join("system.reg"), "changed").unwrap();
    assert_eq!(fs::read(tree.join("system.reg")).unwrap(), b"REGEDIT");

    // Never into something that is there, never from something that is not a tree.
    assert_eq!(code(shop.store.clone_tree((b.id, 1), (b.id, 2))), Code::Internal);
    assert_eq!(fs::read(copy.join("system.reg")).unwrap(), b"changed");
    assert_eq!(code(shop.store.clone_tree((b.id, 1), (b.id, 0))), Code::Internal);
    assert_eq!(code(shop.store.clone_tree((b.id, 5), (b.id, 6))), Code::NotFound);
    symlink(&victim.folder, shop.layout.tree(b.id, 7)).unwrap();
    assert!(shop.store.clone_tree((b.id, 7), (b.id, 8)).is_err());
    assert_eq!(
        code(shop.store.clone_template(&EngineId("other".into()), (b.id, 8))),
        Code::EngineMissing
    );
    assert_eq!(
        code(shop.store.clone_tree((b.id, 1), (BottleId::new(), 1))),
        Code::NotFound
    );
    shop.store.delete_tree(b.id, 2).unwrap();
    shop.store.delete_tree(b.id, 7).unwrap();
    victim.assert_untouched();
}

/// Killed at any moment, the new tree is not there or complete, and can always be removed.
#[test]
fn a_killed_clone_leaves_a_tree_that_can_be_deleted() {
    const FILES: usize = 6_000;
    if let Some(root) = as_child() {
        let store = Store::new(Layout::inside(&root));
        let id = store.ids().unwrap()[0];
        store.clone_tree((id, 1), (id, 2)).unwrap();
        return;
    }
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    for folder in 0..FILES / 200 {
        let folder = shop.layout.tree(b.id, 1).join(format!("drive_c/{folder}"));
        fs::create_dir(&folder).unwrap();
        for file in 0..200 {
            fs::write(folder.join(file.to_string()), "x").unwrap();
        }
    }
    let size = safe_fs::folder_size(&shop.layout.tree(b.id, 1)).unwrap();
    let copy = shop.layout.tree(b.id, 2);
    // Longer and longer, until some clones were stopped and some were not.
    let (mut stopped, mut finished) = (0, 0);
    let mut delay = Duration::from_millis(1);
    while stopped + finished < 10 || finished < 3 {
        let mut child = start_child("a_killed_clone_leaves_a_tree_that_can_be_deleted", &shop.place.root);
        std::thread::sleep(delay);
        child.kill().unwrap();
        child.wait().unwrap();
        if copy.exists() {
            assert_eq!(safe_fs::folder_size(&copy).unwrap(), size);
            finished += 1;
        } else {
            stopped += 1;
            delay = delay * 6 / 5;
            assert!(delay < Duration::from_secs(60), "no clone ever finished");
        }
        shop.store.delete_tree(b.id, 2).unwrap();
        assert_eq!(shop.store.trees(b.id).unwrap(), [1]);
    }
    assert!(stopped > 0, "no clone was stopped");
}

#[test]
fn user_folders_become_links() {
    let shop = Shop::new();
    let b = shop.bottle("Größe & Co");
    let files = shop.layout.program_files("Größe & Co");
    let user = |tree| shop.layout.tree(b.id, tree).join("drive_c/users/user");
    for name in ["Documents", "Downloads", "Saved Games"] {
        assert_eq!(fs::read_link(user(1).join(name)).unwrap(), files.join(name));
        assert!(files.join(name).is_dir());
    }
    assert!(user(1).join("AppData/Roaming").is_dir());
    fs::write(user(1).join("Documents/letter"), "x").unwrap();
    shop.store.link_user_folders(&b, 1).unwrap();
    assert_eq!(fs::read(files.join("Documents/letter")).unwrap(), b"x");

    // A second bottle made from it gets its own folder.
    let mut twin = bottle("Twin");
    twin.files_folder = shop.store.clone_files(&b.files_folder, "größe & co", twin.id).unwrap();
    assert_eq!(twin.files_folder, "größe & co 2");
    shop.store.save(&twin).unwrap();
    shop.store.place_copied_files(&twin).unwrap();
    shop.store.clone_tree((b.id, 1), (twin.id, 1)).unwrap();
    shop.store.link_user_folders(&twin, 1).unwrap();
    let letter = shop.layout.tree(twin.id, 1).join("drive_c/users/user/Documents/letter");
    fs::write(&letter, "changed").unwrap();
    assert_eq!(fs::read(files.join("Documents/letter")).unwrap(), b"x");

    // A folder with contents stays as it is.
    fs::remove_file(user(1).join("Downloads")).unwrap();
    fs::create_dir(user(1).join("Downloads")).unwrap();
    fs::write(user(1).join("Downloads/mine"), "mine").unwrap();
    shop.store.link_user_folders(&b, 1).unwrap();
    assert_eq!(fs::read(user(1).join("Downloads/mine")).unwrap(), b"mine");
}

/// However far the copy of a bottle got, it is there completely or nothing of it is, and nothing else goes.
#[test]
fn an_interrupted_copy_leaves_nothing() {
    for with_files in [true, false] {
        for steps in 0..=5 {
            let shop = Shop::new();
            let files = |name: &str| shop.layout.program_files(name);
            let b = shop.bottle("Paint");
            fs::write(files("Paint/Documents/letter"), "x").unwrap();
            if !with_files {
                safe_fs::remove_tree(&files("Paint")).unwrap();
            }
            let mut twin = bottle("Paint copy");
            twin.live_tree = 0;
            let mut copy = |step| match step {
                0 => fs::create_dir(files(&format!(".copy-{}", twin.id))).unwrap(),
                1 => {
                    twin.files_folder = shop.store.clone_files("Paint", "Paint copy", twin.id).unwrap();
                }
                2 => shop.store.save(&twin).unwrap(),
                3 => shop.store.place_copied_files(&twin).unwrap(),
                4 => {
                    shop.store.clone_tree((b.id, 1), (twin.id, 1)).unwrap();
                    shop.store.link_user_folders(&twin, 1).unwrap();
                }
                _ => {
                    let live = shop.store.update(twin.id, &mut |b| {
                        b.live_tree = 1;
                        Ok(())
                    });
                    live.unwrap();
                }
            };
            (0..=steps).for_each(&mut copy);
            let taken = steps < 3;
            if taken {
                fs::create_dir(files("Paint copy")).unwrap();
                fs::write(files("Paint copy/own"), "own").unwrap();
            }

            assert_eq!(shop.store.copies().unwrap(), [twin.id]);
            for _ in 0..2 {
                shop.store.finish_copy(twin.id).unwrap();
            }
            assert_eq!(shop.store.copies().unwrap(), []);
            let bottles = shop.store.ids().unwrap();
            assert_eq!(bottles.contains(&twin.id), steps == 5, "{steps}");
            assert_eq!(files("Paint copy").exists(), taken || steps == 5, "{steps}");
            if taken {
                assert_eq!(fs::read(files("Paint copy/own")).unwrap(), b"own");
            } else if steps == 5 && with_files {
                assert_eq!(fs::read(files("Paint copy/Documents/letter")).unwrap(), b"x");
            }
            if with_files {
                assert_eq!(fs::read(files("Paint/Documents/letter")).unwrap(), b"x");
            }
        }
    }

    // Without a readable bottle.toml nobody knows whose the files are.
    let shop = Shop::new();
    let mut twin = bottle("Copy");
    twin.files_folder = shop.store.clone_files("Paint", "Copy", twin.id).unwrap();
    shop.store.save(&twin).unwrap();
    fs::write(shop.layout.bottle_file(twin.id), "?").unwrap();
    assert_eq!(code(shop.store.finish_copy(twin.id)), Code::BadData);
    assert_eq!(shop.store.copies().unwrap(), [twin.id]);
}

/// A program put links to someone else's folder everywhere our code comes by.
#[test]
fn planted_links_lead_nowhere() {
    let shop = Shop::new();
    let victim = shop.place.victim();
    fs::create_dir(victim.folder.join("Documents")).unwrap();
    fs::write(victim.folder.join("Documents/tax.pdf"), "tax").unwrap();
    let victim = shop.place.victim();
    let b = shop.bottle("Paint");
    let tree = shop.layout.tree(b.id, 1);
    let files = shop.layout.program_files("Paint");
    let replace = |path: &Path| {
        safe_fs::remove_tree(path).unwrap();
        symlink(&victim.folder, path).unwrap();
    };

    let user = tree.join("drive_c/users/user");
    replace(&user.join("Documents"));
    shop.store.link_user_folders(&b, 1).unwrap();
    assert_eq!(fs::read_link(user.join("Documents")).unwrap(), files.join("Documents"));
    victim.assert_untouched();
    for planted in [user.clone(), tree.join("drive_c/users"), tree.join("drive_c")] {
        replace(&planted);
        assert_eq!(code(shop.store.link_user_folders(&b, 1)), Code::BadData, "{planted:?}");
        victim.assert_untouched();
    }
    shop.store.clone_template(&b.engine, (b.id, 2)).unwrap();
    for planted in [files.join("Documents"), files.clone()] {
        replace(&planted);
        assert_eq!(code(shop.store.link_user_folders(&b, 2)), Code::BadData, "{planted:?}");
        victim.assert_untouched();
    }
    assert_eq!(
        code(shop.store.clone_files("Paint", "Copy", BottleId::new())),
        Code::BadData
    );

    // Our own folders of the bottle, were they ever reached.
    for folder in [
        shop.layout.sessions(b.id),
        shop.layout.requests(b.id),
        shop.layout.receipts(b.id),
        shop.layout.icons(b.id),
    ] {
        replace(&folder);
    }
    assert_eq!(code(shop.store.sessions(b.id)), Code::BadData);
    fs::create_dir_all(shop.layout.own_logs()).unwrap();
    replace(&shop.layout.logs(b.programs[0].id));
    shop.store.delete_tree(b.id, 2).unwrap();
    victim.assert_untouched();
    shop.store.delete(b.id, true).unwrap();
    victim.assert_untouched();
    assert!(!shop.layout.bottle(b.id).exists());
    assert!(fs::symlink_metadata(&files).is_err());
}

#[test]
fn the_live_tree_is_never_deleted() {
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    shop.store.clone_tree((b.id, 1), (b.id, 2)).unwrap();
    shop.store.clone_tree((b.id, 1), (b.id, 3)).unwrap();
    shop.store
        .update(b.id, &mut |b| {
            (b.live_tree, b.previous_tree) = (2, Some(1));
            Ok(())
        })
        .unwrap();
    assert_eq!(code(shop.store.delete_tree(b.id, 2)), Code::Internal);
    assert_eq!(code(shop.store.delete_tree(b.id, 0)), Code::Internal);
    shop.store.delete_tree(b.id, 1).unwrap();
    let after = shop.store.load(b.id).unwrap();
    assert_eq!((after.live_tree, after.previous_tree), (2, None));

    // Nobody knows which one is live.
    fs::write(shop.layout.bottle_file(b.id), "live_tree = ").unwrap();
    assert_eq!(code(shop.store.delete_tree(b.id, 3)), Code::BadData);
    assert_eq!(code(shop.store.delete(b.id, false)), Code::BadData);
    assert_eq!(code(shop.store.delete(b.id, true)), Code::BadData);
    assert_eq!(code(shop.store.next_tree(b.id)), Code::BadData);
    assert_eq!(shop.store.trees(b.id).unwrap(), [2, 3]);
}

#[test]
fn removing_keeps_the_files_unless_asked() {
    let shop = Shop::new();
    let (a, b) = (shop.bottle("Paint"), shop.bottle("Draw"));
    let letter = |name| shop.layout.program_files(name).join("Documents/letter");
    fs::write(letter("Paint"), "x").unwrap();
    fs::write(letter("Draw"), "x").unwrap();
    shop.session(&a, 5, 1, Outcome::Ended);
    shop.store.delete(a.id, false).unwrap();
    shop.store.delete(a.id, false).unwrap();
    assert!(!shop.layout.bottle(a.id).exists());
    assert!(!shop.layout.logs(a.programs[0].id).exists());
    assert!(letter("Paint").exists());
    assert_eq!(code(shop.store.delete(a.id, true)), Code::NotFound);
    shop.store.delete(b.id, true).unwrap();
    assert!(!shop.layout.program_files("Draw").exists());
    assert!(letter("Paint").exists());

    // The same program again finds what was kept.
    assert_eq!(shop.store.free_files_folder("paint").unwrap(), "paint");
    let again = shop.bottle("Paint");
    assert!(
        shop.layout
            .tree(again.id, 1)
            .join("drive_c/users/user/Documents/letter")
            .exists()
    );
}

/// Names come from installers, and one disk folder has many spellings.
#[test]
fn a_files_folder_belongs_to_one_bottle() {
    let shop = Shop::new();
    let victim = shop.place.victim();
    shop.bottle("Café");
    assert_eq!(shop.store.free_files_folder("CAFÉ").unwrap(), "CAFÉ 2");
    assert_eq!(shop.store.free_files_folder("Cafe\u{301}").unwrap(), "Cafe\u{301} 2");
    for name in ["..", "", "../../victim", "/", "a/../..", "\0", " . "] {
        assert!(
            safe_fs::is_plain_name(&shop.store.free_files_folder(name).unwrap()),
            "{name:?}"
        );
    }

    // A file changed by hand names a folder that is not one, or somebody else's.
    let b = shop.bottle("Draw");
    let path = shop.layout.bottle_file(b.id);
    let text = fs::read_to_string(&path).unwrap();
    for folder in ["..", ".", "", "../../victim", "/", "Draw/..", "Draw/"] {
        fs::write(
            &path,
            text.replace("files_folder = \"Draw\"", &format!("files_folder = {folder:?}")),
        )
        .unwrap();
        assert_eq!(code(shop.store.delete(b.id, true)), Code::BadData, "{folder:?}");
        assert!(path.exists());
    }
    fs::write(
        &path,
        text.replace("files_folder = \"Draw\"", "files_folder = \"cafE\u{301}\""),
    )
    .unwrap();
    assert_eq!(code(shop.store.delete(b.id, true)), Code::Internal);
    assert!(shop.layout.program_files("Café/Documents").exists());
    assert!(
        shop.layout.tree(b.id, 1).exists(),
        "a refused removal must remove nothing"
    );
    shop.store.delete(b.id, false).unwrap();
    assert!(shop.layout.program_files("Café/Documents").exists());
    victim.assert_untouched();
}

#[test]
fn sessions_are_sorted_and_pruned() {
    let shop = Shop::new();
    let mut b = shop.bottle("Paint");
    assert_eq!(shop.store.sessions(b.id).unwrap(), []);
    b.programs.push(program("Other"));
    for start in 1..=14 {
        shop.session(&b, start, 1, Outcome::Ended);
    }
    let mut other = b.clone();
    other.programs.remove(0);
    let other = shop.session(&other, 102, 1, Outcome::Crashed);
    // The oldest still runs: it is this very process.
    let pid = i32::try_from(std::process::id()).unwrap();
    let running = SessionFile {
        main_pid: pid,
        main_start: oc_proc::start_time(pid).unwrap(),
        started: 0,
        ended: None,
        outcome: Outcome::Running,
        log: shop.layout.logs(b.programs[0].id).join("0.log"),
        ..other.clone()
    };
    let running = SessionFile {
        program: Some(b.programs[0].id),
        ..running
    };
    fs::write(&running.log, "log").unwrap();
    shop.store.save_session(b.id, &running).unwrap();
    fs::write(shop.layout.logs(b.programs[0].id).join("notes.txt"), "mine").unwrap();
    fs::write(shop.layout.sessions(b.id).join("7-7.toml"), "schema = 1\npro").unwrap();

    let starts = |id| {
        let all = shop.store.sessions(b.id).unwrap().into_iter();
        all.filter(|s| s.program == Some(id))
            .map(|s| s.started)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        starts(b.programs[0].id),
        [14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0]
    );
    shop.store.prune_sessions(b.id).unwrap();
    assert_eq!(starts(b.programs[0].id), [14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 0]);
    assert_eq!(starts(b.programs[1].id), [102]);
    let logs = fs::read_dir(shop.layout.logs(b.programs[0].id)).unwrap().count();
    assert_eq!(logs, 10 + 1 + 1, "ten logs, the running one's and a file that is none");
    assert!(running.log.exists() && other.log.exists());

    shop.store.delete(b.id, false).unwrap();
    assert_eq!(code(shop.store.save_session(b.id, &running)), Code::NotFound);
    assert!(!shop.layout.bottle(b.id).exists());
}

#[test]
fn the_previous_tree_goes_after_three_good_endings() {
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    shop.store.clone_tree((b.id, 1), (b.id, 2)).unwrap();
    assert!(!shop.store.delete_settled_previous(b.id).unwrap());
    shop.store
        .update(b.id, &mut |b| {
            (b.live_tree, b.previous_tree) = (2, Some(1));
            Ok(())
        })
        .unwrap();
    for start in 1..=3 {
        shop.session(&b, start, 1, Outcome::Ended);
    }
    shop.session(&b, 4, 2, Outcome::Crashed);
    shop.session(&b, 5, 2, Outcome::Stopped);
    shop.session(&b, 6, 2, Outcome::Ended);
    shop.session(&b, 7, 2, Outcome::Ended);
    let other = shop.bottle("Other");
    let elsewhere = SessionFile {
        program: Some(other.programs[0].id),
        ..shop.session(&other, 8, 2, Outcome::Ended)
    };
    shop.store.save_session(b.id, &elsewhere).unwrap();
    assert!(!shop.store.delete_settled_previous(b.id).unwrap());

    shop.session(&b, 9, 2, Outcome::Ended);
    let in_use = shop.store.lock_shared(b.id, Duration::ZERO).unwrap();
    assert!(!shop.store.delete_settled_previous(b.id).unwrap());
    drop(in_use);
    assert!(shop.store.delete_settled_previous(b.id).unwrap());
    assert_eq!(shop.store.trees(b.id).unwrap(), [2]);
    assert_eq!(shop.store.load(b.id).unwrap().previous_tree, None);
    assert!(!shop.store.delete_settled_previous(b.id).unwrap());
}

#[test]
fn receipts() {
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    let receipt = Receipt {
        schema: 1,
        program: b.programs[0].id,
        installed: 1_798_163_470,
        ready: 1_798_163_480,
        first_ready: 1_798_163_480,
        source_name: "setup.exe".into(),
        source_sha256: "0".repeat(64),
        family: Some(InstallerFamily::Nsis),
        silent: true,
        exit_code: Some(3010),
        tree: 1,
        engine: engine(),
        uninstall_command: r#""C:\Program Files\x\uninstall.exe" /S"#.into(),
    };
    assert_eq!(shop.store.receipt(b.id, receipt.program).unwrap(), None);
    shop.store.save_receipt(b.id, &receipt).unwrap();
    assert_eq!(shop.store.receipt(b.id, receipt.program).unwrap().unwrap(), receipt);

    // An update, whose work is repeated after a crash, and then undone. The last repetition has nothing to restore.
    let update = Receipt {
        tree: 2,
        ..receipt.clone()
    };
    for _ in 0..2 {
        shop.store.save_receipt(b.id, &update).unwrap();
        assert_eq!(shop.store.receipt(b.id, receipt.program).unwrap().unwrap(), update);
    }
    shop.store.restore_receipt(b.id, receipt.program).unwrap();
    assert_eq!(shop.store.receipt(b.id, receipt.program).unwrap().unwrap(), receipt);
    for _ in 0..2 {
        shop.store.restore_receipt(b.id, receipt.program).unwrap();
        assert_eq!(shop.store.receipt(b.id, receipt.program).unwrap(), None);
    }

    shop.store.save_receipt(b.id, &receipt).unwrap();
    shop.store.save_receipt(b.id, &update).unwrap();
    for _ in 0..2 {
        shop.store.delete_receipt(b.id, receipt.program).unwrap();
        assert_eq!(fs::read_dir(shop.layout.receipts(b.id)).unwrap().count(), 0);
    }
}

/// The person's folder for files may be a link to another place, chosen by them.
#[test]
fn links_above_our_folders_are_fine() {
    let shop = Shop::new();
    let real = shop.place.root.join("elsewhere");
    fs::create_dir(&real).unwrap();
    symlink(&real, shop.place.root.join("way")).unwrap();
    let layout = Layout {
        files: shop.place.root.join("way/OpenCross"),
        ..shop.layout.clone()
    };
    let store = Store::new(layout);
    let b = bottle("Paint");
    store.save(&b).unwrap();
    store.clone_template(&b.engine, (b.id, 1)).unwrap();
    store.link_user_folders(&b, 1).unwrap();
    assert_eq!(
        fs::read_link(shop.layout.tree(b.id, 1).join("drive_c/users/user/Documents")).unwrap(),
        real.join("OpenCross/Files/Paint/Documents")
    );
    store.delete(b.id, true).unwrap();
    assert!(!real.join("OpenCross/Files/Paint").exists());
}

/// A program is added again while the files of its predecessor are still being removed.
#[test]
fn removed_files_take_nothing_new_with_them() {
    let shop = Shop::new();
    let old = shop.bottle("Paint");
    let documents = shop.layout.program_files("Paint/Documents");
    fill(&documents, 5_000);
    let again = std::thread::scope(|scope| {
        let removing = scope.spawn(|| shop.store.delete(old.id, true));
        wait_for("the old bottle to go", || !shop.layout.bottle_file(old.id).exists());
        assert!(!removing.is_finished(), "too few files: this proves nothing");
        let mut again = bottle("Paint");
        again.files_folder = shop.store.free_files_folder("Paint").unwrap();
        shop.store.save(&again).unwrap();
        shop.store.clone_template(&engine(), (again.id, 1)).unwrap();
        shop.store.link_user_folders(&again, 1).unwrap();
        let letter = shop
            .layout
            .tree(again.id, 1)
            .join("drive_c/users/user/Documents/letter");
        fs::write(letter, "new").unwrap();
        removing.join().unwrap().unwrap();
        again
    });
    let documents = shop.layout.program_files(&again.files_folder).join("Documents");
    assert_eq!(fs::read(documents.join("letter")).unwrap(), b"new");
    assert_eq!(fs::read_dir(documents).unwrap().count(), 1, "old files came along");
    assert_eq!(fs::read_dir(shop.layout.program_files("")).unwrap().count(), 1);
}

/// Killed at any moment, a removal leaves the whole bottle, or something that `ids` names and that can be finished.
#[test]
fn a_killed_removal_is_finished_later() {
    const FILES: usize = 500;
    if let Some(root) = as_child() {
        let store = Store::new(Layout::inside(&root));
        let id = store.ids().unwrap()[0];
        fs::write(root.join("begun"), "").unwrap();
        store.delete(id, true).unwrap();
        return;
    }
    let shop = Shop::new();
    let files = shop.layout.program_files("");
    let begun = shop.place.root.join("begun");
    let count = |folder: &Path| fs::read_dir(folder).map_or(0, Iterator::count);
    // Killed later and later, until some removals were not.
    let (mut in_files, mut in_tree, mut round) = (0, 0, 0_u32);
    while in_files < 3 || in_tree < 3 {
        round += 1;
        assert!(
            round < 500,
            "killed {in_files} times in the files, {in_tree} times later"
        );
        let b = shop.bottle("Paint");
        let (documents, tree) = (files.join("Paint/Documents"), shop.layout.tree(b.id, 1));
        fill(&documents, FILES);
        fill(&tree, FILES);
        let whole = count(&tree);
        let mut child = start_child("a_killed_removal_is_finished_later", &shop.place.root);
        wait_for("the removal", || begun.exists());
        std::thread::sleep(Duration::from_millis(u64::from(round * 7 % 300)));
        child.kill().unwrap();
        child.wait().unwrap();
        fs::remove_file(&begun).unwrap();

        let removed = files.join(format!(".removed-{}", b.id));
        if shop.layout.bottle_file(b.id).exists() {
            assert_eq!((count(&documents), count(&tree)), (FILES, whole));
            assert_eq!(shop.store.load(b.id).unwrap(), b);
            shop.store.delete(b.id, true).unwrap();
        } else if documents.exists() {
            // Between the two steps: the mark tells that the files are to go as well.
            assert_eq!((count(&documents), count(&tree)), (FILES, whole));
            shop.store.delete(b.id, false).unwrap();
        } else if removed.exists() || shop.layout.bottle(b.id).exists() {
            in_files += u32::from(removed.exists());
            in_tree += u32::from(!removed.exists());
            assert_eq!(shop.store.ids().unwrap(), [b.id], "nobody would ever finish this");
            shop.store.delete(b.id, false).unwrap();
        }
        assert_eq!(shop.store.ids().unwrap(), []);
        assert_eq!(count(&files), 0);
    }
}

/// What cannot be removed now is removed the next time, and what cannot be moved leaves everything as it is.
#[test]
fn a_removal_that_fails_can_be_repeated() {
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    let files = shop.layout.program_files("Paint");
    fs::write(files.join("Documents/letter"), "x").unwrap();
    let in_the_way = files.with_file_name(format!(".removed-{}", b.id));
    fs::create_dir(&in_the_way).unwrap();
    assert_eq!(code(shop.store.delete(b.id, true)), Code::Internal);
    assert_eq!(shop.store.list().unwrap(), std::slice::from_ref(&b));
    assert!(files.join("Documents/letter").exists() && shop.layout.tree(b.id, 1).exists());
    fs::remove_dir(&in_the_way).unwrap();

    // The person locked the folder in Finder, and then asked for it to be deleted.
    chflags("uchg", &files);
    let disk = Disk::new(&shop.place, "APFS", &files.join("Downloads"));
    shop.store.delete(b.id, true).unwrap_err();
    assert_eq!(shop.store.list().unwrap(), []);
    assert_eq!(shop.store.ids().unwrap(), [b.id]);
    assert!(!files.exists());
    drop(disk);
    shop.store.delete(b.id, false).unwrap();
    assert_eq!(shop.store.ids().unwrap(), []);
    assert_eq!(fs::read_dir(shop.layout.program_files("")).unwrap().count(), 0);
}

/// Nobody knows which folder a damaged bottle uses.
#[test]
fn the_files_of_a_damaged_bottle_are_not_given_away() {
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    let text = fs::read(shop.layout.bottle_file(b.id)).unwrap();
    fs::write(shop.layout.bottle_file(b.id), "schema = ").unwrap();
    assert_eq!(shop.store.free_files_folder("Paint").unwrap(), "Paint 2");
    assert_eq!(shop.store.free_files_folder("Draw").unwrap(), "Draw");
    fs::write(shop.layout.bottle_file(b.id), text).unwrap();

    // Only one bottle gets it, even when two ask at the same time.
    let mut second = bottle("Second");
    second.files_folder = "PAINT".into();
    assert_eq!(code(shop.store.save(&second)), Code::Internal);
    assert_eq!(shop.store.list().unwrap(), [b]);

    // Neither a file nor a link of the person can be a files folder.
    fs::write(shop.layout.program_files("Notes"), "mine").unwrap();
    symlink(&shop.place.root, shop.layout.program_files("Away")).unwrap();
    assert_eq!(shop.store.free_files_folder("Notes").unwrap(), "Notes 2");
    assert_eq!(shop.store.free_files_folder("Away").unwrap(), "Away 2");
}

/// Nothing half written stays, and removing a program is how people make room.
#[test]
fn a_full_disk() {
    let place = Place::new();
    let at = place.root.join("disk");
    fs::create_dir(&at).unwrap();
    let _disk = Disk::new(&place, "APFS", &at);
    let layout = Layout::inside(&at);
    let store = Store::new(layout.clone());
    let b = bottle("Paint");
    let lock = store.lock_exclusive(b.id, Duration::ZERO).unwrap();
    store.save(&b).unwrap();
    fs::create_dir_all(layout.tree(b.id, 1)).unwrap();
    store.link_user_folders(&b, 1).unwrap();
    fill(&layout.program_files("Paint/Documents"), 500);
    assert_eq!(code(store.clone_tree((b.id, 1), (b.id, 2))), Code::DiskFull);

    let mut all = fs::File::create(at.join("all")).unwrap();
    for size in [1 << 20, 4096] {
        while all.write_all(&vec![1; size]).and_then(|()| all.sync_all()).is_ok() {}
    }
    let long = |b: &mut BottleFile| {
        b.name = "x".repeat(100_000);
        Ok(())
    };
    assert_eq!(code(store.update(b.id, &mut { long })), Code::DiskFull);
    assert_eq!(store.load(b.id).unwrap(), b);
    let names = safe_fs::list(&layout.bottle(b.id)).unwrap();
    assert!(names.iter().all(|(name, _)| !name.ends_with(".tmp")), "{names:?}");
    store.delete(b.id, true).unwrap();
    drop(lock);
    assert_eq!(store.ids().unwrap(), []);
    assert_eq!(fs::read_dir(layout.program_files("")).unwrap().count(), 0);
}

/// Several processes add and remove a program of the same name: nobody ever loses a file or sees another's.
#[test]
fn processes_do_not_take_each_others_files() {
    const ROUNDS: usize = 25;
    let work = |store: &Store, layout: &Layout| {
        for _ in 0..ROUNDS {
            let mut b = bottle("Paint");
            let lock = store.lock_exclusive(b.id, Duration::ZERO).unwrap();
            loop {
                b.files_folder = store.free_files_folder("Paint").unwrap();
                match store.save(&b) {
                    Ok(()) => break,
                    // Another one was faster.
                    Err(e) => assert!(e.detail.contains("another bottle uses"), "{e}"),
                }
            }
            store.clone_template(&engine(), (b.id, 1)).unwrap();
            store.link_user_folders(&b, 1).unwrap();
            let letter = layout.program_files(&b.files_folder).join("Documents/letter");
            fs::write(&letter, b.id.to_string()).unwrap();
            store.clone_tree((b.id, 1), (b.id, 2)).unwrap();
            let commit = |b: &mut BottleFile| {
                (b.live_tree, b.previous_tree) = (2, Some(1));
                Ok(())
            };
            store.update(b.id, &mut { commit }).unwrap();
            store.delete_tree(b.id, 1).unwrap();
            assert!(store.list().unwrap().iter().any(|other| other.id == b.id));
            assert_eq!(fs::read_to_string(&letter).unwrap(), b.id.to_string());
            assert_eq!(fs::read_dir(letter.parent().unwrap()).unwrap().count(), 1);
            store.delete(b.id, true).unwrap();
            drop(lock);
        }
    };
    if let Some(root) = as_child() {
        let layout = Layout::inside(&root);
        return work(&Store::new(layout.clone()), &layout);
    }
    let shop = Shop::new();
    let start = || start_child("processes_do_not_take_each_others_files", &shop.place.root);
    let children = [start(), start(), start()];
    work(&shop.store, &shop.layout);
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    assert_eq!(shop.store.ids().unwrap(), []);
    assert_eq!(fs::read_dir(shop.layout.program_files("")).unwrap().count(), 0);
}

#[test]
fn what_killed_writers_left_goes_and_nothing_else() {
    let shop = Shop::new();
    let b = shop.bottle("A");
    let l = &shop.layout;
    let id = "0123456789abcdef0123456789abcdef";
    let old = std::time::SystemTime::now() - Duration::from_secs(3600);
    let make = |path: &Path, time| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::File::create(path).unwrap().set_modified(time).unwrap();
    };
    let folders = [
        l.support.clone(),
        l.jobs(),
        l.problems(),
        l.bottle(b.id),
        l.sessions(b.id),
        l.receipts(b.id),
    ];
    let victim = shop.place.root.join("precious");
    make(&victim, old);
    let mut kept = vec![victim.clone()];
    for folder in &folders {
        make(&folder.join(format!(".gone.toml.{id}.tmp")), old);
        let young = folder.join(format!(".busy.toml.{id}.tmp"));
        make(&young, std::time::SystemTime::now());
        kept.push(young);
        for name in [
            ".a.toml.backup.tmp".into(),
            format!("a.toml.{id}.tmp"),
            format!("..{id}.tmp"),
            format!(".a.toml.{id}0.tmp"),
            format!(".a.toml.{id}"),
        ] {
            make(&folder.join(&name), old);
            kept.push(folder.join(name));
        }
        let directory = folder.join(format!(".folder.{id}.tmp"));
        fs::create_dir(&directory).unwrap();
        fs::File::open(&directory).unwrap().set_modified(old).unwrap();
        kept.push(directory);
        let link = folder.join(format!(".link.{id}.tmp"));
        symlink(&victim, &link).unwrap();
        kept.push(link);
    }
    shop.store.remove_abandoned_files(&|_| true).unwrap();
    for folder in &folders {
        assert!(!folder.join(format!(".gone.toml.{id}.tmp")).exists(), "{folder:?}");
    }
    for path in kept {
        assert!(fs::symlink_metadata(&path).is_ok(), "{path:?}");
    }
    assert_eq!(shop.store.load(b.id).unwrap(), b);
}

#[test]
fn nothing_to_tidy_up_in_a_place_that_is_not_there() {
    let shop = Shop::new();
    shop.store.remove_abandoned_files(&|_| true).unwrap();
}

#[test]
fn a_bottle_takes_only_the_space_of_what_is_its_own() {
    const BIG: usize = 300_000;
    let shop = Shop::new();
    let template = shop.layout.template(&engine());
    fs::write(template.join("system.dll"), vec![1; BIG]).unwrap();
    let b = shop.bottle("Paint");
    assert_eq!(shop.store.own_size(b.id).unwrap(), links(&shop, &b, 1));

    // What is installed counts once, although the tree before the next install has it too.
    fs::write(shop.layout.tree(b.id, 1).join("paint.exe"), vec![2; 5000]).unwrap();
    shop.store.clone_tree((b.id, 1), (b.id, 2)).unwrap();
    let own = shop.store.own_size(b.id).unwrap();
    assert_eq!(own, 5000 + links(&shop, &b, 1) + links(&shop, &b, 2));
    // Everything together: the big file is there once as well.
    let all = safe_fs::folder_size(&shop.layout.support).unwrap();
    assert!((BIG as u64 + own..2 * BIG as u64).contains(&all), "{all}");

    // A file of the engine that was changed is the bottle's own.
    let mut changed = fs::File::options()
        .append(true)
        .open(shop.layout.tree(b.id, 2).join("system.dll"))
        .unwrap();
    changed.write_all(b"!").unwrap();
    changed.sync_all().unwrap();
    assert_eq!(shop.store.own_size(b.id).unwrap(), own + BIG as u64 + 1);

    // Without the template everything counts.
    safe_fs::remove_tree(&template).unwrap();
    assert!(shop.store.own_size(b.id).unwrap() > 2 * BIG as u64);
    assert_eq!(code(shop.store.own_size(BottleId::new())), Code::NotFound);
}

/// Bytes of the links to the files folder. Clones of links have their own place.
fn links(shop: &Shop, b: &BottleFile, tree: u32) -> u64 {
    let user = shop.layout.tree(b.id, tree).join("drive_c/users/user");
    let length = |name: &str| fs::symlink_metadata(user.join(name)).unwrap().len();
    oc_bottles::USER_FOLDERS.iter().map(|name| length(name)).sum()
}
