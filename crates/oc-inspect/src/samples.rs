//! Small made-up files of every kind, for tests here and in other crates (feature `samples`). They have the structure
//! of real ones and nothing in them can run.

use crate::{
    compound,
    msi::stored_name,
    source::{find, in_utf16},
};

mod signed;
pub use signed::sign_as_microsoft;

/// Address of the one section, and size of the headers before it in the file.
const ADDRESS: u32 = 0x1000;
const HEADERS: usize = 0x400;
const FILE_STEP: usize = 0x200;

/// A program file, described by what `pe_info` reads. Change the fields, then `build`.
#[derive(Clone, Debug)]
pub struct Pe {
    /// 0x014c, 0x8664, 0xaa64; 0x01c4 is 32-bit ARM.
    pub machine: u16,
    pub gui: bool,
    pub dll: bool,
    /// Runs inside Windows itself.
    pub driver: bool,
    pub dotnet: bool,
    /// What its .NET header says: 1 is for any processor, 3 for one with 32 bits.
    pub dotnet_flags: u32,
    /// Names in its .NET data: its own, and those of what it uses.
    pub dotnet_names: Vec<String>,
    pub imports: Vec<String>,
    /// What it takes from the first of `imports`.
    pub functions: Vec<String>,
    pub delayed_imports: Vec<String>,
    /// Holds code for x64 programs as well, as libraries on ARM processors can.
    pub arm_with_x64: bool,
    /// For example `("ProductName", "Foo")`. Without any there is no version resource.
    pub version: Vec<(String, String)>,
    pub manifest: String,
    /// Of all resources, as Windows counts languages. 0 is none.
    pub language: u32,
    /// One without pictures.
    pub icon: bool,
    /// The resource where Inno Setup's loader keeps the place of its data.
    pub inno_loader: bool,
    /// Further data by name, as Windows' own self-extractors carry it.
    pub data: Vec<(String, Vec<u8>)>,
    /// The same by number.
    pub numbered_data: Vec<(u32, Vec<u8>)>,
    /// Name of a second, empty section, up to 8 characters.
    pub extra_section: Option<String>,
    /// What follows the program in the file.
    pub overlay: Vec<u8>,
    /// With the mark that Microsoft's linker leaves.
    pub microsofts_linker: bool,
}

impl Default for Pe {
    fn default() -> Self {
        Self {
            machine: 0x8664,
            gui: true,
            dll: false,
            driver: false,
            dotnet: false,
            dotnet_flags: 0,
            dotnet_names: Vec::new(),
            imports: vec!["KERNEL32.dll".into()],
            functions: Vec::new(),
            delayed_imports: Vec::new(),
            arm_with_x64: false,
            version: Vec::new(),
            manifest: String::new(),
            language: 0x409,
            icon: false,
            inno_loader: false,
            data: Vec::new(),
            numbered_data: Vec::new(),
            extra_section: None,
            overlay: Vec::new(),
            microsofts_linker: false,
        }
    }
}

impl Pe {
    pub fn named(product: &str, description: &str) -> Self {
        let version = [
            ("CompanyName", "Sample Company"),
            ("FileDescription", description),
            ("FileVersion", "1.2.3.0"),
            ("OriginalFilename", "sample.exe"),
            ("ProductName", product),
            ("ProductVersion", "1.2.3"),
        ];
        Self {
            version: version.map(|(k, v)| (k.into(), v.into())).into(),
            ..Self::default()
        }
    }

