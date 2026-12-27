//! Archive-level tests on libarchive's RAR test files (tests/fixtures/libarchive, see the README
//! there). Run with `cargo test --release`: two fixtures hold a 241 MB file.

use std::io::{Cursor, Read};
use std::path::PathBuf;

use rar_reader::{
    Archive, Checksum, EntryKind, Error, Format, LimitKind, Limits, Method, Unsupported,
};

fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/libarchive")
        .join(name)
}

fn bytes(name: &str) -> Vec<u8> {
    std::fs::read(path(name)).unwrap()
}

fn open_path(
    path: impl AsRef<std::path::Path>,
    limits: Limits,
) -> rar_reader::Result<Archive<std::io::BufReader<std::fs::File>>> {
    Archive::open_path(path, limits, None)
}

fn open(name: &str) -> Archive<std::io::BufReader<std::fs::File>> {
    open_path(path(name), Limits::default()).unwrap()
}

fn names<R>(a: &Archive<R>) -> Vec<&str> {
    a.entries().iter().map(|e| e.name.as_str()).collect()
}

/// Tests every regular file and returns how many there were.
fn test_all<R: Read + std::io::Seek>(a: &mut Archive<R>) -> usize {
    let mut n = 0;
    for i in 0..a.entries().len() {
        if a.entries()[i].is_file() {
            a.test(i)
                .unwrap_or_else(|e| panic!("{}: {e}", a.entries()[i].name));
            n += 1;
        }
    }
    n
}

/// A small bitwise CRC-32 to patch header checksums.
fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// Offsets of the RAR 4 file headers (type 0x74) of an archive.
fn rar4_file_headers(d: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut pos = 7;
    while pos + 7 <= d.len() {
        let ty = d[pos + 2];
        let flags = u16::from_le_bytes([d[pos + 3], d[pos + 4]]);
        let size = u16::from_le_bytes([d[pos + 5], d[pos + 6]]) as usize;
        let mut add = 0usize;
        if ty == 0x74 || flags & 0x8000 != 0 {
            add = u32::from_le_bytes([d[pos + 7], d[pos + 8], d[pos + 9], d[pos + 10]]) as usize;
        }
        if ty == 0x74 {
            out.push(pos);
        }
        if ty == 0x7b {
            break;
        }
        pos += size + add;
    }
    out
}

fn fix_rar4_crc(d: &mut [u8], pos: usize) {
    let size = u16::from_le_bytes([d[pos + 5], d[pos + 6]]) as usize;
    let c = (crc32(&d[pos + 2..pos + size]) & 0xffff) as u16;
    d[pos..pos + 2].copy_from_slice(&c.to_le_bytes());
}

#[test]
fn rar4_stored_links_and_directories() {
    let mut a = open("test_read_format_rar.rar");
    assert_eq!(a.format(), Format::Rar4);
    assert!(!a.is_solid() && !a.is_multi_volume());
    assert_eq!(
        names(&a),
        [
            "test.txt",
            "testlink",
            "testdir/test.txt",
            "testdir",
            "testemptydir"
        ]
    );
    let e = &a.entries()[1];
    assert_eq!(
        e.kind,
        EntryKind::Symlink {
            target: b"test.txt".to_vec(),
            directory: false
        }
    );
    assert!(a.entries()[3].is_dir());
    assert_eq!(a.entries()[0].size, 20);
    assert_eq!(a.entries()[0].checksum, Some(Checksum::Crc32(0xbec8_a242)));
    assert_eq!(a.extract_to_vec(0).unwrap().len(), 20);
    assert!(matches!(a.extract_to_vec(1), Err(Error::NotAFile)));
    assert!(matches!(a.extract_to_vec(3), Err(Error::NotAFile)));
    assert!(matches!(a.extract_to_vec(99), Err(Error::NoSuchEntry(99))));
    // The DOS time as stored (local time of the archiving computer).
    let t = a.entries()[0].modified.unwrap();
    assert!(!t.utc);
    assert_eq!(t.to_string(), "2011-06-26T14:53:46");
}

