use super::folder;
use crate::{needs_exact_arithmetic, samples::Pe};

const DELPHI: &[u8] = b"\x90\xdb\xe3\x9b\xd9\x2d\0\0";
const MINGW: &[u8] = b"Mingw-w64 runtime failure:\n";

/// A 32-bit program with these pieces of data in it.
fn holding(pieces: &[&[u8]]) -> Pe {
    Pe {
        machine: 0x014c,
        data: vec![("A".into(), pieces.concat())],
        ..Pe::default()
    }
}

fn needs(program: &Pe) -> bool {
    let dir = folder(&[("a.exe", &program.build())]);
    needs_exact_arithmetic(&dir.path().join("a.exe")).unwrap()
}

#[test]
fn start_code_that_asks_for_64_bits() {
    for mark in [
        DELPHI,
        MINGW,
        b"Mingw runtime failure",
        b"FPC 3.2.2 [2021/05/15] for i386 - Win32",
    ] {
        assert!(needs(&holding(&[mark])), "{}", mark.escape_ascii());
    }
    assert!(!needs(&holding(&[b"GCC: (GNU) 14.2.0", b"FPC", b"\xdb\xe3"])));
    assert!(!needs(&Pe::default()));
}

#[test]
fn microsofts_linker_and_dotnet_mean_53_bits() {
    let made_by_microsofts_tools = Pe {
        microsofts_linker: true,
        ..holding(&[DELPHI])
    };
    assert!(!needs(&made_by_microsofts_tools));
    let dotnet = Pe {
        dotnet: true,
        ..holding(&[MINGW])
    };
    assert!(!needs(&dotnet));
}

#[test]
fn games_stay_fast() {
    let wide: Vec<u8> = "OpenGL32.dll".encode_utf16().flat_map(u16::to_le_bytes).collect();
    for name in [b"DDRAW.DLL".as_slice(), b"d3d9.dll", &wide] {
        assert!(!needs(&holding(&[DELPHI, name])), "{}", name.escape_ascii());
        assert!(!needs(&holding(&[name, DELPHI])), "{}", name.escape_ascii());
    }
    let with_import = |dll: &str| Pe {
        imports: vec![dll.into()],
        ..holding(&[MINGW])
    };
    assert!(!needs(&with_import("SDL2.dll")));
    assert!(needs(&with_import("engine.dll")));
    // The library beside it is what draws.
    let engine = Pe {
        dll: true,
        imports: vec!["d3d9.dll".into()],
        ..Pe::default()
    };
    let dir = folder(&[
        ("a.exe", &with_import("engine.dll").build()),
        ("engine.dll", &engine.build()),
    ]);
    assert!(!needs_exact_arithmetic(&dir.path().join("a.exe")).unwrap());
}

/// An installer's own archive says nothing about the program in front of it.
#[test]
fn what_follows_the_program_does_not_count() {
    let program = Pe {
        overlay: [DELPHI, MINGW].concat(),
        ..Pe::default()
    };
    assert!(!needs(&program));
}

#[test]
fn a_cut_off_file_is_an_error() {
    let whole = holding(&[MINGW]).build();
    let dir = folder(&[("a.exe", &whole[..0x100])]);
    assert!(needs_exact_arithmetic(&dir.path().join("a.exe")).is_err());
}