    pub fn build(&self) -> Vec<u8> {
        let mut directories = [(0u32, 0u32); 16];
        let mut content = Vec::new();
        if !self.imports.is_empty() {
            let functions = self.function_table(&mut content);
            let start = content.len();
            directories[1] = self.libraries(&mut content, &self.imports, 20, |name| [0, 0, 0, name, 0].to_vec());
            content[start..start + 4].copy_from_slice(&functions.to_le_bytes());
        }
        if !self.delayed_imports.is_empty() {
            directories[13] = self.libraries(&mut content, &self.delayed_imports, 32, |name| {
                [1, name, 0, 0, 0, 0, 0, 0].to_vec()
            });
        }
        if self.arm_with_x64 {
            let start = content.len();
            directories[10] = (ADDRESS + start as u32, 208);
            content.extend([0; 208]);
            content[start] = 208;
            content[start + 200] = 1;
        }
        if self.dotnet {
            directories[14] = (ADDRESS + content.len() as u32, 72);
            let start = content.len();
            content.extend([0; 72]);
            content[start + 16..start + 20].copy_from_slice(&self.dotnet_flags.to_le_bytes());
            if !self.dotnet_names.is_empty() {
                let mut names = vec![0];
                for name in &self.dotnet_names {
                    names.extend([name.as_bytes(), &[0]].concat());
                }
                let mut data = b"BSJB\x01\0\x01\0\0\0\0\0\x0c\0\0\0v4.0.30319\0\0\0\0\x02\0".to_vec();
                put32(&mut data, &[0, 0]);
                data.extend(b"#~\0\0");
                let list = data.len() as u32 + 20;
                put32(&mut data, &[list, names.len() as u32]);
                data.extend(b"#Strings\0\0\0\0");
                data.extend(names);
                let place = [ADDRESS + content.len() as u32, data.len() as u32].map(u32::to_le_bytes);
                content[start + 8..start + 16].copy_from_slice(&place.concat());
                content.extend(data);
                pad(&mut content, 4);
            }
        }
        let resources = self.resources();
        if !resources.is_empty() {
            let address = ADDRESS + content.len() as u32;
            let tree = resource_tree(&resources, address, self.language);
            directories[2] = (address, tree.len() as u32);
            content.extend(tree);
        }
        let loaded = content.len() as u32;
        pad(&mut content, FILE_STEP);

        let wide = self.is_wide();
        let optional = if wide { 240u16 } else { 224 };
        let mut file = b"MZ".to_vec();
        file.resize(0x40, 0);
        file[0x18] = 0x40;
        file[0x3c] = 0x40;
        if self.microsofts_linker {
            file.extend(b"Rich\0\0\0\0");
            file[0x3c] = 0x48;
        }
        file.extend(b"PE\0\0");
        put16(&mut file, &[self.machine, 1 + u16::from(self.extra_section.is_some())]);
        put32(&mut file, &[0, 0, 0]);
        put16(&mut file, &[optional, if self.dll { 0x2022 } else { 0x22 }]);
        let start = file.len();
        put16(&mut file, &[if wide { 0x20b } else { 0x10b }]);
        file.resize(start + 24, 0);
        if wide {
            put32(&mut file, &[0x4000_0000, 1]);
        } else {
            put32(&mut file, &[0, 0x40_0000]);
        }
        put32(&mut file, &[ADDRESS, FILE_STEP as u32]);
        file.resize(start + 56, 0);
        put32(&mut file, &[0x10_0000, HEADERS as u32, 0]);
        put16(
            &mut file,
            &[match (self.driver, self.gui) {
                (true, _) => 1,
                (_, true) => 2,
                _ => 3,
            }],
        );
        file.resize(start + usize::from(optional) - 132, 0);
        put32(&mut file, &[16]);
        for (address, size) in directories {
            put32(&mut file, &[address, size]);
        }
        let size = content.len() as u32;
        section(&mut file, ".rdata", [loaded, ADDRESS, size, HEADERS as u32]);
        if let Some(name) = &self.extra_section {
            section(
                &mut file,
                name,
                [FILE_STEP as u32, 0x8_0000, FILE_STEP as u32, HEADERS as u32 + size],
            );
            content.resize(content.len() + FILE_STEP, 0);
        }
        file.resize(HEADERS, 0);
        file.extend(content);
        file.extend(&self.overlay);
        file
    }