#[test]
fn rar4_lzss_and_ppmd_levels() {
    for (name, method) in [
        ("test_read_format_rar_compress_normal.rar", Method::Normal),
        ("test_read_format_rar_compress_best.rar", Method::Best),
    ] {
        let mut a = open(name);
        assert_eq!(a.entries()[0].name, "LibarchiveAddingTest.html");
        assert_eq!(a.entries()[0].size, 20111);
        assert_eq!(a.entries()[0].method, method);
        assert_eq!(test_all(&mut a), 3);
        // Both copies of the page are the same bytes.
        assert_eq!(a.extract_to_vec(0).unwrap(), a.extract_to_vec(3).unwrap());
    }
    let mut a = open("test_read_format_rar3_lowdist_reset.rar");
    assert_eq!(test_all(&mut a), 1);
}

#[test]
fn rar4_large_streams() {
    // PPMd blocks switching to LZSS and back, 241,647,978 bytes from 176,700.
    let mut a = open("test_read_format_rar_ppmd_lzss_conversion.rar");
    assert_eq!(a.entries()[0].size, 241_647_978);
    assert_eq!(test_all(&mut a), 1);
    // Several LZSS blocks with new tables, 20 MB.
    let mut a = open("test_read_format_rar_multi_lzss_blocks.rar");
    assert_eq!(test_all(&mut a), 1);
}

#[test]
fn rar4_filters() {
    // A Windows program compressed with RAR's x86 and other standard filters.
    let mut a = open("test_read_format_rar_filter.rar");
    assert_eq!(names(&a), ["bsdcat.exe"]);
    let data = a.extract_to_vec(0).unwrap();
    assert_eq!(data.len(), 204_288);
    assert_eq!(&data[..2], b"MZ");
}

#[test]
fn rar4_names_and_windows_attributes() {
    let a = open("test_read_format_rar_unicode.rar");
    assert_eq!(
        a.entries()[1].name,
        "表だよ/漢字長いファイル名long-filename-in-漢字.txt"
    );
    assert_eq!(a.entries()[5].name, "abcdefghijklmnopqrsテスト.txt");
    let mut a = open("test_read_format_rar_windows.rar");
    assert_eq!(a.entries()[0].name, "testdir/test.txt");
    assert!(a.entries()[3].is_dir());
    assert_eq!(test_all(&mut a), 3);
}

#[test]
fn rar4_volumes_both_namings() {
    // part0001 .. part0004: a 241 MB PPMd file split over three volumes, then six entries.
    let mut a = open("test_read_format_rar_multivolume.part0001.rar");
    assert!(a.is_multi_volume());
    assert_eq!(a.volume_count(), 4);
    assert_eq!(a.entries().len(), 7);
    assert_eq!(a.entries()[0].first_volume, 0);
    assert_eq!(a.entries()[0].last_volume, 2);
    assert_eq!(test_all(&mut a), 4);
    for (first, files, volumes) in [
        ("test_rar_multivolume_multiple_files.part1.rar", 2, 6),
        ("test_rar_multivolume_single_file.part1.rar", 1, 3),
        ("test_rar_multivolume_uncompressed_files.part01.rar", 6, 10),
    ] {
        let mut a = open(first);
        assert_eq!(a.volume_count(), volumes, "{first}");
        assert_eq!(test_all(&mut a), files, "{first}");
    }
    // A later volume on its own is refused.
    assert!(matches!(
        open_path(
            path("test_rar_multivolume_single_file.part2.rar"),
            Limits::default()
        ),
        Err(Error::NotFirstVolume)
    ));
    // The first volume alone: the split file's continuation is missing.
    let first = std::fs::File::open(path("test_rar_multivolume_single_file.part1.rar")).unwrap();
    assert!(matches!(
        Archive::with_volumes(first, |_| Ok(None), Limits::default(), None),
        Err(Error::MissingVolume(1))
    ));
}

