//! Files that do not work, and files made to do harm.

use super::*;
use proptest::prelude::*;

#[test]
fn files_that_do_not_work_say_why() {
    let zip = |name: &str| samples::zip(&[(name, b"")]);
    let made_for = |machine| {
        Pe {
            machine,
            ..Pe::default()
        }
        .build()
    };
    let library = Pe {
        dll: true,
        ..Pe::default()
    };
    let document = samples::compound_file(&[("WordDocument".into(), vec![1; 9])]);
    let mut short_disc = samples::iso("X");
    short_disc[16 * 2048 + 82] = 9;
    for (name, data, expected) in [
        ("a.zip", &zip("AppxManifest.xml")[..], Code::UnsupportedStorePackage),
        (
            "a.zip",
            &zip("AppxMetadata/AppxBundleManifest.xml"),
            Code::UnsupportedStorePackage,
        ),
        ("a.MSIX", b"anything", Code::UnsupportedStorePackage),
        ("a.exe", &samples::dos(), Code::Unsupported16Bit),
        ("a.exe", &samples::windows_3(), Code::Unsupported16Bit),
        ("a.com", b"\xb4\x4c\xcd\x21", Code::Unsupported16Bit),
        ("a.exe", &made_for(0x01c4), Code::UnsupportedArm32),
        ("a.exe", &made_for(0x0200), Code::NotAWindowsFile),
        ("a.exe", &library.build(), Code::NotAWindowsFile),
        ("a.docx", &zip("word/document.xml"), Code::NotAWindowsFile),
        ("a.msi", &document, Code::NotAWindowsFile),
        ("a.exe", b"", Code::NotAWindowsFile),
        ("a.exe", b"\xcf\xfa\xed\xfe", Code::NotAWindowsFile),
        ("a.exe", b"%PDF-1.7", Code::NotAWindowsFile),
        ("a.exe", b"MZ", Code::DamagedFile),
        ("a.iso", &[0; 40 * 1024], Code::DiscUnreadable),
        ("a.iso", &short_disc, Code::DiscUnreadable),
    ] {
        assert_eq!(code(name, data), expected, "{name} {:?}", data.get(..64));
    }
    let zip = zip("a.exe");
    for damaged in [&zip[..zip.len() / 2], b"PK\x03\x04", b"<html>", b""] {
        assert_eq!(code("a.zip", damaged), Code::ArchiveUnreadable);
        assert_eq!(code("a.docx", damaged), Code::NotAWindowsFile);
    }
    let missing = inspect(Path::new("/nowhere/a b.exe")).unwrap_err();
    assert_eq!(
        (missing.code, missing.params["name"].as_str()),
        (Code::NotFound, "a b.exe")
    );
    assert_eq!(pe_info(Path::new("/nowhere/a.exe")).unwrap_err().code, Code::NotFound);
    assert_eq!(inspect(Path::new("/dev/null")).unwrap_err().code, Code::NotAWindowsFile);
}

/// Everything from where the headers are complete. Shorter ones may be anything.
#[test]
fn files_that_were_cut_off_say_so() {
    let big = Pe {
        data: vec![("GAME".into(), vec![7; 20_000])],
        ..Pe::named("Sample", "Sample")
    }
    .build();
    let msi = samples::msi("Sample", &["#inside.cab"]);
    for (name, data, from) in [
        ("program.exe", &big, 2048),
        ("nsis.exe", &samples::nsis(), 4096),
        ("inno.exe", &samples::inno(), 4096),
        ("seven.exe", &samples::seven_zip(), 4096),
        ("package.msi", &msi, 8),
    ] {
        assert!(check(name, data).is_ok(), "{name}");
        // Padding after the last piece of data may be missing.
        let padding = match name {
            "program.exe" => 4096,
            "package.msi" => 512,
            _ => 1,
        };
        let to = data.len() - padding;
        let from = from.min(data.len() - 100);
        for len in (from..to).step_by(13).chain([to]) {
            assert_eq!(code(name, &data[..len]), Code::DamagedFile, "{name} cut at {len}");
        }
    }
    // An old Office document is none of ours, whole or not.
    let document = samples::compound_file(&[("WordDocument".into(), vec![1; 9000])]);
    assert_eq!(code("a.doc", &document[..3000]), Code::NotAWindowsFile);
    assert_eq!(code("a.msi", &document), Code::NotAWindowsFile);
    assert_eq!(code("a.msi", &document[..3000]), Code::DamagedFile);
}

#[test]
fn every_beginning_of_every_sample_is_an_error_or_a_sane_answer() {
    for (name, data) in all_samples() {
        let dir = tempdir().unwrap();
        let path = dir.path().join(name);
        let step = if data.len() > 8192 { 7 } else { 1 };
        for len in (0..data.len()).step_by(step) {
            fs::write(&path, &data[..len]).unwrap();
            match inspect(&path) {
                Ok(part) => assert!(part.size == len as u64 && !part.title.is_empty()),
                Err(e) => assert!(
                    matches!(
                        e.code,
                        Code::NotAWindowsFile
                            | Code::DamagedFile
                            | Code::ArchiveUnreadable
                            | Code::DiscUnreadable
                            | Code::Unsupported16Bit
                    ),
                    "{name} cut at {len}: {e}"
                ),
            }
            let _ = pe_info(&path);
        }
    }
}

#[test]
fn chains_that_run_in_a_circle_end() {
    // Every entry of the sector table points to the sector itself.
    let mut msi = samples::msi("Sample", &[]);
    for (i, entry) in msi[512..1024].as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *entry = (i as u32).to_le_bytes();
    }
    assert_eq!(code("a.doc", &msi), Code::NotAWindowsFile);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1500, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn damaged_samples_never_panic(
        which in 0usize..12,
        changes in prop::collection::vec((any::<prop::sample::Index>(), prop_oneof![
            any::<u32>().prop_map(|v| v.to_le_bytes().to_vec()),
            Just(vec![0xff; 4]), Just(vec![0; 4]), Just(vec![0xff, 0xff, 0xff, 0x7f]),
            any::<u8>().prop_map(|b| vec![b]),
        ]), 1..12),
    ) {
        let (name, mut data) = all_samples().swap_remove(which);
        for (at, bytes) in &changes {
            let at = at.index(data.len());
            let end = (at + bytes.len()).min(data.len());
            data[at..end].copy_from_slice(&bytes[..end - at]);
        }
        let dir = folder(&[(name, &data)]);
        let path = dir.path().join(name);
        if let Ok(found) = inspect(&path) {
            prop_assert!(!found.title.is_empty() && found.title.chars().count() <= 80);
        }
        let _ = pe_info(&path);
    }

    #[test]
    fn random_bytes_never_panic(start in prop::sample::select(vec![
        b"".as_slice(), b"MZ", b"PK\x05\x06", b"PK\x03\x04", crate::compound::SIGNATURE,
    ]), rest in prop::collection::vec(any::<u8>(), 0..3000)) {
        let data = [start, &rest].concat();
        let dir = folder(&[("a.exe", &data)]);
        let _ = inspect(&dir.path().join("a.exe"));
    }

    #[test]
    fn any_text_gives_a_bounded_name(text in ".{0,300}") {
        let name = crate::title::clean(&text);
        prop_assert!(name.chars().count() <= 80 && !name.contains(char::is_control));
        prop_assert!(!crate::title::from_path(Path::new(&text)).is_empty());
        let _ = crate::markers::says_installer(&text);
    }
}