    /// Its address, or 0 if there are none.
    fn function_table(&self, content: &mut Vec<u8>) -> u32 {
        if self.functions.is_empty() {
            return 0;
        }
        let step = if self.is_wide() { 8 } else { 4 };
        let mut names = Vec::new();
        for name in &self.functions {
            let place = step * (self.functions.len() + 1) + names.len();
            put32(content, &[ADDRESS + place as u32]);
            content.resize(content.len() + step - 4, 0);
            names.extend(format!("\0\0{name}\0").into_bytes());
        }
        content.resize(content.len() + step, 0);
        content.extend(names);
        pad(content, 4);
        ADDRESS
    }

    fn is_wide(&self) -> bool {
        self.machine != 0x014c && self.machine != 0x01c4
    }

    fn libraries(
        &self,
        content: &mut Vec<u8>,
        names: &[String],
        entry: usize,
        fields: impl Fn(u32) -> Vec<u32>,
    ) -> (u32, u32) {
        let start = content.len();
        let size = entry * (names.len() + 1);
        let mut texts = Vec::new();
        for name in names {
            put32(content, &fields(ADDRESS + (start + size + texts.len()) as u32));
            texts.extend(name.bytes().chain([0]));
        }
        content.resize(start + size, 0);
        content.extend(texts);
        pad(content, 4);
        (ADDRESS + start as u32, size as u32)
    }

    fn resources(&self) -> Vec<(u32, Id, Vec<u8>)> {
        let named = |(name, bytes): &(String, Vec<u8>)| (10, Id::Name(name.clone()), bytes.clone());
        let mut resources: Vec<_> = self.data.iter().map(named).collect();
        let numbered = |(number, bytes): &(u32, Vec<u8>)| (10, Id::Number(*number), bytes.clone());
        resources.extend(self.numbered_data.iter().map(numbered));
        if self.inno_loader {
            resources.push((
                10,
                Id::Number(11111),
                b"rDlPtS\xcd\xe6\xd7\x7b\x0b\x2a\x01\0\0\0\0\0\0\0".to_vec(),
            ));
        }
        if self.icon {
            resources.push((14, Id::Number(1), Vec::new()));
        }
        if !self.version.is_empty() {
            resources.push((16, Id::Number(1), version_resource(&self.version)));
        }
        if !self.manifest.is_empty() {
            resources.push((24, Id::Number(1), self.manifest.clone().into_bytes()));
        }
        resources
    }
}

enum Id {
    Number(u32),
    Name(String),
}

fn section(file: &mut Vec<u8>, name: &str, numbers: [u32; 4]) {
    let mut entry = name.as_bytes().to_vec();
    entry.resize(8, 0);
    put32(&mut entry, &numbers);
    entry.resize(40, 0);
    file.extend(entry);
}

/// Types, then numbers and names, then languages, then places, then names, then data. Resources of one type lie
/// together, those with a name first.
fn resource_tree(resources: &[(u32, Id, Vec<u8>)], address: u32, language: u32) -> Vec<u8> {
    const FOLDER: u32 = 0x8000_0000;
    let n = resources.len();
    let types: Vec<&[(u32, Id, Vec<u8>)]> = resources.chunk_by(|a, b| a.0 == b.0).collect();
    let second = 16 + 8 * types.len();
    let third = second + 16 * types.len() + 8 * n;
    let places = third + 24 * n;
    let names = places + 16 * n;
    let level = |tree: &mut Vec<u8>, named: usize, numbered: usize| {
        tree.extend([0; 12]);
        put16(tree, &[named as u16, numbered as u16]);
    };

    let mut tree = Vec::new();
    level(&mut tree, 0, types.len());
    let mut at = second;
    for group in &types {
        put32(&mut tree, &[group[0].0, at as u32 | FOLDER]);
        at += 16 + 8 * group.len();
    }
    let mut texts = Vec::new();
    let mut languages = (third as u32..).step_by(24);
    for group in &types {
        let named = group.iter().filter(|r| matches!(r.1, Id::Name(_))).count();
        level(&mut tree, named, group.len() - named);
        for (resource, language) in group.iter().zip(&mut languages) {
            let id = match &resource.1 {
                Id::Number(number) => *number,
                Id::Name(name) => {
                    let place = (names + texts.len()) as u32 | FOLDER;
                    put16(&mut texts, &[name.encode_utf16().count() as u16]);
                    texts.extend(in_utf16(name));
                    place
                }
            };
            put32(&mut tree, &[id, language | FOLDER]);
        }
    }
    pad(&mut texts, 4);
    for i in 0..n {
        level(&mut tree, 0, 1);
        put32(&mut tree, &[language, (places + 16 * i) as u32]);
    }
    let mut data = Vec::new();
    for (.., bytes) in resources {
        let place = address + (names + texts.len() + data.len()) as u32;
        put32(&mut tree, &[place, bytes.len() as u32, 0, 0]);
        data.extend(bytes);
        pad(&mut data, 4);
    }
    [tree, texts, data].concat()
}

