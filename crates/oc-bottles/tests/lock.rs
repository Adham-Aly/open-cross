mod common;

use common::*;
use oc_bottles::Store;
use oc_model::*;
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const ZERO: Duration = Duration::ZERO;
const LONG: Duration = Duration::from_secs(60);

fn store(root: &Path) -> (Store, BottleId) {
    let store = Store::new(Layout::inside(root));
    let id = store.ids().unwrap()[0];
    (store, id)
}

/// A second process that takes the lock, says so with a file, and holds it until it is killed.
fn hold_for_ever(root: &Path, exclusive: bool) {
    let (store, id) = store(root);
    let exclusive = exclusive.then(|| store.lock_exclusive(id, LONG).unwrap());
    let shared = exclusive.is_none().then(|| store.lock_shared(id, LONG).unwrap());
    fs::write(root.join(format!("held-{}", std::process::id())), "").unwrap();
    std::thread::sleep(LONG);
    drop((exclusive, shared));
}

#[test]
fn a_change_in_another_process_keeps_everyone_out() {
    if let Some(root) = as_child() {
        return hold_for_ever(&root, true);
    }
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    let mut child = start_child("a_change_in_another_process_keeps_everyone_out", &shop.place.root);
    let held = shop.place.root.join(format!("held-{}", child.id()));
    wait_for("the other process", || held.exists());

    let e = shop.store.lock_shared(b.id, ZERO).err().unwrap();
    assert_eq!((e.code, e.params["name"].as_str()), (Code::BottleChanging, "Paint"));
    let start = Instant::now();
    let wait = Duration::from_millis(200);
    let e = shop.store.lock_exclusive(b.id, wait).err().unwrap();
    assert_eq!((e.code, e.params["name"].as_str()), (Code::BottleBusy, "Paint"));
    assert!(start.elapsed() >= wait);
    // Settings may change at any time.
    shop.store
        .update(b.id, &mut |b| {
            b.high_resolution = true;
            Ok(())
        })
        .unwrap();

    // The lock goes with its process, however that ends, and someone who waits gets it.
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| shop.store.lock_shared(b.id, LONG).map(drop));
        child.kill().unwrap();
        child.wait().unwrap();
        waiting.join().unwrap().unwrap();
    });
    drop(shop.store.lock_exclusive(b.id, ZERO).unwrap());
}

#[test]
fn running_programs_share() {
    if let Some(root) = as_child() {
        return hold_for_ever(&root, false);
    }
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    let mut child = start_child("running_programs_share", &shop.place.root);
    let held = shop.place.root.join(format!("held-{}", child.id()));
    wait_for("the other process", || held.exists());
    let ours = shop.store.lock_shared(b.id, ZERO).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(code(shop.store.lock_exclusive(b.id, ZERO)), Code::BottleBusy);
    drop(ours);
    drop(shop.store.lock_exclusive(b.id, ZERO).unwrap());
}

/// Two processes add to the same bottle: no change of either is lost.
#[test]
fn changes_from_two_processes_all_arrive() {
    const EACH: usize = 40;
    let add = |store: &Store, id| {
        for _ in 0..EACH {
            store
                .update(id, &mut |b| {
                    b.programs.push(program("p"));
                    Ok(())
                })
                .unwrap();
        }
    };
    if let Some(root) = as_child() {
        let (store, id) = store(&root);
        return add(&store, id);
    }
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    let mut child = start_child("changes_from_two_processes_all_arrive", &shop.place.root);
    std::thread::scope(|scope| {
        let clone = shop.store.clone();
        scope.spawn(move || add(&clone, b.id));
        add(&shop.store, b.id);
    });
    assert!(child.wait().unwrap().success());
    assert_eq!(shop.store.load(b.id).unwrap().programs.len(), 1 + 3 * EACH);
}

#[test]
fn a_bottle_deleted_meanwhile_is_not_there() {
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    let lock = shop.store.lock_exclusive(b.id, ZERO).unwrap();
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| shop.store.lock_shared(b.id, LONG));
        std::thread::sleep(Duration::from_millis(100));
        shop.store.delete(b.id, false).unwrap();
        drop(lock);
        assert_eq!(code(waiting.join().unwrap()), Code::NotFound);
    });
    assert_eq!(code(shop.store.lock_shared(b.id, ZERO)), Code::NotFound);
    assert!(!shop.layout.bottle(b.id).exists());
}

/// Programs we start get no copy of the lock that would outlive ours.
#[test]
fn started_programs_do_not_keep_the_lock() {
    let shop = Shop::new();
    let b = shop.bottle("Paint");
    let lock = shop.store.lock_exclusive(b.id, ZERO).unwrap();
    let mut program = Command::new("/bin/cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    drop(lock);
    drop(shop.store.lock_exclusive(b.id, ZERO).unwrap());
    program.kill().unwrap();
    program.wait().unwrap();
}