#[test]
fn volume_callback_gets_each_index() {
    let mut asked = Vec::new();
    let first = Cursor::new(bytes("test_read_format_rar5_multiarchive.part01.rar"));
    let mut a = Archive::with_volumes(
        first,
        |n| {
            asked.push(n);
            let p = path(&format!(
                "test_read_format_rar5_multiarchive.part{:02}.rar",
                n + 1
            ));
            Ok(std::fs::read(p).ok().map(Cursor::new))
        },
        Limits::default(),
        None,
    )
    .unwrap();
    assert_eq!(asked, (1..8).collect::<Vec<u32>>());
    assert_eq!(a.volume_count(), 8);
    assert!(a.entries()[0].name.ends_with("bin/bsdcat_test"));
    assert_eq!(test_all(&mut a), 2);
    // Volumes handed over out of order are noticed.
    let first = Cursor::new(bytes("test_read_format_rar5_multiarchive.part01.rar"));
    let r = Archive::with_volumes(
        first,
        |_| {
            Ok(Some(Cursor::new(bytes(
                "test_read_format_rar5_multiarchive.part03.rar",
            ))))
        },
        Limits::default(),
        None,
    );
    assert!(matches!(
        r,
        Err(Error::WrongVolume {
            expected: 1,
            found: 2
        })
    ));
}

#[test]
fn rar5_compressed_stored_and_hashes() {
    let mut a = open("test_read_format_rar5_compressed.rar");
    assert_eq!(a.format(), Format::Rar5);
    assert_eq!(a.entries()[0].size, 1200);
    assert_eq!(test_all(&mut a), 1);
    let mut a = open("test_read_format_rar5_stored.rar");
    assert_eq!(
        a.extract_to_vec(0).unwrap(),
        b"hello libarchive test suite!\n"
    );
    let mut a = open("test_read_format_rar5_blake2.rar");
    assert!(matches!(
        a.entries()[0].checksum,
        Some(Checksum::Blake2sp(_))
    ));
    assert_eq!(test_all(&mut a), 1);
    let mut a = open("test_read_format_rar5_arm.rar");
    assert_eq!(&a.extract_to_vec(0).unwrap()[..4], b"\x7fELF");
    let mut a = open("test_read_format_rar5_win32.rar");
    assert!(a.entries()[0].is_dir());
    assert_eq!(test_all(&mut a), 7);
    let t = a.entries()[1].modified.unwrap();
    assert!(t.utc);
}

#[test]
fn rar5_solid_in_any_order() {
    let mut a = open("test_read_format_rar5_solid.rar");
    assert!(a.is_solid());
    let n = a.entries().len();
    let forward: Vec<Vec<u8>> = (0..n).map(|i| a.extract_to_vec(i).unwrap()).collect();
    // Backwards: each extraction decodes the stream from its start again.
    for i in (0..n).rev() {
        assert_eq!(a.extract_to_vec(i).unwrap(), forward[i]);
    }
    // Every other one, and a fresh archive starting in the middle.
    let mut b = open("test_read_format_rar5_solid.rar");
    for i in [3, 5, 6, 1] {
        assert_eq!(b.extract_to_vec(i).unwrap(), forward[i]);
    }
    let mut c = open("test_read_format_rar5_multiple_files_solid.rar");
    assert_eq!(test_all(&mut c), 4);
    // Solid stream across four volumes.
    let mut d = open("test_read_format_rar5_multiarchive_solid.part01.rar");
    assert_eq!(d.volume_count(), 4);
    assert_eq!(test_all(&mut d), 9);
}