fn version_resource(values: &[(String, String)]) -> Vec<u8> {
    let mut texts = Vec::new();
    for (name, value) in values {
        let units = value.encode_utf16().count() as u16 + 1;
        pad(&mut texts, 4);
        texts.extend(version_block(name, units, 1, &in_utf16(&format!("{value}\0"))));
    }
    let table = version_block("040904B0", 0, 1, &texts);
    let mut body = Vec::new();
    put32(&mut body, &[0xfeef_04bd, 0x1_0000, 0x1_0002, 0x3_0000]);
    body.resize(52, 0);
    body.extend(version_block("StringFileInfo", 0, 1, &table));
    version_block("VS_VERSION_INFO", 52, 0, &body)
}

fn version_block(name: &str, value_len: u16, kind: u16, body: &[u8]) -> Vec<u8> {
    let mut block = Vec::new();
    put16(&mut block, &[0, value_len, kind]);
    block.extend(in_utf16(&format!("{name}\0")));
    pad(&mut block, 4);
    block.extend(body);
    let len = (block.len() as u16).to_le_bytes();
    block[..2].copy_from_slice(&len);
    block
}

fn installer() -> Pe {
    Pe {
        machine: 0x014c,
        ..Pe::named("Sample", "Sample Setup")
    }
}

pub fn program() -> Vec<u8> {
    Pe::named("Sample", "Sample Program").build()
}

pub fn nsis() -> Vec<u8> {
    let mut overlay = b"\0\0\0\0\xef\xbe\xad\xdeNullsoftInst".to_vec();
    put32(&mut overlay, &[100, 1024]);
    overlay.resize(1024, 0);
    Pe { overlay, ..installer() }.build()
}

pub fn inno() -> Vec<u8> {
    let mut overlay = b"zlb\x1a".to_vec();
    overlay.resize(600, 1);
    overlay.extend(b"Inno Setup Setup Data (6.4.3) (u)");
    let mut file = Pe {
        inno_loader: true,
        overlay,
        ..installer()
    }
    .build();
    // The loader's note says how long the whole file is.
    let size = (file.len() as u32).to_le_bytes();
    if let Some(at) = find(&file, b"rDlPtS") {
        file[at + 16..at + 20].copy_from_slice(&size);
    }
    file
}

pub fn burn() -> Vec<u8> {
    Pe {
        extra_section: Some(".wixburn".into()),
        overlay: b"MSCF\0\0\0\0".to_vec(),
        ..installer()
    }
    .build()
}

/// Starts `command` after unpacking; `<None>` only unpacks.
pub fn iexpress(command: &str) -> Vec<u8> {
    Pe {
        machine: 0x014c,
        data: vec![
            ("CABINET".into(), b"MSCF\0\0\0\0".to_vec()),
            ("RUNPROGRAM".into(), format!("{command}\0").into_bytes()),
        ],
        ..Pe::named("Microsoft® Windows® Operating System", "Win32 Cabinet Self-Extractor")
    }
    .build()
}

pub fn installshield() -> Vec<u8> {
    let mut pe = Pe {
        machine: 0x014c,
        ..Pe::named("Sample", "Setup Launcher Unicode")
    };
    pe.version
        .push(("ISInternalDescription".into(), "InstallShield Setup".into()));
    pe.build()
}

