use super::*;
use proptest::prelude::*;

macro_rules! samples {
    ($($name:literal),*) => { [$(($name, include_bytes!(concat!("../../tests/data/lnk/", $name, ".lnk")).as_slice())),*] };
}
const SAMPLES: [(&str, &[u8]); 13] = samples!(
    "Fx Hello",
    "Read Me",
    "full",
    "unicode",
    "env",
    "missing",
    "relative",
    "folder",
    "root",
    "empty",
    "advertised",
    "control",
    "doubled"
);

fn sample(name: &str) -> &'static [u8] {
    SAMPLES.iter().find(|(n, _)| *n == name).unwrap().1
}

/// Target, arguments, working folder and icon.
#[track_caller]
fn is(bytes: &[u8], target: &str, args: &str, work_dir: &str, icon: Option<(&str, i32)>) {
    let expected = Shortcut {
        target: target.into(),
        args: args.into(),
        work_dir: work_dir.into(),
        icon: icon.map(|(file, index)| (file.into(), index)),
    };
    assert_eq!(parse(bytes).unwrap(), expected);
}

#[track_caller]
fn fails(bytes: &[u8], code: Code, detail: &str) {
    let error = parse(bytes).unwrap_err();
    assert!(error.code == code && error.detail.contains(detail), "{error}");
}

#[test]
fn written_by_an_installer() {
    let folder = "C:\\Program Files (x86)\\Fx Hello";
    let program = format!("{folder}\\fx-hello.exe");
    is(sample("Fx Hello"), &program, "", folder, Some((&program, 0)));
    let text = format!("{folder}\\readme.txt");
    is(sample("Read Me"), &text, "", folder, Some((&text, 0)));
}

#[test]
fn written_by_the_engine() {
    let icons = "C:\\windows\\system32\\shell32.dll";
    let args = "/p \"C:\\My Files\\a b.txt\" -x";
    is(
        sample("full"),
        "C:\\windows\\notepad.exe",
        args,
        "C:\\My Files",
        Some((icons, -16)),
    );
    let folder = "C:\\Program Files\\Zoë 日本語";
    is(sample("unicode"), &format!("{folder}\\ゲーム.exe"), "", folder, None);
    is(
        sample("env"),
        "C:\\windows\\notepad.exe",
        "",
        "C:\\users\\user",
        Some((icons, 3)),
    );
    is(sample("missing"), "C:\\Not There\\Program.exe", "-a", "", None);
    // The engine leaves out that this is a folder.
    is(sample("folder"), "C:\\Program Files", "", "", None);
}

/// LibreOffice's installer: the item list names the folder "program" twice.
#[test]
fn a_folder_that_the_engine_names_twice() {
    let folder = "C:\\Program Files\\LibreOffice\\program\\";
    is(sample("doubled"), &format!("{folder}scalc.exe"), "", folder, None);
}

#[test]
fn leading_nowhere() {
    fails(sample("advertised"), Code::NotAWindowsFile, "Windows Installer");
    fails(sample("control"), Code::NotAWindowsFile, "does not lead to a file");
    fails(sample("empty"), Code::NotAWindowsFile, "does not lead to a file");
    // The engine writes the relative path without saying in the header that it is there.
    fails(sample("relative"), Code::NotAWindowsFile, "does not lead to a file");
    fails(sample("root"), Code::NotAWindowsFile, "folder");
    fails(b"MZ", Code::NotAWindowsFile, "not a shortcut");
}

/// Shortcuts as Windows itself writes them, which has more layouts than the engine.
#[derive(Default)]
struct Made {
    flags: u32,
    attributes: u32,
    parts: Vec<u8>,
}

impl Made {
    fn part(mut self, flag: u32, bytes: &[u8]) -> Self {
        self.flags |= flag;
        self.parts.extend(bytes);
        self
    }

    fn items(self, items: &[Vec<u8>]) -> Self {
        let mut list: Vec<u8> = items.iter().flat_map(|item| with_len(item)).collect();
        list.extend([0, 0]);
        let len = (list.len() as u16).to_le_bytes();
        self.part(HAS_ID_LIST, &[&len[..], &list].concat())
    }

    fn block(self, signature: u32, data: &[u8]) -> Self {
        let len = (data.len() as u32 + 8).to_le_bytes();
        self.part(0, &[&len, &signature.to_le_bytes(), data].concat())
    }

    fn bytes(self) -> Vec<u8> {
        let mut bytes = vec![0x4c, 0, 0, 0];
        bytes.extend(LINK_CLASS);
        bytes.extend(self.flags.to_le_bytes());
        bytes.extend(self.attributes.to_le_bytes());
        bytes.resize(0x4c, 0);
        [bytes, self.parts].concat()
    }
}