#[test]
fn rar5_links_versions_and_names() {
    let a = open("test_read_format_rar5_symlink.rar");
    assert_eq!(
        a.entries()[1].kind,
        EntryKind::Symlink {
            target: b"file.txt".to_vec(),
            directory: false
        }
    );
    assert_eq!(
        a.entries()[2].kind,
        EntryKind::Symlink {
            target: b"dir".to_vec(),
            directory: true
        }
    );
    let a = open("test_read_format_rar5_hardlink.rar");
    assert_eq!(
        a.entries()[1].kind,
        EntryKind::Hardlink {
            target: b"file.txt".to_vec()
        }
    );
    let a = open("test_read_format_rar5_extra_field_version.rar");
    assert_eq!(names(&a), ["bin/2to3;1", "bin/2to3"]);
    assert_eq!(a.entries()[0].file_version, Some(1));
    let a = open("test_read_format_rar5_unicode.rar");
    assert_eq!(a.entries()[0].name, "👋🌎.txt");
    let mut a = open("test_read_format_rar5_redir_varint_2byte.rar");
    assert_eq!(
        a.entries()[0].kind,
        EntryKind::Symlink {
            target: vec![b'a'; 128],
            directory: false
        }
    );
    assert_eq!(test_all(&mut a), 0);
}

#[test]
fn encryption_without_a_password_is_reported() {
    for name in [
        "test_read_format_rar4_encrypted_filenames.rar",
        "test_read_format_rar4_solid_encrypted_filenames.rar",
        "test_read_format_rar5_encrypted_filenames.rar",
        "test_read_format_rar5_solid_encrypted_filenames.rar",
        "test_read_format_rar_encryption_header.rar",
    ] {
        assert!(
            matches!(
                open_path(path(name), Limits::default()),
                Err(Error::Unsupported(Unsupported::EncryptedHeaders))
            ),
            "{name}"
        );
    }
    for name in [
        "test_read_format_rar4_encrypted.rar",
        "test_read_format_rar5_encrypted.rar",
        "test_read_format_rar_encryption_partially.rar",
        "test_read_format_rar_encryption_data.rar",
    ] {
        let mut a = open(name);
        assert!(
            matches!(
                a.check_password(),
                Err(Error::Unsupported(Unsupported::EncryptedData)) | Err(Error::WrongPassword)
            ),
            "{name}"
        );
        let mut refused = 0;
        for i in 0..a.entries().len() {
            let e = a.entries()[i].clone();
            if !e.is_file() {
                continue;
            }
            match a.test(i) {
                Ok(()) => assert!(!e.encrypted),
                Err(Error::Unsupported(Unsupported::EncryptedData)) => {
                    assert!(e.encrypted);
                    refused += 1;
                }
                Err(err) => panic!("{name}: {err}"),
            }
        }
        assert!(refused > 0, "{name}");
    }
}

/// The files of rarfile's tests, with what is in them.
fn more(name: &str) -> PathBuf {
    path("").with_file_name("rarfile").join(name)
}

fn open_with(
    path: PathBuf,
    password: &str,
) -> rar_reader::Result<Archive<std::io::BufReader<std::fs::File>>> {
    let mut a = Archive::open_path(path, Limits::default(), Some(password))?;
    a.check_password()?;
    Ok(a)
}

#[test]
fn passwords() {
    for (file, password, files, size) in [
        // Only the contents, and the names as well.
        (more("rar3-comment-hpsw.rar"), "password", 2, 0),
        (more("rar5-psw.rar"), "password", 2, 4096),
        (more("rar5-psw-blake.rar"), "password", 2, 4096),
        (more("rar5-hpsw.rar"), "password", 2, 4096),
        (
            path("test_read_format_rar4_solid_encrypted.rar"),
            "password",
            4,
            72,
        ),
        (
            path("test_read_format_rar4_solid_encrypted_filenames.rar"),
            "password",
            4,
            72,
        ),
        (
            path("test_read_format_rar5_solid_encrypted.rar"),
            "password",
            4,
            72,
        ),
        (
            path("test_read_format_rar5_solid_encrypted_filenames.rar"),
            "password",
            4,
            72,
        ),
        (
            path("test_read_format_rar_encryption_data.rar"),
            "12345678",
            2,
            32,
        ),
        (
            path("test_read_format_rar_encryption_header.rar"),
            "12345678",
            2,
            32,
        ),
        (
            path("test_read_format_rar_encryption_partially.rar"),
            "12345678",
            2,
            32,
        ),
    ] {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        for wrong in [
            "",
            "Password",
            "a wrong one that is longer than any other of these",
        ] {
            let result = open_with(file.clone(), wrong).map(|_| ());
            assert!(
                matches!(result, Err(Error::WrongPassword)),
                "{name}: {result:?}"
            );
        }
        let mut a = open_with(file, password).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(test_all(&mut a), files, "{name}");
        assert_eq!(
            a.entries().iter().map(|e| e.size).sum::<u64>(),
            size,
            "{name}"
        );
    }
}