pub fn seven_zip() -> Vec<u8> {
    let mut overlay =
        b";!@Install@!UTF-8!\nRunProgram=\"setup.exe\"\n;!@InstallEnd@!7z\xbc\xaf\x27\x1c\0\x04\0\0\0\0".to_vec();
    put32(&mut overlay, &[80, 0, 20, 0, 0]);
    overlay.extend([1; 100]);
    Pe { overlay, ..installer() }.build()
}

/// A program for DOS: no newer header.
pub fn dos() -> Vec<u8> {
    let mut file = b"MZ".to_vec();
    file.resize(0x18, 0);
    file.extend([0x1c, 0]);
    file.resize(512, 0x90);
    file
}

/// A program for 16-bit Windows.
pub fn windows_3() -> Vec<u8> {
    let mut file = b"MZ".to_vec();
    file.resize(0x80, 0);
    file[0x18] = 0x40;
    file[0x3c] = 0x80;
    file.extend(b"NE");
    file.resize(1024, 0);
    file
}

/// An installer database with the tables `Property` and `Media`. A cabinet called `#name` lies inside the package.
pub fn msi(product: &str, cabinets: &[&str]) -> Vec<u8> {
    let mut texts: Vec<String> = vec![String::new()];
    let mut text = |t: &str| {
        let at = texts.iter().position(|have| have == t).unwrap_or(texts.len());
        if at == texts.len() {
            texts.push(t.into());
        }
        at as u16
    };
    let columns = [
        ("Media", 1, "DiskId", 0x2502),
        ("Media", 2, "LastSequence", 0x104),
        ("Media", 3, "DiskPrompt", 0x1f40),
        ("Media", 4, "Cabinet", 0x1dff),
        ("Media", 5, "VolumeLabel", 0x1f20),
        ("Media", 6, "Source", 0x1d48),
        ("Property", 1, "Property", 0x2d48),
        ("Property", 2, "Value", 0x0f48u16),
    ];
    let mut described = Vec::new();
    columns.iter().for_each(|c| put16(&mut described, &[text(c.0)]));
    columns.iter().for_each(|c| put16(&mut described, &[0x8000 + c.1]));
    columns.iter().for_each(|c| put16(&mut described, &[text(c.2)]));
    columns.iter().for_each(|c| put16(&mut described, &[c.3]));

    let mut properties = Vec::new();
    put16(
        &mut properties,
        &[
            text("Manufacturer"),
            text("ProductName"),
            text("Sample Company"),
            text(product),
        ],
    );

    let n = cabinets.len();
    let mut media = Vec::new();
    (0..n).for_each(|i| put16(&mut media, &[0x8001 + i as u16]));
    media.resize(media.len() + 4 * n + 2 * n, 0);
    cabinets.iter().for_each(|c| put16(&mut media, &[text(c)]));
    media.resize(media.len() + 4 * n, 0);

    let mut pool = Vec::new();
    put32(&mut pool, &[65001]);
    texts
        .iter()
        .skip(1)
        .for_each(|t| put16(&mut pool, &[t.len() as u16, 1]));
    let mut data = texts.concat().into_bytes();
    // Long enough to be stored in full sectors, unlike the others.
    data.resize(data.len().max(5000), b' ');
    compound_file(&[
        (stored_name("_Columns"), described),
        (stored_name("_StringData"), data),
        (stored_name("_StringPool"), pool),
        (stored_name("Media"), media),
        (stored_name("Property"), properties),
    ])
}