fn with_len(item: &[u8]) -> Vec<u8> {
    [&(item.len() as u16 + 2).to_le_bytes()[..], item].concat()
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn drive() -> Vec<Vec<u8>> {
    let mut disc = b"\x2fC:\\".to_vec();
    disc.resize(23, 0);
    vec![[&[0x1f, 0x50][..], &THIS_PC].concat(), disc]
}

/// A file or folder with its DOS name in front and the long name behind it, in the layout of Windows 8.1 and later.
fn entry(kind: u8, short: &str, long: &str) -> Vec<u8> {
    let mut item = vec![kind, 0];
    item.resize(12, 0);
    item.extend(short.bytes().chain([0]));
    if item.len() % 2 == 1 {
        item.push(0);
    }
    let at = item.len() as u16 + 2;
    let mut extension = vec![9, 0, 4, 0, 0xef, 0xbe];
    extension.resize(14, 0);
    extension.extend(0x2e_u16.to_le_bytes());
    extension.resize(0x2e - 2, 0);
    extension.extend(wide(long));
    extension.extend(at.to_le_bytes());
    item.extend(with_len(&extension));
    item
}

fn link_info(wide_base: bool, base: &[u8], suffix: &[u8]) -> Vec<u8> {
    let header = if wide_base { 0x24_u32 } else { 0x1c };
    let base_at = header + 1;
    let suffix_at = base_at + base.len() as u32;
    let len = suffix_at + suffix.len() as u32;
    let old = if wide_base {
        [header, header]
    } else {
        [base_at, suffix_at]
    };
    let mut fields = vec![len, header, 1, 0, old[0], 0, old[1]];
    if wide_base {
        fields.extend([base_at, suffix_at]);
    }
    let mut info: Vec<u8> = fields.into_iter().flat_map(u32::to_le_bytes).collect();
    info.push(0);
    [&info, base, suffix].concat()
}

#[test]
fn written_by_windows() {
    let mut items = drive();
    items.extend([
        entry(0x31, "PROGRA~1", "Program Files"),
        entry(0x32, "SPIEL~1.EXE", "Spiel für zwei.exe"),
    ]);
    is(
        &Made::default().items(&items).bytes(),
        "C:\\Program Files\\Spiel für zwei.exe",
        "",
        "",
        None,
    );
    items.pop();
    fails(
        &Made::default().items(&items).bytes(),
        Code::NotAWindowsFile,
        "leads to a folder",
    );

    // Two parts of a path in UTF-16, and in the maker's code page.
    let info = link_info(true, &wide("D:\\Spiele\\"), &wide("日本.exe"));
    is(
        &Made::default().part(HAS_LINK_INFO, &info).bytes(),
        "D:\\Spiele\\日本.exe",
        "",
        "",
        None,
    );
    let info = link_info(false, b"D:\\Caf\xe9\0", b"\\\x80.exe\0");
    let old_strings = |made: Made| {
        made.part(HAS_WORK_DIR, b"\x04\0D:\\\xfc")
            .part(HAS_ARGS, b"\x02\0-\x96")
            .bytes()
    };
    let made = Made::default().part(HAS_LINK_INFO, &info);
    is(&old_strings(made), "D:\\Café\\€.exe", "-–", "D:\\ü", None);
    let ignored = Made::default().part(HAS_LINK_INFO | IGNORE_LINK_INFO, &info);
    fails(&ignored.bytes(), Code::NotAWindowsFile, "does not lead to a file");
}

#[test]
fn variables_and_installer_products() {
    let block = |text: &str| {
        let mut data = text.bytes().collect::<Vec<_>>();
        data.resize(260, 0);
        data.extend(wide(text));
        data.resize(780, 0);
        data
    };
    let made = Made::default()
        .part(HAS_ICON | IS_UNICODE, &[0, 0])
        .block(VARIABLES_BLOCK, &block("%ProgramFiles%\\Ünï\\a.exe"))
        .block(ICON_VARIABLES_BLOCK, &block("%windir%\\b.ico"));
    let icon = Some(("C:\\windows\\b.ico", 0));
    is(&made.bytes(), "C:\\Program Files\\Ünï\\a.exe", "", "", icon);

    let relative = [&8_u16.to_le_bytes()[..], b"..\\a.exe"].concat();
    let relative = || Made::default().part(HAS_RELATIVE_PATH, &relative);
    is(&relative().bytes(), "..\\a.exe", "", "", None);
    fails(
        &relative().block(INSTALLER_BLOCK, &block("x")).bytes(),
        Code::NotAWindowsFile,
        "Windows Installer",
    );
    fails(
        &relative().part(HAS_INSTALLER_ID, &[]).bytes(),
        Code::NotAWindowsFile,
        "Windows Installer",
    );
    fails(
        &Made {
            attributes: 0x10,
            ..relative()
        }
        .bytes(),
        Code::NotAWindowsFile,
        "folder",
    );
}

#[test]
fn every_truncated_prefix() {
    for (name, whole) in SAMPLES {
        let expected = parse(whole).ok();
        // The engine ends with an empty block that may be missing.
        for end in 0..whole.len() - 4 {
            assert!(parse(&whole[..end]).is_err(), "{name} {end}");
        }
        for end in whole.len() - 4..=whole.len() {
            assert_eq!(parse(&whole[..end]).ok(), expected, "{name} {end}");
        }
    }
}

proptest! {
    #[test]
    fn any_damage(
        which in 0..SAMPLES.len(),
        changes in proptest::collection::vec((any::<proptest::sample::Index>(), any::<u8>()), 1..12),
    ) {
        let mut bytes = SAMPLES[which].1.to_vec();
        for (at, value) in changes {
            let at = at.index(bytes.len());
            bytes[at] = value;
        }
        let _ = parse(&bytes);
    }

    #[test]
    fn any_content(flags: u32, noise in proptest::collection::vec(any::<u8>(), 0..400)) {
        let _ = parse(&Made { flags, attributes: 0, parts: noise }.bytes());
    }
}