#[test]
fn a_password_can_come_later_and_again() {
    let mut a = open_path(more("rar5-psw.rar"), Limits::default()).unwrap();
    assert!(matches!(
        a.check_password(),
        Err(Error::Unsupported(Unsupported::EncryptedData))
    ));
    a.set_password("no");
    assert!(matches!(a.check_password(), Err(Error::WrongPassword)));
    assert!(matches!(a.test(0), Err(Error::WrongPassword)));
    a.set_password("password");
    a.check_password().unwrap();
    assert_eq!(test_all(&mut a), 2);
}

#[test]
fn rar4_solid_streams() {
    let mut a = open_path(more("rar3-solid.rar"), Limits::default()).unwrap();
    assert!(a.is_solid() && a.entries()[1].solid);
    let first = a.extract_to_vec(0).unwrap();
    // In any order, also from the start again.
    let last = a.entries().len() - 1;
    let end = a.extract_to_vec(last).unwrap();
    assert_eq!(a.extract_to_vec(0).unwrap(), first);
    assert_eq!(a.extract_to_vec(last).unwrap(), end);
    assert!(test_all(&mut a) >= 2);
}

#[test]
fn compression_of_rar_2() {
    for name in ["rar202-comment-nopsw.rar", "rar2-unix-owner.rar"] {
        let mut a = open_path(more(name), Limits::default()).unwrap();
        assert!(a.entries().iter().any(|e| e.unpack_version == 20), "{name}");
        assert!(test_all(&mut a) > 0, "{name}");
    }
    let mut a = Archive::open_path(
        more("rar202-comment-psw.rar"),
        Limits::default(),
        Some("password"),
    )
    .unwrap();
    assert!(matches!(
        a.check_password(),
        Err(Error::Unsupported(Unsupported::OldEncryption))
    ));
    let mut a = open_path(more("rar15-comment.rar"), Limits::default()).unwrap();
    assert!(matches!(
        a.test(0),
        Err(Error::Unsupported(Unsupported::OldCompression(15)))
    ));
}

#[test]
fn parts_with_old_and_new_names() {
    for name in ["rar3-old.rar", "rar3-vols.part1.rar", "rar5-vols.part1.rar"] {
        let mut a = open_path(more(name), Limits::default()).unwrap();
        assert_eq!(a.volume_count(), 3, "{name}");
        assert_eq!(names(&a), ["vols/bigfile.txt", "vols/smallfile.txt"]);
        assert_eq!(test_all(&mut a), 2);
    }
}

#[test]
fn a_window_that_grows_in_a_solid_stream() {
    for name in [
        "test_read_format_rar5_solid_window_history.rar",
        "test_read_format_rar5_solid_window_grow.rar",
    ] {
        let mut a = open(name);
        assert!(test_all(&mut a) >= 2, "{name}");
    }
}