/// Sectors of 512 bytes: table, folder, streams of 4096 bytes and more, then the small ones and their table.
pub fn compound_file(streams: &[(String, Vec<u8>)]) -> Vec<u8> {
    const END: u32 = 0xffff_fffe;
    let mut sectors: Vec<u8> = Vec::new();
    let mut next = vec![0xffff_fffd];
    let mut add = |mut data: Vec<u8>, sectors: &mut Vec<u8>| {
        if data.is_empty() {
            return END;
        }
        pad(&mut data, 512);
        let start = next.len() as u32;
        let count = (data.len() / 512) as u32;
        next.extend((1..count).map(|i| start + i).chain([END]));
        sectors.extend(data);
        start
    };
    let entry = |name: &str, kind: u8, links: [u32; 3], start: u32, size: usize| {
        let mut entry = in_utf16(name);
        let name_len = entry.len() as u16 + 2;
        entry.resize(64, 0);
        put16(&mut entry, &[name_len]);
        entry.extend([kind, 1]);
        put32(&mut entry, &links);
        entry.resize(116, 0);
        put32(&mut entry, &[start, size as u32, 0]);
        entry
    };
    let (mut small, mut small_next) = (Vec::new(), Vec::new());
    let mut entries = Vec::new();
    for (i, (name, data)) in streams.iter().enumerate() {
        let start = if data.len() >= 4096 {
            add(data.clone(), &mut sectors)
        } else {
            let start = (small.len() / 64) as u32;
            let count = data.len().div_ceil(64) as u32;
            (0..count).for_each(|i| put32(&mut small_next, &[if i + 1 == count { END } else { start + i + 1 }]));
            small.extend(data);
            pad(&mut small, 64);
            start
        };
        let following = if i + 1 == streams.len() { u32::MAX } else { i as u32 + 2 };
        entries.extend(entry(name, 2, [u32::MAX, following, u32::MAX], start, data.len()));
    }
    let small_len = small.len();
    let small_start = add(small, &mut sectors);
    let small_table = add(small_next, &mut sectors);
    let child = if streams.is_empty() { u32::MAX } else { 1 };
    let folder = [
        entry("Root Entry", 5, [u32::MAX, u32::MAX, child], small_start, small_len),
        entries,
    ]
    .concat();
    let folder = add(folder, &mut sectors);
    assert!(next.len() <= 128, "samples are small enough for one sector of table");

    let mut file = compound::SIGNATURE.to_vec();
    file.resize(24, 0);
    put16(&mut file, &[0x3e, 3, 0xfffe, 9, 6]);
    file.resize(44, 0);
    put32(&mut file, &[1, folder, 0, 4096, small_table, 1, END, 0, 0]);
    file.resize(512, 0xff);
    put32(&mut file, &next);
    file.resize(1024, 0xff);
    file.extend(sectors);
    file
}

/// Names and contents, stored without compression. Not for unpacking: checksums are zero.
pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut table = Vec::new();
    for (name, data) in files {
        let start = file.len() as u32;
        let size = data.len() as u32;
        file.extend(b"PK\x03\x04\x0a\0\0\0\0\0\0\0\0\0\0\0\0\0");
        put32(&mut file, &[size, size, name.len() as u32]);
        file.extend(name.bytes().chain(data.iter().copied()));
        table.extend(b"PK\x01\x02\x0a\0\x0a\0\0\0\0\0\0\0\0\0\0\0\0\0");
        put32(&mut table, &[size, size, name.len() as u32, 0, 0]);
        put16(&mut table, &[0]);
        put32(&mut table, &[start]);
        table.extend(name.bytes());
    }
    let start = file.len() as u32;
    let count = files.len() as u16;
    let size = table.len() as u32;
    file.extend(table);
    file.extend(b"PK\x05\x06\0\0\0\0");
    put16(&mut file, &[count, count]);
    put32(&mut file, &[size, start]);
    put16(&mut file, &[0]);
    file
}

/// The description of a disc, not its files.
pub fn iso(label: &str) -> Vec<u8> {
    let mut file = vec![0; 16 * 2048];
    file.extend(b"\x01CD001\x01\0");
    file.extend([b' '; 32]);
    file.extend(format!("{label:<32}").into_bytes());
    file.extend([0; 8]);
    put32(&mut file, &[18]);
    file.resize(17 * 2048, 0);
    file.extend(b"\xffCD001\x01");
    file.resize(18 * 2048, 0);
    file
}

fn pad(data: &mut Vec<u8>, step: usize) {
    data.resize(data.len().next_multiple_of(step), 0);
}

fn put16(data: &mut Vec<u8>, values: &[u16]) {
    data.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}

fn put32(data: &mut Vec<u8>, values: &[u32]) {
    data.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}
