//! Files a person picked.

use super::*;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

#[test]
fn imports_a_file() {
    let place = Place::new();
    let data = content(3 * MB);
    let file = place.layout.support.parent().unwrap().join("picked by hand.exe");
    fs::write(&file, &data).unwrap();
    let quarantine = b"0081;0;Test;";
    rustix::fs::setxattr(
        &file,
        "com.apple.quarantine",
        quarantine,
        rustix::fs::XattrFlags::empty(),
    )
    .unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
    let before = fs::metadata(&file).unwrap();

    let d = download("https://example.invalid/".into(), &data);
    for d in [
        &d,
        &d,
        &Download {
            sha256: String::new(),
            size: 0,
            ..d.clone()
        },
    ] {
        let path = place.archive.import(d, &file).unwrap();
        assert_eq!(path, place.layout.archive(&sha256(&data), NAME));
        assert_eq!(fs::read(&path).unwrap(), data);
        assert_eq!(attribute(&path, "com.apple.quarantine"), None);
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o644);
        assert_eq!(place.files(), [NAME]);
    }
    let after = fs::metadata(&file).unwrap();
    assert_eq!(
        (before.ino(), before.mtime_nsec(), before.mode()),
        (after.ino(), after.mtime_nsec(), after.mode())
    );
    assert!(attribute(&file, "com.apple.quarantine").is_some());
    // The archive needs no network now.
    place.fetch(&d).unwrap();
}

/// "Use a Local File" after a download that did not finish.
#[test]
fn an_import_replaces_the_unfinished_download() {
    let place = Place::new();
    let data = content(1000);
    let file = place.layout.support.parent().unwrap().join("picked.exe");
    fs::write(&file, &data).unwrap();
    let d = download("https://example.invalid/".into(), &data);
    place.leave_part(&d, &data[..500], None);
    place.archive.import(&d, &file).unwrap();
    assert_eq!(place.files(), [NAME]);

    // One that is still running keeps its file.
    let part = Partial::open(&place.part(&d), &mut |_| Ok(())).ok().unwrap();
    place.archive.import(&d, &file).unwrap();
    assert!(place.part(&d).exists());
    part.discard();
}

#[test]
fn refuses_to_import_another_file() {
    let place = Place::new();
    let folder = place.layout.support.parent().unwrap().to_owned();
    let data = content(1000);
    let mut wrong = data.clone();
    wrong[999] ^= 1;
    let d = download("https://example.invalid/".into(), &data);
    // The kept part of a download is not harmed by a wrong pick.
    place.leave_part(&d, &data[..500], None);
    for (name, content, expected) in [
        ("wrong", &wrong[..], Code::HashMismatch),
        ("short", &data[..999], Code::HashMismatch),
        ("empty", b"", Code::HashMismatch),
    ] {
        let file = folder.join(name);
        fs::write(&file, content).unwrap();
        let e = place.archive.import(&d, &file).unwrap_err();
        assert_eq!((e.code, e.params["name"].as_str()), (expected, name));
        assert_eq!(fs::read(&file).unwrap(), content);
    }
    assert_eq!(code(place.archive.import(&d, &folder)), Code::HashMismatch);
    assert_eq!(code(place.archive.import(&d, &folder.join("missing"))), Code::NotFound);
    assert_eq!(place.files(), [format!("{NAME}.part")]);
    assert_eq!(fs::read(place.part(&d)).unwrap(), &data[..500]);
}