#[test]
fn self_extractor_stub_and_offset_start() {
    // An invented executable stub (not a real self-extractor program) before the archive.
    for name in [
        "test_read_format_rar_compress_best.rar",
        "test_read_format_rar5_solid.rar",
    ] {
        let mut data = b"MZ".to_vec();
        data.extend((2..0x2310u32).map(|i| (i * 7 + 3) as u8));
        let stub = data.len();
        data.extend(bytes(name));
        let mut a = Archive::new(Cursor::new(data)).unwrap();
        assert_eq!(a.sfx_offset(), stub as u64);
        assert!(test_all(&mut a) > 0);
    }
    // An archive inside a larger stream, read from where the reader stands.
    let mut data = vec![0xAAu8; 333];
    data.extend(bytes("test_read_format_rar5_win32.rar"));
    data.extend([0x55u8; 99]);
    let mut c = Cursor::new(data);
    c.set_position(333);
    let mut a = Archive::new(c).unwrap();
    assert_eq!(test_all(&mut a), 7);
    // An executable without an archive, and something that is neither.
    let mut exe = b"MZ".to_vec();
    exe.extend(vec![0u8; 5000]);
    assert!(matches!(Archive::new(Cursor::new(exe)), Err(Error::NotRar)));
    assert!(matches!(
        Archive::new(Cursor::new(b"PK\x03\x04".to_vec())),
        Err(Error::NotRar)
    ));
    // A stub larger than the search limit.
    let mut limits = Limits::default();
    limits.sfx_search = 4096;
    let mut data = b"MZ".to_vec();
    data.extend(vec![0u8; 8190]);
    data.extend(bytes("test_read_format_rar5_stored.rar"));
    assert!(matches!(
        Archive::with_limits(Cursor::new(data), limits),
        Err(Error::Limit(LimitKind::SfxSearch))
    ));
}

#[test]
fn rar4_refusals() {
    // A file marked as continuing a solid stream that does not start.
    let mut d = bytes("test_read_format_rar_compress_normal.rar");
    let h = rar4_file_headers(&d)[0];
    d[h + 3] |= 0x10;
    fix_rar4_crc(&mut d, h);
    d[7 + 3] |= 0x08;
    fix_rar4_crc(&mut d, 7);
    let mut a = Archive::new(Cursor::new(d)).unwrap();
    assert!(a.is_solid());
    assert!(matches!(a.test(0), Err(Error::Corrupt(_))));
    // An unknown method byte.
    let mut d = bytes("test_read_format_rar_compress_normal.rar");
    let h = rar4_file_headers(&d)[0];
    d[h + 7 + 18] = 0x36;
    fix_rar4_crc(&mut d, h);
    let mut a = Archive::new(Cursor::new(d)).unwrap();
    assert!(matches!(
        a.test(0),
        Err(Error::Unsupported(Unsupported::Method(0x36)))
    ));
    // A damaged header CRC.
    let mut d = bytes("test_read_format_rar_compress_normal.rar");
    let h = rar4_file_headers(&d)[0];
    d[h] ^= 1;
    assert!(matches!(
        Archive::new(Cursor::new(d)),
        Err(Error::Corrupt("header CRC error"))
    ));
}

#[test]
fn damaged_data_is_caught_by_the_checksum() {
    let mut d = bytes("test_read_format_rar_compress_normal.rar");
    let h = rar4_file_headers(&d)[0];
    let size = u16::from_le_bytes([d[h + 5], d[h + 6]]) as usize;
    // Flip a bit deep in the first file's packed data.
    d[h + size + 3000] ^= 0x10;
    let mut a = Archive::new(Cursor::new(d)).unwrap();
    assert!(a.test(0).is_err());
    let mut d = bytes("test_read_format_rar5_stored.rar");
    let n = d.len();
    d[n - 30] ^= 1; // inside helloworld.txt
    let mut a = Archive::new(Cursor::new(d)).unwrap();
    assert!(matches!(a.test(0), Err(Error::ChecksumMismatch)));
}

#[test]
fn limits() {
    // PPMd with a model of more memory than allowed.
    let mut limits = Limits::default();
    limits.max_memory = 1 << 20;
    let mut a = open_path(path("test_read_format_rar_compress_best.rar"), limits).unwrap();
    assert!(matches!(a.test(0), Err(Error::Limit(LimitKind::Memory))));
    let mut limits = Limits::default();
    limits.max_entry_size = 1000;
    let mut a = open_path(path("test_read_format_rar_compress_best.rar"), limits).unwrap();
    assert!(matches!(a.test(0), Err(Error::Limit(LimitKind::EntrySize))));
    assert!(a.test(2).is_ok());
    let mut limits = Limits::default();
    limits.max_total_size = 30_000;
    let mut a = open_path(path("test_read_format_rar_compress_best.rar"), limits).unwrap();
    a.extract_to_vec(0).unwrap();
    assert_eq!(a.total_written(), 20111);
    assert!(matches!(
        a.extract_to_vec(3),
        Err(Error::Limit(LimitKind::TotalSize))
    ));
    let mut limits = Limits::default();
    limits.max_ratio = 100;
    limits.ratio_floor = 1 << 20;
    let mut a = open_path(
        path("test_read_format_rar_ppmd_lzss_conversion.rar"),
        limits,
    )
    .unwrap();
    assert!(matches!(a.test(0), Err(Error::Limit(LimitKind::Ratio))));
    let mut limits = Limits::default();
    limits.max_entries = 3;
    assert!(matches!(
        open_path(path("test_read_format_rar.rar"), limits),
        Err(Error::Limit(LimitKind::Entries))
    ));
    let mut limits = Limits::default();
    limits.max_volumes = 2;
    assert!(matches!(
        open_path(
            path("test_read_format_rar5_multiarchive.part01.rar"),
            limits
        ),
        Err(Error::Limit(LimitKind::Volumes))
    ));
}

/// Fixtures libarchive's own tests describe as damaged or hostile: each must be refused or read
/// without a panic, a hang or a huge allocation.
#[test]
fn hostile_fixtures_fail_cleanly() {
    let mut limits = Limits::default();
    limits.max_memory = 64 << 20;
    for entry in std::fs::read_dir(path("")).unwrap() {
        let p = entry.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rar") {
            continue;
        }
        if let Ok(mut a) = open_path(&p, limits.clone()) {
            for i in 0..a.entries().len() {
                let _ = a.test(i);
            }
        }
    }
}

/// Every prefix of some small archives, and 3,000 fixed pseudo-random corruptions of each.
#[test]
fn truncations_and_mutations_do_not_panic() {
    let mut limits = Limits::default();
    limits.max_memory = 32 << 20;
    limits.max_entry_size = 1 << 20;
    let mut seed = 0x2545_F491_u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for name in [
        "test_read_format_rar.rar",
        "test_read_format_rar_compress_normal.rar",
        "test_read_format_rar_compress_best.rar",
        "test_read_format_rar3_lowdist_reset.rar",
        "test_read_format_rar5_compressed.rar",
        "test_read_format_rar5_solid.rar",
        "test_read_format_rar5_blake2.rar",
        "test_read_format_rar5_symlink.rar",
        "../rarfile/rar3-solid.rar",
        "../rarfile/rar202-comment-nopsw.rar",
        "../rarfile/rar2-unix-owner.rar",
    ] {
        let data = bytes(name);
        let run = |d: Vec<u8>| {
            if let Ok(mut a) = Archive::with_limits(Cursor::new(d), limits.clone()) {
                for i in 0..a.entries().len() {
                    let _ = a.test(i);
                }
            }
        };
        let step = (data.len() / 400).max(1);
        for len in (0..data.len()).step_by(step) {
            run(data[..len].to_vec());
        }
        for _ in 0..3000 {
            let mut d = data.clone();
            let flips = 1 + rnd() % 4;
            for _ in 0..flips {
                let at = rnd() as usize % d.len();
                d[at] = match rnd() % 3 {
                    0 => d[at] ^ (1 << (rnd() % 8)),
                    1 => rnd() as u8,
                    _ => 0xff,
                };
            }
            run(d);
        }
    }
}
